//! Record mode: quads are moved and turned on the map at the current time, and their envelopes get
//! the points for it. Without an envelope, they get a new one.

use super::*;
use crate::envelopes::{end, held, new_envelope, set_key, wrapped};
use crate::motion::is_loop;
use crate::paths::moved;

/// Degrees between the angles that a quad snaps to with Shift
const ANGLES: f32 = 15.0;
const POSITION: i32 = 3;
const COLOR: i32 = 4;

#[derive(Default)]
enum Drag {
    #[default]
    None,
    Press(Handle, Pos2),
    /// Where the pivot was, in the selected layer
    Move(Vec<Key>, Point),
    /// Around a position in the world. The other numbers are degrees: how far it was turned, and
    /// where the mouse was. Without one, the mouse moves sideways until the next click.
    Turn(Vec<Key>, [f32; 2], f32, Option<f32>),
    Area([f32; 2]),
}

/// An envelope before it was changed, and which values it had at which of its times
struct Key {
    envelope: Envelope,
    time: i32,
    values: [i32; 4],
}

#[derive(Default)]
pub struct State {
    drag: Drag,
    menu: Option<(Id, Pos2)>,
    /// Whether the time stood still while recording in the last frame
    was_still: bool,
}

impl State {
    pub fn is_idle(&self) -> bool {
        matches!(self.drag, Drag::None)
    }

    pub fn is_busy(&self) -> bool {
        self.menu.is_some()
    }
}

/// From -180 to 180 degrees
fn shortest(angle: f32) -> f32 {
    (angle + 180.0).rem_euclid(360.0) - 180.0
}

fn angle_to(from: [f32; 2], to: [f32; 2]) -> f32 {
    (to[1] - from[1]).atan2(to[0] - from[0]).to_degrees()
}

fn link(quad: &Quad, channels: i32) -> (Option<Id>, i32) {
    match channels {
        POSITION => (quad.pos_env, quad.pos_env_offset),
        _ => (quad.color_env, quad.color_env_offset),
    }
}

impl Editor {
    pub fn toggle_recording(&mut self) {
        self.recording ^= true;
        if self.recording {
            self.quad_brush.clear();
            self.panel = crate::app::Panel::Envelopes;
            self.show_recorded();
        }
    }

    /// Whether the mouse moves quads at the current time
    pub fn is_recording(&self) -> bool {
        self.recording && self.quads().is_some()
    }

    /// Whether envelopes wait at their end instead of starting again. Otherwise, a quad would jump
    /// back as soon as it has a point at the current time.
    pub fn holds_envelopes(&self) -> bool {
        let still = !self.doc.animate && self.play.is_none();
        self.is_recording() && still
    }

    /// A seamless loop never gets longer on the map, so it can just go on.
    pub fn holds(&self, envelope: &Envelope) -> bool {
        let goes_on = self.settings.close_loops && is_loop(envelope);
        self.holds_envelopes() && !goes_on
    }

    /// After playing, the time can be far behind the end of the envelope. New points belong to what
    /// is seen and must not make it longer.
    pub fn update_recording(&mut self) {
        let is_still = self.holds_envelopes();
        let was_still = std::mem::replace(&mut self.canvas.quads.record.was_still, is_still);
        if !is_still || was_still {
            return;
        }
        let quad = self.selected_quads().next();
        let (id, offset) = match quad {
            Some(quad) => link(quad, POSITION),
            None => (self.doc.envelopes.selected, 0),
        };
        let envelope = id.and_then(|id| self.doc.session.map().envelope(id));
        if let Some(envelope) = envelope {
            self.doc.millis = wrapped(self.doc.millis, offset, end(envelope));
        }
    }

    /// The graph is about what was selected on the map.
    fn show_recorded(&mut self) {
        let envelope = self.selected_quads().find_map(|q| q.pos_env);
        if envelope.is_some() && self.doc.envelopes.selected != envelope {
            self.doc.envelopes.select_envelope(envelope);
        }
    }

    /// The quad as it is at the current time
    fn posed(&self, quad: &Quad) -> Quad {
        let values = self.values_of(quad, POSITION).unwrap_or_default().1;
        let point = EnvPoint {
            values,
            ..Default::default()
        };
        moved(quad, &point, 1.0)
    }

