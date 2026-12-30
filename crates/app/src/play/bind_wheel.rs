//! The wheel of Entity Client to choose a command from. This follows its `wheel.cpp`.

use super::emotes::REACH;
use crate::mouse_cursor::MouseCursor;
use client::{Client, WheelBind};
use eframe::egui::*;
use std::f32::consts::{PI, TAU};

/// The height of the window is 600. From this distance on, the mouse chooses something.
const FROM: f32 = 110.0;
const NAMES: f32 = 140.0;
const RADIUS: f32 = 190.0;
const FONT: f32 = 12.0;
const CHOSEN_FONT: f32 = 18.0;
/// egui's sizes are those of a line, and DDNet's those of the letters.
pub const LETTERS: f32 = 1.164;

#[derive(Default)]
pub struct BindWheel {
    pub is_open: bool,
    /// Stays when it closes, unless the player wants something else
    pub mouse: Vec2,
    /// For how many seconds it opens already, and for how many each name was chosen
    opened: f32,
    chosen: Vec<f32>,
}

fn ease(time: f32) -> f32 {
    match time {
        ..0.5 => 2.0 * time * time,
        _ => 1.0 - (2.0 - 2.0 * time).powi(2) / 2.0,
    }
}

impl BindWheel {
    /// Returns whether it was open.
    pub fn close(&mut self) -> bool {
        std::mem::take(&mut self.is_open)
    }

    pub fn move_by(&mut self, delta: Vec2) {
        self.mouse += delta;
        let length = self.mouse.length();
        if length > REACH {
            self.mouse *= REACH / length;
        }
    }

    /// Which one of `count` the mouse chooses
    fn choice(&self, count: usize) -> Option<usize> {
        if count == 0 || self.mouse.length() <= FROM {
            return None;
        }
        let turn = (self.mouse.angle() + PI / count as f32).rem_euclid(TAU);
        Some((turn / TAU * count as f32) as usize % count)
    }

    pub fn hovered<'a>(&self, binds: &'a [WheelBind]) -> Option<&'a WheelBind> {
        binds.get(self.choice(binds.len())?)
    }

    /// The command that was chosen when the key goes up, which closes it
    pub fn choose(&mut self, client: &Client) -> Option<String> {
        if !self.close() {
            return None;
        }
        let command = self.hovered(&client.wheel).map(|b| b.command.clone());
        if client.variables.is_on("ec_reset_bindwheel_mouse") {
            self.mouse = Vec2::ZERO;
        }
        command
    }

    /// `seconds` is how long the last frame took.
    pub fn draw(
        &mut self,
        painter: &Painter,
        window: Rect,
        client: &Client,
        cursor: &MouseCursor,
        seconds: f32,
    ) {
        let binds = &client.wheel;
        let all = client.variables.number("ec_animate_wheel_time") as f32 / 1000.0;
        self.opened = match self.is_open {
            true => (self.opened + seconds).min(all),
            false => (self.opened - 3.0 * seconds).max(0.0),
        };
        if !self.is_open && self.opened == 0.0 {
            return self.chosen.clear();
        }
        let phase = if all == 0.0 {
            1.0
        } else {
            ease(self.opened / all)
        };
        let strength = phase * phase;
        let unit = window.height() / 600.0;
        let middle = window.center();
        let shade = Color32::from_black_alpha((77.0 * phase) as u8);
        painter.circle_filled(middle, RADIUS * phase * unit, shade);
        let white = Color32::WHITE.gamma_multiply(strength);
        let write = |at: Pos2, size: f32, text: &str| {
            let font = FontId::proportional((size * LETTERS * strength * unit).max(1.0));
            painter.text(at, Align2::CENTER_CENTER, text, font, white);
        };
        if binds.is_empty() {
            write(middle, 20.0, "Empty");
        }
        let choice = self.choice(binds.len());
        self.chosen.resize(binds.len(), 0.0);
        for (i, bind) in binds.iter().enumerate() {
            let is_chosen = choice == Some(i);
            let time = &mut self.chosen[i];
            let change = if is_chosen { seconds } else { -seconds };
            *time = (*time + change).clamp(0.0, all / 2.0);
            let grown = match all {
                0.0 => is_chosen as u8 as f32,
                _ => ease(*time / (all / 2.0)),
            };
            let size = FONT + grown * (CHOSEN_FONT - FONT);
            let name = if bind.name.is_empty() {
                "Empty"
            } else {
                &bind.name
            };
            let way = Vec2::angled(TAU * i as f32 / binds.len() as f32);
            write(middle + way * NAMES * strength * unit, size, name);
        }
        if self.is_open {
            cursor.draw_game(painter, middle + self.mouse * unit, 24.0 * unit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mouse_chooses_the_nearest_bind() {
        let choose = |x: f32, y: f32, count| {
            let mut wheel = BindWheel::default();
            wheel.move_by(vec2(x, y));
            wheel.choice(count)
        };
        assert_eq!(choose(100.0, 0.0, 4), None);
        assert_eq!(choose(500.0, -20.0, 4), Some(0));
        assert_eq!(choose(0.0, 150.0, 4), Some(1));
        assert_eq!(choose(0.0, -150.0, 4), Some(3));
        assert_eq!(choose(150.0, 0.0, 0), None);
    }
}
