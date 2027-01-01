//! Ready-made motions for envelopes, and tools for their timing. Everything is made of normal points.

use crate::envelopes::{end, new_envelope};
use ddmap::{CURVE_BEZIER, EnvPoint, Envelope, Id};

const ONE: i32 = 1024;
/// A whole turn in the values of an envelope
const TURN: i32 = 360 * ONE;
const LINEAR: i32 = 1;
const SMOOTH: i32 = 4;
/// Milliseconds between two places of something that shakes, and how many there are at most
const SHAKE: i32 = 50;
const SHAKES: i32 = 60;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Motion {
    LeftRight,
    UpDown,
    Circle,
    Swing,
    Spin,
    Shake,
    Fade,
    Blink,
}

/// Name, what it does, and for how many channels it is
pub const MOTIONS: [(Motion, &str, &str, &[i32]); 8] = [
    (
        Motion::LeftRight,
        "Left and right",
        "Go to the right and back. A negative size starts to the left.",
        &[3],
    ),
    (
        Motion::UpDown,
        "Up and down",
        "Go up and back. A negative size starts downwards.",
        &[3],
    ),
    (
        Motion::Circle,
        "Circle",
        "Go around the place of the quad.",
        &[3],
    ),
    (
        Motion::Swing,
        "Swing",
        "Rotate to both sides by the angle.",
        &[3],
    ),
    (Motion::Spin, "Spin", "Rotate all the way around.", &[3]),
    (
        Motion::Shake,
        "Shake",
        "Move a bit in all directions.",
        &[3],
    ),
    (Motion::Fade, "Fade", "Fade out and in again.", &[1, 4]),
    (Motion::Blink, "Blink", "Turn off and on again.", &[1, 4]),
];

#[derive(Debug, Clone, Copy)]
pub struct Extent {
    /// In tiles
    pub size: f32,
    /// In degrees
    pub angle: f32,
    pub seconds: f32,
}

impl Default for Extent {
    fn default() -> Self {
        Self {
            size: 4.0,
            angle: 30.0,
            seconds: 2.0,
        }
    }
}

fn point(time: i32, curve: i32, values: [i32; 4]) -> EnvPoint {
    EnvPoint {
        time,
        curve,
        values,
        ..Default::default()
    }
}

impl Motion {
    /// The points of it, and which channels it is about
    fn points(self, channels: i32, shape: Extent) -> (Vec<EnvPoint>, [bool; 4]) {
        let time = ((shape.seconds * 1000.0).round() as i32).max(4);
        let size = (shape.size * 32.0 * ONE as f32).round() as i32;
        let angle = (shape.angle * ONE as f32).round() as i32;
        let there_and_back = |far: [i32; 4], start: [i32; 4], curve| {
            vec![
                point(0, curve, start),
                point(time / 2, curve, far),
                point(time, curve, start),
            ]
        };
        let [x, y, r] = [0, 1, 2].map(|c| std::array::from_fn(|i| i == c));
        // The volume of sounds, or how opaque something is
        let strength = channels as usize - 1;
        let strong = [ONE; 4];
        let mut weak = strong;
        weak[strength] = 0;
        let only_strength = std::array::from_fn(|c| c == strength);
        match self {
            Self::LeftRight => (there_and_back([size, 0, 0, 0], [0; 4], SMOOTH), x),
            Self::UpDown => (there_and_back([0, -size, 0, 0], [0; 4], SMOOTH), y),
            Self::Swing => {
                let sides = [-angle, angle].map(|a| [0, 0, a, 0]);
                (there_and_back(sides[1], sides[0], SMOOTH), r)
            }
            Self::Spin => {
                let turn = if shape.angle < 0.0 { -TURN } else { TURN };
                let end = point(time, LINEAR, [0, 0, turn, 0]);
                (vec![point(0, LINEAR, [0; 4]), end], r)
            }
            Self::Circle => (circle(size, time), [true, true, false, false]),
            Self::Shake => {
                let count = (time / SHAKE).clamp(2, SHAKES);
                // The same numbers each time, so that it always looks the same.
                let mut random = 12345u32;
                let mut next = || {
                    random = random.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    let part = (random >> 16) as f32 / 65535.0 * 2.0 - 1.0;
                    (part * size as f32) as i32
                };
                let points = (0..=count).map(|i| {
                    let values = match i {
                        0 => [0; 4],
                        i if i == count => [0; 4],
                        _ => [next(), next(), 0, 0],
                    };
                    point(time * i / count, LINEAR, values)
                });
                (points.collect(), [true, true, false, false])
            }
            Self::Fade => (there_and_back(weak, strong, SMOOTH), only_strength),
            Self::Blink => (there_and_back(weak, strong, 0), only_strength),
        }
    }

