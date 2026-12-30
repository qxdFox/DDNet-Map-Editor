//! What DDNet shows about the own tee at the edges of the window: its jumps, weapons and what is
//! different about it, and where it is. This follows `hud.cpp`, with the checkpoint and the places
//! of the parts from Entity Client.

use super::Play;
use super::bind_wheel::LETTERS;
use super::early::State;
use crate::freeze_bar::bar;
use crate::tee::{Sheet, WEAPONS, fit};
use client::{Client, HudPlace};
use eframe::egui::emath::GuiRounding;
use eframe::egui::*;
use physics::{Core, SIZE, TICKS_PER_SECOND, Weapon};
use std::f32::consts::PI;

/// The height of the window in the units of the HUD
const HEIGHT: f32 = 300.0;
const ICON: f32 = 12.0;
const LINE: f32 = 8.0;
const FONT: f32 = 6.0;
/// The width of the box with the position, and of the one for the dummy
const INFO: f32 = 62.0;
const DUMMY: f32 = 16.0;
/// How far the boxes are from the bottom
const BOTTOM: f32 = 281.0;
/// The size of the box that tells about the free view
const VIEW: [f32; 2] = [180.0, 15.0];
const FADED: Color32 = Color32::from_rgba_premultiplied(102, 102, 102, 102);

/// A part of hud.png
type Part = [u8; 4];

const fn part(x: u8, y: u8) -> Part {
    [x, y, 2, 2]
}

/// Draws with the units of the HUD.
struct Canvas<'a> {
    play: &'a Play,
    painter: &'a Painter,
    /// Where 0 is on the screen, and how big 1 is
    zero: Pos2,
    unit: f32,
    pixels: f32,
}

impl Canvas<'_> {
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.zero + vec2(x, y) * self.unit
    }

    fn icon(&self, part: Part, x: f32, y: f32, tint: Color32) {
        let rect = Rect::from_min_size(self.at(x, y), Vec2::splat(ICON * self.unit));
        let rect = rect.round_to_pixels(self.pixels);
        let pictures = &self.play.pictures;
        let sprite = (Sheet::Hud, part);
        pictures.draw_flat(self.painter, sprite, rect.center(), rect.size(), 0.0, tint);
    }

    fn row(&self, parts: &[(bool, Part)], y: f32) -> bool {
        let shown = parts.iter().filter(|p| p.0);
        let mut x = 5.0;
        for (_, part) in shown {
            self.icon(*part, x, y, Color32::WHITE);
            x += ICON;
        }
        x > 5.0
    }

    fn text(&self, align: Align2, x: f32, y: f32, text: &str, color: Color32) {
        let font = FontId::proportional(FONT * LETTERS * self.unit);
        let at = self.at(x, y + FONT / 2.0).round_to_pixels(self.pixels);
        self.painter.text(at, align, text, font, color);
    }

    /// A box at the right edge, which can also be at the bottom of the window
    fn shade(&self, y: f32, width: f32, height: f32) {
        let rect = Rect::from_min_size(self.at(-width, y), vec2(width, height) * self.unit);
        let rounding = (5.0 * self.unit) as u8;
        let is_lowest = y + height >= HEIGHT;
        let rounding = CornerRadius {
            nw: rounding,
            sw: if is_lowest { 0 } else { rounding },
            ..CornerRadius::ZERO
        };
        let color = Color32::from_black_alpha(102);
        let rect = rect.round_to_pixels(self.pixels);
        self.painter.rect_filled(rect, rounding, color);
    }
}

/// How many jumps are left and how many there are, as DDNet's client counts them
fn jumps(core: &Core, is_endless: bool, on_ground: bool) -> [usize; 2] {
    let all = core.jumps.abs();
    let is_used = core.jumped & 2 != 0;
    let mut used = match core.jumps {
        2.. => core.jumped_total + !on_ground as i32,
        // Each jump is the last one.
        1 => is_used as i32 * 2,
        // Only one from the ground
        -1 => !on_ground as i32,
        _ => core.jumped_total,
    };
    if is_endless && used >= all {
        used = all - 1;
    }
    let mut left = all - used;
    if !is_used && left <= 0 {
        left = 1;
    }
    let shown = all.clamp(0, 10);
    [left.clamp(0, shown), shown].map(|v| v as usize)
}

