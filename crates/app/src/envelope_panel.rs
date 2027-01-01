//! The envelope editor below the map, with the same controls as DDNet's.

use crate::app::Editor;
use crate::canvas::outline;
use crate::envelopes::*;
use crate::keybinds::Bind;
use crate::motion::*;
use crate::widgets::*;
use ddmap::{Envelope, Id};
use eframe::egui::{
    Align2, Color32, Context, DragValue, FontId, Grid, Key, Mesh, Order, Painter, PointerButton,
    Popup, PopupCloseBehavior, Pos2, Rect, Response, Sense, Shape, Stroke, TextEdit, Ui, Vec2,
    pos2, style::StyleModifier, vec2,
};
use session::Op;
use session::check::is_envelope_used as is_used;

/// Squared distances in points: how close the mouse has to be to a point, and how far it has to
/// move before it drags.
const REACH: f32 = 200.0;
const DRAG_START: f32 = 20.0;
/// How close the mouse has to be to the line of the current time
const TIME_REACH: f32 = 20.0;
/// How close something has to be to snap
const SNAP: f32 = 6.0;
/// How high the times at the bottom are, where a click sets the current one
const RULER: f32 = 12.0;
/// How far lines of the grid are apart at least, for times and values
const GRID: [f64; 2] = [160.0, 40.0];
/// How much slower everything is dragged with Ctrl
const PRECISE: f32 = 0.05;
const COLORS: [Color32; 4] = [
    Color32::from_rgb(255, 51, 51),
    Color32::from_rgb(51, 255, 51),
    Color32::from_rgb(51, 51, 255),
    Color32::from_rgb(255, 255, 51),
];
const TIME_COLOR: Color32 = Color32::from_rgb(255, 255, 0);
/// Milliseconds and values between two lines of the grid
const TIME_STEPS: [f64; 15] = [
    1.0, 5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0, 1e3, 2e3, 5e3, 10e3, 15e3, 30e3, 60e3,
];
const VALUE_STEPS: [f64; 20] = [
    0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 160.0,
    320.0, 640.0, 1600.0, 3200.0,
];

/// An edit that lasts several frames, calculated from how everything was before
struct Edit {
    start: Envelope,
    offset: f64,
    by: [f64; 2],
}

#[derive(Default)]
enum Action {
    #[default]
    None,
    Pan,
    /// The button is down on a point, but the mouse has not moved yet.
    Press(Handle, Pos2),
    Move(Handle, Edit),
    /// Without a button, until the next click
    Scale(Edit),
    /// The time under the mouse, before it snaps
    Time(f64),
    /// Selecting an area, from this position
    Area(Pos2),
}

#[derive(Clone, Copy)]
enum Menu {
    Handle(Handle),
    Points,
    Curve(usize),
}

pub struct State {
    pub selected: Option<Id>,
    /// Nothing until it was calculated for the selected envelope
    view: Option<View>,
    active: [bool; 4],
    points: Vec<Selected>,
    /// A selected end of a line that shapes a bezier curve
    tangent: Option<Handle>,
    /// The size and so on of the next motion
    motion: Extent,
    action: Action,
    menu: Option<(Menu, Pos2)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            selected: None,
            view: None,
            active: [true; 4],
            points: vec![],
            tangent: None,
            motion: Extent::default(),
            action: Action::None,
            menu: None,
        }
    }
}

impl State {
    pub fn is_idle(&self) -> bool {
        !matches!(self.action, Action::Move(..) | Action::Scale(_))
    }

    /// Forgets what the mouse was doing.
    pub fn stop(&mut self) {
        (self.action, self.menu) = (Action::None, None);
    }

    pub fn select_envelope(&mut self, id: Option<Id>) {
        *self = Self {
            selected: id,
            active: self.active,
            motion: self.motion,
            ..Self::default()
        };
    }

    /// Shows the whole envelope if a point is outside of what can be seen.
    pub fn reveal(&mut self, time: i32, values: &[i32]) {
        let active = self.active;
        self.view = self.view.filter(|view| {
            let seen = |axis: usize, v: f64| {
                (0.0..=1.0).contains(&(view.offset[axis] + v / view.zoom[axis]))
            };
            let mut values = values.iter().zip(active).filter(|v| v.1);
            seen(0, time as f64 / 1000.0) && values.all(|v| seen(1, *v.0 as f64 / 1024.0))
        });
    }

    fn is_selected(&self, handle: Handle) -> bool {
        match handle.part {
            Part::Value => self.points.contains(&(handle.point, handle.channel)),
            _ => self.tangent == Some(handle),
        }
    }

    fn select(&mut self, handle: Handle, add: bool) {
        let point = (handle.point, handle.channel);
        if handle.part != Part::Value {
            (self.points, self.tangent) = (vec![], Some(handle));
        } else if add {
            self.tangent = None;
            self.toggle(point);
        } else {
            (self.points, self.tangent) = (vec![point], None);
        }
    }

    fn toggle(&mut self, point: Selected) {
        match self.points.iter().position(|p| *p == point) {
            Some(index) => drop(self.points.remove(index)),
            None => self.points.push(point),
        }
    }
}

fn channel_names(channels: i32) -> &'static [(&'static str, &'static str)] {
    match channels {
        1 => &[("V", "Volume of the envelope.")],
        3 => &[
            ("X", "X-axis of the envelope."),
            ("Y", "Y-axis of the envelope."),
            ("R", "Rotation of the envelope."),
        ],
        _ => &[
            ("R", "Red value of the envelope."),
            ("G", "Green value of the envelope."),
            ("B", "Blue value of the envelope."),
            ("A", "Alpha value of the envelope."),
        ],
    }
}

fn time_label(millis: f64, step: f64) -> String {
    let millis = millis.round() as i64;
    let (minutes, seconds, rest) = (millis / 60_000, millis / 1000 % 60, millis % 1000);
    match () {
        _ if step >= 60e3 => format!("{minutes}min"),
        _ if step >= 1e3 && minutes > 0 => format!("{minutes}:{seconds:02}min"),
        _ if step >= 1e3 => format!("{seconds}s"),
        _ if minutes > 0 => format!("{minutes}:{seconds:02}.{rest:03}min"),
        _ if seconds > 0 => format!("{seconds}.{rest:03}s"),
        _ => format!("{rest}ms"),
    }
}

/// The biggest step whose lines are not further apart than `distance`
fn grid_step(steps: &[f64], points_per_unit: f64, distance: f64) -> f64 {
    let fitting = steps.iter().rev().find(|s| *s * points_per_unit < distance);
    fitting.copied().unwrap_or(steps[0])
}

/// What is free of a drag: everything, or only the direction in which it went further
fn constrained(by: [f64; 2], per_point: [f64; 2], lock: bool) -> [f64; 2] {
    let way = [0, 1].map(|i| (by[i] / per_point[i]).abs());
    match lock {
        true if way[0] > way[1] => [by[0], 0.0],
        true => [0.0, by[1]],
        false => by,
    }
}

