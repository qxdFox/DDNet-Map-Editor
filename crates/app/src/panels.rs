//! Menu bar, toolbar, layer and image lists, status bar.

use crate::app::{Editor, Mode, Panel, SaveTo, TileInfo};
use crate::assets;
use crate::automap::Action as Automap;
use crate::documents::Shown;
use crate::images::fits_tiles;
use crate::keybinds::Bind;
use crate::proof::Mode as Proof;
use crate::quads::{choose_envelope, color_button};
use crate::widgets::*;
use ddmap::*;
use eframe::egui::scroll_area::ScrollBarVisibility;
use eframe::egui::{
    Align2, Color32, Context, DragValue, FontId, Grid, OpenUrl, Popup, PopupCloseBehavior, Rect,
    Response, ScrollArea, TextEdit, Ui, UiBuilder, vec2,
};
use session::Op;
use session::brush::add_physics_layer;
use std::time::Duration;

/// The layers that a game group can have besides the game layer
pub const ADDABLE: [TilesKind; 5] = [
    TilesKind::Front,
    TilesKind::Tele,
    TilesKind::Speedup,
    TilesKind::Switch,
    TilesKind::Tune,
];

/// A popup that stays open while its values are being edited.
pub fn popup(response: &Response, context: bool, width: f32, content: impl FnOnce(&mut Ui)) {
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

/// Shows a page in the web browser.
pub fn open_page(ctx: &Context, page: &str) {
    ctx.open_url(OpenUrl::new_tab(page));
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
            ui.set_width(160.0);
            let keys = self.settings.keys.clone();
            let item = |ui: &mut Ui, text, bind| {
                let button = eframe::egui::Button::new(text).shortcut_text(keys.text(bind));
                ui.add(button).clicked()
            };
            if item(ui, "New", Bind::NewMap) {
                self.new_map();
            }
            if item(ui, "Open", Bind::Open) {
                self.choose_maps();
            }
            if ui.button("Autosaves").clicked() {
                self.show_autosaves();
            }
            if item(ui, "Append", Bind::Append) {
                self.choose_map_to_append();
            }
            for (text, bind, to) in [
                ("Save", Bind::Save, SaveTo::SameFile),
                ("Save as", Bind::SaveAs, SaveTo::NewFile),
                ("Save copy", Bind::SaveCopy, SaveTo::Copy),
            ] {
                if item(ui, text, bind) {
                    self.save(to);
                }
            }
            if item(ui, "Close", Bind::CloseMap) {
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
            self.entities_options(ui);
            let mut settings = self.settings.clone();
            checkbox(ui, &mut settings.align_quads, "Align quads");
            checkbox(ui, &mut settings.show_quad_bounds, "Show quads bounds");
            checkbox(ui, &mut settings.brush_colors, "Brush coloring");
            let tooltip =
                "Show the ways of quads with a position envelope when a quads layer is selected.";
            if checkbox(ui, &mut settings.show_paths, "Preview quad envelopes").hovered() {
                set_tooltip(ui.ctx(), tooltip);
            }
            let tooltip = "Show how weapons, shields, snowflakes, flags and doors appear ingame.";
            if checkbox(ui, &mut settings.show_ingame, "Show ingame entities").hovered() {
                set_tooltip(ui.ctx(), tooltip);
            }
            checkbox(ui, &mut settings.select_layers, "Select layers by tile");
            ui.horizontal(|ui| {
                ui.label("Show info");
                for (info, text, tooltip) in [
                    (TileInfo::Off, "Off", "Do not show tile information."),
                    (
                        TileInfo::Decimal,
                        "Dec",
                        "[{tile_info}] Show tile information.",
                    ),
                    (
                        TileInfo::Hex,
                        "Hex",
                        "[{tile_info_hex}] Show tile information in hexadecimal.",
                    ),
                ] {
                    let choice = ui.choice_value(&mut self.tile_info, info, text);
                    if choice.hovered() {
                        set_tooltip(ui.ctx(), tooltip);
                    }
                }
            });
            if settings != self.settings {
                self.change_settings(settings);
            }
            ui.separator();
            let fullscreen = ui.button("Fullscreen");
            if fullscreen.hovered() {
                let text = self.settings.keys.fill("[{fullscreen}] Toggle fullscreen.");
                set_tooltip(ui.ctx(), &text);
            }
            if fullscreen.clicked() {
                self.toggle_fullscreen();
                ui.close();
            }
            if ui.button("More settings").clicked() {
                self.more_settings.open = true;
                ui.close();
            }
        });
        let look = if self.coop.is_some() {
            Look::Good
        } else {
            Look::Normal
        };
        let requests = self.coop.as_ref().map_or(0, |c| c.requests.len());
        let rect = bar.cut_left(if requests > 0 { 85.0 } else { 60.0 });
        let text = match &self.coop {
            Some(coop) if !coop.is_connected() => "Coop (...)".into(),
            Some(coop) if requests > 0 => {
                format!("Coop ({}) [!{requests}]", coop.peers.len() + 1)
            }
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
        let tooltip = "[{help}] Open the DDNet Wiki page about mapping in a web browser.";
        if Button::new("?", Look::Normal, tooltip)
            .show(ui, help, "help")
            .clicked()
        {
            self.show_help();
        }
        let sizes = bar.cut_right(15.0);
        bar.cut_right(5.0);
        self.show_map_sizes(ui, sizes);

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

    pub fn show_help(&self) {
        open_page(&self.ctx, "https://wiki.ddnet.org/wiki/Mapping");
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
        let (mut select, mut close, mut share) = (None, None, None);
        let can_share = self.can_share();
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
                    if can_share.is_some() && !shared {
                        let button = eframe::egui::Button::new("Share this map");
                        let button = ui.add_enabled(can_share == Some(true), button);
                        let tooltip =
                            "Instead of the shared map. The others stay and get it as well.";
                        if button.hovered() {
                            crate::widgets::set_tooltip(ui.ctx(), tooltip);
                        }
                        if button.clicked() {
                            share = Some(i);
                            ui.close();
                        }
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
        if let Some(tab) = share {
            self.select_tab(tab);
            self.reveal_tab = true;
            self.share_this_map();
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
        // The rest is only for the map, which is not shown with these lists.
        match self.mode {
            Mode::Layers => {}
            Mode::Images => return self.show_image_size(ui, bottom),
            Mode::Sounds => return self.show_sound_controls(ui, bottom),
        }

        // The buttons on the left always need this much space.
        let mut palette = top;
        palette.cut_left(575.0);
        self.show_palette(ui, palette);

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

        let tooltip = "[{play}] Test the map. A and D to walk, Space to jump, right mouse button to hook, K to respawn, Escape for the menu.";
        if button(&mut top, 40.0, "Test", normal, All, tooltip) {
            self.toggle_play();
        }
        top.cut_left(5.0);

        let tooltip = "[{high_detail}] Toggle high detail.";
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
        let tooltip = "[{animate}] Toggle animation.";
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
        popup(&settings, false, 110.0, |ui| {
            Grid::new("animation settings").show(ui, |ui| {
                ui.label("Time");
                let mut seconds = self.doc.millis / 1000.0;
                let field = DragValue::new(&mut seconds)
                    .range(0.0..=1_000_000.0)
                    .speed(0.02)
                    .fixed_decimals(2)
                    .suffix(" s");
                let field = ui.add(field);
                if field.changed() {
                    self.doc.millis = seconds * 1000.0;
                }
                self.hold_time = field.has_focus() || field.dragged();
                if field.hovered() {
                    set_tooltip(
                        ui.ctx(),
                        "The time that is shown. Drag it or click to type.",
                    );
                }
                ui.end_row();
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
                let item = ui.choice(self.doc.proof.mode == mode, name);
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

        let tooltip = "[{grid}] Toggle grid.";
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

        if button(
            &mut top,
            20.0,
            icon::MINUS,
            normal,
            Left,
            "[{zoom_out}] Zoom out.",
        ) {
            self.doc.camera.zoom_by(1.331, [0.5; 2]);
        }
        let tooltip = "Zoom to normal and remove editor offset.";
        if button(&mut top, 25.0, icon::MAGNIFIER, normal, Middle, tooltip) {
            self.doc.camera.reset_zoom();
        }
        if button(
            &mut top,
            20.0,
            icon::PLUS,
            normal,
            Right,
            "[{zoom_in}] Zoom in.",
        ) {
            self.doc.camera.zoom_by(1.0 / 1.331, [0.5; 2]);
        }
        top.cut_left(5.0);

        let (undo, redo) = self.doc.session.history();
        let undo = Look::enabled(undo.count() > 0);
        let redo = Look::enabled(redo.count() > 0);
        let tooltip = "[{undo}] Undo the last action.";
        if button(&mut top, 25.0, icon::UNDO, undo, Left, tooltip) {
            self.undo();
        }
        let tooltip = "[{redo}] Redo the last action.";
        if button(&mut top, 25.0, icon::REDO, redo, Right, tooltip) {
            self.redo();
        }
        top.cut_left(5.0);

        let has_brush = match self.quads() {
            _ if self.sources().is_some() => false,
            Some(_) => !self.quad_brush.is_empty(),
            None => !self.brush.is_empty(),
        };
        let look = Look::enabled(has_brush);
        let tooltip = "[{flip_x}] Flip the brush horizontally.";
        if button(&mut top, 25.0, icon::FLIP_X, look, Left, tooltip) {
            self.transform_brush(0);
        }
        let tooltip = "[{flip_y}] Flip the brush vertically.";
        if button(&mut top, 25.0, icon::FLIP_Y, look, Right, tooltip) {
            self.transform_brush(1);
        }
        top.cut_left(5.0);

        let tooltip = "[{rotate_left}] Rotate the brush counter-clockwise.";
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
        let tooltip = "[{rotate_right}] Rotate the brush clockwise.";
        if button(&mut top, 25.0, icon::ROTATE_RIGHT, look, Right, tooltip) {
            self.transform_brush(3);
        }

        let look = match self.doc.camera.position == self.doc.proof.focus()
            && self.doc.camera.shift == [0.0; 2]
        {
            true => Look::Disabled,
            false => Look::Selected,
        };
        let tooltip = "[{refocus}] Restore map focus.";
        if button(&mut bottom, 50.0, "Refocus", look, All, tooltip) {
            self.doc.camera.refocus(self.doc.proof.focus());
        }
        bottom.cut_left(5.0);
        let kind = self.selected_layer().and_then(Layer::tiles).map(|t| t.kind);
        let look = match kind {
            Some(_) => selected(self.picker_pinned),
            None => Look::Disabled,
        };
        let tooltip = "[{pin_picker}, Hold {pick_tiles}] Show the tiles to pick a brush from.";
        if button(&mut bottom, 25.0, icon::BRUSH, look, All, tooltip) {
            self.picker_pinned ^= true;
        }
        bottom.cut_left(5.0);
        if self.quads().is_some() {
            let tooltip = "[{add_quad}] Add a new quad.";
            if button(&mut bottom, 60.0, "Add quad", normal, All, tooltip) {
                self.canvas.quads.add = true;
            }
            bottom.cut_left(5.0);
        }
        if self.sources().is_some() {
            let tooltip = "[{add_quad}] Add a new sound source.";
            if button(&mut bottom, 105.0, "Add sound source", normal, All, tooltip) {
                self.canvas.sources.add = true;
            }
            bottom.cut_left(5.0);
        }
        let tooltip =
            "[{destructive}] Toggle brush draw mode: preserve or override existing tiles.";
        let look = selected(self.destructive);
        if button(&mut bottom, 65.0, "Destructive", look, All, tooltip) {
            self.destructive ^= true;
        }
        bottom.cut_left(5.0);
        let open_numbers = std::mem::take(&mut self.open_numbers);
        if let Some(
            kind @ (TilesKind::Tele | TilesKind::Switch | TilesKind::Speedup | TilesKind::Tune),
        ) = kind
        {
            let tooltip = "[{values}] Values of new tiles and of the brush.";
            let response = Button::new(kind.name(), Look::Normal, tooltip).show(
                ui,
                bottom.cut_left(60.0),
                "numbers",
            );
            if open_numbers {
                Popup::open_id(ui.ctx(), Popup::default_response_id(&response));
            }
            popup(&response, false, 130.0, |ui| self.edit_numbers(ui, kind));
            bottom.cut_left(5.0);
        }
        self.show_view_buttons(ui, bottom);
    }

    /// What kinds of layers are shown, at the right edge
    fn show_view_buttons(&mut self, ui: &Ui, bar: Rect) {
        const SOUNDS: f32 = 25.0;
        const KINDS: [f32; 3] = [30.0, 48.0, 40.0];
        let width = SOUNDS + 5.0 + KINDS.iter().sum::<f32>();
        let mut bar = bar;
        bar.min.x = bar.min.x.max(bar.max.x - width);
        let look = match self.doc.shown {
            Shown::Game => Look::Disabled,
            _ => Look::selected(self.doc.show_sounds),
        };
        let tooltip = "[{sound_layers}] Toggle sound layers.";
        let sounds = Button::new(icon::MUSIC, look, tooltip);
        let sounds = sounds.show(ui, bar.cut_left(SOUNDS), tooltip);
        if sounds.clicked() && self.doc.shown != Shown::Game {
            self.doc.show_sounds ^= true;
        }
        bar.cut_left(5.0);
        let kinds = [
            ("All", Shown::All, "Show all layers.", Corners::Left),
            (
                "Design",
                Shown::Design,
                "[{physics_layers}] Hide the physics layers.",
                Corners::None,
            ),
            (
                "Game",
                Shown::Game,
                "[{only_physics}] Show only the physics layers.",
                Corners::Right,
            ),
        ];
        for ((text, shown, tooltip, corners), width) in kinds.into_iter().zip(KINDS) {
            let look = Look::selected(self.doc.shown == shown);
            let button = Button::new(text, look, tooltip).corners(corners);
            if button.show(ui, bar.cut_left(width), tooltip).clicked() {
                self.doc.shown = shown;
            }
        }
    }

    pub fn show_toolbox(&mut self, ui: &mut Ui, rect: Rect) {
        self.panel_background(ui, rect);
        let edge = Rect::from_x_y_ranges(rect.right() - 2.0..=rect.right() + 2.0, rect.y_range());
        let drag = ui.interact(
            edge,
            ui.id().with("toolbox edge"),
            // With only drags, clicks would go to the map below.
            eframe::egui::Sense::click_and_drag(),
        );
        if drag.hovered() || drag.dragged() {
            ui.ctx()
                .set_cursor_icon(eframe::egui::CursorIcon::ResizeHorizontal);
        }
        self.toolbox_width = (self.toolbox_width + drag.drag_delta().x).clamp(80.0, 400.0);
        let mut inner = Rect::from_min_max(rect.min + vec2(2.0, 2.0), rect.max - vec2(3.0, 2.0));
        let search = inner.cut_top(13.0);
        self.show_search(ui, search);
        inner.cut_top(4.0);
        let reveal = self.reveal_selected;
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
        // What was added meanwhile is shown in the next frame.
        self.reveal_selected &= !reveal;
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

    /// The eye in front of a group or layer. `siblings` are what a right click hides. It does nothing
    /// if the buttons for whole kinds of layers hide this one.
    pub fn show_eye(
        &mut self,
        ui: &Ui,
        rect: Rect,
        id: Id,
        siblings: &[Id],
        look: Look,
        is_filtered: bool,
    ) {
        if is_filtered {
            let tooltip = "Hidden with the buttons in the toolbar.";
            let eye = Button::new(icon::EYE_SLASH, Look::Disabled, tooltip).size(8.0);
            eye.corners(Corners::Left).show(ui, rect, ("eye", id));
            return;
        }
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

    pub fn edit_group(&mut self, ui: &mut Ui, id: Id) {
        let map = self.doc.session.map();
        let Some(index) = map.groups.iter().position(|g| g.id == id) else {
            return;
        };
        let last = map.groups.len() - 1;
        let is_game = map.game_group().is_some_and(|g| g.id == id);
        let missing: Vec<TilesKind> = ADDABLE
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
        for name in ["tile", "quads", "sound"] {
            if ui.button(format!("Add {name} layer")).clicked() {
                self.add_design_layer(id, name);
            }
        }
        for kind in missing {
            if ui
                .button(format!("Add {} layer", kind.name().to_lowercase()))
                .clicked()
            {
                self.add_physics_layer(kind);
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
            if is_game {
                let button = ui.button("Clean up game tiles");
                if button.hovered() {
                    let text = "Remove hookable, unhookable and death tiles without a tile in another layer.";
                    set_tooltip(ui.ctx(), text);
                }
                if button.clicked() {
                    self.clean_up_game_tiles();
                    ui.close();
                }
            }
        });
    }

    /// What can be done with several layers at once
    fn edit_layers(&mut self, ui: &mut Ui, layers: &[Id]) {
        ui.colored_label(Color32::from_rgb(255, 80, 80), "Editing multiple layers");
        let map = self.doc.session.map();
        let all: Vec<&Layer> = layers.iter().filter_map(|id| map.layer(*id)).collect();
        let tiles: Vec<&Tiles> = all.iter().filter_map(|l| l.tiles()).collect();
        if tiles.len() == all.len() {
            let size = tiles.iter().fold([0; 2], |size: [u32; 2], t| {
                [size[0].max(t.width), size[1].max(t.height)]
            });
            let mut designs = all.iter().zip(&tiles).filter(|(_, t)| !t.kind.is_physics());
            let color = designs.next().map(|(l, _)| l.props.color);
            // Nothing is changed before the button is clicked.
            let key = ui.id().with(("several", layers, size, color));
            let old = (size, color);
            let mut new = ui.data(|d| d.get_temp(key)).unwrap_or(old);
            Grid::new("layers").num_columns(2).show(ui, |ui| {
                for (name, value) in ["Width", "Height"].iter().zip(&mut new.0) {
                    ui.label(*name);
                    ui.add(DragValue::new(value).range(2..=MAX_LAYER_DIMENSION));
                    ui.end_row();
                }
                if let Some(color) = &mut new.1 {
                    ui.label("Color");
                    *color = color_button(ui, *color).unwrap_or(*color);
                    ui.end_row();
                }
            });
            let fits = new.0[0] as u64 * new.0[1] as u64 <= MAX_LAYER_TILES;
            let apply = eframe::egui::Button::new("Apply");
            if ui.add_enabled(new != old && fits, apply).clicked() {
                self.change_layers(layers, new.0, new.1.filter(|_| new.1 != old.1));
            }
            ui.data_mut(|d| d.insert_temp(key, new));
            self.shift_buttons(ui, layers);
        } else {
            self.choose_for_layers(ui, layers);
        }
        ui.separator();
        if ui.button("Delete layers").clicked() {
            self.doc.session.begin_group("Delete layers");
            for id in layers {
                self.doc.session.edit("Delete layers", Op::RemoveLayer(*id));
            }
            self.doc.session.end_group();
            ui.close();
        }
    }

    /// Lets quads layers use the same image, or sound layers the same sound.
    fn choose_for_layers(&mut self, ui: &mut Ui, layers: &[Id]) {
        let map = self.doc.session.map();
        let used = |id: &Id| match &map.layer(*id)?.content {
            LayerContent::Quads(_) => Some((true, map.layer(*id)?.props.image)),
            LayerContent::Sounds { sound, .. } => Some((false, *sound)),
            LayerContent::Tiles(_) => None,
        };
        let used: Option<Vec<_>> = layers.iter().map(used).collect();
        // Only for layers of the same type
        let Some(used) = used.filter(|u| u.iter().all(|l| l.0 == u[0].0)) else {
            return;
        };
        let quads = used[0].0;
        let files: Vec<(Id, &str)> = match quads {
            true => map.images.iter().map(|i| (i.id, &i.name[..])).collect(),
            false => map.sounds.iter().map(|s| (s.id, &s.name[..])).collect(),
        };
        let same = used.iter().all(|l| l.1 == used[0].1).then_some(used[0].1);
        let current = match same {
            Some(Some(id)) => files.iter().find(|f| f.0 == id).map_or("None", |f| f.1),
            Some(None) => "None",
            None => "Different ones",
        };
        let mut chosen = None;
        ui.horizontal(|ui| {
            ui.label(if quads { "Image" } else { "Sound" });
            crate::automap::choice(ui, current, |ui| {
                let list = ScrollArea::vertical().max_height(200.0);
                list.show(ui, |ui| {
                    let none = std::iter::once((None, "None"));
                    for (id, name) in none.chain(files.iter().map(|f| (Some(f.0), f.1))) {
                        if ui.choice(same == Some(id), name).clicked() {
                            chosen = Some(id);
                        }
                    }
                });
                chosen.is_some()
            });
        });
        let Some(chosen) = chosen else {
            return;
        };
        let ops = layers.iter().filter_map(|id| {
            let layer = *id;
            if !quads {
                let sound = chosen;
                return Some(Op::SetLayerSound { layer, sound });
            }
            let mut props = map.layer(layer)?.props.clone();
            props.image = chosen;
            Some(Op::SetLayerProps { layer, props })
        });
        let ops = ops.collect();
        let label = if quads { "Edit layers" } else { "Change sound" };
        self.doc.session.edit_all(label, ops);
    }

    /// Gives tile layers the same size and, except for physics, the same color.
    fn change_layers(&mut self, layers: &[Id], [width, height]: [u32; 2], color: Option<[i32; 4]>) {
        const LABEL: &str = "Edit layers";
        self.doc.session.begin_group(LABEL);
        for id in layers {
            let layer = *id;
            let old = self.doc.session.map().layer(layer);
            let Some((tiles, props)) = old.and_then(|l| Some((l.tiles()?, l.props.clone()))) else {
                continue;
            };
            let design = !tiles.kind.is_physics();
            if [tiles.width, tiles.height] != [width, height] {
                let op = Op::Resize {
                    layer,
                    width,
                    height,
                };
                self.doc.session.edit(LABEL, op);
                self.automap_changed(layer, None);
            }
            if let Some(color) = color.filter(|c| design && *c != props.color) {
                let props = LayerProps { color, ..props };
                self.doc
                    .session
                    .edit(LABEL, Op::SetLayerProps { layer, props });
            }
        }
        self.doc.session.end_group();
    }

    /// Adds a tile, quads or sound layer at the end of a group.
    pub fn add_design_layer(&mut self, group: Id, name: &str) {
        let map = self.doc.session.map();
        let Some(index) = map.groups.iter().position(|g| g.id == group) else {
            return;
        };
        let index = map.groups[index].layers.len() as u32;
        let content = match name {
            "quads" => LayerContent::Quads(vec![]),
            "sound" => LayerContent::Sounds {
                sound: None,
                sources: vec![],
            },
            _ => {
                let game = map.physics_layer(TilesKind::Game).and_then(Layer::tiles);
                let (width, height) = game.map_or((50, 50), |t| (t.width, t.height));
                LayerContent::Tiles(Tiles::new(TilesKind::Tiles, width, height))
            }
        };
        let id = self.doc.session.new_id();
        let layer = Box::new(Layer {
            id,
            props: LayerProps::default(),
            content,
        });
        self.clear_search(Mode::Layers);
        let op = Op::InsertLayer {
            group,
            index,
            layer,
        };
        if self.doc.session.edit(&format!("Add {name} layer"), op) {
            self.doc.selected = Some(id);
        }
    }

    pub fn add_physics_layer(&mut self, kind: TilesKind) {
        if let Some(id) = add_physics_layer(&mut self.doc.session, kind) {
            self.doc.selected = Some(id);
        }
    }

    pub fn clean_up_game_tiles(&mut self) {
        let removed = session::game_tiles::clean_up(&mut self.doc.session);
        self.notify(format!("Removed {removed} game tiles"));
    }

    pub fn construct_game_tiles(&mut self, layer: Id, index: u8) {
        session::game_tiles::construct(&mut self.doc.session, layer, index);
        let live = self.doc.game_tiles.get(&layer).is_some_and(|c| c.1);
        self.doc.game_tiles.insert(layer, (index, live));
    }

    /// Makes game tiles out of those of a layer.
    fn game_tile_options(&mut self, ui: &mut Ui, id: Id) {
        use session::game_tiles::CHOICES;
        ui.separator();
        let current = self.doc.game_tiles.get(&id).copied();
        let made = CHOICES.iter().find(|c| Some(c.1) == current.map(|c| c.0));
        let name = made.map_or("Game tiles".into(), |c| format!("Game tiles: {}", c.0));
        let mut chosen = None;
        let response = crate::automap::choice(ui, &name, |ui| {
            for (name, index) in CHOICES {
                if ui
                    .choice(made.is_some_and(|m| m.1 == index), name)
                    .clicked()
                {
                    chosen = Some(index);
                }
            }
            chosen.is_some()
        });
        if response.hovered() {
            set_tooltip(ui.ctx(), "Construct game tiles from this layer.");
        }
        if let Some(index) = chosen {
            self.construct_game_tiles(id, index);
        }
        let mut live = current.is_some_and(|c| c.1);
        if let Some((index, _)) = current {
            let response = checkbox(ui, &mut live, "Live game tiles");
            if response.hovered() {
                set_tooltip(
                    ui.ctx(),
                    "Change the game tiles as well when painting in this layer.",
                );
            }
            if response.changed() {
                self.doc.game_tiles.insert(id, (index, live));
            }
        }
    }

    /// Moves all tiles of layers in one direction.
    fn shift_buttons(&mut self, ui: &mut Ui, layers: &[Id]) {
        ui.horizontal(|ui| {
            ui.label("Shift");
            for (text, by) in [
                ("\u{2190}", [-1, 0]),
                ("\u{2192}", [1, 0]),
                ("\u{2191}", [0, -1]),
                ("\u{2193}", [0, 1]),
            ] {
                if ui.button(text).clicked() {
                    let by = by.map(|v| v * self.shift_by);
                    self.doc.session.begin_group("Shift");
                    for id in layers {
                        session::layers::shift(&mut self.doc.session, *id, by);
                        self.automap_changed(*id, None);
                    }
                    self.doc.session.end_group();
                }
            }
            ui.label("by");
            let range = 1..=MAX_LAYER_DIMENSION as i32;
            ui.add(DragValue::new(&mut self.shift_by).range(range));
        });
    }

    pub fn edit_layer(&mut self, ui: &mut Ui, id: Id) {
        let selected = self.doc.selected_layers();
        if selected.len() > 1 && selected.contains(&id) {
            return self.edit_layers(ui, &selected);
        }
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
                ui.label("Color");
                p.color = color_button(ui, p.color).unwrap_or(p.color);
                ui.end_row();
                ui.label("Color env.");
                choose_envelope(ui, map, &mut p.color_env, 4);
                ui.end_row();
                ui.label("Color TO");
                let offset = ui.add(DragValue::new(&mut p.color_env_offset).suffix(" ms"));
                if offset.hovered() {
                    set_tooltip(ui.ctx(), "How far the layer is ahead in the envelope.");
                }
                ui.end_row();
            }
        });
        if !physics && !matches!(layer.content, LayerContent::Sounds { .. }) {
            ui.label("Image");
            ScrollArea::vertical()
                .id_salt("images")
                .max_height(70.0)
                .show(ui, |ui| {
                    ui.choice_value(&mut p.image, None, "None");
                    for (id, name) in images {
                        ui.choice_value(&mut p.image, Some(id), name);
                    }
                });
        }
        if let LayerContent::Sounds { sound: old, .. } = layer.content {
            ui.label("Sound");
            let sounds = &self.doc.session.map().sounds;
            let mut sound = old;
            ScrollArea::vertical()
                .id_salt("sounds")
                .max_height(70.0)
                .show(ui, |ui| {
                    ui.choice_value(&mut sound, None, "None");
                    for s in sounds {
                        ui.choice_value(&mut sound, Some(s.id), &s.name);
                    }
                });
            if sound != old {
                let op = Op::SetLayerSound { layer: id, sound };
                self.doc.session.edit("Change sound", op);
            }
        }
        let mut automap = Automap::None;
        if is_design && p.image != old.image {
            let mut images = self.doc.session.map().images.iter();
            let image = images.find(|i| Some(i.id) == p.image);
            if image.is_some_and(|i| !fits_tiles(i)) {
                p.image = old.image;
                self.notify_unsuitable();
            }
        }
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
            self.shift_buttons(ui, &[id]);
        }
        if session::game_tiles::offset(self.doc.session.map(), id).is_some() {
            self.game_tile_options(ui, id);
        }
        ui.separator();
        if !physics && ui.button("Duplicate layer").clicked() {
            if let Some(copy) = session::layers::duplicate(&mut self.doc.session, id) {
                self.doc.select_layers(vec![copy]);
            }
            ui.close();
        }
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
                self.delete_layer(id);
                ui.close();
            }
        });
    }

    pub fn delete_layer(&mut self, id: Id) {
        self.doc.session.edit("Delete layer", Op::RemoveLayer(id));
    }

    pub fn toggle_panel(&mut self, panel: Panel) {
        self.panel = match self.panel == panel {
            true => Panel::None,
            false => panel,
        };
        self.doc.server_settings.focus();
    }

    pub fn show_status(&mut self, ui: &mut Ui, bar: Rect) {
        self.panel_background(ui, bar);
        let mut bar = bar.shrink(2.0);
        let buttons = [
            (Panel::Log, "Log", "Toggle the list of messages."),
            (Panel::History, "History", "Toggle the editor history."),
            (Panel::Envelopes, "Envelopes", "Toggle the envelope editor."),
            (
                Panel::ServerSettings,
                "Server settings",
                "Toggle the server settings editor.",
            ),
        ];
        let width = |text: &str| {
            let font = FontId::proportional(10.0);
            let galley = ui
                .painter()
                .layout_no_wrap(text.to_owned(), font, Color32::WHITE);
            galley.size().x
        };
        // All as wide as the longest one needs, with some space around its text
        let longest = buttons.iter().map(|b| width(b.1)).fold(0.0, f32::max);
        let width = (longest + 24.0).ceil();
        for (panel, text, tooltip) in buttons {
            let look = Look::selected(self.panel == panel);
            if Button::new(text, look, tooltip)
                .show(ui, bar.cut_right(width), text)
                .clicked()
            {
                self.toggle_panel(panel);
            }
            bar.cut_right(5.0);
        }
        let shown = Duration::from_secs(8);
        let message = self
            .message
            .as_ref()
            .filter(|(_, time)| time.elapsed() < shown);
        let followed = self.followed_name();
        let followed = followed.map(|n| format!("Following {n}. Move or zoom the view to stop."));
        let tooltip = take_tooltip(ui.ctx()).map(|t| self.settings.keys.fill(&t));
        let text = if let Some(tooltip) = &tooltip {
            tooltip
        } else if self.is_saving() {
            "Saving..."
        } else if let Some((message, time)) = message {
            ui.ctx()
                .request_repaint_after(shown.saturating_sub(time.elapsed()));
            message
        } else if let Some(text) = &followed {
            text
        } else if self.mode != Mode::Layers {
            "Ctrl+click selects several, shift+click a range. Right click for options."
        } else if self.text_mode.is_some() {
            "Type on your keyboard to insert letters and numbers. Press Escape to end text mode."
        } else if self.quads().is_some() {
            match self.quad_brush.is_empty() {
                true if self.canvas.quads.has_selection() => {
                    "Press R to rotate or E to scale the selected quads. Hold shift to select several quads."
                }
                true => {
                    "Drag with the left mouse button to create a brush. Hold shift to select several quads. Ctrl+right click selects a layer."
                }
                false => "Left mouse button places the quads. Right click clears the brush.",
            }
        } else if self.sources().is_some() {
            match self.source_brush.is_empty() {
                true => {
                    "Drag with the left mouse button to create a brush. Ctrl+right click selects a layer."
                }
                false => "Left mouse button places the sources. Right click clears the brush.",
            }
        } else if !self.brush.is_empty() {
            "Left mouse button paints, with Shift it fills an area. Right click clears the brush."
        } else {
            "Drag to create a brush, Space picks tiles. Right click moves your tee, with Ctrl it selects a layer."
        };
        let painter = ui.painter().with_clip_rect(bar);
        let lay_out = |size| {
            let font = FontId::proportional(size);
            let width = bar.width() - 3.0;
            let mut job =
                eframe::egui::text::LayoutJob::simple(text.to_owned(), font, Color32::WHITE, width);
            // More would not fit into the bar. The rest ends with dots.
            job.wrap.max_rows = 2;
            painter.layout_job(job)
        };
        let mut line = lay_out(10.0);
        if line.rows.len() > 1 {
            line = lay_out(6.0);
        }
        let at = bar.left_center() + vec2(1.5, -line.size().y / 2.0);
        painter.galley(at, line, Color32::WHITE);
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
        let drag = ui.interact(edge, id, eframe::egui::Sense::click_and_drag());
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
