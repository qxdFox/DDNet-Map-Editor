//! Proof borders: how much of the map players see on their screens, in the game or behind the menu.

use crate::app::Editor;
use crate::camera::screen_size;
use crate::canvas::{TILE, Transform, outline};
use crate::widgets::set_tooltip;
use ddmap::*;
use eframe::egui::{Color32, Painter, Pos2, Response, Shape, Stroke, pos2};
use session::Change;

#[derive(Default, Clone, Copy, PartialEq)]
pub enum Mode {
    #[default]
    Off,
    Ingame,
    Menu,
}

#[derive(Default)]
pub struct State {
    pub mode: Mode,
    /// Where the camera of the menu is on each page. Empty until the mode is used.
    places: Vec<[f32; 2]>,
    /// The page whose borders are shown
    current: usize,
    /// Place at which the mouse button was pressed
    pressed: Option<usize>,
}

/// Radius of a tee's place in world units, and how far its center is above the camera's
const RADIUS: f32 = 20.0;
const RAISED: f32 = 3.0;
/// The menu is closer to the map than the game.
const MENU_ZOOM: f32 = 0.7;
/// Tiles of the game layer that move the camera of the menu, one per page
const FIRST_CHECKPOINT: u8 = 35;
const LAST_CHECKPOINT: u8 = 59;

/// Pages of the menu in DDNet's order, and where the camera is when the map does not say it
const PAGES: [(&str, [f32; 2]); 26] = [
    ("start", [500.0, 500.0]),
    ("demos", [900.0, 100.0]),
    ("news", [500.0, 750.0]),
    ("settings(language)", [500.0, 1200.0]),
    ("settings(general)", [500.0, 1000.0]),
    ("settings(player)", [600.0, 1000.0]),
    ("settings(tee)", [700.0, 1000.0]),
    ("settings(appearance)", [200.0, 1000.0]),
    ("settings(controls)", [800.0, 1000.0]),
    ("settings(graphics)", [900.0, 1000.0]),
    ("settings(sound)", [1000.0, 1000.0]),
    ("settings(ddnet)", [1200.0, 200.0]),
    ("settings(assets)", [500.0, 500.0]),
    ("settings(credits)", [1100.0, 1000.0]),
    ("reserved settings(1)", [0.0, 0.0]),
    ("browser(internet)", [1000.0, 1000.0]),
    ("browser(lan)", [1100.0, 1000.0]),
    ("favorites", [1250.0, 500.0]),
    ("custom(1)", [500.0, 650.0]),
    ("custom(2)", [575.0, 575.0]),
    ("custom(3)", [650.0, 500.0]),
    ("custom(4)", [725.0, 425.0]),
    ("custom(5)", [800.0, 350.0]),
    ("reserved(1)", [0.0, 0.0]),
    ("reserved(2)", [0.0, 0.0]),
    ("reserved(3)", [0.0, 0.0]),
];

fn menu_places(game: Option<&Tiles>) -> Vec<[f32; 2]> {
    let mut places: Vec<_> = PAGES.iter().map(|p| p.1).collect();
    let Some(tiles) = game else { return places };
    for (i, cell) in tiles.cells.iter().enumerate() {
        if (FIRST_CHECKPOINT..=LAST_CHECKPOINT).contains(&cell.index) {
            let tile = [i % tiles.width as usize, i / tiles.width as usize];
            places[(cell.index - FIRST_CHECKPOINT) as usize] =
                tile.map(|v| (v as f32 + 0.5) * TILE);
        }
    }
    places
}

fn describe(places: &[[f32; 2]], current: usize, at: usize) -> String {
    let same: Vec<usize> = (0..places.len())
        .filter(|i| places[*i] == places[at])
        .collect();
    let start = match same.contains(&current) {
        true => "Current proof position at",
        false => "Switch proof position to",
    };
    let names = same.iter().map(|i| match i {
        0..=24 => format!("{} #{}", PAGES[*i].0, i + 1),
        _ => PAGES[*i].0.to_owned(),
    });
    format!("{start} {}.", names.collect::<Vec<_>>().join(", "))
}

