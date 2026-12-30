//! Shows where the hook of a tee would go, like DDNet's `+showhookcoll`

use super::{Play, to_egui};
use crate::canvas::Transform;
use client::{Client, unpack};
use eframe::egui::*;
use physics::Outcome;

fn color(client: &Client, name: &str) -> [u8; 3] {
    unpack(client.variables.number(name) as u32)
}

impl Play {
    /// Whether a tee has a line, and whether that is only because it is always on
    fn hook_line_mode(&self, client: &Client, id: usize) -> Option<bool> {
        let own = self.own(id);
        let active = client.active();
        let is_active = own == Some(active);
        let setting = match is_active {
            true => client.variables.number("cl_show_hook_coll_own"),
            false => client.variables.number("cl_show_hook_coll_other"),
        };
        let copies = client.variables.is_on("cl_dummy_copy_moves");
        let pressed = match own {
            Some(_) if copies => client.shows_hook_line(active),
            Some(tee) => client.shows_hook_line(tee),
            None => false,
        };
        match setting {
            2 => Some(pressed),
            1 if pressed => Some(false),
            _ => None,
        }
    }

    pub(super) fn draw_hook_line(
        &self,
        painter: &Painter,
        t: &Transform,
        client: &Client,
        id: usize,
        positions: &[Option<physics::Vec2>],
    ) {
        let Some(inverted) = self.hook_line_mode(client, id) else {
            return;
        };
        let Some((core, look)) = self.shown_core(id).zip(self.look(client, id)) else {
            return;
        };
        let direction = physics::vec2(look.direction.x, look.direction.y);
        let Some(line) = self.game.hook_line(id, core, direction, positions) else {
            return;
        };
        let name = match line.outcome {
            Outcome::Nothing => "cl_hook_coll_color_no_coll",
            Outcome::Ground => "cl_hook_coll_color_hookable_coll",
            Outcome::Tee | Outcome::Unknown => "cl_hook_coll_color_tee_coll",
        };
        let mut rgb = color(client, name);
        // Always shown lines change when the key is pressed, like those that are not certain.
        if inverted != (line.outcome == Outcome::Unknown) {
            rgb = rgb.map(|c| 255 - c);
        }
        let is_active = self.own(id) == Some(client.active());
        let size = client.variables.number(match is_active {
            true => "cl_hook_coll_size",
            false => "cl_hook_coll_size_other",
        });
        let width = match size {
            0 => 1.0 / painter.ctx().pixels_per_point(),
            // The width does not change when zooming.
            size => {
                let units = 1.0 + (size - 1) as f32 * 0.5;
                units / (t.scale() / self.zoom)
            }
        };
        let alpha = client.variables.number("cl_hook_coll_alpha") as f32 / 100.0;
        let draw = |[from, to]: [physics::Vec2; 2], [r, g, b]: [u8; 3], alpha: f32| {
            let alpha = (alpha * 255.0).round() as u8;
            let color = Color32::from_rgba_unmultiplied(r, g, b, alpha);
            let points = [from, to].map(|p| t.screen(to_egui(p).into()));
            painter.line_segment(points, Stroke::new(width, color));
        };
        for part in line.lines {
            draw(part, rgb, alpha);
        }
        if let Some(tip) = line.tip {
            let name = "cl_hook_coll_tip_color";
            let strength = (client.variables.number(name) >> 24) as f32 / 255.0;
            draw(tip, color(client, name), alpha * strength);
        }
    }
}
