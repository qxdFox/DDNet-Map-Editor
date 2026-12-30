//! What the editor remembers between runs, as lines with a name and a value like in DDNet.

use std::path::Path;

const FILE: &str = "settings.cfg";

#[derive(Clone, Copy, Debug, PartialEq)]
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
    /// Whether weapons and the like are shown as in the game
    pub show_ingame: bool,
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
            show_ingame: false,
        }
    }
}

impl Settings {
    fn entries(&mut self) -> [(&'static str, &mut bool); 7] {
        [
            ("dark_mode", &mut self.dark_mode),
            ("align_quads", &mut self.align_quads),
            ("show_quad_bounds", &mut self.show_quad_bounds),
            ("select_layers", &mut self.select_layers),
            ("brush_colors", &mut self.brush_colors),
            ("show_paths", &mut self.show_paths),
            ("show_ingame", &mut self.show_ingame),
        ]
    }

    fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for (name, value) in text.lines().filter_map(|l| l.trim().split_once(' ')) {
            // Names from newer versions are skipped.
            for (entry, target) in settings.entries() {
                if entry == name {
                    *target = value.trim() == "1";
                }
            }
        }
        settings
    }

    fn write(mut self) -> String {
        let lines = self.entries();
        lines
            .map(|(name, value)| format!("{name} {}\n", *value as u8))
            .concat()
    }

    /// Without a readable file, the defaults are used.
    pub fn load(folder: Option<&Path>) -> Self {
        let text = folder.and_then(|f| std::fs::read_to_string(f.join(FILE)).ok());
        text.map_or(Self::default(), |t| Self::parse(&t))
    }

    pub fn save(self, folder: Option<&Path>) -> Result<(), String> {
        let folder = folder.ok_or("no folder for settings")?;
        std::fs::create_dir_all(folder)
            .and_then(|_| std::fs::write(folder.join(FILE), self.write()))
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_read_back() {
        let mut settings = Settings::default();
        for i in 0..settings.entries().len() {
            *settings.entries()[i].1 ^= true;
            assert_eq!(Settings::parse(&settings.write()), settings);
        }
        assert_eq!(
            Settings::parse("future 5\r\n\nnonsense"),
            Settings::default()
        );
        assert!(Settings::parse("future 5\r\ndark_mode 1\r\n").dark_mode);
    }
}
