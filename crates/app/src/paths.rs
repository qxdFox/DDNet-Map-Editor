//! Shows on which way envelopes move the quads of the selected layer. The points of the envelopes
//! can be dragged on the map.

use crate::app::{Editor, Panel};
use crate::canvas::Transform;
use crate::quads::rotate;
use crate::render::{Renderer, paths};
use crate::widgets::{is_free, line_width, set_tooltip, snap};
use ddmap::*;
use eframe::egui::{Color32, Mesh, Painter, Pos2, Rect, Response, Shape, Stroke, Vec2};
use session::Op;

const REACH: f32 = 500.0;
const HANDLE: f32 = 5.0;
/// Size of the dots for the time, and how many there are at most
const DOT: f32 = 2.0;
const MAX_STEPS: i32 = 80;
/// Degrees for each point that the mouse moves
const ROTATION: f32 = 0.5;
const LINE: Color32 = Color32::from_rgb(0, 255, 255);

#[derive(Clone, Copy, PartialEq)]
struct Handle {
    quad: Id,
    envelope: Id,
    point: usize,
}

#[derive(Default)]
pub struct State {
    hot: Option<Handle>,
    /// What is dragged, and whether that rotates it
    drag: Option<(Handle, bool)>,
    uploaded: Vec<Vec<Quad>>,
}

impl State {
    pub fn is_idle(&self) -> bool {
        self.drag.is_none()
    }
}

/// How far a quad is moved at some points of the way, from the first to the last one
fn way(envelope: &Envelope) -> Vec<[f32; 2]> {
    let position = |p: &EnvPoint| [0, 1].map(|c| p.values[c] as f32 / 1024.0);
    let mut way: Vec<_> = envelope.points.first().map(position).into_iter().collect();
    for pair in envelope.points.windows(2) {
        let time = (pair[1].time - pair[0].time) as f64;
        let steps = match pair[0].curve {
            CURVE_BEZIER => (time / 100.0).round().clamp(50.0, 150.0) as usize,
            _ => 1,
        };
        for step in 1..steps {
            let at = pair[0].time as f64 + time * step as f64 / steps as f64;
            way.extend(envelope.eval(at).map(|v| [v[0], v[1]]));
        }
        way.push(position(&pair[1]));
    }
    way
}

/// Where a quad is after equal times. Close together is slow, and far apart is fast.
fn steps(envelope: &Envelope) -> Vec<[f32; 2]> {
    let end = crate::envelopes::end(envelope);
    let fits = |step: &i32| end / step <= MAX_STEPS;
    let step = [50, 100, 250, 500, 1000, 5000, 30_000]
        .into_iter()
        .find(fits);
    let step = step.unwrap_or(end / MAX_STEPS);
    let times = (0..end).step_by(step.max(1) as usize);
    let at = times.filter_map(|time| envelope.eval(time as f64));
    at.map(|v| [v[0], v[1]]).collect()
}

/// The quad as it is at a point of its envelope
pub fn moved(quad: &Quad, point: &EnvPoint, opacity: f32) -> Quad {
    let mut quad = *quad;
    let pivot = quad.points[4];
    let angle = (point.values[2] as f32 / 1024.0).to_radians();
    for corner in &mut quad.points {
        let turned = rotate(*corner, pivot, angle);
        *corner = [0, 1].map(|i| turned[i].saturating_add(point.values[i]));
    }
    for color in &mut quad.colors {
        color[3] = (color[3] as f32 * opacity) as i32;
    }
    (quad.pos_env, quad.color_env) = (None, None);
    quad
}

/// Where a point of an envelope puts the pivot of a quad
fn place(quad: &Quad, point: &EnvPoint) -> [f32; 2] {
    [0, 1].map(|i| (quad.points[4][i] as f32 + point.values[i] as f32) / 1024.0)
}

impl Editor {
    /// Quads that an envelope moves, either all of them or only those with this envelope. They are
    /// where they are seen in the selected layer.
    fn quads_on_paths(&self, only: Option<Id>) -> Vec<(Quad, &Envelope)> {
        let mut found = vec![];
        for (layer, quads) in self.quad_layers() {
            let offset = self.doc.layer_offset(layer.id);
            for (quad, envelope) in self.on_paths(quads, only) {
                let mut quad = *quad;
                for point in &mut quad.points {
                    let moved = |i: usize| point[i].saturating_add(offset[i].saturating_mul(1024));
                    *point = [0, 1].map(moved);
                }
                found.push((quad, envelope));
            }
        }
        found
    }

