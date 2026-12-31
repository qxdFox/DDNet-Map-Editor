//! What somebody sees of a game who does not take part in it. This is much less than the whole game,
//! and nothing has to be computed to show it.

use crate::{
    Core, Event, Eyes, Game, HookState, Kind, Pause, TICKS_PER_SECOND, Vec2, Weapon, tile,
};
use serde::{Deserialize, Serialize};

/// Ticks between two of them
pub const SEEN_INTERVAL: i32 = 2;
/// Ticks after which it does not matter any more when something has happened
const LONG_AGO: i32 = 1000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    pub tick: i32,
    pub tees: Vec<SeenTee>,
    /// Who has left the game to look around, and where
    pub spectators: Vec<(u8, Vec2)>,
    pub bullets: Vec<SeenBullet>,
    pub lasers: Vec<SeenLaser>,
    /// What happened since the last one
    pub events: Vec<Event>,
}

/// How long a tee stays frozen
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Freeze {
    /// What is left of the time, where 255 is all of it
    pub left: u8,
    /// Whether it is inside of any kind of freeze
    pub is_inside: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeenTee {
    pub id: u8,
    pub position: Vec2,
    pub velocity: Vec2,
    /// See [`Core::teleports`]
    pub teleports: u8,
    /// Where it wants to go
    pub direction: i8,
    /// Where it looks, seen from it
    pub target: [i32; 2],
    /// Where its hook is, if it is shown
    pub hook: Option<Vec2>,
    pub has_jumps: bool,
    /// The keys of the player, also while it is frozen: where to go, and whether to jump
    pub keys: (i8, bool),
    pub in_air: bool,
    pub is_frozen: bool,
    pub is_live_frozen: bool,
    pub is_invincible: bool,
    /// Whether the player only looks around
    pub sits: bool,
    /// Unless it is only in deep freeze, which does not end
    pub freeze: Option<Freeze>,
    pub weapon: Weapon,
    /// Ticks since the last shot
    pub shot_age: i32,
    pub eyes: Eyes,
    /// The picture above it, and since how many ticks it is there
    pub emote: Option<(u8, i32)>,
}

/// A bullet or grenade that somebody has shot
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeenBullet {
    pub weapon: Weapon,
    /// Where it was one interval earlier
    pub from: Vec2,
    pub to: Vec2,
    /// Ticks since it started
    pub age: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeenLaser {
    pub weapon: Weapon,
    pub from: Vec2,
    pub to: Vec2,
    pub age: i32,
}

impl Seen {
    pub fn is_valid(&self) -> bool {
        let finite = |v: &Vec2| v.x.is_finite() && v.y.is_finite();
        let tee = |t: &SeenTee| {
            [t.position, t.velocity].iter().chain(&t.hook).all(finite)
                && t.emote.is_none_or(|(picture, _)| picture < 16)
        };
        let events = self.events.iter().flat_map(|e| match e {
            Event::BulletHit(at, way) => [*at, *way],
            _ => [e.position(); 2],
        });
        let bullets = self.bullets.iter().map(|b| [b.from, b.to]);
        let lasers = self.lasers.iter().map(|l| [l.from, l.to]);
        self.tees.iter().all(tee)
            && self.spectators.iter().all(|(_, at)| finite(at))
            && events.into_iter().all(|at| finite(&at))
            && bullets.chain(lasers).all(|v| v.iter().all(finite))
    }
}

impl Game {
    /// The eyes of a tee. DDNet's server decides about them.
    pub fn eyes(&self, id: usize) -> Eyes {
        let Some(tee) = self.tee(id) else {
            return Eyes::Normal;
        };
        let tick = self.tick;
        if self.pause(id) != Pause::Plays {
            return match tee.deep_frozen || tee.freeze_ticks > 0 {
                true => Eyes::Normal,
                false => Eyes::Blink,
            };
        }
        let chosen = self.emotes(id).eyes.filter(|(_, until)| tick < *until);
        if tick < tee.pain_until || tee.deep_frozen || tee.live_frozen {
            Eyes::Pain
        } else if tee.freeze_ticks > 0 {
            Eyes::Blink
        } else if let Some((eyes, _)) = chosen {
            eyes
        } else if self.shot_age(id).min(tick) % 250 > 245 {
            Eyes::Blink
        } else {
            Eyes::Normal
        }
    }

    /// Where the keys of a player tell the tee to go, and whether to jump. A frozen tee does not
    /// follow them.
    pub fn keys(&self, id: usize) -> (i8, bool) {
        let player = self.players.get(id).and_then(Option::as_ref);
        player.map_or((0, false), |p| {
            (p.input.direction.signum() as i8, p.input.jump)
        })
    }

    /// How long a tee stays frozen, unless it is not or it does not end
    pub fn frozen_for(&self, id: usize) -> Option<Freeze> {
        let tee = self.tee(id)?;
        if tee.deep_frozen || tee.freeze_ticks <= 0 {
            return None;
        }
        let all = (self.tick - tee.freeze_start + tee.freeze_ticks).max(1);
        let i = self.collision.tile_at(tee.position);
        let tiles = [
            self.collision.game_tile(i).index,
            self.collision.front_tile(i).index,
            self.collision.switch_tile(i).kind,
        ];
        let freezes = [tile::FREEZE, tile::DEEP_FREEZE, tile::LIVE_FREEZE];
        Some(Freeze {
            left: (tee.freeze_ticks * 255 / all).clamp(0, 255) as u8,
            is_inside: tee.quads.in_freeze || tiles.iter().any(|t| freezes.contains(t)),
        })
    }

    /// Ticks since the last shot of a tee
    pub fn shot_age(&self, id: usize) -> i32 {
        let shot = self.tee(id).and_then(|t| t.weapons.shot_tick);
        shot.map_or(i32::MAX / 2, |shot| self.tick - shot)
    }

    pub fn is_in_air(&self, core: &Core) -> bool {
        let below = Vec2 {
            y: core.position.y + 16.0,
            ..core.position
        };
        !self.collision.is_solid(below)
    }

    fn seen_tee(&self, id: usize) -> Option<SeenTee> {
        let (tee, core) = (self.tee(id)?, self.core(id)?);
        let hooked = core.hooked_player.and_then(|id| self.core(id));
        let hides = matches!(core.hook_state, HookState::Idle | HookState::Retracted);
        let emote = self.emotes(id).picture;
        Some(SeenTee {
            id: id as u8,
            position: core.position,
            velocity: core.velocity,
            teleports: core.teleports,
            direction: core.direction as i8,
            target: core.input.target,
            hook: (!hides).then(|| hooked.map_or(core.hook_position, |c| c.position)),
            has_jumps: core.jumped & 2 == 0,
            keys: self.keys(id),
            in_air: self.is_in_air(core),
            is_frozen: tee.freeze_ticks > 0 || tee.deep_frozen,
            is_live_frozen: tee.live_frozen,
            is_invincible: tee.invincible,
            sits: self.pause(id) == Pause::Sits,
            freeze: self.frozen_for(id),
            weapon: tee.weapons.active,
            shot_age: self.shot_age(id).min(LONG_AGO),
            eyes: self.eyes(id),
            emote: emote
                .map(|(picture, start)| (picture, self.tick - start))
                .filter(|(_, age)| *age < LONG_AGO),
        })
    }

    pub fn seen(&self) -> Seen {
        let bullets = self.entities.projectiles.iter();
        // Those of the map belong to nobody.
        let bullets = bullets.filter(|b| b.owner.is_some()).map(|b| {
            let age = self.tick - b.start_tick;
            let at = |ticks: i32| {
                let seconds = ticks.max(0) as f32 / TICKS_PER_SECOND as f32;
                b.position(&self.settings, seconds)
            };
            SeenBullet {
                weapon: b.weapon,
                from: at(age - SEEN_INTERVAL),
                to: at(age),
                age,
            }
        });
        let lasers = self.entities.lasers.iter().filter_map(|l| match &l.kind {
            Kind::Shot(shot) => Some(SeenLaser {
                weapon: shot.weapon,
                from: shot.from,
                to: l.position,
                age: self.tick - shot.tick,
            }),
            _ => None,
        });
        Seen {
            tick: self.tick,
            tees: (0..self.world.cores.len())
                .filter_map(|id| self.seen_tee(id))
                .collect(),
            spectators: (0..self.world.cores.len())
                .filter_map(|id| Some((id as u8, self.spectator(id)?)))
                .collect(),
            bullets: bullets.collect(),
            lasers: lasers.collect(),
            events: self.events.clone(),
        }
    }
}
