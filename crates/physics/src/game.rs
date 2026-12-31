use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

use crate::entities::{Entities, Event, Sound};
use crate::math::{atan, cos, ln, round, sin};
use crate::practice::{Emotes, Rescue};
use crate::quads::Quads;
use crate::spectate::{Away, Pause};
use crate::zones::QuadState;
use crate::{
    Collision, Core, HookState, Input, Restrictions, SIZE, Settings, SwitchTile, TEAMS,
    TICKS_PER_SECOND, Vec2, Weapon, Weapons, World, tile, vec2,
};
use ddmap::Map;
use std::sync::Arc;

/// How far a tee got in the race
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Race {
    #[default]
    Waiting,
    Started {
        tick: i32,
    },
    Finished {
        ticks: i32,
    },
}

/// Everything about a tee that is alive, except for its [`Core`]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tee {
    /// Where it was after the last tick. Teleporters only move the core at first.
    pub position: Vec2,
    pub(crate) previous: Vec2,
    pub race: Race,
    /// Ticks until it can move again
    pub freeze_ticks: i32,
    pub(crate) freeze_start: i32,
    pub deep_frozen: bool,
    pub live_frozen: bool,
    /// Only by a command: it cannot be frozen, and neither death tiles nor teleporters work. Deep
    /// and live freeze from before only pause.
    pub invincible: bool,
    pub endless_hook: bool,
    pub endless_jump: bool,
    /// The last one it went through, or 0
    pub tele_checkpoint: u8,
    pub tune_zone: u8,
    pub weapons: Weapons,
    /// Until when it looks hurt
    pub pain_until: i32,
    pub(crate) restrictions: Restrictions,
    refilled_jumps: bool,
    got_penalty: bool,
    got_bonus: bool,
    /// Finished without any time in between, after which a solo team cannot finish anymore
    cannot_finish: bool,
    pub(crate) quads: QuadState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Player {
    pub(crate) input: Input,
    team: usize,
    pub(crate) tee: Option<Tee>,
    /// Where the player looks at, which stays after dying
    tune_zone: u8,
    /// Of the last two times
    died: [i32; 2],
    pub(crate) spawning: bool,
    pub(crate) emotes: Emotes,
    pub(crate) rescue: Rescue,
    pub(crate) pause: Pause,
    pub(crate) away: Option<Box<Away>>,
}

/// What a switch with a timer changes to when the time is over
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Timer {
    pub(crate) number: u8,
    team: usize,
    end: i32,
    active: bool,
}

/// A map with players in it. Copies are cheap, to try out what will happen.
#[derive(Debug, Clone)]
pub struct Game {
    pub collision: Arc<Collision>,
    pub settings: Arc<Settings>,
    pub world: World,
    pub tick: i32,
    pub entities: Entities,
    /// How the entities are at the start
    placed: Arc<Entities>,
    /// What happened in the last tick
    pub events: Vec<Event>,
    pub(crate) players: Vec<Option<Player>>,
    /// Who is alive, in the order in which they move: the last to spawn is the first.
    pub(crate) order: Vec<usize>,
    /// For the default, red and blue team
    pub(crate) spawns: [Vec<Vec2>; 3],
    pub(crate) timers: Vec<Timer>,
    /// A changed version of the map, and the tick from which on it is played
    pub(crate) next_map: Option<(i32, crate::NextMap)>,
}

impl Game {
    /// Fails for a map without a game layer.
    pub fn new(map: &Map, seed: [u64; 2]) -> Option<Self> {
        let mut collision = Collision::new(map)?;
        let mut settings = Settings::new(map);
        collision.rules.old_teleport_hook = settings.old_teleport_hook;
        for i in 0..collision.tile_count() {
            settings.apply_tile(collision.game_tile(i).index);
            settings.apply_tile(collision.front_tile(i).index);
        }
        collision.quads = Quads::new(map, settings.quads);
        let mut spawns: [Vec<Vec2>; 3] = Default::default();
        for (entity, i) in collision.entities() {
            if let Some(team) = tile::SPAWNS.iter().position(|s| *s == entity) {
                spawns[team].push(collision.middle(i));
            }
        }
        let world = World::new(&collision, seed);
        let entities = Entities::new(&collision);
        let mut new = Self {
            collision: Arc::new(collision),
            settings: Arc::new(settings),
            world,
            tick: 0,
            placed: Arc::new(entities.clone()),
            entities,
            events: Vec::new(),
            players: Vec::new(),
            order: Vec::new(),
            spawns,
            timers: Vec::new(),
            next_map: None,
        };
        for team in 0..TEAMS {
            new.reset_switches(team);
        }
        Some(new)
    }

