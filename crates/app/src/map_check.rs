//! The window that lists what is probably forgotten or wrong in the map, to go there with a click.

use crate::app::{Editor, Mode, Panel};
use crate::canvas::TILE;
use crate::images::is_standard;
use crate::widgets::{list_row, set_tooltip};
use eframe::egui::{Color32, ScrollArea, Window};
use session::check::{Finding, Place, Severity, check};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

const ROW: f32 = 15.0;
const PROBLEM: Color32 = Color32::from_rgb(255, 170, 90);

#[derive(Default)]
pub struct State {
    open: bool,
    /// The document and revision that was checked last, or is being checked
    checked: Option<(u64, u64)>,
    running: Option<Receiver<Vec<Finding>>>,
    found: Option<Vec<Finding>>,
}

impl Editor {
    pub fn show_map_check(&mut self) {
        self.map_check.open = true;
    }

    /// Checks the map again after changes. Big maps take a while, so it happens in the background.
    fn update_map_check(&mut self) {
        let state = &mut self.map_check;
        if let Some(running) = &state.running {
            match running.try_recv() {
                Ok(found) => state.found = Some(found),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {}
            }
            state.running = None;
        }
        let current = (self.doc.id, self.doc.session.revision());
        if state.checked == Some(current) {
            return;
        }
        if state
            .checked
            .is_none_or(|(document, _)| document != current.0)
        {
            state.found = None;
        }
        state.checked = Some(current);
        let (sender, receiver) = channel();
        state.running = Some(receiver);
        let (map, ctx) = (self.doc.session.map().clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = sender.send(check(&map, is_standard));
            ctx.request_repaint();
        });
    }

    pub fn map_check_window(&mut self) {
        if !self.map_check.open {
            return;
        }
        self.update_map_check();
        let (mut open, mut chosen) = (true, None);
        Window::new("Check map")
            .open(&mut open)
            .collapsible(false)
            .default_size([300.0, 200.0])
            .default_pos([340.0, 80.0])
            .show(&self.ctx, |ui| {
                let Some(found) = &self.map_check.found else {
                    ui.weak("Checking...");
                    return;
                };
                if found.is_empty() {
                    ui.weak("Nothing found.");
                }
                let area = ScrollArea::vertical().auto_shrink([false; 2]);
                area.show_rows(ui, ROW, found.len(), |ui, rows| {
                    for finding in &found[rows] {
                        let (color, tooltip) = match finding.severity {
                            Severity::Problem => (PROBLEM, "This is probably a mistake."),
                            Severity::Hint => (ui.visuals().text_color(), "This may be intended."),
                        };
                        let row = list_row(ui, ROW, false, &[(&finding.text, color)]);
                        if row.hovered() {
                            let go = match finding.place {
                                Place::Map => "",
                                _ => " Click to go there.",
                            };
                            set_tooltip(ui.ctx(), &format!("{tooltip}{go}"));
                        }
                        if row.clicked() {
                            chosen = Some(finding.place);
                        }
                    }
                });
            });
        if let Some(place) = chosen {
            self.go_to(place);
        }
        if !open {
            self.map_check = State::default();
        }
    }

    /// Selects what was found. It may have been removed since then.
    fn go_to(&mut self, place: Place) {
        let map = self.doc.session.map();
        match place {
            Place::Map => return,
            Place::Tile(id, _) | Place::Layer(id) if map.layer(id).is_some() => {
                self.mode = Mode::Layers;
                self.doc.select_layers(vec![id]);
                if let Place::Tile(_, at) = place {
                    // Only physics layers have these, and their group never moves.
                    self.doc.camera.shift = [0.0; 2];
                    self.doc.camera.position = at.map(|v| (v as f32 + 0.5) * TILE);
                }
            }
            Place::Image(id) if map.images.iter().any(|i| i.id == id) => {
                self.mode = Mode::Images;
                self.doc.images.select(id);
            }
            Place::Sound(id) if map.sounds.iter().any(|s| s.id == id) => {
                self.mode = Mode::Sounds;
                self.doc.sounds.select(id);
            }
            Place::Envelope(id) if map.envelopes.iter().any(|e| e.id == id) => {
                self.panel = Panel::Envelopes;
                self.doc.envelopes.selected = Some(id);
            }
            _ => return,
        }
        self.reveal_selected = true;
    }
}
