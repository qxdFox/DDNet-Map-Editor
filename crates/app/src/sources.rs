//! Placing the sources of sounds in the map, with the same controls as DDNet.

use crate::app::Editor;
use crate::canvas::{TILE, Transform, outline};
use crate::keybinds::Bind;
use crate::quads::choose_envelope;
use crate::widgets::{checkbox, set_tooltip, snap};
use ddmap::*;
use eframe::egui::{
    Color32, DragValue, Grid, Id as WidgetId, Key, Order, Painter, Popup, PopupCloseBehavior, Pos2,
    Rect, Response, Ui, Vec2, pos2, style::StyleModifier,
};
use session::Op;

/// How close the mouse has to be to a source, as a squared distance in points
const REACH: f32 = 500.0;
/// The square at the position of a source, and its symbol, in points
const HANDLE: f32 = 5.0;
const SYMBOL: f32 = 32.0;
const MAX_VALUE: i32 = 1_000_000;
const RECTANGLE: i32 = 0;
const CIRCLE: i32 = 1;

#[derive(Default)]
enum Drag {
    #[default]
    None,
    Move(Id),
    /// Selecting an area, from this world position
    Area([f32; 2]),
}

#[derive(Default)]
pub struct State {
    layer: Option<Id>,
    hot: Option<Id>,
    drag: Drag,
    menu: Option<(Id, Pos2)>,
    /// The button for a new source was clicked.
    pub add: bool,
}

impl State {
    /// Whether the next click on the map belongs to a popup
    pub fn is_busy(&self) -> bool {
        self.menu.is_some()
    }

    pub fn is_idle(&self) -> bool {
        matches!(self.drag, Drag::None)
    }

    pub fn stop_pointing(&mut self) {
        self.hot = None;
    }
}

fn fixed(position: [f32; 2]) -> [i32; 2] {
    position.map(|v| (v * 1024.0) as i32)
}

fn world(position: [i32; 2]) -> [f32; 2] {
    position.map(|v| v as f32 / 1024.0)
}

fn shift(source: SoundSource, offset: [i32; 2]) -> SoundSource {
    let position = [0, 1].map(|i| source.position[i].saturating_add(offset[i]));
    SoundSource { position, ..source }
}

fn new_source(id: Id, position: [f32; 2]) -> SoundSource {
    SoundSource {
        id,
        position: fixed(position.map(f32::trunc)),
        looped: 1,
        pan: 1,
        delay: 0,
        falloff: 80,
        pos_env: None,
        pos_env_offset: 0,
        sound_env: None,
        sound_env_offset: 0,
        shape: [CIRCLE, 1500, 0],
    }
}

/// The shape of a source. Files can contain any number for it.
fn kind(source: &SoundSource) -> i32 {
    source.shape[0].rem_euclid(2)
}

fn placed(sources: &[SoundSource], offset: [i32; 2]) -> Vec<SoundSource> {
    sources.iter().map(|s| shift(*s, offset)).collect()
}

fn minus(a: [i32; 2], b: [i32; 2]) -> [i32; 2] {
    [0, 1].map(|i| a[i].saturating_sub(b[i]))
}

/// The sources whose position is in an area, relative to its corner
fn grab(sources: &[SoundSource], a: [f32; 2], b: [f32; 2]) -> Vec<SoundSource> {
    let min = [0, 1].map(|i| a[i].min(b[i]));
    let max = [0, 1].map(|i| a[i].max(b[i]));
    let inside = |s: &&SoundSource| {
        let at = world(s.position);
        (0..2).all(|i| at[i] > min[i] && at[i] < max[i])
    };
    let offset = fixed(min).map(|v| v.saturating_neg());
    let sources = sources.iter().filter(inside);
    sources.map(|s| shift(*s, offset)).collect()
}