    /// The time in an envelope of a quad, and its values there
    fn values_of(&self, quad: &Quad, channels: i32) -> Option<(i32, [i32; 4])> {
        let (id, offset) = link(quad, channels);
        let envelope = self.doc.session.map().envelope(id?)?;
        let time = (self.doc.millis + offset as f64).max(0.0);
        let holds = self.holds(envelope);
        let values = match holds {
            true => held(envelope, time)?,
            false => envelope.eval(time)?,
        };
        let values = values.map(|v| (v * 1024.0).round() as i32);
        let time = match holds {
            true => time,
            false => wrapped(time, 0, end(envelope)),
        };
        Some((time.round() as i32, values))
    }

    /// The envelopes of all selected quads. Those without one get a new one, which they share.
    fn recorded(&mut self, channels: i32) -> Vec<Key> {
        let missing = |q: &Quad| {
            let id = link(q, channels).0;
            id.is_none_or(|id| self.doc.session.map().envelope(id).is_none())
        };
        let found = self.selected_quads().any(missing);
        if found {
            let missing: HashSet<Id> = {
                let quads = self.selected_quads().filter(|q| missing(q));
                quads.map(|q| q.id).collect()
            };
            let id = self.doc.session.new_id();
            let index = self.doc.session.map().envelopes.len() as u32;
            let mut envelope = new_envelope(id, channels);
            if !self.settings.close_loops {
                envelope.points.truncate(1);
            }
            let envelope = Box::new(envelope);
            let mut ops = self.per_layer(|layer, mut quads| {
                quads.retain(|q| missing.contains(&q.id));
                for quad in &mut quads {
                    let (envelope, offset) = match channels {
                        POSITION => (&mut quad.pos_env, &mut quad.pos_env_offset),
                        _ => (&mut quad.color_env, &mut quad.color_env_offset),
                    };
                    (*envelope, *offset) = (Some(id), 0);
                }
                Op::SetQuads { layer, quads }
            });
            ops.retain(|op| !matches!(op, Op::SetQuads { quads, .. } if quads.is_empty()));
            ops.insert(0, Op::InsertEnvelope { index, envelope });
            self.doc.session.edit_all("Record", ops);
        }
        let mut keys: Vec<Key> = vec![];
        for quad in self.selected_quads() {
            let id = link(quad, channels).0;
            if keys.iter().any(|k| Some(k.envelope.id) == id) {
                continue;
            }
            let envelope = id.and_then(|id| self.doc.session.map().envelope(id));
            if let (Some(envelope), Some((time, values))) =
                (envelope, self.values_of(quad, channels))
            {
                keys.push(Key {
                    envelope: envelope.clone(),
                    time,
                    values,
                });
            }
        }
        keys
    }

    /// Gives the envelopes a point at the current time.
    fn record(&mut self, keys: &[Key], change: impl Fn([i32; 4]) -> [i32; 4]) {
        let ops = keys.iter().map(|key| {
            let mut new = set_key(&key.envelope, key.time, change(key.values));
            self.close_loop(&key.envelope, &mut new);
            Op::SetEnvelope(Box::new(new))
        });
        let ops: Vec<Op> = ops.collect();
        let is_new = |op: &Op| match op {
            Op::SetEnvelope(e) => self.doc.session.map().envelope(e.id) != Some(e),
            _ => true,
        };
        if ops.iter().any(is_new) {
            self.doc.session.edit_all("Record", ops);
        }
        let shown = self.doc.envelopes.selected;
        if let Some(key) = keys.iter().find(|k| Some(k.envelope.id) == shown) {
            let values = change(key.values);
            let channels = key.envelope.channels as usize;
            self.doc.envelopes.reveal(key.time, &values[..channels]);
        }
    }

    /// Starts to move or to turn what is selected.
    fn start_recording(&mut self) -> Vec<Key> {
        self.doc.animate = false;
        self.update_recording();
        self.doc.session.begin_group("Record");
        let keys = self.recorded(POSITION);
        self.show_recorded();
        keys
    }

    /// Pivots of all quads, and the corners of those that are selected
    fn recorded_handle_at(&self, t: &Transform, mouse: Pos2) -> Option<Handle> {
        let at = t.world(mouse);
        let mut best = REACH * t.scale() * t.scale();
        let mut found = None;
        for (_, offset, quad) in self.placed_quads() {
            let selected = self.canvas.quads.selected.contains(&quad.id);
            let posed = self.posed(quad);
            let points = if selected { 0..5 } else { PIVOT..5 };
            for i in points {
                let [x, y] = world(add(posed.points[i], offset));
                let distance = (x - at[0]).powi(2) + (y - at[1]).powi(2);
                // Pivots come last, and win at the same place.
                if distance <= best {
                    best = distance;
                    found = Some((quad.id, i));
                }
            }
        }
        found
    }