    /// Gives an envelope this motion. What other channels do stays.
    pub fn apply(self, envelope: &Envelope, shape: Extent) -> Envelope {
        let (points, channels) = self.points(envelope.channels, shape);
        let motion = Envelope {
            points,
            ..new_envelope(Id(0), envelope.channels)
        };
        combine(envelope, &motion, channels)
    }
}

/// Four parts of a circle, starting at the top
fn circle(radius: i32, time: i32) -> Vec<EnvPoint> {
    // How long the tangents of a quarter are, compared to the radius
    const TANGENT: f64 = 0.552_284_75;
    let part = time as f64 / 4.0;
    let radius = radius as f64;
    let round = |v: f64| v.round() as i32;
    (0..=4)
        .map(|i| {
            let angle = (i as f64 - 1.0) * std::f64::consts::FRAC_PI_2;
            let values = [radius * angle.cos(), radius * angle.sin()].map(round);
            let way = [-angle.sin(), angle.cos()].map(|v| round(v * radius * TANGENT));
            let mut point = point(
                round(part * i as f64),
                CURVE_BEZIER,
                [values[0], values[1], 0, 0],
            );
            let third = round(part / 3.0);
            point.bezier = [
                [-third; 4],
                [-way[0], -way[1], 0, 0],
                [third; 4],
                [way[0], way[1], 0, 0],
            ];
            point
        })
        .collect()
}

/// The same curve between two points as a bezier curve. Steps have no exact one.
fn to_bezier(a: &mut EnvPoint, b: &mut EnvPoint) {
    let third = (b.time - a.time) as f64 / 3.0;
    for c in 0..4 {
        let way = b.values[c] as f64 - a.values[c] as f64;
        let (out, back) = match a.curve {
            CURVE_BEZIER => continue,
            2 => (0.0, -way),
            3 => (way, 0.0),
            4 => (0.0, 0.0),
            _ => (way / 3.0, -way / 3.0),
        };
        a.bezier[2][c] = third.round() as i32;
        a.bezier[3][c] = out.round() as i32;
        b.bezier[0][c] = -third.round() as i32;
        b.bezier[1][c] = back.round() as i32;
    }
    a.curve = CURVE_BEZIER;
}

/// Adds a point without changing the shape of the curve.
fn split(envelope: &mut Envelope, time: i32) {
    let index = envelope.points.partition_point(|p| p.time < time);
    let Some(next) = envelope.points.get(index) else {
        if let Some(last) = envelope.points.last().copied() {
            let bezier = Default::default();
            envelope.points.push(EnvPoint {
                time,
                bezier,
                ..last
            });
        }
        return;
    };
    if next.time == time || index == 0 {
        return;
    }
    let (mut a, mut b) = (envelope.points[index - 1], *next);
    let mut middle = EnvPoint {
        time,
        bezier: Default::default(),
        ..a
    };
    let part = (time - a.time) as f64 / (b.time - a.time) as f64;
    match a.curve {
        0 => {}
        2..=5 => {
            to_bezier(&mut a, &mut b);
            middle.curve = CURVE_BEZIER;
            for c in 0..4 {
                split_channel(&mut a, &mut middle, &mut b, c);
            }
        }
        _ => {
            for c in 0..4 {
                let way = (b.values[c] as f64 - a.values[c] as f64) * part;
                middle.values[c] = a.values[c].saturating_add(way.round() as i32);
            }
        }
    }
    envelope.points[index - 1] = a;
    envelope.points[index] = b;
    envelope.points.insert(index, middle);
}

