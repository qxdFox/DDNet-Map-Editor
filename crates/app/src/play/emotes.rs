//! The wheel to choose an emote from, and the pictures above the tees

use super::Play;
use crate::canvas::Transform;
use crate::mouse_cursor::MouseCursor;
use crate::tee::{Pictures, Sheet};
use client::Client;
use eframe::egui::*;
use physics::{Eyes, TICKS_PER_SECOND};
use std::f32::consts::{PI, TAU};

const PICTURES: usize = 16;
/// How far the mouse goes from the middle, and from where on it chooses something
pub const REACH: f32 = 170.0;
const FROM_PICTURES: f32 = 110.0;
const FROM_EYES: f32 = 40.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choice {
    Picture(usize),
    Eyes(Eyes),
}

/// The place of the mouse in the wheel stays when it closes. The height of the window is 600.
#[derive(Default)]
pub struct Wheel {
    pub is_open: bool,
    pub mouse: Vec2,
}

impl Wheel {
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

    pub fn choice(&self, has_eyes: bool) -> Option<Choice> {
        let part = |count: usize| {
            let turn = (self.mouse.angle() + PI / count as f32).rem_euclid(TAU);
            (turn / TAU * count as f32) as usize % count
        };
        match self.mouse.length() {
            length if length > FROM_PICTURES => Some(Choice::Picture(part(PICTURES))),
            length if length > FROM_EYES && has_eyes => {
                Some(Choice::Eyes(Eyes::ALL[part(Eyes::ALL.len())]))
            }
            _ => None,
        }
    }

    pub fn draw(
        &self,
        painter: &Painter,
        window: Rect,
        pictures: &Pictures,
        cursor: &MouseCursor,
        has_eyes: bool,
    ) {
        let unit = window.height() / 600.0;
        let middle = window.center();
        let chosen = self.choice(has_eyes);
        let circle = |radius: f32, color| painter.circle_filled(middle, radius * unit, color);
        let shade = Color32::from_black_alpha(77);
        let at = |i: usize, count: usize, distance: f32| {
            middle + Vec2::angled(TAU * i as f32 / count as f32) * distance * unit
        };
        circle(190.0, shade);
        for i in 0..PICTURES {
            let is_chosen = chosen == Some(Choice::Picture(i));
            let size = if is_chosen { 80.0 } else { 50.0 };
            let size = Vec2::splat(size * unit);
            let place = at(i, PICTURES, 150.0);
            pictures.emoticon(painter, i as u8, place, size, 0.0, Color32::WHITE);
        }
        if has_eyes {
            circle(100.0, Color32::from_white_alpha(77));
            for (i, eyes) in Eyes::ALL.into_iter().enumerate() {
                let is_chosen = chosen == Some(Choice::Eyes(eyes));
                let size = if is_chosen { 64.0 } else { 48.0 };
                let place = at(i, Eyes::ALL.len(), 70.0);
                pictures.draw_portrait(painter, place, size * unit, eyes, vec2(-1.0, 0.0));
            }
            circle(30.0, shade);
        }
        cursor.draw_game(painter, middle + self.mouse * unit, 24.0 * unit);
    }
}

impl Play {
    /// The command for what is chosen in the wheel, which closes with it
    pub(super) fn choose_emote(&mut self, client: &Client) -> Option<String> {
        if !self.wheel.close() {
            return None;
        }
        let has_eyes = client.variables.is_on("cl_eye_wheel");
        Some(match self.wheel.choice(has_eyes)? {
            Choice::Picture(i) => format!("emoticon {i}"),
            Choice::Eyes(eyes) => {
                let seconds = client.variables.number("cl_eye_duration");
                format!("emote {} {seconds}", eyes.name())
            }
        })
    }

    pub(super) fn draw_emoticon(&self, painter: &Painter, t: &Transform, id: usize, at: Vec2) {
        let Some((picture, start)) = self.game.emotes(id).picture else {
            return;
        };
        let age = (self.game.tick - 1 - start) as f32 + self.progress();
        self.pictures.draw_emoticon(painter, t, picture, age, at);
    }
}

impl Pictures {
    /// The picture above a tee, `age` ticks after it was chosen
    pub fn draw_emoticon(&self, painter: &Painter, t: &Transform, picture: u8, age: f32, at: Vec2) {
        let second = TICKS_PER_SECOND as f32;
        let left = 2.0 * second - age;
        if age < 0.0 || left <= 0.0 {
            return;
        }
        let strength = (left / (second / 5.0)).min(1.0);
        let height = (age / (second / 10.0)).min(1.0);
        let wiggle = match age / (second / 5.0) {
            time @ ..1.0 => (TAU * time).sin(),
            _ => 0.0,
        };
        let place = at - vec2(0.0, 23.0 + 32.0 * height);
        let part = (Sheet::Emoticons, [picture % 4, picture / 4, 1, 1]);
        let tint = Color32::WHITE.gamma_multiply(strength);
        let size = vec2(64.0, 64.0 * height);
        self.draw(painter, t, part, place, size, PI / 6.0 * wiggle, tint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mouse_chooses_the_nearest_emote() {
        let choose = |x: f32, y: f32, has_eyes| {
            let mut wheel = Wheel::default();
            wheel.move_by(vec2(x, y));
            wheel.choice(has_eyes)
        };
        assert_eq!(choose(10.0, 0.0, true), None);
        assert_eq!(choose(500.0, -20.0, true), Some(Choice::Picture(0)));
        assert_eq!(choose(0.0, 150.0, true), Some(Choice::Picture(4)));
        assert_eq!(choose(70.0, -1.0, true), Some(Choice::Eyes(Eyes::Normal)));
        assert_eq!(choose(-70.0, 0.0, true), Some(Choice::Eyes(Eyes::Surprise)));
        assert_eq!(choose(-70.0, 0.0, false), None);
    }
    #[test]
    fn the_mouse_stays_when_the_wheel_closes() {
        let mut wheel = Wheel {
            is_open: true,
            ..Default::default()
        };
        wheel.move_by(vec2(0.0, 150.0));
        assert!(wheel.close());
        assert!(!wheel.close());
        assert_eq!(wheel.choice(true), Some(Choice::Picture(4)));
    }
}
