//! Thin bars at the edge of the map that show where the others are who are further away: their tee
//! while they test the map, and their cursor otherwise.

use crate::app::Editor;
use crate::canvas::Transform;
use crate::coop::peer_color;
use eframe::egui::emath::GuiRounding;
use eframe::egui::*;

const LENGTH: f32 = 36.0;
const WIDTH: f32 = 3.0;

/// The bar for something at this place, unless it is inside of the area
fn bar(area: Rect, at: Pos2) -> Option<Rect> {
    if area.contains(at) || !at.is_finite() || !area.is_positive() {
        return None;
    }
    // Where the way there from the middle leaves the area
    let way = at - area.center();
    let part = (way / (area.size() / 2.0)).abs();
    let edge = area.center() + way / part.max_elem();
    let is_side = part.x > part.y;
    let size = match is_side {
        true => vec2(WIDTH, LENGTH),
        false => vec2(LENGTH, WIDTH),
    };
    let size = size.min(area.size());
    let inside = Rect::from_min_max(area.min + size / 2.0, area.max - size / 2.0);
    Some(Rect::from_center_size(inside.clamp(edge), size))
}

impl Editor {
    /// `t` is that of the game group.
    pub fn draw_edge_marks(&self, painter: &Painter, area: Rect, t: &Transform) {
        let pixels = painter.pixels_per_point();
        for (id, peer) in self.other_peers() {
            let at = peer.cursor.map(|c| self.peer_place(&c, t));
            let Some(bar) = at.and_then(|at| bar(area, at)) else {
                continue;
            };
            let bar = bar.round_to_pixels(pixels);
            // It can be seen on any map.
            let around = bar.expand(1.0 / pixels);
            painter.rect_filled(around, 0.0, Color32::from_black_alpha(160));
            painter.rect_filled(bar, 0.0, peer_color(id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_point_to_what_is_outside() {
        let area = Rect::from_min_size(pos2(100.0, 50.0), vec2(400.0, 200.0));
        assert_eq!(bar(area, pos2(120.0, 60.0)), None);
        let right = bar(area, pos2(900.0, 150.0)).unwrap();
        assert_eq!((right.right(), right.center().y), (500.0, 150.0));
        assert!(right.height() > right.width());
        let below = bar(area, pos2(300.0, 9000.0)).unwrap();
        assert_eq!((below.bottom(), below.center().x), (250.0, 300.0));
        assert!(below.height() < below.width());
        // In a corner, all of it can still be seen.
        for at in [pos2(-900.0, -400.0), pos2(9000.0, 4500.0)] {
            assert!(area.contains_rect(bar(area, at).unwrap()));
        }
        assert_eq!(bar(area, pos2(f32::NAN, 0.0)), None);
    }
}
