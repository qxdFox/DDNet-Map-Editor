//! The search bar above the lists of layers, images and sounds.

use crate::app::{Editor, Mode};
use crate::keybinds::Bind;
use crate::picks::Picks;
use crate::widgets::{Button, Corners, Cut, Look, icon, set_tooltip};
use ddmap::*;
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{
    Align2, Color32, FontFamily, FontId, Id as WidgetId, Key, Margin, Modifiers, Rect, TextEdit, Ui,
};
use std::sync::mpsc::TryRecvError;

/// Whether a text contains all words of a search, in any order and case
pub fn matches(text: &str, search: &str) -> bool {
    let text = text.to_lowercase();
    let search = search.to_lowercase();
    search.split_whitespace().all(|word| text.contains(word))
}

impl Editor {
    /// What is searched for in the list that is shown
    pub fn list_filter(&self) -> &str {
        self.doc.filters[self.mode as usize].trim()
    }

    /// Shows everything again, as something new would often not match.
    pub fn clear_search(&mut self, mode: Mode) {
        self.doc.filters[mode as usize].clear();
        self.reveal_selected = true;
    }

    /// Continues in the search bar, with its text selected so that typing replaces it.
    pub fn start_search(&mut self) {
        // That window has its own.
        if self.more_settings.open {
            return;
        }
        self.show_interface = true;
        self.focus_search = true;
    }

    /// Everything a layer can be found by: its name, its type, and its image or sound
    fn layer_text(&self, layer: &Layer) -> String {
        let map = self.doc.session.map();
        let image = map.images.iter().find(|i| Some(i.id) == layer.props.image);
        let image = image.map_or("", |i| &i.name);
        let (kind, sound) = match &layer.content {
            LayerContent::Tiles(tiles) if tiles.kind.is_physics() => ("tiles physics", None),
            LayerContent::Tiles(_) => ("tiles", None),
            LayerContent::Quads(_) => ("quads", None),
            LayerContent::Sounds { sound, .. } => ("sounds", *sound),
        };
        let sound = map.sounds.iter().find(|s| Some(s.id) == sound);
        let sound = sound.map_or("", |s| &s.name);
        format!("{}\n{kind}\n{image}\n{sound}", self.layer_label(layer))
    }

    /// The layers that the search finds: of a group with a fitting name all of them
    pub fn found_layers(&self) -> Vec<Id> {
        let filter = self.doc.filters[Mode::Layers as usize].trim();
        let groups = self.doc.session.map().groups.iter().enumerate();
        let layers = groups.flat_map(|(i, group)| {
            let whole = matches(&group_label(i, group), filter);
            let layers = group.layers.iter();
            layers.filter(move |l| whole || matches(&self.layer_text(l), filter))
        });
        layers.map(|l| l.id).collect()
    }

    /// Selects what is some steps after the selected entry of the list.
    pub fn step_in_list(&mut self, step: i32) {
        match self.mode {
            Mode::Layers => {
                let next = crate::images::step(&self.found_layers(), self.doc.selected, step);
                if let Some(next) = next {
                    self.doc.select_layers(vec![next]);
                }
            }
            Mode::Images | Mode::Sounds => {
                let listed = self.listed();
                if let Some(picks) = self.picks() {
                    if let Some(next) = picks.next(step, &listed) {
                        picks.select(next);
                    }
                }
            }
        }
        self.reveal_selected = true;
    }

    /// Also selects the next image or sound.
    pub fn extend_in_list(&mut self, step: i32) {
        let listed = self.listed();
        if let Some(picks) = self.picks() {
            if let Some(next) = picks.next(step, &listed) {
                picks.extend_to(next, &listed);
            }
        }
        self.reveal_selected = true;
    }

    fn picks(&mut self) -> Option<&mut Picks> {
        match self.mode {
            Mode::Layers => None,
            Mode::Images => Some(&mut self.doc.images),
            Mode::Sounds => Some(&mut self.doc.sounds),
        }
    }

    /// The images or sounds that the list shows
    fn listed(&self) -> Vec<Id> {
        match self.mode {
            Mode::Layers => vec![],
            Mode::Images => self.sorted_images(true).iter().map(|i| i.id).collect(),
            Mode::Sounds => self.sorted_sounds(true).iter().map(|s| s.id).collect(),
        }
    }