    fn on_paths<'a>(
        &'a self,
        quads: impl IntoIterator<Item = &'a Quad>,
        only: Option<Id>,
    ) -> Vec<(&'a Quad, &'a Envelope)> {
        let map = self.doc.session.map();
        let quads = quads.into_iter();
        let quads = quads.filter(|q| only.is_none() || q.pos_env == only);
        quads
            .filter_map(|q| Some((q, map.envelope(q.pos_env?)?)))
            .filter(|(_, e)| !e.points.is_empty())
            .collect()
    }

    /// Lets the mouse move the points. Returns whether it cannot do anything else meanwhile.
    pub fn use_paths(&mut self, response: &Response, t: &Transform) -> bool {
        let (pressed, down, modifiers, delta, mouse) = response.ctx.input(|i| {
            let p = &i.pointer;
            let (pressed, down) = (p.primary_pressed(), p.primary_down());
            (pressed, down, i.modifiers, p.delta(), p.latest_pos())
        });
        let Some(mouse) = mouse else {
            return false;
        };
        if let Some((handle, rotates)) = self.canvas.paths.drag {
            if !down || self.quads().is_none() {
                self.canvas.paths.drag = None;
                self.doc.session.end_group();
            } else if delta != Vec2::ZERO {
                self.drag_path(handle, rotates, t.world(mouse), delta.x, modifiers.alt);
            }
            return true;
        }
        self.canvas.paths.hot = None;
        let free = self.settings.show_paths
            && !self.is_recording()
            && self.canvas.is_idle()
            && self.quad_brush.is_empty()
            && !self.canvas.quads.is_busy()
            && is_free(response);
        if !free {
            return false;
        }
        // The quads themselves come first where both are at the same place.
        let distance = |at| (t.screen(at) - mouse).length_sq();
        let mut hot = None;
        let mut best = self.nearest_point(t, mouse).map_or(REACH, distance);
        for (quad, envelope) in self.quads_on_paths(None) {
            for (i, point) in envelope.points.iter().enumerate() {
                let distance = distance(place(&quad, point));
                if distance < best {
                    best = distance;
                    hot = Some(Handle {
                        quad: quad.id,
                        envelope: envelope.id,
                        point: i,
                    });
                }
            }
        }
        self.canvas.paths.hot = hot;
        let Some(hot) = hot else {
            return false;
        };
        set_tooltip(
            &response.ctx,
            "Left mouse button to move. Hold ctrl to rotate. Hold alt to ignore grid.",
        );
        if pressed {
            self.canvas.paths.drag = Some((hot, modifiers.command));
            self.doc.session.begin_group("Move envelope point");
        }
        true
    }

    fn drag_path(&mut self, handle: Handle, rotates: bool, at: [f32; 2], turn: f32, free: bool) {
        let quad = self.placed_quads().find(|q| q.2.id == handle.quad);
        let envelope = self.doc.session.map().envelope(handle.envelope);
        let (Some((_, offset, quad)), Some(envelope)) = (quad, envelope) else {
            return;
        };
        let pivot = [0, 1].map(|i| quad.points[4][i].saturating_add(offset[i]));
        let mut envelope = envelope.clone();
        let Some(point) = envelope.points.get_mut(handle.point) else {
            return;
        };
        if rotates {
            let turn = (turn * ROTATION * 1024.0) as i32;
            point.values[2] = point.values[2].saturating_add(turn);
        } else {
            for (i, at) in self.on_grid(at, free).into_iter().enumerate() {
                point.values[i] = ((at * 1024.0) as i32).saturating_sub(pivot[i]);
            }
        }
        let op = Op::SetEnvelope(Box::new(envelope));
        self.doc.session.edit("Move envelope point", op);
    }

    /// Has to happen before drawing, like for the brush.
    pub fn upload_paths(&mut self, renderer: &mut Renderer, on_map: bool) {
        let mut parts = vec![];
        if let Some(only) = self.shown_paths(on_map) {
            let hot = self.active_path();
            for (_, quads) in self.quad_layers() {
                let mut part = vec![];
                for (quad, envelope) in self.on_paths(quads, only) {
                    for (i, point) in envelope.points.iter().enumerate() {
                        let active = hot.is_some_and(|h| h.envelope == envelope.id && h.point == i);
                        part.push(moved(quad, point, if active { 0.65 } else { 0.35 }));
                    }
                }
                parts.push(part);
            }
        }
        renderer.upload_parts(paths, &mut self.canvas.paths.uploaded, &parts);
    }

    fn active_path(&self) -> Option<Handle> {
        let state = &self.canvas.paths;
        state.drag.map(|d| d.0).or(state.hot)
    }

    /// Nothing, all envelopes (`Some(None)`) or only the one that is being edited
    fn shown_paths(&self, on_map: bool) -> Option<Option<Id>> {
        self.quads()?;
        if !self.settings.show_paths {
            let recorded = self.doc.envelopes.selected.filter(|_| self.is_recording());
            return recorded.map(Some);
        }
        if on_map || !self.canvas.paths.is_idle() {
            return Some(None);
        }
        let selected = self.doc.envelopes.selected;
        (self.panel == Panel::Envelopes && selected.is_some()).then_some(selected)
    }

    pub fn draw_paths(
        &self,
        renderer: &mut Renderer,
        painter: &Painter,
        t: &Transform,
        on_map: bool,
        show: &mut impl FnMut(std::ops::Range<usize>) -> eframe::egui::layers::ShapeIdx,
    ) {
        let Some(only) = self.shown_paths(on_map) else {
            return;
        };
        let quads = self.quads_on_paths(only);
        if quads.is_empty() {
            return;
        }
        let scale = painter.pixels_per_point();
        let stroke = Stroke::new(line_width(scale), LINE.gamma_multiply(0.75));
        let mut ways = std::collections::HashMap::new();
        for (quad, envelope) in &quads {
            let way = ways.entry(envelope.id).or_insert_with(|| way(envelope));
            let pivot = quad.points[4].map(|v| v as f32 / 1024.0);
            let line = way
                .iter()
                .map(|p| t.screen([0, 1].map(|i| pivot[i] + p[i])));
            let line: Vec<Pos2> = line.collect();
            if line.len() > 1 && Rect::from_points(&line).intersects(painter.clip_rect()) {
                painter.add(Shape::line(line, stroke));
            }
        }
        for (i, (layer, _)) in self.quad_layers().into_iter().enumerate() {
            let view = self.layer_transform(layer.id, t.window).unwrap_or(*t).view;
            show(renderer.draw_quads(paths(i), layer.props.image, view, None));
        }
        let mut times = std::collections::HashMap::new();
        let mut dots = Mesh::default();
        let size = Vec2::splat((DOT * scale).round().max(1.0) / scale);
        for (quad, envelope) in &quads {
            let steps = times.entry(envelope.id).or_insert_with(|| steps(envelope));
            let pivot = quad.points[4].map(|v| v as f32 / 1024.0);
            for step in steps {
                let at = t.screen([0, 1].map(|i| pivot[i] + step[i]));
                let rect = Rect::from_min_size(snap(scale, at - size / 2.0), size);
                if painter.clip_rect().intersects(rect) {
                    dots.add_colored_rect(rect, Color32::WHITE);
                }
            }
        }
        painter.add(Shape::mesh(dots));
        let active = self.active_path();
        for (quad, envelope) in &quads {
            for (i, point) in envelope.points.iter().enumerate() {
                let at = snap(scale, t.screen(place(quad, point)));
                let rect = Rect::from_center_size(at, Vec2::splat(HANDLE));
                if !painter.clip_rect().intersects(rect) {
                    continue;
                }
                let is_active = active
                    .is_some_and(|h| (h.quad, h.envelope, h.point) == (quad.id, envelope.id, i));
                let color = if is_active { Color32::WHITE } else { LINE };
                painter.rect_filled(rect, 0.0, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(time: i32, curve: i32, x: i32, angle: i32) -> EnvPoint {
        EnvPoint {
            time,
            curve,
            values: [x * 1024, 0, angle * 1024, 0],
            bezier: Default::default(),
        }
    }

    #[test]
    fn ways_go_through_all_points() {
        let mut envelope = Envelope {
            id: Id(1),
            name: String::new(),
            channels: 3,
            synchronized: false,
            points: vec![],
        };
        assert!(way(&envelope).is_empty());
        envelope.points = vec![
            point(0, 1, 5, 0),
            point(1000, CURVE_BEZIER, 10, 0),
            point(3000, 1, 30, 0),
        ];
        let way = way(&envelope);
        assert_eq!(way.len(), 2 + 50);
        assert_eq!(
            (way[0], way[1], way[51]),
            ([5.0, 0.0], [10.0, 0.0], [30.0, 0.0])
        );
        assert!(way.windows(2).all(|w| w[0][0] <= w[1][0]));
    }

    #[test]
    fn dots_show_the_speed() {
        let mut envelope = crate::envelopes::new_envelope(Id(1), 3);
        envelope.points = vec![
            point(0, 1, 0, 0),
            point(1000, 1, 10, 0),
            point(2000, 1, 100, 0),
        ];
        let steps = steps(&envelope);
        assert_eq!((steps.len(), steps[1][0]), (40, 0.5));
        assert!((steps[31][0] - steps[30][0] - 4.5).abs() < 1e-3);
        envelope.points[2].time = 3_600_000;
        assert!(super::steps(&envelope).len() <= MAX_STEPS as usize + 1);
        envelope.points.truncate(1);
        assert!(super::steps(&envelope).is_empty());
    }

    #[test]
    fn quads_are_turned_around_their_pivot() {
        let quad = Quad::new(Id(1), [[0, 0], [1024, 0], [0, 1024], [1024, 1024], [0, 0]]);
        let moved = moved(&quad, &point(0, 1, 2, 90), 0.5);
        assert_eq!(moved.points[1], [2048, 1024]);
        assert_eq!(moved.points[4], [2048, 0]);
        assert_eq!(moved.colors[0], [255, 255, 255, 127]);
    }
}