/// Outline of everything that screens between 1:1 and 16:9 show, on whole pixels.
fn screens(t: &Transform, center: [f32; 2], zoom: f32, pixels_per_point: f32) -> Vec<Pos2> {
    const STEPS: usize = 20;
    let corner = |step: usize, right: bool, bottom: bool| {
        let aspect = 1.0 + (16.0 / 9.0 - 1.0) * step as f32 / STEPS as f32;
        let size = screen_size(aspect).map(|s| s * zoom);
        let side = |after| if after { 0.5 } else { -0.5 };
        let at = t.screen([
            center[0] + size[0] * side(right),
            center[1] + size[1] * side(bottom),
        ]);
        // The middle of the outermost pixels inside of the screen, like `outline`.
        let middle =
            |v: f32, after| ((v * pixels_per_point).round() - side(after)) / pixels_per_point;
        pos2(middle(at.x, right), middle(at.y, bottom))
    };
    let mut points: Vec<Pos2> = Vec::with_capacity(4 * (STEPS + 1));
    points.extend((0..=STEPS).map(|i| corner(i, true, false)));
    points.extend((0..=STEPS).rev().map(|i| corner(i, true, true)));
    points.extend((0..=STEPS).map(|i| corner(i, false, true)));
    points.extend((0..=STEPS).rev().map(|i| corner(i, false, false)));
    points.dedup();
    points
}

impl State {
    /// Where the camera is when the view is in focus
    pub fn focus(&self) -> [f32; 2] {
        match self.mode {
            Mode::Menu => self.places[self.current],
            _ => [0.0; 2],
        }
    }

    /// A menu page's place around the camera, which is always at the current one
    fn place(&self, camera: [f32; 2], page: usize) -> [f32; 2] {
        let [from, to] = [self.places[self.current], self.places[page]];
        [
            camera[0] + to[0] - from[0],
            camera[1] + to[1] - from[1] - RAISED,
        ]
    }
}

impl Editor {
    pub fn set_proof_mode(&mut self, mode: Mode) {
        self.doc.proof.mode = mode;
        if mode == Mode::Menu {
            self.find_menu_places();
        }
    }

    fn find_menu_places(&mut self) {
        let game = self.doc.session.map().physics_layer(TilesKind::Game);
        self.doc.proof.places = menu_places(game.and_then(Layer::tiles));
    }

    /// Follows checkpoint tiles that are placed or removed.
    pub fn update_proof(&mut self, changes: &[Change]) {
        if self.doc.proof.mode != Mode::Menu {
            return;
        }
        let game = self.doc.session.map().physics_layer(TilesKind::Game);
        let game = game.map(|l| l.id);
        if changes.iter().any(|c| match c {
            Change::Cells { layer, .. } | Change::Layer(layer) => Some(*layer) == game,
            Change::Map => true,
        }) {
            self.find_menu_places();
        }
    }

    /// Switches to another page of the menu with a click. Returns whether the mouse is used for
    /// that, and so not for the layer.
    pub fn use_proof(&mut self, response: &Response, t: &Transform) -> bool {
        if self.doc.proof.mode != Mode::Menu || !self.canvas.is_idle() {
            return false;
        }
        let (command, pressed, down, mouse) = response.ctx.input(|i| {
            let p = &i.pointer;
            let (pressed, down) = (p.primary_pressed(), p.primary_down());
            (i.modifiers.command, pressed, down, p.latest_pos())
        });
        let hovered = mouse.filter(|_| crate::widgets::is_free(response) && !command);
        let hovered = hovered.and_then(|mouse| {
            let [x, y] = t.world(mouse);
            (0..PAGES.len()).find(|i| {
                let place = self.doc.proof.place(self.doc.camera.position, *i);
                (place[0] - x).hypot(place[1] - y) <= RADIUS
            })
        });
        if let Some(page) = hovered {
            let text = describe(&self.doc.proof.places, self.doc.proof.current, page);
            set_tooltip(&response.ctx, &text);
            if pressed {
                self.doc.proof.pressed = Some(page);
            }
        }
        if !down {
            if let Some(page) = self
                .doc
                .proof
                .pressed
                .take()
                .filter(|p| hovered == Some(*p))
            {
                self.doc.proof.current = page;
                self.doc.camera.position = self.doc.proof.places[page];
                response.ctx.request_repaint();
            }
        }
        hovered.is_some() || self.doc.proof.pressed.is_some()
    }

