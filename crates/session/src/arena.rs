//! Testing the map together. The server plays the game itself and tells everybody the order of
//! inputs, so that they can compute the same. See `shared.rs` in the crate `physics`.

use crate::net::ToClient;
use ddmap::Map;
use physics::{Act, Event, Game, Input, NextMap, Seen, Step, TICKS_PER_SECOND, playable, vec2};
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
/// How many inputs of somebody the others get early in a tick
const MAX_EARLY: usize = 8;
const MAX_COMMAND: usize = 100;
/// Ticks between two checks whether everybody has the same game
const CHECK_INTERVAL: i32 = TICKS_PER_SECOND;
/// How long edits are collected before they get into the game
const COLLECT: Duration = Duration::from_millis(60);
/// How much earlier than needed everybody learns about a change of the map
const MARGIN: Duration = Duration::from_millis(120);
/// Nobody waits longer than that for a slow connection.
const MAX_LAG: Duration = Duration::from_millis(600);
/// How often somebody can ask for the whole game
const RESEND: Duration = Duration::from_millis(500);

/// More at the same time could not be told apart.
const MAX_EVENTS: usize = 64;

struct Member {
    client: u32,
    /// The inputs that are not used yet, by tick
    inputs: BTreeMap<i32, [Input; 2]>,
    last: [Input; 2],
    /// What the others were told last, and how often in this tick
    told: ([Input; 2], usize),
    acts: usize,
    /// When the whole game was sent
    sent: Instant,
    /// Where the tee goes as soon as there is one
    start: Option<[f32; 2]>,
}

pub(crate) struct Arena {
    game: Game,
    /// By their place, which decides about the ids of their tees: `2 * place` and one more for
    /// the dummy
    members: BTreeMap<u8, Member>,
    acts: Vec<(u8, Act)>,
    /// What has happened since somebody looked at it
    events: Vec<Event>,
    next: Instant,
    /// What the game has read of the map, or will have soon
    map: Map,
    /// When the map was changed after that
    changed: Option<Instant>,
    /// The change that is coming, and from which tick on it counts
    next_map: Option<(i32, NextMap)>,
    /// How long it takes to read the map
    reading: Duration,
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
        let start = Instant::now();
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
            events: vec![],
            next: Instant::now() + TICK,
            map: playable(map),
            changed: None,
            next_map: None,
            reading: start.elapsed(),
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

    pub fn join(&mut self, client: u32, start: Option<[f32; 2]>) {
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
            told: Default::default(),
            acts: 0,
            start,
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

    /// Returns what the others have to know about it before it happens.
    pub fn input(&mut self, client: u32, tick: i32, inputs: [Input; 2]) -> Option<ToClient> {
        let now = self.game.tick;
        let place = self.place(client)?;
        let member = self.members.get_mut(&place)?;
        // What comes too late still counts for the next tick.
        let tick = tick.max(now + 1);
        if tick > now + MAX_AHEAD {
            return None;
        }
        let inputs = inputs.map(limit);
        member.inputs.insert(tick, inputs);
        // The mouse moves all the time, which matters less.
        let target = Input::default().target;
        let keys = |inputs: [Input; 2]| inputs.map(|i| Input { target, ..i });
        if keys(member.told.0) == keys(inputs) || member.told.1 >= MAX_EARLY {
            return None;
        }
        member.told = (inputs, member.told.1 + 1);
        Some(ToClient::Early {
            place,
            tick,
            inputs,
        })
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
            Act::Carry { at, velocity } => [at.x, at.y, velocity.x, velocity.y]
                .iter()
                .all(|v| v.is_finite()),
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
    pub fn seen(&mut self) -> Seen {
        Seen {
            events: std::mem::take(&mut self.events),
            ..self.game.seen()
        }
    }

    /// Nobody watches at the moment.
    pub fn forget_events(&mut self) {
        self.events.clear();
    }

    pub fn map_changed(&mut self) {
        self.changed.get_or_insert(Instant::now());
    }

    /// Prepares the next change of the map, if there is one. Returns the tick from which on it
    /// counts, which is late enough for those whose messages need `lag` there and back: they play
    /// ahead by that time, and learn about it before they get there.
    pub fn plan_map(&mut self, map: &Map, lag: Duration) -> Option<i32> {
        if let Some((tick, next)) = &self.next_map {
            if self.game.tick < *tick {
                return None;
            }
            self.reading = next.duration().unwrap_or(self.reading);
            self.next_map = None;
        }
        self.changed.filter(|c| c.elapsed() >= COLLECT)?;
        self.changed = None;
        let new = playable(map);
        if new == self.map {
            return None;
        }
        self.map = new.clone();
        // Others can be slower, or busy with drawing it.
        let wait = lag.min(MAX_LAG) + MARGIN + self.reading * 2;
        let tick = self.game.tick + 1 + (wait.as_millis() / TICK.as_millis()) as i32;
        let next = NextMap::read(new);
        self.game.change_map_at(tick, next.clone());
        self.next_map = Some((tick, next));
        Some(tick)
    }

    /// Runs what is due. Fails if the physics cannot go on, which must not end the session.
    pub fn advance(&mut self) -> Result<Vec<Step>, ()> {
        catch_unwind(AssertUnwindSafe(|| self.run())).map_err(|_| ())
    }

    fn run(&mut self) -> Vec<Step> {
        let now = Instant::now();
        let mut steps = vec![];
        if now > self.next + TICK * MAX_BEHIND {
            self.next = now;
        }
        while self.next <= now {
            self.next += TICK;
            let tick = self.game.tick + 1;
            let mut inputs = vec![];
            for (place, member) in &mut self.members {
                (member.acts, member.told.1) = (0, 0);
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
            // Tees can only be moved once they are there.
            for (place, member) in &mut self.members {
                let id = place * 2;
                if self.game.tee(id as usize).is_some() {
                    if let Some([x, y]) = member.start.take() {
                        self.acts.push((id, Act::Command(format!("tc {x} {y}"))));
                    }
                }
            }
            if self.events.len() < MAX_EVENTS {
                self.events.extend_from_slice(&self.game.events);
            }
            if tick % CHECK_INTERVAL == 0 {
                step.check = Some(self.game.check());
            }
            steps.push(step);
        }
        steps
    }
}
