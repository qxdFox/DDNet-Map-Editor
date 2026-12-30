//! What is above a tee: its name, the keys that are pressed and who has the strong hook. This follows
//! `nameplates.cpp`. The ping and the sign for tees that somebody plays are only here.
//! Unlike in DDNet, the keys of others are also shown while they are frozen.

use crate::camera::screen_size;
use crate::canvas::Transform;
use crate::play::TeeName;
use crate::tee::Pictures;
use crate::widgets::icon;
use client::Client;
use eframe::egui::*;
use std::cmp::Ordering;
use std::f32::consts::{FRAC_PI_2, PI};

const PADDING: f32 = 5.0;
/// Names stay readable from far away, in points.
const SMALLEST: f32 = 8.0;
/// How big the ping is next to the name
const PING: f32 = 0.7;

/// Whether somebody goes left, jumps and goes right
pub type Keys = [bool; 3];

pub fn keys(direction: i32, jumps: bool) -> Keys {
    [direction < 0, jumps, direction > 0]
}

/// How the hook of the player who is looked at does against that of a tee
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hook {
    Strong,
    Weak,
    Itself,
}

impl Hook {
    /// From the numbers of both, see [`physics::Game::hook_rank`]
    pub fn new(own: usize, other: usize) -> Self {
        match own.cmp(&other) {
            Ordering::Greater => Self::Strong,
            Ordering::Less => Self::Weak,
            Ordering::Equal => Self::Itself,
        }
    }

    fn color(self) -> Color32 {
        match self {
            Self::Strong => Color32::from_rgb(130, 232, 159),
            Self::Weak => Color32::from_rgb(224, 118, 118),
            Self::Itself => Color32::WHITE,
        }
    }
}

/// What there is to show above one tee
pub struct Plate<'a> {
    pub name: Option<&'a TeeName>,
    pub keys: Keys,
    /// Whether it is the tee that is played. The dummy that is not played counts as somebody else.
    pub is_own: bool,
    /// Whether somebody plays it right now
    pub is_controlled: bool,
    /// The number for the strong hook as well
    pub hook: Option<(Hook, usize)>,
}

/// The settings for all name plates
pub struct Plates {
    /// As in `cl_show_direction`: of nobody, others, everyone or only oneself
    directions: i64,
    size: f32,
    shows_names: bool,
    shows_controlled: bool,
    font: f32,
    offset: f32,
    /// As in `cl_nameplates_strong`: nothing, signs, or signs and numbers
    hooks: i64,
    hook_size: f32,
}

impl Plates {
    pub fn new(client: &Client) -> Self {
        let number = |name| client.variables.number(name) as f32;
        let size = |name| 18.0 + 20.0 * number(name) / 100.0;
        Self {
            directions: client.variables.number("cl_show_direction"),
            size: size("cl_direction_size"),
            shows_names: client.variables.is_on("cl_nameplates"),
            shows_controlled: client.variables.is_on("ed_show_controlled"),
            font: size("cl_nameplates_size"),
            offset: number("cl_nameplates_offset"),
            hooks: client.variables.number("cl_nameplates_strong"),
            hook_size: size("cl_nameplates_strong_size"),
        }
    }

    fn shows_keys(&self, is_own: bool) -> bool {
        match self.directions {
            1 => !is_own,
            2 => true,
            3 => is_own,
            _ => false,
        }
    }

    /// Whether there is a sign, and whether there is a number
    fn shows_hook(&self, hook: Hook) -> [bool; 2] {
        let has_number = self.hooks == 2;
        [
            has_number || self.hooks == 1 && hook != Hook::Itself,
            has_number,
        ]
    }

    /// Above what shows where somebody spectates
    pub fn draw_spectator(
        &self,
        painter: &Painter,
        t: &Transform,
        pictures: &Pictures,
        at: Vec2,
        name: Option<&TeeName>,
    ) {
        let mut painter = painter.clone();
        painter.multiply_opacity(0.4);
        let plate = Plate {
            name,
            keys: Default::default(),
            is_own: false,
            is_controlled: false,
            hook: None,
        };
        self.draw(&painter, t, pictures, at, plate);
    }

