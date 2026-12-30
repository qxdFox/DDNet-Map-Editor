//! The numbers of tiles that the physics need

pub const SOLID: u8 = 1;
pub const DEATH: u8 = 2;
pub const NOHOOK: u8 = 3;
pub const NOLASER: u8 = 4;
pub const THROUGH_CUT: u8 = 5;
pub const THROUGH: u8 = 6;
pub const JUMP: u8 = 7;
pub const FREEZE: u8 = 9;
pub const TELE_IN_EVIL: u8 = 10;
pub const UNFREEZE: u8 = 11;
pub const DEEP_FREEZE: u8 = 12;
pub const DEEP_UNFREEZE: u8 = 13;
pub const TELE_IN_WEAPON: u8 = 14;
pub const TELE_IN_HOOK: u8 = 15;
pub const WALLJUMP: u8 = 16;
pub const ENDLESS_HOOK_ENABLE: u8 = 17;
pub const ENDLESS_HOOK_DISABLE: u8 = 18;
pub const SOLO_ENABLE: u8 = 21;
pub const SOLO_DISABLE: u8 = 22;
pub const SWITCH_TIMED_OPEN: u8 = 22;
pub const SWITCH_TIMED_CLOSE: u8 = 23;
pub const SWITCH_OPEN: u8 = 24;
pub const SWITCH_CLOSE: u8 = 25;
pub const TELE_IN: u8 = 26;
pub const TELE_OUT: u8 = 27;
pub const SPEED_BOOST_OLD: u8 = 28;
pub const SPEED_BOOST: u8 = 29;
pub const TELE_CHECK: u8 = 29;
pub const TELE_CHECK_OUT: u8 = 30;
pub const TELE_CHECK_IN: u8 = 31;
pub const REFILL_JUMPS: u8 = 32;
pub const START: u8 = 33;
pub const FINISH: u8 = 34;
pub const STOP: u8 = 60;
pub const STOPS: u8 = 61;
pub const STOPA: u8 = 62;
pub const TELE_CHECK_IN_EVIL: u8 = 63;
pub const THROUGH_ALL: u8 = 66;
pub const THROUGH_DIR: u8 = 67;
pub const NO_COLLISION: u8 = 72;
pub const ENDLESS_HOOK: u8 = 73;
pub const NO_HOOKING: u8 = 75;
pub const ADD_TIME: u8 = 79;
pub const COLLISION_DISABLE: u8 = 88;
pub const ENDLESS_JUMP_DISABLE: u8 = 89;
pub const HOOKING_DISABLE: u8 = 91;
pub const SUBTRACT_TIME: u8 = 95;
pub const ALLOW_TELE_GUN: u8 = 98;
pub const ALLOW_BLUE_TELE_GUN: u8 = 99;
pub const COLLISION_ENABLE: u8 = 104;
pub const ENDLESS_JUMP_ENABLE: u8 = 105;
pub const HOOKING_ENABLE: u8 = 107;
pub const TELE_LASER_DISABLE: u8 = 129;
pub const LIVE_FREEZE: u8 = 144;
pub const LIVE_UNFREEZE: u8 = 145;

/// Tiles from here on are entities.
pub const ENTITY_OFFSET: u8 = 255 - 16 * 4;
/// Entities for the default, red and blue team
pub const SPAWNS: [u8; 3] = [1, 2, 3];
pub const LASER_SHORT: u8 = 19;
pub const DOOR: u8 = 49;

/// Flags of tiles that are turned clockwise
pub const ROTATION_0: u8 = 0;
pub const ROTATION_90: u8 = 8;
pub const ROTATION_180: u8 = 3;
pub const ROTATION_270: u8 = 11;
