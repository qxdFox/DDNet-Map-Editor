//! Editing quads with the mouse and in popups, with the same controls as DDNet.

use crate::app::Editor;
use crate::canvas::{Transform, outline};
use crate::keybinds::Bind;
use crate::quad_tools::{
    Alignment, Knife, Point, align, is_inside, knife_position, rectangle_points, slice,
};
use crate::render::{MAX_BRUSHES, Renderer, brush};
use crate::widgets::{line_width, set_tooltip, snap};
use ddmap::*;
use eframe::egui::{
    Color32, Context, DragValue, Grid, Id as WidgetId, Key, Mesh, Order, Painter, Popup,
    PopupCloseBehavior, Pos2, Rect, Response, Shape, Stroke, Ui, Vec2, style::StyleModifier,
};
use session::Op;
use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;

mod record;

/// Index of the pivot in the points of a quad
const PIVOT: usize = 4;
/// Squared distances in points: how close the mouse has to be to a point, and how far it has to
/// move before it drags.
const REACH: f32 = 500.0;
const DRAG_START: f32 = 20.0;
/// How close quads have to be to snap to others, in points and at least in world units
const SNAP: [f32; 2] = [10.0, 5.0];
/// How close the knife has to be to snap to an edge, in points
const KNIFE_REACH: f32 = 4.0;
/// Size of the squares at the points of quads
const HANDLE: f32 = 5.0;
const MAX_VALUE: i32 = 1_000_000;

/// A quad and one of its points
type Handle = (Id, usize);

#[derive(Default)]
enum Drag {
    #[default]
    None,
    /// The button is down on a point, but the mouse has not moved yet.
    Press(Handle, Pos2),
    Move {
        handle: Handle,
        /// Where the point under the mouse was, in the selected layer like all but `points`
        origin: Point,
        now: Point,
        points: HashMap<Id, [Point; 5]>,
        moved: [bool; 5],
        snapping: Snapping,
    },
    Texture {
        start: [f32; 2],
        texcoords: HashMap<Id, [Point; 4]>,
    },
    /// Without a button, until the next click
    Turn(Turn, HashMap<Id, [Point; 5]>),
    /// Selecting an area, from this world position
    Area([f32; 2]),
}

/// How much smaller or larger quads can get at once
const SCALES: RangeInclusive<f64> = 0.01..=100.0;

/// What moving the mouse does to each quad around its pivot
#[derive(Clone, Copy)]
enum Turn {
    Rotate(f32),
    /// Before it snaps to the grid
    Scale(f64),
}

/// What a drag can snap to, which does not change until it ends
struct Snapping {
    /// The points of what is moved, before it was moved
    points: Vec<Point>,
    targets: Vec<Point>,
    /// Around the moved quads
    bounds: Option<[i32; 4]>,
    /// For drawing it
    current: Alignment,
}

#[derive(Default)]
pub struct State {
    /// The layer that everything here is about
    layer: Option<Id>,
    selected: HashSet<Id>,
    /// Selected corners of all selected quads
    corners: [bool; 4],
    pub hot: Option<Handle>,
    drag: Drag,
    menu: Option<(Handle, Pos2)>,
    mouse: Pos2,
    uploaded_brush: Vec<Vec<Quad>>,
    /// Where the knife would cut with a click
    knife_at: Option<[f64; 2]>,
    /// The button for a new quad was clicked.
    pub add: bool,
    knife: Option<Knife>,
    pub record: record::State,
}

impl State {
    pub fn is_idle(&self) -> bool {
        matches!(self.drag, Drag::None) && self.record.is_idle()
    }

    /// Whether the next click on the map belongs to a popup or to the knife
    pub fn is_busy(&self) -> bool {
        self.menu.is_some() || self.knife.is_some() || self.record.is_busy()
    }

    pub fn has_selection(&self) -> bool {
        !self.selected.is_empty()
    }

    fn select(&mut self, (quad, point): Handle) {
        self.selected = HashSet::from([quad]);
        if point < PIVOT {
            self.corners = std::array::from_fn(|i| i == point);
        }
    }

    fn toggle(&mut self, (quad, point): Handle) {
        let selected = self.selected.contains(&quad);
        if point == PIVOT && selected {
            self.selected.remove(&quad);
            return;
        }
        self.selected.insert(quad);
        if point < PIVOT {
            self.corners[point] = !(selected && self.corners[point]);
        }
    }

    fn is_selected(&self, (quad, point): Handle) -> bool {
        self.selected.contains(&quad) && (point == PIVOT || self.corners[point])
    }
}

fn world(point: Point) -> [f32; 2] {
    point.map(|v| v as f32 / 1024.0)
}

/// Where the square of a point starts, in pixels. The shader calculates the same.
fn square_at(point: Point, view: [f32; 4], window: [f32; 2], size: f32) -> [f32; 2] {
    let point = world(point);
    [0, 1].map(|i| {
        let at = (point[i] - view[i]) / view[i + 2] * window[i];
        (at - size * 0.5 + 0.5).floor()
    })
}

fn fixed(position: [f32; 2]) -> Point {
    position.map(|v| (v * 1024.0) as i32)
}

fn add(a: Point, b: Point) -> Point {
    [a[0].saturating_add(b[0]), a[1].saturating_add(b[1])]
}

fn sub(a: Point, b: Point) -> Point {
    [a[0].saturating_sub(b[0]), a[1].saturating_sub(b[1])]
}

pub fn rotate(point: Point, center: Point, angle: f32) -> Point {
    let [x, y] = [0, 1].map(|i| point[i] as f64 - center[i] as f64);
    let (sin, cos) = (angle as f64).sin_cos();
    [
        (x * cos - y * sin + center[0] as f64).round() as i32,
        (x * sin + y * cos + center[1] as f64).round() as i32,
    ]
}

fn scale(point: Point, center: Point, factor: f64) -> Point {
    [0, 1].map(|i| {
        let from_center = point[i] as f64 - center[i] as f64;
        (center[i] as f64 + from_center * factor).round() as i32
    })
}

/// The factor closest to this one with which an edge of the quad is on a line of the grid
fn snap_factor(points: &[Point; 5], spacing: f64, factor: f64) -> f64 {
    let edges = bounds(&points[..PIVOT]);
    let factors = (0..4).flat_map(|i| {
        let center = points[PIVOT][i % 2] as f64;
        let from_center = edges[i] as f64 - center;
        let line = (center + from_center * factor) / spacing;
        // An edge through the pivot does not move.
        let factors = [line.floor(), line.ceil()].map(|l| (l * spacing - center) / from_center);
        factors.into_iter().filter(move |_| from_center != 0.0)
    });
    let possible = factors.filter(|f| SCALES.contains(f));
    let nearest = possible.min_by(|a, b| (a - factor).abs().total_cmp(&(b - factor).abs()));
    nearest.unwrap_or(factor)
}

