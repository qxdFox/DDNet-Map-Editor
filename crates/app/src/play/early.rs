//! Everything about the own tee is shown as early as its position: what it holds, whether it is
//! frozen, and what can be seen and heard. DDNet only predicts a part of that.

use super::Play;
use client::Client;
use physics::{Event, Eyes, Freeze, Game, Tee, Weapon};

/// For how many ticks something can come earlier or later than expected, and from how far away
const LATE: i32 = 10;
const FAR: f32 = 100.0;
/// While the same tick is expected again with other keys
const AGAIN: i32 = 2;

/// What is shown of a tee besides its core
#[derive(Clone)]
pub(super) struct State {
    pub tee: Tee,
    pub tick: i32,
    pub freeze: Option<Freeze>,
    pub shot_age: i32,
    pub eyes: Eyes,
}

impl State {
    fn new(game: &Game, id: usize) -> Option<Self> {
        Some(Self {
            tee: game.tee(id)?.clone(),
            tick: game.tick,
            freeze: game.frozen_for(id),
            shot_age: game.shot_age(id),
            eyes: game.eyes(id),
        })
    }

    pub fn all(game: &Game) -> Vec<Option<Self>> {
        let ids = 0..game.world.cores.len();
        ids.map(|id| Self::new(game, id)).collect()
    }
}

/// What was seen and heard before it has arrived
#[derive(Default)]
pub(super) struct Foretold {
    /// The last tick that was expected
    until: i32,
    events: Vec<(i32, Event)>,
    /// Of the player and the dummy
    weapons: [Option<[bool; 6]>; client::TEES],
}

fn is_same(a: &Event, b: &Event) -> bool {
    let is_alike = match (a, b) {
        (Event::Sound(a, _), Event::Sound(b, _)) => a == b,
        (Event::Gone(a, _), Event::Gone(b, _)) => a == b,
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    };
    is_alike && (a.position() - b.position()).length() < FAR
}

impl Foretold {
    fn find(&self, event: &Event, tick: i32, distance: i32) -> Option<usize> {
        let is_it = |(t, e): &(i32, Event)| (t - tick).abs() <= distance && is_same(e, event);
        self.events.iter().position(is_it)
    }

    /// The events of a tick that are new
    fn expect(&mut self, tick: i32, events: &[Event]) -> Vec<Event> {
        if tick <= self.until {
            return vec![];
        }
        self.until = tick;
        let is_new = |e: &&Event| self.find(e, tick, AGAIN).is_none();
        let new: Vec<Event> = events.iter().filter(is_new).copied().collect();
        self.events.extend(new.iter().map(|e| (tick, *e)));
        new
    }

    /// Those of a tick that has arrived and were not expected
    fn arrive(&mut self, tick: i32, events: &[Event]) -> Vec<Event> {
        self.events.retain(|(t, _)| *t >= tick - LATE);
        let mut surprises = vec![];
        for event in events {
            match self.find(event, tick, LATE) {
                Some(i) => drop(self.events.remove(i)),
                None => surprises.push(*event),
            }
        }
        surprises
    }
}

impl Play {
    /// How a tee is at the time for which it is drawn
    pub(super) fn state(&self, id: usize) -> Option<State> {
        let (i, ..) = self.between(id)?;
        match i.checked_sub(2) {
            Some(i) => self.states.get(i)?.get(id)?.clone(),
            None => State::new(&self.game, id),
        }
    }

    fn show_events(&mut self, events: &[Event]) {
        for event in events {
            self.effects.happen(*event, Some(&self.game.collision));
            self.sounds.happen(event);
        }
    }

    pub(super) fn expect_events(&mut self, game: &Game) {
        let new = self.foretold.expect(game.tick, &game.events);
        self.show_events(&new);
    }

    pub(super) fn events_arrive(&mut self) {
        let events = std::mem::take(&mut self.game.events);
        let new = match self.together {
            Some(_) => self.foretold.arrive(self.game.tick, &events),
            None => events,
        };
        self.show_events(&new);
    }

    /// Switches to weapons that the own tees have got.
    pub(super) fn notice_weapons(&mut self, client: &mut Client) {
        for (tee, id) in self.ids.into_iter().enumerate() {
            let later = self.states.last().map(|s| s.get(id)?.as_ref());
            let info = later.map_or(self.game.tee(id), |s| s.map(|s| &s.tee));
            let has = info.map(|t| t.weapons.got);
            let had = std::mem::replace(&mut self.foretold.weapons[tee], has);
            let Some((had, has)) = had.zip(has) else {
                continue;
            };
            let is_new = |w: &&Weapon| has[**w as usize] && !had[**w as usize];
            let new = Weapon::ALL.iter().rev().find(is_new);
            if let Some(weapon) = new.filter(|w| **w != Weapon::Ninja) {
                client.picked_up(tee, *weapon);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use physics::{Sound, vec2};

    #[test]
    fn nothing_is_heard_twice() {
        let jump = |x: f32| Event::Sound(Sound::Jump, vec2(x, 0.0));
        let mut foretold = Foretold::default();
        assert_eq!(foretold.expect(5, &[jump(0.0)]), [jump(0.0)]);
        // The same tick with other keys, and the jump one tick later
        assert!(foretold.expect(5, &[jump(0.0)]).is_empty());
        assert!(foretold.expect(6, &[jump(8.0)]).is_empty());
        assert!(foretold.arrive(7, &[jump(10.0)]).is_empty());
        // Another one was not expected.
        assert_eq!(foretold.arrive(8, &[jump(20.0)]), [jump(20.0)]);
        // Something far away is not the same.
        assert_eq!(foretold.expect(9, &[jump(0.0)]), [jump(0.0)]);
        assert_eq!(foretold.arrive(9, &[jump(900.0)]), [jump(900.0)]);
    }
}