fn split_channel(a: &mut EnvPoint, middle: &mut EnvPoint, b: &mut EnvPoint, c: usize) {
    let (start, end) = (a.time as f64, b.time as f64);
    let x = [
        start,
        (start + a.bezier[2][c] as f64).clamp(start, end),
        (end + b.bezier[0][c] as f64).clamp(start, end),
        end,
    ];
    let y = [
        a.values[c] as f64,
        a.values[c] as f64 + a.bezier[3][c] as f64,
        b.values[c] as f64 + b.bezier[1][c] as f64,
        b.values[c] as f64,
    ];
    /// The points that divide the curve at `t`
    fn divide(p: [f64; 4], t: f64) -> [f64; 5] {
        let mix = |a: f64, b: f64| a + (b - a) * t;
        let [ab, bc, cd] = [0, 1, 2].map(|i| mix(p[i], p[i + 1]));
        let (left, right) = (mix(ab, bc), mix(bc, cd));
        [ab, left, mix(left, right), right, cd]
    }
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..40 {
        let t = (low + high) / 2.0;
        match divide(x, t)[2] < middle.time as f64 {
            true => low = t,
            false => high = t,
        }
    }
    let [x, y] = [x, y].map(|p| divide(p, low));
    let time = middle.time as f64;
    let value = y[2].round();
    middle.values[c] = value as i32;
    let round = |v: f64| v.round() as i32;
    (a.bezier[2][c], a.bezier[3][c]) = (round(x[0] - start), round(y[0] - a.values[c] as f64));
    (middle.bezier[0][c], middle.bezier[1][c]) = (round(x[1] - time), round(y[1] - value));
    (middle.bezier[2][c], middle.bezier[3][c]) = (round(x[3] - time), round(y[3] - value));
    (b.bezier[0][c], b.bezier[1][c]) = (round(x[4] - end), round(y[4] - b.values[c] as f64));
}

/// Whether the chosen channels never change
fn is_still(points: &[EnvPoint], channels: [bool; 4]) -> bool {
    let chosen = || (0..4).filter(|c| channels[*c]);
    points.windows(2).all(|pair| {
        let [a, b] = [pair[0], pair[1]];
        let bends =
            |c: usize| a.curve == CURVE_BEZIER && (a.bezier[3][c] != 0 || b.bezier[1][c] != 0);
        chosen().all(|c| a.values[c] == b.values[c] && !bends(c))
    })
}

/// Goes on with an envelope until a time: as often as it fits completely, and then it waits.
fn repeated(envelope: &Envelope, until: i32) -> Envelope {
    let mut new = envelope.clone();
    let length = end(envelope);
    let [Some(first), Some(last)] = [envelope.points.first(), envelope.points.last()] else {
        return new;
    };
    for i in 1..until.checked_div(length).unwrap_or(1) {
        let start = length * i;
        // Whole turns go on, and everything else starts again.
        let turns = match envelope.channels == 3 && is_same_angle(first.values[2], last.values[2]) {
            true => last.values[2].saturating_sub(first.values[2]),
            false => 0,
        };
        let goes_on = (0..envelope.channels as usize)
            .all(|c| first.values[c] == last.values[c] || (c == 2 && turns != 0));
        for (index, point) in envelope.points.iter().enumerate() {
            let mut point = *point;
            point.time += start;
            point.values[2] = point.values[2].saturating_add(turns.saturating_mul(i));
            match (index, new.points.last_mut()) {
                (0, Some(end)) if goes_on => {
                    end.curve = point.curve;
                    (end.bezier[2], end.bezier[3]) = (point.bezier[2], point.bezier[3]);
                    continue;
                }
                (0, _) => point.time += 1,
                _ => {}
            }
            new.points.push(point);
        }
    }
    if end(&new) < until {
        split(&mut new, until);
    }
    new
}

fn is_same_angle(a: i32, b: i32) -> bool {
    (a as i64 - b as i64) % TURN as i64 == 0
}

