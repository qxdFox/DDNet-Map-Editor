//! The sounds of the game while testing a map, as loud as in the settings of DDNet. Files in the
//! folder `audio` of DDNet's user folder come before the included ones, as in DDNet.

use crate::{assets, audio, wavpack};
use client::Client;
use eframe::egui::Vec2;
use physics::{Event, Sound, Weapon};
use std::collections::HashMap;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// From this distance to the camera on, nothing can be heard.
const REACH: f32 = 1500.0;
/// More at the same time could not be told apart.
const MAX_VOICES: usize = 64;
const SKID: Duration = Duration::from_millis(100);

/// Files that sound similar, of which a random one is played
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Set {
    Fire(Weapon),
    HammerHit,
    Explosion,
    NinjaHit,
    LaserBounce,
    Switch,
    Pain,
    Jump,
    AirJump,
    Die,
    Spawn,
    Skid,
    HookGround,
    HookPlayer,
    HookNothing,
    Health,
    Armor,
    PickupGrenade,
    PickupShotgun,
    PickupNinja,
    WeaponSpawn,
}

/// The names of the files, which end with a number if there are several
const SETS: &[(Set, &[&str], usize)] = &[
    (Set::Fire(Weapon::Hammer), &["wp_hammer_swing"], 3),
    (Set::Fire(Weapon::Gun), &["wp_gun_fire"], 3),
    (Set::Fire(Weapon::Shotgun), &["wp_shotty_fire"], 3),
    (Set::Fire(Weapon::Grenade), &["wp_flump_launch"], 3),
    (Set::Fire(Weapon::Laser), &["wp_laser_fire"], 3),
    (Set::Fire(Weapon::Ninja), &["wp_ninja_attack"], 3),
    (Set::HammerHit, &["wp_hammer_hit"], 3),
    (Set::Explosion, &["wp_flump_explo"], 3),
    (Set::NinjaHit, &["wp_ninja_hit"], 3),
    (Set::LaserBounce, &["wp_laser_bnce"], 3),
    (Set::Switch, &["wp_switch"], 3),
    (Set::Pain, &["vo_teefault_pain_long"], 2),
    (Set::Jump, &["foley_foot_left", "foley_foot_right"], 4),
    (Set::AirJump, &["foley_dbljump"], 3),
    (Set::Die, &["foley_body_splat"], 3),
    (Set::Spawn, &["vo_teefault_spawn"], 7),
    (Set::Skid, &["sfx_skid"], 4),
    (Set::HookGround, &["hook_attach"], 3),
    (Set::HookPlayer, &["foley_body_impact"], 3),
    (Set::HookNothing, &["hook_noattach"], 2),
    (Set::Health, &["sfx_pickup_hrt"], 2),
    (Set::Armor, &["sfx_pickup_arm"], 4),
    (Set::PickupGrenade, &["sfx_pickup_launcher"], 1),
    (Set::PickupShotgun, &["sfx_pickup_sg"], 1),
    (Set::PickupNinja, &["sfx_pickup_ninja"], 1),
    (Set::WeaponSpawn, &["sfx_spawn_wpn"], 3),
];

fn files(names: &[&str], count: usize) -> Vec<String> {
    let numbers = |name: &&str| match count {
        1 => vec![format!("{name}.wv")],
        _ => (1..=count).map(|i| format!("{name}-{i:02}.wv")).collect(),
    };
    names.iter().flat_map(numbers).collect()
}

