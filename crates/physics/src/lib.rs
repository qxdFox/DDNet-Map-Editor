//! The physics of DDNet: what moves, collides and gets hooked in a map.
//!
//! This is a port of DDNet's own code (`gamecore.cpp`, `collision.cpp` and so on) to Rust and not the
//! original. Its license is in `assets/LICENSE-ddnet.txt`. The results have to be the same down to
//! the last bit, which `tests/reference.rs` checks against the original. So the order of calculations
//! matters, also where it looks odd.
//!
//! Nothing in here knows about windows, the network or the time.

mod collision;
mod core;
mod entities;
mod game;
mod math;
mod prng;
mod settings;
pub mod tile;
mod tuning;
mod weapons;

pub use collision::{
    Collision, DoorTile, Restrictions, Rules, SpeedupTile, SwitchTile, Tile, TypedTile,
};
pub use core::{Core, HookState, Input, SIZE, Switcher, TEAM_SUPER, TEAMS, Triggered, World};
pub use entities::{
    Beam, Door, Dragger, Entities, Entity, Event, Kind, Light, Pickup, PickupKind, Plasma,
    Projectile, Shot, Turret,
};
pub use game::{Game, Race, Tee};
pub use math::{Vec2, vec2};
pub use prng::Prng;
pub use settings::Settings;
pub use tuning::Tuning;
pub use weapons::{Ninja, Weapon, Weapons};

pub const TICKS_PER_SECOND: i32 = 50;
pub const MAX_PLAYERS: usize = 128;