/// Left, top, right and bottom of points
fn bounds<'a>(points: impl IntoIterator<Item = &'a Point>) -> [i32; 4] {
    let start = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
    points.into_iter().fold(start, |b, p| {
        [
            b[0].min(p[0]),
            b[1].min(p[1]),
            b[2].max(p[0]),
            b[3].max(p[1]),
        ]
    })
}

fn rectangle([left, top, right, bottom]: [i32; 4]) -> [Point; 4] {
    [[left, top], [right, top], [left, bottom], [right, bottom]]
}

fn moved_quad(quad: &Quad, offset: Point) -> Quad {
    let points = quad.points.map(|p| add(p, offset));
    Quad { points, ..*quad }
}

fn new_quad(id: Id, center: [f32; 2]) -> Quad {
    let center = center.map(|v| (v as i32).saturating_mul(1024));
    let half = 32 << 10;
    let [left, top] = sub(center, [half; 2]);
    let [right, bottom] = add(center, [half; 2]);
    let [a, b, c, d] = rectangle([left, top, right, bottom]);
    Quad::new(id, [a, b, c, d, center])
}

/// Flips (0: horizontally, 1: vertically) or rotates (by quarter turns) the quads of a brush.
pub fn transform(quads: &mut [Vec<Quad>], how: usize, quarter_turns: usize) {
    if how < 2 {
        let b = bounds(quads.iter().flatten().flat_map(|q| &q.points[..PIVOT]));
        for point in quads.iter_mut().flatten().flat_map(|q| &mut q.points) {
            point[how] = b[how + 2].saturating_sub(point[how].saturating_sub(b[how]));
        }
        return;
    }
    let b = bounds(quads.iter().flatten().flat_map(|q| &q.points));
    let center = [b[2].max(0) / 2, b[3].max(0) / 2];
    let angle = quarter_turns as f32 * std::f32::consts::FRAC_PI_2;
    let angle = if how == 2 { -angle } else { angle };
    for point in quads.iter_mut().flatten().flat_map(|q| &mut q.points) {
        *point = rotate(*point, center, angle);
    }
}

/// The next envelope from `old` towards `new` that has the right number of channels
fn suitable_envelope(map: &Map, old: i32, new: i32, channels: i32) -> i32 {
    let new = new.clamp(-1, map.envelopes.len() as i32 - 1);
    let step = if new < old { -1 } else { 1 };
    let mut index = new;
    while index >= 0 {
        match map.envelopes.get(index as usize) {
            Some(envelope) if envelope.channels == channels => return index,
            Some(_) => index += step,
            None => return old,
        }
    }
    -1
}

/// Lets the user choose an envelope with the right number of channels by its number.
pub fn choose_envelope(ui: &mut Ui, map: &Map, envelope: &mut Option<Id>, channels: i32) {
    let index = |id| map.envelopes.iter().position(|e| Some(e.id) == id);
    let old = index(*envelope).map_or(-1, |i| i as i32);
    let mut new = old;
    let value = DragValue::new(&mut new)
        .speed(0.05)
        .range(-1..=map.envelopes.len() as i32 - 1)
        // The envelope editor counts from 1.
        .custom_formatter(|v, _| match v < 0.0 {
            true => "None".into(),
            false => format!("{}", v + 1.0),
        })
        .custom_parser(|text| Some(text.trim().parse::<f64>().unwrap_or(0.0) - 1.0));
    ui.add(value);
    if new != old {
        let new = suitable_envelope(map, old, new, channels);
        *envelope = usize::try_from(new).ok().map(|i| map.envelopes[i].id);
    }
}

pub fn color_button(ui: &mut Ui, color: [i32; 4]) -> Option<[i32; 4]> {
    let old = color.map(|c| c.clamp(0, 255) as u8);
    let mut new = old;
    crate::color_picker::color_button(ui, &mut new, Vec2::new(40.0, 13.0))
        .then(|| new.map(i32::from))
}

impl Editor {
    pub fn quads(&self) -> Option<&[Quad]> {
        match &self.selected_layer()?.content {
            LayerContent::Quads(quads) => Some(quads),
            _ => None,
        }
    }

    /// The quads layers that are edited together. The mouse does the same in all of them.
    pub fn quad_layers(&self) -> Vec<(&Layer, &[Quad])> {
        if self.quads().is_none() {
            return vec![];
        }
        let map = self.doc.session.map();
        let layers = self.doc.selected_layers().into_iter();
        let layers = layers.filter_map(|id| {
            let layer = map.layer(id)?;
            match &layer.content {
                LayerContent::Quads(quads) => Some((layer, &quads[..])),
                _ => None,
            }
        });
        layers.take(MAX_BRUSHES).collect()
    }

    /// The quads of all these layers, with their layer, and what to add to their points to get the
    /// place in the selected layer. Groups can have different offsets.
    pub fn placed_quads(&self) -> impl Iterator<Item = (Id, Point, &Quad)> {
        self.quad_layers().into_iter().flat_map(|(layer, quads)| {
            let offset = self.quad_offset(layer.id);
            quads.iter().map(move |q| (layer.id, offset, q))
        })
    }

    fn quad_offset(&self, layer: Id) -> Point {
        let offset = self.doc.layer_offset(layer);
        offset.map(|v| v.saturating_mul(1024))
    }

    fn quad_layer(&self, quad: Id) -> Option<(&Layer, &[Quad])> {
        let mut layers = self.quad_layers().into_iter();
        layers.find(|l| l.1.iter().any(|q| q.id == quad))
    }

    /// Which part of the brush goes into each layer. A brush from as many layers is distributed
    /// among them, as for tiles.
    fn quad_brush_parts(&self) -> Vec<(&Layer, usize)> {
        let layers = self.quad_layers();
        let same = layers.len() == self.quad_brush.len();
        let layers = layers.into_iter().enumerate();
        layers
            .map(|(i, l)| (l.0, if same { i } else { 0 }))
            .collect()
    }

    fn selected_quads(&self) -> impl Iterator<Item = &Quad> {
        let selected = &self.canvas.quads.selected;
        let layers = match selected.is_empty() {
            true => vec![],
            false => self.quad_layers(),
        };
        let quads = layers.into_iter().flat_map(|l| l.1);
        quads.filter(|q| selected.contains(&q.id))
    }

