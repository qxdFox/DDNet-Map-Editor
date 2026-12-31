//! The list of groups and layers, where they can be selected and dragged.

use crate::app::{Editor, Mode};
use crate::coop::peer_color;
use crate::list_search::{group_label, matches};
use crate::panels::popup;
use crate::widgets::*;
use ddmap::*;
use eframe::egui::{Color32, Key, Rect, Response, Ui, pos2, vec2};
use session::Op;
use session::layers::{move_group, move_layers};
use std::collections::HashSet;

const ROW: f32 = 12.0;
/// From one row to the next
const STEP: f32 = ROW + 2.0;
/// Between two groups
const SPACE: f32 = 5.0;
const OTHER_PARALLAX: &str =
    "Only layers of groups with the same parallax can be selected together.";

/// What is being dragged to another place
#[derive(Clone, PartialEq)]
enum Item {
    Group(Id),
    Layers(Vec<Id>),
}

#[derive(Clone)]
pub struct Drag {
    item: Item,
    /// From the top of the dragged rows to the mouse
    grab: f32,
}

/// Everything the list needs, so that the map can be edited while showing it
struct Row {
    id: Id,
    physics: bool,
    /// Whether the search finds it
    found: bool,
}

struct GroupRows {
    id: Id,
    label: String,
    collapsed: bool,
    layers: Vec<Row>,
}

impl GroupRows {
    fn ids(&self) -> Vec<Id> {
        self.layers.iter().map(|l| l.id).collect()
    }

    fn found(&self) -> impl Iterator<Item = &Row> {
        self.layers.iter().filter(|l| l.found)
    }

    fn rows(&self) -> usize {
        1 + if self.collapsed { 0 } else { self.layers.len() }
    }
}

impl Editor {
    fn group_rows(&self) -> Vec<GroupRows> {
        let filter = self.list_filter();
        let layers: HashSet<Id> = match filter.is_empty() {
            true => HashSet::new(),
            false => self.found_layers().into_iter().collect(),
        };
        let groups = self.doc.session.map().groups.iter().enumerate();
        let group = |(i, group): (usize, &Group)| GroupRows {
            id: group.id,
            label: group_label(i, group),
            // What was found must not be hidden.
            collapsed: filter.is_empty() && self.doc.collapsed.contains(&group.id),
            layers: group
                .layers
                .iter()
                .map(|layer| Row {
                    id: layer.id,
                    physics: layer.tiles().is_some_and(|t| t.kind.is_physics()),
                    found: filter.is_empty() || layers.contains(&layer.id),
                })
                .collect(),
        };
        groups.map(group).collect()
    }

    /// Marks the layers others are working on.
    fn mark_peers(&self, ui: &Ui, rect: Rect, response: &Response, layers: &[Id]) {
        let here: Vec<(Color32, &str)> = self
            .other_peers()
            .filter(|(_, p)| {
                p.cursor
                    .and_then(|c| c.layer)
                    .is_some_and(|l| layers.contains(&l))
            })
            .map(|(id, p)| (peer_color(id), p.name.as_str()))
            .collect();
        for (i, (color, _)) in here.iter().enumerate() {
            let at = rect.right_center() - vec2(5.0 + 6.0 * i as f32, 0.0);
            let scale = ui.ctx().pixels_per_point();
            let stroke = (line_width(scale), Color32::BLACK);
            ui.painter().circle(snap(scale, at), 2.5, *color, stroke);
        }
        if response.hovered() && !here.is_empty() {
            let names: Vec<&str> = here.iter().map(|p| p.1).collect();
            set_tooltip(ui.ctx(), &format!("Working here: {}", names.join(", ")));
        }
    }

    fn show_group_row(
        &mut self,
        ui: &mut Ui,
        mut rect: Rect,
        group: &GroupRows,
        all: &[Id],
        selection: &[Id],
    ) {
        let id = group.id;
        let top = rect.top();
        let look = Look::selected(group.collapsed);
        self.show_eye(ui, rect.cut_left(15.0), id, all, look, false);
        let ids = group.ids();
        let active = self.doc.selected.is_some_and(|s| ids.contains(&s));
        let tooltip = "Click to select, with shift several groups. Double click to collapse, right click for options.";
        let has_selected = ids.iter().any(|id| selection.contains(id));
        let button = Button::new(&group.label, Look::selected(has_selected), tooltip)
            .margin(5.0)
            .movable()
            .corners(Corners::Right);
        let response = button.show(ui, rect, ("group", id));
        if group.collapsed && active && self.reveal_selected {
            ui.scroll_to_rect(rect, None);
        }
        if group.collapsed {
            self.mark_peers(ui, rect, &response, &ids);
        }
        let shift = ui.input(|i| i.modifiers.shift);
        if response.double_clicked() && !shift {
            if !self.doc.collapsed.remove(&id) {
                self.doc.collapsed.insert(id);
            }
        } else if response.clicked() {
            let found: Vec<Id> = group.found().map(|l| l.id).collect();
            if shift && !found.is_empty() {
                if !self.doc.toggle_layers(&found) {
                    self.notify(OTHER_PARALLAX.into());
                }
            } else if let (false, Some(first)) = (active, found.first()) {
                self.doc.select_layers(vec![*first]);
            }
        }
        self.start_drag(&response, top, Item::Group(id));
        popup(&response, true, 145.0, |ui| self.edit_group(ui, id));
    }

