//! Playing together: everybody computes the same game from the same inputs. One side decides about
//! their order with [`Step`]s, and a check tells whether a copy is still the same.

use crate::entities::Entities;
use crate::game::{Player, Timer};
use crate::{Game, Input, Vec2, World};
use serde::{Deserialize, Serialize};

/// What players do besides moving
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Act {
    Join,
    Leave,
    /// Without the slash, see [`Game::command`]
    Command(String),
    /// Somebody carries the tee with the mouse, or has let go of it.
    Carry {
        at: Vec2,
        velocity: Vec2,
    },
}

/// Everything that decides about one tick
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// The number of the tick after it
    pub tick: i32,
    pub acts: Vec<(u8, Act)>,
    /// Of those who press something else than before
    pub inputs: Vec<(u8, Input)>,
    /// From [`Game::check`] after some of the ticks
    pub check: Option<u64>,
}

#[derive(Serialize)]
struct Saved<'a> {
    tick: i32,
    world: &'a World,
    entities: &'a Entities,
    players: &'a [Option<Player>],
    order: &'a [usize],
    spawns: &'a [Vec<Vec2>; 3],
    timers: &'a [Timer],
}

#[derive(Deserialize)]
struct Loaded {
    tick: i32,
    world: World,
    entities: Entities,
    players: Vec<Option<Player>>,
    order: Vec<usize>,
    spawns: [Vec<Vec2>; 3],
    timers: Vec<Timer>,
}

impl Game {
    /// Everything except for the map
    pub fn save(&self) -> Vec<u8> {
        let saved = Saved {
            tick: self.tick,
            world: &self.world,
            entities: &self.entities,
            players: &self.players,
            order: &self.order,
            spawns: &self.spawns,
            timers: &self.timers,
        };
        postcard::to_stdvec(&saved).unwrap_or_default()
    }

    /// Continues from what [`Self::save`] gave for the same map. Returns whether it fits.
    pub fn load(&mut self, bytes: &[u8]) -> bool {
        let Ok(new) = postcard::from_bytes::<Loaded>(bytes) else {
            return false;
        };
        self.change_map_until(new.tick);
        let count = new.players.len();
        let is_alive = |id: &usize| {
            let player = new.players.get(*id).and_then(Option::as_ref);
            player.is_some_and(|p| p.tee.is_some()) && new.world.cores[*id].is_some()
        };
        let switchers = self.world.switchers.len();
        let fits = count == new.world.cores.len()
            && count <= crate::MAX_PLAYERS
            && new.world.switchers.len() == switchers
            && new.order.iter().all(is_alive)
            && new.timers.iter().all(|t| (t.number as usize) < switchers);
        if fits {
            self.tick = new.tick;
            self.world = new.world;
            self.entities = new.entities;
            self.players = new.players;
            self.order = new.order;
            self.spawns = new.spawns;
            self.timers = new.timers;
            self.events.clear();
        }
        fits
    }

    /// A number that is only the same if everything is.
    pub fn check(&self) -> u64 {
        // FNV-1a, which gives the same everywhere
        let mix = |sum: u64, byte: &u8| (sum ^ *byte as u64).wrapping_mul(0x100_0000_01b3);
        self.save().iter().fold(0xcbf2_9ce4_8422_2325, mix)
    }

    pub fn act(&mut self, id: usize, act: &Act) -> Option<String> {
        match act {
            Act::Join => self.join(id),
            Act::Leave => self.leave(id),
            Act::Command(text) => return self.command(id, text),
            Act::Carry { at, velocity } => self.carry_tee(id, *at, *velocity),
        }
        None
    }

    /// Plays one tick. Returns what the commands have answered.
    pub fn step(&mut self, step: &Step) -> Vec<(usize, String)> {
        let mut answers = vec![];
        for (id, act) in &step.acts {
            let answer = self.act(*id as usize, act);
            answers.extend(answer.map(|text| (*id as usize, text)));
        }
        for (id, input) in &step.inputs {
            self.set_input(*id as usize, *input);
        }
        self.tick();
        answers
    }
}

/// serde only knows short arrays.
pub(crate) mod teams {
    use crate::TEAMS;
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

    pub fn serialize<S: Serializer>(teams: &[bool; TEAMS], to: S) -> Result<S::Ok, S::Error> {
        teams[..].serialize(to)
    }

    pub fn deserialize<'a, D: Deserializer<'a>>(from: D) -> Result<[bool; TEAMS], D::Error> {
        let teams = Vec::<bool>::deserialize(from)?;
        teams.try_into().map_err(|_| D::Error::custom("teams"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_map;

    #[test]
    fn a_saved_game_continues_in_the_same_way() {
        let map = test_map::map([]);
        let mut a = Game::new(&map, [1, 2]).unwrap();
        a.add_spawn(crate::vec2(200.0, 200.0));
        let step = |tick, acts, inputs| Step {
            tick,
            acts,
            inputs,
            check: None,
        };
        a.step(&step(1, vec![(0, Act::Join), (1, Act::Join)], vec![]));
        a.step(&step(2, vec![(0, Act::Command("weapons".into()))], vec![]));
        let shoot = Input {
            direction: 1,
            wanted_weapon: 4,
            fire: 1,
            target: [50, -80],
            ..Input::default()
        };
        a.step(&step(3, vec![], vec![(0, shoot)]));
        for tick in 4..20 {
            a.step(&step(tick, vec![], vec![]));
        }
        // Who has spawned last moves first.
        assert_eq!(
            [0, 1, 2].map(|id| a.hook_rank(id)),
            [Some(1), Some(0), None]
        );
        let mut b = Game::new(&map, [3, 4]).unwrap();
        assert_ne!(a.check(), b.check());
        assert!(b.load(&a.save()));
        for tick in 20..200 {
            let emote = Act::Command(format!("emoticon {}", tick % 16));
            let next = step(tick, vec![(1, emote)], vec![]);
            assert_eq!(a.step(&next), b.step(&next));
            assert_eq!(a.check(), b.check());
        }
        assert!(!b.load(&[1, 2, 3]));
        assert_eq!(a.check(), b.check());
    }
}