    /// Continues in a changed version of the map. Everybody stays where they are.
    pub fn change_map(&mut self, map: &Map) {
        if let Some(new) = Self::new(map, [0; 2]) {
            self.continue_in(new);
        }
    }

    pub(crate) fn continue_in(&mut self, new: Self) {
        let old = std::mem::replace(self, new);
        self.next_map = old.next_map;
        self.world.prng = old.world.prng;
        self.world.cores = old.world.cores;
        let switchers = self.world.switchers.iter_mut();
        for (new, old) in switchers.zip(old.world.switchers) {
            *new = old;
        }
        let count = self.world.switchers.len();
        self.entities.continue_from(old.entities, &old.placed);
        self.timers = old.timers;
        self.timers.retain(|t| (t.number as usize) < count);
        (self.tick, self.players, self.order) = (old.tick, old.players, old.order);
        if !self.has_spawn() {
            self.spawns = old.spawns;
        }
    }

    pub fn has_spawn(&self) -> bool {
        self.spawns.iter().any(|s| !s.is_empty())
    }

    /// Adds a spawn point, for maps that have none yet.
    pub fn add_spawn(&mut self, at: Vec2) {
        self.spawns[0].push(at);
    }

    /// Adds a player, who spawns in the next tick.
    pub fn join(&mut self, id: usize) {
        if self.players.len() <= id {
            self.players.resize_with(id + 1, || None);
            self.world.cores.resize_with(id + 1, || None);
        }
        self.leave(id);
        self.players[id] = Some(Player {
            input: Input::default(),
            team: 0,
            tee: None,
            tune_zone: 0,
            died: [self.tick; 2],
            spawning: true,
            emotes: Emotes::default(),
            rescue: Rescue::default(),
            pause: Pause::default(),
            away: None,
        });
    }

    pub fn leave(&mut self, id: usize) {
        if let Some(player) = self.players.get_mut(id) {
            *player = None;
            self.world.cores[id] = None;
            self.order.retain(|i| *i != id);
        }
    }

    pub fn set_input(&mut self, id: usize, mut input: Input) {
        if input.target == [0, 0] {
            input.target[1] = -1;
        }
        if let Some(Some(player)) = self.players.get_mut(id) {
            player.input = input;
        }
    }

    /// The player gives up and spawns again at once.
    pub fn kill(&mut self, id: usize) {
        if self.tee(id).is_some() {
            self.die(id);
            if let Some(player) = &mut self.players[id] {
                player.spawning = true;
            }
        }
    }

    pub fn tee(&self, id: usize) -> Option<&Tee> {
        self.players.get(id)?.as_ref()?.tee.as_ref()
    }

    pub(crate) fn tee_mut(&mut self, id: usize) -> Option<&mut Tee> {
        self.players.get_mut(id)?.as_mut()?.tee.as_mut()
    }

    pub fn core(&self, id: usize) -> Option<&Core> {
        self.world.cores.get(id)?.as_ref()
    }

    pub(crate) fn both(&mut self, id: usize) -> Option<(&mut Tee, &mut Core)> {
        let tee = self.players.get_mut(id)?.as_mut()?.tee.as_mut()?;
        Some((tee, self.world.cores.get_mut(id)?.as_mut()?))
    }

    pub(crate) fn has_player(&self, id: usize) -> bool {
        self.players.get(id).is_some_and(Option::is_some)
    }

    /// Of two tees, the one with the higher number has the strong hook, as `m_StrongWeakId` in DDNet.
    pub fn hook_rank(&self, id: usize) -> Option<usize> {
        self.order.iter().position(|i| *i == id)
    }

    pub fn team(&self, id: usize) -> usize {
        let player = self.players.get(id).and_then(Option::as_ref);
        player.map_or(0, |p| p.team)
    }

    pub(crate) fn view_tune_zone(&self, id: usize) -> u8 {
        let player = self.players.get(id).and_then(Option::as_ref);
        player.map_or(0, |p| p.tune_zone)
    }

    pub(crate) fn is_solo(&self, id: usize) -> bool {
        self.core(id).is_some_and(|c| c.solo)
    }

    /// Whether two players can affect each other
    pub fn can_collide(&self, a: usize, b: usize) -> bool {
        a == b || !self.is_solo(a) && !self.is_solo(b) && self.team(a) == self.team(b)
    }

    pub fn is_switch_active(&self, number: u8, team: usize) -> bool {
        let switcher = self.world.switchers.get(number as usize);
        switcher.is_some_and(|s| s.active[team])
    }

