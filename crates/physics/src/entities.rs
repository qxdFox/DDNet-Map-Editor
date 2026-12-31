//! What is in a map besides tees: bullets, lasers, draggers, turrets and pickups
//!
//! DDNet keeps lists for each kind, in which the newest is the first to do something. Here it is the
//! last one of the list, so they are gone through backwards.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f32::consts::PI;

use crate::collision::Solid;
use crate::math::{cos, round, sin, truncate};
use crate::{Collision, Game, SIZE, Settings, TICKS_PER_SECOND, Vec2, Weapon, tile, vec2};

/// How often entities move, in ticks
const STEP: i32 = 7;
const PICKUP_REACH: f32 = 14.0 + 6.0;

/// What can be heard, besides what comes with another [`Event`]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Sound {
    Fire(Weapon),
    Explosion,
    LaserBounce,
    NinjaHit,
    Switch,
    Pain,
    Jump,
    Die,
    HookGround,
    HookPlayer,
    HookNothing,
    /// A heart that freezes
    PickupFreeze,
    /// A shield that takes weapons
    PickupShield,
    PickupWeapon(Weapon),
    /// Where a teleport gun takes the tee to
    Teleport,
}

/// Something to draw or hear for a moment
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Event {
    AirJump(Vec2),
    /// Somebody reached the finish.
    Finish(Vec2),
    Sound(Sound, Vec2),
    Explosion(Vec2),
    HammerHit(Vec2),
    Spawn(Vec2),
    /// A tee is gone from here, by dying or by a teleport gun.
    Gone(usize, Vec2),
    /// A bullet of a gun hit something while it went this way.
    BulletHit(Vec2, Vec2),
    /// A tee stays frozen for this many seconds.
    Freezing(Vec2, i32),
}