    pub fn draw_proof(&self, painter: &Painter, t: &Transform) {
        let zoom = match self.doc.proof.mode {
            Mode::Off => return,
            Mode::Ingame => 1.0,
            Mode::Menu => MENU_ZOOM,
        };
        let center = self.doc.camera.position;
        let scale = painter.pixels_per_point();
        let points = screens(t, center, zoom, scale);
        if points.len() > 2 {
            painter.add(Shape::closed_line(
                points,
                Stroke::new(1.0 / scale, Color32::WHITE),
            ));
        }
        for (aspect, color) in [
            (4.0 / 3.0, Color32::from_rgb(255, 0, 0)),
            (16.0 / 10.0, Color32::from_rgb(0, 255, 0)),
        ] {
            let [w, h] = screen_size(aspect).map(|s| s * zoom);
            let rect = [center[0] - w / 2.0, center[1] - h / 2.0, w, h];
            outline(painter, t.rect(rect), color);
        }
        let circle = |at, color| {
            painter.circle_filled(t.screen(at), RADIUS / t.scale(), color);
        };
        let tee = [center[0], center[1] - RAISED];
        circle(tee, Color32::from_rgba_unmultiplied(0, 0, 255, 77));
        if self.doc.proof.mode == Mode::Menu {
            let places = &self.doc.proof.places;
            for page in 0..places.len() {
                // Several pages can share a place.
                let drawn = places[..page].contains(&places[page]);
                if !drawn && places[page] != places[self.doc.proof.current] {
                    let color = Color32::from_rgba_unmultiplied(0, 255, 0, 77);
                    circle(self.doc.proof.place(center, page), color);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Rect, vec2};

    #[test]
    fn checkpoints_move_the_places_of_the_menu() {
        let mut tiles = Tiles::new(TilesKind::Game, 50, 50);
        let set = |tiles: &mut Tiles, x: usize, y: usize, index| {
            std::sync::Arc::make_mut(&mut tiles.cells)[y * 50 + x].index = index;
        };
        set(&mut tiles, 3, 2, 35);
        set(&mut tiles, 49, 7, 59);
        set(&mut tiles, 1, 1, 34);
        set(&mut tiles, 2, 1, 60);
        let places = menu_places(Some(&tiles));
        assert_eq!(places[0], [112.0, 80.0]);
        assert_eq!(places[24], [1584.0, 240.0]);
        for i in (1..24).chain([25]) {
            assert_eq!(places[i], PAGES[i].1);
        }
    }

    #[test]
    fn pages_at_the_same_place_are_listed_together() {
        let places = menu_places(None);
        assert_eq!(
            describe(&places, 12, 0),
            "Current proof position at start #1, settings(assets) #13."
        );
        assert_eq!(
            describe(&places, 0, 1),
            "Switch proof position to demos #2."
        );
    }

    #[test]
    fn borders_are_symmetric_and_on_whole_pixels() {
        for [w, h] in [[1000.0, 563.0], [1366.0, 768.0], [2560.0, 1440.0f32]] {
            let scale = h / 600.0;
            let window = Rect::from_min_size(Pos2::ZERO, vec2(w, h) / scale);
            for zoom in [0.3, 2.0, 5000.0] {
                let size = screen_size(w / h).map(|s| s * zoom);
                let view = [-size[0] / 2.0, -size[1] / 2.0, size[0], size[1]];
                let points = screens(&Transform { view, window }, [0.0; 2], 1.0, scale);
                for p in &points {
                    for v in [p.x * scale, p.y * scale] {
                        assert!((v.fract().abs() - 0.5).abs() < 0.01, "{v}");
                    }
                }
                assert!(points.windows(2).all(|p| p[0] != p[1]));
            }
        }
    }
}
