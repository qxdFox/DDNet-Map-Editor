//! Smooth movement of the cursors of others.
//!
//! Positions arrive a few times per second and unevenly. They are played back with the timing of
//! the sender, slightly in the past, so that there usually already is a next position to move to.
//! How far in the past depends on how uneven the connection currently is.

use session::net::{Cursor, View};
use std::collections::VecDeque;

/// Seconds between two positions that are sent
pub const INTERVAL: f64 = 0.03;
/// Number of recent messages that tell how uneven the connection is
const HISTORY: usize = 90;
const MAX_JITTER: f64 = 0.25;

#[derive(Default)]
pub struct Track {
    /// With the sender's time in seconds
    samples: VecDeque<(f64, Cursor)>,
    /// Differences between arrival and sending of recent messages, with an unknown constant part
    travel: VecDeque<f64>,
    /// Sender's time that was shown last, and when that was
    shown: Option<(f64, f64)>,
}

impl Track {
    /// Starts with a position from before this editor joined.
    pub fn new(cursor: Option<Cursor>) -> Self {
        Self {
            samples: cursor.map(|c| (f64::NEG_INFINITY, c)).into_iter().collect(),
            ..Self::default()
        }
    }

    pub fn latest(&self) -> Option<Cursor> {
        self.samples.back().map(|(_, cursor)| *cursor)
    }

    /// A message sent at `time` on the sender's clock has arrived. All times are in seconds.
    pub fn push(&mut self, now: f64, time: f64, cursor: Cursor) {
        if let Some((last, resting)) = self.samples.back().copied() {
            if time <= last {
                return;
            }
            // Nothing is sent while the mouse rests, so it only started to move just now.
            if time - last > 2.0 * INTERVAL {
                self.samples.push_back((time - INTERVAL, resting));
            }
        }
        self.samples.push_back((time, cursor));
        self.travel.push_back(now - time);
        if self.travel.len() > HISTORY {
            self.travel.pop_front();
        }
    }

    /// How long something else that has just arrived has to wait to be shown together with where
    /// the cursor was when it was sent. It took as long to get here as the last position.
    pub fn delay(&self) -> f64 {
        let Some(last) = self.travel.back() else {
            return 0.0;
        };
        let (fastest, jitter) = self.unevenness();
        (fastest + jitter + INTERVAL - last).clamp(0.0, MAX_JITTER + INTERVAL)
    }

    /// The shortest travel, and how much longer it usually takes at most
    fn unevenness(&self) -> (f64, f64) {
        let mut travel: Vec<f64> = self.travel.iter().copied().collect();
        travel.sort_by(f64::total_cmp);
        let fastest = travel[0];
        let jitter = travel[(travel.len() - 1) * 95 / 100] - fastest;
        (fastest, jitter.min(MAX_JITTER))
    }

