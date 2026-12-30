//! The list of sounds with their options, and listening to them.

use crate::app::{Editor, Mode};
use crate::assets;
use crate::audio;
use crate::images::{MAX_NAME, list_look, menu_item};
use crate::keybinds::Bind;
use crate::list_search::matches;
use crate::panels::popup;
use crate::tools::{Dialog, cut};
use crate::widgets::*;
use ddmap::*;
use eframe::egui::{Align2, Color32, FontId, Rect, Sense, TextEdit, Ui, vec2};
use session::Op;
use std::path::{Path, PathBuf};
use std::sync::Arc;

enum Action {
    Name(String),
    Import,
    Replace,
    Remove,
    Export,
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

    /// The sounds in the order of the list, only those that the search finds
    fn sorted_sounds(&self) -> Vec<&Sound> {
        let filter = &self.doc.filters[Mode::Sounds as usize];
        let mut sounds: Vec<_> = self.doc.session.map().sounds.iter().collect();
        sounds.retain(|s| matches(&s.name, filter));
        sounds.sort_by(|a, b| a.name.cmp(&b.name));
        sounds
    }

    /// Selects another sound of the list.
    pub fn step_sound(&mut self, step: i32) {
        let ids: Vec<Id> = self.sorted_sounds().iter().map(|s| s.id).collect();
        if let Some(next) = crate::images::step(&ids, self.doc.selected_sound, step) {
            self.doc.selected_sound = Some(next);
        }
    }

    pub fn show_sounds(&mut self, ui: &mut Ui) {
        const ROW: f32 = 12.0;
        ui.spacing_mut().item_spacing.y = 2.0;
        let width = ui.available_width();
        // Without copying the data
        let sounds: Vec<Sound> = self.sorted_sounds().into_iter().cloned().collect();
        let mut action = None;
        let nothing = sounds.is_empty() && !self.list_filter().is_empty();
        let title = if nothing { "Nothing found" } else { "Embedded" };
        ui.vertical_centered(|ui| ui.label(title));
        for sound in &sounds {
            let rect = ui.allocate_space(vec2(width, ROW)).1;
            if !self.reveal_selected && !is_row_needed(ui, rect) {
                continue;
            }
            let used = self.is_sound_used(sound.id);
            let selected = self.doc.selected_sound == Some(sound.id);
            if selected && self.reveal_selected {
                ui.scroll_to_rect(rect, None);
            }
            let look = list_look(selected, used, false);
            let tooltip = match used {
                true => "Select sound.",
                false => "Select sound. No layer uses it.",
            };
            let button = Button::new(&sound.name, look, tooltip).margin(5.0);
            let response = button.show(ui, rect, ("sound", sound.id));
            if response.clicked() || response.secondary_clicked() {
                self.doc.selected_sound = Some(sound.id);
            }
            popup(&response, true, 130.0, |ui| {
                if let Some(chosen) = options(ui, sound) {
                    action = Some((sound, chosen));
                }
            });
        }
        ui.add_space(4.0);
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
                true => self.dialog = Some(Dialog::RemoveSound(sound)),
                false => self.remove_sound(sound),
            },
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

    pub fn remove_sound(&mut self, sound: Id) {
        self.doc
            .session
            .edit("Remove sound", Op::RemoveSound(sound));
    }

    /// Loads the file of a sound again.
    pub fn import_sound(&mut self, id: Id, path: PathBuf) {
        let mut sounds = self.doc.session.map().sounds.iter();
        let Some(old) = sounds.find(|s| s.id == id).cloned() else {
            return;
        };
        match load(&path) {
            Ok(data) => {
                let op = Op::SetSound(Box::new(Sound { data, ..old }));
                self.doc.session.edit("Re-import sound", op);
            }
            Err(e) => self.notify(format!("Could not load the sound: {e}")),
        }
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
            self.doc.selected_sound = Some(id);
        }
    }

    /// Loads the selected sound, and stops when it is gone or another map is shown.
    pub fn update_sound(&mut self) {
        let sounds = &self.doc.session.map().sounds;
        let selected = sounds
            .iter()
            .find(|s| Some(s.id) == self.doc.selected_sound);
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
        if !sounds.any(|s| Some(s.id) == self.doc.selected_sound) {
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
