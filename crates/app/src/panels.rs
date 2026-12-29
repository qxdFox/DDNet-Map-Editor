//! Menu bar, toolbar, layer and image lists, status bar.

use crate::app::{Action, Editor, Mode, Panel};
use crate::assets;
use crate::widgets::*;
use ddmap::*;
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
                ..Button::new(text, Look::Normal, "")
            }
            .show(ui, rect, text)
        };
        let file = item(&mut bar, ui, "File");
        Popup::menu(&file).show(|ui| {
            ui.set_width(130.0);
            for (text, keys, action) in [
                ("New", "Ctrl+N", Action::New),
                ("Open", "Ctrl+O", Action::Open),
            ] {
                if ui
                    .add(eframe::egui::Button::new(text).shortcut_text(keys))
                    .clicked()
                {
                    self.unless_unsaved(action);
                }
            }
            for (text, keys, choose) in
                [("Save", "Ctrl+S", false), ("Save as", "Ctrl+Shift+S", true)]
            {
                if ui
                    .add(eframe::egui::Button::new(text).shortcut_text(keys))
                    .clicked()
                {
                    self.save(choose);
                }
            }
            ui.separator();
            if ui.button("Exit").clicked() {
                self.unless_unsaved(Action::Quit);
            }
        });
        let look = if self.coop.is_some() {
            Look::Good
        } else {
            Look::Normal
        };
        let rect = bar.cut_left(60.0);
        let peers = self.other_peers().count();
        let text = if self.coop.is_some() {
            format!("Coop ({})", peers + 1)
        } else {
            "Coop".into()
        };
        let button = Button {
            left_aligned: true,
            ..Button::new(&text, look, "")
        };
        if button.show(ui, rect, "coop").clicked() {
            self.coop_form.open ^= true;
        }

        let [x, y] = mouse.unwrap_or_default().map(|v| v / 32.0);
        let text = format!("X: {x:.1}, Y: {y:.1}, Z: {:.1}", self.camera.zoom * 100.0);
        ui.painter().text(
            bar.right_center(),
            Align2::RIGHT_CENTER,
            text,
            FontId::proportional(10.0),
            Color32::WHITE,
        );
    }

    pub fn show_toolbar(&mut self, ui: &mut Ui, bar: Rect) {
        self.panel_background(ui, bar);
        let mut bar = bar.shrink(3.0);
        let mut modes = bar.cut_left(self.toolbox_width - 3.0);
        modes = modes.cut_bottom(22.0);
        let half = (modes.width() - 5.0) / 2.0;
        for (icon, mode, tooltip) in [
            (icon::LAYERS, Mode::Layers, "Go to layers management."),
            (icon::IMAGE, Mode::Images, "Go to images management."),
        ] {
            let button = Button::new(icon, Look::selected(self.mode == mode), tooltip);
            if button.show(ui, modes.cut_left(half), tooltip).clicked() {
                self.mode = mode;
            }
        }
        let mut top = bar.cut_top(21.0);
        bar.cut_top(5.0);
        let mut bottom = bar.cut_top(21.0);

        let button = |row: &mut Rect, width, text, look, tooltip| {
            Button::new(text, look, tooltip)
                .show(ui, row.cut_left(width), tooltip)
                .clicked()
        };
        if button(
            &mut top,
            40.0,
            "HD",
            Look::selected(self.show_detail),
            "[Ctrl+H] Toggle high detail.",
        ) {
            self.show_detail ^= true;
        }
        top.cut_left(5.0);
        if button(
            &mut top,
            25.0,
            icon::TO_START,
            Look::Normal,
            "Jump to beginning of animation.",
        ) {
            (self.millis, self.animate) = (0.0, false);
        }
        let play = if self.animate {
            icon::PAUSE
        } else {
            icon::PLAY
        };
        if button(
            &mut top,
            25.0,
            play,
            Look::selected(self.animate),
            "[Ctrl+M] Toggle animation.",
        ) {
            self.animate ^= true;
        }
        top.cut_left(5.0);
        if button(
            &mut top,
            25.0,
            icon::GRID,
            Look::selected(self.show_grid),
            "[Ctrl+G] Toggle grid.",
        ) {
            self.show_grid ^= true;
        }
        top.cut_left(5.0);
        if button(&mut top, 20.0, "-", Look::Normal, "[-] Zoom out.") {
            self.camera.zoom_by(1.331, [0.5; 2]);
        }
        if button(
            &mut top,
            25.0,
            icon::MAGNIFIER,
            Look::Normal,
            "Zoom to normal and remove editor offset.",
        ) {
            self.camera.reset_zoom();
        }
        if button(&mut top, 20.0, "+", Look::Normal, "[+] Zoom in.") {
            self.camera.zoom_by(1.0 / 1.331, [0.5; 2]);
        }
        top.cut_left(5.0);
        let (undo, redo) = self.session.history();
        let (can_undo, can_redo) = (undo.count() > 0, redo.count() > 0);
        if button(
            &mut top,
            25.0,
            icon::UNDO,
            Look::enabled(can_undo),
            "[Ctrl+Z] Undo the last action.",
        ) {
            self.undo();
        }
        if button(
            &mut top,
            25.0,
            icon::REDO,
            Look::enabled(can_redo),
            "[Ctrl+Y] Redo the last action.",
        ) {
            self.redo();
        }
        top.cut_left(5.0);
        let look = Look::enabled(self.brush.is_some());
        for (how, icon, tooltip) in [
            (0, icon::FLIP_X, "[N] Flip the brush horizontally."),
            (1, icon::FLIP_Y, "[M] Flip the brush vertically."),
            (
                2,
                icon::ROTATE_LEFT,
                "[R] Rotate the brush counter-clockwise.",
            ),
            (3, icon::ROTATE_RIGHT, "[T] Rotate the brush clockwise."),
        ] {
            if button(&mut top, 25.0, icon, look, tooltip) {
                self.transform_brush(how);
            }
        }

        if button(
            &mut bottom,
            50.0,
            "Refocus",
            Look::Normal,
            "[Home] Restore map focus.",
        ) {
            self.camera.position = [0.0; 2];
        }
        bottom.cut_left(5.0);
        let kind = self.selected_layer().and_then(Layer::tiles).map(|t| t.kind);
        let look = if kind.is_none() {
            Look::Disabled
        } else {
            Look::selected(self.picker_pinned)
        };
        if button(
            &mut bottom,
            25.0,
            icon::BRUSH,
            look,
            "[Space] Show the tiles to pick a brush from.",
        ) {
            self.picker_pinned ^= true;
        }
        bottom.cut_left(5.0);
        let tooltip = "[Ctrl+D] Toggle brush draw mode: preserve or override existing tiles.";
        if button(
            &mut bottom,
            65.0,
            "Destructive",
            Look::selected(self.destructive),
            tooltip,
        ) {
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
        let inner = rect.shrink2(vec2(3.0, 2.0));
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ScrollArea::vertical()
                .id_salt(self.mode as u8)
                .auto_shrink(false)
                .show(ui, |ui| match self.mode {
                    Mode::Layers => self.show_layers(ui),
                    Mode::Images => self.show_images(ui),
                });
        });
    }

    pub fn layer_label(&self, layer: &Layer) -> String {
        if !layer.props.name.is_empty() {
            return layer.props.name.clone();
        }
        let image = self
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
                let sound = usize::try_from(*sound)
                    .ok()
                    .and_then(|i| self.session.map().sounds.get(i));
                sound.map_or("Sounds".into(), |s| s.name.clone())
            }
        }
    }

    /// The eye in front of a group or layer. `siblings` are what a right click hides.
    fn show_eye(&mut self, ui: &Ui, rect: Rect, id: Id, siblings: &[Id], look: Look) {
        let icon = if self.hidden.contains(&id) {
            icon::EYE_SLASH
        } else {
            icon::EYE
        };
        let tooltip = "Left click to toggle visibility. Right click to show only this one.";
        let response = Button {
            size: 7.0,
            ..Button::new(icon, look, tooltip)
        }
        .show(ui, rect, ("eye", id));
        if response.clicked() && !self.hidden.remove(&id) {
            self.hidden.insert(id);
        }
        if response.secondary_clicked() {
            let others = || siblings.iter().filter(|s| **s != id);
            let alone = others().all(|s| self.hidden.contains(s));
            self.hidden.remove(&id);
            for other in others() {
                if alone {
                    self.hidden.remove(other)
                } else {
                    self.hidden.insert(*other)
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
        let map = self.session.map();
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
                    format!("#{i} {}", group.props.name),
                    rows.collect(),
                )
            })
            .collect();
        let group_ids: Vec<Id> = groups.iter().map(|g| g.0).collect();
        ui.spacing_mut().item_spacing.y = 2.0;
        let width = ui.available_width();
        let row = |ui: &mut Ui| ui.allocate_space(vec2(width, ROW)).1;

        for (id, label, layers) in groups {
            let mut rect = row(ui);
            let collapsed = self.collapsed.contains(&id);
            self.show_eye(
                ui,
                rect.cut_left(15.0),
                id,
                &group_ids,
                Look::selected(collapsed),
            );
            let active = layers.iter().any(|l| Some(l.id) == self.selected);
            let tooltip = "Click to select, double click to collapse, right click for options.";
            let button = Button {
                left_aligned: true,
                ..Button::new(&label, Look::selected(active), tooltip)
            };
            let response = button.show(ui, rect, ("group", id));
            if response.double_clicked() && !self.collapsed.remove(&id) {
                self.collapsed.insert(id);
            } else if response.clicked() && !active {
                self.selected = layers.first().map(|l| l.id).or(self.selected);
            }
            popup(&response, true, 145.0, |ui| self.edit_group(ui, id));
            if !collapsed {
                let layer_ids: Vec<Id> = layers.iter().map(|l| l.id).collect();
                for layer in layers {
                    let mut rect = row(ui);
                    rect.cut_left(12.0);
                    self.show_eye(ui, rect.cut_left(15.0), layer.id, &layer_ids, Look::Normal);
                    let look = match (Some(layer.id) == self.selected, layer.physics) {
                        (true, true) => Look::DimSelected,
                        (true, false) => Look::Selected,
                        (false, true) => Look::Dim,
                        (false, false) => Look::Normal,
                    };
                    let tooltip = "Select layer. Right click for options.";
                    let button = Button {
                        left_aligned: true,
                        ..Button::new(&layer.label, look, tooltip)
                    };
                    let response = button.show(ui, rect, ("layer", layer.id));
                    if response.clicked() || response.secondary_clicked() {
                        self.selected = Some(layer.id);
                    }
                    popup(&response, true, 150.0, |ui| self.edit_layer(ui, layer.id));
                }
            }
            ui.add_space(3.0);
        }
        let rect = row(ui);
        if Button::new("Add group", Look::Normal, "Add a new group.")
            .show(ui, rect, "add group")
            .clicked()
        {
            let group = Group {
                id: self.session.new_id(),
                props: GroupProps::default(),
                layers: vec![],
            };
            let index = self.session.map().groups.len() as u32;
            self.session.edit(
                "Add group",
                Op::InsertGroup {
                    index,
                    group: Box::new(group),
                },
            );
        }
    }

    fn edit_group(&mut self, ui: &mut Ui, id: Id) {
        let map = self.session.map();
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
                ui.checkbox(&mut p.clipping, "");
                ui.end_row();
                pair(ui, "Clip X/Y", &mut p.clip[..2]);
                pair(ui, "Clip W/H", &mut p.clip[2..]);
            }
        });
        if p != *old {
            self.session.edit(
                "Edit group",
                Op::SetGroupProps {
                    group: id,
                    props: p,
                },
            );
        }
        ui.separator();
        if ui.button("Add tile layer").clicked() {
            let game = self
                .session
                .map()
                .physics_layer(TilesKind::Game)
                .and_then(Layer::tiles);
            let (width, height) = game.map_or((50, 50), |t| (t.width, t.height));
            let layer = Layer {
                id: self.session.new_id(),
                props: LayerProps::default(),
                content: LayerContent::Tiles(Tiles::new(TilesKind::Tiles, width, height)),
            };
            self.selected = Some(layer.id);
            let index = self.session.map().groups[index].layers.len() as u32;
            self.session.edit(
                "Add tile layer",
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
                self.selected = add_physics_layer(&mut self.session, kind).or(self.selected);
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
                self.session.edit(
                    "Move group",
                    Op::MoveGroup {
                        group: id,
                        index: to as u32,
                    },
                );
            }
            if !is_game && ui.button("Delete group").clicked() {
                self.session.edit("Delete group", Op::RemoveGroup(id));
                ui.close();
            }
        });
    }

    fn edit_layer(&mut self, ui: &mut Ui, id: Id) {
        let map = self.session.map();
        let Some((g, index)) = map.locate(id) else {
            return;
        };
        let group = &map.groups[g];
        let (group_id, last) = (group.id, group.layers.len() - 1);
        let layer = &group.layers[index];
        let tiles = layer.tiles().map(|t| (t.kind, [t.width, t.height]));
        let physics = tiles.is_some_and(|(kind, _)| kind.is_physics());
        let images: Vec<(Id, String)> = map.images.iter().map(|i| (i.id, i.name.clone())).collect();
        let old = &layer.props;
        let mut p = old.clone();
        Grid::new("layer").num_columns(2).show(ui, |ui| {
            if !physics {
                ui.label("Name");
                ui.add(TextEdit::singleline(&mut p.name).char_limit(11));
                ui.end_row();
                ui.label("Detail");
                let mut detail = p.flags & 1 != 0;
                ui.checkbox(&mut detail, "");
                p.flags = p.flags & !1 | detail as i32;
                ui.end_row();
            }
            if tiles.is_some() && !physics {
                pair(ui, "Red/Green", &mut p.color[..2]);
                pair(ui, "Blue/Alpha", &mut p.color[2..]);
                p.color = p.color.map(|c| c.clamp(0, 255));
                pair(ui, "Color env.", std::slice::from_mut(&mut p.color_env));
                p.color_env = p.color_env.clamp(-1, map.envelopes.len() as i32 - 1);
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
        if p != *old {
            self.session.edit(
                "Edit layer",
                Op::SetLayerProps {
                    layer: id,
                    props: p,
                },
            );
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
                    self.session.edit(
                        "Resize",
                        Op::Resize {
                            layer: id,
                            width: new[0],
                            height: new[1],
                        },
                    );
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
                self.session.edit(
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
                self.session.edit("Delete layer", Op::RemoveLayer(id));
                ui.close();
            }
        });
    }

    fn show_images(&mut self, ui: &mut Ui) {
        let map = self.session.map();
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
                let look = match (self.selected_image == Some(*id), used) {
                    (true, _) => Look::Selected,
                    (false, true) => Look::Normal,
                    (false, false) => Look::Dim,
                };
                let tooltip = if *used {
                    "Select image."
                } else {
                    "Select image. No layer uses it."
                };
                let button = Button {
                    left_aligned: true,
                    ..Button::new(name, look, tooltip)
                };
                let response = button.show(ui, rect, ("image", id));
                if response.clicked() {
                    self.selected_image = Some(*id);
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

    fn preview_image(&self, ui: &mut Ui, id: Id) {
        let Some(image) = self.session.map().images.iter().find(|i| i.id == id) else {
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
        let mut dialog = rfd::FileDialog::new().add_filter("PNG images", &["png"]);
        if let Some(folder) = assets::ddnet_folder()
            .map(|f| f.join("mapres"))
            .filter(|f| f.is_dir())
        {
            dialog = dialog.set_directory(folder);
        }
        let Some(path) = dialog.pick_file() else {
            return;
        };
        match assets::load_image(&path, self.session.new_id()) {
            Ok(image)
                if self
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
                let index = self.session.map().images.len() as u32;
                self.selected_image = Some(image.id);
                if !self.session.edit(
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
        for (panel, text) in [(Panel::Log, "Log"), (Panel::History, "History")] {
            let look = Look::selected(self.panel == panel);
            if Button::new(text, look, "")
                .show(ui, bar.cut_right(100.0), text)
                .clicked()
            {
                self.panel = if self.panel == panel {
                    Panel::None
                } else {
                    panel
                };
            }
            bar.cut_right(10.0);
        }
        let shown = Duration::from_secs(8);
        let message = self
            .message
            .as_ref()
            .filter(|(_, time)| time.elapsed() < shown);
        let text = if self.is_saving() {
            "Saving..."
        } else if let Some((message, time)) = message {
            ui.ctx()
                .request_repaint_after(shown.saturating_sub(time.elapsed()));
            message
        } else if self.brush.is_some() {
            "Left mouse button paints, with Shift it fills an area. Right click clears the brush."
        } else {
            "Drag with the left mouse button to create a brush, or hold Space to pick tiles. Ctrl+right click selects a layer."
        };
        let painter = ui.painter().with_clip_rect(bar);
        painter.text(
            bar.left_center(),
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
                    let (undo, redo) = self.session.history();
                    undo.for_each(|label| drop(ui.label(label)));
                    redo.for_each(|label| drop(ui.weak(label)));
                });
        });
    }
}
