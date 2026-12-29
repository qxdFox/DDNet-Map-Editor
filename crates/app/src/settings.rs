//! What the editor remembers between runs, as lines with a name and a value like in DDNet.

use std::path::Path;

const FILE: &str = "settings.cfg";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Settings {
    pub dark_mode: bool,
}

impl Settings {
    fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for line in text.lines() {
            // Names from newer versions are skipped.
            if let Some(("dark_mode", value)) = line.trim().split_once(' ') {
                settings.dark_mode = value.trim() == "1";
            }
        }
        settings
    }

    fn write(&self) -> String {
        format!("dark_mode {}\n", self.dark_mode as u8)
    }

    /// Without a readable file, the defaults are used.
    pub fn load(folder: Option<&Path>) -> Self {
        let text = folder.and_then(|f| std::fs::read_to_string(f.join(FILE)).ok());
        text.map_or(Self::default(), |t| Self::parse(&t))
    }

    pub fn save(&self, folder: Option<&Path>) -> Result<(), String> {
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
        for dark_mode in [false, true] {
            let settings = Settings { dark_mode };
            assert_eq!(Settings::parse(&settings.write()), settings);
        }
        assert_eq!(
            Settings::parse("future 5\r\n\nnonsense"),
            Settings::default()
        );
        assert!(Settings::parse("future 5\r\ndark_mode 1\r\n").dark_mode);
    }
}