    fn show_layer_row(
        &mut self,
        ui: &mut Ui,
        mut rect: Rect,
        layer: &Row,
        group: &GroupRows,
        selection: &[Id],
    ) {
        let id = layer.id;
        let Some(content) = self.doc.session.map().layer(id) else {
            return;
        };
        let label = self.layer_label(content);
        let is_filtered = self.doc.is_filtered(content);
        let top = rect.top();
        rect.cut_left(12.0);
        let eye = rect.cut_left(15.0);
        self.show_eye(ui, eye, id, &group.ids(), Look::Normal, is_filtered);
        let selected = selection.contains(&id);
        if self.reveal_selected && self.doc.selected == Some(id) {
            ui.scroll_to_rect(rect, None);
        }
        let look = match (selected, layer.physics) {
            (true, true) => Look::DimSelected,
            (true, false) => Look::Selected,
            (false, true) => Look::Dim,
            (false, false) => Look::Normal,
        };
        let tooltip = "Select layer. Hold shift to select multiple, also from other groups. Right click for options.";
        let button = Button::new(&label, look, tooltip)
            .margin(5.0)
            .movable()
            .corners(Corners::Right);
        let response = button.show(ui, rect, ("layer", id));
        self.mark_peers(ui, rect, &response, &[id]);
        if response.clicked() && ui.input(|i| i.modifiers.shift) {
            if !self.doc.toggle_layer(id) {
                self.notify(OTHER_PARALLAX.into());
            }
        } else if response.clicked() || response.secondary_clicked() && !selected {
            self.doc.select_layers(vec![id]);
        }
        if response.drag_started_by(eframe::egui::PointerButton::Primary) {
            let layers = if selected {
                selection.to_vec()
            } else {
                vec![id]
            };
            if !selected {
                self.doc.select_layers(layers.clone());
            }
            // Physics layers always stay in the group of the game layer.
            let map = self.doc.session.map();
            let physics = |id: &Id| {
                let tiles = map.layer(*id).and_then(Layer::tiles);
                tiles.is_some_and(|t| t.kind.is_physics())
            };
            if !layers.iter().any(physics) {
                let above = layers.iter().position(|l| *l == id).unwrap_or(0);
                let top = top - above as f32 * STEP;
                self.start_drag(&response, top, Item::Layers(layers));
            }
        }
        popup(&response, true, 150.0, |ui| self.edit_layer(ui, id));
    }

    fn start_drag(&mut self, response: &Response, top: f32, item: Item) {
        let origin = response.ctx.input(|i| i.pointer.press_origin());
        let started = response.drag_started_by(eframe::egui::PointerButton::Primary);
        if started && !self.list_filter().is_empty() {
            // It would not be clear where it goes between what is hidden.
            self.notify("Clear the search to move layers and groups.".into());
        } else if let (true, Some(origin)) = (started, origin) {
            let grab = origin.y - top;
            self.layer_drag = Some(Drag { item, grab });
        }
    }