/// Tiles in a second, where slow speeds count as nothing
fn speed(core: &Core) -> [f32; 2] {
    let [x, y] = [core.velocity.x, core.velocity.y];
    let per_second = TICKS_PER_SECOND as f32;
    let ramp = core
        .tuning
        .velocity_ramp(core.velocity.length() * per_second);
    let still = [x.abs() <= 1.0 / 256.0, y.abs() <= 0.5];
    let speed = [x * ramp, y].map(|v| v * per_second / 32.0);
    [0, 1].map(|i| if still[i] { 0.0 } else { speed[i] })
}

/// From 0 to 360, clockwise from the right
fn degrees(aim: Vec2) -> f32 {
    aim.angle().to_degrees().rem_euclid(360.0)
}

impl Play {
    pub(super) fn draw_hud(
        &self,
        painter: &Painter,
        window: Rect,
        client: &Client,
        names: &[(usize, String)],
    ) {
        let is_on = |name: &str| client.variables.is_on(name);
        if !is_on("cl_showhud") {
            return;
        }
        let unit = painter.ctx().screen_rect().height() / HEIGHT;
        let pixels = painter.ctx().pixels_per_point();
        // The place stays when the size changes.
        let canvas = |place: HudPlace, zero: Pos2, pivot: Vec2| Canvas {
            play: self,
            painter,
            zero: zero + (pivot * (1.0 - place.scale) + Vec2::from(place.offset)) * unit,
            unit: unit * place.scale,
            pixels,
        };
        let id = self.shown_tee(client);
        let tee = id.and_then(|id| self.state(id).zip(self.shown_core(id)));
        if let Some((state, core)) = tee.filter(|_| is_on("cl_showhud_ddrace")) {
            let place = client.hud("player_state");
            let canvas = canvas(place, window.min, vec2(5.0, 8.5));
            self.draw_state(&canvas, &state, core, is_on("cl_showhud_jumps_indicator"));
        }

        let corner = pos2(window.right(), window.bottom() - HEIGHT * unit);
        let place = client.hud("movement_info");
        let mut right = canvas(place, corner, vec2(0.0, BOTTOM));
        if self.is_free && is_on("cl_showhud_spectator") {
            let place = client.hud("spectator_hud");
            let label = canvas(place, corner, vec2(0.0, HEIGHT));
            self.draw_view(&label, names);
            let bottom = label.at(0.0, HEIGHT - VIEW[1]).y - 2.0 * unit;
            right.zero.y += (bottom - right.at(0.0, BOTTOM).y).min(0.0);
        }
        let height = self.draw_position(&right, client);
        if self.has_dummy && is_on("cl_showhud_dummy_actions") {
            let place = client.hud("dummy_actions");
            let mut dummy = canvas(place, corner, vec2(0.0, BOTTOM));
            if height > 0.0 {
                // It is above the box with the position.
                let gap = 2.0 * unit;
                let bottom = right.at(0.0, BOTTOM - height).y - gap;
                dummy.zero.y += (bottom - dummy.at(0.0, BOTTOM).y).min(0.0);
            }
            let top = BOTTOM - 29.0;
            dummy.shade(top, DUMMY, 29.0);
            let icons = [
                ("cl_dummy_hammer", part(6, 6), top + 2.0),
                ("cl_dummy_copy_moves", part(8, 6), top + 15.0),
            ];
            for (name, part, y) in icons {
                let tint = if is_on(name) { Color32::WHITE } else { FADED };
                dummy.icon(part, -DUMMY + 2.0, y, tint);
            }
        }
    }

    /// Whose state is shown: the own tee, or the one that is followed in the free view
    fn shown_tee(&self, client: &Client) -> Option<usize> {
        match self.is_free {
            true => self.follows,
            false => Some(self.ids[client.active()]),
        }
    }

