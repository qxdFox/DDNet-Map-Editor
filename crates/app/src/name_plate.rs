//! What is above a tee: its name and the keys that are pressed. This follows `nameplates.cpp`.

use crate::canvas::Transform;
use crate::tee::Pictures;
use client::Client;
use eframe::egui::*;
use std::f32::consts::{FRAC_PI_2, PI};

const FONT: f32 = 18.0;
const PADDING: f32 = 5.0;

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
    offset: f32,
}

impl Plates {
    pub fn new(client: &Client) -> Self {
        let number = |name| client.variables.number(name) as f32;
        Self {
            directions: client.variables.number("cl_show_direction"),
            size: 18.0 + 20.0 * number("cl_direction_size") / 100.0,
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
        if let Some((name, color)) = name {
            // It stays readable from far away and must not cover the arrows then.
            let size = (FONT / t.scale()).clamp(8.0, 40.0);
            let height = size + PADDING / t.scale();
            let at = t.screen([tee.x, bottom]) - vec2(0.0, height / 2.0);
            draw_name(painter, at, size, name, color);
        }
    }
}

fn draw_name(painter: &Painter, at: Pos2, size: f32, name: &str, color: Color32) {
    let font = FontId::proportional(size);
    let draw = |at, color| painter.text(at, Align2::CENTER_CENTER, name, font.clone(), color);
    for (x, y) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
        draw(at + vec2(x, y), Color32::from_black_alpha(100));
    }
    draw(at, color);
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