    /// Changes the speed of a tee, as far as stoppers let it.
    pub(crate) fn push_tee(&mut self, id: usize, force: Vec2, hurts: bool) {
        let tick = self.tick;
        if let Some((tee, core)) = self.both(id) {
            core.velocity = tee.restrictions.clamp(core.velocity + force);
            if hurts {
                tee.pain_until = tick + TICKS_PER_SECOND / 2;
            }
        }
    }

    pub(crate) fn freeze(&mut self, id: usize) {
        let (tick, seconds) = (self.tick, self.settings.freeze_seconds);
        if let Some(tee) = self.tee_mut(id) {
            tee.freeze(tick, seconds);
        }
    }

    pub(crate) fn unfreeze(&mut self, id: usize) {
        if let Some(tee) = self.tee_mut(id) {
            tee.unfreeze();
        }
    }

    pub fn tick(&mut self) {
        self.change_map_until(self.tick + 1);
        self.events.clear();
        let weapons = |game: &Self| -> Vec<_> {
            let ids = 0..game.players.len();
            ids.map(|id| game.tee(id).map(|t| t.weapons.active))
                .collect()
        };
        let before = weapons(self);
        for id in 0..self.players.len() {
            self.take_input(id);
        }
        self.tick += 1;
        self.tick_quads();
        self.tick_projectiles();
        self.tick_lasers();
        self.tick_pickups();
        let order = self.order.clone();
        if self.settings.no_weak_hook {
            for id in &order {
                self.prepare(*id);
                self.world.tick_core(*id, &self.collision);
            }
        }
        for id in order {
            if !self.settings.no_weak_hook {
                self.prepare(id);
                self.world.tick_core(id, &self.collision);
            }
            self.world.tick_deferred(id);
            self.after_core(id);
        }
        let mut starts = vec![];
        for id in self.order.clone() {
            starts.extend(self.core(id).map(|c| (id, c.position)));
            self.world.advance(id, &self.collision);
            if let Some((tee, core)) = self.both(id) {
                tee.position = core.position;
            }
        }
        self.remove_gone();
        self.touch_quads(starts);
        for id in 0..self.players.len() {
            self.respawn(id);
            let zone = self.tee(id).map(|t| self.collision.tune_zone(t.position));
            if let (Some(zone), Some(player)) = (zone, &mut self.players[id]) {
                player.tune_zone = zone;
            }
        }
        self.finish_timers();
        for (id, before) in before.into_iter().enumerate() {
            let Some((before, tee)) = before.zip(self.tee(id)) else {
                continue;
            };
            let now = tee.weapons.active;
            if now != before && ![before, now].contains(&Weapon::Ninja) {
                let event = Event::Sound(Sound::Switch, tee.position);
                self.events.push(event);
            }
        }
        self.send_spectators_away();
        for id in 0..self.players.len() {
            self.save_safe_place(id);
        }
    }

    /// Applies what limits the input, and the tune zone.
    fn prepare(&mut self, id: usize) {
        let Some(Some(player)) = self.players.get_mut(id) else {
            return;
        };
        let mut input = player.input;
        let Some(tee) = &mut player.tee else {
            return;
        };
        tee.weapons.wanted = input.wanted_weapon;
        if tee.live_frozen && !tee.invincible {
            input.direction = 0;
            input.jump = false;
        }
        if tee.freeze_ticks > 0 {
            if tee.freeze_ticks % TICKS_PER_SECOND == TICKS_PER_SECOND - 1 {
                let seconds = (tee.freeze_ticks + 1) / TICKS_PER_SECOND;
                self.events.push(Event::Freezing(tee.position, seconds));
            }
            tee.freeze_ticks -= 1;
            input = Input {
                target: input.target,
                ..Input::default()
            };
            if tee.freeze_ticks == 1 {
                tee.unfreeze();
            }
        }
        tee.tune_zone = self.collision.tune_zone(tee.position);
        if let Some(core) = &mut self.world.cores[id] {
            core.tuning = self.settings.tunings[tee.tune_zone as usize].clone();
            core.input = input;
        }
    }

    /// What can be heard and seen of the movement
    fn note_core(&mut self, id: usize) {
        let Some(core) = self.core(id) else { return };
        let (at, happened) = (core.position, core.triggered);
        let sounds = [
            (happened.ground_jump, Sound::Jump),
            (happened.hook_attach_player, Sound::HookPlayer),
            (happened.hook_attach_ground, Sound::HookGround),
            (happened.hook_hit_nohook, Sound::HookNothing),
        ];
        let sounds = sounds.into_iter().filter(|s| s.0);
        self.events.extend(sounds.map(|s| Event::Sound(s.1, at)));
        if happened.air_jump {
            self.events.push(Event::AirJump(at));
        }
    }