/// What an event sounds like
fn set_of(event: &Event) -> Option<(Set, physics::Vec2)> {
    let set = match event {
        Event::AirJump(_) => Set::AirJump,
        Event::HammerHit(_) => Set::HammerHit,
        Event::Spawn(_) => Set::Spawn,
        Event::Finish(_) | Event::Explosion(_) | Event::Gone(..) => return None,
        Event::BulletHit(..) | Event::Freezing(..) => return None,
        Event::Sound(sound, _) => match sound {
            Sound::Fire(weapon) => Set::Fire(*weapon),
            Sound::Explosion => Set::Explosion,
            Sound::LaserBounce => Set::LaserBounce,
            Sound::NinjaHit => Set::NinjaHit,
            Sound::Switch => Set::Switch,
            Sound::Pain => Set::Pain,
            Sound::Jump => Set::Jump,
            Sound::Die => Set::Die,
            Sound::HookGround => Set::HookGround,
            Sound::HookPlayer => Set::HookPlayer,
            Sound::HookNothing => Set::HookNothing,
            Sound::PickupFreeze => Set::Health,
            Sound::PickupShield => Set::Armor,
            Sound::PickupWeapon(Weapon::Grenade) => Set::PickupGrenade,
            Sound::PickupWeapon(Weapon::Ninja) => Set::PickupNinja,
            Sound::PickupWeapon(_) => Set::PickupShotgun,
            Sound::Teleport => Set::WeaponSpawn,
        },
    };
    Some((set, event.position()))
}

type Loaded = HashMap<Set, Vec<Arc<wavpack::Sound>>>;

fn load() -> Loaded {
    let read = |name: &String| {
        let own = assets::read_ddnet(&format!("audio/{name}"));
        let own = own.and_then(|bytes| wavpack::decode(&bytes));
        own.or_else(|| wavpack::decode(assets::sound(name)?))
            .map(Arc::new)
    };
    let load = |(set, names, count): &(Set, &[&str], usize)| {
        let sounds = files(names, *count).iter().filter_map(read).collect();
        (*set, sounds)
    };
    SETS.iter().map(load).collect()
}

struct Voice {
    sound: Arc<wavpack::Sound>,
    /// In samples of the sound
    at: f64,
    place: Vec2,
}

/// What the thread of the audio device needs
#[derive(Default)]
struct Mix {
    voices: Vec<Voice>,
    /// Where the camera is
    listener: Vec2,
    volume: f32,
}

/// How loud something is on both sides
fn sides(offset: Vec2) -> [f32; 2] {
    let near = (1.0 - offset.length() / REACH).max(0.0);
    let other = (1.0 - offset.x.abs() / REACH).max(0.0);
    match offset.x > 0.0 {
        true => [near * other, near],
        false => [near, near * other],
    }
}

impl Mix {
    fn fill(&mut self, rate: u32, out: &mut [[f32; 2]]) {
        out.fill([0.0; 2]);
        let (listener, volume) = (self.listener, self.volume);
        self.voices.retain_mut(|voice| {
            let samples = &voice.sound.samples;
            let step = voice.sound.rate as f64 / rate.max(1) as f64;
            let sides = sides(voice.place - listener).map(|v| v * volume / 32768.0);
            for out in &mut *out {
                let Some(a) = samples.get(voice.at as usize) else {
                    return false;
                };
                let b = samples.get(voice.at as usize + 1).unwrap_or(&[0; 2]);
                let part = voice.at.fract() as f32;
                for i in 0..2 {
                    let value = a[i] as f32 * (1.0 - part) + b[i] as f32 * part;
                    out[i] += value * sides[i];
                }
                voice.at += step;
            }
            true
        });
    }
}

/// Which sounds the player wants
#[derive(Clone, Copy, Default)]
struct Wanted {
    any: bool,
    gun: bool,
    pain: bool,
}

#[derive(Default)]
pub struct Sounds {
    mix: Arc<Mutex<Mix>>,
    /// Ends the thread with the audio device when it is dropped
    running: Option<Sender<()>>,
    wanted: Wanted,
    /// Which file of a set was played last, as the next one is another one
    last: HashMap<Set, usize>,
    skidded: Option<Instant>,
    random: physics::Prng,
}

fn loaded() -> &'static OnceLock<Loaded> {
    static LOADED: OnceLock<Loaded> = OnceLock::new();
    &LOADED
}

impl Sounds {
    /// Loading and opening the device take a moment, so that this does not wait for it.
    fn start(&mut self) {
        let (sender, stop) = channel();
        self.running = Some(sender);
        let mix = self.mix.clone();
        std::thread::spawn(move || {
            loaded().get_or_init(load);
            let fill = move |rate: u32, out: &mut [[f32; 2]]| mix.lock().unwrap().fill(rate, out);
            // Without a device, there is nothing to hear.
            let stream = audio::open(fill, || {});
            let _ = stop.recv();
            drop(stream);
        });
    }

