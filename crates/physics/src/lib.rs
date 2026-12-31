//! The physics of DDNet: what moves, collides and gets hooked in a map.
//!
//! This is a port of DDNet's own code (`gamecore.cpp`, `collision.cpp` and so on) to Rust and not the
//! original. Its license is in `assets/LICENSE-ddnet.txt`. The results have to be the same down to
//! the last bit, which `tests/reference.rs` checks against the original. So the order of calculations
//! matters, also where it looks odd.
//!
//! Nothing in here knows about windows, the network or the time.

mod collision;
mod commands;
mod core;
mod entities;
mod game;
mod hook_line;
mod math;
mod next_map;
mod practice;
mod prng;
mod quads;
mod seen;
mod settings;
mod shared;
mod solids;
mod spectate;
#[cfg(test)]
mod test_map;
pub mod tile;
mod tuning;
mod weapons;
mod zones;

pub use collision::{
    Collision, DoorTile, Restrictions, Rules, SpeedupTile, SwitchTile, Tile, TypedTile,
};
pub use commands::{CHAT_COMMANDS, ChatCommand, suggest};
pub use core::{Core, HookState, Input, SIZE, Switcher, TEAM_SUPER, TEAMS, Triggered, World};
pub use entities::{
    Beam, Door, Dragger, Entities, Entity, Event, Kind, Light, Pickup, PickupKind, Plasma,
    Projectile, Shot, Sound, Turret,
};
pub use game::{Game, Race, Tee};
pub use hook_line::{HookLine, Outcome};
pub use math::{Vec2, vec2};
pub use next_map::{NextMap, playable};
pub use practice::{Emotes, Eyes};
pub use prng::Prng;
pub use quads::QuadZone;
pub use seen::{Freeze, SEEN_INTERVAL, Seen, SeenBullet, SeenLaser, SeenTee};
pub use settings::Settings;
pub use shared::{Act, Step};
pub use spectate::Pause;
pub use tuning::Tuning;
pub use weapons::{Ninja, Weapon, Weapons};

pub const TICKS_PER_SECOND: i32 = 50;
pub const MAX_PLAYERS: usize = 128;
