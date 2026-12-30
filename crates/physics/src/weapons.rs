//! What a tee does with its weapons

use crate::entities::{Event, Projectile, Sound};
use crate::math::truncate;
use crate::{Game, Input, SIZE, TICKS_PER_SECOND, Tuning, Vec2, tile, vec2};
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Weapon {
    #[default]
    Hammer,
    Gun,
    Shotgun,
    Grenade,
    Laser,
    Ninja,
}

impl Weapon {
    pub const ALL: [Self; 6] = [
        Self::Hammer,
        Self::Gun,
        Self::Shotgun,
        Self::Grenade,
        Self::Laser,
        Self::Ninja,
    ];

    fn delay(self, tuning: &Tuning) -> f32 {
        match self {
            Self::Hammer => tuning.hammer_fire_delay,
            Self::Gun => tuning.gun_fire_delay,
            Self::Shotgun => tuning.shotgun_fire_delay,
            Self::Grenade => tuning.grenade_fire_delay,
            Self::Laser => tuning.laser_fire_delay,
            Self::Ninja => tuning.ninja_fire_delay,
        }
    }
}

const NINJA_TICKS: i32 = 15 * TICKS_PER_SECOND;
const NINJA_MOVE_TICKS: i32 = TICKS_PER_SECOND / 5;
const NINJA_SPEED: f32 = 50.0;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Ninja {
    pub direction: Vec2,
    pub since: i32,
    /// Ticks until it slows down again. It goes on below zero.
    pub move_ticks: i32,
    old_speed: f32,
    hit: Vec<usize>,
}

/// The weapons of a tee and everything that has to do with them
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Weapons {
    pub active: Weapon,
    /// By the order of [`Weapon::ALL`]
    pub got: [bool; 6],
    has_ammo: [bool; 6],
    last: Weapon,
    queued: Option<Weapon>,
    /// Ticks until it can shoot again
    pub reload: i32,
    /// When it shot for the last time
    pub shot_tick: Option<i32>,
    pub ninja: Ninja,
    pub jetpack: bool,
    /// Which weapons teleport the tee to where they hit
    pub tele_guns: [bool; 6],
    /// Which weapons do nothing to others
    pub harmless: [bool; 6],
    /// Where a shot takes the tee to, and whether it keeps its speed
    pub(crate) teleport: Option<(Vec2, bool)>,
    /// A held button shoots again after freezing.
    pub(crate) was_frozen: bool,
    /// From when on it can be heard again that a frozen tee cannot shoot
    next_pain: i32,
    input: Input,
    previous: Input,
    /// Of the last tick, which is the one that counts for choosing a weapon
    pub(crate) wanted: u8,
    inputs: u32,
}

impl Weapons {
    pub(crate) fn new(mut input: Input, hits: bool) -> Self {
        input.target = [0, -1];
        let start = [true, true, false, false, false, false];
        Self {
            active: Weapon::Gun,
            got: start,
            has_ammo: start,
            last: Weapon::Hammer,
            queued: None,
            reload: 0,
            shot_tick: None,
            ninja: Ninja::default(),
            jetpack: false,
            tele_guns: [false; 6],
            harmless: [!hits; 6],
            teleport: None,
            was_frozen: false,
            next_pain: 0,
            input,
            previous: input,
            wanted: input.wanted_weapon,
            inputs: 0,
        }
    }

    /// After getting back older weapons, the buttons go on as they were.
    pub(crate) fn continue_from(&mut self, newer: &Self, ticks: i32) {
        self.reload = newer.reload;
        self.shot_tick = newer.shot_tick;
        (self.input, self.previous) = (newer.input, newer.previous);
        (self.wanted, self.inputs) = (newer.wanted, newer.inputs);
        self.teleport = None;
        self.ninja.since += ticks;
    }

    pub fn has(&self, weapon: Weapon) -> bool {
        self.got[weapon as usize]
    }

    /// Whether it affects others
    pub fn hits(&self, weapon: Weapon) -> bool {
        !self.harmless[weapon as usize]
    }

    pub fn teleports(&self, weapon: Weapon) -> bool {
        self.tele_guns[weapon as usize]
    }

    /// Ticks until the ninja is over
    pub fn ninja_ticks(&self, now: i32) -> i32 {
        self.ninja.since + NINJA_TICKS - now
    }

