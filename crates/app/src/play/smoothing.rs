//! Shows others where they will be when antiping is on, but only as far as that is certain. This is
//! the smoothing of Entity Client: each surprise makes a tee less certain for a while, and it is
//! shown closer to where the host has it. In addition, tees glide to a new place here instead of
//! being there in the next tick, and corners do not lead through walls.

use physics::{Vec2, vec2};
use std::collections::VecDeque;

/// Ticks of the past that are remembered
const HISTORY: usize = 64;
/// How much of a surprise is still left in the next tick
const GLIDE: f32 = 0.6;
/// From this distance on, a tee was teleported.
const TELEPORT: f32 = 300.0;

#[derive(Clone, Copy)]
pub struct Options {
    /// Trust the prediction in the direction in which a tee keeps moving
    pub stable_direction: bool,
    /// Several surprises take longer to be forgotten
    pub negative_buffer: bool,
    /// How long a surprise counts, as a factor of the predicted time
    pub scale: f32,
}

#[derive(Default)]
pub struct Tee {
    /// Where the host had it
    history: VecDeque<(i32, Vec2)>,
    /// 1 is certain, and it can be negative.
    confidence: f32,
    /// Where it was expected last
    predicted: Option<Vec2>,
    /// Where it is shown in the last two ticks
    pub shown: Option<[Vec2; 2]>,
}

fn length(v: Vec2) -> f32 {
    v.length()
}

fn direction(v: Vec2) -> Vec2 {
    match length(v) {
        0.0 => Vec2::ZERO,
        length => v * (1.0 / length),
    }
}

fn dot(a: Vec2, b: Vec2) -> f32 {
    a.x * b.x + a.y * b.y
}

impl Tee {
    pub fn record(&mut self, tick: i32, position: Vec2) {
        if self.history.back().is_some_and(|(last, _)| *last >= tick) {
            self.history.clear();
        }
        self.history.push_back((tick, position));
        if self.history.len() > HISTORY {
            self.history.pop_front();
        }
    }

    /// `path` leads from where the host has the tee to where it probably is now, one place for each
    /// tick. `expected` is where the last prediction would have led by now.
    pub fn advance(
        &mut self,
        path: &[Vec2],
        expected: Option<Vec2>,
        options: Options,
        is_stuck: impl Fn(Vec2) -> bool,
    ) {
        let (Some(server), Some(predicted)) = (path.first(), path.last()) else {
            return;
        };
        let (server, predicted) = (*server, *predicted);
        let expected = expected.unwrap_or(predicted);
        let moved = expected - self.predicted.replace(predicted).unwrap_or(expected);
        let target = self.target(path, expected, options);

        let goes_on = self.shown.map(|[_, last]| (last, last + moved));
        let mut new = target;
        if let Some((_, goes_on)) = goes_on.filter(|(_, g)| length(*g - target) < TELEPORT) {
            new = target + (goes_on - target) * GLIDE;
        }
        if is_stuck(new) {
            // The tee itself goes around corners.
            let distance = |p: &Vec2| length(*p - new);
            let nearest = path
                .iter()
                .min_by(|a, b| distance(a).total_cmp(&distance(b)));
            new = *nearest.unwrap_or(&server);
        }
        let last = goes_on.map_or(new, |(last, _)| last);
        let jumps = length(new - last) > TELEPORT;
        if jumps {
            self.confidence = 0.0;
        }
        self.shown = Some([if jumps { new } else { last }, new]);
    }

