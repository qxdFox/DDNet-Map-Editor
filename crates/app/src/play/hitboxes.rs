//! Shows how big everything is for the physics. A tee is hit by something when their circles touch,
//! and its box is what collides with the map.

use super::Play;
use crate::canvas::Transform;
use crate::items;
use eframe::egui::*;
use physics::{HOOK_RADIUS, HookState, Kind, PICKUP_REACH, SIZE};

const TEE: Color32 = Color32::from_rgb(90, 230, 120);
const ITEM: Color32 = Color32::from_rgb(255, 215, 70);
const DANGER: Color32 = Color32::from_rgb(255, 100, 90);

/// Mostly transparent, with an outline
fn circle(painter: &Painter, t: &Transform, at: Vec2, radius: f32, color: Color32) {
    let at = t.screen(at.into());
    let radius = radius / t.scale();
    let clip = painter.clip_rect().expand(radius);
    if clip.contains(at) {
        let line = Stroke::new((2.0 / t.scale()).max(1.0), color.gamma_multiply(0.8));
        painter.circle(at, radius, color.gamma_multiply(0.15), line);
    }
}

impl Play {
    /// `bullets` is what shows them, which can be ahead of the rest.
    pub(super) fn draw_hitboxes(
        &self,
        painter: &Painter,
        t: &Transform,
        bullets: &items::Canvas,
        grenades: &items::Canvas,
    ) {
        for pickup in &self.game.entities.pickups {
            circle(
                painter,
                t,
                super::to_egui(pickup.position),
                PICKUP_REACH,
                ITEM,
            );
        }
        for (at, radius) in bullets.bullets(false).chain(grenades.bullets(true)) {
            circle(painter, t, at, radius, DANGER);
        }
        // These hit whatever their line or middle gets to.
        let line = Stroke::new((2.0 / t.scale()).max(1.0), DANGER.gamma_multiply(0.8));
        for laser in &bullets.game.entities.lasers {
            let at = super::to_egui(laser.position);
            match &laser.kind {
                Kind::Light(light) => {
                    let ends = [at, super::to_egui(light.to)].map(|v| t.screen(v.into()));
                    painter.line_segment(ends, line);
                }
                Kind::Plasma(_) => circle(painter, t, at, 1.0, DANGER),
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
            circle(painter, t, at, SIZE, TEE);
            let corner = at - Vec2::splat(SIZE / 2.0);
            let line = Stroke::new((1.0 / t.scale()).max(1.0), TEE.gamma_multiply(0.8));
            let place = t.rect([corner.x, corner.y, SIZE, SIZE]);
            painter.rect_stroke(place, 0.0, line, StrokeKind::Inside);
            let flies = core.hook_state == HookState::Flying;
            if let Some(hook) = self.hook(id).filter(|_| flies) {
                circle(painter, t, hook, HOOK_RADIUS, TEE);
            }
        }
    }
}