/// Takes the chosen channels from `other`, and the rest from `envelope`.
fn combine(envelope: &Envelope, other: &Envelope, channels: [bool; 4]) -> Envelope {
    let used: [bool; 4] = std::array::from_fn(|c| c < envelope.channels as usize);
    let rest: [bool; 4] = std::array::from_fn(|c| used[c] && !channels[c]);
    let (mut a, mut b) = (envelope.clone(), other.clone());
    let Some(first) = a.points.first().copied() else {
        a.points = b.points;
        return a;
    };
    if is_still(&a.points, rest) {
        // Only the values are needed, not where its points are.
        a.points = vec![point(0, LINEAR, first.values)];
        split(&mut a, end(&b));
    } else {
        let until = end(&a).max(end(&b));
        (a, b) = (repeated(&a, until), repeated(&b, until));
    }
    let mut times: Vec<i32> = a.points.iter().chain(&b.points).map(|p| p.time).collect();
    times.sort_unstable();
    times.dedup();
    for time in times {
        split(&mut a, time);
        split(&mut b, time);
    }
    for i in 0..a.points.len().min(b.points.len()) {
        if let Some(next) = a.points.get(i + 1).copied() {
            let b_next = b.points[i + 1];
            let [a_moves, b_moves] = [
                !is_still(&[a.points[i], next], rest),
                !is_still(&[b.points[i], b_next], channels),
            ];
            let curve = match (a_moves, b_moves) {
                (true, true) if a.points[i].curve == b.points[i].curve => a.points[i].curve,
                (true, true) => {
                    for points in [&mut a.points, &mut b.points] {
                        let (left, right) = points.split_at_mut(i + 1);
                        to_bezier(&mut left[i], &mut right[0]);
                    }
                    CURVE_BEZIER
                }
                (true, false) => a.points[i].curve,
                _ => b.points[i].curve,
            };
            a.points[i].curve = curve;
        }
        for c in (0..4).filter(|c| channels[*c]) {
            a.points[i].values[c] = b.points[i].values[c];
            (0..4).for_each(|k| a.points[i].bezier[k][c] = b.points[i].bezier[k][c]);
        }
    }
    a
}

/// Whether it ends where it starts, except for whole turns
pub fn is_loop(envelope: &Envelope) -> bool {
    let [first, .., last] = &envelope.points[..] else {
        return false;
    };
    (0..envelope.channels as usize).all(|c| match (envelope.channels, c) {
        (3, 2) => is_same_angle(first.values[c], last.values[c]),
        _ => first.values[c] == last.values[c],
    })
}

/// Makes the last point the same as the first one, or the other way around if only the last one was
/// changed since `before`. Whole turns stay.
pub fn close_loop(before: &Envelope, new: &mut Envelope) {
    let count = new.points.len();
    let ([old_first, .., old_last], [first, .., last]) = (&before.points[..], &mut new.points[..])
    else {
        return;
    };
    let turns = match before.channels {
        3 => (old_last.values[2] as f64 - old_first.values[2] as f64) / TURN as f64,
        _ => 0.0,
    };
    let turns = [0, 0, turns.round() as i32 * TURN, 0];
    // Without the last point, the one before it is the new end.
    let last_changed = count == before.points.len()
        && old_last.values != last.values
        && old_first.values == first.values;
    for c in 0..new.channels as usize {
        match last_changed {
            true => first.values[c] = last.values[c].saturating_sub(turns[c]),
            false => last.values[c] = first.values[c].saturating_add(turns[c]),
        }
    }
}

/// Turns an envelope into a loop without losing where it goes: if the end isn't almost at the start
/// already, it gets a way back.
pub fn into_loop(envelope: &Envelope) -> Envelope {
    let mut new = envelope.clone();
    close_loop(envelope, &mut new);
    let ([.., before, last], Some(closed)) = (&envelope.points[..], new.points.last().copied())
    else {
        return new;
    };
    let is_far = (0..envelope.channels as usize).any(|c| {
        let values = || envelope.points.iter().map(|p| p.values[c] as i64);
        let range = values().max().unwrap_or(0) - values().min().unwrap_or(0);
        (closed.values[c] as i64 - last.values[c] as i64).abs() * 10 > range
    });
    if is_far {
        let time = last.time.saturating_add(last.time - before.time);
        let index = new.points.len() - 1;
        new.points[index] = EnvPoint {
            curve: before.curve,
            ..*last
        };
        let bezier = Default::default();
        new.points.push(EnvPoint {
            time,
            bezier,
            ..closed
        });
    }
    new
}

/// Changes how long it takes.
pub fn stretch(start: &Envelope, length: i32) -> Envelope {
    let mut new = start.clone();
    let old = end(start);
    if old <= 0 {
        return new;
    }
    let factor = length.max(1) as f64 / old as f64;
    let scaled = |v: i32| (v as f64 * factor).round() as i32;
    for point in &mut new.points {
        point.time = scaled(point.time);
        for i in [0, 2] {
            point.bezier[i] = point.bezier[i].map(scaled);
        }
    }
    keep_order(&mut new);
    new
}

fn keep_order(envelope: &mut Envelope) {
    for i in 1..envelope.points.len() {
        let after = envelope.points[i - 1].time.saturating_add(1);
        envelope.points[i].time = envelope.points[i].time.max(after);
    }
}

