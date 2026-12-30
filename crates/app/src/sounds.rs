//! The list of sounds with their options, and listening to them.

use crate::app::{Editor, Mode};
use crate::assets;
use crate::audio;
use crate::images::{MAX_NAME, SELECT_ALL, count, import_result, menu_item};
use crate::keybinds::Bind;
use crate::list_search::matches;
use crate::map_sizes::format_size;
use crate::panels::popup;
use crate::picks;
use crate::tools::Dialog;
use crate::widgets::*;
use ddmap::*;
use eframe::egui::{Align2, Color32, FontId, Rect, Sense, TextEdit, Ui, vec2};
use session::Op;
use session::net::cut;
use std::path::{Path, PathBuf};
use std::sync::Arc;

enum Action {
    Name(String),
    Import,
    Replace,
    Remove,
    Export,
    SelectAll,
}

fn options(ui: &mut Ui, sound: &Sound) -> Option<Action> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.label("Name:");
        let mut name = sound.name.clone();
        let edit = TextEdit::singleline(&mut name).char_limit(MAX_NAME);
        if ui.add(edit).changed() {
            action = Some(Action::Name(cut(&name, MAX_NAME)));
        }
    });
    for (text, tooltip, chosen) in [
        (
            "Re-import",
            "Re-import the sound from the mapres folder.",
            Action::Import,
        ),
        (
            "Replace",
            "Replace the sound with a new one.",
            Action::Replace,
        ),
        ("Remove", "Remove the sound from the map.", Action::Remove),
        (
            "Export",
            "Export the sound to a separate file.",
            Action::Export,
        ),
        ("Select all", SELECT_ALL, Action::SelectAll),
    ] {
        if menu_item(ui, text, tooltip) {
            action = Some(chosen);
        }
    }
    action
}

fn batch_options(ui: &mut Ui, number: usize) -> Option<Action> {
    ui.label(format!("{} selected", count(number, "sound")));
    let mut action = None;
    for (text, tooltip, chosen) in [
        (
            "Re-import",
            "Re-import the sounds from the mapres folder.",
            Action::Import,
        ),
        ("Remove", "Remove the sounds from the map.", Action::Remove),
        (
            "Export",
            "Export the sounds to separate files in a folder.",
            Action::Export,
        ),
        ("Select all", SELECT_ALL, Action::SelectAll),
    ] {
        if menu_item(ui, text, tooltip) {
            action = Some(chosen);
        }
    }
    action
}

fn load(path: &Path) -> Result<Arc<Vec<u8>>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    audio::check(&bytes)?;
    Ok(Arc::new(bytes))
}