    pub fn show_layers(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = STEP - ROW;
        let width = ui.available_width();
        let row = |ui: &mut Ui| ui.allocate_space(vec2(width, ROW)).1;
        let gap = |ui: &mut Ui, rows: usize| {
            ui.allocate_space(vec2(width, rows as f32 * STEP - (STEP - ROW)));
        };
        let groups = self.group_rows();
        let selection = self.doc.selected_layers();
        let group_ids: Vec<Id> = groups.iter().map(|g| g.id).collect();
        let (mouse, down, escape) = ui.input(|i| {
            let mouse = i.pointer.latest_pos().map_or(0.0, |p| p.y);
            (mouse, i.pointer.primary_down(), i.key_pressed(Key::Escape))
        });
        if escape {
            self.layer_drag = None;
        }
        let drag = self.layer_drag.clone();
        let item = drag.as_ref().map(|d| &d.item);
        let all = drag.is_some() || self.reveal_selected;
        // A gap shows where the dragged rows would go: in front of which group, and of which layer.
        let mut target: Option<(Option<Id>, Option<Id>)> = None;
        let mut previous = None;
        let filter = self.list_filter();
        // Also groups without layers, if their name fits
        let shown = |g: &&GroupRows| matches(&g.label, filter) || g.found().next().is_some();
        let shown: Vec<_> = groups.iter().filter(shown).collect();
        if shown.is_empty() && !filter.is_empty() {
            ui.vertical_centered(|ui| ui.label("Nothing found"));
        }
        for group in shown {
            let top = ui.cursor().top();
            match item {
                Some(Item::Group(id)) if *id == group.id => continue,
                Some(Item::Group(id)) if target.is_none() => {
                    let half = group.rows() as f32 * STEP / 2.0;
                    if mouse < top + half {
                        target = Some((Some(group.id), None));
                        let rows = groups.iter().find(|g| g.id == *id);
                        gap(ui, rows.map_or(1, GroupRows::rows));
                        ui.add_space(SPACE);
                    }
                }
                Some(Item::Layers(layers))
                    if target.is_none()
                        && previous.is_some()
                        && mouse < top - SPACE + ROW / 2.0 =>
                {
                    target = Some((previous, None));
                    gap(ui, layers.len());
                }
                _ => {}
            }
            let rect = row(ui);
            if all || is_row_needed(ui, rect) {
                self.show_group_row(ui, rect, group, &group_ids, &selection);
            }
            for layer in group.found().filter(|_| !group.collapsed) {
                if let Some(Item::Layers(layers)) = item {
                    if layers.contains(&layer.id) {
                        continue;
                    }
                    if target.is_none() && mouse < ui.cursor().top() + ROW / 2.0 {
                        target = Some((Some(group.id), Some(layer.id)));
                        gap(ui, layers.len());
                    }
                }
                let rect = row(ui);
                if all || is_row_needed(ui, rect) {
                    self.show_layer_row(ui, rect, layer, group, &selection);
                }
            }
            ui.add_space(SPACE);
            previous = Some(group.id);
        }
        if let (Some(item), None) = (item, target) {
            match item {
                Item::Group(id) => {
                    let rows = groups.iter().find(|g| g.id == *id);
                    gap(ui, rows.map_or(1, GroupRows::rows));
                    ui.add_space(SPACE);
                    target = Some((None, None));
                }
                Item::Layers(layers) => {
                    target = Some((previous, None));
                    gap(ui, layers.len());
                }
            }
        }
        self.show_layer_buttons(ui, width, group_ids.clone());

        let (Some(drag), Some(target)) = (drag, target) else {
            return;
        };
        // The dragged rows follow the mouse above all others.
        let left = ui.min_rect().left();
        let mut top = (mouse - drag.grab).max(ui.min_rect().top());
        let mut next = || {
            let rect = Rect::from_min_size(pos2(left, top), vec2(width, ROW));
            top += STEP;
            rect
        };
        for group in &groups {
            let whole = drag.item == Item::Group(group.id);
            if whole {
                self.show_group_row(ui, next(), group, &group_ids, &selection);
            }
            for layer in &group.layers {
                let dragged = match &drag.item {
                    Item::Group(_) => whole && !group.collapsed,
                    Item::Layers(layers) => layers.contains(&layer.id),
                };
                if dragged {
                    self.show_layer_row(ui, next(), layer, group, &selection);
                }
            }
        }
        // Near the edges the list scrolls, also while the mouse does not move.
        let clip = ui.clip_rect();
        for (distance, direction) in [(mouse - clip.top(), 1.0), (clip.bottom() - mouse, -1.0)] {
            if distance < 2.0 * ROW {
                ui.scroll_with_delta(vec2(0.0, direction * 3.0));
                ui.ctx().request_repaint();
            }
        }
        if !down {
            self.layer_drag = None;
            match (drag.item, target) {
                (Item::Group(id), (before, _)) => move_group(&mut self.doc.session, id, before),
                (Item::Layers(layers), (Some(group), before)) => {
                    move_layers(&mut self.doc.session, &layers, group, before);
                }
                _ => {}
            }
        }
    }

    pub fn add_empty_group(&mut self) {
        self.clear_search(Mode::Layers);
        let group = Box::new(Group {
            id: self.doc.session.new_id(),
            props: GroupProps::default(),
            layers: vec![],
        });
        let index = self.doc.session.map().groups.len() as u32;
        self.doc
            .session
            .edit("Add group", Op::InsertGroup { index, group });
    }

    fn show_layer_buttons(&mut self, ui: &mut Ui, width: f32, group_ids: Vec<Id>) {
        let row = |ui: &mut Ui| ui.allocate_space(vec2(width, ROW)).1;
        let rect = row(ui);
        if Button::new("Add group", Look::Normal, "Add a new group.")
            .show(ui, rect, "add group")
            .clicked()
        {
            self.add_empty_group();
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
}
