//! Menu bar, toolbar, layer and image lists, status bar.

use crate::app::{Editor, Mode, Panel};
use crate::assets;
use crate::automap::Action as Automap;
use crate::coop::peer_color;
use crate::proof::Mode as Proof;
use crate::quads::choose_envelope;
use crate::widgets::*;
use ddmap::*;
use eframe::egui::scroll_area::ScrollBarVisibility;
use eframe::egui::{
    Align2, Color32, ColorImage, DragValue, FontId, Grid, Popup, PopupCloseBehavior, Rect,
    Response, ScrollArea, TextEdit, TextureHandle, Ui, UiBuilder, vec2,
};
use session::Op;
use session::brush::add_physics_layer;
use std::time::Duration;

const ROW: f32 = 12.0;

/// A popup that stays open while its values are being edited.
fn popup(response: &Response, context: bool, width: f32, content: impl FnOnce(&mut Ui)) {
    let popup = if context {
        Popup::context_menu(response)
    } else {
        Popup::menu(response)
    };
    // The default style of menus hides that numbers can be edited.
    let popup = popup.style(eframe::egui::style::StyleModifier::default());
    popup
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(width);
            content(ui);
        });
}

fn pair(ui: &mut Ui, label: &str, values: &mut [i32]) {
    ui.label(label);
    ui.horizontal(|ui| {
        values
            .iter_mut()
            .for_each(|v| drop(ui.add(DragValue::new(v))))
    });
    ui.end_row();
}

impl Editor {
    pub fn show_menu(&mut self, ui: &mut Ui, mut bar: Rect, mouse: Option<[f32; 2]>) {
        ui.painter().rect_filled(bar, 0.0, Color32::BLACK);
        bar = bar.shrink(2.0);
        let item = |bar: &mut Rect, ui: &Ui, text| {
            let rect = bar.cut_left(60.0);
            bar.cut_left(5.0);
            Button {
                left_aligned: true,
                margin: 6.5,
                corners: Corners::Top,
                ..Button::new(text, Look::Normal, "")
            }
            .show(ui, rect, text)
        };
        let file = item(&mut bar, ui, "File");
        Popup::menu(&file).gap(-1.0).show(|ui| {
            ui.set_width(130.0);
            let item = |ui: &mut Ui, text, keys| {
                let button = eframe::egui::Button::new(text).shortcut_text(keys);
                ui.add(button).clicked()
            };
            if item(ui, "New", "Ctrl+N") {
                self.new_map();
            }
            if item(ui, "Open", "Ctrl+O") {
                self.choose_maps();
            }
            for (text, keys, choose) in
                [("Save", "Ctrl+S", false), ("Save as", "Ctrl+Shift+S", true)]
            {
                if item(ui, text, keys) {
                    self.save(choose);
                }
            }
            if item(ui, "Close", "Ctrl+F4") {
                self.close_map(self.doc.id);
            }
            ui.separator();
            if ui.button("Map details").clicked() {
                self.show_map_details();
            }
            ui.separator();
            if ui.button("Exit").clicked() {
                self.quit();
            }
        });
        let menu = item(&mut bar, ui, "Tools");
        Popup::menu(&menu).gap(-1.0).show(|ui| {
            ui.set_width(150.0);
            self.tools_menu(ui);
        });
        let menu = item(&mut bar, ui, "Settings");
        popup(&menu, false, 130.0, |ui| {
            let mut settings = self.settings;
            checkbox(ui, &mut settings.dark_mode, "Dark mode");
            checkbox(ui, &mut settings.align_quads, "Align quads");
            checkbox(ui, &mut settings.show_quad_bounds, "Show quads bounds");
            if settings != self.settings {
                self.change_settings(settings);
            }
        });
        let look = if self.coop.is_some() {
            Look::Good
        } else {
            Look::Normal
        };
        let rect = bar.cut_left(60.0);
        let text = match &self.coop {
            Some(coop) => format!("Coop ({})", coop.peers.len() + 1),
            None => "Coop".into(),
        };
        let button = Button {
            left_aligned: true,
            margin: 6.5,
            corners: Corners::Top,
            ..Button::new(&text, look, "")
        };
        if button.show(ui, rect, "coop").clicked() {
            self.coop_form.open ^= true;
        }

        let close = bar.cut_right(15.0);
        bar.cut_right(5.0);
        let help = bar.cut_right(15.0);
        bar.cut_right(5.0);
        if Button::new("×", Look::Normal, "Exit from the editor.")
            .show(ui, close, "close")
            .clicked()
        {
            self.quit();
        }
        let tooltip = "Open the DDNet Wiki page about mapping in a web browser.";
        if Button::new("?", Look::Normal, tooltip)
            .show(ui, help, "help")
            .clicked()
        {
            let page = "https://wiki.ddnet.org/wiki/Mapping";
            ui.ctx().open_url(eframe::egui::OpenUrl::new_tab(page));
        }

        let [x, y] = mouse.unwrap_or_default().map(|v| v / 32.0);
        let text = format!(
            "X: {x:.1}, Y: {y:.1}, Z: {:.1}, T: {:.1}, A: {:.1}, G: {}  {}",
            self.doc.camera.zoom * 100.0,
            self.doc.millis / 1000.0,
            self.doc.animation_speed,
            self.grid_factor,
            chrono::Local::now().format("%H:%M"),
        );
        ui.painter().text(
            bar.right_center(),
            Align2::RIGHT_CENTER,
            text,
            FontId::proportional(10.0),
            Color32::WHITE,
        );
    }