    fn after_core(&mut self, id: usize) {
        self.note_core(id);
        self.handle_weapons(id);
        let (tick, seconds) = (self.tick, self.settings.freeze_seconds);
        let Some((tee, core)) = self.both(id) else {
            return;
        };
        if tee.endless_hook {
            core.hook_tick = 0;
        }
        tee.weapons.was_frozen = false;
        if tee.deep_frozen {
            tee.freeze(tick, seconds);
        }
        // Tiles can change this afterwards.
        if core.jumps == -1 || core.jumps == 0 || core.jumps == 1 && core.jumped > 0 {
            core.jumped |= 2;
        } else if core.jumped_total < core.jumps - 1 && core.jumped > 1 {
            core.jumped = 1;
        }
        if tee.endless_jump && core.jumped > 1 {
            core.jumped = 1;
        }

        let (position, previous) = (tee.position, tee.previous);
        let survives = tee.invincible && !self.is_outside(position);
        if !survives && self.is_deadly(position) {
            return self.die(id);
        }
        let here = self.collision.active_tile_at(position);
        if let Some(i) = here {
            self.speed_up(id, i);
        }
        // A fast tee must not skip tiles.
        let tiles = self.collision.active_tiles_between(previous, position);
        let last = tiles.last().copied().or(here);
        if tiles.is_empty() {
            self.touch(id, here);
        }
        for i in tiles {
            self.touch(id, Some(i));
        }
        if self.collision.quads.exist() {
            self.note_tiles(id, last);
        }
        let mut from = None;
        if let Some((tee, core)) = self.both(id) {
            if let Some((to, keeps_speed)) = tee.weapons.teleport.take() {
                from = Some(tee.position);
                core.position = to;
                core.teleports = core.teleports.wrapping_add(1);
                if !keeps_speed {
                    core.velocity = Vec2::ZERO;
                }
            }
            tee.previous = core.position;
        }
        if let Some(from) = from {
            self.events.push(Event::Gone(id, from));
            if let Some(core) = self.core(id) {
                let event = Event::Sound(Sound::Teleport, core.position);
                self.events.push(event);
            }
        }
    }

    /// What the quads have to know about the tiles that a tee was on.
    fn note_tiles(&mut self, id: usize, last: Option<usize>) {
        let collision = self.collision.clone();
        let Some(tee) = self.tee_mut(id) else { return };
        let i = collision.tile_below(tee.position);
        let here = [
            collision.game_tile(i).index,
            collision.front_tile(i).index,
            collision.switch_tile(i).kind,
        ];
        let freezes = [tile::FREEZE, tile::DEEP_FREEZE, tile::LIVE_FREEZE];
        let on_freeze = here.iter().any(|t| freezes.contains(t));
        let on_unfreeze = last.is_some_and(|i| {
            let tiles = [collision.game_tile(i), collision.front_tile(i)];
            tiles.iter().any(|t| t.index == tile::UNFREEZE)
        });
        tee.quads.stands_on(on_freeze, on_unfreeze);
    }

    pub(crate) fn go_to_checkpoint(&mut self, id: usize) {
        self.teleport(id, tile::TELE_CHECK_IN_EVIL, 0);
    }

    /// Far away from the map
    pub(crate) fn is_outside(&self, at: Vec2) -> bool {
        let is_outside = |at: f32, size: i32| !(-200..=size + 200).contains(&(round(at) / 32));
        is_outside(at.x, self.collision.width()) || is_outside(at.y, self.collision.height())
    }

    pub(crate) fn is_deadly(&self, at: Vec2) -> bool {
        let deadly = |i| {
            self.collision.game_tile(i).index == tile::DEATH
                || self.collision.front_tile(i).index == tile::DEATH
        };
        self.corners(at).into_iter().any(deadly) || self.is_outside(at)
    }

    fn corners(&self, at: Vec2) -> [usize; 4] {
        let d = SIZE / 3.0;
        [(d, -d), (d, d), (-d, -d), (-d, d)]
            .map(|(x, y)| self.collision.tile_at(vec2(at.x + x, at.y + y)))
    }

