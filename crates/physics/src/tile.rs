//! The numbers of tiles that the physics need

pub const SOLID: u8 = 1;
pub const DEATH: u8 = 2;
pub const NOHOOK: u8 = 3;
pub const NOLASER: u8 = 4;
pub const THROUGH_CUT: u8 = 5;
pub const THROUGH: u8 = 6;
pub const JUMP: u8 = 7;
pub const TELE_IN_WEAPON: u8 = 14;
pub const TELE_IN_HOOK: u8 = 15;
pub const TELE_IN: u8 = 26;
pub const TELE_OUT: u8 = 27;
pub const TELE_CHECK_OUT: u8 = 30;
pub const STOP: u8 = 60;
pub const STOPS: u8 = 61;
pub const STOPA: u8 = 62;
pub const THROUGH_ALL: u8 = 66;
pub const THROUGH_DIR: u8 = 67;
pub const ADD_TIME: u8 = 79;
pub const SUBTRACT_TIME: u8 = 95;
pub const ALLOW_TELE_GUN: u8 = 98;
pub const ALLOW_BLUE_TELE_GUN: u8 = 99;
pub const NPH_ENABLE: u8 = 107;

/// Flags of tiles that are turned clockwise
pub const ROTATION_0: u8 = 0;
pub const ROTATION_90: u8 = 8;
pub const ROTATION_180: u8 = 3;
pub const ROTATION_270: u8 = 11;