    fn target(&mut self, path: &[Vec2], expected: Vec2, options: Options) -> Vec2 {
        let (server, predicted) = (path[0], path[path.len() - 1]);
        let ticks = path.len() - 1;
        let steps = self.history.iter().zip(self.history.iter().skip(1));
        let steps = steps.rev().take(ticks + 1);
        let steps: Vec<_> = steps
            .filter(|(a, b)| a.0 + 1 == b.0)
            .map(|(a, b)| b.1 - a.1)
            .collect();
        if steps.is_empty() || ticks == 0 {
            self.confidence = 0.0;
            return predicted;
        }
        let ahead = predicted - server;
        let distance: f32 = steps.iter().map(|s| length(*s)).sum();
        let sum = steps.iter().fold(Vec2::ZERO, |sum, step| sum + *step);
        let forward = direction(sum);

        let mut trust = 0.0;
        if options.stable_direction && distance > 0.0 && forward != Vec2::ZERO {
            let difference = |step: &Vec2| {
                let difference = direction(*step) - forward;
                dot(difference, difference)
            };
            let variance = steps.iter().map(difference).sum::<f32>() / steps.len() as f32;
            trust = (1.0 - variance.sqrt() * length(ahead) / distance / 1.5).max(0.0);
        }

        let certain = match ahead == Vec2::ZERO {
            true => 1.0,
            false => dot(direction(expected - server), direction(ahead))
                .max(0.0)
                .powi(4),
        };
        let least = if options.negative_buffer { -1.0 } else { 0.0 };
        let grows = 1.0 / (ticks as f32 * options.scale).max(1.0);
        self.confidence = (self.confidence - (1.0 - certain) + grows).clamp(least, 1.0);
        let confidence = self.confidence.max(0.0);

        let along = forward * dot(ahead, forward).max(0.0);
        let mut shown = along * trust.max(confidence) + (ahead - along) * confidence;
        if length(shown) > distance {
            let short = direction(shown) * distance;
            shown = short + (shown - short) * confidence;
        }
        let at = server + shown;
        let range = |get: fn(&Vec2) -> f32| {
            let values = path.iter().map(get);
            values.fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)))
        };
        let (x, y) = (range(|p| p.x), range(|p| p.y));
        vec2(at.x.clamp(x.0, x.1), at.y.clamp(y.0, y.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAG: i32 = 6;
    const OPTIONS: Options = Options {
        stable_direction: true,
        negative_buffer: false,
        scale: 1.5,
    };

    /// Walks to the right and turns around at tick 50, which is known `LAG` ticks later.
    fn walk() -> Vec<f32> {
        let truth = |tick: i32| if tick < 50 { tick } else { 100 - tick } as f32 * 10.0;
        let mut tee = Tee::default();
        let mut shown = vec![];
        let guess = |server: i32, tick: i32| {
            let speed = if server < 50 { 10.0 } else { -10.0 };
            vec2(truth(server) + (tick - server) as f32 * speed, 0.0)
        };
        for tick in LAG + 1..100 {
            let server = tick - LAG;
            tee.record(server, vec2(truth(server), 0.0));
            let path: Vec<_> = (server..=tick).map(|t| guess(server, t)).collect();
            tee.advance(&path, Some(guess(server - 1, tick)), OPTIONS, |_| false);
            shown.push(tee.shown.unwrap()[1].x);
        }
        shown
    }

    #[test]
    fn a_steady_tee_is_shown_where_it_is_now() {
        let shown = walk();
        // The first one is tick 7.
        assert!((shown[30] - 370.0).abs() < 2.0, "{}", shown[30]);
        assert!((shown[92] - 10.0).abs() < 5.0, "{}", shown[92]);
    }

    #[test]
    fn a_surprise_does_not_make_it_jump() {
        let shown = walk();
        let steps = shown.windows(2).map(|w| (w[1] - w[0]).abs());
        let widest = steps.fold(0.0, f32::max);
        // Without smoothing it would be 110.
        assert!(widest < 60.0, "{widest}");
    }

    #[test]
    fn it_never_ends_up_in_a_wall() {
        let mut tee = Tee::default();
        tee.record(1, vec2(0.0, 0.0));
        tee.record(2, vec2(10.0, 0.0));
        let path = [vec2(10.0, 0.0), vec2(50.0, 0.0), vec2(50.0, 50.0)];
        let is_wall = |at: Vec2| at.x < 45.0 && at.y > 5.0;
        tee.advance(&path, Some(vec2(0.0, -50.0)), OPTIONS, is_wall);
        for _ in 0..20 {
            tee.advance(&path, Some(path[2]), OPTIONS, is_wall);
            assert!(!is_wall(tee.shown.unwrap()[1]));
        }
    }
}