    fn speed_up(&mut self, id: usize, i: usize) {
        let speedup = self.collision.speedup_tile(i);
        if speedup.force == 0 {
            return;
        }
        let Some(tune_zone) = self.tee(id).map(|t| t.tune_zone) else {
            return;
        };
        let t = &self.settings.tunings[tune_zone as usize];
        let ramp = t.velramp_range / (50.0 * ln(t.velramp_curvature.max(1.01)));
        let default_max = ramp.max(t.velramp_start / 50.0);
        let Some((tee, core)) = self.both(id) else {
            return;
        };
        let angle = speedup.angle as f32 * (PI / 180.0);
        let direction = vec2(cos(angle), sin(angle));
        let force = speedup.force as f32;
        let mut max_speed = speedup.max_speed as i32;
        if speedup.kind == tile::SPEED_BOOST_OLD {
            if speedup.force == 255 && max_speed != 0 {
                core.velocity = direction * (max_speed / 5) as f32;
                return;
            }
            let mut amount = force;
            if max_speed > 0 {
                max_speed = max_speed.max(5);
                let speed = (core.velocity.x as f64).powi(2) + (core.velocity.y as f64).powi(2);
                let difference = old_angle(direction) - old_angle(core.velocity);
                let left = max_speed as f32 / 5.0 - cos(difference) * speed.sqrt() as f32;
                // A tee that stands still has no angle, so this is not a number.
                let exceeds = !left.is_nan() && (left as i32).abs() > speedup.force as i32;
                amount = match exceeds {
                    true if left > 0.0000001 => force,
                    true => -force,
                    false => left,
                };
            }
            core.velocity = tee.restrictions.clamp(core.velocity + direction * amount);
        } else if speedup.kind == tile::SPEED_BOOST {
            const SCALE: f32 = 5.0;
            if max_speed == 0 {
                max_speed = (default_max * SCALE) as i32;
            }
            let current = direction.dot(core.velocity);
            let max = max_speed as f32 / SCALE;
            let amount = match current + force > max {
                true => max - current,
                false => force,
            };
            core.velocity = tee.restrictions.clamp(core.velocity + direction * amount);
        }
    }

    /// Everything that a tile does to a tee, or what ends without one
    fn touch(&mut self, id: usize, i: Option<usize>) {
        let (tick, seconds) = (self.tick, self.settings.freeze_seconds);
        let Some(team) = self.players[id].as_ref().map(|p| p.team) else {
            return;
        };
        let Some(position) = self.tee(id).map(|t| t.position) else {
            return;
        };
        let restrictions = self.restrictions(team, position, i);
        let Some(tee) = self.tee_mut(id) else {
            return;
        };
        tee.restrictions = restrictions;
        let Some(i) = i else {
            tee.refilled_jumps = false;
            tee.got_penalty = false;
            tee.got_bonus = false;
            return;
        };

        let tele = self.collision.tele_tile(i);
        let tiles = [
            self.collision.game_tile(i).index,
            self.collision.front_tile(i).index,
        ];
        self.race(id, position, tiles);
        let Some((tee, core)) = self.both(id) else {
            return;
        };
        if tele.kind == tile::TELE_CHECK && tele.number != 0 {
            tee.tele_checkpoint = tele.number;
        }

        let on = |index| tiles.contains(&index);
        // The front layer can have the opposite tile. Then some of them turn it on, others toggle it.
        let set = |flag: &mut bool, enable, disable| *flag = on(enable) || *flag && !on(disable);
        let toggle = |flag: &mut bool, enable, disable| {
            *flag = if *flag { !on(disable) } else { on(enable) };
        };
        toggle(&mut core.solo, tile::SOLO_ENABLE, tile::SOLO_DISABLE);
        if on(tile::FREEZE) && !tee.deep_frozen && !tee.invincible {
            tee.freeze(tick, seconds);
        } else if on(tile::UNFREEZE) && !tee.deep_frozen {
            tee.unfreeze();
        }
        if !tee.invincible {
            toggle(&mut tee.deep_frozen, tile::DEEP_FREEZE, tile::DEEP_UNFREEZE);
            set(&mut tee.live_frozen, tile::LIVE_FREEZE, tile::LIVE_UNFREEZE);
        }
        let [enable, disable] = [tile::ENDLESS_HOOK_ENABLE, tile::ENDLESS_HOOK_DISABLE];
        set(&mut tee.endless_hook, enable, disable);
        let [enable, disable] = [tile::COLLISION_DISABLE, tile::COLLISION_ENABLE];
        toggle(&mut core.collision_disabled, enable, disable);
        let [enable, disable] = [tile::HOOKING_DISABLE, tile::HOOKING_ENABLE];
        toggle(&mut core.hook_hit_disabled, enable, disable);
        let [enable, disable] = [tile::ENDLESS_JUMP_ENABLE, tile::ENDLESS_JUMP_DISABLE];
        toggle(&mut tee.endless_jump, enable, disable);

        if on(tile::WALLJUMP) && core.velocity.y > 0.0 && core.colliding != 0 && core.left_wall {
            core.left_wall = false;
            core.jumped_total = (core.jumps - 2).max(0);
            core.jumped = 1;
        }
        tee.weapons.touch(on);
        if !on(tile::REFILL_JUMPS) {
            tee.refilled_jumps = false;
        } else if !tee.refilled_jumps {
            tee.refilled_jumps = true;
            core.jumped = 0;
            core.jumped_total = 0;
        }
        if core.velocity.y > 0.0 && restrictions.has(Restrictions::DOWN) {
            core.jumped = 0;
            core.jumped_total = 0;
        }
        core.velocity = restrictions.clamp(core.velocity);

        self.touch_switch(id, team, self.collision.switch_tile(i));
        if self.tee(id).is_some_and(|t| !t.invincible) {
            self.teleport(id, tele.kind, tele.number);
        }
    }