    /// Where the pivot of a quad is now, in the selected layer
    fn recorded_pivot(&self, id: Id) -> Option<Point> {
        let (_, offset, quad) = self.placed_quads().find(|q| q.2.id == id)?;
        Some(add(self.posed(quad).points[PIVOT], offset))
    }

    pub fn use_recording(&mut self, response: &Response, t: &Transform, typing: bool) {
        let ctx = &response.ctx;
        let Some(mouse) = ctx.pointer_latest_pos() else {
            return;
        };
        let at = t.world(mouse);
        let (modifiers, pressed, down, secondary, motion) = ctx.input(|i| {
            let p = &i.pointer;
            let raw = p.motion().map(|m| m / i.pixels_per_point);
            (
                i.modifiers,
                p.primary_pressed(),
                p.primary_down(),
                p.secondary_pressed(),
                raw.unwrap_or(p.delta()),
            )
        });
        let inside = crate::widgets::is_free(response);
        let state = &mut self.canvas.quads;
        if state.record.menu.is_some() {
            let layer = ctx.layer_id_at(mouse);
            let on_map = layer.is_none_or(|l| l.order == Order::Background);
            if ((pressed || secondary) && on_map)
                || ctx.input(|i| i.key_pressed(eframe::egui::Key::Escape))
            {
                state.record.menu = None;
            }
            state.hot = None;
            return;
        }
        let adds = !typing && self.pressed(Bind::AddQuad);
        self.add_quad(response, t, adds.then_some(at));
        let drag = std::mem::take(&mut self.canvas.quads.record.drag);
        let next = match drag {
            Drag::None => {
                let free = inside && self.canvas.is_idle();
                let hot = free.then(|| self.recorded_handle_at(t, mouse)).flatten();
                self.canvas.quads.hot = hot;
                let turns = !typing && self.pressed(Bind::RotateQuads);
                let first = self.selected_quads().next().map(|q| q.id);
                if let (true, true, Some(first)) = (turns, free, first) {
                    let keys = self.start_recording();
                    let center = self.recorded_pivot(first).map(world);
                    Drag::Turn(keys, center.unwrap_or(at), 0.0, None)
                } else if let (true, false, Some(handle)) =
                    (free && secondary, modifiers.command, hot)
                {
                    if !self.canvas.quads.selected.contains(&handle.0) {
                        self.canvas.quads.select((handle.0, PIVOT));
                    }
                    self.show_recorded();
                    self.canvas.quads.record.menu = Some((handle.0, mouse));
                    Drag::None
                } else if free && pressed && !modifiers.command {
                    match hot {
                        Some(handle) => Drag::Press(handle, mouse),
                        None => Drag::Area(at),
                    }
                } else {
                    Drag::None
                }
            }
            Drag::Press((quad, _), _) if !down => {
                match modifiers.shift {
                    true => self.canvas.quads.toggle((quad, PIVOT)),
                    false => self.canvas.quads.select((quad, PIVOT)),
                }
                self.show_recorded();
                Drag::None
            }
            Drag::Press(handle, start) if start.distance_sq(mouse) > DRAG_START => {
                if !self.canvas.quads.selected.contains(&handle.0) {
                    self.canvas.quads.select((handle.0, PIVOT));
                }
                let keys = self.start_recording();
                match self.recorded_pivot(handle.0) {
                    Some(pivot) if handle.1 == PIVOT => Drag::Move(keys, pivot),
                    Some(pivot) => {
                        let center = world(pivot);
                        Drag::Turn(keys, center, 0.0, Some(angle_to(center, t.world(start))))
                    }
                    None => Drag::None,
                }
            }
            Drag::Press(..) => drag,
            Drag::Move(keys, origin) => {
                let mut by = sub(fixed(self.on_grid(at, modifiers.alt)), origin);
                if modifiers.shift {
                    let vertical = by[0].unsigned_abs() < by[1].unsigned_abs();
                    by[!vertical as usize] = 0;
                }
                self.record(&keys, |[x, y, r, c]| {
                    [x.saturating_add(by[0]), y.saturating_add(by[1]), r, c]
                });
                let text = "Hold shift to keep alignment on one axis. Hold alt to ignore grid.";
                set_tooltip(ctx, text);
                Drag::Move(keys, origin)
            }
            Drag::Turn(keys, center, mut angle, last) => {
                let slow = if modifiers.shift { 0.05 } else { 1.0 };
                let now = last.map(|last| {
                    let now = angle_to(center, at);
                    angle += shortest(now - last);
                    now
                });
                if last.is_none() {
                    angle += (motion.x * slow * 0.002).to_degrees();
                }
                let snaps = last.is_some() && modifiers.shift;
                self.record(&keys, |[x, y, r, c]| {
                    let mut turned = r as f32 / 1024.0 + angle;
                    if snaps {
                        turned = (turned / ANGLES).round() * ANGLES;
                    }
                    [x, y, (turned * 1024.0).round() as i32, c]
                });
                let help = match last {
                    Some(_) => "Hold shift for steps of 15°.",
                    None => {
                        "Move the mouse sideways, slower with shift. Left click to finish, right click to cancel."
                    }
                };
                set_tooltip(ctx, &format!("Rotated by {angle:.1}°. {help}"));
                if secondary && last.is_none() {
                    self.doc.session.cancel_group();
                    Drag::None
                } else if pressed && last.is_none() {
                    self.doc.session.end_group();
                    Drag::None
                } else {
                    Drag::Turn(keys, center, angle, now)
                }
            }
            Drag::Area(start) if !down => {
                let [min, max] = [0, 1].map(|end| {
                    [0, 1].map(|i| match end {
                        0 => start[i].min(at[i]),
                        _ => start[i].max(at[i]),
                    })
                });
                let inside = |p: [f32; 2]| (0..2).all(|i| p[i] > min[i] && p[i] < max[i]);
                let quads = self.placed_quads();
                let quads =
                    quads.map(|(_, offset, q)| (q.id, add(self.posed(q).points[PIVOT], offset)));
                let found = quads.filter(|q| inside(world(q.1))).map(|q| q.0);
                let found: HashSet<Id> = found.collect();
                match modifiers.shift {
                    true => self.canvas.quads.selected.extend(found),
                    false => self.canvas.quads.selected = found,
                }
                self.show_recorded();
                Drag::None
            }
            Drag::Area(_) => drag,
        };
        let by_button = matches!(next, Drag::Move(..) | Drag::Turn(_, _, _, Some(_)));
        self.canvas.quads.record.drag = match by_button && !down {
            true => {
                self.doc.session.end_group();
                Drag::None
            }
            false => next,
        };
    }

