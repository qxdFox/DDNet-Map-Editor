//! The prompt (Ctrl+P): finds nearly everything the editor can do by typing a part of its name.

use crate::app::{Editor, Mode, Panel, SaveTo, TileInfo};
use crate::documents::Shown;
use crate::proof::Mode as Proof;
use ddmap::*;
use eframe::egui::{
    Align2, Color32, FontId, Key, Modal, Modifiers, ScrollArea, Sense, TextEdit, vec2,
};
use session::game_tiles;

const ROW: f32 = 15.0;
const WIDTH: f32 = 620.0;

type Run = Box<dyn Fn(&mut Editor)>;

struct Action {
    name: String,
    description: String,
    run: Run,
}

pub struct Prompt {
    actions: Vec<Action>,
    filter: String,
    /// The row that Enter runs
    selected: usize,
}

/// Whether a name has all characters of the filter in the same order
fn matches(name: &str, filter: &str) -> bool {
    let mut name = name.chars().flat_map(char::to_lowercase);
    let mut wanted = filter.chars().filter(|c| !c.is_whitespace());
    wanted.all(|c| c.to_lowercase().all(|c| name.any(|n| n == c)))
}

/// Which names fit, with those first that have the filter in one piece
fn find<'a>(names: impl Iterator<Item = &'a str>, filter: &str) -> Vec<usize> {
    let filter = filter.trim().to_lowercase();
    let mut found: Vec<_> = names
        .enumerate()
        .filter(|(_, name)| matches(name, &filter))
        .map(|(i, name)| (!name.to_lowercase().contains(&filter), i))
        .collect();
    found.sort();
    found.into_iter().map(|(_, i)| i).collect()
}