    fn restrictions(&self, team: usize, at: Vec2, center: Option<usize>) -> Restrictions {
        let is_active = |number: u8| {
            let switcher = self.world.switchers.get(number as usize);
            switcher.is_some_and(|s| s.active[team])
        };
        self.collision
            .restrictions(Some(&is_active), at, 18.0, center)
    }

    fn race(&mut self, id: usize, at: Vec2, tiles: [u8; 2]) {
        let corners = self.corners(at);
        let touches = |index| {
            tiles.contains(&index)
                || corners.iter().any(|i| {
                    self.collision.game_tile(*i).index == index
                        || self.collision.front_tile(*i).index == index
                })
        };
        let [start, finish] = [touches(tile::START), touches(tile::FINISH)];
        let (tick, once) = (self.tick, self.settings.forced_solo);
        let resets = self.settings.reset_pickups;
        let Some(tee) = self.tee_mut(id) else {
            return;
        };
        if start && resets {
            tee.weapons.reset();
        }
        match tee.race {
            // Who starts at this moment cannot finish at the same time.
            _ if start && (!once || tee.race == Race::Waiting) => {
                tee.race = Race::Started { tick };
            }
            Race::Started { tick: start } if finish && once && tick <= start => {
                tee.cannot_finish = true;
            }
            Race::Started { tick: start } if finish && tick > start && !tee.cannot_finish => {
                tee.race = Race::Finished {
                    ticks: tick - start,
                };
                self.events.push(Event::Finish(at));
            }
            _ => {}
        }
    }

    fn touch_switch(&mut self, id: usize, team: usize, switch: SwitchTile) {
        let SwitchTile {
            kind,
            number,
            delay,
            ..
        } = switch;
        let tick = self.tick;
        let is_active = number == 0 || self.is_switch_active(number, team);
        let freezes = is_active && self.tee(id).is_some_and(|t| !t.invincible);

        let opens = [tile::SWITCH_OPEN, tile::SWITCH_TIMED_OPEN].contains(&kind);
        let closes = [tile::SWITCH_CLOSE, tile::SWITCH_TIMED_CLOSE].contains(&kind);
        if (opens || closes) && number > 0 {
            let is_timed = [tile::SWITCH_TIMED_OPEN, tile::SWITCH_TIMED_CLOSE].contains(&kind);
            self.set_switch(number, team, opens, is_timed.then_some(delay as i32));
        }

        let Some((tee, core)) = self.both(id) else {
            return;
        };
        let time = (delay as i32 * 60 + number as i32) * TICKS_PER_SECOND;
        match kind {
            tile::FREEZE if freezes => {
                tee.freeze(tick, delay as i32);
            }
            tile::DEEP_FREEZE if freezes => tee.deep_frozen = true,
            tile::DEEP_UNFREEZE if freezes => tee.deep_frozen = false,
            tile::LIVE_FREEZE if freezes => tee.live_frozen = true,
            tile::LIVE_UNFREEZE if freezes => tee.live_frozen = false,
            tile::HIT_ENABLE | tile::HIT_DISABLE => tee.weapons.touch_hit_tile(kind, delay),
            tile::JUMP => core.jumps = if delay == 255 { -1 } else { delay as i32 },
            tile::ADD_TIME if !tee.got_penalty => tee.shift_start(-time, tick),
            tile::SUBTRACT_TIME if !tee.got_bonus => tee.shift_start(time, tick),
            _ => {}
        }
        tee.got_penalty = kind == tile::ADD_TIME;
        tee.got_bonus = kind == tile::SUBTRACT_TIME;
    }