/// The area that a source can be heard in, and where it is not yet quieter
fn draw_shape(painter: &Painter, t: &Transform, source: &SoundSource, at: [f32; 2]) {
    let color = Color32::from_rgba_unmultiplied(153, 204, 255, 102);
    let center = t.screen(at);
    let falloff = source.falloff.clamp(0, 255) as f32 / 255.0;
    for size in [1.0, falloff] {
        if size <= 0.0 {
            continue;
        }
        if kind(source) == CIRCLE {
            let radius = source.shape[1].max(0) as f32 * size / t.scale();
            painter.circle_filled(center, radius, color);
        } else {
            let area = world([source.shape[1].max(0), source.shape[2].max(0)]);
            let area = Vec2::from(area) * size / t.scale();
            painter.rect_filled(Rect::from_center_size(center, area), 0.0, color);
        }
    }
}

impl Editor {
    pub fn sources(&self) -> Option<&[SoundSource]> {
        match &self.selected_layer()?.content {
            LayerContent::Sounds { sources, .. } => Some(sources),
            _ => None,
        }
    }

    /// The sound layers that are edited together
    fn source_layers(&self) -> Vec<(Id, &[SoundSource])> {
        if self.sources().is_none() {
            return vec![];
        }
        let map = self.doc.session.map();
        let layers = self.doc.selected_layers().into_iter();
        let layers = layers.filter_map(|id| match &map.layer(id)?.content {
            LayerContent::Sounds { sources, .. } => Some((id, &sources[..])),
            _ => None,
        });
        layers.collect()
    }

    /// All of them where they are seen in the selected layer
    fn placed_sources(&self) -> Vec<SoundSource> {
        let layers = self.source_layers().into_iter();
        let placed = layers.map(|(layer, s)| placed(s, self.source_offset(layer)));
        placed.flatten().collect()
    }

    fn source_offset(&self, layer: Id) -> [i32; 2] {
        let offset = self.doc.layer_offset(layer);
        offset.map(|v| v.saturating_mul(1024))
    }

    /// Which part of the brush goes into each layer, as for quads
    fn source_brush_parts(&self) -> Vec<(Id, &[SoundSource])> {
        let layers = self.source_layers();
        let same = layers.len() == self.source_brush.len();
        let part = |i| self.source_brush.get(if same { i } else { 0 });
        let layers = layers.into_iter().enumerate();
        layers
            .filter_map(|(i, l)| Some((l.0, &part(i)?[..])))
            .collect()
    }

    /// Stops what is going on when another layer is selected.
    pub fn update_source_layer(&mut self) {
        if self.canvas.sources.layer != self.doc.selected {
            if !self.canvas.sources.is_idle() {
                self.doc.session.end_group();
            }
            self.canvas.sources = State {
                layer: self.doc.selected,
                ..Default::default()
            };
        }
    }

    /// Adds sources at the end of layers.
    fn insert_sources(&mut self, label: &str, layers: Vec<(Id, Vec<SoundSource>)>) {
        let old = self.source_layers();
        let layers = layers
            .into_iter()
            .filter(|(_, sources)| !sources.is_empty());
        let ops = layers.filter_map(|(layer, sources)| {
            let end = old.iter().find(|l| l.0 == layer)?.1.len();
            let sources = (end as u32..).zip(sources).collect();
            Some(Op::InsertSources { layer, sources })
        });
        let ops = ops.collect();
        self.doc.session.edit_all(label, ops);
    }

    fn set_source(&mut self, label: &str, source: SoundSource) {
        let old = self.source(source.id);
        if let Some((layer, _)) = old.filter(|(_, old)| *old != source) {
            self.doc
                .session
                .edit(label, Op::SetSource { layer, source });
        }
    }

    /// A source and its layer
    fn source(&self, id: Id) -> Option<(Id, SoundSource)> {
        let layers = self.source_layers().into_iter();
        let mut sources = layers.flat_map(|(layer, s)| s.iter().map(move |s| (layer, *s)));
        sources.find(|s| s.1.id == id)
    }