    /// Something for each layer with the quads that are selected in it
    fn per_layer(&self, op: impl Fn(Id, Vec<Quad>) -> Op) -> Vec<Op> {
        let selected = &self.canvas.quads.selected;
        let layers = self.quad_layers().into_iter().map(|(layer, quads)| {
            let quads = quads.iter().filter(|q| selected.contains(&q.id));
            (layer.id, quads.copied().collect::<Vec<_>>())
        });
        let layers = layers.filter(|(_, quads)| !quads.is_empty());
        layers.map(|(id, quads)| op(id, quads)).collect()
    }

    /// Changes all selected quads.
    fn change_quads(&mut self, label: &str, mut change: impl FnMut(&mut Quad)) {
        let mut ops = self.per_layer(|layer, quads| Op::SetQuads { layer, quads });
        let mut changed = false;
        for op in &mut ops {
            if let Op::SetQuads { quads, .. } = op {
                for quad in quads {
                    let old = *quad;
                    change(quad);
                    changed |= *quad != old;
                }
            }
        }
        if changed {
            self.doc.session.edit_all(label, ops);
        }
    }

    /// Adds quads at the end of layers.
    fn insert_quads(&mut self, label: &str, layers: Vec<(Id, Vec<Quad>)>) {
        let map = self.doc.session.map();
        let ops = layers.into_iter().filter(|(_, quads)| !quads.is_empty());
        let ops = ops.filter_map(|(layer, quads)| match &map.layer(layer)?.content {
            LayerContent::Quads(old) => Some(Op::InsertQuads {
                layer,
                quads: (old.len() as u32..).zip(quads).collect(),
            }),
            _ => None,
        });
        let ops = ops.collect();
        self.doc.session.edit_all(label, ops);
    }

    fn delete_quads(&mut self) {
        let ops = self.per_layer(|layer, quads| Op::RemoveQuads {
            layer,
            quads: quads.iter().map(|q| q.id).collect(),
        });
        self.doc.session.edit_all("Delete quads", ops);
        self.canvas.quads.selected.clear();
    }

    /// Forgets the selection when another layer is selected.
    pub fn update_quad_layer(&mut self) {
        if self.canvas.quads.layer != self.doc.selected {
            if !self.canvas.quads.is_idle() {
                self.doc.session.end_group();
            }
            self.canvas.quads = State {
                layer: self.doc.selected,
                ..Default::default()
            };
        }
    }

    fn quad_points(&self) -> HashMap<Id, [Point; 5]> {
        self.selected_quads().map(|q| (q.id, q.points)).collect()
    }

    /// The point next to the mouse. Those of selected quads win if several are at one place.
    fn quad_handle_at(&self, t: &Transform, mouse: Pos2) -> Option<Handle> {
        // In the world, so that only the mouse has to be converted.
        let at = t.world(mouse);
        let mut best = (REACH * t.scale() * t.scale(), false);
        let mut found = None;
        for (_, offset, quad) in self.placed_quads() {
            for (i, point) in quad.points.iter().enumerate() {
                let [x, y] = world(add(*point, offset));
                let distance = (x - at[0]).powi(2) + (y - at[1]).powi(2);
                if distance > best.0 {
                    continue;
                }
                let selected = self.canvas.quads.selected.contains(&quad.id);
                if distance < best.0 || (selected && !best.1) {
                    best = (distance, selected);
                    found = Some((quad.id, i));
                }
            }
        }
        found
    }

    /// The place of the point that the mouse would take
    pub fn nearest_point(&self, t: &Transform, mouse: Pos2) -> Option<[f32; 2]> {
        let (id, point) = self.quad_handle_at(t, mouse)?;
        let (_, offset, quad) = self.placed_quads().find(|q| q.2.id == id)?;
        Some(world(add(quad.points[point], offset)))
    }

    /// Adds a quad if the button for it was clicked, or its key was pressed with the mouse at a place.
    fn add_quad(&mut self, response: &Response, t: &Transform, at: Option<[f32; 2]>) {
        if !self.canvas.is_idle() || !(std::mem::take(&mut self.canvas.quads.add) || at.is_some()) {
            return;
        }
        let inside = crate::widgets::is_free(response);
        let center = t.world(response.rect.center());
        let quad = new_quad(
            self.doc.session.new_id(),
            at.filter(|_| inside).unwrap_or(center),
        );
        let layer = self.doc.selected.into_iter();
        self.insert_quads("Add quad", layer.map(|l| (l, vec![quad])).collect());
    }

    pub fn use_quads(&mut self, response: &Response, t: &Transform, typing: bool) {
        let ctx = &response.ctx;
        if let Some(mouse) = ctx.pointer_latest_pos() {
            self.canvas.quads.mouse = mouse;
        }
        let mouse = self.canvas.quads.mouse;
        let at = t.world(mouse);
        let (modifiers, pressed, down, secondary, motion) = ctx.input(|i| {
            let p = &i.pointer;
            // The raw movement does not stop at the edge of the screen.
            let raw = p.motion().map(|m| m / i.pixels_per_point);
            (
                i.modifiers,
                p.primary_pressed(),
                p.primary_down(),
                p.secondary_pressed(),
                raw.unwrap_or(p.delta()),
            )
        });
        let [shortcut, start_rotation, start_scaling] =
            [Bind::AddQuad, Bind::RotateQuads, Bind::ScaleQuads]
                .map(|bind| !typing && self.pressed(bind));
        let inside = crate::widgets::is_free(response);

        if self.canvas.quads.menu.is_some() {
            let layer = ctx.layer_id_at(mouse);
            let on_map = layer.is_none_or(|l| l.order == Order::Background);
            if ((pressed || secondary) && on_map) || ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.canvas.quads.menu = None;
            }
            self.canvas.quads.hot = None;
            return;
        }
        if self.canvas.quads.knife.is_some() {
            self.canvas.quads.hot = None;
            let clicked = inside && pressed && !modifiers.command;
            return self.use_knife(ctx, t, at, clicked, secondary, modifiers.alt);
        }
        self.add_quad(response, t, shortcut.then_some(at));

