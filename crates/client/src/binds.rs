//! Which keys run which commands

use std::collections::BTreeMap;

/// Names of keys and mouse buttons, in the order of DDNet
#[rustfmt::skip]
pub const KEYS: &[&str] = &[
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s",
    "t", "u", "v", "w", "x", "y", "z", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "return",
    "escape", "backspace", "tab", "space", "minus", "equals", "leftbracket", "rightbracket",
    "backslash", "nonushash", "semicolon", "apostrophe", "grave", "comma", "period", "slash",
    "capslock", "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12",
    "printscreen", "scrolllock", "pause", "insert", "home", "pageup", "delete", "end", "pagedown",
    "right", "left", "down", "up", "numlockclear", "kp_divide", "kp_multiply", "kp_minus",
    "kp_plus", "kp_enter", "kp_1", "kp_2", "kp_3", "kp_4", "kp_5", "kp_6", "kp_7", "kp_8", "kp_9",
    "kp_0", "kp_period", "nonusbackslash", "application", "kp_equals", "f13", "f14", "f15", "f16",
    "f17", "f18", "f19", "f20", "f21", "f22", "f23", "f24", "lctrl", "lshift", "lalt", "lgui",
    "rctrl", "rshift", "ralt", "rgui", "mouse1", "mouse2", "mouse3", "mouse4", "mouse5", "mouse6",
    "mouse7", "mouse8", "mouse9", "mousewheelup", "mousewheeldown", "mousewheelleft",
    "mousewheelright",
];

const CTRL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;
const GUI: u8 = 8;
/// In the order in which names are put together
const MODIFIERS: [(u8, &str); 4] = [(CTRL, "ctrl"), (ALT, "alt"), (SHIFT, "shift"), (GUI, "gui")];

const DEFAULTS: &[(&str, &str)] = &[
    ("f1", "toggle_local_console"),
    ("f2", "toggle_remote_console"),
    ("tab", "+scoreboard"),
    ("f10", "screenshot"),
    ("a", "+left"),
    ("d", "+right"),
    ("space", "+jump"),
    ("mouse1", "+fire"),
    ("mouse2", "+hook"),
    ("lshift", "+emote"),
    ("return", "+show_chat; chat all"),
    ("rshift", "+spectate"),
    ("1", "+weapon1"),
    ("2", "+weapon2"),
    ("3", "+weapon3"),
    ("4", "+weapon4"),
    ("5", "+weapon5"),
    ("mousewheelup", "+prevweapon"),
    ("mousewheeldown", "+nextweapon"),
    ("t", "+show_chat; chat all"),
    ("y", "+show_chat; chat team"),
    ("u", "+show_chat"),
    ("i", "+show_chat; chat all /c "),
    ("f3", "vote yes"),
    ("f4", "vote no"),
    ("k", "kill"),
    ("q", "say /spec"),
    ("p", "say /pause"),
    ("kp_plus", "zoom+"),
    ("kp_minus", "zoom-"),
    ("kp_multiply", "zoom"),
    ("pause", "say /pause"),
    ("up", "+jump"),
    ("left", "+left"),
    ("right", "+right"),
    ("leftbracket", "+prevweapon"),
    ("rightbracket", "+nextweapon"),
    ("c", "say /rank"),
    ("v", "say /info"),
    ("b", "say /top5"),
    ("s", "+showhookcoll"),
    ("x", "toggle cl_dummy 0 1"),
    ("h", "toggle cl_dummy_hammer 0 1"),
    ("slash", "+show_chat; chat all /"),
    ("minus", "spectate_previous"),
    ("equals", "spectate_next"),
    ("mouse3", "toggle_scoreboard_cursor; +spectate"),
    ("lalt", "toggle_scoreboard_cursor"),
    ("w", "+jump"),
];

/// A key with the modifiers that have to be held
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Slot {
    modifiers: u8,
    key: usize,
}

fn key(name: &str) -> Option<usize> {
    KEYS.iter().position(|k| k.eq_ignore_ascii_case(name))
}

