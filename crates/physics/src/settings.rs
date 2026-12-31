use crate::quads::QuadRules;
use crate::{Tuning, tile};
use ddmap::Map;

/// What a map can change with its commands for the server, as far as the physics know it
#[derive(Debug, Clone)]
pub struct Settings {
    /// By tune zone. The first is for everywhere else.
    pub tunings: Vec<Tuning>,
    /// Numbers of switches that start inactive
    pub open_switches: Vec<u8>,
    pub freeze_seconds: i32,
    pub endless_hook: bool,
    pub old_teleport_hook: bool,
    pub old_teleport_weapons: bool,
    pub hold_hook_when_teleported: bool,
    /// All tees are the first to pull others, no matter who spawned first.
    pub no_weak_hook: bool,
    /// Weapons affect others.
    pub hit: bool,
    /// Lasers never hit who shot them, and shotguns pull towards the shooter.
    pub old_laser: bool,
    /// Hammering works while deep frozen.
    pub deep_fly: bool,
    pub destroy_bullets: bool,
    pub destroy_lasers: bool,
    /// Whether tees leave the game while their player spectates
    pub pauseable: bool,
    /// The start takes the weapons.
    pub reset_pickups: bool,
    pub lose_weapons_when_teleported: bool,
    pub dragger_range: i32,
    pub plasma_range: i32,
    pub plasma_per_second: i32,
    /// Everybody is in a team of their own.
    pub forced_solo: bool,
    /// For the moving tiles of FoxNet
    pub(crate) quads: QuadRules,
    /// Nobody can affect others at all.
    solo_server: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let tuning = Tuning {
            gun_curvature: 0.0,
            gun_speed: 1400.0,
            shotgun_curvature: 0.0,
            shotgun_speed: 500.0,
            shotgun_speeddiff: 0.0,
            ..Tuning::default()
        };
        Self {
            tunings: vec![tuning; 256],
            open_switches: Vec::new(),
            freeze_seconds: 3,
            endless_hook: false,
            old_teleport_hook: false,
            old_teleport_weapons: false,
            hold_hook_when_teleported: false,
            no_weak_hook: false,
            hit: true,
            old_laser: false,
            deep_fly: true,
            destroy_bullets: true,
            destroy_lasers: false,
            pauseable: false,
            reset_pickups: false,
            lose_weapons_when_teleported: false,
            dragger_range: 700,
            plasma_range: 700,
            plasma_per_second: 3,
            forced_solo: false,
            quads: QuadRules::default(),
            solo_server: false,
        }
    }
}

impl Settings {
    pub fn new(map: &Map) -> Self {
        let mut new = Self::default();
        for setting in &map.settings {
            let line = String::from_utf8_lossy(&setting.command);
            for command in line.split(';') {
                let command = command.split('#').next().unwrap_or_default();
                let words = command.split_whitespace();
                let words: Vec<_> = words.map(|w| w.trim_matches('"')).collect();
                new.apply(&words);
            }
        }
        if new.solo_server {
            new.forced_solo = true;
            for tuning in &mut new.tunings {
                tuning.player_collision = 0.0;
                tuning.player_hooking = 0.0;
            }
        }
        new
    }

    /// Whether quads can act like tiles, by the names of their layers
    pub fn has_moving_tiles(&self) -> bool {
        self.quads.enabled
    }

    /// Commands with something that is no number are ignored, as in DDNet.
    fn apply(&mut self, words: &[&str]) -> Option<()> {
        let (name, values) = words.split_first()?;
        let int = |i: usize| values.get(i)?.parse::<i32>().ok();
        let float = |i: usize| values.get(i)?.parse::<f32>().ok();
        let flag = || Some(int(0)? > 0);
        match name.to_ascii_lowercase().as_str() {
            "tune" if values.first()?.eq_ignore_ascii_case("moving_tiles") => {
                self.quads.enabled = float(1)? != 0.0;
            }
            "tune" => {
                self.tunings[0].set(values.first()?, float(1)?);
            }
            "tune_zone" => {
                let zone = usize::try_from(int(0)?).ok()?;
                let value = float(2)?;
                self.tunings.get_mut(zone)?.set(values[1], value);
            }
            "switch_open" => self.open_switches.push(int(0)?.try_into().ok()?),
            "sv_freeze_delay" => self.freeze_seconds = int(0)?.clamp(1, 30),
            "sv_endless_drag" => self.endless_hook = flag()?,
            "sv_old_teleport_hook" => self.old_teleport_hook = flag()?,
            "sv_old_teleport_weapons" => self.old_teleport_weapons = flag()?,
            "sv_teleport_hold_hook" => self.hold_hook_when_teleported = flag()?,
            "sv_no_weak_hook" => self.no_weak_hook = flag()?,
            "sv_hit" => self.hit = flag()?,
            "sv_old_laser" => self.old_laser = flag()?,
            "sv_deepfly" => self.deep_fly = flag()?,
            "sv_destroy_bullets_on_death" => self.destroy_bullets = flag()?,
            "sv_destroy_lasers_on_death" => self.destroy_lasers = flag()?,
            "sv_pauseable" => self.pauseable = flag()?,
            "sv_reset_pickups" => self.reset_pickups = flag()?,
            "sv_teleport_lose_weapons" => self.lose_weapons_when_teleported = flag()?,
            "sv_dragger_range" => self.dragger_range = int(0)?.clamp(1, 99999),
            "sv_plasma_range" => self.plasma_range = int(0)?.clamp(1, 99999),
            "sv_plasma_per_sec" => self.plasma_per_second = int(0)?.clamp(0, 50),
            "sv_solo_server" => self.solo_server = flag()?,
            // They only turn it on.
            "sv_moving_tiles" | "sv_kog_qquads_enable" => self.quads.enabled |= int(0)? == 1,
            "sv_moving_tiles_stop_time" => self.quads.stopped = flag()?,
            "sv_qstopa_gives_dj" => self.quads.stoppers_give_jump = flag()?,
            "sv_quad_freeze_path" => self.quads.freezes_on_path = flag()?,
            "sv_quad_solid_smooth" => self.quads.smooth_solids = flag()?,
            "sv_quad_solid_box" => self.quads.has_solid_box = flag()?,
            "sv_team" => self.forced_solo = int(0)? >= 3,
            _ => {}
        }
        Some(())
    }

    /// Some old tiles change a setting just by being somewhere in the map.
    pub(crate) fn apply_tile(&mut self, index: u8) {
        match index {
            tile::NO_COLLISION => self.tunings[0].player_collision = 0.0,
            tile::NO_HOOKING => self.tunings[0].player_hooking = 0.0,
            tile::OLD_LASER => self.old_laser = true,
            tile::NO_HIT => self.hit = false,
            tile::ENDLESS_HOOK => self.endless_hook = true,
            _ => {}
        }
    }
}