impl Editor {
    /// Everything that is possible at the moment
    fn actions(&self) -> Vec<Action> {
        let mut actions = vec![];
        let mut add = |possible: bool, name: &str, description: &str, run: Run| {
            if possible {
                let name = name.to_owned();
                let description = self.settings.keys.fill(description);
                actions.push(Action {
                    name,
                    description,
                    run,
                });
            }
        };
        let map = self.doc.session.map();
        let layer = self.selected_layer();
        let kind = layer.and_then(Layer::tiles).map(|t| t.kind);
        let (quads, sources) = (self.quads().is_some(), self.sources().is_some());
        let (undo, redo) = self.doc.session.history();

        add(
            true,
            "Show help",
            "[{help}] Open the DDNet Wiki page about mapping in a web browser.",
            Box::new(|e| e.show_help()),
        );
        add(
            true,
            "Exit",
            "Exit from the editor.",
            Box::new(|e| e.quit()),
        );
        add(
            kind.is_some(),
            "Brush picker",
            "[{pin_picker}, Hold {pick_tiles}] Toggle brush picker.",
            Box::new(|e| e.picker_pinned ^= true),
        );
        add(
            true,
            "Toggle grid",
            "[{grid}] Toggle grid.",
            Box::new(|e| e.doc.grid.is_on ^= true),
        );
        if let Some(id) = layer.map(|l| l.id) {
            let possible = game_tiles::offset(map, id).is_some();
            for (name, index) in game_tiles::CHOICES {
                add(
                    possible,
                    &format!("Game tiles: {name}"),
                    "Construct game tiles from this layer.",
                    Box::new(move |e| e.construct_game_tiles(id, index)),
                );
            }
            add(
                kind != Some(TilesKind::Game),
                "Delete layer",
                "Delete the layer.",
                Box::new(move |e| e.delete_layer(id)),
            );
        }
        add(
            true,
            "Clean up game tiles",
            "Remove game tiles without a tile in another layer.",
            Box::new(|e| e.clean_up_game_tiles()),
        );
        add(
            true,
            "Add group",
            "Add a new group.",
            Box::new(|e| e.add_empty_group()),
        );
        add(
            true,
            "Reset zoom",
            "Zoom to normal and remove editor offset.",
            Box::new(|e| e.doc.camera.reset_zoom()),
        );
        add(
            true,
            "Zoom out",
            "[{zoom_out}] Zoom out.",
            Box::new(|e| e.doc.camera.zoom_by(1.331, [0.5; 2])),
        );
        add(
            true,
            "Zoom in",
            "[{zoom_in}] Zoom in.",
            Box::new(|e| e.doc.camera.zoom_by(1.0 / 1.331, [0.5; 2])),
        );
        add(
            true,
            "Refocus",
            "[{refocus}] Restore map focus.",
            Box::new(|e| e.doc.camera.refocus(e.doc.proof.focus())),
        );
        add(
            true,
            "Go to position",
            "Go to a position on the map.",
            Box::new(|e| e.ask_for_position()),
        );
        add(
            true,
            "Proof",
            "Toggle proof borders, which show what players can see with default zoom.",
            Box::new(|e| {
                e.set_proof_mode(match e.doc.proof.mode {
                    Proof::Off => Proof::Ingame,
                    _ => Proof::Off,
                })
            }),
        );
        add(
            true,
            "Preview zoom",
            "Toggle preview of how layers will be zoomed ingame.",
            Box::new(|e| e.doc.camera.preview_zoom ^= true),
        );
        add(
            true,
            "High detail",
            "[{high_detail}] Toggle high detail.",
            Box::new(|e| e.doc.show_detail ^= true),
        );
        add(
            true,
            "Sound layers",
            "[{sound_layers}] Toggle sound layers.",
            Box::new(|e| e.doc.show_sounds ^= true),
        );
        for (name, description, shown) in [
            ("Show all layers", "Show all layers.", Shown::All),
            (
                "Show design",
                "[{physics_layers}] Hide the physics layers.",
                Shown::Design,
            ),
            (
                "Show game layers",
                "[{only_physics}] Show only the physics layers.",
                Shown::Game,
            ),
        ] {
            add(
                self.doc.shown != shown,
                name,
                description,
                Box::new(move |e| e.doc.shown = shown),
            );
        }
        add(
            true,
            "Animate",
            "[{animate}] Toggle animation.",
            Box::new(|e| e.doc.animate ^= true),
        );
        add(
            true,
            "Record movement",
            "[{record}] Move quads on the map at the current time.",
            Box::new(Editor::toggle_recording),
        );
        let group = layer.and_then(|l| Some(map.groups[map.locate(l.id)?.0].id));
        if let Some(group) = group {
            for name in ["tile", "quads", "sound"] {
                add(
                    true,
                    &format!("Add {name} layer"),
                    "Create a new layer in the selected group.",
                    Box::new(move |e| e.add_design_layer(group, name)),
                );
            }
            let is_game = map.game_group().is_some_and(|g| g.id == group);
            for kind in crate::panels::ADDABLE {
                add(
                    is_game && map.physics_layer(kind).is_none(),
                    &format!("Add {} layer", kind.name().to_lowercase()),
                    "Create a new layer in the game group.",
                    Box::new(move |e| e.add_physics_layer(kind)),
                );
            }
        }
        add(
            true,
            "New map",
            "[{new_map}] Create a new map.",
            Box::new(|e| e.new_map()),
        );
        for (name, description, to) in [
            ("Save", "[{save}] Save the current map.", SaveTo::SameFile),
            (
                "Save as",
                "[{save_as}] Save the current map under a new name.",
                SaveTo::NewFile,
            ),
            (
                "Save copy",
                "[{save_copy}] Save a copy of the current map under a new name.",
                SaveTo::Copy,
            ),
        ] {
            let run = move |e: &mut Editor| {
                e.save(to);
            };
            add(true, name, description, Box::new(run));
        }
        add(
            true,
            "Open map",
            "[{open}] Open a map for editing.",
            Box::new(|e| e.choose_maps()),
        );
        add(
            true,
            "Append map",
            "[{append}] Add everything from another map to the current map.",
            Box::new(|e| e.choose_map_to_append()),
        );
        add(
            true,
            "Close map",
            "[{close_map}] Close the current map.",
            Box::new(|e| e.close_map(e.doc.id)),
        );
        for (name, description, panel) in [
            ("Envelopes", "Toggle the envelope editor.", Panel::Envelopes),
            (
                "Server settings",
                "Toggle the server settings editor.",
                Panel::ServerSettings,
            ),
            ("History", "Toggle the editor history.", Panel::History),
            ("Log", "Toggle the list of messages.", Panel::Log),
        ] {
            let run = move |e: &mut Editor| {
                // The panels are hidden together with the rest.
                e.show_interface = true;
                e.toggle_panel(panel);
            };
            add(true, name, description, Box::new(run));
        }
        add(
            true,
            "Coop",
            "Host a map or join somebody else.",
            Box::new(|e| e.coop_form.open ^= true),
        );
        add(
            undo.count() > 0,
            "Undo",
            "[{undo}] Undo the last action.",
            Box::new(|e| e.undo()),
        );
        add(
            redo.count() > 0,
            "Redo",
            "[{redo}] Redo the last undone action.",
            Box::new(|e| e.redo()),
        );
        add(
            true,
            "Add image",
            "Load a new image to use in the map.",
            Box::new(|e| {
                e.mode = Mode::Images;
                e.add_image();
            }),
        );
        add(
            true,
            "Add sound",
            "Load a new sound to use in the map.",
            Box::new(|e| {
                e.mode = Mode::Sounds;
                e.add_sound();
            }),
        );
        for (name, description, info) in [
            (
                "Show info: Off",
                "Do not show tile information.",
                TileInfo::Off,
            ),
            (
                "Show info: Dec",
                "[{tile_info}] Show tile information.",
                TileInfo::Decimal,
            ),
            (
                "Show info: Hex",
                "[{tile_info_hex}] Show tile information in hexadecimal.",
                TileInfo::Hex,
            ),
        ] {
            add(
                self.tile_info != info,
                name,
                description,
                Box::new(move |e| e.tile_info = info),
            );
        }
        add(
            true,
            "Map details",
            "Adjust the map details of the current map.",
            Box::new(|e| e.show_map_details()),
        );
        add(
            quads,
            "Add quad",
            "[{add_quad}] Add a new quad.",
            Box::new(|e| e.canvas.quads.add = true),
        );
        add(
            sources,
            "Add sound source",
            "[{add_quad}] Add a new sound source.",
            Box::new(|e| e.canvas.sources.add = true),
        );
        add(
            kind == Some(TilesKind::Tiles),
            "Text mode",
            "[{values}] Write with the tiles of a font.",
            Box::new(|e| e.start_text_mode()),
        );
        let has_brush = match quads {
            true => !self.quad_brush.is_empty(),
            false => !sources && !self.brush.is_empty(),
        };
        for (how, name, description) in [
            (
                0,
                "Flip horizontally",
                "[{flip_x}] Flip the brush horizontally.",
            ),
            (
                1,
                "Flip vertically",
                "[{flip_y}] Flip the brush vertically.",
            ),
            (
                2,
                "Rotate counter-clockwise",
                "[{rotate_left}] Rotate the brush counter-clockwise.",
            ),
            (
                3,
                "Rotate clockwise",
                "[{rotate_right}] Rotate the brush clockwise.",
            ),
        ] {
            let run = move |e: &mut Editor| e.transform_brush(how);
            add(has_brush, name, description, Box::new(run));
        }
        for info in &crate::draw_tools::TOOLS {
            let run = |e: &mut Editor| e.choose_tool(info.tool);
            let name = format!("Tool: {}", info.name);
            add(kind.is_some(), &name, info.tooltip, Box::new(run));
        }
        add(
            true,
            "Destructive",
            "[{destructive}] Toggle whether the brush overrides existing tiles.",
            Box::new(|e| e.destructive ^= true),
        );
        add(
            true,
            "Allow unused",
            "[{unused}] Toggle whether tiles without a function can be placed.",
            Box::new(|e| e.toggle_unused()),
        );
        add(
            true,
            "More settings",
            "Autosaves, dark mode, speeds, keybinds and more.",
            Box::new(|e| e.more_settings.open = true),
        );
        add(
            true,
            "Fullscreen",
            "[{fullscreen}] Toggle fullscreen.",
            Box::new(|e| e.toggle_fullscreen()),
        );
        add(
            true,
            "Show FPS",
            "[{debug_info}] Toggle showing FPS, frame times and other debug information.",
            Box::new(|e| e.toggle_debug_info()),
        );
        add(
            true,
            "Dark mode",
            "Toggle the dark colors of the editor.",
            Box::new(|e| {
                let mut settings = e.settings.clone();
                settings.dark_mode ^= true;
                e.change_settings(settings);
            }),
        );
        add(
            true,
            "Preview quad envelopes",
            "Toggle showing the ways of quads with a position envelope.",
            Box::new(|e| {
                let mut settings = e.settings.clone();
                settings.show_paths ^= true;
                e.change_settings(settings);
            }),
        );
        add(
            true,
            "Show ingame entities",
            "Toggle showing weapons, shields, flags and doors as in the game.",
            Box::new(|e| {
                let mut settings = e.settings.clone();
                settings.show_ingame ^= true;
                e.change_settings(settings);
            }),
        );
        add(
            true,
            "Search in list",
            "[{search}] Search for layers, images or sounds in the list that is open.",
            Box::new(|e| e.start_search()),
        );
        add(
            self.shared_document().is_some(),
            "Chat",
            "[{chat}] Write to the others in the coop session.",
            Box::new(|e| e.open_chat("")),
        );
        add(
            true,
            "Pipette",
            "[{pipette}] Pick a color from the screen by clicking on it.",
            Box::new(|e| e.toggle_pipette()),
        );
        add(
            true,
            "Place border",
            "Place tiles around the edges of the layer.",
            Box::new(|e| e.place_border()),
        );
        add(
            true,
            "Remove unused envelopes",
            "Delete all envelopes that nothing uses.",
            Box::new(|e| e.ask_to_remove_envelopes()),
        );
        add(
            true,
            "Remove unused images",
            "Delete all images that no layer uses.",
            Box::new(|e| e.ask_to_remove_images()),
        );
        add(
            true,
            "Check map",
            "Look for what is missing, unused or does not work.",
            Box::new(|e| e.show_map_check()),
        );
        add(
            true,
            "Add tile art",
            "Turn an image into tile layers.",
            Box::new(|e| e.choose_art(false)),
        );
        add(
            true,
            "Add quad art",
            "Turn an image into quads.",
            Box::new(|e| e.choose_art(true)),
        );
        actions
    }

