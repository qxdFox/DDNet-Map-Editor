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
    /// Everybody is in a team of their own.
    pub forced_solo: bool,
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
            forced_solo: false,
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

    /// Commands with something that is no number are ignored, as in DDNet.
    fn apply(&mut self, words: &[&str]) -> Option<()> {
        let (name, values) = words.split_first()?;
        let int = |i: usize| values.get(i)?.parse::<i32>().ok();
        let float = |i: usize| values.get(i)?.parse::<f32>().ok();
        let flag = || Some(int(0)? > 0);
        match name.to_ascii_lowercase().as_str() {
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
            "sv_solo_server" => self.solo_server = flag()?,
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
            tile::ENDLESS_HOOK => self.endless_hook = true,
            _ => {}
        }
    }
}