        if self.canvas.quads.is_idle() {
            let free = inside && self.quad_brush.is_empty() && self.canvas.is_idle();
            let hot = free.then(|| self.quad_handle_at(t, mouse)).flatten();
            self.canvas.quads.hot = hot;
            let start_turn = start_rotation || start_scaling;
            if start_turn && self.quad_brush.is_empty() && self.canvas.is_idle() {
                let points = self.quad_points();
                if !points.is_empty() {
                    let (label, turn) = match start_rotation {
                        true => ("Rotate quads", Turn::Rotate(0.0)),
                        false => ("Scale quads", Turn::Scale(1.0)),
                    };
                    self.doc.session.begin_group(label);
                    self.canvas.quads.drag = Drag::Turn(turn, points);
                    self.canvas.quads.hot = None;
                    return;
                }
            }
            if inside && secondary && !modifiers.command {
                let state = &mut self.canvas.quads;
                match hot {
                    Some(handle) => {
                        if !state.is_selected(handle) {
                            state.select(handle);
                        }
                        if handle.1 == PIVOT && modifiers.shift {
                            self.delete_quads();
                        } else {
                            state.menu = Some((handle, mouse));
                        }
                        return;
                    }
                    None => self.quad_brush.clear(),
                }
            }
            if !(inside && pressed) || modifiers.command {
                return;
            }
            if !self.quad_brush.is_empty() {
                let parts = self.quad_brush_parts().into_iter();
                let parts = parts.map(|(l, part)| (l.id, self.quad_brush[part].clone()));
                let mut layers: Vec<_> = parts.collect();
                for (layer, quads) in &mut layers {
                    let offset = sub(fixed(at), self.quad_offset(*layer));
                    for quad in quads {
                        quad.id = self.doc.session.new_id();
                        quad.points = quad.points.map(|p| add(p, offset));
                    }
                }
                return self.insert_quads("Place quads", layers);
            }
            self.canvas.quads.drag = match hot {
                Some(handle) => Drag::Press(handle, mouse),
                None => Drag::Area(at),
            };
            return;
        }