/// What a key adds to others while it is held
fn modifier(name: &str) -> u8 {
    match name {
        "lctrl" | "rctrl" => CTRL,
        "lalt" | "ralt" => ALT,
        "lshift" | "rshift" => SHIFT,
        "lgui" | "rgui" => GUI,
        _ => 0,
    }
}

impl Slot {
    /// Reads text like `ctrl+shift+a`. Escape cannot be bound.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.rsplit('+');
        let key = key(parts.next()?).filter(|k| KEYS[*k] != "escape")?;
        let mut modifiers = 0;
        for part in parts {
            let known = MODIFIERS.iter().find(|m| m.1.eq_ignore_ascii_case(part));
            modifiers |= known?.0;
        }
        Some(Self { modifiers, key })
    }

    pub fn name(self) -> String {
        let held = MODIFIERS.iter().filter(|m| self.modifiers & m.0 != 0);
        let mut name: String = held.map(|m| format!("{}+", m.1)).collect();
        name += KEYS[self.key];
        name
    }
}

pub struct Binds {
    commands: BTreeMap<Slot, String>,
    /// Modifier keys that are held
    held: Vec<usize>,
    /// The binds of the keys that are held
    active: Vec<Slot>,
}

impl Default for Binds {
    fn default() -> Self {
        let slot = |name| Slot::parse(name).expect("a known key");
        let defaults = DEFAULTS.iter().map(|(k, c)| (slot(k), (*c).to_owned()));
        Self {
            commands: defaults.collect(),
            held: vec![],
            active: vec![],
        }
    }
}

impl Binds {
    pub fn get(&self, slot: Slot) -> Option<&str> {
        self.commands.get(&slot).map(String::as_str)
    }

    pub fn all(&self) -> impl Iterator<Item = (Slot, &str)> {
        self.commands.iter().map(|(slot, c)| (*slot, c.as_str()))
    }

    pub fn set(&mut self, slot: Slot, command: &str) {
        match command.is_empty() {
            true => self.commands.remove(&slot),
            false => self.commands.insert(slot, command.to_owned()),
        };
    }

    pub fn clear(&mut self) {
        self.commands.clear();
    }

    /// The commands that a key has to run now, and whether it is used at all
    pub fn key(&mut self, name: &str, down: bool) -> Option<(Vec<String>, bool)> {
        let key = key(name)?;
        let own = modifier(KEYS[key]);
        let held = self.held.iter().map(|k| modifier(KEYS[*k]));
        let modifiers = held.fold(0, |all, m| all | m) & !own;
        if own != 0 {
            self.held.retain(|k| *k != key);
            if down {
                self.held.push(key);
            }
        }
        if down {
            // Holding a key repeats the bind that it started with.
            let active = self.active.iter().find(|s| s.key == key).copied();
            let slot = active.or_else(|| {
                let exact = Slot { modifiers, key };
                let alone = Slot { modifiers: 0, key };
                let is_bound = |s: &Slot| self.commands.contains_key(s);
                let blocked = [CTRL | SHIFT, GUI | SHIFT].contains(&modifiers);
                let alone = Some(alone).filter(|s| is_bound(s) && !blocked);
                Some(exact).filter(is_bound).or(alone)
            });
            let Some(slot) = slot else {
                return Some((vec![], false));
            };
            if active.is_none() {
                self.active.push(slot);
            }
            let command = self.commands.get(&slot).cloned();
            return Some((command.into_iter().collect(), true));
        }
        // Without its modifier, a bind ends as well.
        let ends = |s: &Slot| s.key == key || own != 0 && s.modifiers & own != 0;
        let (ended, active) = self.active.drain(..).partition(ends);
        self.active = active;
        let ended: Vec<Slot> = ended;
        let commands = ended.iter().filter_map(|s| self.commands.get(s).cloned());
        Some((commands.collect(), !ended.is_empty()))
    }

    pub fn release_all(&mut self) -> Vec<String> {
        self.held.clear();
        let active = std::mem::take(&mut self.active);
        let commands = active.iter().filter_map(|s| self.commands.get(s).cloned());
        commands.collect()
    }
}