fn time(seconds: f64) -> String {
    let seconds = seconds as u64;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

impl Editor {
    pub fn is_sound_used(&self, id: Id) -> bool {
        let uses = |l: &Layer| matches!(l.content, LayerContent::Sounds { sound, .. } if sound == Some(id));
        self.doc.session.map().layers().any(uses)
    }

    /// The sounds in the order of the list, all or only those that the search finds
    pub fn sorted_sounds(&self, found: bool) -> Vec<&Sound> {
        let filter = &self.doc.filters[Mode::Sounds as usize];
        let mut sounds: Vec<_> = self.doc.session.map().sounds.iter().collect();
        sounds.retain(|s| !found || matches(&s.name, filter));
        sounds.sort_by(|a, b| a.name.cmp(&b.name));
        sounds
    }

    pub fn show_sounds(&mut self, ui: &mut Ui) {
        const ROW: f32 = 12.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = ui.available_width();
        // Without copying the data
        let sounds: Vec<Sound> = self.sorted_sounds(true).into_iter().cloned().collect();
        let ids: Vec<Id> = sounds.iter().map(|s| s.id).collect();
        let (mut action, mut batch) = (None, None);
        let nothing = sounds.is_empty() && !self.list_filter().is_empty();
        list_title(ui, if nothing { "Nothing found" } else { "Embedded" });
        for sound in &sounds {
            let mut rect = ui.allocate_space(vec2(width, ROW + 2.0)).1;
            rect.set_height(ROW);
            if !self.reveal_selected && !is_row_needed(ui, rect) {
                continue;
            }
            let used = self.is_sound_used(sound.id);
            if self.reveal_selected && self.doc.sounds.current() == Some(sound.id) {
                ui.scroll_to_rect(rect, None);
            }
            let look = picks::look(self.doc.sounds.contains(sound.id), used, false);
            let button = Button::new(&sound.name, look, "").margin(1.0);
            let response = button.show(ui, rect, ("sound", sound.id));
            if response.hovered() {
                let problem = if used { "" } else { " No layer uses it." };
                let size = self.sound_size(&[sound]);
                let text = format!("Select sound. {} ({size}).{problem}", sound.name);
                set_tooltip(ui.ctx(), &text);
            }
            self.doc.sounds.click(ui, &response, sound.id, &ids);
            popup(&response, true, 130.0, |ui| {
                let picked = self.doc.sounds.among(&ids).len();
                if picked > 1 {
                    batch = batch_options(ui, picked);
                } else if let Some(chosen) = options(ui, sound) {
                    action = Some((sound, chosen));
                }
            });
        }
        list_separator(ui);
        ui.add_space(5.0);
        let rect = ui.allocate_space(vec2(width, ROW)).1;
        let tooltip = "Load a new sound to use in the map.";
        if Button::new("Add sound", Look::Normal, tooltip)
            .show(ui, rect, "add")
            .clicked()
        {
            self.clear_search(Mode::Sounds);
            self.add_sound();
        }
        if let Some((sound, action)) = action {
            self.change_sound(sound, action);
        }
        if let Some(action) = batch {
            let picked: Vec<Sound> = sounds
                .into_iter()
                .filter(|s| self.doc.sounds.contains(s.id))
                .collect();
            self.change_sounds(picked, action);
        }
    }

    fn change_sounds(&mut self, sounds: Vec<Sound>, action: Action) {
        match action {
            // These are only for a single one.
            Action::Name(_) | Action::Replace => {}
            Action::Import => {
                self.doc.session.begin_group("Re-import sounds");
                let mut problems = vec![];
                for sound in &sounds {
                    let mut files = assets::find_mapres(&format!("{}.opus", sound.name));
                    let result = match files.len() {
                        0 => Err("is not in the mapres folder".into()),
                        1 => self.load_sound_again(sound.id, &files.remove(0)),
                        _ => Err("is there several times, so choose one for it alone".into()),
                    };
                    problems.extend(result.err().map(|e| format!("'{}' {e}", sound.name)));
                }
                self.doc.session.end_group();
                self.notify(import_result(sounds.len(), "sound", &problems));
            }
            Action::Remove => {
                let ids: Vec<Id> = sounds.iter().map(|s| s.id).collect();
                match ids.iter().any(|id| self.is_sound_used(*id)) {
                    true => self.dialog = Some(Dialog::RemoveSounds(ids)),
                    false => self.remove_sounds(&ids),
                }
            }
            Action::Export => {
                let Some(folder) = assets::choose_target_folder() else {
                    return;
                };
                let files = sounds.into_iter().map(|s| (s.name, s.data)).collect();
                let encode = |data: Arc<Vec<u8>>| Ok(data.to_vec());
                let export = assets::export(&self.ctx, folder, "opus", files, encode);
                self.exports.push(export);
            }
            Action::SelectAll => self.select_all_sounds(),
        }
    }

    fn select_all_sounds(&mut self) {
        let ids: Vec<Id> = self.sorted_sounds(true).iter().map(|s| s.id).collect();
        self.doc.sounds.select_all(&ids);
    }

    /// How much of the map file the selected sounds take up
    fn sound_size(&self, sounds: &[&Sound]) -> String {
        let sizes: Option<usize> = sounds.iter().map(|s| self.map_sizes.get(&s.data)).sum();
        match sizes {
            Some(size) => format!("{} in the map file", format_size(size)),
            None => "measuring...".into(),
        }
    }

    fn change_sound(&mut self, old: &Sound, action: Action) {
        let sound = old.id;
        match action {
            Action::Name(name) => {
                let op = Op::RenameSound { sound, name };
                self.doc.session.edit("Rename sound", op);
            }
            Action::Import => {
                let mut files = assets::find_mapres(&format!("{}.opus", old.name));
                match files.len() {
                    0 => {
                        let text = "There is no sound '{}' in the mapres folder.";
                        self.notify(text.replace("{}", &old.name));
                    }
                    1 => self.import_sound(sound, files.remove(0)),
                    _ => self.dialog = Some(Dialog::ImportSound(sound, files)),
                }
            }
            Action::Replace => {
                if let Some((name, data)) = self.choose_sound(Some(sound)) {
                    let new = Sound {
                        name,
                        data,
                        ..old.clone()
                    };
                    self.doc
                        .session
                        .edit("Replace sound", Op::SetSound(Box::new(new)));
                }
            }
            Action::Remove => match self.is_sound_used(sound) {
                true => self.dialog = Some(Dialog::RemoveSounds(vec![sound])),
                false => self.remove_sounds(&[sound]),
            },
            Action::SelectAll => self.select_all_sounds(),
            Action::Export => {
                let name = format!("{}.opus", old.name);
                let Some(path) = assets::choose_target("Opus sounds", "opus", &name) else {
                    return;
                };
                self.notify(match std::fs::write(&path, &old.data[..]) {
                    Ok(()) => format!("Saved '{}'", path.display()),
                    Err(e) => format!("Could not save '{}': {e}", path.display()),
                });
            }
        }
    }

    pub fn remove_sounds(&mut self, sounds: &[Id]) {
        self.doc.session.begin_group(match sounds.len() {
            1 => "Remove sound",
            _ => "Remove sounds",
        });
        for id in sounds {
            self.doc.session.edit("Remove sound", Op::RemoveSound(*id));
        }
        self.doc.session.end_group();
    }

    /// Loads the file of a sound again.
    pub fn import_sound(&mut self, id: Id, path: PathBuf) {
        if let Err(e) = self.load_sound_again(id, &path) {
            self.notify(format!("The sound {e}"));
        }
    }

    fn load_sound_again(&mut self, id: Id, path: &Path) -> Result<(), String> {
        let mut sounds = self.doc.session.map().sounds.iter();
        let Some(old) = sounds.find(|s| s.id == id).cloned() else {
            return Ok(());
        };
        let data = load(path).map_err(|e| format!("could not be loaded: {e}"))?;
        let op = Op::SetSound(Box::new(Sound { data, ..old }));
        self.doc.session.edit("Re-import sound", op);
        Ok(())
    }

    /// Asks for a sound whose name no other than `except` has.
    fn choose_sound(&mut self, except: Option<Id>) -> Option<(String, Arc<Vec<u8>>)> {
        let path = assets::choose_file("Opus sounds", &["opus"], "mapres")?;
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let name = cut(&name, MAX_NAME);
        let mut sounds = self.doc.session.map().sounds.iter();
        if sounds.any(|s| s.name == name && Some(s.id) != except) {
            self.notify(format!("The map already has a sound called '{name}'"));
            return None;
        }
        match load(&path) {
            Ok(data) => Some((name, data)),
            Err(e) => {
                self.notify(format!("Could not load the sound: {e}"));
                None
            }
        }
    }

    pub fn add_sound(&mut self) {
        let Some((name, data)) = self.choose_sound(None) else {
            return;
        };
        let sound = Sound {
            id: self.doc.session.new_id(),
            name,
            external: false,
            data,
        };
        let (id, index) = (sound.id, self.doc.session.map().sounds.len() as u32);
        let sound = Box::new(sound);
        let op = Op::InsertSound { index, sound };
        if self.doc.session.edit("Add sound", op) {
            self.doc.sounds.select(id);
        }
    }

    /// Loads the selected sound, and stops when it is gone or another map is shown.
    pub fn update_sound(&mut self) {
        let sounds = &self.doc.session.map().sounds;
        let selected = sounds
            .iter()
            .find(|s| Some(s.id) == self.doc.sounds.current());
        let selected = selected.map(|s| s.data.clone());
        // Maps without a selected sound do not cost anything.
        self.player.load(selected.as_ref());
        if let Err(e) = self.player.update() {
            self.notify(format!("Could not play the sound: {e}"));
        }
        if self.player.is_playing() || self.player.is_loading() {
            self.ctx.request_repaint();
        }
        let typing = self.ctx.wants_keyboard_input();
        let space = self.pressed(Bind::PlaySound);
        if self.mode == Mode::Sounds && space && !typing && self.dialog.is_none() {
            self.toggle_sound();
        }
    }

    fn toggle_sound(&mut self) {
        if self.player.is_playing() {
            self.player.pause();
        } else if let Err(e) = self.player.play() {
            self.notify(format!("Could not play the sound: {e}"));
        }
    }

    /// Play, stop and the position in the selected sound
    pub fn show_sound_controls(&mut self, ui: &mut Ui, mut bar: Rect) {
        let mut sounds = self.doc.session.map().sounds.iter();
        if !sounds.any(|s| Some(s.id) == self.doc.sounds.current()) {
            return;
        }
        let mut button = |icon, tooltip| {
            let rect = bar.cut_left(bar.height());
            bar.cut_left(2.0);
            Button::new(icon, Look::Normal, tooltip)
                .show(ui, rect, tooltip)
                .clicked()
        };
        let icon = match self.player.is_playing() {
            true => icon::PAUSE,
            false => icon::PLAY,
        };
        let toggle = button(icon, "[{play_sound}] Play/pause audio preview.");
        let stop = button(icon::STOP, "Stop audio preview.");
        if toggle {
            self.toggle_sound();
        }
        if stop {
            self.player.pause();
            self.player.seek(0.0);
        }
        bar.cut_left(3.0);
        const ROUND: f32 = 5.0;
        let mut rest = bar;
        rest.cut_left(210.0);
        let bar = bar.cut_left(bar.width().min(200.0)).shrink2(vec2(0.0, 2.5));
        let response = ui.interact(bar, ui.id().with("seek"), Sense::click_and_drag());
        if response.hovered() {
            set_tooltip(ui.ctx(), "Position in the sound.");
        }
        let pressed = response.is_pointer_button_down_on();
        if let (true, Some(at)) = (pressed, response.interact_pointer_pos()) {
            let position = (at.x - bar.min.x - ROUND) / (bar.width() - 2.0 * ROUND);
            self.player.seek(position as f64);
        }
        let [now, length] = self.player.time();
        let painter = ui.painter();
        painter.rect_filled(bar, ROUND, Color32::from_black_alpha(128));
        let part = if length > 0.0 { now / length } else { 0.0 } as f32;
        let mut filled = bar;
        filled.set_width(2.0 * ROUND + (bar.width() - 2.0 * ROUND) * part);
        painter.rect_filled(filled, ROUND, Color32::from_white_alpha(128));
        let text = match self.player.is_loading() {
            true => "Loading...".into(),
            false => format!("{} / {}", time(now), time(length)),
        };
        let font = FontId::proportional(bar.height() * 0.6);
        let center = Align2::CENTER_CENTER;
        painter.text(bar.center(), center, text, font, Color32::WHITE);

        let picked = self.sorted_sounds(true);
        let mut picked: Vec<_> = picked
            .into_iter()
            .filter(|s| self.doc.sounds.contains(s.id))
            .collect();
        if picked.len() < 2 {
            let current = self.doc.session.map().sounds.iter();
            picked = current
                .filter(|s| Some(s.id) == self.doc.sounds.current())
                .collect();
        }
        let mut text = self.sound_size(&picked);
        if picked.len() > 1 {
            text = format!("{},  {text}", count(picked.len(), "sound"));
        }
        let font = FontId::proportional(12.0);
        let left = Align2::LEFT_CENTER;
        painter.text(rest.left_center(), left, text, font, Color32::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_have_minutes_and_seconds() {
        assert_eq!(time(0.99), "00:00");
        assert_eq!(time(75.0), "01:15");
        assert_eq!(time(6000.0), "100:00");
    }
}