    fn show_tabs(&mut self, ui: &mut Ui, row: Rect) {
        const GAP: f32 = 2.0;
        const CLOSE: f32 = 18.0;
        let names = self.tab_names();
        let font = FontId::proportional(10.0);
        let width = |name: &String| {
            let painter = ui.painter();
            let galley = painter.layout_no_wrap(name.clone(), font.clone(), Color32::WHITE);
            (galley.size().x + 10.0).clamp(60.0, 120.0)
        };
        let widths: Vec<f32> = names.iter().map(width).collect();
        let total = widths.iter().map(|w| w + CLOSE + GAP).sum::<f32>() - GAP;
        let (mut select, mut close) = (None, None);
        let reveal = std::mem::take(&mut self.reveal_tab);

        let mut child = ui.new_child(UiBuilder::new().max_rect(row));
        child.style_mut().always_scroll_the_only_direction = true;
        let area =
            ScrollArea::horizontal().scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden);
        area.show(&mut child, |ui| {
            let (_, mut row) = ui.allocate_space(vec2(total, row.height()));
            for (i, (document, name)) in self.documents().zip(&names).enumerate() {
                let tab = row.cut_left(widths[i] + CLOSE);
                row.cut_left(GAP);
                if reveal && i == self.tab {
                    ui.scroll_to_rect(tab, None);
                }
                let mut label = tab;
                let cross = label.cut_right(CLOSE);
                let shared = self.is_shared(document.id);
                let path = document.path.as_ref();
                let path = path.map_or("unnamed".into(), |p| p.display().to_string());
                let mut tooltip = format!("Select map '{path}'.");
                if shared {
                    tooltip.push_str(" Shared in coop.");
                }
                let button = Button::new(name, Look::selected(i == self.tab), &tooltip);
                let button = button.corners(Corners::Left);
                let response = button.show(ui, label, ("tab", document.id));

                let modified = document.is_modified();
                let saving = document.saving > 0;
                let (icon, size) = match modified && !ui.rect_contains_pointer(cross) {
                    true => (icon::CIRCLE, 6.0),
                    false => (icon::XMARK, 9.0),
                };
                let tooltip = match (saving, modified) {
                    (true, _) => "This map is being saved.",
                    (_, true) => "Close this map. It has unsaved changes.",
                    _ => "Close this map.",
                };
                let button = Button::new(icon, Look::Normal, tooltip).size(size);
                let button = button.corners(Corners::Right);
                let cross_response = button.show(ui, cross, ("close tab", document.id));
                if saving {
                    let spinner = Rect::from_center_size(cross.center(), vec2(10.0, 10.0));
                    ui.painter()
                        .rect_filled(spinner, 0.0, Color32::from_gray(80));
                    eframe::egui::Spinner::new().paint_at(ui, spinner);
                }
                if shared {
                    let line = tab.with_min_y(tab.bottom() - 2.0);
                    ui.painter()
                        .rect_filled(line, 0.0, Color32::from_rgb(0, 200, 0));
                }

                if response.clicked() {
                    select = Some(i);
                }
                if response.middle_clicked()
                    || cross_response.clicked()
                    || cross_response.middle_clicked()
                {
                    close = Some(document.id);
                }
                popup(&response, true, 90.0, |ui| {
                    if ui.button("Close").clicked() {
                        close = Some(document.id);
                        ui.close();
                    }
                    let Some(path) = &document.path else { return };
                    if ui.button("Copy name").clicked() {
                        ui.ctx().copy_text(document.file_name());
                        ui.close();
                    }
                    if ui.button("Copy path").clicked() {
                        ui.ctx().copy_text(path.display().to_string());
                        ui.close();
                    }
                    if ui.button("Show file").clicked() {
                        assets::show_file(path);
                        ui.close();
                    }
                });
            }
        });
        if let Some(tab) = select {
            self.select_tab(tab);
            self.reveal_tab = true;
        }
        if let Some(id) = close {
            self.close_map(id);
        }
    }

    pub fn show_toolbar(&mut self, ui: &mut Ui, bar: Rect) {
        use Corners::{All, Left, None as Middle, Right};
        self.panel_background(ui, bar);
        let mut bar = bar.shrink(2.0);
        let mut modes = bar.cut_left(self.toolbox_width);
        modes = modes.cut_bottom(22.0);
        let third = (self.toolbox_width - 5.0) / 3.0;
        for (icon, mode, tooltip, corners) in [
            (icon::LAYERS, Mode::Layers, "Go to layers management.", Left),
            (
                icon::IMAGE,
                Mode::Images,
                "Go to images management.",
                Middle,
            ),
            (
                icon::MUSIC,
                Mode::Sounds,
                "Go to the list of sounds.",
                Right,
            ),
        ] {
            let button = Button::new(icon, Look::selected(self.mode == mode), tooltip);
            let button = button.corners(corners);
            if button.show(ui, modes.cut_left(third), tooltip).clicked() {
                self.mode = mode;
            }
        }
        let tabs = bar.cut_top(20.0);
        self.show_tabs(ui, tabs);
        bar.cut_top(5.0);
        let mut top = bar.cut_top(22.0);
        bar.cut_top(5.0);
        let mut bottom = bar.cut_top(22.0);

        let button = |row: &mut Rect, width, text, look, corners, tooltip| {
            let button = Button::new(text, look, tooltip).corners(corners);
            button.show(ui, row.cut_left(width), tooltip).clicked()
        };
        let arrow = |row: &mut Rect, tooltip| {
            let button = Button::new(icon::CHEVRON_DOWN, Look::Normal, tooltip);
            let button = button.size(8.0).corners(Right);
            button.show(ui, row.cut_left(14.0), tooltip)
        };
        let (normal, selected) = (Look::Normal, Look::selected);

        let tooltip = "[Ctrl+H] Toggle high detail.";
        if button(
            &mut top,
            40.0,
            "HD",
            selected(self.doc.show_detail),
            All,
            tooltip,
        ) {
            self.doc.show_detail ^= true;
        }
        top.cut_left(5.0);

        let tooltip = "Jump to beginning of animation.";
        if button(&mut top, 25.0, icon::TO_START, normal, Left, tooltip) {
            (self.doc.millis, self.doc.animate) = (0.0, false);
        }
        let play = match self.doc.animate {
            true => icon::PAUSE,
            false => icon::PLAY,
        };
        let tooltip = "[Ctrl+M] Toggle animation.";
        if button(
            &mut top,
            25.0,
            play,
            selected(self.doc.animate),
            Middle,
            tooltip,
        ) {
            self.doc.animate ^= true;
        }
        let settings = arrow(&mut top, "Change the animation settings.");
        popup(&settings, false, 90.0, |ui| {
            ui.horizontal(|ui| {
                ui.label("Speed");
                let speed = DragValue::new(&mut self.doc.animation_speed);
                ui.add(speed.range(0.1..=10.0).speed(0.02));
            });
        });
        top.cut_left(5.0);

        let mode = self.doc.proof.mode;
        let look = selected(mode != Proof::Off);
        let tooltip = "Toggle proof borders. These borders represent the area that a player can see with default zoom.";
        if button(&mut top, 40.0, "Proof", look, Left, tooltip) {
            self.set_proof_mode(match mode {
                Proof::Off => Proof::Ingame,
                _ => Proof::Off,
            });
        }
        let settings = arrow(&mut top, "Select proof mode.");
        popup(&settings, false, 60.0, |ui| {
            for (name, mode, tooltip) in [
                (
                    "Ingame",
                    Proof::Ingame,
                    "These borders represent what a player maximum can see.",
                ),
                (
                    "Menu",
                    Proof::Menu,
                    "These borders represent what will be shown in the menu.",
                ),
            ] {
                let item = ui.selectable_label(self.doc.proof.mode == mode, name);
                if item.hovered() {
                    set_tooltip(ui.ctx(), tooltip);
                }
                if item.clicked() {
                    self.set_proof_mode(mode);
                    ui.close();
                }
            }
        });
        top.cut_left(5.0);

        let look = selected(self.doc.camera.preview_zoom);
        let tooltip = "Toggle preview of how layers will be zoomed ingame.";
        if button(&mut top, 40.0, "Zoom", look, All, tooltip) {
            self.doc.camera.preview_zoom ^= true;
        }
        top.cut_left(5.0);

        let tooltip = "[Ctrl+G] Toggle grid.";
        if button(
            &mut top,
            25.0,
            icon::GRID,
            selected(self.show_grid),
            Left,
            tooltip,
        ) {
            self.show_grid ^= true;
        }
        let settings = arrow(&mut top, "Change the grid settings.");
        popup(&settings, false, 90.0, |ui| {
            ui.horizontal(|ui| {
                ui.label("Size");
                ui.add(
                    DragValue::new(&mut self.grid_factor)
                        .range(1..=15)
                        .speed(0.05),
                );
            });
        });
        top.cut_left(5.0);

        if button(&mut top, 20.0, icon::MINUS, normal, Left, "[-] Zoom out.") {
            self.doc.camera.zoom_by(1.331, [0.5; 2]);
        }
        let tooltip = "Zoom to normal and remove editor offset.";
        if button(&mut top, 25.0, icon::MAGNIFIER, normal, Middle, tooltip) {
            self.doc.camera.reset_zoom();
        }
        if button(&mut top, 20.0, icon::PLUS, normal, Right, "[+] Zoom in.") {
            self.doc.camera.zoom_by(1.0 / 1.331, [0.5; 2]);
        }
        top.cut_left(5.0);

        let (undo, redo) = self.doc.session.history();
        let undo = Look::enabled(undo.count() > 0);
        let redo = Look::enabled(redo.count() > 0);
        let tooltip = "[Ctrl+Z] Undo the last action.";
        if button(&mut top, 25.0, icon::UNDO, undo, Left, tooltip) {
            self.undo();
        }
        let tooltip = "[Ctrl+Y] Redo the last action.";
        if button(&mut top, 25.0, icon::REDO, redo, Right, tooltip) {
            self.redo();
        }
        top.cut_left(5.0);

        let has_brush = match self.quads() {
            Some(_) => !self.quad_brush.is_empty(),
            None => self.brush.is_some(),
        };
        let look = Look::enabled(has_brush);
        let tooltip = "[N] Flip the brush horizontally.";
        if button(&mut top, 25.0, icon::FLIP_X, look, Left, tooltip) {
            self.transform_brush(0);
        }
        let tooltip = "[M] Flip the brush vertically.";
        if button(&mut top, 25.0, icon::FLIP_Y, look, Right, tooltip) {
            self.transform_brush(1);
        }
        top.cut_left(5.0);

        let tooltip = "[R] Rotate the brush counter-clockwise.";
        if button(&mut top, 25.0, icon::ROTATE_LEFT, look, Left, tooltip) {
            self.transform_brush(2);
        }
        let text = format!("{}°", self.quarter_turns * 90);
        let tooltip = "Rotation of the brush in degrees. Drag with the left mouse button.";
        let amount = Button::new(&text, normal, tooltip).corners(Middle);
        let amount = amount.show(ui, top.cut_left(30.0), "rotation");
        if amount.dragged() {
            let key = amount.id.with("dragged");
            let mut moved = ui.data(|d| d.get_temp::<f32>(key)).unwrap_or(0.0);
            moved += amount.drag_delta().x;
            let steps = (moved / 10.0).trunc();
            self.quarter_turns = (self.quarter_turns as f32 + steps).clamp(1.0, 3.0) as usize;
            ui.data_mut(|d| d.insert_temp(key, moved - steps * 10.0));
        }
        let tooltip = "[T] Rotate the brush clockwise.";
        if button(&mut top, 25.0, icon::ROTATE_RIGHT, look, Right, tooltip) {
            self.transform_brush(3);
        }

        let look = match self.doc.camera.position == self.doc.proof.focus()
            && self.doc.camera.shift == [0.0; 2]
        {
            true => Look::Disabled,
            false => Look::Selected,
        };
        let tooltip = "[Home] Restore map focus.";
        if button(&mut bottom, 50.0, "Refocus", look, All, tooltip) {
            self.doc.camera.refocus(self.doc.proof.focus());
        }
        bottom.cut_left(5.0);
        let kind = self.selected_layer().and_then(Layer::tiles).map(|t| t.kind);
        let look = match kind {
            Some(_) => selected(self.picker_pinned),
            None => Look::Disabled,
        };
        let tooltip = "[Space] Show the tiles to pick a brush from.";
        if button(&mut bottom, 25.0, icon::BRUSH, look, All, tooltip) {
            self.picker_pinned ^= true;
        }
        bottom.cut_left(5.0);
        if self.quads().is_some() {
            let tooltip = "[Ctrl+Q] Add a new quad.";
            if button(&mut bottom, 60.0, "Add quad", normal, All, tooltip) {
                self.canvas.quads.add = true;
            }
            bottom.cut_left(5.0);
        }
        let tooltip = "[Ctrl+D] Toggle brush draw mode: preserve or override existing tiles.";
        let look = selected(self.destructive);
        if button(&mut bottom, 65.0, "Destructive", look, All, tooltip) {
            self.destructive ^= true;
        }
        bottom.cut_left(5.0);
        if let Some(
            kind @ (TilesKind::Tele | TilesKind::Switch | TilesKind::Speedup | TilesKind::Tune),
        ) = kind
        {
            let tooltip = "Values of new tiles and of the brush.";
            let response = Button::new(kind.name(), Look::Normal, tooltip).show(
                ui,
                bottom.cut_left(60.0),
                "numbers",
            );
            popup(&response, false, 130.0, |ui| self.edit_numbers(ui, kind));
        }
    }

    fn edit_numbers(&mut self, ui: &mut Ui, kind: TilesKind) {
        let mut n = self.numbers;
        Grid::new("numbers").num_columns(2).show(ui, |ui| {
            let mut row = |label: &str, value: &mut u8, min| {
                ui.label(label);
                ui.add(DragValue::new(value).range(min..=255));
                ui.end_row();
            };
            match kind {
                TilesKind::Tele => {
                    row("Number", &mut n.tele, 1);
                    row("Checkpoint", &mut n.tele_checkpoint, 1);
                }
                TilesKind::Switch => {
                    row("Number", &mut n.switch, 0);
                    row("Delay", &mut n.switch_delay, 0);
                }
                TilesKind::Speedup => {
                    row("Force", &mut n.force, 1);
                    row("Max speed", &mut n.max_speed, 0);
                    ui.label("Angle");
                    ui.add(DragValue::new(&mut n.angle).range(0..=359).suffix("°"));
                    ui.end_row();
                }
                _ => row("Zone", &mut n.tune, 1),
            }
        });
        if n != self.numbers {
            self.numbers = n;
            if let Some(brush) = &mut self.brush {
                brush.apply_numbers(&n);
            }
        }
    }

    pub fn show_toolbox(&mut self, ui: &mut Ui, rect: Rect) {
        self.panel_background(ui, rect);
        let edge = Rect::from_x_y_ranges(rect.right() - 2.0..=rect.right() + 2.0, rect.y_range());
        let drag = ui.interact(
            edge,
            ui.id().with("toolbox edge"),
            eframe::egui::Sense::drag(),
        );
        if drag.hovered() || drag.dragged() {
            ui.ctx()
                .set_cursor_icon(eframe::egui::CursorIcon::ResizeHorizontal);
        }
        self.toolbox_width = (self.toolbox_width + drag.drag_delta().x).clamp(80.0, 400.0);
        let inner = Rect::from_min_max(rect.min + vec2(2.0, 2.0), rect.max - vec2(3.0, 2.0));
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ScrollArea::vertical()
                .id_salt(self.mode as u8)
                .auto_shrink(false)
                .show(ui, |ui| match self.mode {
                    Mode::Layers => self.show_layers(ui),
                    Mode::Images => self.show_images(ui),
                    Mode::Sounds => self.show_sounds(ui),
                });
        });
    }

    pub fn layer_label(&self, layer: &Layer) -> String {
        if !layer.props.name.is_empty() {
            return layer.props.name.clone();
        }
        let image = self
            .doc
            .session
            .map()
            .images
            .iter()
            .find(|i| Some(i.id) == layer.props.image);
        match (&layer.content, image) {
            (_, Some(image)) => image.name.clone(),
            (LayerContent::Tiles(_), _) => "Tiles".into(),
            (LayerContent::Quads(_), _) => "Quads".into(),
            (LayerContent::Sounds { sound, .. }, _) => {
                let mut sounds = self.doc.session.map().sounds.iter();
                let sound = sounds.find(|s| Some(s.id) == *sound);
                sound.map_or("Sounds".into(), |s| s.name.clone())
            }
        }
    }

    /// The eye in front of a group or layer. `siblings` are what a right click hides.
    fn show_eye(&mut self, ui: &Ui, rect: Rect, id: Id, siblings: &[Id], look: Look) {
        let icon = if self.doc.hidden.contains(&id) {
            icon::EYE_SLASH
        } else {
            icon::EYE
        };
        let tooltip = "Left click to toggle visibility. Right click to show only this one.";
        let response = Button {
            size: 8.0,
            corners: Corners::Left,
            ..Button::new(icon, look, tooltip)
        }
        .show(ui, rect, ("eye", id));
        if response.clicked() && !self.doc.hidden.remove(&id) {
            self.doc.hidden.insert(id);
        }
        if response.secondary_clicked() {
            let others = || siblings.iter().filter(|s| **s != id);
            let alone = others().all(|s| self.doc.hidden.contains(s));
            self.doc.hidden.remove(&id);
            for other in others() {
                if alone {
                    self.doc.hidden.remove(other)
                } else {
                    self.doc.hidden.insert(*other)
                };
            }
        }
    }

    fn show_layers(&mut self, ui: &mut Ui) {
        // Everything the list needs, so that the map can be edited while showing it.
        struct Row {
            id: Id,
            label: String,
            physics: bool,
        }
        let map = self.doc.session.map();
        let groups: Vec<(Id, String, Vec<Row>)> = map
            .groups
            .iter()
            .enumerate()
            .map(|(i, group)| {
                let rows = group.layers.iter().map(|layer| Row {
                    id: layer.id,
                    label: self.layer_label(layer),
                    physics: layer.tiles().is_some_and(|t| t.kind.is_physics()),
                });
                (
                    group.id,
                    format!("#{i} {}", group.props.name).trim_end().to_owned(),
                    rows.collect(),
                )
            })
            .collect();
        let group_ids: Vec<Id> = groups.iter().map(|g| g.0).collect();
        let peers: Vec<(Id, Color32, String)> = self
            .other_peers()
            .filter_map(|(id, p)| Some((p.cursor?.layer?, peer_color(id), p.name.clone())))
            .collect();
        // Marks the layers others are working on.
        let mark = |ui: &Ui, rect: Rect, response: &Response, layers: &[Id]| {
            let here = || peers.iter().filter(|p| layers.contains(&p.0));
            for (i, (_, color, _)) in here().enumerate() {
                let at = rect.right_center() - vec2(5.0 + 6.0 * i as f32, 0.0);
                let scale = ui.ctx().pixels_per_point();
                let stroke = (line_width(scale), Color32::BLACK);
                ui.painter().circle(snap(scale, at), 2.5, *color, stroke);
            }
            if response.hovered() && here().next().is_some() {
                let names: Vec<&str> = here().map(|p| p.2.as_str()).collect();
                set_tooltip(ui.ctx(), &format!("Working here: {}", names.join(", ")));
            }
        };
        ui.spacing_mut().item_spacing.y = 2.0;
        let width = ui.available_width();
        let row = |ui: &mut Ui| ui.allocate_space(vec2(width, ROW)).1;

        for (id, label, layers) in groups {
            let mut rect = row(ui);
            let collapsed = self.doc.collapsed.contains(&id);
            self.show_eye(
                ui,
                rect.cut_left(15.0),
                id,
                &group_ids,
                Look::selected(collapsed),
            );
            let active = layers.iter().any(|l| Some(l.id) == self.doc.selected);
            let tooltip = "Click to select, double click to collapse, right click for options.";
            let button = Button::new(&label, Look::selected(active), tooltip)
                .margin(5.0)
                .corners(Corners::Right);
            let response = button.show(ui, rect, ("group", id));
            if collapsed {
                let ids: Vec<Id> = layers.iter().map(|l| l.id).collect();
                mark(ui, rect, &response, &ids);
            }
            if response.double_clicked() && !self.doc.collapsed.remove(&id) {
                self.doc.collapsed.insert(id);
            } else if response.clicked() && !active {
                self.doc.selected = layers.first().map(|l| l.id).or(self.doc.selected);
            }
            popup(&response, true, 145.0, |ui| self.edit_group(ui, id));
            if !collapsed {
                let layer_ids: Vec<Id> = layers.iter().map(|l| l.id).collect();
                for layer in layers {
                    let mut rect = row(ui);
                    rect.cut_left(12.0);
                    self.show_eye(ui, rect.cut_left(15.0), layer.id, &layer_ids, Look::Normal);
                    let look = match (Some(layer.id) == self.doc.selected, layer.physics) {
                        (true, true) => Look::DimSelected,
                        (true, false) => Look::Selected,
                        (false, true) => Look::Dim,
                        (false, false) => Look::Normal,
                    };
                    let tooltip = "Select layer. Right click for options.";
                    let button = Button::new(&layer.label, look, tooltip)
                        .margin(5.0)
                        .corners(Corners::Right);
                    let response = button.show(ui, rect, ("layer", layer.id));
                    mark(ui, rect, &response, &[layer.id]);
                    if response.clicked() || response.secondary_clicked() {
                        self.doc.selected = Some(layer.id);
                    }
                    popup(&response, true, 150.0, |ui| self.edit_layer(ui, layer.id));
                }
            }
            ui.add_space(5.0);
        }
        let rect = row(ui);
        if Button::new("Add group", Look::Normal, "Add a new group.")
            .show(ui, rect, "add group")
            .clicked()
        {
            let group = Group {
                id: self.doc.session.new_id(),
                props: GroupProps::default(),
                layers: vec![],
            };
            let index = self.doc.session.map().groups.len() as u32;
            self.doc.session.edit(
                "Add group",
                Op::InsertGroup {
                    index,
                    group: Box::new(group),
                },
            );
        }
        ui.add_space(4.0);
        let rect = row(ui);
        let all = group_ids.iter().all(|id| self.doc.collapsed.contains(id));
        let text = if all { "Expand all" } else { "Collapse all" };
        if Button::new(text, Look::Normal, "Expand or collapse all groups.")
            .show(ui, rect, "collapse all")
            .clicked()
        {
            self.doc.collapsed.clear();
            if !all {
                self.doc.collapsed.extend(group_ids);
            }
        }
    }

    fn edit_group(&mut self, ui: &mut Ui, id: Id) {
        let map = self.doc.session.map();
        let Some(index) = map.groups.iter().position(|g| g.id == id) else {
            return;
        };
        let last = map.groups.len() - 1;
        let is_game = map.game_group().is_some_and(|g| g.id == id);
        let missing: Vec<TilesKind> = [
            TilesKind::Front,
            TilesKind::Tele,
            TilesKind::Speedup,
            TilesKind::Switch,
            TilesKind::Tune,
        ]
        .into_iter()
        .filter(|k| is_game && map.physics_layer(*k).is_none())
        .collect();
        let old = &map.groups[index].props;
        let mut p = old.clone();
        Grid::new("group").num_columns(2).show(ui, |ui| {
            ui.label("Name");
            ui.add(TextEdit::singleline(&mut p.name).char_limit(11));
            ui.end_row();
            if !is_game {
                pair(ui, "Offset", &mut p.offset);
                pair(ui, "Parallax", &mut p.parallax);
                ui.label("Clipping");
                checkbox(ui, &mut p.clipping, "");
                ui.end_row();
                pair(ui, "Clip X/Y", &mut p.clip[..2]);
                pair(ui, "Clip W/H", &mut p.clip[2..]);
            }
        });
        if p != *old {
            self.doc.session.edit(
                "Edit group",
                Op::SetGroupProps {
                    group: id,
                    props: p,
                },
            );
        }
        ui.separator();
        let mut added = None;
        if ui.button("Add tile layer").clicked() {
            let map = self.doc.session.map();
            let game = map.physics_layer(TilesKind::Game).and_then(Layer::tiles);
            let (width, height) = game.map_or((50, 50), |t| (t.width, t.height));
            let tiles = Tiles::new(TilesKind::Tiles, width, height);
            added = Some(("Add tile layer", LayerContent::Tiles(tiles)));
        }
        if ui.button("Add quads layer").clicked() {
            added = Some(("Add quads layer", LayerContent::Quads(vec![])));
        }
        if let Some((label, content)) = added {
            let layer = Layer {
                id: self.doc.session.new_id(),
                props: LayerProps::default(),
                content,
            };
            self.doc.selected = Some(layer.id);
            let index = self.doc.session.map().groups[index].layers.len() as u32;
            self.doc.session.edit(
                label,
                Op::InsertLayer {
                    group: id,
                    index,
                    layer: Box::new(layer),
                },
            );
        }
        for kind in missing {
            if ui
                .button(format!("Add {} layer", kind.name().to_lowercase()))
                .clicked()
            {
                self.doc.selected =
                    add_physics_layer(&mut self.doc.session, kind).or(self.doc.selected);
            }
        }
        ui.separator();
        ui.horizontal(|ui| {
            let mut to = None;
            if ui
                .add_enabled(index > 0, eframe::egui::Button::new("Up"))
                .clicked()
            {
                to = Some(index - 1);
            }
            if ui
                .add_enabled(index < last, eframe::egui::Button::new("Down"))
                .clicked()
            {
                to = Some(index + 1);
            }
            if let Some(to) = to {
                self.doc.session.edit(
                    "Move group",
                    Op::MoveGroup {
                        group: id,
                        index: to as u32,
                    },
                );
            }
            if !is_game && ui.button("Delete group").clicked() {
                self.doc.session.edit("Delete group", Op::RemoveGroup(id));
                ui.close();
            }
        });
    }

    fn edit_layer(&mut self, ui: &mut Ui, id: Id) {
        let map = self.doc.session.map();
        let Some((g, index)) = map.locate(id) else {
            return;
        };
        let group = &map.groups[g];
        let (group_id, last) = (group.id, group.layers.len() - 1);
        let layer = &group.layers[index];
        let tiles = layer.tiles().map(|t| (t.kind, [t.width, t.height]));
        let physics = tiles.is_some_and(|(kind, _)| kind.is_physics());
        let is_design = tiles.is_some() && !physics;
        let images: Vec<(Id, String)> = map.images.iter().map(|i| (i.id, i.name.clone())).collect();
        let old = layer.props.clone();
        let mut p = old.clone();
        Grid::new("layer").num_columns(2).show(ui, |ui| {
            if !physics {
                ui.label("Name");
                ui.add(TextEdit::singleline(&mut p.name).char_limit(11));
                ui.end_row();
                ui.label("Detail");
                let mut detail = p.flags & 1 != 0;
                checkbox(ui, &mut detail, "");
                p.flags = p.flags & !1 | detail as i32;
                ui.end_row();
            }
            if is_design {
                pair(ui, "Red/Green", &mut p.color[..2]);
                pair(ui, "Blue/Alpha", &mut p.color[2..]);
                p.color = p.color.map(|c| c.clamp(0, 255));
                ui.label("Color env.");
                choose_envelope(ui, map, &mut p.color_env, 4);
                ui.end_row();
            }
        });
        if !physics && !matches!(layer.content, LayerContent::Sounds { .. }) {
            ui.label("Image");
            ScrollArea::vertical()
                .id_salt("images")
                .max_height(70.0)
                .show(ui, |ui| {
                    ui.selectable_value(&mut p.image, None, "None");
                    for (id, name) in images {
                        ui.selectable_value(&mut p.image, Some(id), name);
                    }
                });
        }
        let mut automap = Automap::None;
        if let (true, Some(image)) = (is_design, p.image) {
            if p.image != old.image {
                // The rules of another image have nothing in common with these.
                p.automapper.iter_mut().for_each(|a| a.config = -1);
            } else {
                ui.separator();
                automap = self.automapper_options(ui, id, image, &mut p.automapper);
            }
        }
        // What the automapper does in response is undone together with the change.
        if automap != Automap::None {
            let run = automap == Automap::Run;
            let label = if run { "Automap" } else { "Edit layer" };
            self.doc.session.begin_group(label);
        }
        if p != old {
            self.doc.session.edit(
                "Edit layer",
                Op::SetLayerProps {
                    layer: id,
                    props: p,
                },
            );
        }
        match automap {
            Automap::None => {}
            Automap::Changed => self.automap_changed(id, None),
            Automap::Run => self.automap_layer(id),
        }
        if automap != Automap::None {
            self.doc.session.end_group();
        }
        if let Some((_, size)) = tiles {
            ui.separator();
            // The new size is only applied on request, as shrinking cuts off tiles.
            let key = ui.id().with(("size", id, size));
            let mut new = ui.data(|d| d.get_temp::<[u32; 2]>(key)).unwrap_or(size);
            ui.horizontal(|ui| {
                for value in &mut new {
                    ui.add(DragValue::new(value).range(2..=MAX_LAYER_DIMENSION));
                }
                let fits = new[0] as u64 * new[1] as u64 <= MAX_LAYER_TILES;
                let button = eframe::egui::Button::new("Resize");
                if ui.add_enabled(new != size && fits, button).clicked() {
                    self.doc.session.begin_group("Resize");
                    self.doc.session.edit(
                        "Resize",
                        Op::Resize {
                            layer: id,
                            width: new[0],
                            height: new[1],
                        },
                    );
                    self.automap_changed(id, None);
                    self.doc.session.end_group();
                }
            });
            ui.data_mut(|d| d.insert_temp(key, new));
        }
        ui.separator();
        ui.horizontal(|ui| {
            let mut to = None;
            if ui
                .add_enabled(index > 0, eframe::egui::Button::new("Up"))
                .clicked()
            {
                to = Some(index - 1);
            }
            if ui
                .add_enabled(index < last, eframe::egui::Button::new("Down"))
                .clicked()
            {
                to = Some(index + 1);
            }
            if let Some(to) = to {
                self.doc.session.edit(
                    "Move layer",
                    Op::MoveLayer {
                        layer: id,
                        group: group_id,
                        index: to as u32,
                    },
                );
            }
            let is_game = tiles.is_some_and(|(kind, _)| kind == TilesKind::Game);
            if !is_game && ui.button("Delete layer").clicked() {
                self.doc.session.edit("Delete layer", Op::RemoveLayer(id));
                ui.close();
            }
        });
    }

    fn show_images(&mut self, ui: &mut Ui) {
        let map = self.doc.session.map();
        let used = |id| map.layers().any(|l| l.props.image == Some(id));
        let images: Vec<_> = map
            .images
            .iter()
            .map(|i| (i.id, i.name.clone(), i.external, used(i.id)))
            .collect();
        ui.spacing_mut().item_spacing.y = 2.0;
        let width = ui.available_width();
        for external in [false, true] {
            ui.vertical_centered(|ui| ui.label(if external { "External" } else { "Embedded" }));
            for (id, name, _, used) in images.iter().filter(|i| i.2 == external) {
                let rect = ui.allocate_space(vec2(width, ROW)).1;
                let look = match (self.doc.selected_image == Some(*id), used) {
                    (true, _) => Look::Selected,
                    (false, true) => Look::Normal,
                    (false, false) => Look::Dim,
                };
                let tooltip = if *used {
                    "Select image."
                } else {
                    "Select image. No layer uses it."
                };
                let button = Button::new(name, look, tooltip).margin(5.0);
                let response = button.show(ui, rect, ("image", id));
                if response.clicked() {
                    self.doc.selected_image = Some(*id);
                }
                response.on_hover_ui(|ui| self.preview_image(ui, *id));
            }
            ui.add_space(4.0);
        }
        let rect = ui.allocate_space(vec2(width, ROW)).1;
        if Button::new("Add image", Look::Normal, "Load a PNG image into the map.")
            .show(ui, rect, "add")
            .clicked()
        {
            self.add_image();
        }
    }

    fn show_sounds(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 2.0;
        let width = ui.available_width();
        ui.vertical_centered(|ui| ui.label("Embedded"));
        for (index, sound) in self.doc.session.map().sounds.iter().enumerate() {
            let rect = ui.allocate_space(vec2(width, ROW)).1;
            let tooltip = "Sounds are kept in the map, but cannot be played or edited yet.";
            Button::new(&sound.name, Look::Normal, tooltip)
                .margin(5.0)
                .show(ui, rect, ("sound", index));
        }
    }

    fn preview_image(&self, ui: &mut Ui, id: Id) {
        let Some(image) = self.doc.session.map().images.iter().find(|i| i.id == id) else {
            return;
        };
        ui.label(format!("{}x{}", image.width, image.height));
        let Some(pixels) = &image.pixels else {
            ui.label("The image file was not found.");
            return;
        };
        let key = ui.id().with(("preview", id, pixels.as_ptr()));
        let cached = ui.data(|d| d.get_temp::<TextureHandle>(key));
        let texture = cached.unwrap_or_else(|| {
            let size = [image.width as usize, image.height as usize];
            let texture = ui.ctx().load_texture(
                "preview",
                ColorImage::from_rgba_unmultiplied(size, pixels),
                Default::default(),
            );
            ui.data_mut(|d| d.insert_temp(key, texture.clone()));
            texture
        });
        ui.add(eframe::egui::Image::new(&texture).max_size(vec2(256.0, 256.0)));
    }

    fn add_image(&mut self) {
        let Some(path) = assets::choose_file("PNG images", &["png"], "mapres") else {
            return;
        };
        match assets::load_image(&path, self.doc.session.new_id()) {
            Ok(image)
                if self
                    .doc
                    .session
                    .map()
                    .images
                    .iter()
                    .any(|i| i.name == image.name) =>
            {
                self.notify(format!(
                    "The map already has an image called '{}'",
                    image.name
                ));
            }
            Ok(image) => {
                let index = self.doc.session.map().images.len() as u32;
                self.doc.selected_image = Some(image.id);
                if !self.doc.session.edit(
                    "Add image",
                    Op::InsertImage {
                        index,
                        image: Box::new(image),
                    },
                ) {
                    self.notify(format!("A map can have at most {MAX_IMAGES} images"));
                }
            }
            Err(e) => self.notify(format!("Could not load the image: {e}")),
        }
    }

    pub fn show_status(&mut self, ui: &mut Ui, bar: Rect) {
        self.panel_background(ui, bar);
        let mut bar = bar.shrink(2.0);
        for (panel, text, tooltip) in [
            (Panel::Log, "Log", "Toggle the list of messages."),
            (Panel::History, "History", "Toggle the editor history."),
            (Panel::Envelopes, "Envelopes", "Toggle the envelope editor."),
            (
                Panel::ServerSettings,
                "Server settings",
                "Toggle the server settings editor.",
            ),
        ] {
            let look = Look::selected(self.panel == panel);
            if Button::new(text, look, tooltip)
                .show(ui, bar.cut_right(80.0), text)
                .clicked()
            {
                self.panel = if self.panel == panel {
                    Panel::None
                } else {
                    panel
                };
                self.doc.server_settings.focus();
            }
            bar.cut_right(5.0);
        }
        let shown = Duration::from_secs(8);
        let message = self
            .message
            .as_ref()
            .filter(|(_, time)| time.elapsed() < shown);
        let tooltip = take_tooltip(ui.ctx());
        let text = if let Some(tooltip) = &tooltip {
            tooltip
        } else if self.is_saving() {
            "Saving..."
        } else if let Some((message, time)) = message {
            ui.ctx()
                .request_repaint_after(shown.saturating_sub(time.elapsed()));
            message
        } else if self.quads().is_some() {
            match self.quad_brush.is_empty() {
                true if self.canvas.quads.has_selection() => {
                    "Press R to rotate the selected quads. Hold shift to select several quads."
                }
                true => {
                    "Drag with the left mouse button to create a brush. Hold shift to select several quads. Ctrl+right click selects a layer."
                }
                false => "Left mouse button places the quads. Right click clears the brush.",
            }
        } else if self.brush.is_some() {
            "Left mouse button paints, with Shift it fills an area. Right click clears the brush."
        } else {
            "Drag with the left mouse button to create a brush, or hold Space to pick tiles. Ctrl+right click selects a layer."
        };
        let painter = ui.painter().with_clip_rect(bar);
        painter.text(
            bar.left_center() + vec2(1.5, 0.0),
            Align2::LEFT_CENTER,
            text,
            FontId::proportional(10.0),
            Color32::WHITE,
        );
    }

    pub fn show_panel(&mut self, ui: &mut Ui, rect: Rect) {
        self.panel_background(ui, rect);
        // Clicks must not reach the map below.
        ui.interact(
            rect,
            ui.id().with("panel"),
            eframe::egui::Sense::click_and_drag(),
        );
        let edge = Rect::from_x_y_ranges(rect.x_range(), rect.top() - 2.0..=rect.top() + 2.0);
        let id = ui.id().with("panel edge");
        let drag = ui.interact(edge, id, eframe::egui::Sense::drag());
        if drag.hovered() || drag.dragged() {
            ui.ctx()
                .set_cursor_icon(eframe::egui::CursorIcon::ResizeVertical);
        }
        self.panel_height = (self.panel_height - drag.drag_delta().y).clamp(100.0, 400.0);
        if self.panel == Panel::Envelopes {
            let area = rect.shrink2(vec2(2.0, 2.0));
            return self.show_envelopes(ui, area);
        }
        if self.panel == Panel::ServerSettings {
            return self.show_server_settings(ui, rect.shrink(2.0));
        }
        ui.scope_builder(UiBuilder::new().max_rect(rect.shrink(4.0)), |ui| {
            ScrollArea::vertical()
                .id_salt("panel")
                .auto_shrink(false)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    if self.panel == Panel::Log {
                        self.log.iter().for_each(|line| drop(ui.label(line)));
                        return;
                    }
                    let (undo, redo) = self.doc.session.history();
                    undo.for_each(|label| drop(ui.label(label)));
                    redo.for_each(|label| drop(ui.weak(label)));
                });
        });
    }
}
