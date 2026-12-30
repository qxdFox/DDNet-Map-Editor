//! Shows how big everything is for the physics, like TClient does it for tees: a green circle for
//! the tee itself, one for where hooks reach it, and a red cross in the middle. Entities look the
//! same with their own size.

use super::{Play, to_egui};
use crate::canvas::Transform;
use crate::items;
use eframe::egui::*;
use physics::{HOOK_RADIUS, HookState, Kind, PICKUP_REACH, SIZE};

const GREEN: Color32 = Color32::from_rgb(0, 255, 0);
const RED: Color32 = Color32::from_rgb(255, 0, 0);
/// The circle for the tee itself, as in TClient
const INNER: f32 = 16.0;
/// Smaller circles have no cross, as it would hide them.
const SMALL: f32 = 10.0;

fn cross_line() -> Stroke {
    Stroke::new(1.0, RED.gamma_multiply(0.8))
}

/// The circles have to be ordered by size, with the biggest at the end.
fn hitbox(painter: &Painter, t: &Transform, at: Vec2, circles: &[f32]) {
    let at = t.screen(at.into());
    let radius = circles.last().map_or(0.0, |r| r / t.scale());
    if !painter.clip_rect().expand(radius).contains(at) {
        return;
    }
    for circle in circles {
        painter.circle_filled(at, circle / t.scale(), GREEN.gamma_multiply(0.2));
    }
    let outline = Stroke::new((1.5 / t.scale()).max(1.0), GREEN.gamma_multiply(0.6));
    painter.circle_stroke(at, radius, outline);
    if radius * t.scale() >= SMALL {
        painter.hline(at.x - radius..=at.x + radius, at.y, cross_line());
        painter.vline(at.x, at.y - radius..=at.y + radius, cross_line());
    }
}

impl Play {
    /// Bullets and grenades can be shown ahead of the rest.
    pub(super) fn draw_hitboxes(
        &self,
        painter: &Painter,
        t: &Transform,
        bullets: &items::Canvas,
        grenades: &items::Canvas,
    ) {
        for pickup in &self.game.entities.pickups {
            hitbox(painter, t, to_egui(pickup.position), &[PICKUP_REACH]);
        }
        for (at, radius) in bullets.bullets(false).chain(grenades.bullets(true)) {
            hitbox(painter, t, at, &[radius]);
        }
        // These hit whatever their line or middle gets to.
        for laser in &bullets.game.entities.lasers {
            let at = to_egui(laser.position);
            match &laser.kind {
                Kind::Light(light) => {
                    let ends = [at, to_egui(light.to)].map(|v| t.screen(v.into()));
                    painter.line_segment(ends, cross_line());
                }
                Kind::Plasma(_) => hitbox(painter, t, at, &[1.0]),
                _ => {}
            }
        }
        for id in 0..self.game.world.cores.len() {
            let (Some(core), Some(at)) = (self.shown_core(id), self.position(id)) else {
                continue;
            };
            if self.game.core(id).is_none() {
                continue;
            }
            hitbox(painter, t, at, &[INNER, SIZE + HOOK_RADIUS]);
            let flies = core.hook_state == HookState::Flying;
            if let Some(hook) = self.hook(id).filter(|_| flies) {
                hitbox(painter, t, hook, &[HOOK_RADIUS]);
            }
        }
    }
}