impl Event {
    pub fn position(&self) -> Vec2 {
        match self {
            Self::AirJump(at)
            | Self::Finish(at)
            | Self::Sound(_, at)
            | Self::Explosion(at)
            | Self::HammerHit(at)
            | Self::Spawn(at)
            | Self::BulletHit(at, _)
            | Self::Freezing(at, _)
            | Self::Gone(_, at) => *at,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum Layer {
    Game,
    Front,
    Switch,
}

/// Where the map has an entity, or nothing for the ones that appear while playing
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Origin {
    layer: Layer,
    tile: [i32; 2],
    side: u8,
}

trait Placed: Clone + PartialEq {
    fn origin(&self) -> Option<Origin>;
}

/// A bullet or grenade, or what bounces around in the map as a crazy shotgun
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Projectile {
    /// Where it started
    pub start: Vec2,
    pub direction: Vec2,
    pub start_tick: i32,
    pub weapon: Weapon,
    pub owner: Option<usize>,
    pub freezes: bool,
    pub explodes: bool,
    life: i32,
    bounces: Bounces,
    pub tune_zone: u8,
    /// The number, if it is from the switch layer
    pub switch: Option<u8>,
    origin: Option<Origin>,
    gone: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Bounces {
    No,
    Horizontally,
    Vertically,
}

impl Placed for Projectile {
    fn origin(&self) -> Option<Origin> {
        self.origin
    }
}

impl Projectile {
    pub(crate) fn new(weapon: Weapon, owner: usize, start: Vec2, direction: Vec2) -> Self {
        Self {
            start,
            direction,
            start_tick: 0,
            weapon,
            owner: Some(owner),
            freezes: false,
            explodes: weapon == Weapon::Grenade,
            life: 0,
            bounces: Bounces::No,
            tune_zone: 0,
            switch: None,
            origin: None,
            gone: false,
        }
    }

    /// Where it is some seconds after the start
    pub fn position(&self, settings: &Settings, seconds: f32) -> Vec2 {
        let t = &settings.tunings[self.tune_zone as usize];
        let (curvature, speed) = match self.weapon {
            Weapon::Grenade => (t.grenade_curvature, t.grenade_speed),
            Weapon::Shotgun => (t.shotgun_curvature, t.shotgun_speed),
            Weapon::Gun => (t.gun_curvature, t.gun_speed),
            _ => (0.0, 0.0),
        };
        let time = seconds * speed;
        vec2(
            self.start.x + self.direction.x * time,
            self.start.y + self.direction.y * time + curvature / 10000.0 * (time * time),
        )
    }
}

/// Everything that DDNet treats as a laser
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entity {
    pub position: Vec2,
    pub kind: Kind,
    /// The number, if it is from the switch layer
    pub switch: Option<u8>,
    speed: Vec2,
    origin: Option<Origin>,
    gone: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    /// A shot of a laser or shotgun
    Shot(Shot),
    /// A freezing laser that can turn and change its length
    Light(Light),
    Dragger(Dragger),
    Beam(Beam),
    Turret(Turret),
    Plasma(Plasma),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    pub from: Vec2,
    pub tick: i32,
    pub weapon: Weapon,
    pub owner: usize,
    direction: Vec2,
    previous: Vec2,
    tele_exit: Vec2,
    was_teleported: bool,
    energy: f32,
    bounces: i32,
    had_no_way: bool,
    tune_zone: u8,
    /// The tee is not teleported by its laser.
    is_cancelled: bool,
    is_blue: bool,
    reach: Reach,
}

/// Whom a shot can hit. This stays the same after the player left.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Reach {
    team: usize,
    solo: bool,
    misses_others: bool,
    misses_self: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Light {
    pub to: Vec2,
    rotation: f32,
    angular_speed: f32,
    length: i32,
    current_length: i32,
    rest: i32,
    growth: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dragger {
    pub strength: f32,
    pub ignores_walls: bool,
    /// Whom it drags, for each team
    targets: Vec<(usize, usize)>,
    beams: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Beam {
    dragger: Option<Origin>,
    pub strength: f32,
    pub ignores_walls: bool,
    pub target: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Turret {
    pub freezes: bool,
    pub explodes: bool,
    /// Ticks by team, and by player for the ones that are solo
    last_shots: Vec<i32>,
    last_solo_shots: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plasma {
    pub freezes: bool,
    pub explodes: bool,
    target: usize,
    life: i32,
}

impl Placed for Entity {
    fn origin(&self) -> Option<Origin> {
        self.origin
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pickup {
    pub position: Vec2,
    pub kind: PickupKind,
    /// The number, if it is from the switch layer
    pub switch: Option<u8>,
    pub flags: u8,
    speed: Vec2,
    origin: Option<Origin>,
}

impl Pickup {
    /// The middle of a tee has to be closer than that to get it.
    pub const RANGE: f32 = PICKUP_REACH + SIZE;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PickupKind {
    Freeze,
    Give(Weapon),
    Take(Weapon),
    /// Everything but the hammer and gun
    TakeAll,
}

impl Placed for Pickup {
    fn origin(&self) -> Option<Origin> {
        self.origin
    }
}

/// A closed door
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Door {
    pub from: Vec2,
    pub to: Vec2,
    pub number: u8,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Entities {
    pub projectiles: Vec<Projectile>,
    pub lasers: Vec<Entity>,
    pub pickups: Vec<Pickup>,
    pub doors: Vec<Door>,
}

pub(crate) const SIDES: [[i32; 2]; 8] = [
    [0, 1],
    [1, 1],
    [1, 0],
    [1, -1],
    [0, -1],
    [-1, -1],
    [-1, 0],
    [-1, 1],
];

impl Entities {
    pub(crate) fn new(collision: &Collision) -> Self {
        let mut new = Self::default();
        for i in 0..collision.tile_count() {
            let [game, front] = [collision.game_tile(i), collision.front_tile(i)];
            let switch = collision.switch_tile(i);
            for (layer, index, flags, number) in [
                (Layer::Game, game.index, game.flags, None),
                (Layer::Front, front.index, front.flags, None),
                (
                    Layer::Switch,
                    switch.kind,
                    switch.flags,
                    Some(switch.number),
                ),
            ] {
                if let Some(entity) = index.checked_sub(tile::ENTITY_OFFSET) {
                    new.place(collision, layer, i, entity, flags, number);
                }
            }
        }
        new
    }

    fn place(
        &mut self,
        collision: &Collision,
        layer: Layer,
        i: usize,
        index: u8,
        flags: u8,
        switch: Option<u8>,
    ) {
        let position = collision.middle(i);
        let tile = collision.coordinates(i);
        let at = |side: usize, distance: i32| {
            let [x, y] = SIDES[side].map(|d| d * distance);
            let i = collision.checked_tile([tile[0] + x, tile[1] + y])?;
            let index = match layer {
                Layer::Game => collision.game_tile(i).index,
                Layer::Front => collision.front_tile(i).index,
                Layer::Switch => collision.switch_tile(i).kind,
            };
            index.checked_sub(tile::ENTITY_OFFSET)
        };
        let length = |side| {
            let laser = at(side, 1)?.checked_sub(tile::LASER_SHORT)?;
            (laser < 3).then_some(96 + 96 * laser as i32)
        };
        let origin = |side: usize| {
            Some(Origin {
                layer,
                tile,
                side: side as u8,
            })
        };
        let entity = |kind| Entity {
            position,
            kind,
            switch,
            speed: Vec2::ZERO,
            origin: origin(0),
            gone: false,
        };
        let turret = |freezes, explodes| {
            entity(Kind::Turret(Turret {
                freezes,
                explodes,
                last_shots: Vec::new(),
                last_solo_shots: Vec::new(),
            }))
        };
        let pickup = match index {
            6 => Some(PickupKind::TakeAll),
            7 => Some(PickupKind::Freeze),
            8 => Some(PickupKind::Give(Weapon::Shotgun)),
            9 => Some(PickupKind::Give(Weapon::Grenade)),
            10 => Some(PickupKind::Give(Weapon::Ninja)),
            11 => Some(PickupKind::Give(Weapon::Laser)),
            35 => Some(PickupKind::Take(Weapon::Shotgun)),
            36 => Some(PickupKind::Take(Weapon::Grenade)),
            37 => Some(PickupKind::Take(Weapon::Ninja)),
            38 => Some(PickupKind::Take(Weapon::Laser)),
            _ => None,
        };
        if let Some(kind) = pickup {
            self.pickups.push(Pickup {
                position,
                kind,
                switch,
                flags,
                speed: Vec2::ZERO,
                origin: origin(0),
            });
        }
        match index {
            tile::DOOR => {
                for (side, length) in (0..8).filter_map(|s| Some((s, length(s)?))) {
                    let angle = PI / 4.0 * side as f32;
                    let way = vec2(sin(angle), cos(angle)).normalize() * length as f32;
                    self.doors.push(Door {
                        from: position,
                        to: collision.laser_end(position, position + way),
                        number: switch.unwrap_or_default(),
                    });
                }
            }
            tile::LASER_FAST_CCW..=tile::LASER_FAST_CW => {
                let speed = tile::LASER_STOP as i32 - index as i32;
                let angular_speed = match speed.abs() {
                    1 => PI / 360.0,
                    2 => PI / 180.0,
                    3 => PI / 90.0,
                    _ => 0.0,
                } * speed.signum() as f32;
                for (side, length) in (0..8).filter_map(|s| Some((s, length(s)?))) {
                    let (growth, current_length) = match at(side, 2) {
                        Some(kind @ 22..=24) => (1 + (kind as i32 - 22) * 2, length),
                        Some(kind @ 25..=27) => (1 + (kind as i32 - 25) * 2, 0),
                        _ => (0, length),
                    };
                    let light = Light {
                        to: position,
                        rotation: PI / 4.0 * side as f32,
                        angular_speed,
                        length,
                        current_length,
                        rest: 0,
                        growth,
                    };
                    self.lasers.push(Entity {
                        origin: origin(side),
                        ..entity(Kind::Light(light))
                    });
                }
            }
            29 => self.lasers.push(turret(false, true)),
            30 => self.lasers.push(turret(true, false)),
            31 => self.lasers.push(turret(true, true)),
            32 => self.lasers.push(turret(false, false)),
            33 | 34 => {
                let turns = match flags {
                    tile::ROTATION_0 => 0,
                    tile::ROTATION_90 => 1,
                    tile::ROTATION_180 => 2,
                    _ => 3,
                };
                let angle = turns as f32 * (PI / 2.0);
                self.projectiles.push(Projectile {
                    start: position,
                    direction: vec2(sin(angle), cos(angle)),
                    start_tick: 0,
                    weapon: Weapon::Shotgun,
                    owner: None,
                    freezes: true,
                    explodes: index == 33,
                    life: -2,
                    bounces: match turns % 2 {
                        0 => Bounces::Vertically,
                        _ => Bounces::Horizontally,
                    },
                    tune_zone: collision.tune_zone(position),
                    switch,
                    origin: origin(0),
                    gone: false,
                });
            }
            42..=47 => self.lasers.push(entity(Kind::Dragger(Dragger {
                strength: ((index - 42) % 3 + 1) as f32,
                ignores_walls: index >= 45,
                targets: Vec::new(),
                beams: Vec::new(),
            }))),
            _ => {}
        }
    }

    /// Everything that did not change in the map goes on from how it was in the old one.
    pub(crate) fn continue_from(&mut self, old: Self, before: &Self) {
        fn carry_over<T: Placed>(new: &mut Vec<T>, old: Vec<T>, before: &[T]) {
            let key = |e: &T| Some((e.origin()?, e.clone()));
            let before: HashMap<_, _> = before.iter().filter_map(key).collect();
            let (placed, others): (Vec<_>, Vec<_>) =
                old.into_iter().partition(|e| e.origin().is_some());
            let mut placed: HashMap<_, _> = placed
                .into_iter()
                .filter_map(|e| Some((e.origin()?, e)))
                .collect();
            new.retain_mut(|e| {
                let Some(origin) = e.origin() else {
                    return true;
                };
                if before.get(&origin) != Some(e) {
                    return true;
                }
                // It can be gone for good.
                let current = placed.remove(&origin);
                let is_there = current.is_some();
                if let Some(current) = current {
                    *e = current;
                }
                is_there
            });
            new.extend(others);
        }
        carry_over(&mut self.projectiles, old.projectiles, &before.projectiles);
        carry_over(&mut self.lasers, old.lasers, &before.lasers);
        carry_over(&mut self.pickups, old.pickups, &before.pickups);
        // Beams of draggers that are gone or start again
        let draggers: HashMap<_, _> = self
            .lasers
            .iter()
            .filter_map(|e| match &e.kind {
                Kind::Dragger(d) => Some((e.origin?, d.beams.clone())),
                _ => None,
            })
            .collect();
        self.lasers.retain(|e| match &e.kind {
            Kind::Beam(beam) => beam
                .dragger
                .and_then(|d| draggers.get(&d))
                .is_some_and(|beams| beams.contains(&beam.target)),
            _ => true,
        });
    }
}

impl Entity {
    fn is_beam_of(&self, dragger: Option<Origin>, target: Option<usize>) -> bool {
        match &self.kind {
            Kind::Beam(beam) => {
                !self.gone && beam.dragger == dragger && target.is_none_or(|t| t == beam.target)
            }
            _ => false,
        }
    }
}

impl Light {
    fn step(&mut self, collision: &Collision, position: Vec2) {
        if self.growth != 0 {
            if self.current_length >= self.length && self.growth > 0
                || self.current_length <= 0 && self.growth < 0
            {
                self.growth = -self.growth;
            }
            self.current_length += self.growth * STEP + self.rest;
            self.rest = 0;
            if self.current_length > self.length {
                self.rest = self.current_length - self.length;
                self.current_length = self.length;
            } else if self.current_length < 0 {
                self.rest = self.current_length;
                self.current_length = 0;
            }
        }
        self.rotation += self.angular_speed * STEP as f32;
        if self.rotation > PI * 2.0 {
            self.rotation -= PI * 2.0;
        } else if self.rotation < 0.0 {
            self.rotation += PI * 2.0;
        }
        let direction = vec2(sin(self.rotation), cos(self.rotation));
        let end = position + direction.normalize() * self.current_length as f32;
        self.to = collision.laser_end(position, end);
    }
}

impl Game {
    /// Tees that are close to a position
    pub(crate) fn tees_near(&self, at: Vec2, radius: f32) -> Vec<usize> {
        let near = |id: &usize| {
            self.tee(*id)
                .is_some_and(|t| t.position.distance(at) < radius + SIZE)
        };
        self.order.iter().copied().filter(near).collect()
    }

    /// The first tee on a line and where it is hit
    fn tee_on_line(
        &self,
        from: Vec2,
        to: Vec2,
        radius: f32,
        collides_with: Option<usize>,
        is_possible: impl Fn(usize) -> bool,
    ) -> Option<(usize, Vec2)> {
        let mut closest = from.distance(to) * 100.0;
        let mut found = None;
        for id in self.order.iter().copied().filter(|id| is_possible(*id)) {
            if collides_with.is_some_and(|other| !self.can_collide(id, other)) {
                continue;
            }
            let Some(position) = self.tee(id).map(|t| t.position) else {
                continue;
            };
            let Some(point) = position.closest_on_line(from, to) else {
                continue;
            };
            let distance = from.distance(point);
            if position.distance(point) < SIZE + radius && distance < closest {
                closest = distance;
                found = Some((id, point));
            }
        }
        found
    }

    fn is_enabled_for(&self, switch: Option<u8>, id: usize) -> bool {
        match switch {
            None | Some(0) => true,
            Some(number) => self.is_switch_active(number, self.team(id)),
        }
    }

    fn mover_speed(&self, at: Vec2, speed: &mut Vec2) {
        let tile = self.collision.game_tile(self.collision.tile_below(at));
        let factor = match tile.index {
            tile::MOVER => 4.0,
            tile::FAST_MOVER => 16.0,
            _ => return,
        };
        *speed = match tile.flags {
            tile::ROTATION_0 => vec2(0.0, -factor),
            tile::ROTATION_90 => vec2(factor, 0.0),
            tile::ROTATION_180 => vec2(0.0, factor),
            tile::ROTATION_270 => vec2(-factor, 0.0),
            _ => Vec2::ZERO,
        };
    }

    pub(crate) fn shoot(&mut self, mut projectile: Projectile, seconds: f32) {
        projectile.life = truncate(TICKS_PER_SECOND as f32 * seconds);
        projectile.start_tick = self.tick;
        projectile.tune_zone = self.collision.tune_zone(projectile.start);
        self.entities.projectiles.push(projectile);
    }

    pub(crate) fn shoot_laser(
        &mut self,
        weapon: Weapon,
        owner: usize,
        at: Vec2,
        direction: Vec2,
        reach: f32,
    ) {
        let mut shot = Shot {
            from: Vec2::ZERO,
            tick: 0,
            weapon,
            owner,
            direction,
            previous: Vec2::ZERO,
            tele_exit: Vec2::ZERO,
            was_teleported: false,
            energy: reach,
            bounces: 0,
            had_no_way: false,
            tune_zone: self.collision.tune_zone(at),
            is_cancelled: false,
            is_blue: false,
            reach: Reach::default(),
        };
        let mut position = at;
        self.bounce(&mut shot, &mut position);
        self.entities.lasers.push(Entity {
            position,
            kind: Kind::Shot(shot),
            switch: None,
            speed: Vec2::ZERO,
            origin: None,
            gone: false,
        });
    }

    pub(crate) fn explode(
        &mut self,
        at: Vec2,
        owner: Option<usize>,
        hits_everybody: bool,
        only_team: Option<usize>,
    ) {
        const RADIUS: f32 = 135.0;
        const INNER: f32 = 48.0;
        self.events.push(Event::Explosion(at));
        let zone = owner.map_or(0, |o| self.view_tune_zone(o));
        let strength = self.settings.tunings[zone as usize].explosion_strength;
        let hits_others = match owner.and_then(|o| self.tee(o)) {
            Some(tee) => tee.weapons.hits(Weapon::Grenade),
            None => self.settings.hit,
        };
        let mut done = Vec::new();
        for id in self.tees_near(at, RADIUS) {
            let Some(position) = self.tee(id).map(|t| t.position) else {
                continue;
            };
            let way = position - at;
            let distance = way.length();
            let direction = match distance != 0.0 {
                true => way.normalize(),
                false => vec2(0.0, 1.0),
            };
            let part = 1.0 - ((distance - INNER) / (RADIUS - INNER)).clamp(0.0, 1.0);
            let damage = strength * part;
            if truncate(damage) == 0 {
                continue;
            }
            if !hits_others && !hits_everybody && owner != Some(id) {
                continue;
            }
            let team = self.team(id);
            let is_out_of_reach = match owner {
                Some(owner) => !self.can_collide(id, owner),
                None => only_team.is_some_and(|t| t != team),
            };
            if is_out_of_reach {
                continue;
            }
            // Only one tee of each team
            if !hits_others || hits_everybody {
                if done.contains(&team) {
                    continue;
                }
                done.push(team);
            }
            self.push_tee(id, direction * damage * 2.0, true);
        }
    }

    pub(crate) fn tick_projectiles(&mut self) {
        for i in (0..self.entities.projectiles.len()).rev() {
            let mut projectile = self.entities.projectiles[i].clone();
            self.tick_projectile(&mut projectile);
            self.entities.projectiles[i] = projectile;
        }
    }

    fn tick_projectile(&mut self, p: &mut Projectile) {
        let seconds = |ticks: i32| ticks as f32 / TICKS_PER_SECOND as f32;
        let age = self.tick - p.start_tick;
        let previous = p.position(&self.settings, seconds(age - 1));
        let current = p.position(&self.settings, seconds(age));
        let wall = self.collision.intersect_line(previous, current);
        let (mut hit_at, before_wall) = wall.unwrap_or((current, current));

        let owner = p.owner.filter(|o| self.tee(*o).is_some());
        let hits = match owner.and_then(|o| self.tee(o)) {
            Some(tee) => tee.weapons.hits(Weapon::Grenade),
            None => self.settings.hit,
        };
        let mut target = None;
        if hits {
            let radius = if p.freezes { 1.0 } else { 6.0 };
            let not_owner = |id| Some(id) != owner;
            target = self.tee_on_line(previous, hit_at, radius, p.owner, not_owner);
            if let Some((_, at)) = target {
                hit_at = at;
            }
        }
        let target = target.map(|(id, _)| id);
        if p.life > -1 {
            p.life -= 1;
        }
        let dies_with_owner = p.weapon != Weapon::Grenade || self.settings.destroy_bullets;
        if owner.is_none() && p.owner.is_some() && dies_with_owner {
            p.gone = true;
            return;
        }

        let is_outside = self.is_outside(current);
        if target.is_some() || wall.is_some() || is_outside {
            let explodes = p.explodes
                && (target.is_none()
                    || !p.freezes
                    || p.weapon == Weapon::Shotgun && wall.is_some());
            if explodes {
                self.events.push(Event::Sound(Sound::Explosion, hit_at));
                let team = target.map(|t| self.team(t));
                self.explode(hit_at, p.owner, p.owner.is_none(), team);
            } else if p.freezes {
                for id in self.tees_near(current, 1.0) {
                    if p.switch != Some(0) && self.is_enabled_for(p.switch, id) {
                        self.freeze(id);
                    }
                }
            } else if let Some(target) = target {
                self.push_tee(target, Vec2::ZERO, false);
            }
            if let Some(owner) = owner {
                self.teleport_to_bullet(
                    p,
                    owner,
                    target,
                    hit_at,
                    wall.is_some().then_some([before_wall, current]),
                );
            }

            if wall.is_some() && p.bounces != Bounces::No {
                p.start_tick = self.tick;
                p.start = before_wall + -(p.direction * 4.0);
                match p.bounces {
                    Bounces::Horizontally => p.direction.x = -p.direction.x,
                    _ => p.direction.y = -p.direction.y,
                }
                for part in [&mut p.direction.x, &mut p.direction.y] {
                    if part.abs() < 1e-6 {
                        *part = 0.0;
                    }
                }
                p.start += p.direction;
            } else if p.weapon == Weapon::Gun || !p.freezes || is_outside {
                if p.weapon == Weapon::Gun {
                    self.events.push(Event::BulletHit(current, p.direction));
                }
                p.gone = true;
                return;
            }
        }
        if p.life == -1 {
            if p.explodes {
                self.events.push(Event::Sound(Sound::Explosion, hit_at));
                let team = owner.map(|o| self.team(o));
                self.explode(hit_at, p.owner, p.owner.is_none(), team);
            }
            p.gone = true;
            return;
        }

        let tele = self
            .collision
            .tele_tile(self.collision.tile_below(previous));
        if tele.kind == self.weapon_teleporter() && tele.number != 0 {
            if let Some(exit) = self.exit(tele.number) {
                p.start = exit;
                p.start_tick = self.tick;
            }
        }
    }

    fn weapon_teleporter(&self) -> u8 {
        match self.settings.old_teleport_weapons {
            true => tile::TELE_IN,
            false => tile::TELE_IN_WEAPON,
        }
    }

    /// `wall` is where the bullet was before it, and in it.
    fn teleport_to_bullet(
        &mut self,
        p: &Projectile,
        owner: usize,
        target: Option<usize>,
        hit_at: Vec2,
        wall: Option<[Vec2; 2]>,
    ) {
        let can = self
            .tee(owner)
            .is_some_and(|t| t.weapons.teleports(p.weapon));
        if !can || self.is_outside(hit_at) {
            return;
        }
        let target = target.and_then(|t| self.tee(t)).map(|t| t.position);
        let at = target.unwrap_or(hit_at);
        let (allowed, is_blue) = self.allows_tele_gun(at, |delay| match delay {
            1 => p.weapon == Weapon::Gun,
            2 => p.weapon == Weapon::Grenade,
            3 => false,
            _ => true,
        });
        if !allowed && target.is_none() {
            return;
        }
        let place = match wall {
            None => self.collision.place_for_tee(at),
            Some([before, inside]) => self.collision.place_next_to(before, inside),
        };
        if let (Some(place), Some(tee)) = (place, self.tee_mut(owner)) {
            tee.weapons.teleport = Some((place, is_blue));
        }
    }

    /// Whether a tee can teleport to something that hits here, and whether it keeps its speed
    fn allows_tele_gun(&self, at: Vec2, works: impl Fn(u8) -> bool) -> (bool, bool) {
        let i = self.collision.tile_at(at);
        let front = self.collision.front_tile(i).index;
        let switch = self.collision.switch_tile(i);
        let kind = if works(switch.delay) { switch.kind } else { 0 };
        let is_blue = [front, kind].contains(&tile::ALLOW_BLUE_TELE_GUN);
        let allowed = is_blue || [front, kind].contains(&tile::ALLOW_TELE_GUN);
        (allowed, is_blue)
    }

    pub(crate) fn tick_lasers(&mut self) {
        for i in (0..self.entities.lasers.len()).rev() {
            let placeholder = Entity {
                position: Vec2::ZERO,
                kind: Kind::Plasma(Plasma {
                    freezes: false,
                    explodes: false,
                    target: 0,
                    life: 0,
                }),
                switch: None,
                speed: Vec2::ZERO,
                origin: None,
                gone: true,
            };
            let mut entity = std::mem::replace(&mut self.entities.lasers[i], placeholder);
            self.tick_entity(&mut entity);
            self.entities.lasers[i] = entity;
        }
    }

    fn tick_entity(&mut self, e: &mut Entity) {
        let moves = self.tick % STEP == 0;
        if moves && !matches!(e.kind, Kind::Shot(_) | Kind::Beam(_) | Kind::Plasma(_)) {
            self.mover_speed(e.position, &mut e.speed);
            e.position += e.speed;
        }
        match &mut e.kind {
            Kind::Shot(shot) => {
                self.update_reach(shot);
                if self.settings.destroy_lasers && self.tee(shot.owner).is_none() {
                    e.gone = true;
                }
                let delay = self.settings.tunings[shot.tune_zone as usize].laser_bounce_delay;
                let age = (self.tick - shot.tick) as f32;
                if age > TICKS_PER_SECOND as f32 * delay / 1000.0 {
                    e.gone |= !self.bounce(shot, &mut e.position);
                }
            }
            Kind::Light(light) => {
                if moves {
                    light.step(&self.collision, e.position);
                }
                for id in self.order.clone() {
                    let Some(at) = self.tee(id).map(|t| t.position) else {
                        continue;
                    };
                    let is_hit = at
                        .closest_on_line(e.position, light.to)
                        .is_some_and(|p| at.distance(p) < SIZE);
                    if is_hit && self.is_enabled_for(e.switch, id) {
                        self.freeze(id);
                    }
                }
            }
            Kind::Dragger(dragger) => {
                if moves {
                    let (position, origin) = (e.position, e.origin);
                    if !dragger.beams.is_empty() {
                        let lasers = self.entities.lasers.iter_mut();
                        lasers
                            .filter(|l| l.is_beam_of(origin, None))
                            .for_each(|l| l.position = position);
                    }
                    self.look_for_tees(dragger, position, e.switch, origin);
                }
            }
            Kind::Beam(beam) => {
                if !e.gone && !self.drag(beam, e.position, e.switch) {
                    e.gone = true;
                    let (dragger, target) = (beam.dragger, beam.target);
                    self.forget_beam(dragger, target);
                }
            }
            Kind::Turret(turret) => self.fire_turret(turret, e.position, e.switch),
            Kind::Plasma(plasma) => {
                if plasma.life == 0 || self.tee(plasma.target).is_none() {
                    e.gone = true;
                    return;
                }
                plasma.life -= 1;
                e.position += e.speed;
                e.speed *= 1.1;
                e.gone |= self.hit_with_plasma(plasma, e.position, e.position + e.speed);
            }
        }
    }

    fn update_reach(&self, shot: &mut Shot) {
        let owner = shot.owner;
        if !self.has_player(owner) {
            return;
        }
        shot.reach = Reach {
            team: self.team(owner),
            solo: self.is_solo(owner),
            misses_others: match self.tee(owner) {
                Some(tee) => !tee.weapons.hits(shot.weapon),
                None => !self.settings.hit,
            },
            misses_self: self.misses_self(shot),
        };
    }

    fn misses_self(&self, shot: &Shot) -> bool {
        self.settings.old_laser || shot.bounces == 0 && !shot.was_teleported
    }

    /// The first tee that is in the way of a laser
    fn tee_in_laser(&self, shot: &Shot, from: Vec2, to: Vec2) -> Option<(usize, Vec2)> {
        let owner = self.tee(shot.owner);
        let hits = owner.map_or(self.settings.hit, |t| t.weapons.hits(shot.weapon));
        let misses_self = owner.is_some() && self.misses_self(shot);
        self.tee_on_line(from, to, 0.0, Some(shot.owner), |id| {
            let is_owner = id == shot.owner;
            !(is_owner && misses_self) && (hits || is_owner || owner.is_none())
        })
    }

    fn hit_with_laser(&mut self, shot: &mut Shot, position: &mut Vec2, to: Vec2) -> bool {
        self.update_reach(shot);
        let from = *position;
        let Some((hit, at)) = self.tee_in_laser(shot, from, to) else {
            return false;
        };
        let (is_owner, reach) = (hit == shot.owner, shot.reach);
        if reach.team != 0 && self.team(hit) != reach.team
            || (reach.solo || reach.misses_others) && !is_owner
            || reach.misses_self && is_owner
        {
            return false;
        }
        shot.from = from;
        *position = at;
        shot.energy = -1.0;
        if shot.weapon == Weapon::Laser {
            self.unfreeze(hit);
        } else if let Some(hit_at) = self.core(hit).map(|c| c.position) {
            let strength = self.settings.tunings[shot.tune_zone as usize].shotgun_strength;
            let towards = match self.settings.old_laser {
                true => self.core(shot.owner).map(|c| c.position),
                false => Some(shot.previous),
            };
            if let Some(towards) = towards {
                if towards != hit_at {
                    self.push_tee(hit, (towards - hit_at).normalize() * strength, false);
                } else if let Some(core) = &mut self.world.cores[hit] {
                    // The original has no direction for this and pushes much too hard.
                    core.velocity = vec2(-2147483648.0, -2147483648.0);
                }
            }
        }
        self.push_tee(hit, Vec2::ZERO, false);
        true
    }

    /// Lets a laser go on until the next wall. Says whether there is anything left of it.
    fn bounce(&mut self, shot: &mut Shot, position: &mut Vec2) -> bool {
        shot.tick = self.tick;
        if shot.energy < 0.0 {
            return false;
        }
        if shot.was_teleported {
            *position = shot.tele_exit;
            shot.tele_exit = Vec2::ZERO;
        }
        shot.previous = *position;
        let target = *position + shot.direction * shot.energy;
        let hit = self
            .collision
            .intersect_laser(*position, target, self.weapon_teleporter());
        let (wall, to) = hit.map_or((target, target), |h| (h.position, h.before));
        let has_hit_tee = self.hit_with_laser(shot, position, to);
        if let (Some(hit), false) = (hit, has_hit_tee) {
            shot.from = *position;
            *position = to;
            let mut way = shot.direction * 4.0;
            let quad = hit.quad.and_then(|i| self.collision.quads.solid(i));
            match quad.and_then(|q| q.bounce(shot.from, wall, shot.direction)) {
                Some(direction) => way = direction * way.length(),
                None => self.collision.move_point(position, &mut way),
            }
            shot.direction = way.normalize();
            let tuning = &self.settings.tunings[shot.tune_zone as usize];
            let max_bounces = truncate(tuning.laser_bounce_num);
            let distance = shot.from.distance(*position);
            if distance == 0.0 && shot.had_no_way {
                shot.energy = -1.0;
            } else {
                shot.energy -= distance + tuning.laser_bounce_cost;
            }
            shot.had_no_way = distance == 0.0;
            let exit = hit.tele.and_then(|number| self.exit(number));
            shot.was_teleported = exit.is_some();
            match exit {
                Some(exit) => shot.tele_exit = exit,
                None => shot.bounces += 1,
            }
            let event = Event::Sound(Sound::LaserBounce, *position);
            self.events.push(event);
            if shot.bounces > max_bounces {
                shot.energy = -1.0;
            }
        } else if !has_hit_tee {
            shot.from = *position;
            *position = to;
            shot.energy = -1.0;
        }

        let is_tele_gun = shot.weapon == Weapon::Laser
            && self
                .tee(shot.owner)
                .is_some_and(|t| t.weapons.teleports(Weapon::Laser));
        if shot.energy <= 0.0 && !shot.is_cancelled && is_tele_gun {
            let hit = self.tee_in_laser(shot, *position, to);
            let place = match hit.and_then(|(id, _)| self.tee(id)) {
                Some(tee) => self.collision.place_for_tee(tee.position),
                None => self.collision.place_next_to(*position, shot.from),
            };
            let is_blue = shot.is_blue;
            if let (Some(place), Some(tee)) = (place, self.tee_mut(shot.owner)) {
                tee.weapons.teleport = Some((place, is_blue));
            }
        } else {
            let tele = self.collision.tele_tile(self.collision.tile_at(wall));
            if tele.kind != tile::TELE_IN_WEAPON || tele.number == 0 {
                let is_laser = shot.weapon == Weapon::Laser;
                let (allowed, is_blue) =
                    self.allows_tele_gun(wall, |delay| !is_laser || delay == 0 || delay == 3);
                shot.is_blue = is_blue;
                shot.is_cancelled = is_laser && !allowed;
            }
        }
        true
    }

    fn look_for_tees(
        &mut self,
        dragger: &mut Dragger,
        at: Vec2,
        switch: Option<u8>,
        origin: Option<Origin>,
    ) {
        let range = self.settings.dragger_range as f32 - SIZE;
        let mut closest: Vec<(usize, i32, usize)> = Vec::new();
        let mut possible = Vec::new();
        let mut targets = Vec::new();
        for id in self.tees_near(at, range) {
            let Some(position) = self.tee(id).map(|t| t.position) else {
                continue;
            };
            let is_blocked = self
                .collision
                .blocks_laser(at, position, dragger.ignores_walls);
            if !self.is_enabled_for(switch, id) || is_blocked {
                continue;
            }
            if self.is_solo(id) {
                targets.push(id);
                continue;
            }
            possible.push(id);
            let distance = position.distance(at) as i32;
            let team = self.team(id);
            match closest.iter_mut().find(|(t, ..)| *t == team) {
                None => closest.push((team, distance, id)),
                Some((_, min, best)) if *min == 0 || *min > distance => {
                    (*min, *best) = (distance, id);
                }
                Some(_) => {}
            }
        }
        // It holds on to a tee, even if another one gets closer.
        dragger.targets.retain(|(_, id)| possible.contains(id));
        for (team, _, id) in closest {
            if !dragger.targets.iter().any(|(t, _)| *t == team) {
                dragger.targets.push((team, id));
            }
        }
        targets.extend(dragger.targets.iter().map(|(_, id)| *id));
        targets.sort();
        targets.dedup();
        for target in dragger.beams.clone() {
            if !targets.contains(&target) {
                dragger.beams.retain(|b| *b != target);
                let lasers = self.entities.lasers.iter_mut();
                lasers
                    .filter(|l| l.is_beam_of(origin, Some(target)))
                    .for_each(|l| l.gone = true);
            }
        }
        for target in targets {
            if dragger.beams.contains(&target) {
                continue;
            }
            let beam = Beam {
                dragger: origin,
                strength: dragger.strength,
                ignores_walls: dragger.ignores_walls,
                target,
            };
            // It starts to pull at once.
            let gone = !self.drag(&beam, at, switch);
            if !gone {
                dragger.beams.push(target);
            }
            self.entities.lasers.push(Entity {
                position: at,
                kind: Kind::Beam(beam),
                switch,
                speed: Vec2::ZERO,
                origin: None,
                gone,
            });
        }
    }

    fn forget_beam(&mut self, dragger: Option<Origin>, target: usize) {
        let lasers = self.entities.lasers.iter_mut();
        for entity in lasers.filter(|l| l.origin.is_some() && l.origin == dragger) {
            if let Kind::Dragger(dragger) = &mut entity.kind {
                dragger.beams.retain(|b| *b != target);
            }
        }
    }

    /// Pulls a tee. Says whether it is still in reach.
    fn drag(&mut self, beam: &Beam, at: Vec2, switch: Option<u8>) -> bool {
        let id = beam.target;
        let Some(position) = self.tee(id).map(|t| t.position) else {
            return false;
        };
        if self.tick % STEP == 0 && !self.is_enabled_for(switch, id) {
            return false;
        }
        let distance = position.distance(at);
        if distance >= self.settings.dragger_range as f32
            || self
                .collision
                .blocks_laser(at, position, beam.ignores_walls)
        {
            return false;
        }
        if distance > 28.0 {
            self.push_tee(id, (at - position).normalize() * beam.strength, false);
        }
        true
    }

    fn fire_turret(&mut self, turret: &mut Turret, at: Vec2, switch: Option<u8>) {
        fn last(shots: &mut Vec<i32>, i: usize) -> &mut i32 {
            if shots.len() <= i {
                shots.resize(i + 1, 0);
            }
            &mut shots[i]
        }
        let per_second = self.settings.plasma_per_second;
        if per_second <= 0 {
            return;
        }
        let delay = TICKS_PER_SECOND / per_second;
        let mut closest: Vec<(usize, i32, usize)> = Vec::new();
        let mut targets = Vec::new();
        for id in self.tees_near(at, self.settings.plasma_range as f32) {
            let Some(position) = self.tee(id).map(|t| t.position) else {
                continue;
            };
            let (team, is_solo) = (self.team(id), self.is_solo(id));
            let last_shot = match is_solo {
                true => last(&mut turret.last_solo_shots, id),
                false => last(&mut turret.last_shots, team),
            };
            if !self.is_enabled_for(switch, id)
                || *last_shot + delay > self.tick
                || self.collision.intersect_line(at, position).is_some()
            {
                continue;
            }
            if is_solo {
                targets.push(id);
                *last_shot = self.tick;
                continue;
            }
            let distance = position.distance(at) as i32;
            match closest.iter_mut().find(|(t, ..)| *t == team) {
                None => closest.push((team, distance, id)),
                Some((_, min, best)) if *min == 0 || *min > distance => {
                    (*min, *best) = (distance, id);
                }
                Some(_) => {}
            }
        }
        for (team, _, id) in closest {
            targets.push(id);
            *last(&mut turret.last_shots, team) = self.tick;
        }
        targets.sort();
        for target in targets {
            let Some(position) = self.tee(target).map(|t| t.position) else {
                continue;
            };
            self.entities.lasers.push(Entity {
                position: at,
                kind: Kind::Plasma(Plasma {
                    freezes: turret.freezes,
                    explodes: turret.explodes,
                    target,
                    life: TICKS_PER_SECOND * 3 / 2,
                }),
                switch: None,
                speed: (position - at).normalize(),
                origin: None,
                gone: false,
            });
        }
    }

    /// Says whether it hit anything.
    fn hit_with_plasma(&mut self, plasma: &Plasma, at: Vec2, next: Vec2) -> bool {
        let target = plasma.target;
        let tee = self.tee_on_line(at, next, 0.0, Some(target), |_| true);
        if let Some((id, _)) = tee {
            match plasma.freezes {
                true => self.freeze(id),
                false => self.unfreeze(id),
            }
        }
        let is_blocked = self.collision.blocks_laser(at, next, false);
        // It can do both in one tick.
        for _ in 0..tee.is_some() as u8 + is_blocked as u8 {
            if plasma.explodes {
                self.explode(at, Some(target), true, None);
            }
        }
        tee.is_some() || is_blocked
    }

    pub(crate) fn tick_pickups(&mut self) {
        for i in (0..self.entities.pickups.len()).rev() {
            let mut pickup = self.entities.pickups[i].clone();
            if self.tick % STEP == 0 {
                self.mover_speed(pickup.position, &mut pickup.speed);
                pickup.position += pickup.speed;
                self.entities.pickups[i] = pickup.clone();
            }
            for id in self.tees_near(pickup.position, PICKUP_REACH) {
                if self.is_enabled_for(pickup.switch, id) {
                    self.pick_up(id, pickup.position, pickup.kind);
                }
            }
        }
    }

    fn pick_up(&mut self, id: usize, at: Vec2, kind: PickupKind) {
        let tick = self.tick;
        let frozen = |game: &Self| game.tee(id).map(|t| t.freeze_start);
        if kind == PickupKind::Freeze {
            let before = frozen(self);
            self.freeze(id);
            if frozen(self) != before {
                self.events.push(Event::Sound(Sound::PickupFreeze, at));
            }
            return;
        }
        let Some(tee) = self.tee_mut(id) else {
            return;
        };
        let before = tee.weapons.got;
        match kind {
            PickupKind::Freeze => {}
            PickupKind::Give(weapon) => tee.weapons.give(weapon, tick),
            PickupKind::Take(weapon) => tee.weapons.take(weapon),
            PickupKind::TakeAll => tee.weapons.take_all(),
        }
        if tee.weapons.got != before {
            let sound = match kind {
                PickupKind::Give(weapon) => Sound::PickupWeapon(weapon),
                _ => Sound::PickupShield,
            };
            self.events.push(Event::Sound(sound, at));
        }
    }

    pub(crate) fn remove_gone(&mut self) {
        self.entities.projectiles.retain(|p| !p.gone);
        self.entities.lasers.retain(|l| !l.gone);
    }
}

impl Collision {
    /// Where a line first gets into something solid, and the point before that
    pub fn intersect_line(&self, from: Vec2, to: Vec2) -> Option<(Vec2, Vec2)> {
        let hit = self.intersect_laser(from, to, 0)?;
        Some((hit.position, hit.before))
    }

    fn intersect_laser(&self, from: Vec2, to: Vec2, teleporter: u8) -> Option<LaserHit> {
        let steps = truncate(from.distance(to) + 1.0);
        let mut before = from;
        for i in 0..=steps {
            let position = from.mix(to, i as f32 / steps as f32);
            let mut tele = None;
            if teleporter != 0 {
                let found = self.tele_tile(self.tile_at(position));
                let is_one = found.kind == teleporter && found.number != 0;
                tele = is_one.then_some(found.number);
            }
            let solid = match tele {
                Some(_) => None,
                None => self.solid_at(position),
            };
            if tele.is_some() || solid.is_some() {
                return Some(LaserHit {
                    position,
                    before,
                    tele,
                    quad: match solid {
                        Some(Solid::Quad(i)) => Some(i),
                        _ => None,
                    },
                });
            }
            before = position;
        }
        None
    }

    /// The point where lasers of the map end
    fn laser_end(&self, from: Vec2, to: Vec2) -> Vec2 {
        self.laser_block(from, to, false).unwrap_or(to)
    }

    fn blocks_laser(&self, from: Vec2, to: Vec2, ignores_walls: bool) -> bool {
        self.laser_block(from, to, ignores_walls).is_some()
    }

    fn laser_block(&self, from: Vec2, to: Vec2, ignores_walls: bool) -> Option<Vec2> {
        let distance = from.distance(to);
        let points = (0..truncate(distance.ceil())).map(|i| from.mix(to, i as f32 / distance));
        let mut points = points.filter(|point| {
            let i = self.tile_at(*point);
            let game = self.game_tile(i).index;
            game == tile::NOLASER
                || self.front_tile(i).index == tile::NOLASER
                || !ignores_walls && (game == tile::SOLID || game == tile::NOHOOK)
        });
        points.next()
    }

    /// Moves a point, or turns it around at a wall.
    pub fn move_point(&self, at: &mut Vec2, way: &mut Vec2) {
        let new = *at + *way;
        if !self.is_solid(new) {
            *at = new;
            return;
        }
        let mut hits = [
            self.is_solid(vec2(new.x, at.y)),
            self.is_solid(vec2(at.x, new.y)),
        ];
        if hits == [false; 2] {
            hits = [true; 2];
        }
        if hits[0] {
            way.x *= -1.0;
        }
        if hits[1] {
            way.y *= -1.0;
        }
    }

    fn is_free_for_tee(&self, at: Vec2) -> bool {
        !self.is_box_stuck(at, vec2(SIZE, SIZE))
    }

    /// A place for a tee at a wall that something flew into
    fn place_next_to(&self, mut at: Vec2, previous: Vec2) -> Option<Vec2> {
        for _ in 0..16 {
            if !self.is_solid(at) {
                break;
            }
            at -= (previous - at).normalize();
        }
        let align = |v: f32| {
            let (whole, inside) = (round(v), round(v) % 32);
            let middle = (whole - inside) as f32 + 16.0;
            middle + if inside < 16 { -2.0 } else { 1.0 }
        };
        let aligned = vec2(align(at.x), align(at.y));
        let places = [vec2(aligned.x, at.y), vec2(at.x, aligned.y), aligned];
        places.into_iter().find(|p| self.is_free_for_tee(*p))
    }

    /// A place for a tee where another one is
    fn place_for_tee(&self, at: Vec2) -> Option<Vec2> {
        let mut places = (-1..=5).rev().map(|up| vec2(at.x, at.y - up as f32));
        places.find(|p| self.is_free_for_tee(*p))
    }
}

#[derive(Clone, Copy)]
struct LaserHit {
    position: Vec2,
    before: Vec2,
    tele: Option<u8>,
    /// The solid quad that it has hit
    quad: Option<u32>,
}