    fn switch_to(&mut self, weapon: Weapon) {
        if weapon != self.active {
            self.last = self.active;
            self.queued = None;
            self.active = weapon;
        }
    }

    pub(crate) fn give(&mut self, weapon: Weapon, now: i32) {
        self.got[weapon as usize] = true;
        self.has_ammo[weapon as usize] = true;
        if weapon == Weapon::Ninja {
            self.ninja.since = now;
            if self.active != Weapon::Ninja {
                self.last = self.active;
            }
            self.active = Weapon::Ninja;
        }
    }

    pub(crate) fn take(&mut self, weapon: Weapon) {
        if weapon == Weapon::Ninja {
            // The ninja notices in the next tick that its time is over.
            self.ninja.direction = Vec2::ZERO;
            self.ninja.since = -500;
            self.ninja.move_ticks = 0;
            return;
        }
        if self.has(weapon) {
            self.got[weapon as usize] = false;
            self.has_ammo[weapon as usize] = false;
            self.last = Weapon::Gun;
        }
        if self.active == weapon {
            self.active = Weapon::Hammer;
        }
    }

    pub(crate) fn take_all(&mut self) {
        self.take(Weapon::Ninja);
        for i in Weapon::Shotgun as usize..Weapon::ALL.len() {
            if self.got[i] {
                self.got[i] = false;
                self.has_ammo[i] = false;
                self.last = Weapon::Gun;
            }
        }
        if self.active >= Weapon::Shotgun {
            self.active = Weapon::Hammer;
        }
    }

    /// Settings of a map can take the weapons at the start or when teleporting. That leaves the ninja.
    pub(crate) fn reset(&mut self) {
        for weapon in [Weapon::Shotgun, Weapon::Grenade, Weapon::Laser] {
            self.got[weapon as usize] = false;
            if self.active == weapon {
                self.active = Weapon::Gun;
            }
        }
    }

    fn end_ninja(&mut self) {
        self.ninja = Ninja {
            hit: std::mem::take(&mut self.ninja.hit),
            ..Ninja::default()
        };
        self.got[Weapon::Ninja as usize] = false;
        self.has_ammo[Weapon::Ninja as usize] = false;
        self.active = self.last;
    }

    pub(crate) fn unfreeze(&mut self) {
        if !self.has(self.active) {
            self.active = Weapon::Gun;
        }
        self.was_frozen = true;
    }

    fn try_switch(&mut self) {
        let Some(queued) = self.queued.filter(|_| self.reload == 0) else {
            return;
        };
        if !self.has(Weapon::Ninja) && self.has(queued) {
            self.switch_to(queued);
        }
    }

    /// Follows the buttons for choosing a weapon.
    fn choose(&mut self) {
        let count = Weapon::ALL.len();
        let mut wanted = self.queued.unwrap_or(self.active) as usize;
        if !self.got[..count - 1].contains(&true) {
            return;
        }
        let mut next = presses(self.previous.next_weapon, self.input.next_weapon);
        while next > 0 {
            wanted = (wanted + 1) % count;
            next -= self.got[wanted] as i32;
        }
        let mut before = presses(self.previous.previous_weapon, self.input.previous_weapon);
        while before > 0 {
            wanted = (wanted + count - 1) % count;
            before -= self.got[wanted] as i32;
        }
        let mut wanted = Weapon::ALL.get(wanted);
        if self.input.wanted_weapon != 0 {
            wanted = (self.wanted as usize)
                .checked_sub(1)
                .and_then(|i| Weapon::ALL.get(i));
        }
        if let Some(wanted) = wanted.filter(|w| **w != self.active && self.has(**w)) {
            self.queued = Some(*wanted);
        }
        self.try_switch();
    }

    fn holds_fire(&self) -> bool {
        self.input.fire & 1 != 0 && self.has_ammo[self.active as usize]
    }

    fn aim(&self) -> Vec2 {
        let [x, y] = self.input.target;
        vec2(x as f32, y as f32).normalize()
    }

    /// Tiles in the switch layer say with their delay which weapon they are for.
    pub(crate) fn touch_hit_tile(&mut self, kind: u8, delay: u8) {
        if [0, 2, 3, 4].contains(&delay) {
            match kind {
                tile::HIT_ENABLE => self.harmless[delay as usize] = false,
                tile::HIT_DISABLE => self.harmless[delay as usize] = true,
                _ => {}
            }
        }
    }