    pub fn draw(
        &self,
        painter: &Painter,
        t: &Transform,
        pictures: &Pictures,
        tee: Vec2,
        plate: Plate,
    ) {
        let mut bottom = tee.y - self.offset;
        if self.shows_keys(plate.is_own) {
            let size = self.size;
            let y = bottom - size * 0.75;
            for (i, angle) in [PI, -FRAC_PI_2, 0.0].into_iter().enumerate() {
                if plate.keys[i] {
                    let x = tee.x + (i as f32 - 1.0) * (size + PADDING);
                    pictures.draw_arrow(painter, t, vec2(x, y), size, angle);
                }
            }
            bottom -= size * 1.5;
        }
        // DDNet makes the letters for the normal zoom. They are scaled at any other.
        let ctx = painter.ctx();
        let window = t.window.size();
        let pixels = window.y * ctx.pixels_per_point() / screen_size(window.x / window.y)[1];
        // The picture of a text, how much it is scaled, and its height in points
        let text = |text: &str, font: f32| {
            let size = (font * pixels).floor().max(1.0);
            let height = (size / pixels / t.scale()).max(SMALLEST);
            let picture = pictures.names.get(ctx, text, size as u32);
            (picture, height / size, height)
        };
        let padding = PADDING / t.scale();
        let mut bottom = t.screen([tee.x, bottom]);
        let name = plate.name.filter(|_| self.shows_names);
        let is_marked = plate.is_controlled && self.shows_controlled;
        // The sign is in front of the name, or alone.
        let mark = |at: Pos2, half: f32, color: Color32| {
            let (picture, scale, small) = text(icon::GAMEPAD, self.font * PING);
            let left = match half {
                0.0 => 0.0,
                half => half + small / 2.0 + picture.width() * scale / 2.0,
            };
            picture.draw(painter, at - vec2(left, 0.0), scale, color);
        };
        if let Some(name) = name {
            let (picture, scale, height) = text(&name.name, self.font);
            let at = bottom - vec2(0.0, (height + padding) / 2.0);
            picture.draw(painter, at, scale, name.color);
            if is_marked {
                mark(at, picture.width() * scale / 2.0, name.color);
            }
            if let Some(ping) = name.ping {
                let half = picture.width() * scale / 2.0;
                let (picture, scale, small) = text(&format!("{ping} ms"), self.font * PING);
                let left = half + small / 2.0;
                // Both stand on the same line.
                let down = (height - small) * 0.3;
                let at = at + vec2(left + picture.width() * scale / 2.0, down);
                picture.draw(painter, at, scale, name.color.gamma_multiply(0.7));
            }
            bottom.y -= height + padding;
        } else if is_marked {
            let height = text("", self.font).2 + padding;
            mark(bottom - vec2(0.0, height / 2.0), 0.0, Color32::WHITE);
            bottom.y -= height;
        }
        let Some((hook, number)) = plate.hook else {
            return;
        };
        let [has_sign, has_number] = self.shows_hook(hook);
        if !has_sign {
            return;
        }
        let (picture, scale, height) = text(&number.to_string(), self.hook_size);
        let size = height + padding;
        let width = match has_number {
            true => picture.width() * scale + padding,
            false => 0.0,
        };
        let at = bottom - vec2(width / 2.0, size / 2.0);
        pictures.draw_hook_sign(painter, hook as u8, at, size, hook.color());
        if has_number {
            let at = at + vec2((size + width) / 2.0, 0.0);
            picture.draw(painter, at, scale, hook.color());
        }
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

    #[test]
    fn signs_tell_who_has_the_strong_hook() {
        assert_eq!(Hook::new(1, 0), Hook::Strong);
        assert_eq!(Hook::new(0, 1), Hook::Weak);
        assert_eq!(Hook::new(1, 1), Hook::Itself);
        let mut client = Client::new(Box::new(|_| None));
        let mut shown = |value: i32| {
            client.run(&format!("cl_nameplates_strong {value}"));
            let plates = Plates::new(&client);
            [Hook::Weak, Hook::Itself].map(|hook| plates.shows_hook(hook))
        };
        assert_eq!(shown(0), [[false; 2]; 2]);
        assert_eq!(shown(1), [[true, false], [false; 2]]);
        assert_eq!(shown(2), [[true; 2]; 2]);
    }
}