fn color_of(values: [f32; 4]) -> Color32 {
    let [r, g, b, a] = values.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Two shades of squares, as a background
pub fn checker(painter: &Painter, area: Rect, size: f32, shades: [u8; 2]) {
    let mut mesh = Mesh::default();
    mesh.add_colored_rect(area, Color32::from_gray(shades[0]));
    let columns = (area.width() / size).ceil() as i32;
    let rows = (area.height() / size).ceil() as i32;
    for (x, y) in (0..rows).flat_map(|y| (0..columns).map(move |x| (x, y))) {
        if (x + y) % 2 == 1 {
            let at = area.min + vec2(x as f32, y as f32) * size;
            let square = Rect::from_min_size(at, Vec2::splat(size)).intersect(area);
            mesh.add_colored_rect(square, Color32::from_gray(shades[1]));
        }
    }
    painter.add(Shape::mesh(mesh));
}

fn show_tooltip(painter: &Painter, area: Rect, at: Pos2, text: String) {
    let galley = painter.layout_no_wrap(text, FontId::proportional(10.0), Color32::WHITE);
    let size = galley.size() + Vec2::splat(10.0);
    let mut min = at + vec2(10.0, -size.y / 2.0);
    if min.x + size.x > area.right() - 5.0 {
        min.x = at.x - 10.0 - size.x;
    }
    let max = (area.max - size - Vec2::splat(5.0)).max(area.min + Vec2::splat(5.0));
    let rect = Rect::from_min_size(min.clamp(area.min + Vec2::splat(5.0), max), size);
    painter.rect_filled(rect, 3.0, Color32::from_black_alpha(160));
    painter.galley(rect.min + Vec2::splat(5.0), galley, Color32::WHITE);
}

fn square(center: Pos2, size: f32, scale: f32) -> Rect {
    let size = (size * scale).round() / scale;
    let min = snap(scale, center - Vec2::splat(size / 2.0));
    Rect::from_min_size(min, Vec2::splat(size))
}

fn triangle(mesh: &mut Mesh, rect: Rect, color: Color32) {
    let first = mesh.vertices.len() as u32;
    let top = pos2(rect.center().x, rect.top());
    for corner in [top, rect.right_bottom(), rect.left_bottom()] {
        mesh.colored_vertex(corner, color);
    }
    mesh.add_triangle(first, first + 1, first + 2);
}

impl Editor {
    fn edit_envelope(&mut self, label: &str, mut envelope: Envelope) {
        if let Some(before) = self.doc.session.map().envelope(envelope.id) {
            self.close_loop(before, &mut envelope);
        }
        self.set_envelope(label, envelope);
    }

    fn set_envelope(&mut self, label: &str, envelope: Envelope) {
        let op = Op::SetEnvelope(Box::new(envelope));
        self.doc.session.edit(label, op);
    }

    /// Keeps the end of a loop at its start, if that is wanted.
    pub fn close_loop(&self, before: &Envelope, new: &mut Envelope) {
        let is_edited = before.points != new.points;
        if self.settings.close_loops && is_edited && is_loop(before) {
            close_loop(before, new);
        }
    }

    /// Shows what is left if the whole envelope was moved to start at 0 again.
    fn follow(&mut self, offset: f64, moved: i32) {
        if let Some(view) = &mut self.doc.envelopes.view {
            view.offset[0] = offset + moved as f64 / 1000.0 / view.zoom[0];
        }
    }

    fn add_envelope(&mut self, channels: i32) {
        let id = self.doc.session.new_id();
        let index = self.doc.session.map().envelopes.len() as u32;
        let envelope = Box::new(new_envelope(id, channels));
        let op = Op::InsertEnvelope { index, envelope };
        if self.doc.session.edit("Add envelope", op) {
            self.doc.envelopes.select_envelope(Some(id));
        }
    }

    pub fn unused_envelopes(&self) -> Vec<Id> {
        let map = self.doc.session.map();
        let ids = map.envelopes.iter().map(|e| e.id);
        ids.filter(|id| !is_used(map, *id)).collect()
    }

    pub fn show_envelopes(&mut self, ui: &mut Ui, mut area: Rect) {
        let envelopes = &self.doc.session.map().envelopes;
        let state = &mut self.doc.envelopes;
        // It can be removed by undoing or by somebody else.
        let index = envelopes.iter().position(|e| Some(e.id) == state.selected);
        let index = match index {
            Some(index) => Some(index),
            None => {
                let first = envelopes.first().map(|e| e.id);
                state.select_envelope(first);
                first.map(|_| 0)
            }
        };
        let points = index.map_or(0, |i| envelopes[i].points.len());
        state.points.retain(|p| p.0 < points);
        state.tangent = state.tangent.filter(|t| t.point < points);

        let bar = area.cut_top(15.0).shrink(2.0);
        self.envelope_toolbar(ui, bar, index);
        let curve_bar = area.cut_top(15.0).shrink2(vec2(0.0, 2.0));
        // The toolbar may have changed what is selected.
        let selected = self.doc.envelopes.selected;
        let envelope = selected.and_then(|id| self.doc.session.map().envelope(id));
        let Some(envelope) = envelope.cloned() else {
            checker(&ui.painter_at(area), area, 32.0, [15, 19]);
            return;
        };
        let color_bar = (envelope.channels == 4).then(|| area.cut_top(20.0));
        let active = self.doc.envelopes.active;
        let view = self.doc.envelopes.view;
        self.doc.envelopes.view = Some(view.unwrap_or_else(|| View::fit(&envelope, active)));

        let response = ui.interact(area, ui.id().with("envelope"), Sense::click_and_drag());
        let hot = self.use_envelope(&response, area, &envelope);
        // Shows the result of the edit right away.
        let envelope = self.doc.session.map().envelope(envelope.id).cloned();
        let Some(envelope) = envelope else { return };
        self.draw_envelope(ui, area, &envelope, hot);
        if let Some(bar) = color_bar {
            self.draw_color_bar(ui, bar.shrink2(vec2(0.0, 2.0)), &envelope);
        }
        self.show_curves(ui, curve_bar, &envelope);
        self.envelope_menu(ui.ctx(), &envelope);
    }

    fn envelope_toolbar(&mut self, ui: &mut Ui, mut bar: Rect, index: Option<usize>) {
        use Corners::{All, Left, None as Middle, Right};
        let button = |rect: Rect, text, look, corners, tooltip| {
            let button = Button::new(text, look, tooltip).corners(corners).size(9.0);
            button.show(ui, rect, tooltip).clicked()
        };
        let normal = Look::Normal;
        let count = self.doc.session.map().envelopes.len();
        for (text, channels, tooltip) in [
            ("Sound+", 1, "Create a new sound envelope."),
            ("Color+", 4, "Create a new color envelope."),
            ("Pos.+", 3, "Create a new position envelope."),
        ] {
            if button(bar.cut_right(50.0), text, normal, All, tooltip) {
                self.add_envelope(channels);
            }
            bar.cut_right(5.0);
        }
        let selected = self.doc.envelopes.selected;
        if let (Some(index), Some(envelope)) = (index, selected) {
            bar.cut_right(5.0);
            let tooltip = "Delete this envelope.";
            if button(bar.cut_right(25.0), icon::XMARK, normal, All, tooltip) {
                let op = Op::RemoveEnvelope(envelope);
                self.doc.session.edit("Delete envelope", op);
                let envelopes = &self.doc.session.map().envelopes;
                let next = envelopes.get(index).or(envelopes.last()).map(|e| e.id);
                self.doc.envelopes.select_envelope(next);
            }
            bar.cut_right(5.0);
            let mut to = None;
            let look = Look::enabled(index + 1 < count);
            let tooltip = "Move this envelope to the right.";
            if button(bar.cut_right(25.0), "→", look, Right, tooltip) {
                to = Some(index + 1).filter(|i| *i < count);
            }
            let tooltip = "Move this envelope to the left.";
            let look = Look::enabled(index > 0);
            if button(bar.cut_right(25.0), "←", look, Left, tooltip) {
                to = index.checked_sub(1);
            }
            if let Some(to) = to {
                let index = to as u32;
                let op = Op::MoveEnvelope { envelope, index };
                self.doc.session.edit("Move envelope", op);
            }
            bar.cut_right(5.0);
            let axis = ui.input(|i| i.modifiers.shift) as usize;
            let tooltip = "[-] Zoom out horizontally, hold shift to zoom vertically.";
            let mut zoom = None;
            if button(bar.cut_right(20.0), icon::MINUS, normal, Right, tooltip) {
                zoom = Some(1.1);
            }
            let tooltip = "Reset zoom to default value.";
            if button(
                bar.cut_right(20.0),
                icon::MAGNIFIER,
                normal,
                Middle,
                tooltip,
            ) {
                self.doc.envelopes.view = None;
            }
            let tooltip = "[+] Zoom in horizontally, hold shift to zoom vertically.";
            if button(bar.cut_right(20.0), icon::PLUS, normal, Left, tooltip) {
                zoom = Some(1.0 / 1.1);
            }
            if let (Some(factor), Some(view)) = (zoom, &mut self.doc.envelopes.view) {
                view.zoom_by(axis, factor, 0.5);
            }
            bar.cut_right(7.0);
        }

        let step = |by: i32| {
            let index = index.unwrap_or(0) as i32 + by;
            (count > 0).then(|| index.rem_euclid(count as i32) as usize)
        };
        let look = Look::enabled(count > 0);
        let mut select = None;
        let tooltip = "Select previous envelope.";
        if button(bar.cut_left(15.0), icon::MINUS, look, Left, tooltip) {
            select = step(-1);
        }
        let number = bar.cut_left(30.0);
        let tooltip = "Select next envelope.";
        if button(bar.cut_left(15.0), icon::PLUS, look, Right, tooltip) {
            select = step(1);
        }
        // Drags through the envelopes, or takes a number after a click.
        let used = selected.is_some_and(|id| is_used(self.doc.session.map(), id));
        let color = match (count > 0, used) {
            (false, _) => Color32::from_white_alpha(127),
            (_, true) => Color32::from_rgba_unmultiplied(255, 178, 178, 127),
            (_, false) => Color32::from_rgba_unmultiplied(178, 255, 178, 127),
        };
        ui.painter().rect_filled(number, 0.0, color);
        let mut value = index.map_or(0, |i| i + 1);
        let old = value;
        ui.scope(|ui| {
            let widgets = &mut ui.visuals_mut().widgets;
            for state in [
                &mut widgets.inactive,
                &mut widgets.hovered,
                &mut widgets.active,
            ] {
                (state.bg_fill, state.weak_bg_fill) = (Color32::TRANSPARENT, Color32::TRANSPARENT);
            }
            ui.spacing_mut().button_padding = Vec2::ZERO;
            let drag = DragValue::new(&mut value)
                .range(count.min(1)..=count)
                .speed(0.1)
                .suffix(format!("/{count}"));
            let response = ui.put(number, drag);
            if response.hovered() {
                let text = match used {
                    true => "Select the envelope. This one is used.",
                    false => "Select the envelope. This one is not used.",
                };
                set_tooltip(ui.ctx(), text);
            }
        });
        if value != old {
            select = value.checked_sub(1);
        }
        if let Some(index) = select {
            let id = self.doc.session.map().envelopes.get(index).map(|e| e.id);
            self.doc.envelopes.select_envelope(id);
        }

        let selected = self.doc.envelopes.selected;
        let envelope = selected.and_then(|id| self.doc.session.map().envelope(id));
        let Some(envelope) = envelope.cloned() else {
            return;
        };
        bar.cut_left(15.0);
        let label = bar.cut_left(40.0);
        let font = FontId::proportional(10.0);
        let align = Align2::RIGHT_CENTER;
        let painter = ui.painter();
        painter.text(label.right_center(), align, "Name:", font, Color32::WHITE);
        bar.cut_left(3.0);
        let mut name = envelope.name.clone();
        // 31 bytes fit into the file.
        let edit = TextEdit::singleline(&mut name)
            .char_limit(31)
            .margin(vec2(3.0, 0.0))
            .vertical_align(eframe::egui::Align::Center);
        let response = ui.put(bar.cut_left(80.0), edit);
        if response.hovered() {
            set_tooltip(ui.ctx(), "The name of the selected envelope.");
        }
        if name != envelope.name {
            let channels = envelope.clone();
            self.edit_envelope("Rename envelope", Envelope { name, ..channels });
        }
        bar.cut_left(15.0);
        let names = channel_names(envelope.channels);
        for (i, (name, tooltip)) in names.iter().enumerate() {
            let corners = match i {
                _ if names.len() == 1 => All,
                0 => Left,
                _ if i + 1 == names.len() => Right,
                _ => Middle,
            };
            let color = match self.doc.envelopes.active[i] {
                true => COLORS[i],
                false => COLORS[i].lerp_to_gamma(Color32::BLACK, 0.5),
            };
            let button = Button::new(name, Look::Color(color), tooltip).corners(corners);
            let response = button.show(ui, bar.cut_left(15.0), ("channel", i));
            if response.clicked() {
                self.doc.envelopes.active[i] ^= true;
            }
        }
        bar.cut_left(15.0);
        let tooltip = "Insert a ready-made motion. It only replaces what it is about.";
        let button = Button::new("Motion", normal, tooltip)
            .corners(Left)
            .size(9.0);
        let button = button.show(ui, bar.cut_left(45.0), "motion");
        crate::panels::popup(&button, false, 110.0, |ui| self.motion_menu(ui, &envelope));
        let tooltip = "Loop, length, speed and direction of the envelope.";
        let button = Button::new("Timing", normal, tooltip)
            .corners(Right)
            .size(9.0);
        let button = button.show(ui, bar.cut_left(45.0), "timing");
        crate::panels::popup(&button, false, 110.0, |ui| self.timing_menu(ui, &envelope));
    }

    fn motion_menu(&mut self, ui: &mut Ui, envelope: &Envelope) {
        let shape = &mut self.doc.envelopes.motion;
        Grid::new("motion").num_columns(2).show(ui, |ui| {
            let mut field = |name: &str, value: &mut f32, range, speed, unit| {
                ui.label(name);
                let field = DragValue::new(value).range(range).speed(speed);
                ui.add(field.max_decimals(2).suffix(unit));
                ui.end_row();
            };
            field("Time", &mut shape.seconds, 0.1..=600.0, 0.02, " s");
            if envelope.channels == 3 {
                field("Size", &mut shape.size, -1000.0..=1000.0, 0.05, " tiles");
                field("Angle", &mut shape.angle, -360.0..=360.0, 0.5, "°");
            }
        });
        ui.separator();
        let shape = *shape;
        ui.vertical_centered_justified(|ui| {
            for (motion, name, tooltip, channels) in MOTIONS {
                if !channels.contains(&envelope.channels) {
                    continue;
                }
                let button = ui.button(name);
                if button.hovered() {
                    set_tooltip(ui.ctx(), tooltip);
                }
                if button.clicked() {
                    self.replace_points(name, motion.apply(envelope, shape));
                }
            }
        });
    }

    fn timing_menu(&mut self, ui: &mut Ui, envelope: &Envelope) {
        let is_closed = envelope.points.len() < 2 || is_loop(envelope);
        let was_closed = self.settings.close_loops && is_closed;
        let mut close = was_closed;
        let response = checkbox(ui, &mut close, "Seamless loop");
        if response.hovered() {
            set_tooltip(ui.ctx(), "Keep the last point the same as the first one.");
        }
        if close != was_closed {
            self.settings.close_loops = close;
            if close {
                self.replace_points("Close loop", into_loop(envelope));
            }
        }
        let old = end(envelope);
        ui.horizontal(|ui| {
            ui.label("Length");
            let mut seconds = old as f64 / 1000.0;
            let field = DragValue::new(&mut seconds).range(0.01..=1_000_000.0);
            let field = ui.add_enabled(old > 0, field.speed(0.02).max_decimals(3).suffix(" s"));
            if field.hovered() {
                set_tooltip(
                    ui.ctx(),
                    "Make everything slower or faster, to take this long.",
                );
            }
            if field.changed() {
                let length = (seconds * 1000.0).round() as i32;
                self.edit_envelope("Change length", stretch(envelope, length));
            }
        });
        ui.separator();
        let mut new = None;
        ui.vertical_centered_justified(|ui| {
            let mut button = |name: &'static str, tooltip, change: &dyn Fn() -> Envelope| {
                let button = ui.button(name);
                if button.hovered() {
                    set_tooltip(ui.ctx(), tooltip);
                }
                if button.clicked() {
                    new = Some((name, change()));
                }
            };
            let tooltip =
                "Move the points in time, so that the speed is the same everywhere. Breaks stay.";
            button("Constant speed", tooltip, &|| constant_speed(envelope));
            button("Reverse", "Play it backwards.", &|| reverse(envelope));
            if envelope.channels == 3 {
                let tooltip = "Mirror the movement horizontally.";
                button("Mirror X", tooltip, &|| mirror(envelope, 0));
                let tooltip = "Mirror the movement vertically.";
                button("Mirror Y", tooltip, &|| mirror(envelope, 1));
            }
        });
        if let Some((label, new)) = new {
            self.replace_points(label, new);
        }
    }

    /// Changes most of an envelope, and shows all of it.
    fn replace_points(&mut self, label: &str, mut new: Envelope) {
        if self.settings.close_loops {
            new = into_loop(&new);
        }
        let state = &mut self.doc.envelopes;
        (state.points, state.tangent, state.view) = (vec![], None, None);
        self.set_envelope(label, new);
    }

    /// Everything the mouse does in the graph. Returns what is below it.
    fn use_envelope(
        &mut self,
        response: &Response,
        area: Rect,
        envelope: &Envelope,
    ) -> Option<Handle> {
        let ctx = &response.ctx;
        let mouse = ctx.pointer_latest_pos()?;
        let (modifiers, delta, pressed, down) = ctx.input(|i| {
            let p = &i.pointer;
            (
                i.modifiers,
                p.delta(),
                p.primary_pressed(),
                p.primary_down(),
            )
        });
        let typing = ctx.wants_keyboard_input();
        let hovered = response.hovered();
        let view = self.doc.envelopes.view?;
        let active = self.doc.envelopes.active;
        let shown = [area.left(), area.right()].map(|x| view.at(area, pos2(x, 0.0))[0] * 1000.0);
        let shown = shown.map(|t| t as i32);

        let mut hot = None;
        let mut nearest = REACH;
        for handle in handles(envelope, active).filter(|_| hovered) {
            if let Some((time, value)) = position(envelope, handle) {
                let at = view.screen(area, time as f64 / 1000.0, value as f64 / 1024.0);
                // The last one is on top. Unused tangents are at the same place as their point.
                if at.distance_sq(mouse) <= nearest {
                    (hot, nearest) = (Some(handle), at.distance_sq(mouse));
                }
            }
        }
        let on_time = hovered && hot.is_none() && !self.doc.animate && {
            let times = self.shown_times(envelope);
            let near = |t: f64| (view.screen(area, t / 1000.0, 0.0).x - mouse.x).abs() < TIME_REACH;
            times.into_iter().any(near)
        };

        let speed = if modifiers.command { PRECISE } else { 1.0 };
        // In milliseconds and 1/1024 of a value
        let moved = |delta: Vec2| {
            [
                (delta.x * speed / area.width()) as f64 * view.zoom[0] * 1000.0,
                (-delta.y * speed / area.height()) as f64 * view.zoom[1] * 1024.0,
            ]
        };
        let axis = if modifiers.shift { 0 } else { 1 };
        let free = self.settings.free_points;
        let snaps = self.settings.snap_points && !modifiers.alt && !modifiers.command;
        // Milliseconds and 1/1024 of a value for each point on the screen
        let per_point = moved(vec2(1.0, -1.0)).map(|v| v / speed as f64);
        let edit = |by| Edit {
            start: envelope.clone(),
            offset: view.offset[0],
            by,
        };
        match std::mem::take(&mut self.doc.envelopes.action) {
            Action::None => self.start_action(response, mouse, hot, on_time, edit),
            Action::Pan => {
                // A drag of the response only starts after the mouse moved a bit.
                let middle = ctx.input(|i| i.pointer.middle_down());
                if middle || (down && modifiers.command) {
                    if let Some(view) = &mut self.doc.envelopes.view {
                        view.offset[0] += (delta.x / area.width()) as f64;
                        view.offset[1] -= (delta.y / area.height()) as f64;
                    }
                    self.doc.envelopes.action = Action::Pan;
                }
            }
            Action::Press(handle, from) => {
                hot = Some(handle);
                if !down {
                    self.doc.envelopes.select(handle, modifiers.shift);
                } else if from.distance_sq(mouse) > DRAG_START {
                    if !self.doc.envelopes.is_selected(handle) {
                        self.doc.envelopes.select(handle, false);
                    }
                    self.doc.session.begin_group("Move envelope points");
                    // Without this, it would stay behind the mouse.
                    let mut by = moved(mouse - from);
                    if handle.part == Part::Value && !free {
                        by[1 - axis] = 0.0;
                    }
                    self.doc.envelopes.action = Action::Move(handle, edit(by));
                } else {
                    self.doc.envelopes.action = Action::Press(handle, from);
                }
            }
            Action::Move(handle, mut edit) => {
                hot = Some(handle);
                let by = moved(delta);
                let (new, offset) = if handle.part == Part::Value {
                    for i in (0..2).filter(|i| free || *i == axis) {
                        edit.by[i] += by[i];
                    }
                    let points = &self.doc.envelopes.points;
                    // The limits are for the way of the mouse, and snapping comes on top.
                    let limited = move_points(&edit.start, points, &mut edit.by, shown);
                    let mut by = constrained(edit.by, per_point, free && modifiers.shift);
                    if snaps {
                        by = self.snapped(&edit.start, handle, by, per_point);
                    }
                    match by == edit.by {
                        true => limited,
                        false => move_points(&edit.start, points, &mut by, shown),
                    }
                } else {
                    (0..2).for_each(|i| edit.by[i] += by[i]);
                    (move_tangent(&edit.start, handle, edit.by), 0)
                };
                self.follow(edit.offset, offset);
                self.continue_edit("Move envelope points", &edit.start, new);
                if down {
                    self.doc.envelopes.action = Action::Move(handle, edit);
                } else {
                    self.doc.session.end_group();
                }
            }
            Action::Scale(mut edit) => {
                let screen = ctx.screen_rect().size();
                let by = [delta.x / screen.x, -delta.y / screen.y];
                edit.by[axis] += (by[axis] * speed) as f64 * 10.0;
                let points = &self.doc.envelopes.points;
                let (new, offset) =
                    scale_points(&edit.start, points, &mut edit.by, modifiers.alt, shown);
                self.follow(edit.offset, offset);
                let cancel = ctx.input(|i| {
                    i.key_pressed(Key::Escape) || i.pointer.button_pressed(PointerButton::Secondary)
                });
                if cancel {
                    self.follow(edit.offset, 0);
                    self.doc.session.cancel_group();
                } else {
                    self.continue_edit("Scale envelope points", &edit.start, new);
                    if pressed {
                        self.doc.session.end_group();
                    } else {
                        self.doc.envelopes.action = Action::Scale(edit);
                    }
                }
                let text = "Press shift to scale the time. Press alt to scale along midpoint. Press ctrl to be more precise.";
                set_tooltip(ctx, text);
                return None;
            }
            Action::Time(time) => {
                let time = time + moved(delta)[0];
                let by = match snaps {
                    true => self.snap_time(envelope, time, per_point[0], &[]),
                    false => 0.0,
                };
                self.doc.millis = (time + by).max(0.0);
                if down {
                    self.doc.envelopes.action = Action::Time(time);
                }
            }
            Action::Area(from) => {
                if down {
                    self.doc.envelopes.action = Action::Area(from);
                } else {
                    let rect = Rect::from_two_pos(from, mouse);
                    let state = &mut self.doc.envelopes;
                    if !modifiers.shift {
                        (state.points, state.tangent) = (vec![], None);
                    }
                    for handle in handles(envelope, active).filter(|h| h.part == Part::Value) {
                        let (time, value) = position(envelope, handle).unwrap_or_default();
                        let at = view.screen(area, time as f64 / 1000.0, value as f64 / 1024.0);
                        if rect.contains(at) {
                            state.toggle((handle.point, handle.channel));
                        }
                    }
                }
            }
        }
        if hovered {
            let on_ruler = mouse.y > area.bottom() - RULER;
            let double_click = response.double_clicked() && hot.is_none() && !on_time && !on_ruler;
            if double_click && !modifiers.command {
                let time = (view.at(area, mouse)[0] * 1000.0).round() as i32;
                if let Some((new, offset)) = add_point(envelope, time) {
                    (self.doc.envelopes.points, self.doc.envelopes.tangent) = (vec![], None);
                    self.follow(view.offset[0], offset);
                    self.edit_envelope("Add envelope point", new);
                }
            }
            if response.secondary_clicked() {
                if let Some(handle) = hot {
                    self.right_click(handle, mouse, modifiers.shift, envelope);
                }
            }
            self.zoom_envelope(response, area, mouse, typing);
            if !typing && self.doc.envelopes.is_idle() {
                let time = view.at(area, mouse)[0] * 1000.0;
                let by = match self.settings.snap_points && !modifiers.alt {
                    true => self.snap_time(envelope, time, per_point[0], &[]),
                    false => 0.0,
                };
                self.point_keys(envelope, (time + by).round() as i32);
            }
            let text = match hot.map(|h| h.part) {
                Some(Part::Value) if free => {
                    "Left mouse to drag. Ctrl: precise, shift: one direction, alt: ignore grid. Shift+right click to delete."
                }
                Some(Part::Value) => {
                    "Envelope point. Left mouse to drag. Hold ctrl to be more precise. Hold shift to alter time. Shift+right click to delete."
                }
                None if on_ruler => "Click to go to this time.",
                Some(_) => {
                    "Bezier tangent. Left mouse to drag. Hold ctrl to be more precise. Shift+right click to reset."
                }
                None if on_time => {
                    "Timebar. Press left-click to drag. Hold ctrl to be more precise."
                }
                None => {
                    "Double click to create a new point. Use shift to change the zoom axis. Press S to scale selected envelope points."
                }
            };
            set_tooltip(ctx, text);
        }
        hot
    }

    /// How far a time has to move to snap. `ignored` are points that move along.
    fn snap_time(
        &self,
        envelope: &Envelope,
        time: f64,
        per_point: f64,
        ignored: &[Selected],
    ) -> f64 {
        let step = grid_step(&TIME_STEPS, 1.0 / per_point, GRID[0]);
        let points = envelope.points.iter().enumerate();
        let points = points.filter(|(i, _)| !ignored.iter().any(|p| p.0 == *i));
        let targets = points.map(|(_, p)| p.time as f64);
        let targets = targets.chain([(time / step).round() * step]);
        // While the time itself is dragged, nothing else moves.
        let times = match ignored.is_empty() {
            true => vec![],
            false => self.shown_times(envelope),
        };
        snap_by(time, targets.chain(times), SNAP as f64 * per_point)
    }

    /// Lets the point under the mouse snap to the grid, to other points, and to where it was in the
    /// direction in which it hardly moves.
    fn snapped(
        &self,
        start: &Envelope,
        handle: Handle,
        mut by: [f64; 2],
        per_point: [f64; 2],
    ) -> [f64; 2] {
        let Some((time, value)) = position(start, handle) else {
            return by;
        };
        let way = [0, 1].map(|i| (by[i] / per_point[i]).abs());
        let stays = |i: usize| by[i] == 0.0 || (way[i] <= SNAP as f64 && way[1 - i] > 2.0 * way[i]);
        let stays = [stays(0), stays(1)];
        let points = &self.doc.envelopes.points;
        let now = [time as f64 + by[0], value as f64 + by[1]];
        by[0] = match stays[0] {
            true => 0.0,
            false => by[0] + self.snap_time(start, now[0], per_point[0], points),
        };
        // The steps are for whole values.
        let step = grid_step(&VALUE_STEPS, 1024.0 / per_point[1], GRID[1]) * 1024.0;
        let c = handle.channel;
        let others = start.points.iter().enumerate();
        let others = others.filter(|(i, _)| !points.contains(&(*i, c)));
        let targets = others.map(|(_, p)| p.values[c] as f64);
        let targets = targets.chain([(now[1] / step).round() * step]);
        by[1] = match stays[1] {
            true => 0.0,
            false => by[1] + snap_by(now[1], targets, SNAP as f64 * per_point[1]),
        };
        by
    }

    /// Copies, inserts and deletes points.
    fn point_keys(&mut self, envelope: &Envelope, time: i32) {
        if self.pressed(Bind::CopyPoints) {
            self.copy_points(envelope);
        }
        if self.pressed(Bind::PastePoints) && !self.copied_points.is_empty() {
            let (new, selected) = paste_points(envelope, &self.copied_points, time);
            self.edit_envelope("Insert envelope points", new);
            (self.doc.envelopes.points, self.doc.envelopes.tangent) = (selected, None);
        }
        if self.pressed(Bind::DeletePoints) {
            self.delete_points(envelope);
        }
    }

    fn copy_points(&mut self, envelope: &Envelope) {
        let copied = copy_points(envelope, &self.doc.envelopes.points);
        if copied.is_empty() {
            return;
        }
        self.copied_points = copied;
        // Windows only tells about Ctrl+V if there is a text. Tests keep what the user has copied.
        if cfg!(not(feature = "script")) {
            self.ctx.copy_text("Envelope points".into());
        }
    }

    fn delete_points(&mut self, envelope: &Envelope) {
        let points = std::mem::take(&mut self.doc.envelopes.points);
        if !points.is_empty() {
            self.doc.envelopes.tangent = None;
            self.edit_envelope("Delete envelope points", delete_points(envelope, &points));
        }
    }

    /// Without this, only moving the mouse back would be a change that others cannot see.
    fn continue_edit(&mut self, label: &str, start: &Envelope, mut new: Envelope) {
        self.close_loop(start, &mut new);
        if self.doc.session.map().envelope(new.id) != Some(&new) {
            self.edit_envelope(label, new);
        }
    }

    fn start_action(
        &mut self,
        response: &Response,
        mouse: Pos2,
        hot: Option<Handle>,
        on_time: bool,
        edit: impl Fn([f64; 2]) -> Edit,
    ) {
        if !response.hovered() {
            return;
        }
        let ctx = &response.ctx;
        let on_ruler = mouse.y > response.rect.bottom() - RULER;
        let (modifiers, pressed, middle, scale) = ctx.input(|i| {
            let middle = i.pointer.button_pressed(PointerButton::Middle);
            let scale = self.settings.keys.pressed_with_any(i, Bind::ScalePoints);
            (i.modifiers, i.pointer.primary_pressed(), middle, scale)
        });
        self.doc.envelopes.action = match hot {
            _ if middle || (pressed && modifiers.command && hot.is_none() && !on_time) => {
                Action::Pan
            }
            _ if scale && !ctx.wants_keyboard_input() && !self.doc.envelopes.points.is_empty() => {
                self.doc.session.begin_group("Scale envelope points");
                Action::Scale(edit([1.0; 2]))
            }
            _ if !pressed => Action::None,
            Some(handle) => Action::Press(handle, mouse),
            None if on_ruler => {
                self.doc.animate = false;
                let view = self.doc.envelopes.view;
                let time = view.map_or(0.0, |v| v.at(response.rect, mouse)[0] * 1000.0);
                Action::Time(time)
            }
            None if on_time => Action::Time(self.doc.millis),
            None => Action::Area(mouse),
        };
    }

    fn right_click(&mut self, handle: Handle, mouse: Pos2, remove: bool, envelope: &Envelope) {
        let state = &mut self.doc.envelopes;
        if remove && handle.part == Part::Value {
            return self.delete_point(handle.point, envelope);
        }
        if !state.is_selected(handle) || handle.part != Part::Value {
            state.select(handle, false);
        }
        if remove {
            return self.reset_tangent(handle, envelope);
        }
        let menu = match state.points.len() {
            0 | 1 => Menu::Handle(handle),
            _ => Menu::Points,
        };
        state.menu = Some((menu, mouse));
    }

    fn delete_point(&mut self, point: usize, envelope: &Envelope) {
        let state = &mut self.doc.envelopes;
        state.points.retain(|p| p.0 != point);
        for selected in state.points.iter_mut().filter(|p| p.0 > point) {
            selected.0 -= 1;
        }
        state.tangent = None;
        let mut new = envelope.clone();
        new.points.remove(point);
        self.edit_envelope("Delete envelope point", new);
    }

    fn reset_tangent(&mut self, handle: Handle, envelope: &Envelope) {
        let point = &envelope.points[handle.point];
        let new = place(envelope, handle, point.time, point.values[handle.channel]);
        self.edit_envelope("Reset tangent", new);
    }

    fn zoom_envelope(&mut self, response: &Response, area: Rect, mouse: Pos2, typing: bool) {
        let ctx = &response.ctx;
        let shift = ctx.input(|i| i.modifiers.shift);
        let keys = &self.settings.keys;
        let pressed = |bind| !typing && ctx.input(|i| keys.pressed_with_any(i, bind));
        let mut steps = wheel(ctx);
        if pressed(Bind::ZoomOut) {
            steps -= 1.0;
        }
        if pressed(Bind::ZoomIn) {
            steps += 1.0;
        }
        let anchor = [
            (mouse.x - area.left()) / area.width(),
            (area.bottom() - mouse.y) / area.height(),
        ];
        let anchor = match self.settings.zoom_to_cursor {
            true => anchor,
            false => [0.5; 2],
        };
        if let (Some(view), true) = (&mut self.doc.envelopes.view, steps != 0.0) {
            let axis = shift as usize;
            view.zoom_by(axis, 1.1f64.powf(-steps as f64), anchor[axis] as f64);
        }
    }

    /// The current time, and where that is in an envelope that has started again
    fn shown_times(&self, envelope: &Envelope) -> Vec<f64> {
        let (time, end) = (self.doc.millis, end(envelope) as f64);
        match end > 0.0 && time > end && !self.holds(envelope) {
            true => vec![time, time % end],
            false => vec![time],
        }
    }

    fn draw_envelope(&self, ui: &Ui, area: Rect, envelope: &Envelope, hot: Option<Handle>) {
        let state = &self.doc.envelopes;
        let Some(view) = state.view else { return };
        let painter = ui.painter_at(area);
        let scale = ui.ctx().pixels_per_point();
        let pixel = 1.0 / scale;
        let dark = ui.visuals().dark_mode;
        checker(&painter, area, 32.0, if dark { [8, 11] } else { [15, 19] });
        let font = FontId::proportional(8.0);
        let faint = Color32::from_white_alpha(102);
        let line = Color32::from_white_alpha(51);
        let vertical = |x: f32, width: f32, color| {
            let min = snap(scale, pos2(x - width / 2.0, area.top()));
            let rect = Rect::from_min_size(min, vec2(width, area.height()));
            painter.rect_filled(rect, 0.0, color);
        };
        let [left, bottom] = view.at(area, area.left_bottom());
        let [right, top] = view.at(area, area.right_top());

        let step = grid_step(&VALUE_STEPS, area.height() as f64 / view.zoom[1], GRID[1]);
        for i in (bottom / step).floor() as i64..=(top / step).ceil() as i64 {
            let value = i as f64 * step;
            let y = view.screen(area, 0.0, value).y;
            let min = snap(scale, pos2(area.left(), y - pixel / 2.0));
            let rect = Rect::from_min_size(min, vec2(area.width(), pixel));
            painter.rect_filled(rect, 0.0, line);
            let text = match step >= 1.0 {
                true => format!("{value}"),
                false => format!("{value:.3}"),
            };
            let at = pos2(area.left() + 1.0, y);
            painter.text(at, Align2::LEFT_BOTTOM, text, font.clone(), faint);
        }
        for time in self.shown_times(envelope) {
            let busy = matches!(state.action, Action::Time(_));
            let color = TIME_COLOR.gamma_multiply(if busy { 0.8 } else { 0.5 });
            let width = (1.5 * scale).round().max(1.0) / scale;
            vertical(view.screen(area, time / 1000.0, 0.0).x, width, color);
        }
        let per_millisecond = area.width() as f64 / view.zoom[0] / 1000.0;
        let step = grid_step(&TIME_STEPS, per_millisecond, GRID[0]);
        let steps = |time: f64| time * 1000.0 / step;
        for i in steps(left).floor() as i64..=steps(right).ceil() as i64 {
            let time = i as f64 * step;
            let x = view.screen(area, time / 1000.0, 0.0).x;
            vertical(x, pixel, line);
            if time >= 0.0 {
                let at = pos2(x + 1.0, area.bottom());
                let text = time_label(time, step);
                painter.text(at, Align2::LEFT_BOTTOM, text, font.clone(), faint);
            }
        }

        let step = 1.0 / per_millisecond / scale as f64;
        let line = polyline(envelope, left * 1000.0, right * 1000.0, step * 2.0);
        for channel in 0..envelope.channels as usize {
            let color = match state.active[channel] {
                true => COLORS[channel],
                false => COLORS[channel].lerp_to_gamma(Color32::BLACK, 0.5),
            };
            let at = |(time, values): &(f64, [f32; 4])| {
                view.screen(area, time / 1000.0, values[channel] as f64)
            };
            let points = line.iter().map(at).collect();
            painter.add(Shape::line(points, Stroke::new(pixel, color)));
        }

        // Before the start and after the end
        let shade = Color32::from_black_alpha(127);
        let start = view.screen(area, 0.0, 0.0).x;
        let end = view.screen(area, end(envelope) as f64 / 1000.0, 0.0).x;
        if start > area.left() {
            painter.rect_filled(area.with_max_x(start.min(area.right())), 0.0, shade);
        }
        if end < area.right() {
            painter.rect_filled(area.with_min_x(end.max(area.left())), 0.0, shade);
        }

        let at = |handle| {
            let (time, value) = position(envelope, handle)?;
            Some(view.screen(area, time as f64 / 1000.0, value as f64 / 1024.0))
        };
        let color = |handle: Handle| COLORS[handle.channel];
        let mut mesh = Mesh::default();
        let near = area.expand(5.0);
        for handle in handles(envelope, state.active) {
            let Some(center) = at(handle) else { continue };
            let selected = state.is_selected(handle);
            if handle.part != Part::Value {
                let part = Part::Value;
                let from = at(Handle { part, ..handle }).unwrap_or(center);
                let color = if selected {
                    Color32::WHITE
                } else {
                    color(handle)
                };
                let stroke = Stroke::new(pixel, color.gamma_multiply(0.4));
                painter.line_segment([from, center], stroke);
            }
            if !near.contains(center) {
                continue;
            }
            let rect = square(center, 4.0, scale);
            let border = rect.expand(line_width(scale));
            let color = match hot == Some(handle) {
                true => Color32::WHITE,
                false => color(handle),
            };
            if handle.part == Part::Value {
                if selected {
                    mesh.add_colored_rect(border, Color32::WHITE);
                }
                mesh.add_colored_rect(rect, color);
            } else {
                if selected {
                    triangle(&mut mesh, border, Color32::WHITE);
                }
                triangle(&mut mesh, rect, color);
            }
        }
        painter.add(Shape::mesh(mesh));

        let mouse = ui.ctx().pointer_latest_pos().unwrap_or_default();
        match &state.action {
            Action::Area(from) => {
                outline(&painter, Rect::from_two_pos(*from, mouse), Color32::WHITE);
            }
            Action::Time(_) => {
                let x = view.screen(area, self.doc.millis / 1000.0, 0.0).x;
                let text = format!("{:.3}s", self.doc.millis / 1000.0);
                show_tooltip(&painter, area, pos2(x, mouse.y), text);
            }
            Action::Scale(edit) => {
                let text = format!("Time ×{:.3}\nValue ×{:.3}", edit.by[0], edit.by[1]);
                show_tooltip(&painter, area, mouse, text);
            }
            Action::Move(handle, _) => {
                let Some(center) = at(*handle) else { return };
                let text = self.moved_values(ui, envelope, *handle);
                show_tooltip(&painter, area, center, text);
            }
            _ => {}
        }
    }

    /// Time or values of the point that is moved
    fn moved_values(&self, ui: &Ui, envelope: &Envelope, handle: Handle) -> String {
        let point = &envelope.points[handle.point];
        let (time, value) = position(envelope, handle).unwrap_or_default();
        if handle.part != Part::Value {
            let time = (time - point.time) as f64 / 1000.0;
            let value = (value - point.values[handle.channel]) as f64 / 1024.0;
            return format!("{time:.3}s  {value:.3}");
        }
        let seconds = format!("{:.3}s", time as f64 / 1000.0);
        let free = self.settings.free_points;
        if !free && ui.input(|i| i.modifiers.shift) {
            return seconds;
        }
        let names = channel_names(envelope.channels).iter().enumerate();
        let selected = names.filter(|(c, _)| {
            let points = &self.doc.envelopes.points;
            points.contains(&(handle.point, *c))
        });
        let lines = selected.map(|(c, (name, _))| {
            let value = point.values[c] as f64 / 1024.0;
            format!("{name}  {value:.3}")
        });
        let lines = free.then_some(seconds).into_iter().chain(lines);
        lines.collect::<Vec<_>>().join("\n")
    }

    fn draw_color_bar(&self, ui: &Ui, bar: Rect, envelope: &Envelope) {
        let (Some(view), [first, .., last]) = (self.doc.envelopes.view, &envelope.points[..])
        else {
            return;
        };
        let x = |millis: f64| view.screen(bar, millis / 1000.0, 0.0).x;
        let scale = ui.ctx().pixels_per_point();
        let (left, right) = (x(first.time as f64), x(last.time as f64));
        let left = left.max(bar.left());
        let right = right.min(bar.right());
        if left >= right {
            return;
        }
        let shown = Rect::from_min_max(
            snap(scale, pos2(left, bar.top())),
            snap(scale, pos2(right, bar.bottom())),
        );
        let painter = ui.painter_at(shown);
        checker(&painter, shown, bar.height() / 2.0, [153, 186]);
        let mut mesh = Mesh::default();
        let [from, to] = [left, right].map(|x| view.at(bar, pos2(x, 0.0))[0] * 1000.0);
        let step = (to - from) / (right - left) as f64 * 4.0;
        // The end would already be the start again.
        let line = polyline(envelope, from, to.min(end(envelope) as f64 - 0.01), step);
        for pair in line.windows(2) {
            let [a, b] = [0, 1].map(|i| (x(pair[i].0), color_of(pair[i].1)));
            let index = mesh.vertices.len() as u32;
            for (x, color) in [a, b] {
                mesh.colored_vertex(pos2(x, shown.top()), color);
                mesh.colored_vertex(pos2(x, shown.bottom()), color);
            }
            mesh.add_triangle(index, index + 1, index + 2);
            mesh.add_triangle(index + 1, index + 2, index + 3);
        }
        painter.add(Shape::mesh(mesh));
        outline(&painter, shown, Color32::from_gray(178));
    }

    /// The buttons above the graph, one between each two points
    fn show_curves(&mut self, ui: &Ui, bar: Rect, envelope: &Envelope) {
        let Some(view) = self.doc.envelopes.view else {
            return;
        };
        for (i, pair) in envelope.points.windows(2).enumerate() {
            let middle = (pair[0].time as f64 + pair[1].time as f64) / 2000.0;
            let center = pos2(view.screen(bar, middle, 0.0).x, bar.center().y);
            let rect = Rect::from_center_size(center, Vec2::splat(bar.height()));
            if !bar.contains_rect(rect) {
                continue;
            }
            let curve = pair[0].curve;
            let names = ["N", "L", "S", "F", "M", "B"];
            let name = usize::try_from(curve).ok().and_then(|c| names.get(c));
            let tooltip = "Switch curve type (N = step, L = linear, S = slow, F = fast, M = smooth, B = bezier).";
            let button = Button::new(name.copied().unwrap_or("!?"), Look::Normal, tooltip);
            let response = button.show(ui, rect, ("curve", i));
            if response.clicked() {
                let step = if ui.input(|i| i.modifiers.shift) {
                    -1
                } else {
                    1
                };
                let curve = (curve as i64 + step).rem_euclid(CURVES.len() as i64) as i32;
                self.set_curve(envelope, i, curve);
            }
            if response.secondary_clicked() {
                let at = ui.ctx().pointer_latest_pos().unwrap_or(center);
                self.doc.envelopes.menu = Some((Menu::Curve(i), at));
            }
        }
    }

    fn set_curve(&mut self, envelope: &Envelope, point: usize, curve: i32) {
        let mut new = envelope.clone();
        new.points[point].curve = curve;
        self.edit_envelope("Change curve", new);
    }

    fn envelope_menu(&mut self, ctx: &Context, envelope: &Envelope) {
        let Some((menu, at)) = self.doc.envelopes.menu else {
            return;
        };
        // Clicks in the color picker are outside of this popup, but must not close it.
        let clicked = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.latest_pos())?);
        let layer = clicked.and_then(|pos| ctx.layer_id_at(pos));
        let outside = layer.is_some_and(|l| l.order == Order::Background);
        let point = match menu {
            Menu::Handle(handle) => handle.point,
            Menu::Curve(point) => point + 1,
            Menu::Points => 0,
        };
        if outside || point >= envelope.points.len() {
            self.doc.envelopes.menu = None;
            return;
        }
        let mut open = true;
        let layer = eframe::egui::LayerId::background();
        let id = eframe::egui::Id::new("envelope menu");
        Popup::new(id, ctx.clone(), at, layer)
            .style(StyleModifier::default())
            .close_behavior(PopupCloseBehavior::IgnoreClicks)
            .open_bool(&mut open)
            .show(|ui| match menu {
                Menu::Handle(handle) => {
                    ui.set_width(130.0);
                    self.edit_handle(ui, handle, envelope);
                }
                Menu::Points => {
                    ui.set_width(150.0);
                    self.points_menu(ui, envelope);
                }
                Menu::Curve(point) => {
                    ui.set_width(70.0);
                    let current = envelope.points[point].curve;
                    for (curve, name) in CURVES.iter().enumerate() {
                        if ui.choice(current == curve as i32, *name).clicked() {
                            self.set_curve(envelope, point, curve as i32);
                            ui.close();
                        }
                    }
                }
            });
        if !open {
            self.doc.envelopes.menu = None;
        }
    }

    /// What can be done with several points
    fn points_menu(&mut self, ui: &mut Ui, envelope: &Envelope) {
        let points = self.doc.envelopes.points.clone();
        let mut new = None;
        let button = |ui: &mut Ui, name: &str| {
            let button = eframe::egui::Button::new(name).min_size(vec2(70.0, 0.0));
            ui.add(button).clicked()
        };
        Grid::new("points").num_columns(2).show(ui, |ui| {
            ui.label("Curve");
            ui.label("Project onto");
            ui.end_row();
            for (curve, name) in CURVES.iter().enumerate() {
                if button(ui, name) {
                    new = Some(("Change curves", set_curves(envelope, &points, curve as i32)));
                }
                // Bezier curves need more than two points.
                if curve < 5 && ui.push_id("onto", |ui| button(ui, name)).inner {
                    new = Some(("Project points", project(envelope, &points, curve as i32)));
                }
                ui.end_row();
            }
        });
        if let Some((label, new)) = new {
            self.edit_envelope(label, new);
            ui.close();
        }
        ui.separator();
        ui.vertical_centered_justified(|ui| {
            if ui.button("Copy").clicked() {
                self.copy_points(envelope);
                ui.close();
            }
            let repeat = ui.button("Repeat");
            if repeat.hovered() {
                set_tooltip(ui.ctx(), "Insert the same points again after the last one.");
            }
            if repeat.clicked() {
                if let Some((new, selected)) = repeat_points(envelope, &points) {
                    self.edit_envelope("Repeat envelope points", new);
                    self.doc.envelopes.points = selected;
                }
                ui.close();
            }
            if ui.button("Delete").clicked() {
                self.delete_points(envelope);
                ui.close();
            }
        });
    }

    fn edit_handle(&mut self, ui: &mut Ui, handle: Handle, envelope: &Envelope) {
        let Some((old_time, old_value)) = position(envelope, handle) else {
            return ui.close();
        };
        let is_point = handle.part == Part::Value;
        let (mut time, mut value) = (old_time as f64 / 1000.0, old_value as f64 / 1024.0);
        Grid::new("handle").num_columns(2).show(ui, |ui| {
            if is_point && envelope.channels == 4 {
                ui.label("Color");
                let values = envelope.points[handle.point].values;
                let old = values.map(|v| (v.clamp(0, 1024) * 255 + 512) / 1024);
                if let Some(color) = crate::quads::color_button(ui, old) {
                    let mut new = envelope.clone();
                    // Channels that stay the same keep their exact value.
                    for c in (0..4).filter(|c| color[*c] != old[*c]) {
                        new.points[handle.point].values[c] = (color[c] * 1024 + 127) / 255;
                    }
                    self.edit_envelope("Edit envelope color", new);
                }
                ui.end_row();
            }
            ui.label("Value");
            ui.add(DragValue::new(&mut value).speed(0.01).max_decimals(3));
            ui.end_row();
            ui.label("Time (in s)");
            // The first point is always at the start.
            let movable = !is_point || handle.point > 0;
            let drag = DragValue::new(&mut time).speed(0.01).max_decimals(3);
            ui.add_enabled(movable, drag);
            ui.end_row();
        });
        let new = [time * 1000.0, value * 1024.0].map(|v| v.round() as i32);
        if new != [old_time, old_value] {
            let new = place(envelope, handle, new[0], new[1]);
            self.edit_envelope("Edit envelope point", new);
        }
        ui.separator();
        let text = if is_point { "Delete" } else { "Reset" };
        if ui.button(text).clicked() {
            match is_point {
                true => self.delete_point(handle.point, envelope),
                false => self.reset_tangent(handle, envelope),
            }
            ui.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddmap::{LayerContent, Map};

    #[test]
    fn times_are_as_exact_as_the_grid() {
        for (millis, step, text) in [
            (250.0, 250.0, "250ms"),
            (1250.0, 250.0, "1.250s"),
            (61_250.0, 250.0, "1:01.250min"),
            (15e3, 5e3, "15s"),
            (75e3, 5e3, "1:15min"),
            (120e3, 60e3, "2min"),
        ] {
            assert_eq!(time_label(millis, step), text);
        }
        assert_eq!(grid_step(&TIME_STEPS, 0.8, 160.0), 100.0);
        assert_eq!(grid_step(&TIME_STEPS, 1e6, 160.0), 1.0);
    }

    #[test]
    fn shift_keeps_the_longer_direction() {
        // 10 ms and 100 of a value are one point on the screen each.
        let constrained = |by, lock| constrained(by, [10.0, 100.0], lock);
        assert_eq!(constrained([50.0, 200.0], true), [50.0, 0.0]);
        assert_eq!(constrained([-50.0, -900.0], true), [0.0, -900.0]);
        assert_eq!(constrained([50.0, 200.0], false), [50.0, 200.0]);
    }

    #[test]
    fn deselecting_and_selecting_points() {
        let mut state = State::default();
        let point = |point, part| Handle {
            part,
            point,
            channel: 0,
        };
        state.select(point(1, Part::Value), false);
        state.select(point(2, Part::Value), true);
        assert_eq!(state.points, [(1, 0), (2, 0)]);
        state.select(point(1, Part::Value), true);
        assert_eq!(state.points, [(2, 0)]);
        state.select(point(1, Part::In), false);
        assert!(state.points.is_empty() && state.is_selected(point(1, Part::In)));
    }

    #[test]
    fn all_references_make_an_envelope_used() {
        let mut map = Map::default_map();
        map.envelopes = (100..103).map(|i| new_envelope(Id(i), 3)).collect();
        let LayerContent::Quads(quads) = &mut map.groups[0].layers[0].content else {
            panic!("the default map has a quad");
        };
        (quads[0].pos_env, quads[0].color_env) = (Some(Id(100)), Some(Id(101)));
        let used: Vec<bool> = (100..103).map(|i| is_used(&map, Id(i))).collect();
        assert_eq!(used, [true, true, false]);
    }
}