    pub fn open_prompt(&mut self) {
        let mut actions = self.actions();
        // The last one can be repeated with Enter.
        let last = actions.iter().position(|a| a.name == self.last_action);
        if let Some(last) = last {
            actions[..=last].rotate_right(1);
        }
        self.prompt = Some(Prompt {
            actions,
            filter: String::new(),
            selected: 0,
        });
    }

    pub fn show_prompt(&mut self) {
        let Some(mut prompt) = self.prompt.take() else {
            return;
        };
        let mut chosen = None;
        let modal = Modal::new("prompt".into()).show(&self.ctx, |ui| {
            ui.set_width(WIDTH.min(ui.ctx().screen_rect().width() - 40.0));
            // The text field would use these keys itself.
            let (step, enter) = ui.input_mut(|i| {
                let mut count = |key| i.count_and_consume_key(Modifiers::NONE, key) as isize;
                let step = count(Key::ArrowDown) - count(Key::ArrowUp);
                let page = count(Key::PageDown) - count(Key::PageUp);
                (step + page * 10, i.key_pressed(Key::Enter))
            });
            let field = TextEdit::singleline(&mut prompt.filter)
                .hint_text("Type what you are looking for")
                .desired_width(f32::INFINITY);
            let field = ui.add(field);
            field.request_focus();
            if field.changed() {
                prompt.selected = 0;
            }
            let found = find(
                prompt.actions.iter().map(|a| a.name.as_str()),
                &prompt.filter,
            );
            let last = found.len().saturating_sub(1);
            prompt.selected = prompt.selected.saturating_add_signed(step).min(last);
            let height = (ui.ctx().screen_rect().height() - 120.0).max(100.0);
            ScrollArea::vertical()
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (row, index) in found.iter().enumerate() {
                        let action = &prompt.actions[*index];
                        let size = vec2(ui.available_width(), ROW);
                        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                        let selected = row == prompt.selected;
                        if selected && (step != 0 || field.changed()) {
                            response.scroll_to_me(None);
                        }
                        let painter = ui.painter_at(rect);
                        if selected || response.hovered() {
                            let alpha = if selected { 80 } else { 40 };
                            painter.rect_filled(rect, 3.0, Color32::from_white_alpha(alpha));
                        }
                        let font = FontId::proportional(10.0);
                        let text = rect.shrink2(vec2(5.0, 0.0));
                        painter.text(
                            text.left_center(),
                            Align2::LEFT_CENTER,
                            &action.name,
                            font.clone(),
                            Color32::WHITE,
                        );
                        painter.text(
                            text.right_center(),
                            Align2::RIGHT_CENTER,
                            &action.description,
                            font,
                            Color32::from_white_alpha(if selected { 255 } else { 190 }),
                        );
                        if response.clicked() {
                            chosen = Some(*index);
                        }
                    }
                    if found.is_empty() {
                        ui.weak("Nothing found");
                    }
                });
            if enter {
                chosen = found.get(prompt.selected).copied();
            }
        });
        if let Some(chosen) = chosen {
            let action = prompt.actions.swap_remove(chosen);
            (action.run)(self);
            self.last_action = action.name;
        } else if !modal.should_close() {
            self.prompt = Some(prompt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_have_to_be_in_order() {
        assert!(matches("Add tile layer", "atl"));
        assert!(matches("Add tile layer", "add la"));
        assert!(!matches("Add tile layer", "lta"));
        assert!(!matches("Undo", "undoo"));
    }

    #[test]
    fn whole_words_come_first() {
        let names = ["Add sound layer", "Save", "Add quad", "Undo"];
        assert_eq!(find(names.into_iter(), "UND"), [0, 3]);
        assert_eq!(find(names.into_iter(), "ad"), [0, 2]);
        assert_eq!(find(names.into_iter(), "ada"), [0, 2]);
        assert_eq!(find(names.into_iter(), " "), [0, 1, 2, 3]);
        assert_eq!(find(names.into_iter(), "sve"), [1]);
    }
}