    pub(crate) fn touch(&mut self, on: impl Fn(u8) -> bool) {
        // The front layer can have the opposite tile. Then it toggles.
        let toggle = |flag: &mut bool, enable, disable| {
            *flag = if *flag { !on(disable) } else { on(enable) };
        };
        toggle(
            &mut self.jetpack,
            tile::JETPACK_ENABLE,
            tile::JETPACK_DISABLE,
        );
        for (weapon, enable) in [
            (Weapon::Gun, tile::TELE_GUN_ENABLE),
            (Weapon::Grenade, tile::TELE_GRENADE_ENABLE),
            (Weapon::Laser, tile::TELE_LASER_ENABLE),
        ] {
            toggle(&mut self.tele_guns[weapon as usize], enable, enable + 1);
        }
    }
}

/// How often a button was pressed between two values of its counter, which is odd while it is held
fn presses(before: u8, now: u8) -> i32 {
    const MASK: u8 = 63;
    let steps = (now.wrapping_sub(before) & MASK) as i32;
    (steps + (now & 1) as i32) / 2
}

impl Game {
    /// Input arrives between two ticks, and pressed buttons do something at once.
    pub(crate) fn take_input(&mut self, id: usize) {
        let Some(Some(player)) = self.players.get_mut(id) else {
            return;
        };
        let input = player.input;
        let Some(tee) = &mut player.tee else {
            player.spawning |= input.fire & 1 != 0;
            return;
        };
        let weapons = &mut tee.weapons;
        weapons.input = input;
        weapons.inputs = weapons.inputs.saturating_add(1);
        if weapons.inputs > 1 {
            weapons.choose();
            self.fire(id);
        }
        if let Some(tee) = self.tee_mut(id) {
            tee.weapons.previous = input;
        }
    }

    pub(crate) fn handle_weapons(&mut self, id: usize) {
        self.move_ninja(id);
        self.fly(id);
        let Some(tee) = self.tee_mut(id) else {
            return;
        };
        if tee.weapons.reload != 0 {
            tee.weapons.reload = tee.weapons.reload.wrapping_sub(1);
            return;
        }
        self.fire(id);
    }

    fn fly(&mut self, id: usize) {
        let Some(tee) = self.tee(id) else {
            return;
        };
        let weapons = &tee.weapons;
        if weapons.jetpack
            && weapons.active == Weapon::Gun
            && weapons.holds_fire()
            && tee.freeze_ticks == 0
        {
            let strength = self.settings.tunings[tee.tune_zone as usize].jetpack_strength;
            let force = weapons.aim() * -1.0 * (strength / 100.0 / 6.11);
            self.push_tee(id, force, false);
        }
    }

    fn move_ninja(&mut self, id: usize) {
        let tick = self.tick;
        let Some(tee) = self.tee_mut(id) else {
            return;
        };
        if tee.weapons.active != Weapon::Ninja {
            return;
        }
        let ninja = &mut tee.weapons.ninja;
        if tick - ninja.since > NINJA_TICKS {
            return tee.weapons.end_ninja();
        }
        ninja.move_ticks = ninja.move_ticks.wrapping_sub(1);
        let (position, zone) = (tee.position, tee.tune_zone);
        let (direction, old_speed, left) = (ninja.direction, ninja.old_speed, ninja.move_ticks);
        let tuning = &self.settings.tunings[zone as usize];
        let elasticity = vec2(tuning.ground_elasticity_x, tuning.ground_elasticity_y);
        let Some(core) = &mut self.world.cores[id] else {
            return;
        };
        if left == 0 {
            core.velocity = direction * old_speed;
        }
        if left <= 0 {
            return;
        }
        let mut velocity = direction * NINJA_SPEED;
        self.collision.move_box(
            &mut core.position,
            &mut velocity,
            vec2(SIZE, SIZE),
            elasticity,
        );
        core.velocity = Vec2::ZERO;
        if self.is_solo(id) {
            return;
        }
        const RADIUS: f32 = SIZE * 2.0;
        for other in self.tees_near(position, RADIUS) {
            let is_close = self
                .tee(other)
                .is_some_and(|t| t.position.distance(position) <= RADIUS);
            if other == id || !self.can_collide(id, other) || !is_close {
                continue;
            }
            let Some(tee) = self.tee_mut(id) else {
                return;
            };
            if !tee.weapons.ninja.hit.contains(&other) {
                tee.weapons.ninja.hit.push(other);
                self.push_tee(other, vec2(0.0, -10.0), true);
                self.events.push(Event::Sound(Sound::NinjaHit, position));
            }
        }
    }