    /// Tells that the camera is free, or whom it follows.
    fn draw_view(&self, canvas: &Canvas, names: &[(usize, String)]) {
        let [width, height] = VIEW;
        canvas.shade(HEIGHT - height, width, height);
        let text = match self.follows {
            None => "Free-View".to_owned(),
            Some(id) => {
                let name = names.iter().find(|n| n.0 == id).map(|n| n.1.as_str());
                let name = name.unwrap_or(match self.own(id) {
                    Some(1) => "the dummy",
                    _ => "your tee",
                });
                format!("Following {name}")
            }
        };
        let font = FontId::proportional(8.0 * LETTERS * canvas.unit);
        let at = canvas.at(6.0 - width, HEIGHT - height / 2.0);
        let at = at.round_to_pixels(canvas.pixels);
        let painter = canvas.painter;
        painter.text(at, Align2::LEFT_CENTER, text, font, Color32::WHITE);
    }

    /// The weapons, the jumps and everything that is different about the tee
    fn draw_state(&self, canvas: &Canvas, state: &State, core: &Core, shows_jumps: bool) {
        let tee = &state.tee;
        let weapons = &tee.weapons;
        // How wide each of them is, and how far the first one is moved
        let widths = [16.0, 12.0, 12.0, 12.0, 12.0, 12.0];
        let starts = [-3.0, -4.0, -1.0, -1.0, -2.0, -4.0];
        let (mut x, mut y) = (5.0 + ICON, 5.0 + ICON);
        let mut is_first = true;
        for (i, weapon) in Weapon::ALL.into_iter().enumerate() {
            if !weapons.got[i] {
                continue;
            }
            if std::mem::take(&mut is_first) {
                x += starts[i];
            }
            let tint = if weapons.active == weapon {
                Color32::WHITE
            } else {
                FADED
            };
            let look = &WEAPONS[i];
            let size = fit(look.part, look.size) * 0.25 * canvas.unit;
            let sprite = (Sheet::Game, look.part);
            let at = canvas.at(x, y);
            let pictures = &self.pictures;
            pictures.draw_flat(canvas.painter, sprite, at, size, -PI / 4.0, tint);
            x += widths[i];
        }
        let ninja = weapons.ninja_ticks(state.tick);
        if weapons.got[Weapon::Ninja as usize] && ninja > 0 {
            let progress = ninja as f32 / (15 * TICKS_PER_SECOND) as f32;
            // The bar has a length of 64 and is filled from the bottom.
            let at = |along: f32, across: f32| {
                canvas.at(x + across / 64.0 * 24.0, y + ICON - along / 64.0 * 24.0)
            };
            bar(
                canvas.painter,
                &self.pictures,
                3.0,
                progress,
                Color32::WHITE,
                at,
            );
        }

        y += ICON;
        if shows_jumps {
            let on_ground = self.game.collision.is_on_ground(core.position, SIZE);
            let [left, all] = jumps(core, tee.endless_jump, on_ground);
            for i in 0..all {
                let part = if i < left { part(0, 0) } else { part(2, 0) };
                canvas.icon(part, 5.0 + i as f32 * ICON, y, Color32::WHITE);
            }
            if all > 0 {
                y += ICON;
            }
        }
        let has = |weapon: Weapon| weapons.got[weapon as usize];
        let teleports = |weapon| weapons.teleports(weapon) && has(weapon);
        let harmless = |weapon| !weapons.hits(weapon) && has(weapon);
        let rows: [&[(bool, Part)]; 3] = [
            &[
                (tee.endless_jump, part(8, 0)),
                (tee.endless_hook, part(10, 0)),
                (weapons.jetpack, part(12, 0)),
                (teleports(Weapon::Gun), part(6, 4)),
                (teleports(Weapon::Grenade), part(4, 4)),
                (teleports(Weapon::Laser), part(8, 4)),
            ],
            &[
                (core.solo, part(4, 0)),
                (core.collision_disabled, part(6, 0)),
                (core.hook_hit_disabled, part(4, 2)),
                (harmless(Weapon::Hammer), part(6, 2)),
                (harmless(Weapon::Shotgun), part(8, 2)),
                (harmless(Weapon::Grenade), part(10, 2)),
                (harmless(Weapon::Laser), part(12, 2)),
            ],
            &[
                (tee.deep_frozen, part(10, 4)),
                (tee.live_frozen, part(12, 4)),
            ],
        ];
        for row in rows {
            if canvas.row(row, y) {
                y += ICON;
            }
        }
    }