    pub fn use_sources(&mut self, response: &Response, t: &Transform, typing: bool) {
        let ctx = &response.ctx;
        let Some(mouse) = ctx.pointer_latest_pos() else {
            return;
        };
        let at = t.world(mouse);
        let (modifiers, pressed, down, secondary, moved, escape, add) = ctx.input(|i| {
            (
                i.modifiers,
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.secondary_pressed(),
                i.pointer.delta() != Vec2::ZERO,
                i.key_pressed(Key::Escape),
                !typing && self.settings.keys.pressed(i, Bind::AddQuad),
            )
        });
        let inside = crate::widgets::is_free(response);
        if self.canvas.sources.menu.is_some() {
            let layer = ctx.layer_id_at(mouse);
            let on_map = layer.is_none_or(|l| l.order == Order::Background);
            if ((pressed || secondary) && on_map) || escape {
                self.canvas.sources.menu = None;
            }
            self.canvas.sources.hot = None;
            return;
        }
        match std::mem::take(&mut self.canvas.sources.drag) {
            Drag::None => {}
            Drag::Move(_) if !down => self.doc.session.end_group(),
            Drag::Move(id) => {
                if let (true, Some((layer, source))) = (moved, self.source(id)) {
                    let mut target = at;
                    if self.show_grid && !modifiers.alt {
                        let spacing = TILE * self.grid_factor as f32;
                        target = at.map(|v| (v / spacing).round() * spacing);
                    }
                    let position = minus(fixed(target), self.source_offset(layer));
                    self.set_source("Move sound source", SoundSource { position, ..source });
                }
                self.canvas.sources.drag = Drag::Move(id);
                return;
            }
            Drag::Area(start) if !down => {
                let layers = self.source_layers().into_iter();
                let brush = layers.map(|(l, s)| grab(&placed(s, self.source_offset(l)), start, at));
                let mut brush: Vec<_> = brush.collect();
                if brush.iter().all(Vec::is_empty) {
                    brush.clear();
                }
                self.source_brush = brush;
            }
            Drag::Area(start) => {
                self.canvas.sources.drag = Drag::Area(start);
                return;
            }
        }
        if !self.canvas.is_idle() {
            return;
        }
        if std::mem::take(&mut self.canvas.sources.add) || add {
            let position = match add && inside {
                true => at,
                false => t.world(response.rect.center()),
            };
            let source = new_source(self.doc.session.new_id(), position);
            let layer = self.doc.selected.into_iter();
            let layers = layer.map(|l| (l, vec![source])).collect();
            self.insert_sources("Add sound source", layers);
        }
        let reach = REACH.sqrt() * t.scale();
        let distance = |s: &SoundSource| {
            let [x, y] = world(s.position);
            (x - at[0]).hypot(y - at[1])
        };
        let near = self.placed_sources().into_iter();
        let near = near.map(|s| (distance(&s), s.id)).filter(|s| s.0 < reach);
        let hot = near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|s| s.1);
        let hot = hot.filter(|_| inside && self.source_brush.is_empty());
        self.canvas.sources.hot = hot;
        if !inside || modifiers.command {
            return;
        }
        if secondary {
            self.source_brush.clear();
            self.canvas.sources.menu = hot.map(|id| (id, mouse));
        } else if pressed && !self.source_brush.is_empty() {
            let parts = self.source_brush_parts().into_iter();
            let mut layers: Vec<_> = parts.map(|(l, part)| (l, part.to_vec())).collect();
            for (layer, sources) in &mut layers {
                let offset = minus(fixed(at), self.source_offset(*layer));
                for source in sources {
                    *source = shift(*source, offset);
                    source.id = self.doc.session.new_id();
                }
            }
            self.insert_sources("Place sound sources", layers);
        } else if pressed {
            self.canvas.sources.drag = match hot {
                Some(id) => {
                    self.doc.session.begin_group("Move sound source");
                    Drag::Move(id)
                }
                None => Drag::Area(at),
            };
        }
    }

    /// All sources of the visible layers
    pub fn draw_sources(&self, painter: &Painter, window: Rect) {
        let map = self.doc.session.map();
        let unseen = self.doc.unseen();
        for layer in map.layers().filter(|l| !unseen.contains(&l.id)) {
            let LayerContent::Sounds { sources, .. } = &layer.content else {
                continue;
            };
            let hidden = !self.doc.show_detail && layer.props.flags & 1 != 0;
            let Some(t) = self.layer_transform(layer.id, window).filter(|_| !hidden) else {
                continue;
            };
            let place = |s: &SoundSource| {
                let envelope = s.pos_env.and_then(|id| map.envelope(id));
                let millis = self.doc.millis + s.pos_env_offset as f64;
                let offset = envelope.and_then(|e| e.eval(millis)).unwrap_or_default();
                let at = world(s.position);
                [at[0] + offset[0], at[1] + offset[1]]
            };
            for source in sources {
                draw_shape(painter, &t, source, place(source));
            }
            for source in sources {
                let rect = Rect::from_center_size(t.screen(place(source)), Vec2::splat(SYMBOL));
                let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                painter.image(self.sound_symbol.id(), rect, whole, Color32::WHITE);
            }
        }
    }

    /// The points to drag, and the brush
    pub fn draw_source_tool(&self, painter: &Painter, t: &Transform, mouse: Option<Pos2>) {
        let state = &self.canvas.sources;
        let mouse = mouse.map(|m| t.world(m));
        if let (Drag::Area(start), Some(mouse)) = (&state.drag, mouse) {
            let rect = Rect::from_two_pos(t.screen(*start), t.screen(mouse));
            outline(painter, rect, Color32::WHITE);
        }
        if let (false, Some(mouse)) = (self.source_brush.is_empty(), mouse) {
            for source in self.source_brush_parts().into_iter().flat_map(|l| l.1) {
                let at = world(shift(*source, fixed(mouse)).position);
                draw_shape(painter, t, source, at);
                let rect = Rect::from_center_size(t.screen(at), Vec2::splat(SYMBOL));
                let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                painter.image(self.sound_symbol.id(), rect, whole, Color32::WHITE);
            }
            return;
        }
        let scale = painter.pixels_per_point();
        let size = Vec2::splat((HANDLE * scale).round() / scale);
        for source in self.placed_sources() {
            let active = match state.drag {
                Drag::Move(id) => id == source.id,
                _ => state.hot == Some(source.id),
            };
            let corner = snap(scale, t.screen(world(source.position)) - size / 2.0);
            let color = if active {
                Color32::WHITE
            } else {
                Color32::GREEN
            };
            painter.rect_filled(Rect::from_min_size(corner, size), 0.0, color);
        }
        if state.hot.is_some() {
            let text = "Left mouse button to move. Hold alt to ignore grid. Right click to edit.";
            set_tooltip(painter.ctx(), text);
        }
    }

    /// The popup of a source
    pub fn source_menu(&mut self) {
        let Some((id, at)) = self.canvas.sources.menu else {
            return;
        };
        let Some((source_layer, source)) = self.source(id) else {
            self.canvas.sources.menu = None;
            return;
        };
        let mut open = true;
        let layer = eframe::egui::LayerId::background();
        Popup::new(WidgetId::new("source menu"), self.ctx.clone(), at, layer)
            .style(StyleModifier::default())
            .close_behavior(PopupCloseBehavior::IgnoreClicks)
            .open_bool(&mut open)
            .show(|ui| {
                ui.set_width(120.0);
                self.edit_source(ui, source_layer, source);
            });
        if !open {
            self.canvas.sources.menu = None;
        }
    }

    fn edit_source(&mut self, ui: &mut Ui, layer: Id, old: SoundSource) {
        let mut new = old;
        let map = self.doc.session.map();
        let mut delete = false;
        Grid::new("source").num_columns(2).show(ui, |ui| {
            let number = |ui: &mut Ui, name, value: i32, range| {
                ui.label(name);
                let mut value = value;
                ui.add(DragValue::new(&mut value).range(range));
                ui.end_row();
                value
            };
            for (axis, name) in [(0, "Pos X"), (1, "Pos Y")] {
                let before = old.position[axis] >> 10;
                let after = number(ui, name, before, -MAX_VALUE..=MAX_VALUE);
                if after != before {
                    new.position[axis] = after.saturating_mul(1024);
                }
            }
            for (name, value) in [("Loop", &mut new.looped), ("Pan", &mut new.pan)] {
                ui.label(name);
                let mut on = *value != 0;
                if checkbox(ui, &mut on, "").changed() {
                    *value = on as i32;
                }
                ui.end_row();
            }
            new.delay = number(ui, "Delay", old.delay, 0..=MAX_VALUE);
            new.falloff = number(ui, "Falloff", old.falloff, 0..=255);
            ui.label("Pos. env");
            choose_envelope(ui, map, &mut new.pos_env, 3);
            ui.end_row();
            let times = -MAX_VALUE..=MAX_VALUE;
            new.pos_env_offset = number(ui, "Pos. TO", old.pos_env_offset, times.clone());
            ui.label("Sound env");
            choose_envelope(ui, map, &mut new.sound_env, 1);
            ui.end_row();
            new.sound_env_offset = number(ui, "Sound TO", old.sound_env_offset, times);
            if kind(&old) == CIRCLE {
                new.shape[1] = number(ui, "Radius", old.shape[1], 0..=MAX_VALUE);
            } else {
                for (i, name) in [(1, "Width"), (2, "Height")] {
                    let before = old.shape[i] >> 10;
                    let after = number(ui, name, before, 0..=MAX_VALUE);
                    if after != before {
                        new.shape[i] = after.saturating_mul(1024);
                    }
                }
            }
        });
        let full = [ui.available_width(), 12.0];
        let shape = ["Rectangle", "Circle"][kind(&old) as usize];
        let button = ui.add_sized(full, eframe::egui::Button::new(shape));
        if button.hovered() {
            set_tooltip(ui.ctx(), "Change sound source shape.");
        }
        if button.clicked() {
            new.shape = match kind(&old) {
                CIRCLE => [RECTANGLE, 1000 << 10, 800 << 10],
                _ => [CIRCLE, 1000, 0],
            };
        }
        let button = ui.add_sized(full, eframe::egui::Button::new("Delete"));
        if button.hovered() {
            set_tooltip(ui.ctx(), "Delete the current sound source.");
        }
        delete |= button.clicked();
        if delete {
            let sources = vec![old.id];
            let op = Op::RemoveSources { layer, sources };
            self.doc.session.edit("Delete sound source", op);
        } else if new != old {
            self.set_source("Edit sound source", new);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grabbed_sources_keep_their_distances() {
        let at = |id, x, y| new_source(Id(id), [x, y]);
        let sources = [at(1, 10.0, 10.0), at(2, 60.0, 30.0), at(3, 200.0, 10.0)];
        let brush = grab(&sources, [100.0, 40.0], [0.0, 5.0]);
        let positions: Vec<_> = brush.iter().map(|s| world(s.position)).collect();
        assert_eq!(positions, [[10.0, 5.0], [60.0, 25.0]]);
        assert_eq!(shift(brush[1], fixed([0.0, 5.0])), sources[1]);
    }

    #[test]
    fn unknown_shapes_are_one_of_the_known_ones() {
        for (value, expected) in [(0, RECTANGLE), (1, CIRCLE), (7, CIRCLE), (-2, RECTANGLE)] {
            let mut source = new_source(Id(1), [0.0; 2]);
            source.shape[0] = value;
            assert_eq!(kind(&source), expected);
        }
    }
}