    /// Selects the first image or sound if none is, also after others removed it.
    pub fn update_lists(&mut self) {
        match self.mode {
            Mode::Layers => {}
            Mode::Images => {
                let ids: Vec<Id> = self.sorted_images(false).iter().map(|i| i.id).collect();
                self.doc.images.update(&ids);
            }
            Mode::Sounds => {
                let ids: Vec<Id> = self.sorted_sounds(false).iter().map(|s| s.id).collect();
                self.doc.sounds.update(&ids);
            }
        }
        for i in (0..self.exports.len()).rev() {
            match self.exports[i].try_recv() {
                Ok(text) => {
                    self.exports.remove(i);
                    self.notify(text);
                }
                Err(TryRecvError::Disconnected) => drop(self.exports.remove(i)),
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    pub fn show_search(&mut self, ui: &mut Ui, mut rect: Rect) {
        let mode = self.mode;
        let id = WidgetId::new(("search in list", mode as u8));
        let filter = &mut self.doc.filters[mode as usize];
        let old = filter.clone();
        let (mut step, mut clear) = (0, false);
        let mut focus = std::mem::take(&mut self.focus_search);
        if ui.memory(|m| m.has_focus(id)) && !self.more_settings.open {
            let keys = &self.settings.keys;
            let mut chords = keys.get(Bind::Search).into_iter().flatten();
            let writes = chords.any(|c| c.writes_text());
            focus |= !writes && ui.input(|i| keys.pressed(i, Bind::Search));
            // The text field would use these keys itself.
            ui.input_mut(|i| {
                let mut count = |key| i.count_and_consume_key(Modifiers::NONE, key) as i32;
                step = count(Key::ArrowDown) - count(Key::ArrowUp);
            });
        }
        let mut corners = Corners::All;
        if !filter.is_empty() {
            // The button continues the field.
            corners = Corners::Left;
            let button = Button::new(icon::XMARK, Look::Normal, "Clear the search.");
            let button = button.size(8.0).corners(Corners::Right);
            clear |= button.show(ui, rect.cut_right(14.0), "clear").clicked();
        }
        if focus {
            ui.memory_mut(|m| m.request_focus(id));
            let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
            let end = CCursor::new(filter.chars().count());
            let all = CCursorRange::two(CCursor::new(0), end);
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), id);
        }
        let field = TextEdit::singleline(filter)
            .id(id)
            .hint_text("Search")
            .margin(Margin {
                left: 15,
                right: 3,
                top: 1,
                bottom: 1,
            });
        let show = |ui: &mut Ui| {
            let widgets = &mut ui.visuals_mut().widgets;
            for state in [
                &mut widgets.noninteractive,
                &mut widgets.inactive,
                &mut widgets.hovered,
                &mut widgets.active,
                &mut widgets.open,
            ] {
                state.corner_radius = corners.into();
            }
            ui.put(rect, field)
        };
        let response = ui.scope(show).inner;
        // Escape has already taken the focus away.
        clear |= response.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape));
        ui.painter().text(
            rect.left_center() + eframe::egui::vec2(4.0, 0.0),
            Align2::LEFT_CENTER,
            icon::MAGNIFIER,
            FontId::new(8.0, FontFamily::Name("icons".into())),
            Color32::from_white_alpha(if response.has_focus() { 255 } else { 140 }),
        );
        if response.hovered() {
            let text = match mode {
                Mode::Layers => {
                    "[{search}] Search for groups, and for layers by name, type, image or sound. Up and down select a result."
                }
                _ => "[{search}] Search by name. Up and down select a result.",
            };
            set_tooltip(ui.ctx(), text);
        }
        if clear {
            self.clear_search(mode);
        } else if *filter != old {
            self.reveal_selected = true;
        }
        if step != 0 {
            self.step_in_list(step);
        }
    }
}

pub fn group_label(index: usize, group: &Group) -> String {
    let label = format!("#{index} {}", group.props.name);
    label.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_words_have_to_match() {
        let text = "#3 FG_Tiles\ngrass_main";
        for search in ["", "  ", "fg", "GRASS", "main fg", "#3"] {
            assert!(matches(text, search), "{search}");
        }
        for search in ["x", "fg x", "#4", "tiles main2"] {
            assert!(!matches(text, search), "{search}");
        }
        assert!(matches("Übergang", "über"));
    }
}