    pub fn stop(&mut self) {
        self.running = None;
        self.mix.lock().unwrap().voices.clear();
    }

    /// Follows the settings and the camera.
    pub fn update(&mut self, client: &Client, camera: Vec2, is_focused: bool) {
        let is_on = |name| client.variables.is_on(name);
        let number = |name| client.variables.number(name) as f32 / 100.0;
        let is_muted = !is_focused && is_on("snd_nonactive_mute");
        self.wanted = Wanted {
            any: is_on("snd_enable") && is_on("snd_game"),
            gun: is_on("snd_gun"),
            pain: is_on("snd_long_pain"),
        };
        if self.wanted.any && self.running.is_none() {
            self.start();
        } else if !self.wanted.any {
            self.stop();
        }
        let mut mix = self.mix.lock().unwrap();
        mix.listener = camera;
        mix.volume = match is_muted {
            true => 0.0,
            false => number("snd_volume") * 0.9 * number("snd_game_volume"),
        };
    }

    pub fn happen(&mut self, event: &Event) {
        let Some((set, at)) = set_of(event) else {
            return;
        };
        let is_wanted = match set {
            Set::Fire(Weapon::Gun) => self.wanted.gun,
            Set::Pain => self.wanted.pain,
            _ => true,
        };
        if is_wanted {
            self.play(set, super::to_egui(at));
        }
    }

    /// While a tee turns around on the ground
    pub fn skid(&mut self, at: Vec2) {
        if self.skidded.is_none_or(|last| last.elapsed() > SKID) {
            self.skidded = Some(Instant::now());
            self.play(Set::Skid, at);
        }
    }

    fn play(&mut self, set: Set, place: Vec2) {
        // While the map is edited, there is nothing to hear.
        if self.running.is_none() {
            return;
        }
        // The first moments are silent while the files are loaded.
        let sounds = loaded().get().and_then(|l| l.get(&set));
        let Some(sounds) = sounds.filter(|s| !s.is_empty() && self.wanted.any) else {
            return;
        };
        let last = self.last.get(&set).copied();
        let mut next = self.random.bits() as usize % sounds.len();
        if Some(next) == last {
            next = (next + 1) % sounds.len();
        }
        self.last.insert(set, next);
        let mut mix = self.mix.lock().unwrap();
        if (place - mix.listener).length() < REACH && mix.voices.len() < MAX_VOICES {
            let sound = sounds[next].clone();
            mix.voices.push(Voice {
                sound,
                at: 0.0,
                place,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::vec2;

    #[test]
    fn all_sounds_are_included() {
        for (set, names, count) in SETS {
            for file in files(names, *count) {
                let bytes = assets::sound(&file).expect(&file);
                let sound = wavpack::decode(bytes).expect(&file);
                assert!(!sound.samples.is_empty(), "{set:?}");
            }
        }
    }

    #[test]
    fn sounds_come_from_where_they_are() {
        assert_eq!(sides(vec2(0.0, 0.0)), [1.0; 2]);
        assert_eq!(sides(vec2(0.0, 750.0)), [0.5; 2]);
        assert_eq!(sides(vec2(750.0, 0.0)), [0.25, 0.5]);
        assert_eq!(sides(vec2(-750.0, 0.0)), [0.5, 0.25]);
        assert_eq!(sides(vec2(2000.0, 0.0)), [0.0; 2]);
    }

    #[test]
    fn voices_end() {
        let samples = vec![[16384, -16384]; 4];
        let sound = Arc::new(wavpack::Sound {
            rate: 24_000,
            samples,
        });
        let voice = Voice {
            sound,
            at: 0.0,
            place: Vec2::ZERO,
        };
        let mut mix = Mix {
            voices: vec![voice],
            volume: 0.5,
            ..Mix::default()
        };
        let mut out = [[9.0; 2]; 6];
        mix.fill(48_000, &mut out);
        assert_eq!(out[0], [0.25, -0.25]);
        mix.fill(48_000, &mut out);
        assert_eq!(out[5], [0.0; 2]);
        assert!(mix.voices.is_empty());
    }
}