pub fn reverse(start: &Envelope) -> Envelope {
    let mut new = start.clone();
    let length = end(start);
    new.points.reverse();
    for point in &mut new.points {
        point.time = length - point.time;
        let [time_in, value_in, time_out, value_out] = point.bezier;
        point.bezier = [
            time_out.map(|t| -t),
            value_out,
            time_in.map(|t| -t),
            value_in,
        ];
    }
    // The curve belongs to the point before it.
    let count = new.points.len();
    for i in 0..count.saturating_sub(1) {
        new.points[i].curve = match start.points[count - 2 - i].curve {
            2 => 3,
            3 => 2,
            curve => curve,
        };
    }
    new
}

/// Mirrors a movement horizontally (0) or vertically (1). That also changes the way it turns.
pub fn mirror(start: &Envelope, axis: usize) -> Envelope {
    let mut new = start.clone();
    for point in &mut new.points {
        for c in [axis, 2] {
            point.values[c] = point.values[c].saturating_neg();
            for i in [1, 3] {
                point.bezier[i][c] = point.bezier[i][c].saturating_neg();
            }
        }
    }
    new
}

/// Changes the times of the points, so that everything between them has the same speed. Where
/// nothing moves, it waits as long as before.
pub fn constant_speed(start: &Envelope) -> Envelope {
    let all = [true; 4];
    let place = [true, true, false, false];
    let angle = [false, false, true, false];
    let channels = match start.channels {
        3 if is_still(&start.points, place) => angle,
        3 => place,
        _ => all,
    };
    let length = |i: usize| {
        let steps = match start.points[i].curve {
            0 => return 0.0,
            CURVE_BEZIER => 64,
            _ => 1,
        };
        let pair = Envelope {
            points: start.points[i..i + 2].to_vec(),
            ..start.clone()
        };
        let [from, to] = [0, 1].map(|k| pair.points[k].time as f64);
        let at = |step: i32| match step {
            s if s == steps => pair.points[1].values.map(f64::from),
            s => {
                let time = from + (to - from) * s as f64 / steps as f64;
                let values = pair.eval(time).unwrap_or_default();
                values.map(|v| v as f64 * ONE as f64)
            }
        };
        let parts = (0..steps).map(|step| {
            let [a, b] = [at(step), at(step + 1)];
            let squares = (0..start.channels as usize).filter(|c| channels[*c]);
            squares.map(|c| (b[c] - a[c]).powi(2)).sum::<f64>().sqrt()
        });
        parts.sum::<f64>()
    };
    let segments = start.points.len().saturating_sub(1);
    let lengths: Vec<f64> = (0..segments).map(length).collect();
    let duration = |i: usize| (start.points[i + 1].time - start.points[i].time) as f64;
    let moving = (0..segments).filter(|i| lengths[*i] > 0.5);
    let (way, time) = moving.fold((0.0, 0.0), |(w, t), i| (w + lengths[i], t + duration(i)));
    let mut new = start.clone();
    let mut now = start.points.first().map_or(0.0, |p| p.time as f64);
    for i in 0..segments {
        let moves = lengths[i] > 0.5;
        let takes = if moves {
            time * lengths[i] / way
        } else {
            duration(i)
        };
        now += takes;
        new.points[i + 1].time = now.round() as i32;
        if !moves {
            continue;
        }
        let bends =
            (0..4).any(|c| new.points[i].bezier[3][c] != 0 || new.points[i + 1].bezier[1][c] != 0);
        if new.points[i].curve == CURVE_BEZIER && bends {
            let third = (takes / 3.0).round() as i32;
            new.points[i].bezier[2] = [third; 4];
            new.points[i + 1].bezier[0] = [-third; 4];
        } else {
            new.points[i].curve = LINEAR;
        }
    }
    keep_order(&mut new);
    new
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope(points: &[(i32, i32, [i32; 4])]) -> Envelope {
        Envelope {
            points: points.iter().map(|(t, c, v)| point(*t, *c, *v)).collect(),
            ..new_envelope(Id(1), 3)
        }
    }

    fn at(envelope: &Envelope, time: f64) -> [f32; 4] {
        envelope.eval(time).unwrap().map(|v| v * 1024.0)
    }

    fn times(envelope: &Envelope) -> Vec<i32> {
        envelope.points.iter().map(|p| p.time).collect()
    }

    const SHAPE: Extent = Extent {
        size: 2.0,
        angle: 45.0,
        seconds: 2.0,
    };
    const SIZE: f32 = 2.0 * 32.0 * 1024.0;

    #[test]
    fn splitting_keeps_the_shape() {
        for curve in 0..6 {
            let mut before = envelope(&[
                (0, curve, [0, 9000, -500, 0]),
                (1000, 1, [80_000, 0, 500, 0]),
            ]);
            before.points[0].bezier = [[0; 4], [0; 4], [200, 700, 0, 0], [30_000, -4000, 0, 0]];
            before.points[1].bezier = [[-500, -100, 0, 0], [9000, 200, 0, 0], [0; 4], [0; 4]];
            let mut after = before.clone();
            split(&mut after, 300);
            split(&mut after, 650);
            assert_eq!(times(&after), [0, 300, 650, 1000]);
            for time in (1..1000).step_by(13).map(f64::from) {
                let (a, b) = (at(&before, time), at(&after, time));
                // Times of tangents are whole milliseconds.
                assert!(
                    (0..3).all(|c| (a[c] - b[c]).abs() < 300.0),
                    "{curve} {time} {a:?} {b:?}"
                );
            }
        }
    }

    #[test]
    fn circles_are_round_and_steady() {
        let new = Motion::Circle.apply(&new_envelope(Id(1), 3), SHAPE);
        let mut last = at(&new, 0.0);
        assert!((last[1] + SIZE).abs() < 2.0);
        for time in (10..2000).step_by(10).map(f64::from) {
            let now = at(&new, time);
            let radius = now[0].hypot(now[1]);
            assert!((radius / SIZE - 1.0).abs() < 0.002, "{time} {radius}");
            let speed =
                (now[0] - last[0]).hypot(now[1] - last[1]) / SIZE / 0.01 / std::f32::consts::PI;
            assert!((speed - 1.0).abs() < 0.08, "{time} {speed}");
            last = now;
        }
    }

    #[test]
    fn motions_can_be_combined() {
        let circle = Motion::Circle.apply(&new_envelope(Id(1), 3), SHAPE);
        // As long as the circle, and twice as fast
        for seconds in [2.0, 1.0] {
            let shape = Extent { seconds, ..SHAPE };
            let both = Motion::Spin.apply(&circle, shape);
            assert_eq!(end(&both), 2000);
            for time in (0..2000).step_by(37).map(f64::from) {
                let (a, b) = (at(&circle, time), at(&both, time));
                assert!(
                    (0..2).all(|c| (a[c] - b[c]).abs() < SIZE * 0.005),
                    "{time} {a:?} {b:?}"
                );
                let angle = time / 1000.0 / seconds as f64 * 360.0;
                assert!(
                    (b[2] as f64 / 1024.0 - angle).abs() < 1.5,
                    "{time} {}",
                    b[2] / 1024.0
                );
            }
        }
        // The same again only replaces it.
        let other = Motion::Swing.apply(&Motion::Spin.apply(&circle, SHAPE), SHAPE);
        assert!((at(&other, 1000.0)[2] / 1024.0 - 45.0).abs() < 0.1);
        let short = Extent {
            seconds: 0.5,
            ..SHAPE
        };
        let up = Motion::UpDown.apply(&Motion::UpDown.apply(&new_envelope(Id(1), 3), SHAPE), short);
        assert_eq!(times(&up), [0, 250, 500]);
    }

    #[test]
    fn all_motions_fit_and_end_where_they_start() {
        for (motion, name, _, channels) in MOTIONS {
            for count in channels {
                let new = motion.apply(&new_envelope(Id(1), *count), SHAPE);
                assert_eq!(end(&new), 2000, "{name}");
                assert!(new.points.is_sorted_by(|a, b| a.time < b.time), "{name}");
                let [first, .., last] = &new.points[..] else {
                    panic!("{name}");
                };
                assert!(is_same_angle(first.values[2], last.values[2]), "{name}");
                assert_eq!(first.values[..2], last.values[..2], "{name}");
                let limits = if *count == 3 {
                    i32::MIN..=i32::MAX
                } else {
                    0..=ONE
                };
                assert!(
                    new.points
                        .iter()
                        .all(|p| p.values.iter().all(|v| limits.contains(v)))
                );
            }
        }
    }

    #[test]
    fn loops_follow_the_end_that_was_changed() {
        let before = envelope(&[(0, 1, [0; 4]), (500, 1, [9; 4]), (1000, 1, [0, 0, TURN, 0])]);
        let mut new = before.clone();
        new.points[2].values = [50, 0, TURN + 7, 0];
        close_loop(&before, &mut new);
        assert_eq!(new.points[0].values, [50, 0, 7, 0]);
        let mut new = before.clone();
        new.points[0].values = [20, 30, 40, 0];
        close_loop(&before, &mut new);
        assert_eq!(new.points[2].values, [20, 30, TURN + 40, 0]);
        let mut new = before.clone();
        new.points.pop();
        close_loop(&before, &mut new);
        assert_eq!(new.points[0].values, [0; 4]);
        assert!(is_loop(&before) && is_loop(&new));
        new.points[1].values[2] += 1;
        assert!(!is_loop(&new));
    }

    #[test]
    fn a_loop_keeps_the_movement() {
        let way = envelope(&[(0, 4, [0; 4]), (700, 1, [5000, 0, 0, 0])]);
        let new = into_loop(&way);
        assert_eq!(times(&new), [0, 700, 1400]);
        let places: Vec<_> = new.points.iter().map(|p| (p.values[0], p.curve)).collect();
        assert_eq!(places[..2], [(0, 4), (5000, 4)]);
        assert_eq!(places[2].0, 0);
        assert_eq!(into_loop(&new), new);
        // Almost closed
        let way = envelope(&[
            (0, 1, [0; 4]),
            (700, 1, [5000, 0, 0, 0]),
            (900, 1, [90, 0, 0, 0]),
        ]);
        let new = into_loop(&way);
        assert_eq!(
            (times(&new), new.points[2].values[0]),
            (vec![0, 700, 900], 0)
        );
        // A whole turn is one already.
        let spin = Motion::Spin.apply(&new_envelope(Id(1), 3), SHAPE);
        assert_eq!(into_loop(&spin), spin);
        assert_eq!(into_loop(&reverse(&spin)), reverse(&spin));
        let empty = Envelope {
            points: vec![],
            ..spin
        };
        assert_eq!(into_loop(&empty), empty);
    }

    #[test]
    fn constant_speed_keeps_the_way_and_the_length() {
        let start = envelope(&[
            (0, 4, [0; 4]),
            (100, 2, [3000, 4000, 0, 0]),
            (900, 1, [3000, 4000, 0, 0]),
            (1100, 3, [3000, 14_000, 0, 0]),
            (1900, 1, [8000, 14_000, 0, 0]),
        ]);
        let new = constant_speed(&start);
        // 20000 in 1100 ms, and the break stays.
        assert_eq!(times(&new), [0, 275, 1075, 1625, 1900]);
        let values = |e: &Envelope| e.points.iter().map(|p| p.values).collect::<Vec<_>>();
        assert_eq!(values(&new), values(&start));
        let speed = |t: f64| {
            let [a, b] = [at(&new, t), at(&new, t + 10.0)];
            (a[0] - b[0]).hypot(a[1] - b[1])
        };
        for time in [20.0, 200.0, 1100.0, 1500.0, 1700.0] {
            assert!((speed(time) - 181.8).abs() < 1.0, "{time}");
        }
        // Without a movement, it is about the rotation.
        let turns = envelope(&[
            (0, 1, [0; 4]),
            (900, 1, [0, 0, 1000, 0]),
            (1000, 1, [0, 0, 2000, 0]),
        ]);
        assert_eq!(times(&constant_speed(&turns)), [0, 500, 1000]);
    }

    #[test]
    fn reversing_and_stretching() {
        let mut start = envelope(&[
            (0, 2, [0; 4]),
            (300, 5, [500, 0, 100, 0]),
            (1000, 1, [9000, 20, 300, 0]),
        ]);
        start.points[1].bezier[2] = [200; 4];
        start.points[1].bezier[3] = [4000, 0, 50, 0];
        let back = reverse(&start);
        let long = stretch(&start, 3000);
        assert_eq!(times(&long), [0, 900, 3000]);
        for time in (1..1000).step_by(19).map(f64::from) {
            let expected = at(&start, time);
            for other in [at(&back, 1000.0 - time), at(&long, time * 3.0)] {
                assert!(
                    (0..3).all(|c| (expected[c] - other[c]).abs() < 5.0),
                    "{time}"
                );
            }
        }
        assert_eq!(reverse(&back).points[0].curve, 2);
        let mirrored = mirror(&start, 0);
        assert_eq!(mirrored.points[2].values, [-9000, 20, -300, 0]);
        assert_eq!(mirror(&mirrored, 0), start);
    }
}