    /// Turns a switch on or off, and back again after some seconds.
    pub(crate) fn set_switch(
        &mut self,
        number: u8,
        team: usize,
        active: bool,
        seconds: Option<i32>,
    ) {
        self.timers.retain(|t| (t.number, t.team) != (number, team));
        if let Some(seconds) = seconds {
            self.timers.push(Timer {
                number,
                team,
                end: self.tick + 1 + seconds * TICKS_PER_SECOND,
                active: !active,
            });
        }
        self.world.switchers[number as usize].active[team] = active;
    }

    fn teleport(&mut self, id: usize, kind: u8, number: u8) {
        let hold = self.settings.hold_hook_when_teleported;
        let old = self.settings.old_teleport_hook || self.settings.old_teleport_weapons;
        let checkpoint = self.tee(id).map_or(0, |t| t.tele_checkpoint);
        let (to, stops, releases) = match kind {
            tile::TELE_IN if !old => (self.exit(number), false, !hold),
            tile::TELE_IN_EVIL => (self.exit(number), !old, !old && !hold),
            tile::TELE_CHECK_IN | tile::TELE_CHECK_IN_EVIL => {
                // Without an exit for this checkpoint, an earlier one is used.
                let numbers = (1..=checkpoint).rev();
                let outs = numbers.map(|n| self.collision.tele_check_outs(n));
                let to = match outs.into_iter().find(|o| !o.is_empty()) {
                    Some(outs) => Some(outs[self.world.prng.below(outs.len())]),
                    None => self.find_spawn(id),
                };
                (to, kind == tile::TELE_CHECK_IN_EVIL, !hold)
            }
            _ => return,
        };
        let (Some(to), Some(core)) = (to, &mut self.world.cores[id]) else {
            return;
        };
        core.position = to;
        core.teleports = core.teleports.wrapping_add(1);
        let loses_weapons = self.settings.lose_weapons_when_teleported
            && (kind == tile::TELE_IN || kind == tile::TELE_IN_EVIL && !old);
        if let (true, Some(Some(player))) = (loses_weapons, self.players.get_mut(id)) {
            player.tee.iter_mut().for_each(|t| t.weapons.reset());
        }
        if stops {
            core.velocity = Vec2::ZERO;
        }
        if !releases {
            return;
        }
        drop_hook(core);
        core.hook_position = core.position;
        if stops {
            let cores = self.world.cores.iter_mut().flatten();
            cores
                .filter(|c| c.hooked_player == Some(id))
                .for_each(drop_hook);
        }
    }

    pub(crate) fn exit(&mut self, number: u8) -> Option<Vec2> {
        let outs = self.collision.tele_outs(number);
        let chosen = self.world.prng.below(outs.len());
        outs.get(chosen).copied()
    }

    pub(crate) fn die(&mut self, id: usize) {
        self.order.retain(|i| *i != id);
        self.world.cores[id] = None;
        if let Some(position) = self.tee(id).map(|t| t.position) {
            self.events.push(Event::Gone(id, position));
            self.events.push(Event::Sound(Sound::Die, position));
        }
        let Some(player) = &mut self.players[id] else {
            return;
        };
        player.tee = None;
        player.rescue.die();
        player.emotes = Emotes::default();
        player.died = [player.died[1], self.tick];
        let team = player.team;
        if self.settings.forced_solo {
            self.reset_switches(team);
        }
    }

    fn reset_switches(&mut self, team: usize) {
        self.timers.retain(|t| t.team != team);
        for (number, switcher) in self.world.switchers.iter_mut().enumerate() {
            let open = &self.settings.open_switches;
            switcher.active[team] = !open.iter().any(|n| *n as usize == number);
        }
    }

    fn respawn(&mut self, id: usize) {
        let tick = self.tick;
        let Some(player) = &mut self.players[id] else {
            return;
        };
        if player.away.is_some() {
            return;
        }
        // Dying over and over again has to wait. Who died in this tick is not gone yet.
        let [before, last] = player.died;
        let earliest = last.max(before + 3 * TICKS_PER_SECOND) + 2;
        player.spawning |= player.tee.is_none() && earliest <= tick;
        if player.tee.is_some() || !player.spawning {
            return;
        }
        let Some(at) = self.find_spawn(id) else {
            return;
        };
        self.events.push(Event::Spawn(at));
        let (forced_solo, hits) = (self.settings.forced_solo, self.settings.hit);
        let tune_zone = self.collision.tune_zone(at);
        let mut core = Core::new(at);
        core.tuning = self.settings.tunings[tune_zone as usize].clone();
        core.solo = forced_solo;
        if let Some(player) = &mut self.players[id] {
            if forced_solo {
                player.team = id;
            }
            core.team = player.team;
            player.spawning = false;
            player.tee = Some(Tee {
                position: at,
                previous: at,
                race: Race::Waiting,
                freeze_ticks: 0,
                freeze_start: 0,
                deep_frozen: false,
                live_frozen: false,
                invincible: false,
                endless_hook: self.settings.endless_hook,
                endless_jump: false,
                tele_checkpoint: 0,
                tune_zone,
                weapons: Weapons::new(player.input, hits),
                pain_until: -1,
                restrictions: Restrictions::NONE,
                refilled_jumps: false,
                got_penalty: false,
                got_bonus: false,
                cannot_finish: false,
                quads: QuadState::default(),
            });
        }
        self.world.cores[id] = Some(core);
        self.order.insert(0, id);
    }