    pub fn draw_recording(&self, painter: &Painter, t: &Transform) {
        let state = &self.canvas.quads;
        let scale = painter.pixels_per_point();
        let size = Vec2::splat((HANDLE * scale).round() / scale);
        let border = line_width(scale);
        let visible = painter.clip_rect().expand(HANDLE);
        let mut mesh = Mesh::default();
        let mut square = |point: Point, outlined: bool, color| {
            let corner = snap(scale, t.screen(world(point)) - size / 2.0);
            let rect = Rect::from_min_size(corner, size);
            if visible.contains(corner) {
                if outlined {
                    mesh.add_colored_rect(rect.expand(border), Color32::BLACK);
                }
                mesh.add_colored_rect(rect, color);
            }
        };
        let mut quads: Vec<_> = self.placed_quads().collect();
        quads.sort_by_key(|q| state.selected.contains(&q.2.id));
        let hot = match state.record.drag {
            Drag::Press(handle, _) => Some(handle),
            _ => state.hot,
        };
        for (_, offset, quad) in quads {
            let selected = state.selected.contains(&quad.id);
            let posed = self.posed(quad).points.map(|p| add(p, offset));
            if selected {
                let edge = [0, 1, 3, 2, 0].map(|i| t.screen(world(posed[i])));
                painter.add(Shape::line(
                    edge.into(),
                    Stroke::new(border, Color32::WHITE),
                ));
                for corner in &posed[..PIVOT] {
                    square(*corner, true, Color32::from_rgb(0, 255, 255));
                }
            }
            let color = match selected {
                true => Color32::from_rgb(255, 0, 255),
                false => Color32::from_rgb(0, 255, 0),
            };
            square(posed[PIVOT], selected, color);
            if let Some((_, i)) = hot.filter(|h| h.0 == quad.id) {
                square(posed[i], false, Color32::WHITE);
            }
        }
        painter.add(Shape::mesh(mesh));
        if let (Drag::Area(from), Some(mouse)) =
            (&state.record.drag, painter.ctx().pointer_latest_pos())
        {
            let area = Rect::from_two_pos(t.screen(*from), mouse);
            outline(painter, area, Color32::WHITE);
        }
        if let (Some((_, point)), true) = (state.hot, state.record.is_idle()) {
            let text = match point {
                PIVOT => "Left mouse button to move at this time. Right click for options.",
                _ => "Left mouse button to rotate at this time. Right click for options.",
            };
            set_tooltip(painter.ctx(), text);
        }
    }

