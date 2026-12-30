//! The window that lists the autosaves of all maps. They open as maps without a file, because the
//! autosaves themselves are deleted after a while.

use crate::app::Editor;
use crate::assets;
use crate::map_sizes::format_size;
use crate::widgets::{list_row, set_tooltip};
use eframe::egui::{Color32, ScrollArea, Window};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

const ROW: f32 = 15.0;
/// What follows the name of a map that was opened from here
const MARK: &str = " (autosave)";

struct Autosave {
    path: PathBuf,
    name: String,
    /// Seconds since 1970
    time: u64,
    size: u64,
}

#[derive(Default)]
pub struct State {
    list: Option<Vec<Autosave>>,
}

pub fn folder() -> Option<PathBuf> {
    Some(assets::data_folder()?.join("auto"))
}

/// Reads "name_seconds.map".
pub fn parse(path: &Path) -> Option<(String, u64)> {
    let name = path.file_name()?.to_str()?.strip_suffix(".map")?;
    let (name, time) = name.rsplit_once('_')?;
    let valid = time.len() == 10 && time.bytes().all(|b| b.is_ascii_digit());
    let time = valid.then(|| time.parse().ok())??;
    Some((name.to_owned(), time))
}

/// The title of a map from this file, if it is an autosave
pub fn title(path: &Path) -> Option<String> {
    let (name, _) = parse(path).filter(|_| path.parent() == folder().as_deref())?;
    let name = name.strip_suffix(MARK).unwrap_or(&name);
    Some(format!("{name}{MARK}"))
}

fn read(folder: &Path) -> Vec<Autosave> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let read = |file: std::fs::DirEntry| {
        let path = file.path();
        let (name, time) = parse(&path)?;
        let size = file.metadata().ok()?.len();
        Some(Autosave {
            path,
            name,
            time,
            size,
        })
    };
    let mut list: Vec<Autosave> = files.filter_map(read).collect();
    list.sort_by(|a, b| (b.time, &a.name).cmp(&(a.time, &b.name)));
    list
}

fn date(seconds: u64) -> String {
    let time = UNIX_EPOCH + Duration::from_secs(seconds);
    let time = chrono::DateTime::<chrono::Local>::from(time);
    time.format("%Y-%m-%d %H:%M").to_string()
}

impl Editor {
    pub fn show_autosaves(&mut self) {
        self.autosaves.list = Some(folder().map(|f| read(&f)).unwrap_or_default());
    }

    pub fn autosaves_window(&mut self) {
        let Some(list) = &self.autosaves.list else {
            return;
        };
        let (mut open, mut chosen) = (true, None);
        Window::new("Autosaves")
            .open(&mut open)
            .collapsible(false)
            .default_size([300.0, 260.0])
            .default_pos([340.0, 80.0])
            .show(&self.ctx, |ui| {
                if list.is_empty() {
                    ui.weak("There are no autosaves yet.");
                }
                let area = ScrollArea::vertical().auto_shrink([false; 2]);
                area.show_rows(ui, ROW, list.len(), |ui, rows| {
                    for autosave in &list[rows] {
                        let weak = ui.visuals().weak_text_color();
                        let time = date(autosave.time);
                        let size = format!("  {}", format_size(autosave.size as usize));
                        let parts = [
                            (time.as_str(), weak),
                            ("  ", weak),
                            (autosave.name.as_str(), Color32::WHITE),
                            (size.as_str(), weak),
                        ];
                        let row = list_row(ui, ROW, false, &parts);
                        if row.hovered() {
                            let tooltip = "Open this autosave in a new tab. Your map file stays as it is until you save over it.";
                            set_tooltip(ui.ctx(), tooltip);
                        }
                        if row.clicked() {
                            chosen = Some(autosave.path.clone());
                        }
                    }
                });
            });
        if let Some(path) = chosen {
            self.load_next.push_back((path, None));
        }
        if !open {
            self.autosaves.list = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autosaves_are_recognized_by_their_name() {
        let parse = |name| parse(Path::new(name));
        let expected = Some(("my_map".to_owned(), 1_700_000_000));
        assert_eq!(parse("auto/my_map_1700000000.map"), expected);
        assert_eq!(parse("my_map_170000000.map"), None);
        assert_eq!(parse("my_map.map"), None);
        assert_eq!(parse("my_map_1700000000.png"), None);
        assert_eq!(title(Path::new("maps/my_map_1700000000.map")), None);
        let folder = folder().unwrap();
        let expected = Some("my_map (autosave)".to_owned());
        assert_eq!(title(&folder.join("my_map_1700000000.map")), expected);
        let again = folder.join("my_map (autosave)_1700000000.map");
        assert_eq!(title(&again), expected);
    }
}