        let drag = std::mem::take(&mut self.canvas.quads.drag);
        self.canvas.quads.drag = match drag {
            Drag::None => Drag::None,
            Drag::Press(handle, _) if !down => {
                match modifiers.shift {
                    true => self.canvas.quads.toggle(handle),
                    false => self.canvas.quads.select(handle),
                }
                Drag::None
            }
            Drag::Press(handle, start) if start.distance_sq(mouse) > DRAG_START => {
                self.start_quad_drag(handle, t.world(start), modifiers.shift)
            }
            Drag::Press(..) => drag,
            Drag::Move {
                handle,
                origin,
                points,
                moved,
                mut snapping,
                ..
            } => {
                let target = self.on_grid(at, modifiers.alt);
                let on_grid = self.doc.grid.is_on && !modifiers.alt;
                let mut offset = sub(fixed(target), origin);
                if modifiers.shift {
                    let vertical = offset[0].unsigned_abs() < offset[1].unsigned_abs();
                    offset[!vertical as usize] = 0;
                }
                let reach = (SNAP[0] * t.scale()).max(SNAP[1]) * 1024.0;
                let reach = if on_grid { 0 } else { reach as i32 };
                let current: Vec<Point> = snapping.points.iter().map(|p| add(*p, offset)).collect();
                // An axis that is locked with shift must not be moved by snapping.
                let locked = offset.map(|v| modifiers.shift && v == 0);
                snapping.current = align(
                    &current,
                    &snapping.targets,
                    locked.map(|locked| if locked { 0 } else { reach }),
                );
                offset = add(offset, snapping.current.shift);
                self.change_quads("Move quads", |quad| {
                    let Some(old) = points.get(&quad.id) else {
                        return;
                    };
                    for i in (0..5).filter(|i| moved[*i]) {
                        quad.points[i] = add(old[i], offset);
                    }
                });
                set_tooltip(ctx, "Hold shift to keep alignment on one axis.");
                Drag::Move {
                    handle,
                    origin,
                    now: add(origin, offset),
                    points,
                    moved,
                    snapping,
                }
            }
            Drag::Texture { start, texcoords } => {
                let [dx, dy] = [0, 1].map(|i| ((at[i] - start[i]) * 1.024) as i32);
                let corners = self.canvas.quads.corners;
                self.change_quads("Move texture", |quad| {
                    let Some(old) = texcoords.get(&quad.id) else {
                        return;
                    };
                    let mut new = *old;
                    for i in (0..4).filter(|i| corners[*i]) {
                        // The corners on the same side move along, so the texture stays straight.
                        for x in [i, (i + 2) % 4] {
                            new[x][0] = new[x][0].saturating_add(dx);
                        }
                        for y in [i, i ^ 1] {
                            new[y][1] = new[y][1].saturating_add(dy);
                        }
                    }
                    quad.texcoords = new;
                });
                Drag::Texture { start, texcoords }
            }
            Drag::Turn(turn, points) => {
                let speed = if modifiers.shift { 0.05 } else { 1.0 };
                let by = motion.x * speed;
                let turn = match turn {
                    Turn::Rotate(angle) => Turn::Rotate(angle + by * 0.002),
                    // The same way always doubles the size.
                    Turn::Scale(factor) => {
                        let factor = factor * (by as f64 * 0.005).exp();
                        Turn::Scale(factor.clamp(*SCALES.start(), *SCALES.end()))
                    }
                };
                if secondary || self.selected_quads().next().is_none() {
                    self.doc.session.cancel_group();
                    return;
                }
                let on_grid = self.doc.grid.is_on && !modifiers.alt;
                let shown = match turn {
                    Turn::Scale(factor) if on_grid => {
                        Turn::Scale(self.scale_on_grid(&points, factor))
                    }
                    _ => turn,
                };
                let (label, text) = match shown {
                    Turn::Rotate(angle) => (
                        "Rotate quads",
                        format!("Rotated by {:.1}°.", angle.to_degrees()),
                    ),
                    Turn::Scale(factor) => {
                        ("Scale quads", format!("Scaled to {:.1}%.", factor * 100.0))
                    }
                };
                self.change_quads(label, |quad| {
                    if let Some(old) = points.get(&quad.id) {
                        for i in 0..PIVOT {
                            quad.points[i] = match shown {
                                Turn::Rotate(angle) => rotate(old[i], old[PIVOT], angle),
                                Turn::Scale(factor) => scale(old[i], old[PIVOT], factor),
                            };
                        }
                    }
                });
                let help = match turn {
                    Turn::Scale(_) if self.doc.grid.is_on => {
                        "Move sideways, alt ignores the grid. Right click cancels."
                    }
                    _ => {
                        "Move the mouse sideways, slower with shift. Left click to finish, right click to cancel."
                    }
                };
                set_tooltip(ctx, &format!("{text} {help}"));
                if pressed {
                    self.doc.session.end_group();
                    return;
                }
                Drag::Turn(turn, points)
            }
            Drag::Area(start) if !down => {
                self.finish_quad_area(start, at, modifiers.shift);
                Drag::None
            }
            Drag::Area(_) => drag,
        };
        let dragging = matches!(
            self.canvas.quads.drag,
            Drag::Move { .. } | Drag::Texture { .. }
        );
        if dragging && !down {
            self.doc.session.end_group();
            self.canvas.quads.drag = Drag::None;
        }
    }

    /// Several quads all get the size with which the first one fits, as each has its own pivot.
    fn scale_on_grid(&self, old: &HashMap<Id, [Point; 5]>, factor: f64) -> f64 {
        let mut quads = self.placed_quads();
        let first = quads.find_map(|(_, offset, q)| Some(old.get(&q.id)?.map(|p| add(p, offset))));
        let [_, spacing] = self.grid_distances();
        match first {
            // Nothing happens before the mouse was moved.
            Some(points) if factor != 1.0 => snap_factor(&points, spacing as f64 * 1024.0, factor),
            _ => factor,
        }
    }

    fn start_quad_drag(&mut self, handle: Handle, start: [f32; 2], shift: bool) -> Drag {
        let state = &mut self.canvas.quads;
        if !state.is_selected(handle) {
            state.select(handle);
        }
        let corners = state.corners;
        let mut quads = self.placed_quads();
        let Some((_, offset, quad)) = quads.find(|q| q.2.id == handle.0) else {
            return Drag::None;
        };
        let origin = add(quad.points[handle.1], offset);
        drop(quads);
        if handle.1 < PIVOT && shift {
            let texcoords = self.selected_quads().map(|q| (q.id, q.texcoords));
            let texcoords = texcoords.collect();
            self.doc.session.begin_group("Move texture");
            return Drag::Texture { start, texcoords };
        }
        let points = self.quad_points();
        self.doc.session.begin_group("Move quads");
        let moved = std::array::from_fn(|i| match (handle.1, i) {
            (PIVOT, PIVOT) => true,
            (PIVOT, _) => !shift,
            (_, PIVOT) => false,
            _ => corners[i],
        });
        Drag::Move {
            handle,
            origin,
            now: origin,
            snapping: self.prepare_snapping(&points, moved),
            points,
            moved,
        }
    }

    /// Whole quads snap with the rectangle around them to those of others, single points to points.
    fn prepare_snapping(&self, moved: &HashMap<Id, [Point; 5]>, which: [bool; 5]) -> Snapping {
        let whole = which == [true; 5];
        let around = |points: &[Point; 5]| bounds(&points[..PIVOT]);
        let quads = self.placed_quads();
        let quads = quads.map(|(_, offset, q)| (q.id, q.points.map(|p| add(p, offset))));
        let (moving, others): (Vec<_>, Vec<_>) = quads.partition(|q| moved.contains_key(&q.0));
        let bounds = whole.then(|| bounds(moving.iter().flat_map(|q| &q.1[..PIVOT])));
        let mut snapping = Snapping {
            points: vec![],
            targets: vec![],
            bounds,
            current: Alignment::default(),
        };
        if !self.settings.align_quads {
            return snapping;
        }
        let chosen = |i: &usize| which[*i];
        snapping.points = match bounds {
            Some(bounds) => rectangle_points(bounds).into(),
            None => {
                let points = |p: &[Point; 5]| -> Vec<Point> {
                    (0..5).filter(chosen).map(|i| p[i]).collect()
                };
                moving.iter().flat_map(|q| points(&q.1)).collect()
            }
        };
        for (id, points) in moving.iter().chain(&others) {
            let selected = moved.contains_key(id);
            let targets = &mut snapping.targets;
            if whole {
                if !selected {
                    targets.extend(rectangle_points(around(points)));
                }
                continue;
            }
            let fixed = (0..5).filter(|i| !selected || !which[*i]);
            targets.extend(fixed.map(|i| points[i]));
            if !selected {
                targets.push(rectangle_points(around(points))[PIVOT]);
            }
        }
        snapping
    }

    fn use_knife(
        &mut self,
        ctx: &Context,
        t: &Transform,
        mouse: [f32; 2],
        clicked: bool,
        secondary: bool,
        ignore_grid: bool,
    ) {
        let text = "Left click inside the quad to select an area to slice. Hold alt to ignore grid. Right click to leave knife mode.";
        set_tooltip(ctx, text);
        let Some(mut knife) = self.canvas.quads.knife.take() else {
            return;
        };
        let quad = self.placed_quads().find(|q| q.2.id == knife.quad);
        let (Some((layer, offset, quad)), false) = (quad, secondary) else {
            return;
        };
        // Everything here happens where the quad is seen in the selected layer.
        let quad = moved_quad(quad, offset);
        let grid = self.doc.grid.is_on && !ignore_grid;
        let grid = grid.then_some(self.grid_distances().map(f64::from));
        let reach = (KNIFE_REACH * t.scale()) as f64;
        self.canvas.quads.knife_at = knife_position(&quad, mouse.map(f64::from), grid, reach);
        if let (true, Some(point)) = (clicked, self.canvas.quads.knife_at) {
            // The same point twice would leave nothing to cut out.
            if !knife.points.contains(&point) {
                knife.points.push(point);
            }
        }
        if let Ok(points) = knife.points[..].try_into() {
            let id = self.doc.session.new_id();
            if let Some(new) = slice(&quad, points, id) {
                let new = moved_quad(&new, sub([0; 2], offset));
                self.insert_quads("Slice quad", vec![(layer, vec![new])]);
            }
            knife.points.clear();
        }
        self.canvas.quads.knife = Some(knife);
    }

    fn draw_knife(&self, painter: &Painter, t: &Transform, knife: &Knife, quad: &Quad) {
        let scale = painter.pixels_per_point();
        let screen = |p: [f64; 2]| t.screen(p.map(|v| v as f32));
        let line = |a, b, color| {
            painter.line_segment(
                [screen(a), screen(b)],
                Stroke::new(line_width(scale), color),
            );
        };
        let corners = [0, 1, 3, 2].map(|i| quad.points[i].map(|v| v as f64 / 1024.0));
        for i in 0..4 {
            line(
                corners[i],
                corners[(i + 1) % 4],
                Color32::from_rgb(255, 128, 0),
            );
        }
        let next = self.canvas.quads.knife_at.filter(|p| is_inside(quad, *p));
        let points: Vec<[f64; 2]> = knife.points.iter().copied().chain(next).collect();
        for pair in points.windows(2) {
            line(pair[0], pair[1], Color32::WHITE);
        }
        if points.len() == 4 {
            line(points[3], points[0], Color32::WHITE);
        }
        let size = Vec2::splat((HANDLE * scale).round() / scale);
        for point in points {
            let corner = snap(scale, screen(point) - size / 2.0);
            painter.rect_filled(Rect::from_min_size(corner, size), 0.0, Color32::BLUE);
        }
    }

    /// Selects the quads in an area, or takes them as the brush.
    fn finish_quad_area(&mut self, a: [f32; 2], b: [f32; 2], select: bool) {
        let min = [0, 1].map(|i| a[i].min(b[i]));
        let max = [0, 1].map(|i| a[i].max(b[i]));
        let inside = |q: &Quad| {
            let pivot = world(q.points[PIVOT]);
            (0..2).all(|i| pivot[i] > min[i] && pivot[i] < max[i])
        };
        if select {
            let quads = self.placed_quads();
            let quads = quads.map(|(_, offset, q)| moved_quad(q, offset));
            let quads = quads.filter(inside).map(|q| q.id);
            self.canvas.quads.selected = quads.collect();
            return;
        }
        let corner = sub([0; 2], fixed(min));
        let layers = self.quad_layers().into_iter();
        let layers = layers.map(|(layer, quads)| {
            let offset = self.quad_offset(layer.id);
            let quads = quads.iter().map(|q| moved_quad(q, offset)).filter(inside);
            quads.map(|q| moved_quad(&q, corner)).collect()
        });
        let mut brush: Vec<Vec<Quad>> = layers.collect();
        if brush.iter().all(Vec::is_empty) {
            brush.clear();
        }
        self.quad_brush = brush;
        self.canvas.quads.selected.clear();
        self.canvas.quads.corners = [false; 4];
    }

    /// Has to happen before the map is drawn, as that prepares the envelopes for all quads.
    pub fn upload_quad_brush(&mut self, renderer: &mut Renderer) {
        let uploaded = &mut self.canvas.quads.uploaded_brush;
        renderer.upload_parts(brush, uploaded, &self.quad_brush);
    }

    pub fn draw_quad_tool(
        &self,
        renderer: &mut Renderer,
        painter: &Painter,
        t: &Transform,
        mouse: [f32; 2],
        show: &mut impl FnMut(std::ops::Range<usize>) -> eframe::egui::layers::ShapeIdx,
    ) {
        if let Drag::Area(start) = self.canvas.quads.drag {
            let rect = Rect::from_two_pos(t.screen(start), t.screen(mouse));
            return outline(painter, rect, Color32::WHITE);
        }
        if self.quad_brush.is_empty() {
            return;
        }
        let [x, y, w, h] = t.view;
        let view = [x - mouse[0], y - mouse[1], w, h];
        for (layer, part) in self.quad_brush_parts() {
            show(renderer.draw_quads(brush(part), layer.props.image, view, None));
        }
        let b = bounds(self.quad_brush.iter().flatten().flat_map(|q| &q.points));
        let [w, h] = world([b[2].max(0), b[3].max(0)]);
        outline(painter, t.rect([mouse[0], mouse[1], w, h]), Color32::WHITE);
    }

    /// The points of all quads in the selected layer: green or pink pivots, red or blue corners.
    pub fn draw_quad_handles(
        &self,
        renderer: &mut Renderer,
        painter: &Painter,
        t: &Transform,
        show: &mut impl FnMut(std::ops::Range<usize>) -> eframe::egui::layers::ShapeIdx,
    ) {
        let layers = self.quad_layers();
        if layers.is_empty() || !self.quad_brush.is_empty() {
            return;
        }
        let find = |id| self.placed_quads().find(|q| q.2.id == id);
        // Every group has a view of its own. The offset would not give exactly the same pixels.
        let view = |layer| {
            self.layer_transform(layer, t.window)
                .map_or(t.view, |t| t.view)
        };
        // The graphics card draws all of them, as a layer can have many thousands.
        let scale = painter.pixels_per_point();
        let window: [f32; 2] = (t.window.size() * scale).round().into();
        let size = (HANDLE * scale).round();
        for (layer, _) in layers {
            show(renderer.draw_quad_handles(layer.id, view(layer.id), window, size));
        }

        let state = &self.canvas.quads;
        let active = match state.drag {
            Drag::Press(handle, _) | Drag::Move { handle, .. } => Some(handle),
            Drag::None => state.hot,
            _ => None,
        };
        let visible = painter.clip_rect().expand(HANDLE);
        let mut mesh = Mesh::default();
        let border = line_width(scale);
        let mut square = |point, view, outlined, color| {
            let [x, y] = square_at(point, view, window, size).map(|v| v / scale);
            let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::splat(size / scale));
            if visible.contains(rect.min) {
                if outlined {
                    mesh.add_colored_rect(rect.expand(border), Color32::BLACK);
                }
                mesh.add_colored_rect(rect, color);
            }
        };
        let red = Color32::from_rgb(255, 0, 25);
        if let Drag::Move {
            origin,
            now,
            snapping,
            ..
        } = &state.drag
        {
            for line in &snapping.current.lines {
                let line = line.map(|p| snap(scale, t.screen(world(p))));
                painter.line_segment(line, Stroke::new(border, red));
            }
            if let (Some(b), true) = (snapping.bounds, self.settings.show_quad_bounds) {
                let offset = sub(*now, *origin);
                let corners = [[b[0], b[1]], [b[2], b[3]]].map(|p| t.screen(world(add(p, offset))));
                let color = Color32::from_rgb(255, 0, 255);
                outline(painter, Rect::from_two_pos(corners[0], corners[1]), color);
            }
            if now[0] == origin[0] || now[1] == origin[1] {
                let line = [origin, now].map(|p| snap(scale, t.screen(world(*p))));
                painter.line_segment(line, Stroke::new(border, red));
                square(*origin, t.view, false, red);
            }
        }
        // Pivots first, as corners at the same place are drawn above them.
        let selected = match state.selected.is_empty() {
            true => vec![],
            false => self.quad_layers(),
        };
        let selected = selected.into_iter().map(|(layer, quads)| {
            let quads = quads.iter().filter(|q| state.selected.contains(&q.id));
            (view(layer.id), quads.collect::<Vec<_>>())
        });
        let selected: Vec<_> = selected.collect();
        let quads = selected
            .iter()
            .flat_map(|(v, q)| q.iter().map(|q| (*v, *q)));
        for pivots in [true, false] {
            for (view, quad) in quads.clone() {
                for i in (0..5).filter(|i| (*i == PIVOT) == pivots) {
                    if state.is_selected((quad.id, i)) {
                        let color = match pivots {
                            true => Color32::from_rgb(255, 0, 255),
                            false => Color32::from_rgb(0, 255, 255),
                        };
                        square(quad.points[i], view, true, color);
                    }
                }
            }
        }
        if let Some((id, i)) = active {
            if let Some((layer, _, quad)) = find(id) {
                square(quad.points[i], view(layer), false, Color32::WHITE);
            }
        }
        painter.add(Shape::mesh(mesh));
        if let Some(knife) = &state.knife {
            if let Some((_, offset, quad)) = find(knife.quad) {
                self.draw_knife(painter, t, knife, &moved_quad(quad, offset));
            }
        }
        if let Some((_, point)) = state.hot {
            let text = match point {
                PIVOT => {
                    "Left mouse button to move. Hold shift to move pivot. Hold alt to ignore grid. Shift+right click to delete."
                }
                _ => {
                    "Left mouse button to move. Hold shift to move the texture. Hold alt to ignore grid."
                }
            };
            set_tooltip(painter.ctx(), text);
        }
    }

    /// The popup of a quad or of one of its corners
    pub fn quad_menu(&mut self) {
        let Some(((id, point), at)) = self.canvas.quads.menu else {
            return;
        };
        let quad = self.selected_quads().find(|q| q.id == id).copied();
        let Some(quad) = quad else {
            self.canvas.quads.menu = None;
            return;
        };
        let mut open = true;
        let layer = eframe::egui::LayerId::background();
        Popup::new(WidgetId::new("quad menu"), self.ctx.clone(), at, layer)
            .style(StyleModifier::default())
            // Clicks in the color picker are outside of this popup, but must not close it.
            .close_behavior(PopupCloseBehavior::IgnoreClicks)
            .open_bool(&mut open)
            .show(|ui| {
                ui.set_width(130.0);
                match point {
                    PIVOT => self.edit_quad(ui, &quad),
                    _ => self.edit_quad_corner(ui, &quad, point),
                }
            });
        if !open {
            self.canvas.quads.menu = None;
        }
    }

    fn edit_quad(&mut self, ui: &mut Ui, quad: &Quad) {
        let Some((layer, quads)) = self.quad_layer(quad.id) else {
            return;
        };
        let (layer, count) = (layer.id, quads.len());
        let index = quads.iter().position(|q| q.id == quad.id).unwrap_or(0) as u32;
        let label = "Edit quads";
        Grid::new("quad").num_columns(2).show(ui, |ui| {
            ui.label("Order");
            let mut order = index;
            ui.add(DragValue::new(&mut order).range(0..=count - 1).speed(0.1));
            if order != index {
                let quad = quad.id;
                let index = order;
                self.doc
                    .session
                    .edit("Change order", Op::MoveQuad { layer, quad, index });
            }
            ui.end_row();
            for (axis, name) in [(0, "Pos X"), (1, "Pos Y")] {
                ui.label(name);
                let old = quad.points[PIVOT][axis] >> 10;
                let mut new = old;
                ui.add(DragValue::new(&mut new).range(-MAX_VALUE..=MAX_VALUE));
                if new != old {
                    let offset = (new << 10).saturating_sub(quad.points[PIVOT][axis]);
                    self.change_quads(label, |q| {
                        for point in &mut q.points {
                            point[axis] = point[axis].saturating_add(offset);
                        }
                    });
                }
                ui.end_row();
            }
            ui.label("Color");
            let average: [i32; 4] = std::array::from_fn(|c| {
                let sum = |q: &Quad| q.colors.iter().map(|color| color[c] as i64).sum::<i64>();
                let count = self.selected_quads().count().max(1) as i64 * 4;
                (self.selected_quads().map(sum).sum::<i64>() / count) as i32
            });
            if let Some(color) = color_button(ui, average) {
                self.change_quads(label, |q| q.colors = [color; 4]);
            }
            ui.end_row();
            for (name, channels) in [("Pos.", 3), ("Color", 4)] {
                let (old, old_offset) = match channels {
                    3 => (quad.pos_env, quad.pos_env_offset),
                    _ => (quad.color_env, quad.color_env_offset),
                };
                let (mut new, mut offset) = (old, old_offset);
                ui.label(format!("{name} env"));
                choose_envelope(ui, self.doc.session.map(), &mut new, channels);
                ui.end_row();
                ui.label(format!("{name} TO"));
                let value = DragValue::new(&mut offset).range(-MAX_VALUE..=MAX_VALUE);
                ui.add(value).on_hover_text("Time offset in milliseconds");
                ui.end_row();
                if (new, offset) != (old, old_offset) {
                    self.change_quads(label, |q| {
                        let (env, time) = match channels {
                            3 => (&mut q.pos_env, &mut q.pos_env_offset),
                            _ => (&mut q.color_env, &mut q.color_env_offset),
                        };
                        // Only what was edited, as the other value can differ between quads.
                        if new != old {
                            *env = new;
                        }
                        if offset != old_offset {
                            *time = offset;
                        }
                    });
                }
            }
        });
        ui.separator();
        // Each layer can have another image.
        let images = &self.doc.session.map().images;
        let mut sizes: HashMap<Id, (i64, i64)> = HashMap::new();
        for (layer, quads) in self.quad_layers() {
            let image = images.iter().find(|i| Some(i.id) == layer.props.image);
            let size = image.map(|i| (i.width as i64, i.height as i64));
            if let Some(size) = size.filter(|(w, h)| *w > 0 && *h > 0) {
                let selected = |id: &Id| self.canvas.quads.selected.contains(id);
                let quads = quads.iter().map(|q| q.id).filter(selected);
                sizes.extend(quads.map(|q| (q, size)));
            }
        }
        let full = Vec2::new(ui.available_width(), 0.0);
        let button = |ui: &mut Ui, text: &str, tooltip: &str| {
            let button = eframe::egui::Button::new(text).min_size(full);
            let response = ui.add(button);
            if response.hovered() {
                set_tooltip(ui.ctx(), tooltip);
            }
            if response.clicked() {
                ui.close();
            }
            response.clicked()
        };
        if button(ui, "Square", "Square the selected quads.") {
            self.change_quads("Square quads", |q| {
                let corners = rectangle(bounds(&q.points[..PIVOT]));
                q.points[..PIVOT].copy_from_slice(&corners);
            });
        }
        if button(ui, "Align", "Align coordinates of the quad points.") {
            self.change_quads("Align quads", |q| {
                for point in &mut q.points[1..PIVOT] {
                    *point = point.map(|v| v / 1000 * 1000);
                }
            });
        }
        if button(
            ui,
            "Center pivot",
            "Center the pivot of the selected quads.",
        ) {
            self.change_quads("Center pivot", |q| {
                let b = bounds(&q.points[..PIVOT]).map(i64::from);
                q.points[PIVOT] = [(b[0] + b[2]) / 2, (b[1] + b[3]) / 2].map(|v| v as i32);
            });
        }
        let tooltip = "Resize the selected quads based on the aspect ratio of the image.";
        if !sizes.is_empty() && button(ui, "Aspect ratio", tooltip) {
            self.change_quads("Aspect ratio", |q| {
                let Some((w, h)) = sizes.get(&q.id) else {
                    return;
                };
                let mut b = bounds(&q.points[..PIVOT]);
                let bottom = b[1] as i64 + (b[2] as i64 - b[0] as i64) * h / w;
                b[3] = bottom.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
                q.points[..PIVOT].copy_from_slice(&rectangle(b));
            });
        }
        if button(ui, "Slice", "Enable quad knife mode.") {
            self.canvas.quads.knife = Some(Knife {
                quad: quad.id,
                points: vec![],
            });
        }
        ui.separator();
        if button(ui, "Delete", "Delete the selected quads.") {
            self.delete_quads();
        }
    }

    fn edit_quad_corner(&mut self, ui: &mut Ui, quad: &Quad, corner: usize) {
        let corners = self.canvas.quads.corners;
        let label = "Edit corners";
        let chosen = move || (0..4).filter(move |i| corners[*i]);
        Grid::new("corner").num_columns(2).show(ui, |ui| {
            for (axis, name) in [(0, "Pos X"), (1, "Pos Y")] {
                ui.label(name);
                let old = quad.points[corner][axis] >> 10;
                let mut new = old;
                ui.add(DragValue::new(&mut new).range(-MAX_VALUE..=MAX_VALUE));
                if new != old {
                    self.change_quads(label, |q| {
                        for i in chosen() {
                            let value = &mut q.points[i][axis];
                            *value = ((*value >> 10) + new - old).saturating_mul(1024);
                        }
                    });
                }
                ui.end_row();
            }
            ui.label("Color");
            if let Some(color) = color_button(ui, quad.colors[corner]) {
                self.change_quads(label, |q| chosen().for_each(|i| q.colors[i] = color));
            }
            ui.end_row();
            for (axis, name) in [(0, "Tex U"), (1, "Tex V")] {
                ui.label(name);
                let old = quad.texcoords[corner][axis];
                let mut new = old;
                ui.add(DragValue::new(&mut new).range(-MAX_VALUE..=MAX_VALUE));
                if new != old {
                    self.change_quads(label, |q| {
                        for i in chosen() {
                            let value = &mut q.texcoords[i][axis];
                            *value = value.saturating_add(new.saturating_sub(old));
                        }
                    });
                }
                ui.end_row();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squares_are_centered_on_their_points() {
        for window in [[800.0, 450.0], [1366.0, 768.0], [3840.0, 2160.0]] {
            for size in [4.0, 5.0, 6.0, 18.0] {
                for i in 0..500 {
                    let point = [i * 7919, i * -3571];
                    let view = [-800.3, -4000.7, 9000.1, 9000.1 * window[1] / window[0]];
                    let start = square_at(point, view, window, size);
                    for axis in 0..2 {
                        let at = world(point)[axis] - view[axis];
                        let center = at / view[axis + 2] * window[axis];
                        assert_eq!(start[axis].fract(), 0.0);
                        assert!((start[axis] + size / 2.0 - center).abs() <= 0.51);
                    }
                }
            }
        }
    }

    #[test]
    fn scaling_keeps_the_proportions() {
        let corners = [[0, 0], [40, 0], [0, 20], [40, 20]];
        let twice = corners.map(|p| scale(p, [10, 10], 2.0));
        assert_eq!(twice, [[-10, -10], [70, -10], [-10, 30], [70, 30]]);
        assert_eq!(twice.map(|p| scale(p, [10, 10], 0.5)), corners);
        // Far away from the map, it stops instead of starting on the other side.
        assert_eq!(scale([i32::MAX, 0], [0, 0], 100.0), [i32::MAX, 0]);
    }

    #[test]
    fn scaling_snaps_an_edge_to_the_grid() {
        let square = [[-30, -30], [30, -30], [-30, 30], [30, 30], [0, 0]];
        assert_eq!(snap_factor(&square, 16.0, 1.0), 32.0 / 30.0);
        assert_eq!(snap_factor(&square, 16.0, 1.5), 48.0 / 30.0);
        // It never gets flat or turns around.
        assert_eq!(snap_factor(&square, 16.0, 0.02), 16.0 / 30.0);
        // Each edge has its own distance, and the closest one counts.
        let other = [[3, 5], [43, 5], [3, 25], [43, 25], [13, 15]];
        for factor in [0.3, 0.9, 1.3, 2.6, 7.7] {
            let snapped = snap_factor(&other, 16.0, factor);
            let edges = bounds(&other.map(|p| scale(p, other[PIVOT], snapped))[..PIVOT]);
            assert!(edges.iter().any(|e| e % 16 == 0), "{factor}: {edges:?}");
            assert!((snapped - factor).abs() < 8.1 / 30.0);
        }
        // Nothing can move.
        assert_eq!(snap_factor(&[[5, 5]; 5], 16.0, 1.5), 1.5);
    }

    #[test]
    fn transforming_the_brush_returns_to_the_start() {
        let mut quad = new_quad(Id(1), [32.0, 32.0]);
        quad.points[0] = [5, 9];
        for (how, times) in [(0, 2), (1, 2), (2, 4), (3, 4)] {
            let mut quads = vec![vec![quad], vec![]];
            transform(&mut quads, how, 1);
            assert_ne!(quads[0][0], quad);
            (1..times).for_each(|_| transform(&mut quads, how, 1));
            for (a, b) in quads[0][0].points.iter().zip(quad.points) {
                let close = |i: usize| (a[i] - b[i]).abs() <= 2;
                assert!(close(0) && close(1), "{how}: {a:?} {b:?}");
            }
        }
    }

    #[test]
    fn envelopes_with_other_channels_are_skipped() {
        let envelope = |channels| crate::envelopes::new_envelope(Id(channels as u64), channels);
        let map = Map {
            envelopes: vec![envelope(4), envelope(3), envelope(4)],
            ..Default::default()
        };
        assert_eq!(suitable_envelope(&map, -1, 0, 3), 1);
        assert_eq!(suitable_envelope(&map, 1, 2, 3), 1);
        assert_eq!(suitable_envelope(&map, 1, 0, 3), -1);
        assert_eq!(suitable_envelope(&map, 0, 1, 4), 2);
    }
}