    /// The popup with the values of a quad at the current time
    pub fn recording_menu(&mut self) {
        let Some((id, at)) = self.canvas.quads.record.menu else {
            return;
        };
        let quad = self.selected_quads().find(|q| q.id == id).copied();
        let Some(quad) = quad.filter(|_| self.is_recording()) else {
            self.canvas.quads.record.menu = None;
            return;
        };
        let mut open = true;
        let layer = eframe::egui::LayerId::background();
        Popup::new(WidgetId::new("recording"), self.ctx.clone(), at, layer)
            .style(StyleModifier::default())
            .close_behavior(PopupCloseBehavior::IgnoreClicks)
            .open_bool(&mut open)
            .show(|ui| {
                ui.set_width(130.0);
                self.edit_recorded(ui, &quad);
            });
        if !open {
            self.canvas.quads.record.menu = None;
        }
    }

    fn edit_recorded(&mut self, ui: &mut Ui, quad: &Quad) {
        let position = self.values_of(quad, POSITION);
        let old = position.unwrap_or_default().1;
        let mut new = old;
        let mut color = None;
        Grid::new("recorded").num_columns(2).show(ui, |ui| {
            for (i, name) in ["X", "Y", "Rotation"].into_iter().enumerate() {
                ui.label(name);
                let mut value = old[i] as f64 / 1024.0;
                let field = DragValue::new(&mut value).speed(1.0).max_decimals(3);
                if ui.add(field).changed() {
                    new[i] = (value * 1024.0).round() as i32;
                }
                ui.end_row();
            }
            ui.label("Color");
            let values = self.values_of(quad, COLOR).map_or([1024; 4], |v| v.1);
            let shown = values.map(|v| (v.clamp(0, 1024) * 255 + 512) / 1024);
            if let Some(new) = color_button(ui, shown) {
                // What stays the same keeps its exact value.
                color = Some(std::array::from_fn(|c| match new[c] == shown[c] {
                    true => values[c],
                    false => (new[c] * 1024 + 127) / 255,
                }));
            }
            ui.end_row();
        });
        if new != old {
            let by: [i32; 4] = std::array::from_fn(|i| new[i].saturating_sub(old[i]));
            let keys = self.recorded(POSITION);
            self.record(&keys, |values| {
                std::array::from_fn(|i| values[i].saturating_add(by[i]))
            });
            self.show_recorded();
        }
        if let Some(color) = color {
            let keys = self.recorded(COLOR);
            self.record(&keys, |_| color);
        }
        ui.separator();
        let envelope = quad
            .pos_env
            .and_then(|id| self.doc.session.map().envelope(id));
        let here = envelope.zip(position).and_then(|(e, (time, _))| {
            let index = e.points.iter().position(|p| p.time == time)?;
            Some((e.clone(), index))
        });
        ui.vertical_centered_justified(|ui| match here {
            Some((mut envelope, index)) => {
                // An envelope always starts somewhere.
                let can_delete = index > 0;
                if ui
                    .add_enabled(can_delete, eframe::egui::Button::new("Delete point"))
                    .clicked()
                {
                    envelope.points.remove(index);
                    let op = Op::SetEnvelope(Box::new(envelope));
                    self.doc.session.edit("Delete envelope point", op);
                    ui.close();
                }
            }
            None => {
                let button = ui.button("Add point");
                if button.hovered() {
                    set_tooltip(ui.ctx(), "Stay here until this time.");
                }
                if button.clicked() {
                    let keys = self.recorded(POSITION);
                    self.record(&keys, |values| values);
                    self.show_recorded();
                    ui.close();
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_goes_the_short_way() {
        assert_eq!(shortest(350.0), -10.0);
        assert_eq!(shortest(-190.0), 170.0);
        assert_eq!(angle_to([0.0; 2], [0.0, 5.0]), 90.0);
        // Across the jump from 180 to -180 degrees
        let steps = [170.0, 179.0, -175.0, -160.0f32];
        let turned: f32 = steps.windows(2).map(|s| shortest(s[1] - s[0])).sum();
        assert!((turned - 30.0).abs() < 1e-3);
    }
}
