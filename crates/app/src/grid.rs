//! The grid on the map, which everything that is dragged snaps to. This follows `map_grid.cpp`.

use crate::app::Editor;
use crate::canvas::Transform;
use crate::widgets::snap;
use eframe::egui::{Color32, Mesh, Painter};

/// How it is set for a map
#[derive(Clone, Copy)]
pub struct Grid {
    pub is_on: bool,
    /// Every how many lines there is one to snap to
    pub factor: i32,
}

impl Default for Grid {
    fn default() -> Self {
        Self {
            is_on: false,
            factor: 1,
        }
    }
}

/// Up to which zoom in percent the lines have a distance
const DISTANCES: [(f32, f32); 7] = [
    (10.0, 4.0),
    (50.0, 8.0),
    (100.0, 16.0),
    (250.0, 32.0),
    (450.0, 64.0),
    (850.0, 128.0),
    (1550.0, 256.0),
];

/// The distance between two lines, where a tile has a size of 32
fn distance(zoom: f32) -> f32 {
    let percent = zoom * 100.0;
    if let Some((_, distance)) = DISTANCES.into_iter().find(|(most, _)| percent <= *most) {
        return distance;
    }
    let (mut most, mut distance) = (3100.0, 512.0);
    // DDNet cannot zoom out that far.
    while percent > most {
        (most, distance) = (most * 2.0, distance * 2.0);
    }
    distance
}

impl Editor {
    /// The distance between two lines, and between two of those to snap to
    pub fn grid_distances(&self) -> [f32; 2] {
        let distance = distance(self.doc.camera.zoom);
        [distance, distance * self.doc.grid.factor as f32]
    }

    /// The next crossing of the grid, or the same position if the grid is off or ignored
    pub fn on_grid(&self, at: [f32; 2], is_ignored: bool) -> [f32; 2] {
        if !self.doc.grid.is_on || is_ignored {
            return at;
        }
        let [_, spacing] = self.grid_distances();
        at.map(|v| (v / spacing).round() * spacing)
    }

    pub fn draw_grid(&self, painter: &Painter, t: &Transform) {
        if !self.doc.grid.is_on {
            return;
        }
        let [distance, _] = self.grid_distances();
        let area = painter.clip_rect();
        let [from, to] = [area.min, area.max].map(|p| t.world(p).map(|v| v / distance));
        let scale = painter.pixels_per_point();
        let fine = Color32::from_rgba_unmultiplied(255, 255, 255, 38);
        let main = Color32::from_rgba_unmultiplied(255, 77, 77, 77);
        // Whole pixels, so that all lines are equally strong
        let mut lines = Mesh::default();
        // Those to snap to are above the others.
        for (is_main, color) in [(false, fine), (true, main)] {
            for axis in 0..2 {
                for i in from[axis].floor() as i32..=to[axis].ceil() as i32 {
                    if (i % self.doc.grid.factor == 0) != is_main {
                        continue;
                    }
                    let at = snap(scale, t.screen([i as f32 * distance; 2]));
                    let mut line = area;
                    line.min[axis] = at[axis];
                    line.max[axis] = at[axis] + 1.0 / scale;
                    lines.add_colored_rect(line, color);
                }
            }
        }
        painter.add(lines);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_get_closer_when_zooming_in() {
        let zooms = [0.1, 0.11, 0.5, 1.0, 1.1, 2.0, 2.5, 4.5, 8.5, 15.5, 20.0];
        let expected = [
            4.0, 8.0, 8.0, 16.0, 32.0, 32.0, 32.0, 64.0, 128.0, 256.0, 512.0,
        ];
        assert_eq!(zooms.map(distance), expected);
        assert_eq!([31.0, 32.0, 100.0].map(distance), [512.0, 1024.0, 2048.0]);
    }
}
