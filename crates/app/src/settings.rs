//! What the editor remembers between runs, as lines with a name and a value like in DDNet.

use crate::keybinds::Keybinds;
use session::net::{NAME_BYTES, cut};
use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

const FILE: &str = "settings.cfg";
const LAST_MAPS: &str = "last_maps.txt";
const BIND: &str = "bind ";
const DDNET: &str = "ddnet ";
const NAME: &str = "coop_name";
pub const ADDRESS_LENGTH: usize = 128;
pub const SCALES: [u32; 5] = [75, 90, 100, 110, 125];

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub dark_mode: bool,
    pub align_quads: bool,
    pub show_quad_bounds: bool,
    /// Whether Ctrl+right click selects the layer of a tile
    pub select_layers: bool,
    /// Whether the brush has the color of the layer
    pub brush_colors: bool,
    /// Whether the ways of quads with position envelopes are shown
    pub show_paths: bool,
    /// Whether points of envelopes are dragged in both directions at once
    pub free_points: bool,
    pub snap_points: bool,
    /// Whether the last point of an envelope follows the first one
    pub close_loops: bool,
    /// Whether weapons and the like are shown as in the game
    pub show_ingame: bool,
    /// How visible the entities are while testing a map, in percent. The design fades out for them.
    pub entities: u32,
    /// Whether the maps of the last time are opened at the start
    pub reopen_maps: bool,
    /// Minutes between autosaves, or 0 for none
    pub autosave_minutes: u32,
    /// For each map
    pub autosave_count: u32,
    /// Size of the interface in percent
    pub scale: u32,
    /// Whether the point under the mouse stays in place, and not the middle of the window
    pub zoom_to_cursor: bool,
    /// How fast the wheel and the keys zoom, in percent
    pub zoom_speed: u32,
    /// How far the keys move the view, in percent
    pub move_speed: u32,
    /// Whether the corner of the map shows how fast the editor draws
    pub show_fps: bool,
    /// Whether this has a graph
    pub debug_graph: bool,
    /// While testing a map
    pub show_hitboxes: bool,
    /// Next to the names of the others
    pub show_pings: bool,
    /// Whether to test together over UDP as well, if the host and the guest both want it
    pub use_udp: bool,
    /// Whether this has facts about the window and the map
    pub debug_details: bool,
    pub coop_name: String,
    pub coop_port: u32,
    /// Whether maps are hosted through the relay
    pub use_relay: bool,
    pub relay_address: String,
    /// Whether the password store of the system has the key of the relay
    pub remember_relay_key: bool,
    pub keys: Keybinds,
    /// Numbers that are used instead of those from DDNet
    pub ddnet: BTreeMap<String, i32>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark_mode: false,
            align_quads: true,
            show_quad_bounds: false,
            select_layers: true,
            brush_colors: true,
            show_paths: false,
            free_points: true,
            snap_points: true,
            close_loops: false,
            show_ingame: false,
            entities: 0,
            reopen_maps: false,
            autosave_minutes: 5,
            autosave_count: 10,
            scale: 100,
            zoom_to_cursor: true,
            zoom_speed: 100,
            move_speed: 100,
            show_fps: false,
            debug_graph: true,
            show_hitboxes: false,
            show_pings: true,
            use_udp: true,
            debug_details: true,
            // Not the name of the user account, as that is often a real name.
            coop_name: "nameless tee".into(),
            // Scripted test runs must not get in the way of a real session.
            coop_port: session::net::DEFAULT_PORT as u32 + cfg!(feature = "script") as u32 * 95,
            use_relay: false,
            relay_address: String::new(),
            remember_relay_key: false,
            keys: Default::default(),
            ddnet: Default::default(),
        }
    }
}