    /// The free spawn point that is the furthest away from others
    fn find_spawn(&self, id: usize) -> Option<Vec2> {
        let own = self.core(id);
        let team = self.players[id].as_ref().map_or(0, |p| p.team);
        // This includes the tee itself if it is still alive.
        let others: Vec<_> = self
            .order
            .iter()
            .filter_map(|i| Some((*i, self.tee(*i)?.position, self.core(*i)?)))
            .filter(|(i, _, core)| {
                let solo = core.solo || own.is_some_and(|o| o.solo);
                if solo { *i == id } else { core.team == team }
            })
            .collect();
        let collides = self.settings.tunings[0].player_collision != 0.0;
        let avoids = collides && own.is_none_or(|o| !o.collision_disabled);

        let free_near = |spawn: Vec2| {
            let close: Vec<_> = self
                .order
                .iter()
                .filter_map(|i| self.tee(*i))
                .filter(|t| t.position.distance(spawn) < 64.0 + SIZE)
                .collect();
            let offsets = [(0, 0), (-1, 0), (0, -1), (1, 0), (0, 1)];
            let mut places = offsets
                .into_iter()
                .map(|(x, y)| spawn + vec2(x as f32, y as f32) * 32.0);
            places.find(|at| {
                let taken = || {
                    others
                        .iter()
                        .any(|(_, p, c)| !c.collision_disabled && p.distance(*at) <= SIZE)
                };
                !avoids || close.is_empty() || !self.collision.is_solid(*at) && !taken()
            })
        };
        let score = |at: Vec2| {
            others.iter().fold(0.0, |sum, (_, p, _)| {
                let distance = at.distance(*p);
                sum + if distance == 0.0 {
                    1000000000.0
                } else {
                    1.0 / distance
                }
            })
        };

        let mut best: Option<(Vec2, f32)> = None;
        for spawns in &self.spawns {
            if !collides && best.is_some() {
                break;
            }
            for at in spawns.iter().filter_map(|s| free_near(*s)) {
                let score = score(at);
                if best.is_none_or(|(_, b)| b > score) {
                    best = Some((at, score));
                }
            }
            // Better an occupied one than none
            if best.is_none() {
                best = spawns.first().map(|s| (*s, score(*s)));
            }
        }
        best.map(|(at, _)| at)
    }

    fn finish_timers(&mut self) {
        let (tick, switchers) = (self.tick, &mut self.world.switchers);
        self.timers.retain(|t| {
            if t.end <= tick {
                switchers[t.number as usize].active[t.team] = t.active;
            }
            t.end > tick
        });
    }
}

impl Tee {
    fn freeze(&mut self, tick: i32, seconds: i32) {
        let ticks = seconds * TICKS_PER_SECOND;
        if seconds <= 0 || self.freeze_ticks > ticks || self.invincible {
            return;
        }
        if self.freeze_ticks == 0 || self.freeze_start < tick - TICKS_PER_SECOND {
            self.freeze_ticks = ticks;
            self.freeze_start = tick;
        }
    }

    pub(crate) fn unfreeze(&mut self) {
        if self.freeze_ticks > 0 {
            self.freeze_ticks = 0;
            self.freeze_start = 0;
            self.weapons.unfreeze();
        }
    }

    fn shift_start(&mut self, ticks: i32, now: i32) {
        if let Race::Started { tick } = &mut self.race {
            *tick = (*tick + ticks).min(now);
        }
    }
}

fn drop_hook(core: &mut Core) {
    core.hooked_player = None;
    core.hook_state = HookState::Retracted;
    core.triggered.hook_retract = true;
}

/// The angle of a direction, the way old speedup tiles calculate it
fn old_angle(v: Vec2) -> f32 {
    let angle = if v.x > 0.0000001 {
        -atan(v.y / v.x)
    } else if v.x < 0.0000001 {
        atan(v.y / v.x) + PI
    } else if v.y > 0.0000001 {
        PI / 2.0
    } else {
        -PI / 2.0
    };
    if angle < 0.0 { 2.0 * PI + angle } else { angle }
}