    /// The cursor to show now. Has to be called every frame.
    pub fn advance(&mut self, now: f64) -> Option<Cursor> {
        if self.travel.is_empty() {
            return self.latest();
        }
        let (fastest, jitter) = self.unevenness();
        let wanted = now - fastest - jitter - INTERVAL;
        // Runs a bit faster or slower to get there, but never backwards.
        let time = match self.shown {
            Some((time, last)) if (wanted - time).abs() < 0.5 => {
                let passed = now - last;
                let expected = time + passed;
                time.max(expected + (wanted - expected) * (passed * 5.0).min(1.0))
            }
            _ => wanted,
        };
        // Stops at the last known position. When messages were late, it then moves on from there,
        // faster until it has caught up, instead of jumping.
        let time = time.min(self.samples.back()?.0);
        self.shown = Some((time, now));
        while self.samples.get(1).is_some_and(|(t, _)| *t <= time) {
            self.samples.pop_front();
        }
        let (from_time, from) = *self.samples.front()?;
        let Some((to_time, to)) = self.samples.get(1).filter(|_| from_time <= time) else {
            return Some(from);
        };
        let part = if from_time.is_finite() {
            ((time - from_time) / (to_time - from_time)) as f32
        } else {
            0.0
        };
        let between = |a: [f32; 2], b: [f32; 2]| [0, 1].map(|i| a[i] + (b[i] - a[i]) * part);
        Some(Cursor {
            position: between(from.position, to.position),
            // Different layers can have different coordinates.
            target: match from.layer == to.layer {
                true => between(from.target, to.target),
                false => from.target,
            },
            view: View {
                position: between(from.view.position, to.view.position),
                shift: between(from.view.shift, to.view.shift),
                zoom: from.view.zoom + (to.view.zoom - from.view.zoom) * part,
                ..from.view
            },
            ..from
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use session::net::Tool;

    fn at(x: f64) -> Cursor {
        Cursor {
            position: [x as f32, 0.0],
            target: [x as f32, 0.0],
            layer: None,
            tool: Tool::Brush,
            is_typing: false,
            on_dummy: false,
            view: View {
                position: [x as f32, 0.0],
                shift: [0.0; 2],
                zoom: 2.0,
                following: None,
            },
        }
    }

    /// Moves with 1000 units per second for two seconds and returns the positions shown at 200
    /// frames per second. Messages need `travel(i)` seconds.
    fn play(travel: impl Fn(usize) -> f64) -> Vec<f32> {
        let mut arrival = 0.0f64;
        let messages: Vec<(f64, f64)> = (0..67)
            .map(|i| {
                let sent = i as f64 * INTERVAL;
                arrival = arrival.max(sent + travel(i));
                (arrival, sent)
            })
            .collect();
        let mut track = Track::default();
        let mut next = 0;
        let mut shown = vec![];
        for frame in 0..600 {
            let now = frame as f64 / 200.0;
            while next < messages.len() && messages[next].0 <= now {
                let (arrival, sent) = messages[next];
                track.push(arrival, sent, at(sent * 1000.0));
                next += 1;
            }
            shown.extend(track.advance(now).map(|c| c.position[0]));
        }
        shown
    }

    fn steps(shown: &[f32]) -> impl Iterator<Item = f32> {
        shown.windows(2).map(|w| w[1] - w[0])
    }

    #[test]
    fn even_connections_give_even_movement() {
        let shown = play(|_| 0.05);
        assert_eq!(shown.last(), Some(&1980.0));
        // 5 units per frame, apart from the start and the end
        assert!(steps(&shown[20..380]).all(|s| (s - 5.0).abs() < 0.5));
    }

    #[test]
    fn uneven_connections_do_not_cause_jumps() {
        let shown = play(|i| 0.1 + (i * 7 % 5) as f64 * 0.01);
        assert_eq!(shown.last(), Some(&1980.0));
        assert!(steps(&shown).all(|s| s >= 0.0));
        assert!(steps(&shown[150..380]).all(|s| (1.0..10.0).contains(&s)));
    }

    #[test]
    fn late_messages_are_caught_up_without_a_jump() {
        // Everything from the 30th message on is held up once by 0.2 seconds.
        let shown = play(|i| if i == 30 { 0.25 } else { 0.05 });
        assert_eq!(shown.last(), Some(&1980.0));
        assert!(steps(&shown[20..]).all(|s| (0.0..13.0).contains(&s)));
    }

    #[test]
    fn edits_are_shown_when_the_cursor_gets_there() {
        for uneven in [0.0, 0.01] {
            let mut track = Track::default();
            let mut arrival = 0.0f64;
            let mut edits = VecDeque::new();
            // One frame is 5 milliseconds, in which the cursor moves by 5.
            for frame in 0..600 {
                let now = frame as f64 / 200.0;
                if frame % 6 == 0 {
                    let i = frame / 6;
                    let sent = i as f64 * INTERVAL;
                    arrival = arrival.max(sent + 0.05 + (i * 7 % 5) as f64 * uneven);
                    track.push(arrival, sent, at(sent * 1000.0));
                    // Edits are sent right before the position.
                    edits.push_back((arrival + track.delay(), sent * 1000.0));
                }
                let shown = track.advance(now).unwrap().position[0] as f64;
                while edits.front().is_some_and(|(due, _)| *due <= now) {
                    let (_, x) = edits.pop_front().unwrap();
                    assert!(now < 1.0 || (shown - x).abs() < 15.0, "{shown} {x}");
                }
            }
        }
    }

    #[test]
    fn movement_after_a_rest_starts_at_once() {
        let mut track = Track::new(Some(at(0.0)));
        assert_eq!(track.advance(0.0), Some(at(0.0)));
        track.push(10.0, 5.0, at(100.0));
        track.advance(10.0);
        track.push(20.0, 15.0, at(200.0));
        let first = track.advance(20.0).unwrap();
        assert!(first.position[0] < 110.0);
        assert_eq!(track.advance(20.1), Some(at(200.0)));
    }
}