enum Value<'a> {
    Switch(&'a mut bool),
    Number(&'a mut u32, RangeInclusive<u32>),
    /// With the most bytes it can have
    Text(&'a mut String, usize),
}

impl Settings {
    fn entries(&mut self) -> [(&'static str, Value<'_>); 29] {
        use Value::*;
        [
            ("dark_mode", Switch(&mut self.dark_mode)),
            ("align_quads", Switch(&mut self.align_quads)),
            ("show_quad_bounds", Switch(&mut self.show_quad_bounds)),
            ("select_layers", Switch(&mut self.select_layers)),
            ("brush_colors", Switch(&mut self.brush_colors)),
            ("show_paths", Switch(&mut self.show_paths)),
            ("free_points", Switch(&mut self.free_points)),
            ("snap_points", Switch(&mut self.snap_points)),
            ("close_loops", Switch(&mut self.close_loops)),
            ("show_ingame", Switch(&mut self.show_ingame)),
            ("entities", Number(&mut self.entities, 0..=100)),
            ("show_hitboxes", Switch(&mut self.show_hitboxes)),
            ("show_pings", Switch(&mut self.show_pings)),
            ("use_udp", Switch(&mut self.use_udp)),
            ("reopen_maps", Switch(&mut self.reopen_maps)),
            (
                "autosave_minutes",
                Number(&mut self.autosave_minutes, 0..=120),
            ),
            ("autosave_count", Number(&mut self.autosave_count, 1..=100)),
            (
                "scale",
                Number(&mut self.scale, SCALES[0]..=SCALES[SCALES.len() - 1]),
            ),
            ("zoom_to_cursor", Switch(&mut self.zoom_to_cursor)),
            ("zoom_speed", Number(&mut self.zoom_speed, 25..=400)),
            ("move_speed", Number(&mut self.move_speed, 25..=400)),
            ("show_fps", Switch(&mut self.show_fps)),
            ("debug_graph", Switch(&mut self.debug_graph)),
            ("debug_details", Switch(&mut self.debug_details)),
            (NAME, Text(&mut self.coop_name, NAME_BYTES)),
            ("coop_port", Number(&mut self.coop_port, 1024..=65535)),
            ("use_relay", Switch(&mut self.use_relay)),
            (
                "relay_address",
                Text(&mut self.relay_address, ADDRESS_LENGTH),
            ),
            ("remember_relay_key", Switch(&mut self.remember_relay_key)),
        ]
    }

    fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for line in text.lines() {
            if let Some(bind) = line.strip_prefix(BIND) {
                settings.keys.read(bind);
                continue;
            }
            if let Some((name, value)) = line.strip_prefix(DDNET).and_then(|l| l.split_once(' ')) {
                let value = value.trim().parse().ok();
                settings.ddnet.extend(value.map(|v| (name.to_owned(), v)));
                continue;
            }
            let Some((name, new)) = line.split_once(' ') else {
                continue;
            };
            // Names from newer versions are skipped.
            for (entry, target) in settings.entries() {
                match target {
                    _ if entry != name => {}
                    Value::Switch(value) => *value = new.trim() == "1",
                    Value::Number(value, range) => {
                        if let Ok(new) = new.trim().parse::<u32>() {
                            *value = new.clamp(*range.start(), *range.end());
                        }
                    }
                    Value::Text(value, length) => *value = cut(new, length),
                }
            }
        }
        settings
    }

    fn write(&self) -> String {
        let mut copy = self.clone();
        let entries = copy.entries().map(|(name, value)| match value {
            Value::Switch(value) => format!("{name} {}\n", *value as u8),
            Value::Number(value, _) => format!("{name} {value}\n"),
            Value::Text(value, _) => format!("{name} {value}\n"),
        });
        let binds = self.keys.write().map(|line| format!("{BIND}{line}\n"));
        let numbers = self.ddnet.iter();
        let numbers = numbers.map(|(name, value)| format!("{DDNET}{name} {value}\n"));
        entries.into_iter().chain(binds).chain(numbers).collect()
    }

    /// Without a readable file, the defaults are used. The name comes from DDNet at first, whose
    /// files are only read.
    pub fn load(folder: Option<&Path>, ddnet: Option<&Path>) -> Self {
        let read = |folder: Option<&Path>, file| std::fs::read_to_string(folder?.join(file)).ok();
        let text = read(folder, FILE).unwrap_or_default();
        let mut settings = Self::parse(&text);
        if !text.lines().any(|l| l.starts_with(NAME)) {
            let config = read(ddnet, "settings_ddnet.cfg").unwrap_or_default();
            if let Some(name) = player_name(&config) {
                settings.coop_name = name;
            }
        }
        settings
    }

    pub fn save(&self, folder: Option<&Path>) -> Result<(), String> {
        write_file(folder, FILE, &self.write())
    }
}

fn write_file(folder: Option<&Path>, name: &str, text: &str) -> Result<(), String> {
    let folder = folder.ok_or("no folder for settings")?;
    std::fs::create_dir_all(folder)
        .and_then(|_| std::fs::write(folder.join(name), text))
        .map_err(|e| e.to_string())
}

/// The name of the player in the settings of DDNet, where values are in quotes
fn player_name(config: &str) -> Option<String> {
    let mut lines = config.lines().rev();
    let value = lines.find_map(|l| l.trim().strip_prefix("player_name "))?;
    let value = value.trim();
    let name = match value.strip_prefix('"') {
        Some(quoted) => {
            let mut name = String::new();
            let mut chars = quoted.chars();
            while let Some(c) = chars.next().filter(|c| *c != '"') {
                name.push(match c {
                    '\\' => chars.next()?,
                    c => c,
                });
            }
            name
        }
        None => value.to_owned(),
    };
    let name = name.trim();
    (!name.is_empty()).then(|| cut(name, NAME_BYTES))
}

/// The maps that were open the last time. They have a file of their own, as it changes more often.
pub fn load_last_maps(folder: Option<&Path>) -> Vec<PathBuf> {
    let text = folder.and_then(|f| std::fs::read_to_string(f.join(LAST_MAPS)).ok());
    let text = text.unwrap_or_default();
    text.lines()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .collect()
}

pub fn save_last_maps(folder: Option<&Path>, maps: &[PathBuf]) -> Result<(), String> {
    // The next start can be in another folder.
    let full = maps.iter().filter_map(|p| std::path::absolute(p).ok());
    let lines = full.filter_map(|p| Some(format!("{}\n", p.to_str()?)));
    write_file(folder, LAST_MAPS, &lines.collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keybinds::Bind;

    #[test]
    fn settings_are_read_back() {
        let mut settings = Settings::default();
        for i in 0..settings.entries().len() {
            match &mut settings.entries()[i].1 {
                Value::Switch(value) => **value ^= true,
                Value::Number(value, range) => **value = *range.end(),
                Value::Text(value, _) => **value = " a \"tee\" ".into(),
            }
            assert_eq!(Settings::parse(&settings.write()), settings);
        }
        settings.coop_name.clear();
        settings.ddnet.insert("cl_antiping".into(), 1);
        settings.keys.set(Bind::Save, 0, None);
        assert_eq!(Settings::parse(&settings.write()), settings);
        assert_eq!(
            Settings::parse("future 5\r\n\nnonsense"),
            Settings::default()
        );
        assert!(Settings::parse("future 5\r\ndark_mode 1\r\n").dark_mode);
    }

    #[test]
    fn wrong_numbers_do_no_harm() {
        let settings = Settings::parse("scale 0\nautosave_count 0\ncoop_port 99999\nzoom_speed x");
        assert_eq!((settings.scale, settings.autosave_count), (SCALES[0], 1));
        assert_eq!((settings.coop_port, settings.zoom_speed), (65535, 100));
    }

    #[test]
    fn the_first_name_is_the_one_from_ddnet() {
        let name = |config| player_name(config);
        let config = "player_clan \"x\"\r\nplayer_name \"a \\\"b\\\\\"\r\ndummy_name \"d\"\r\n";
        assert_eq!(name(config).as_deref(), Some("a \"b\\"));
        assert_eq!(name("player_name tee").as_deref(), Some("tee"));
        assert_eq!(name("player_name \"\"\ndummy_name \"d\""), None);
        assert_eq!(name(""), None);
        // Names have as many bytes as in DDNet, without half a character at the end.
        let long = name("player_name \"123456789012345678\"");
        assert_eq!(long.as_deref(), Some("123456789012345"));
        let wide = name("player_name \"ああああああ\"");
        assert_eq!(wide.as_deref(), Some("あああああ"));
        assert_eq!(
            name("player_name 12345678901234é").as_deref(),
            Some("12345678901234")
        );

        let folder = std::env::temp_dir().join(format!("ddmap-settings-{}", std::process::id()));
        let (own, ddnet) = (folder.join("own"), folder.join("ddnet"));
        std::fs::create_dir_all(&ddnet).unwrap();
        std::fs::write(ddnet.join("settings_ddnet.cfg"), "player_name \"tee\"\n").unwrap();
        let first = Settings::load(Some(&own), Some(&ddnet));
        let mut changed = first.clone();
        changed.coop_name = "other".into();
        changed.save(Some(&own)).unwrap();
        let second = Settings::load(Some(&own), Some(&ddnet));
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(first.coop_name, "tee");
        assert_eq!(second.coop_name, "other");
    }

    #[test]
    fn last_maps_have_full_paths() {
        let folder = std::env::temp_dir().join(format!("ddmap-last-{}", std::process::id()));
        let maps = ["Cargo.toml".into(), "missing.map".into()];
        save_last_maps(Some(&folder), &maps).unwrap();
        let read = load_last_maps(Some(&folder));
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(read, [std::path::absolute("Cargo.toml").unwrap()]);
    }
}
