//! The values of teleporters, switches, speedups and tune zones.

use crate::app::Editor;
use crate::canvas::TILE;
use crate::widgets::set_tooltip;
use ddmap::*;
use eframe::egui::{Color32, DragValue, Grid, Ui};
use session::numbers::{find, next_free, used};

pub struct Search {
    number: u8,
    last: Option<[i32; 2]>,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            number: 1,
            last: None,
        }
    }
}

const FREE: Color32 = Color32::from_rgb(40, 90, 40);
const USED: Color32 = Color32::from_rgb(110, 40, 40);

/// A number whose color shows whether it is already used, and a button for the next free one
fn number(ui: &mut Ui, label: &str, value: &mut u8, tiles: &Tiles, checkpoint: bool) {
    ui.label(label);
    let min = (tiles.kind != TilesKind::Switch) as u8;
    ui.horizontal(|ui| {
        ui.scope(|ui| {
            let color = match used(tiles, checkpoint)[*value as usize] {
                true => USED,
                false => FREE,
            };
            let widgets = &mut ui.visuals_mut().widgets;
            for look in [&mut widgets.inactive, &mut widgets.hovered] {
                (look.bg_fill, look.weak_bg_fill) = (color, color);
            }
            let response = ui.add(DragValue::new(value).range(min..=255));
            if response.hovered() {
                set_tooltip(ui.ctx(), "Green numbers are not used yet.");
            }
        });
        let button = ui.button("F");
        if button.hovered() {
            set_tooltip(ui.ctx(), "[{free_numbers}] Find the next free number.");
        }
        if button.clicked() {
            *value = next_free(tiles, checkpoint).unwrap_or(*value);
        }
    });
    ui.end_row();
}

impl Editor {
    pub fn edit_numbers(&mut self, ui: &mut Ui, kind: TilesKind) {
        let mut n = self.numbers;
        let map = self.doc.session.map();
        let Some(tiles) = map.physics_layer(kind).and_then(Layer::tiles).cloned() else {
            return;
        };
        Grid::new("numbers").num_columns(2).show(ui, |ui| {
            let row = |ui: &mut Ui, label: &str, value: &mut u8, min| {
                ui.label(label);
                ui.add(DragValue::new(value).range(min..=255));
                ui.end_row();
            };
            match kind {
                TilesKind::Tele => {
                    number(ui, "Number", &mut n.tele, &tiles, false);
                    number(ui, "Checkpoint", &mut n.tele_checkpoint, &tiles, true);
                }
                TilesKind::Switch => {
                    number(ui, "Number", &mut n.switch, &tiles, false);
                    row(ui, "Delay", &mut n.switch_delay, 0);
                }
                TilesKind::Speedup => {
                    row(ui, "Force", &mut n.force, 1);
                    row(ui, "Max speed", &mut n.max_speed, 0);
                    ui.label("Angle");
                    ui.add(DragValue::new(&mut n.angle).range(0..=359).suffix("°"));
                    ui.end_row();
                }
                _ => number(ui, "Zone", &mut n.tune, &tiles, false),
            }
            if kind != TilesKind::Speedup {
                ui.label("View");
                ui.horizontal(|ui| {
                    let value = DragValue::new(&mut self.search.number).range(1..=255);
                    if ui.add(value).changed() {
                        self.search.last = None;
                        self.view_next(&tiles);
                    }
                    let button = ui.button("N");
                    if button.hovered() {
                        set_tooltip(ui.ctx(), "Show the next tile with this number.");
                    }
                    if button.clicked() {
                        self.view_next(&tiles);
                    }
                });
                ui.end_row();
            }
        });
        if n != self.numbers {
            self.numbers = n;
            self.brush.iter_mut().for_each(|b| b.apply_numbers(&n));
        }
    }

    /// Moves the view to the next tile with the number that is looked for.
    fn view_next(&mut self, tiles: &Tiles) {
        // The layer may be another one than last time.
        let inside = |p: &[i32; 2]| tiles.get(p[0], p[1]).is_some();
        let last = self.search.last.filter(inside);
        self.search.last = find(tiles, self.search.number, last);
        match self.search.last {
            Some(at) => self.doc.camera.position = at.map(|v| (v as f32 + 0.5) * TILE),
            None => self.notify(format!("The number {} is not used", self.search.number)),
        }
    }

    pub fn has_numbered_brush(&self) -> bool {
        let numbered = [TilesKind::Tele, TilesKind::Switch, TilesKind::Tune];
        let mut brushes = self.brush.iter();
        brushes.any(|b| numbered.contains(&b.tiles.kind))
    }

    /// Gives the tiles of the brush, and those picked from now on, numbers nobody uses.
    pub fn use_free_numbers(&mut self) {
        let mut kinds: Vec<TilesKind> = self.brush.iter().map(|b| b.tiles.kind).collect();
        let selected = self.selected_layer().and_then(Layer::tiles);
        kinds.extend(selected.map(|t| t.kind));
        kinds.dedup();
        let mut full = false;
        for kind in kinds {
            let layer = self.doc.session.map().physics_layer(kind);
            let Some(tiles) = layer.and_then(Layer::tiles) else {
                continue;
            };
            let n = &mut self.numbers;
            let mut free = |value: &mut u8, checkpoint| match next_free(tiles, checkpoint) {
                Some(next) => *value = next,
                None => full = true,
            };
            match kind {
                TilesKind::Tele => {
                    free(&mut n.tele, false);
                    free(&mut n.tele_checkpoint, true);
                }
                TilesKind::Switch => free(&mut n.switch, false),
                TilesKind::Tune => free(&mut n.tune, false),
                _ => {}
            }
        }
        let numbers = self.numbers;
        self.brush.iter_mut().for_each(|b| b.renumber(&numbers));
        if full {
            self.notify("All numbers are already used".into());
        }
    }
}
