//! Testing the map together. The server plays the game itself and tells everybody the order of
//! inputs, so that they can compute the same. See `shared.rs` in the crate `physics`.

use crate::net::ToClient;
use ddmap::Map;
use physics::{Act, Game, Input, Seen, Step, TICKS_PER_SECOND, vec2};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(crate) const TICK: Duration = Duration::from_millis(1000 / TICKS_PER_SECOND as u64);
/// After a longer pause the game does not catch up.
const MAX_BEHIND: u32 = 10;
/// How far ahead inputs can be sent
const MAX_AHEAD: i32 = 150;
/// How many commands somebody can use in a tick, and how long they are
const MAX_ACTS: usize = 8;
const MAX_COMMAND: usize = 100;
/// Ticks between two checks whether everybody has the same game
const CHECK_INTERVAL: i32 = TICKS_PER_SECOND;
/// How long to wait before edits get into the game. They have to arrive everywhere.
const RELOAD: Duration = Duration::from_millis(400);
/// How often somebody can ask for the whole game
const RESEND: Duration = Duration::from_millis(500);

struct Member {
    client: u32,
    /// The inputs that are not used yet, by tick
    inputs: BTreeMap<i32, [Input; 2]>,
    last: [Input; 2],
    acts: usize,
    /// When the whole game was sent
    sent: Instant,
}

pub(crate) struct Arena {
    game: Game,
    /// By their place, which decides about the ids of their tees: `2 * place` and one more for
    /// the dummy
    members: BTreeMap<u8, Member>,
    acts: Vec<(u8, Act)>,
    next: Instant,
    /// When the map was changed, and from when on the game can follow
    changed: Option<Instant>,
    reload_from: Instant,
    /// The clock stops when this is gone.
    pub running: Arc<()>,
}

/// Who is in the game, by their place
pub type Players = Vec<(u8, u32)>;

fn limit(mut input: Input) -> Input {
    input.direction = input.direction.signum();
    input.target = input.target.map(|v| v.clamp(-100_000, 100_000));
    input
}

impl Arena {
    /// Fails if the map has no game layer. The place is for maps without a spawn point.
    pub fn new(map: &Map, seed: u64, spawn: [f32; 2]) -> Option<Self> {
        let create = || Game::new(map, [seed, seed.rotate_left(32)]);
        let mut game = catch_unwind(AssertUnwindSafe(create)).ok()??;
        if !game.has_spawn() {
            let [x, y] = spawn.map(|v| if v.is_finite() { v.round() } else { 0.0 });
            game.add_spawn(vec2(x, y));
        }
        Some(Self {
            game,
            members: BTreeMap::new(),
            acts: vec![],
            next: Instant::now() + TICK,
            changed: None,
            reload_from: Instant::now(),
            running: Arc::new(()),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    pub fn clients(&self) -> impl Iterator<Item = u32> {
        self.members.values().map(|m| m.client)
    }

    pub fn players(&self) -> Players {
        self.members.iter().map(|(p, m)| (*p, m.client)).collect()
    }

    fn place(&self, client: u32) -> Option<u8> {
        let mut members = self.members.iter();
        members.find(|(_, m)| m.client == client).map(|(p, _)| *p)
    }

    /// The whole game, for somebody who joins or whose game is different. Not too often.
    pub fn state(&mut self, client: u32) -> Option<ToClient> {
        let place = self.place(client)?;
        let member = self.members.get_mut(&place)?;
        if member.sent.elapsed() < RESEND {
            return None;
        }
        member.sent = Instant::now();
        Some(ToClient::Game {
            place,
            state: self.game.save(),
        })
    }

    pub fn join(&mut self, client: u32) {
        let is_free = |p: &u8| !self.members.contains_key(p);
        let limit = (physics::MAX_PLAYERS / 2) as u8;
        let free = (0..limit).find(is_free);
        let Some(place) = free.filter(|_| self.place(client).is_none()) else {
            return;
        };
        let member = Member {
            client,
            inputs: BTreeMap::new(),
            last: Default::default(),
            acts: 0,
            sent: Instant::now() - RESEND.min(Duration::from_millis(500)),
        };
        self.members.insert(place, member);
        self.acts.push((place * 2, Act::Join));
    }

    /// Returns whether they were in the game.
    pub fn leave(&mut self, client: u32) -> bool {
        let Some(place) = self.place(client) else {
            return false;
        };
        self.members.remove(&place);
        let ids = [place * 2, place * 2 + 1];
        self.acts.retain(|(id, _)| !ids.contains(id));
        self.acts.extend(ids.map(|id| (id, Act::Leave)));
        true
    }

    pub fn input(&mut self, client: u32, tick: i32, inputs: [Input; 2]) {
        let now = self.game.tick;
        let place = self.place(client);
        let Some(member) = place.and_then(|p| self.members.get_mut(&p)) else {
            return;
        };
        // What comes too late still counts for the next tick.
        let tick = tick.max(now + 1);
        if tick <= now + MAX_AHEAD {
            member.inputs.insert(tick, inputs.map(limit));
        }
    }

    pub fn act(&mut self, client: u32, is_dummy: bool, act: Act) {
        let Some(place) = self.place(client) else {
            return;
        };
        let Some(member) = self.members.get_mut(&place) else {
            return;
        };
        let allowed = match &act {
            Act::Command(text) => text.len() <= MAX_COMMAND,
            // The player itself is there as long as the client.
            Act::Join | Act::Leave => is_dummy,
        };
        if allowed && member.acts < MAX_ACTS {
            member.acts += 1;
            if act == Act::Join {
                member.last[1] = Input::default();
            }
            self.acts.push((place * 2 + is_dummy as u8, act));
        }
    }

    /// What those see who do not take part
    pub fn seen(&self) -> Seen {
        self.game.seen()
    }

    pub fn map_changed(&mut self) {
        self.changed.get_or_insert(Instant::now());
    }

    /// Runs what is due. Fails if the physics cannot go on, which must not end the session.
    pub fn advance(&mut self, map: &Map) -> Result<Vec<Step>, ()> {
        catch_unwind(AssertUnwindSafe(|| self.run(map))).map_err(|_| ())
    }

    fn run(&mut self, map: &Map) -> Vec<Step> {
        let now = Instant::now();
        let mut steps = vec![];
        if now > self.next + TICK * MAX_BEHIND {
            self.next = now;
        }
        let is_settled = self.changed.is_some_and(|c| c + RELOAD <= now);
        let mut reloaded = false;
        if is_settled && self.reload_from <= now {
            self.game.change_map(map);
            // Huge maps take longer, and nothing else happens meanwhile.
            self.reload_from = now + RELOAD.max(now.elapsed() * 20);
            (self.changed, reloaded) = (None, true);
        }
        while self.next <= now {
            self.next += TICK;
            let tick = self.game.tick + 1;
            let mut inputs = vec![];
            for (place, member) in &mut self.members {
                member.acts = 0;
                let later = member.inputs.split_off(&(tick + 1));
                let due = std::mem::replace(&mut member.inputs, later);
                let Some((_, new)) = due.last_key_value() else {
                    continue;
                };
                for i in 0..2 {
                    if new[i] != member.last[i] {
                        inputs.push((place * 2 + i as u8, new[i]));
                    }
                }
                member.last = *new;
            }
            let mut step = Step {
                tick,
                acts: std::mem::take(&mut self.acts),
                inputs,
                check: None,
            };
            self.game.step(&step);
            if tick % CHECK_INTERVAL == 0 || std::mem::take(&mut reloaded) {
                step.check = Some(self.game.check());
            }
            steps.push(step);
        }
        steps
    }
}
