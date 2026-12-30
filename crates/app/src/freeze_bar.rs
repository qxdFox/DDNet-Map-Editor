//! The bar under a frozen tee that shows how long it stays frozen. This follows `freezebars.cpp`.

use crate::canvas::Transform;
use crate::tee::Pictures;
use client::Client;
use eframe::egui::*;
use physics::Freeze;

const WIDTH: f32 = 64.0;
const HEIGHT: f32 = 16.0;
/// Below the middle of the tee
const DISTANCE: f32 = 32.0;
/// hud.png has squares of 32 pixels in 16 columns.
const SQUARES: f32 = 16.0;
const PIXEL: f32 = 1.0 / 512.0;

pub struct FreezeBars {
    is_on: bool,
    /// How visible they are while the tee is inside of freeze
    inside: f32,
}

/// A part of the bar: from where to where it goes, and which columns of its square are there
struct Part {
    square: f32,
    x: [f32; 2],
    u: [f32; 2],
}

/// The bar is filled from the left to `middle`. The ends of both kinds are mirrored for the other
/// side, as there is only one of each.
fn parts(progress: f32) -> Vec<Part> {
    // Half of each end is only the border.
    let middle = HEIGHT / 2.0 + (WIDTH - HEIGHT) * progress.clamp(0.0, 1.0);
    let places = [0.0, HEIGHT, WIDTH - HEIGHT, WIDTH];
    let full = [(0.0, [0.0, 1.0]), (1.0, [0.0, 1.0]), (0.0, [1.0, 0.0])];
    let empty = [(3.0, [1.0, 0.0]), (2.0, [0.0, 1.0]), (3.0, [0.0, 1.0])];
    let mut parts = vec![];
    for (squares, from, to) in [(full, 0.0, middle), (empty, middle, WIDTH)] {
        for (i, (square, u)) in squares.into_iter().enumerate() {
            let [start, end] = [places[i], places[i + 1]];
            let x = [start.max(from), end.min(to)];
            if x[0] < x[1] {
                let at = |x: f32| u[0] + (u[1] - u[0]) * (x - start) / (end - start);
                let u = x.map(at);
                parts.push(Part { square, x, u });
            }
        }
    }
    parts
}

impl FreezeBars {
    pub fn new(client: &Client) -> Self {
        let inside = client.variables.number("cl_freezebars_alpha_inside_freeze");
        Self {
            is_on: client.variables.is_on("cl_show_freeze_bars"),
            inside: inside as f32 / 100.0,
        }
    }

    pub fn draw(
        &self,
        painter: &Painter,
        t: &Transform,
        pictures: &Pictures,
        tee: Vec2,
        freeze: Option<Freeze>,
    ) {
        let Some(freeze) = freeze.filter(|_| self.is_on) else {
            return;
        };
        let strength = if freeze.is_inside { self.inside } else { 1.0 };
        if strength == 0.0 || freeze.left == 0 {
            return;
        }
        let tint = Color32::WHITE.gamma_multiply(strength);
        let corner = tee + vec2(-WIDTH / 2.0, DISTANCE);
        let at = |x: f32, y: f32| t.screen([corner.x + x, corner.y + y]);
        let progress = freeze.left as f32 / u8::MAX as f32;
        bar(painter, pictures, 2.0, progress, tint, at);
    }
}

/// Draws the bar from a row of hud.png. `at` says where a point of it is on the screen.
pub fn bar(
    painter: &Painter,
    pictures: &Pictures,
    row: f32,
    progress: f32,
    tint: Color32,
    at: impl Fn(f32, f32) -> Pos2,
) {
    let mut mesh = Mesh::with_texture(pictures.hud.id());
    // The squares next to one must not shine through at its edges.
    let inside = |square: f32, v: f32| {
        let edge = PIXEL / 2.0;
        ((square + v) / SQUARES).clamp(square / SQUARES + edge, (square + 1.0) / SQUARES - edge)
    };
    for part in parts(progress) {
        let first = mesh.vertices.len() as u32;
        for (i, v) in [(0, 0.0), (1, 0.0), (0, 1.0), (1, 1.0)] {
            mesh.vertices.push(epaint::Vertex {
                pos: at(part.x[i], v * HEIGHT),
                uv: pos2(inside(part.square, part.u[i]), inside(row, v)),
                color: tint,
            });
        }
        mesh.add_triangle(first, first + 1, first + 2);
        mesh.add_triangle(first + 2, first + 1, first + 3);
    }
    painter.add(mesh);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_are_filled_from_the_left_without_gaps() {
        for progress in [0.0, 0.1, 0.5, 0.95, 1.0] {
            let parts = parts(progress);
            assert_eq!((parts[0].x[0], parts[parts.len() - 1].x[1]), (0.0, WIDTH));
            assert!(parts.windows(2).all(|p| p[0].x[1] == p[1].x[0]));
            let is_full = |p: &&Part| p.square < 2.0;
            let full: f32 = parts.iter().filter(is_full).map(|p| p.x[1] - p.x[0]).sum();
            assert!((full - (8.0 + 48.0 * progress)).abs() < 0.001);
        }
    }
}