    /// The position, speed, angle and checkpoint. Returns how high the box is.
    fn draw_position(&self, canvas: &Canvas, client: &Client) -> f32 {
        let is_on = |name: &str| client.variables.is_on(name);
        let id = self.shown_tee(client).unwrap_or(usize::MAX);
        let state = self.state(id);
        let at = self.position(id).unwrap_or(self.position);
        let white = Color32::WHITE;
        let tiles = |v: f32| format!("{:.2}", v / 32.0);
        let mut lines: Vec<(&str, String, Color32)> = vec![];
        if is_on("cl_showhud_player_position") {
            lines.push(("Position:", String::new(), white));
            lines.push(("X:", tiles(at.x), white));
            lines.push(("Y:", tiles(at.y), white));
        }
        if let Some((state, (_, before, core, _))) = state.zip(self.between(id)) {
            if is_on("cl_showhud_player_speed") {
                let old = [before.velocity.x, before.velocity.y];
                let new = [core.velocity.x, core.velocity.y];
                let color = |i: usize| match new[i].abs() - old[i].abs() {
                    _ if new[i].abs() < 2.0 / 256.0 => white,
                    change if change > 0.0 => Color32::from_rgb(0, 255, 0),
                    change if change < 0.0 => Color32::from_rgb(255, 128, 128),
                    _ => white,
                };
                let speed = speed(core).map(|v| format!("{v:.2}"));
                let [x, y] = speed;
                lines.push(("Speed:", String::new(), white));
                lines.push(("X:", x, color(0)));
                lines.push(("Y:", y, color(1)));
            }
            let mut add = |name, value: String| {
                if is_on("ec_showhud_player_compact") {
                    return lines.push((name, value, white));
                }
                lines.push((name, String::new(), white));
                lines.push(("", value, white));
            };
            if is_on("cl_showhud_player_angle") {
                let angle = degrees(self.aim(client, id));
                add("Angle:", format!("{angle:.2}"));
            }
            if is_on("ec_showhud_player_checkpoint") && self.game.collision.has_checkpoints() {
                add("Checkpoint:", state.tee.tele_checkpoint.to_string());
            }
        }
        if lines.is_empty() {
            return 0.0;
        }
        let height = lines.len() as f32 * LINE + 2.0;
        let top = BOTTOM - height;
        canvas.shade(top, INFO, height);
        for (i, (name, value, color)) in lines.iter().enumerate() {
            let y = top + 2.0 + i as f32 * LINE;
            canvas.text(Align2::LEFT_CENTER, 2.0 - INFO, y, name, white);
            canvas.text(Align2::RIGHT_CENTER, -2.0, y, value, *color);
        }
        height
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use physics::vec2 as point;

    #[test]
    fn jumps_are_counted_as_in_ddnet() {
        let mut core = Core::new(point(0.0, 0.0));
        assert_eq!(jumps(&core, false, true), [2, 2]);
        // Walking over an edge costs the first one.
        assert_eq!(jumps(&core, false, false), [1, 2]);
        (core.jumped, core.jumped_total) = (3, 1);
        assert_eq!(jumps(&core, false, false), [0, 2]);
        assert_eq!(jumps(&core, true, false), [1, 2]);
        (core.jumps, core.jumped, core.jumped_total) = (50, 0, 0);
        assert_eq!(jumps(&core, false, true), [10, 10]);
    }

    #[test]
    fn angles_go_clockwise_from_the_right() {
        assert_eq!(degrees(vec2(5.0, 0.0)), 0.0);
        assert_eq!(degrees(vec2(0.0, 5.0)), 90.0);
        assert_eq!(degrees(vec2(0.0, -5.0)), 270.0);
    }
}
