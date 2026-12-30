/// Rounds like DDNet, which stores all values as hundredths.
use crate::math::pow;
use serde::{Deserialize, Serialize};
const fn hundredths(value: f32) -> f32 {
    let fixed = value * 100.0;
    // Too big values become the lowest one.
    let limit = i32::MIN as f32;
    let fixed = if fixed >= limit && fixed < -limit {
        fixed as i32
    } else {
        i32::MIN
    };
    fixed as f32 / 100.0
}

macro_rules! tuning {
    ($($(#[$doc:meta])* $name:ident = $value:expr,)*) => {
        /// The numbers that maps can change with `tune` and `tune_zone`
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        pub struct Tuning {
            $($(#[$doc])* pub $name: f32,)*
        }

        impl Default for Tuning {
            fn default() -> Self {
                Self { $($name: const { hundredths($value) },)* }
            }
        }

        impl Tuning {
    /// How much of a speed to the sides is used, where fast tees get less
    pub fn velocity_ramp(&self, speed: f32) -> f32 {
        if speed < self.velramp_start {
            return 1.0;
        }
        let over = (speed - self.velramp_start) / self.velramp_range;
        1.0 / pow(self.velramp_curvature, over)
    }

            pub const NAMES: &[&str] = &[$(stringify!($name)),*];

            /// Sets a value by its name in commands. Says whether it exists.
            pub fn set(&mut self, name: &str, value: f32) -> bool {
                $(if name.eq_ignore_ascii_case(stringify!($name)) {
                    self.$name = hundredths(value);
                    return true;
                })*
                false
            }

            pub fn get(&self, name: &str) -> Option<f32> {
                $(if name.eq_ignore_ascii_case(stringify!($name)) {
                    return Some(self.$name);
                })*
                None
            }
        }
    };
}

tuning! {
    /// Max speed the tee can get on ground
    ground_control_speed = 10.0,
    /// Acceleration speed on the ground
    ground_control_accel = 100.0 / 50.0,
    /// Friction on the ground
    ground_friction = 0.5,
    /// Impulse when jumping on ground
    ground_jump_impulse = 13.2,
    /// Impulse when jumping in air
    air_jump_impulse = 12.0,
    /// Max speed the tee can get in the air
    air_control_speed = 250.0 / 50.0,
    /// Acceleration speed in air
    air_control_accel = 1.5,
    /// Friction in the air
    air_friction = 0.95,
    /// Length of the hook
    hook_length = 380.0,
    /// How fast the hook is fired
    hook_fire_speed = 80.0,
    /// Acceleration when hook is stuck
    hook_drag_accel = 3.0,
    /// Drag speed of the hook
    hook_drag_speed = 15.0,
    /// Gravity of the teeworld
    gravity = 0.5,
    /// Velocity ramp start
    velramp_start = 550.0,
    /// Velocity ramp range
    velramp_range = 2000.0,
    /// Velocity ramp curvature
    velramp_curvature = 1.4,
    /// Gun curvature
    gun_curvature = 1.25,
    /// Gun speed
    gun_speed = 2200.0,
    /// Gun lifetime
    gun_lifetime = 2.0,
    /// Shotgun curvature
    shotgun_curvature = 1.25,
    /// Shotgun speed
    shotgun_speed = 2750.0,
    /// (UNUSED) Speed difference between shotgun bullets
    shotgun_speeddiff = 0.8,
    /// (UNUSED) Shotgun lifetime
    shotgun_lifetime = 0.20,
    /// Grenade curvature
    grenade_curvature = 7.0,
    /// Grenade speed
    grenade_speed = 1000.0,
    /// Grenade lifetime
    grenade_lifetime = 2.0,
    /// How long the laser can reach
    laser_reach = 800.0,
    /// When bouncing, stop the laser this long
    laser_bounce_delay = 150.0,
    /// How many times the laser can bounce
    laser_bounce_num = 1000.0,
    /// Remove this much from reach when laser is bouncing
    laser_bounce_cost = 0.0,
    /// (UNUSED) Laser damage
    laser_damage = 5.0,
    /// Enable player collisions
    player_collision = 1.0,
    /// Enable player vs player hooking
    player_hooking = 1.0,
    /// Jetpack pistol strength
    jetpack_strength = 400.0,
    /// Shotgun pull strength
    shotgun_strength = 10.0,
    /// Explosion strength (grenade for example)
    explosion_strength = 6.0,
    /// Hammer strength
    hammer_strength = 1.0,
    /// Hook duration
    hook_duration = 1.25,
    /// Delay of hammering (when hitting nothing)
    hammer_fire_delay = 125.0,
    /// Delay of firing gun
    gun_fire_delay = 125.0,
    /// Delay of firing shotgun
    shotgun_fire_delay = 500.0,
    /// Delay of firing grenade
    grenade_fire_delay = 500.0,
    /// Delay of firing laser laser
    laser_fire_delay = 800.0,
    /// Delay of firing ninja
    ninja_fire_delay = 800.0,
    /// Delay of hammering (when hitting another tee)
    hammer_hit_fire_delay = 320.0,
    /// Wall elasticity
    ground_elasticity_x = 0.0,
    /// Ground/ceiling elasticity
    ground_elasticity_y = 0.0,
}