    fn fire(&mut self, id: usize) {
        let (tick, deep_fly) = (self.tick, self.settings.deep_fly);
        let Some(tee) = self.tee_mut(id) else {
            return;
        };
        let weapons = &mut tee.weapons;
        if weapons.reload != 0 {
            return;
        }
        weapons.try_switch();
        let weapon = weapons.active;
        let pressed = presses(weapons.previous.fire, weapons.input.fire) > 0;
        if pressed && tee.freeze_ticks != 0 && tick >= weapons.next_pain {
            weapons.next_pain = tick + TICKS_PER_SECOND;
            let event = Event::Sound(Sound::Pain, tee.position);
            self.events.push(event);
            return;
        }
        let is_automatic = [Weapon::Grenade, Weapon::Shotgun, Weapon::Laser].contains(&weapon)
            || weapons.jetpack && weapon == Weapon::Gun
            || weapons.was_frozen;
        if !deep_fly && weapon == Weapon::Hammer && tee.deep_frozen {
            return;
        }
        let shoots = pressed || is_automatic && weapons.holds_fire();
        if !shoots || tee.freeze_ticks != 0 || !weapons.has_ammo[weapon as usize] {
            return;
        }

        let direction = weapons.aim();
        let (position, zone) = (tee.position, tee.tune_zone);
        let start = position + direction * SIZE * 0.75;
        let tuning = self.settings.tunings[zone as usize].clone();
        self.events
            .push(Event::Sound(Sound::Fire(weapon), position));
        match weapon {
            Weapon::Hammer => self.hammer(id, position, start, &tuning),
            Weapon::Gun | Weapon::Grenade => {
                let life = match weapon {
                    Weapon::Gun => tuning.gun_lifetime,
                    _ => tuning.grenade_lifetime,
                };
                self.shoot(Projectile::new(weapon, id, start, direction), life);
            }
            Weapon::Shotgun | Weapon::Laser => {
                self.shoot_laser(weapon, id, position, direction, tuning.laser_reach);
            }
            Weapon::Ninja => {
                let speed = self.core(id).map_or(0.0, |c| c.velocity.length());
                if let Some(tee) = self.tee_mut(id) {
                    let ninja = &mut tee.weapons.ninja;
                    ninja.hit.clear();
                    ninja.direction = direction;
                    ninja.move_ticks = NINJA_MOVE_TICKS;
                    ninja.old_speed = speed.clamp(0.0, 6000.0).trunc();
                }
            }
        }
        if let Some(tee) = self.tee_mut(id) {
            tee.weapons.shot_tick = Some(tick);
            if tee.weapons.reload == 0 {
                let seconds = weapon.delay(&tuning) / 1000.0;
                tee.weapons.reload = truncate(seconds * TICKS_PER_SECOND as f32);
            }
        }
    }

    fn hammer(&mut self, id: usize, position: Vec2, at: Vec2, tuning: &Tuning) {
        if !self.tee(id).is_some_and(|t| t.weapons.hits(Weapon::Hammer)) {
            return;
        }
        let mut has_hit = false;
        for other in self.tees_near(at, SIZE * 0.5) {
            if other == id || !self.can_collide(id, other) {
                continue;
            }
            let Some((tee, core)) = self.both(other) else {
                continue;
            };
            let from_hammer = tee.position - at;
            let effect = match from_hammer.length() > 0.0 {
                true => tee.position - from_hammer.normalize() * SIZE * 0.5,
                false => at,
            };
            let way = tee.position - position;
            let direction = match way.length() > 0.0 {
                true => way.normalize(),
                false => vec2(0.0, -1.0),
            };
            let new = core.velocity + (direction + vec2(0.0, -1.1)).normalize() * 10.0;
            let change = tee.restrictions.clamp(new) - core.velocity;
            let force = (vec2(0.0, -1.0) + change) * tuning.hammer_strength;
            self.push_tee(other, force, true);
            self.unfreeze(other);
            self.events.push(Event::HammerHit(effect));
            has_hit = true;
        }
        if let (true, Some(tee)) = (has_hit, self.tee_mut(id)) {
            let delay = tuning.hammer_hit_fire_delay;
            tee.weapons.reload = truncate(delay * TICKS_PER_SECOND as f32 / 1000.0);
        }
    }
}
