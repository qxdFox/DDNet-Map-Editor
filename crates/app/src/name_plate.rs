//! What is above a tee: its name and the keys that are pressed. This follows `nameplates.cpp`.
//! Unlike in DDNet, the keys of others are also shown while they are frozen.

use crate::camera::screen_size;
use crate::canvas::Transform;
use crate::tee::Pictures;
use client::Client;
use eframe::egui::*;
use std::f32::consts::{FRAC_PI_2, PI};

const PADDING: f32 = 5.0;
/// Names stay readable from far away, in points.
const SMALLEST: f32 = 8.0;

/// Whether somebody goes left, jumps and goes right
pub type Keys = [bool; 3];

pub fn keys(direction: i32, jumps: bool) -> Keys {
    [direction < 0, jumps, direction > 0]
}

/// The settings for all name plates
pub struct Plates {
    /// As in `cl_show_direction`: of nobody, others, everyone or only oneself
    directions: i64,
    size: f32,
    shows_names: bool,
    font: f32,
    offset: f32,
}

impl Plates {
    pub fn new(client: &Client) -> Self {
        let number = |name| client.variables.number(name) as f32;
        let size = |name| 18.0 + 20.0 * number(name) / 100.0;
        Self {
            directions: client.variables.number("cl_show_direction"),
            size: size("cl_direction_size"),
            shows_names: client.variables.is_on("cl_nameplates"),
            font: size("cl_nameplates_size"),
            offset: number("cl_nameplates_offset"),
        }
    }

    /// The dummy that is not played counts as somebody else.
    fn shows_keys(&self, is_own: bool) -> bool {
        match self.directions {
            1 => !is_own,
            2 => true,
            3 => is_own,
            _ => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        painter: &Painter,
        t: &Transform,
        pictures: &Pictures,
        tee: Vec2,
        name: Option<(&str, Color32)>,
        keys: Keys,
        is_own: bool,
    ) {
        let mut bottom = tee.y - self.offset;
        if self.shows_keys(is_own) {
            let size = self.size;
            let y = bottom - size * 0.75;
            for (i, angle) in [PI, -FRAC_PI_2, 0.0].into_iter().enumerate() {
                if keys[i] {
                    let x = tee.x + (i as f32 - 1.0) * (size + PADDING);
                    pictures.draw_arrow(painter, t, vec2(x, y), size, angle);
                }
            }
            bottom -= size * 1.5;
        }
        let Some((name, color)) = name.filter(|_| self.shows_names) else {
            return;
        };
        // DDNet makes the letters for the normal zoom. They are scaled at any other.
        let ctx = painter.ctx();
        let window = t.window.size();
        let pixels = window.y * ctx.pixels_per_point() / screen_size(window.x / window.y)[1];
        let size = (self.font * pixels).floor().max(1.0);
        let picture = pictures.names.get(ctx, name, size as u32);
        let height = (size / pixels / t.scale()).max(SMALLEST);
        let middle = (height + PADDING / t.scale()) / 2.0;
        let at = t.screen([tee.x, bottom]) - vec2(0.0, middle);
        picture.draw(painter, at, height / size, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_shown_for_those_that_were_chosen() {
        let mut client = Client::new(Box::new(|_| None));
        let mut shown = |value: i32| {
            client.run(&format!("cl_show_direction {value}"));
            let plates = Plates::new(&client);
            [true, false].map(|is_own| plates.shows_keys(is_own))
        };
        assert_eq!(shown(0), [false, false]);
        assert_eq!(shown(1), [false, true]);
        assert_eq!(shown(2), [true, true]);
        assert_eq!(shown(3), [true, false]);
    }
}
