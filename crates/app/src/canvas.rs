//! The map view: camera, painting, the tile picker and everything drawn on top of the map.

use crate::app::{Editor, TileInfo};
use crate::coop::peer_color;
use crate::explanations::explain;
use crate::keybinds::Bind;
use crate::render::{self, BRUSH, MAX_BRUSHES, Paint, QUAD_IMAGE, Renderer, Scene, peer_brush};
use crate::widgets::{is_free, set_tooltip, snap, wheel};
use ddmap::*;
use eframe::egui::{
    Align2, Color32, Context, FontId, Painter, PointerButton, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, Vec2, vec2,
};
use eframe::egui_wgpu::Callback;
use session::brush::{Brush, brushes_for, grab_layers, paint};
use session::net::{Cursor, Tool};
use std::collections::HashMap;

pub const TILE: f32 = 32.0;
/// The squares behind the map and images
pub fn checker_colors(dark: bool) -> [Color32; 2] {
    if dark { DARK_CHECKER } else { CHECKER }
}

/// Shades of the squares behind the map, the same as in DDNet's `checker.png`
const CHECKER: [Color32; 2] = [Color32::from_gray(153), Color32::from_gray(186)];
const DARK_CHECKER: [Color32; 2] = [Color32::from_gray(28), Color32::from_gray(38)];
/// Size of a tile in points below which numbers would not be readable
const MIN_TEXT_TILE: f32 = 11.0;

#[derive(Clone, Copy, PartialEq, Default)]
enum Drag {
    #[default]
    None,
    Pan,
    /// Selecting tiles for the brush, from this world position
    Grab([f32; 2]),
    /// Painting, last painted tile
    Draw([i32; 2]),
    /// Filling an area, from this world position
    Fill([f32; 2]),
}

#[derive(Default)]
pub struct State {
    drag: Drag,
    pub sources: crate::sources::State,
    pub quads: crate::quads::State,
    pub paths: crate::paths::State,
    pub ingame: crate::ingame::State,
    /// All layers with a tile where a layer was selected last, from the top
    layers_below: Vec<Id>,
    uploaded_brush: Vec<Brush>,
    /// Where Alt was pressed, and the direction in which the brush moves since then
    axis: Option<([f32; 2], Option<usize>)>,
    /// The brushes of others, by client number
    uploaded_peers: HashMap<u32, Tiles>,
    /// What the others are told about the mouse
    pub cursor: Option<Cursor>,
}

impl State {
    pub fn is_idle(&self) -> bool {
        matches!(self.drag, Drag::None | Drag::Pan)
            && self.quads.is_idle()
            && self.paths.is_idle()
            && self.sources.is_idle()
    }
}

/// Converts between window and world.
#[derive(Clone, Copy)]
pub struct Transform {
    pub view: [f32; 4],
    pub window: Rect,
}

impl Transform {
    pub fn world(&self, p: Pos2) -> [f32; 2] {
        let rel = (p - self.window.min) / self.window.size();
        [
            self.view[0] + rel.x * self.view[2],
            self.view[1] + rel.y * self.view[3],
        ]
    }

    pub fn screen(&self, [x, y]: [f32; 2]) -> Pos2 {
        let rel = vec2(
            (x - self.view[0]) / self.view[2],
            (y - self.view[1]) / self.view[3],
        );
        self.window.min + rel * self.window.size()
    }

    /// World units per point
    pub fn scale(&self) -> f32 {
        self.view[2] / self.window.width()
    }

    pub fn rect(&self, [x, y, w, h]: [f32; 4]) -> Rect {
        Rect::from_min_max(self.screen([x, y]), self.screen([x + w, y + h]))
    }

    pub fn tiles(&self, [x, y, w, h]: [i32; 4]) -> Rect {
        self.rect([x, y, w, h].map(|v| v as f32 * TILE))
    }
}

pub fn tile_at(world: [f32; 2]) -> [i32; 2] {
    world.map(|v| (v / TILE).floor() as i32)
}

/// The layer below the selected one, or the first one again after the last
fn next_layer(layers: &[Id], selected: Option<Id>) -> Option<Id> {
    let next = selected.and_then(|id| layers.iter().position(|l| *l == id));
    let next = next.map_or(0, |i| (i + 1) % layers.len());
    layers.get(next).copied()
}

/// Tiles touched by the rectangle between two points: x, y, width, height.
fn tiles_between(a: [f32; 2], b: [f32; 2]) -> [i32; 4] {
    let start = [0, 1].map(|i| (a[i].min(b[i]) / TILE).floor() as i32);
    let end = [0, 1].map(|i| ((a[i].max(b[i]) / TILE).ceil() as i32).max(start[i] + 1));
    [start[0], start[1], end[0] - start[0], end[1] - start[1]]
}

/// All tiles on the line between two tiles, without the first one.
fn line(from: [i32; 2], to: [i32; 2]) -> impl Iterator<Item = [i32; 2]> {
    let steps = (to[0] - from[0]).abs().max((to[1] - from[1]).abs());
    (1..=steps).map(move |i| {
        let at = |a: i32, b: i32| a + ((b - a) as f32 * i as f32 / steps as f32).round() as i32;
        [at(from[0], to[0]), at(from[1], to[1])]
    })
}

pub fn outline(painter: &Painter, rect: Rect, color: Color32) {
    // Exactly one pixel wide, like in DDNet.
    let pixel = 1.0 / painter.pixels_per_point();
    let snapped = |p| snap(painter.pixels_per_point(), p);
    let rect = Rect::from_min_max(snapped(rect.min), snapped(rect.max));
    painter.rect_stroke(rect, 0.0, Stroke::new(pixel, color), StrokeKind::Inside);
}

/// Text on tiles, with a shadow
fn tile_text(painter: &Painter, at: Pos2, text: &str, size: f32) {
    let font = FontId::proportional(size);
    let shadow = at + vec2(0.7, 0.7);
    painter.text(shadow, Align2::LEFT_TOP, text, font.clone(), Color32::BLACK);
    painter.text(at, Align2::LEFT_TOP, text, font, Color32::WHITE);
}

fn show_selection(painter: &Painter, t: &Transform, area: [i32; 4]) {
    let rect = t.tiles(area);
    painter.rect_filled(
        rect,
        0.0,
        Color32::from_rgba_unmultiplied(255, 255, 255, 102),
    );
    let text = format!("{}⨯{}", area[2], area[3]);
    // DDNet's size on the tileset, where tiles are always big
    let size = (rect.width() / area[2] as f32 * 15.0 / TILE).max(10.0);
    tile_text(painter, rect.min + vec2(3.0, 3.0), &text, size.min(17.0));
}

/// A quad with a whole image that fills an area
fn whole_image(area: Rect) -> Quad {
    let fixed = |v: f32| (v * 1024.0) as i32;
    let corners = [
        area.left_top(),
        area.right_top(),
        area.left_bottom(),
        area.right_bottom(),
        area.center(),
    ];
    Quad::new(QUAD_IMAGE, corners.map(|p| [fixed(p.x), fixed(p.y)]))
}

impl Editor {
    /// Shows the map and handles the mouse on it. Returns the mouse's position in the world.
    /// Something else is shown in the place of the map.
    pub fn hide_canvas(&mut self) -> Option<[f32; 2]> {
        self.canvas.cursor = None;
        None
    }

    /// The same for editing and testing
    pub fn limit_zoom(&mut self, aspect: f32) {
        let sizes = self.doc.session.map().layers().filter_map(Layer::tiles);
        let map_size = sizes.fold([0.0f32; 2], |size, t| {
            [
                size[0].max(t.width as f32 * TILE),
                size[1].max(t.height as f32 * TILE),
            ]
        });
        self.doc.camera.set_map_size(map_size, aspect);
    }

    pub fn show_canvas(&mut self, ui: &mut Ui, area: Rect) -> Option<[f32; 2]> {
        let window = ui.ctx().screen_rect();
        let aspect = window.width() / window.height();
        let response = ui.interact(area, ui.id().with("canvas"), Sense::click_and_drag());
        let ctx = ui.ctx().clone();
        let typing =
            ctx.wants_keyboard_input() || self.text_mode.is_some() || self.pipette.is_some();
        let keys = &self.settings.keys;
        let (seconds, space) = ctx.input(|i| {
            let down = !typing && keys.down(i, Bind::PickTiles);
            (i.stable_dt.min(0.1), down)
        });

        let on_tiles = self.selected_layer().is_some_and(|l| l.tiles().is_some());
        let on_quads = self.quads().is_some();
        self.update_quad_layer();
        self.update_source_layer();
        let on_sources = self.sources().is_some();
        let picking = (space || self.picker_pinned) && on_tiles;
        // The image of a quads layer is shown in the place of the map, as in DDNet.
        let on_image = space && on_quads && self.canvas.is_idle();
        let on_map = !picking && !on_image;
        self.limit_zoom(aspect);
        self.follow_view();
        if on_map {
            self.navigate(&response, window, typing);
        }
        if self.doc.camera.animate(seconds, aspect) {
            ctx.request_repaint();
        }

        let group = |id: Option<Id>| {
            let g = self.doc.session.map().locate(id?)?.0;
            Some(self.doc.session.map().groups[g].props.clone())
        };
        let selected_group = group(self.doc.selected).unwrap_or_default();
        let game_group = self
            .doc
            .session
            .map()
            .game_group()
            .map(|g| g.props.clone())
            .unwrap_or_default();
        let world = Transform {
            view: self.doc.camera.view(&selected_group, aspect),
            window,
        };
        let game = Transform {
            view: self.doc.camera.view(&game_group, aspect),
            window,
        };
        let mouse = ctx.pointer_latest_pos();

        // The picker shows the whole tileset in a square at the top left of the map area.
        let side = area.width().min(area.height());
        let picker_scale = 16.0 * TILE / side;
        let picker = Transform {
            view: [
                (window.min.x - area.min.x) * picker_scale,
                (window.min.y - area.min.y) * picker_scale,
                window.width() * picker_scale,
                window.height() * picker_scale,
            ],
            window,
        };
        let active = if picking { picker } else { world };
        let was_free = on_map && self.right_click_is_free();
        self.use_layer_tools(&response);
        let mut at = [0.0; 2];
        let on_proof = on_map && self.use_proof(&response, &game);
        self.click_in_text(&response, mouse.map(|m| world.world(m)));
        let on_path = on_map && !on_proof && self.use_paths(&response, &world);
        if self.text_mode.is_some() || on_proof || on_path || on_image {
            self.canvas.quads.hot = None;
            self.canvas.sources.stop_pointing();
        } else if let (true, Some(mouse)) = (on_tiles, mouse) {
            at = active.world(mouse);
            if !picking {
                at = self.lock_axis(&ctx, at);
            }
            self.use_tool(&response, at, picking);
        } else if on_quads {
            self.use_quads(&response, &world, typing);
        } else if on_sources {
            self.use_sources(&response, &world, typing);
        }
        let was_free = was_free && !on_proof && !on_path && self.text_mode.is_none();
        self.place_tee(&response, &game, was_free, typing || !on_map);

        let writing = self.text_mode.is_some();
        let hovered = response.hovered() && !on_proof && !writing || !self.canvas.is_idle();
        // Changes have to be uploaded after all edits of this frame were made.
        let changes = self.doc.session.take_changes();
        self.update_proof(&changes);
        let renderer = self.renderer.clone();
        let mut renderer = renderer.lock().unwrap();
        renderer.update(self.doc.session.map(), &changes);
        if renderer.is_loading() {
            ctx.request_repaint();
        }
        self.upload_quad_brush(&mut renderer);
        self.upload_paths(&mut renderer, hovered);
        self.update_ingame(&mut renderer, &changes);
        renderer.begin_frame();
        let painter = ui.painter_at(area);
        let shared = self.renderer.clone();
        let mut show = |calls| {
            painter.add(Callback::new_paint_callback(
                area,
                Paint {
                    renderer: shared.clone(),
                    calls,
                },
            ))
        };
        let checker = checker_colors(self.settings.dark_mode);
        show(renderer.draw_checker(window.size().into(), checker));
        if picking {
            self.draw_picker(&mut renderer, &picker, &mut show);
            if let Some(palette) = Brush::pick(self.tile_look().0, &self.numbers, 0, 0, 16, 16) {
                self.draw_tile_info(&painter, &picker, &palette.tiles);
            }
        } else if on_image {
            let image = self.selected_layer().and_then(|l| l.props.image);
            renderer.upload_quads(QUAD_IMAGE, &[whole_image(area)]);
            let view = [window.min.x, window.min.y, window.width(), window.height()];
            show(renderer.draw_quads(QUAD_IMAGE, image, view, None));
        } else {
            let pixels = window.size() * ctx.pixels_per_point();
            let [behind, in_front] = renderer.draw_map(&Scene {
                map: self.doc.session.map(),
                view: &|group| self.doc.camera.view(group, aspect),
                visible: &|id| !self.doc.hidden.contains(&id),
                show_detail: self.doc.show_detail,
                show_ingame: self.settings.show_ingame,
                millis: self.doc.millis,
                window: pixels.into(),
            });
            show(behind);
            self.draw_rest(&painter, &game);
            self.draw_watched(&painter, &game);
            show(in_front);
            self.draw_rest_front(&painter, &game);
            self.draw_watched_front(&painter, &game);
            self.draw_overlays(&painter, &world, &game, &selected_group);
            self.draw_text_cursor(&painter, &world);
            self.draw_paths(&mut renderer, &painter, &world, hovered, &mut show);
            self.draw_quad_handles(&mut renderer, &painter, &world, &mut show);
            self.draw_sources(&painter, window);
            self.draw_source_tool(&painter, &world, mouse.filter(|_| hovered));
        }
        self.canvas.cursor = mouse.map(|mouse| {
            let tool = match self.canvas.drag {
                _ if picking => Tool::Pick,
                Drag::Grab(from) => Tool::Grab(from),
                Drag::Fill(from) => Tool::Fill(from),
                _ if hovered && on_tiles => Tool::Brush,
                _ if hovered && (on_quads || on_sources) => Tool::Quads,
                _ => Tool::Away,
            };
            match self.canvas.cursor {
                // The mouse is on the tileset, not on the map.
                Some(last) if !on_map => Cursor { tool, ..last },
                _ => Cursor {
                    position: game.world(mouse),
                    target: world.world(mouse),
                    layer: self.doc.selected,
                    tool,
                    is_typing: false,
                    view: self.doc.camera.shared(self.following()),
                },
            }
        });
        if on_map {
            self.draw_peer_tools(&mut renderer, &painter, window, &mut show);
        }
        if let Some(mouse) = mouse {
            if on_quads {
                if hovered && on_map {
                    let at = world.world(mouse);
                    self.draw_quad_tool(&mut renderer, &painter, &world, at, &mut show);
                }
            } else if hovered && !on_sources {
                self.draw_tool(&mut renderer, &painter, &active, at, picking, &mut show);
            }
        }
        renderer.end_frame();
        drop(renderer);
        if on_map {
            self.draw_proof(&painter, &game);
            self.draw_peers(&painter, &game, None);
            self.draw_edge_marks(&painter, area, &game);
            if let Some(id) = self.following() {
                outline(&painter, area, peer_color(id));
            }
        }
        mouse.map(|m| game.world(m))
    }

    fn navigate(&mut self, response: &Response, window: Rect, typing: bool) {
        let ctx = response.ctx.clone();
        let scale = self
            .doc
            .camera
            .view(&GroupProps::default(), window.width() / window.height())[2]
            / window.width();
        let (modifiers, delta) = ctx.input(|i| (i.modifiers, i.pointer.delta()));
        let pan_button = response.dragged_by(PointerButton::Middle)
            || (self.canvas.drag == Drag::Pan && response.dragged_by(PointerButton::Primary));
        if pan_button {
            let target = if modifiers.shift {
                &mut self.doc.camera.shift
            } else {
                &mut self.doc.camera.position
            };
            target[0] -= delta.x * scale;
            target[1] -= delta.y * scale;
        }
        let Some(mouse) = response.hover_pos() else {
            return;
        };
        let anchor = match self.settings.zoom_to_cursor {
            true => ((mouse - window.min) / window.size()).into(),
            false => [0.5; 2],
        };
        let wheel = wheel(&ctx);
        let zoom_speed = self.settings.zoom_speed as f32 / 100.0;
        if wheel != 0.0 {
            match modifiers.shift && !self.brush.is_empty() {
                true => {
                    let by = wheel.signum() as i16;
                    self.brush.iter_mut().for_each(|b| b.adjust(by));
                }
                false => self
                    .doc
                    .camera
                    .zoom_by(1.1f32.powf(-wheel * zoom_speed), anchor),
            }
        }
        if typing {
            return;
        }
        let keys = &self.settings.keys;
        let pressed = |bind| ctx.input(|i| keys.pressed_with_any(i, bind));
        let step = if modifiers.shift { 200.0 } else { 64.0 } * scale;
        let step = step * self.settings.move_speed as f32 / 100.0;
        for (bind, x, y) in [
            (Bind::MoveLeft, -1.0, 0.0),
            (Bind::MoveRight, 1.0, 0.0),
            (Bind::MoveUp, 0.0, -1.0),
            (Bind::MoveDown, 0.0, 1.0),
        ] {
            if pressed(bind) {
                self.doc.camera.position[0] += x * step;
                self.doc.camera.position[1] += y * step;
            }
        }
        let factor = 1.331f32.powf(zoom_speed);
        if pressed(Bind::ZoomOut) {
            self.doc.camera.zoom_by(factor, anchor);
        }
        if pressed(Bind::ZoomIn) {
            self.doc.camera.zoom_by(1.0 / factor, anchor);
        }
    }

    /// Whether a quad or sound source has its menu open, or the next click belongs to a tool
    pub fn has_canvas_menu(&self) -> bool {
        !self.canvas.is_idle() || self.canvas.quads.is_busy() || self.canvas.sources.is_busy()
    }

    /// What works the same on all layers
    fn use_layer_tools(&mut self, response: &Response) {
        let (command, pressed, down, secondary) = response.ctx.input(|i| {
            let p = &i.pointer;
            let (pressed, down) = (p.primary_pressed(), p.primary_down());
            (i.modifiers.command, pressed, down, p.secondary_pressed())
        });
        if !self.canvas.is_idle() {
            return;
        }
        if self.canvas.drag == Drag::Pan && !down {
            self.canvas.drag = Drag::None;
        }
        if command && is_free(response) {
            if secondary && self.settings.select_layers {
                self.select_layer_at(response);
            }
            if pressed {
                self.canvas.drag = Drag::Pan;
            }
        }
    }

    /// Picks up and paints tiles, with the same controls as DDNet.
    fn use_tool(&mut self, response: &Response, mouse: [f32; 2], picking: bool) {
        let (modifiers, pressed, down, secondary) = response.ctx.input(|i| {
            let p = &i.pointer;
            (
                i.modifiers,
                p.primary_pressed(),
                p.primary_down(),
                p.secondary_pressed(),
            )
        });
        if response.hovered() && secondary && !modifiers.command {
            self.brush.clear();
        }
        if self.canvas.drag == Drag::None && is_free(response) && pressed {
            let painted = self.painted_layers();
            let fits = |(id, brush): &(Id, Option<usize>)| {
                let brush = brush.and_then(|i| self.brush.get(i));
                let tiles = self.doc.session.map().layer(*id).and_then(Layer::tiles);
                brush.zip(tiles).is_some_and(|(b, t)| b.fits(t.kind))
            };
            let fits = painted.iter().any(fits);
            self.canvas.drag = if modifiers.shift && !picking {
                Drag::Fill(mouse)
            } else if fits && !picking {
                self.doc.session.begin_group("Brush");
                let at = tile_at(mouse);
                self.paint_at(at);
                Drag::Draw(at)
            } else {
                Drag::Grab(mouse)
            };
            return;
        }
        match self.canvas.drag {
            Drag::Draw(last) => {
                // The mouse can move by several tiles between two frames.
                let at = tile_at(mouse);
                line(last, at).for_each(|p| self.paint_at(p));
                self.canvas.drag = Drag::Draw(at);
                if !down {
                    self.doc.session.end_group();
                }
            }
            Drag::Grab(start) if !down => {
                let [x, y, w, h] = tiles_between(start, mouse);
                self.brush = match picking {
                    true => {
                        let (kind, _) = self.tile_look();
                        let picked = Brush::pick(kind, &self.numbers, x, y, w, h);
                        picked.into_iter().collect()
                    }
                    false => {
                        let map = self.doc.session.map();
                        let hookthrough = self.painting_rules().hookthrough;
                        let layers = self.tile_layers().into_iter();
                        let layers: Vec<_> =
                            layers.map(|l| (l.0, self.doc.tile_offset(l.0))).collect();
                        grab_layers(map, &layers, [x, y, w, h], hookthrough)
                    }
                };
                self.picker_pinned = false;
            }
            Drag::Fill(start) if !down => {
                self.doc.session.begin_group("Fill");
                let area = tiles_between(start, mouse);
                self.paint_area(area);
                self.doc.session.end_group();
            }
            _ => {}
        }
        if !down {
            self.canvas.drag = Drag::None;
        }
    }

    /// The tile layers that are edited together
    fn tile_layers(&self) -> Vec<(Id, TilesKind)> {
        let map = self.doc.session.map();
        if self.selected_layer().and_then(Layer::tiles).is_none() {
            return vec![];
        }
        let layers = self.doc.selected_layers().into_iter();
        let tiles = layers.filter_map(|id| Some((id, map.layer(id)?.tiles()?.kind)));
        tiles.take(MAX_BRUSHES).collect()
    }

    /// The layers that are painted, with the number of the brush for each
    fn painted_layers(&self) -> Vec<(Id, Option<usize>)> {
        brushes_for(&self.brush, &self.tile_layers())
    }

    /// The brush for the layer that others see as selected
    pub fn selected_brush(&self) -> Option<&Brush> {
        let layers = self.painted_layers().into_iter();
        let mut selected = layers.filter(|l| Some(l.0) == self.doc.selected);
        let brush = selected.next().and_then(|l| l.1).unwrap_or(0);
        self.brush.get(brush)
    }

    fn paint_at(&mut self, [x, y]: [i32; 2]) {
        if let Some([w, h]) = self.brush_size() {
            self.paint_area([x, y, w, h]);
        }
    }

    fn brush_size(&self) -> Option<[i32; 2]> {
        let tiles = &self.brush.first()?.tiles;
        Some([tiles.width as i32, tiles.height as i32])
    }

    /// Fills an area of all selected layers, which is given for the first one.
    fn paint_area(&mut self, area: [i32; 4]) {
        let layers = self.painted_layers().into_iter();
        let brush = |i: Option<usize>| i.and_then(|i| self.brush.get(i)).cloned();
        let mut layers: Vec<_> = layers.map(|(id, b)| (id, brush(b))).collect();
        self.warn_about_unused(&layers);
        let map = self.doc.session.map();
        let kind = |id| map.layer(id).and_then(Layer::tiles).map(|t| t.kind);
        // Game tiles that follow a normal layer must not replace those that were copied.
        layers.sort_by_key(|(id, _)| kind(*id).is_some_and(TilesKind::is_physics));
        let has_own = |k| {
            let mut brushes = layers.iter().filter(|l| kind(l.0) == Some(k));
            brushes.any(|l| l.1.as_ref().is_some_and(|b| b.tiles.kind == k))
        };
        // Both parts of hookthrough are painted from their own copies then.
        let is_exact = has_own(TilesKind::Game) && has_own(TilesKind::Front);
        let [x, y, w, h] = area;
        for (layer, brush) in layers {
            let [dx, dy] = self.doc.tile_offset(layer);
            let area = [x - dx, y - dy, w, h];
            let mut rules = self.painting_rules();
            rules.hookthrough &= !is_exact;
            let session = &mut self.doc.session;
            paint(session, layer, brush.as_ref(), area, rules);
            self.automap_changed(layer, Some(area));
            if let Some((index, true)) = self.doc.game_tiles.get(&layer) {
                session::game_tiles::follow(&mut self.doc.session, layer, *index, area);
            }
        }
    }

    /// Selects the topmost layer that has a tile under the mouse. Clicking again selects the one
    /// below, as the layers of the game are often behind others.
    fn select_layer_at(&mut self, response: &Response) {
        let Some(mouse) = response.interact_pointer_pos().or(response.hover_pos()) else {
            return;
        };
        let window = response.ctx.screen_rect();
        let aspect = window.width() / window.height();
        let doc = &self.doc;
        let groups = doc.session.map().groups.iter().rev();
        let found: Vec<Id> = groups
            .filter(|group| !doc.hidden.contains(&group.id))
            .flat_map(|group| {
                let t = Transform {
                    view: doc.camera.view(&group.props, aspect),
                    window,
                };
                let [x, y] = tile_at(t.world(mouse));
                let hit = move |l: &&Layer| {
                    let tile = l.tiles().and_then(|t| t.get(x, y));
                    !doc.hidden.contains(&l.id) && tile.is_some_and(|c| c.index != 0)
                };
                group.layers.iter().rev().filter(hit).map(|l| l.id)
            })
            .collect();
        let again = self.canvas.layers_below == found;
        if let Some(layer) = next_layer(&found, self.doc.selected.filter(|_| again)) {
            self.doc.select_layers(vec![layer]);
            self.reveal_selected = true;
        }
        self.canvas.layers_below = found;
    }

    fn tile_look(&self) -> (TilesKind, Option<Id>) {
        let layer = self.selected_layer();
        let kind = layer
            .and_then(Layer::tiles)
            .map_or(TilesKind::Tiles, |t| t.kind);
        (kind, layer.and_then(|l| l.props.image))
    }

    fn draw_picker(
        &mut self,
        renderer: &mut crate::render::Renderer,
        t: &Transform,
        show: &mut impl FnMut(std::ops::Range<usize>) -> eframe::egui::layers::ShapeIdx,
    ) {
        let (kind, image) = self.tile_look();
        if let Some(palette) = Brush::pick(kind, &self.numbers, 0, 0, 16, 16) {
            renderer.upload_tiles(BRUSH, &palette.tiles);
            self.canvas.uploaded_brush = vec![palette];
        }
        let color = self.brush_color(self.selected_layer());
        show(renderer.draw_tiles(BRUSH, kind, image, color, t.view, [0.0; 2], None));
    }

    /// The index of each tile, if this is turned on
    fn draw_tile_info(&self, painter: &Painter, t: &Transform, tiles: &Tiles) {
        if self.tile_info == TileInfo::Off {
            return;
        }
        each_visible(painter, t, tiles, [0, 0], |rect, cell| {
            let text = match self.tile_info {
                TileInfo::Hex => format!("{:02X}", cell.index),
                _ => cell.index.to_string(),
            };
            tile_text(painter, rect.min, &text, rect.height() * 0.3);
        });
    }

    /// The color of a layer, which is never transparent for the brush
    fn brush_color(&self, layer: Option<&Layer>) -> [f32; 4] {
        match layer.filter(|_| self.settings.brush_colors) {
            Some(layer) => {
                let [r, g, b, _] = layer.props.color.map(|c| c as f32 / 255.0);
                [r, g, b, 1.0]
            }
            None => [1.0; 4],
        }
    }

    /// While Alt is held, the brush only moves in the direction in which it was moved first.
    fn lock_axis(&mut self, ctx: &Context, mouse: [f32; 2]) -> [f32; 2] {
        if !ctx.input(|i| i.modifiers.alt) || self.brush.is_empty() {
            self.canvas.axis = None;
            return mouse;
        }
        let (start, axis) = self.canvas.axis.get_or_insert((mouse, None));
        let moved = [0, 1].map(|i| (mouse[i] - start[i]).abs());
        if axis.is_none() && moved.iter().any(|m| *m > TILE) {
            *axis = Some((moved[1] > moved[0]) as usize);
        }
        match axis {
            Some(0) => [mouse[0], start[1]],
            Some(_) => [start[0], mouse[1]],
            None => mouse,
        }
    }

    /// The brush at the mouse, or the area that is being selected.
    fn draw_tool(
        &mut self,
        renderer: &mut crate::render::Renderer,
        painter: &Painter,
        t: &Transform,
        mouse: [f32; 2],
        picking: bool,
        show: &mut impl FnMut(std::ops::Range<usize>) -> eframe::egui::layers::ShapeIdx,
    ) {
        let [x, y] = tile_at(mouse);
        if let Drag::Grab(start) | Drag::Fill(start) = self.canvas.drag {
            let area = tiles_between(start, mouse);
            show_selection(painter, t, area);
            return;
        }
        if picking {
            if (0..16).contains(&x) && (0..16).contains(&y) {
                let kind = self.tile_look().0;
                let index = (y * 16 + x) as u8;
                if let Some(text) = explain(&self.entities.name, kind, index) {
                    set_tooltip(painter.ctx(), text);
                }
            }
            return;
        }
        if self.canvas.uploaded_brush != self.brush {
            for (i, brush) in self.brush.iter().enumerate() {
                renderer.upload_tiles(render::brush(i), &brush.tiles);
            }
            self.canvas.uploaded_brush.clone_from(&self.brush);
        }
        let layers = self.painted_layers();
        let size = self.brush_size().unwrap_or_default();
        // Usually one, but groups can be moved by a part of a tile.
        let mut outlines = vec![];
        for (id, number) in layers {
            let brush = number.and_then(|i| self.brush.get(i));
            let layer = self.doc.session.map().layer(id);
            let tiles = layer.and_then(Layer::tiles).zip(brush);
            let Some((tiles, brush)) = tiles.filter(|(t, b)| b.fits(t.kind)) else {
                continue;
            };
            let (kind, image) = (tiles.kind, layer.and_then(|l| l.props.image));
            let id = render::brush(number.unwrap_or(0));
            let layer_id = layer.map_or(Id(0), |l| l.id);
            let [dx, dy] = self.doc.tile_offset(layer_id);
            let [x, y] = [x - dx, y - dy];
            let at = [x as f32, y as f32];
            let t = &self.layer_transform(layer_id, t.window).unwrap_or(*t);
            let color = self.brush_color(layer);
            show(renderer.draw_tiles(id, kind, image, color, t.view, at, None));
            let mut tiles = brush.tiles.clone();
            tiles.kind = kind;
            draw_numbers(painter, t, &tiles, [x, y]);
            let area = t.tiles([x, y, size[0], size[1]]);
            let near = |r: &Rect| r.min.distance(area.min) < 0.1;
            if !outlines.iter().any(near) {
                outlines.push(area);
            }
        }
        for area in outlines {
            outline(painter, area, Color32::WHITE);
        }
    }

    fn draw_overlays(
        &self,
        painter: &Painter,
        world: &Transform,
        game: &Transform,
        group: &GroupProps,
    ) {
        for layer in self
            .doc
            .session
            .map()
            .layers()
            .filter(|l| !self.doc.hidden.contains(&l.id))
        {
            if let Some(tiles) = layer.tiles().filter(|t| t.kind.is_physics()) {
                draw_numbers(painter, game, tiles, [0, 0]);
            }
        }
        if self.show_grid {
            let spacing = TILE * self.grid_factor as f32;
            let step = spacing / world.scale();
            if step > 4.0 {
                let pixel = 1.0 / painter.pixels_per_point();
                let stroke = Stroke::new(pixel, Color32::from_rgba_unmultiplied(255, 0, 0, 77));
                let area = painter.clip_rect();
                let start = world.screen(
                    world
                        .world(area.min)
                        .map(|v| (v / spacing).floor() * spacing),
                );
                for i in 0..=(area.width() / step) as i32 + 1 {
                    painter.vline(start.x + i as f32 * step, area.y_range(), stroke);
                }
                for i in 0..=(area.height() / step) as i32 + 1 {
                    painter.hline(area.x_range(), start.y + i as f32 * step, stroke);
                }
            }
        }
        if let Some(LayerContent::Tiles(tiles)) = self.selected_layer().map(|l| &l.content) {
            let size = [0, 0, tiles.width as i32, tiles.height as i32];
            outline(painter, world.tiles(size), Color32::WHITE);
            self.draw_tile_info(painter, world, tiles);
        }
        if group.clipping {
            outline(
                painter,
                game.rect(group.clip.map(|v| v as f32)),
                Color32::RED,
            );
        }
    }

    /// Converts positions in the group of a layer, if the layer exists.
    pub fn layer_transform(&self, layer: Id, window: Rect) -> Option<Transform> {
        let map = self.doc.session.map();
        let group = &map.groups[map.locate(layer)?.0];
        let aspect = window.width() / window.height();
        let view = self.doc.camera.view(&group.props, aspect);
        Some(Transform { view, window })
    }

    /// Brushes and selections of the others, and the tiles they have just changed.
    fn draw_peer_tools(
        &mut self,
        renderer: &mut Renderer,
        painter: &Painter,
        window: Rect,
        show: &mut impl FnMut(std::ops::Range<usize>) -> eframe::egui::layers::ShapeIdx,
    ) {
        let mut uploaded = std::mem::take(&mut self.canvas.uploaded_peers);
        let peers = self.shown_coop().map(|c| &c.peers);
        uploaded.retain(|client, _| {
            let keep = peers.is_some_and(|p| p.contains_key(client));
            if !keep {
                renderer.remove_tiles(peer_brush(*client));
            }
            keep
        });
        for highlight in self.shown_coop().iter().flat_map(|c| &c.highlights) {
            if let Some(t) = self.layer_transform(highlight.layer, window) {
                let color = highlight.color.gamma_multiply(highlight.strength() * 0.3);
                painter.rect_filled(t.tiles(highlight.area), 0.0, color);
            }
        }
        for (client, peer) in self.other_peers() {
            let Some((cursor, layer)) = peer.cursor.and_then(|c| Some((c, c.layer?))) else {
                continue;
            };
            let Some(t) = self.layer_transform(layer, window) else {
                continue;
            };
            let color = peer_color(client);
            if let Tool::Grab(from) | Tool::Fill(from) = cursor.tool {
                let area = tiles_between(from, cursor.target);
                painter.rect_filled(t.tiles(area), 0.0, color.gamma_multiply(0.3));
                outline(painter, t.tiles(area), color);
                continue;
            }
            let layer = self.doc.session.map().layer(layer);
            let (Tool::Brush, Some(held), Some((kind, image))) = (
                cursor.tool,
                &peer.held,
                layer.and_then(|l| Some((l.tiles()?.kind, l.props.image))),
            ) else {
                continue;
            };
            let [x, y] = tile_at(cursor.target);
            let brush = held.tiles.clone().map(Brush::from);
            if brush.as_ref().is_some_and(|b| !b.fits(kind)) {
                continue;
            }
            if let Some(Brush { mut tiles, .. }) = brush {
                let id = peer_brush(client);
                if uploaded.get(&client) != Some(&tiles) {
                    renderer.upload_tiles(id, &tiles);
                    uploaded.insert(client, tiles.clone());
                }
                let (at, tint) = ([x as f32, y as f32], [1.0, 1.0, 1.0, 0.6]);
                show(renderer.draw_tiles(id, kind, image, tint, t.view, at, None));
                tiles.kind = kind;
                draw_numbers(painter, &t, &tiles, [x, y]);
            }
            let area = t.tiles([x, y, held.size[0] as i32, held.size[1] as i32]);
            painter.rect_filled(area, 0.0, color.gamma_multiply(0.15));
            outline(painter, area, color);
        }
        self.canvas.uploaded_peers = uploaded;
    }

    /// Where the cursor of somebody else is in the window
    pub fn peer_place(&self, cursor: &Cursor, game: &Transform) -> Pos2 {
        // Points at the tiles that it changes, even if their group moves differently.
        let layer = cursor.layer.filter(|_| self.play.is_none());
        match layer.and_then(|l| self.layer_transform(l, game.window)) {
            Some(t) => t.screen(cursor.target),
            None => game.screen(cursor.position),
        }
    }

    /// The cursors of the others. While testing there are only their names, as strong as `names`.
    pub fn draw_peers(&self, painter: &Painter, game: &Transform, names: Option<f32>) {
        for (id, peer) in self.other_peers() {
            // Those who test the map have a tee instead.
            let Some(cursor) = peer.cursor.filter(|c| !c.tool.is_test()) else {
                continue;
            };
            let at = self.peer_place(&cursor, game);
            let color = match cursor.tool {
                Tool::Away | Tool::Pick => peer_color(id).gamma_multiply(0.5),
                _ => peer_color(id),
            };
            let scale = painter.pixels_per_point();
            let at = snap(scale, at);
            self.mouse_cursor.draw_peer(painter, at, color);
            if names == Some(0.0) {
                continue;
            }
            let mut painter = painter.clone();
            painter.multiply_opacity(names.unwrap_or(1.0));
            let layer = cursor.layer.filter(|_| names.is_none());
            let layer = layer.and_then(|l| self.doc.session.map().layer(l));
            let text = match layer {
                Some(layer) => format!("{} ({})", peer.name, self.layer_label(layer)),
                None => peer.name.clone(),
            };
            let text = match cursor.tool {
                _ if names.is_some() => text,
                _ if cursor.is_typing => format!("{text}: writing"),
                Tool::Pick => format!("{text}: picking tiles"),
                _ => text,
            };
            let galley = painter.layout_no_wrap(text, FontId::proportional(8.0), color);
            let position = at + vec2(11.0, 9.0);
            let background = Rect::from_min_size(position, galley.size()).expand(1.0);
            painter.rect_filled(background, 2.0, Color32::from_black_alpha(160));
            painter.galley(position, galley, color);
        }
    }
}

/// Calls `f` for all tiles inside the painted area, unless they are too small to be readable.
fn each_visible(
    painter: &Painter,
    t: &Transform,
    tiles: &Tiles,
    at: [i32; 2],
    f: impl Fn(Rect, Cell),
) {
    let size = TILE / t.scale();
    if size < MIN_TEXT_TILE {
        return;
    }
    let area = painter.clip_rect();
    let (min, max) = (tile_at(t.world(area.min)), tile_at(t.world(area.max)));
    for y in (min[1] - at[1]).max(0)..=(max[1] - at[1]).min(tiles.height as i32 - 1) {
        for x in (min[0] - at[0]).max(0)..=(max[0] - at[0]).min(tiles.width as i32 - 1) {
            let cell = tiles.get(x, y).unwrap_or_default();
            if cell.index != 0 {
                let position = [x + at[0], y + at[1]].map(|v| v as f32 * TILE);
                f(
                    Rect::from_min_size(t.screen(position), Vec2::splat(size)),
                    cell,
                );
            }
        }
    }
}

/// The numbers of tele, switch and tune tiles, and the force of speedups.
fn draw_numbers(painter: &Painter, t: &Transform, tiles: &Tiles, at: [i32; 2]) {
    let text = |cell: Cell| match tiles.kind {
        TilesKind::Tele | TilesKind::Tune if cell.number > 0 => {
            (cell.number.to_string(), String::new())
        }
        TilesKind::Switch if cell.number > 0 || cell.extra > 0 => {
            let delay = if cell.extra > 0 {
                cell.extra.to_string()
            } else {
                String::new()
            };
            (cell.number.to_string(), delay)
        }
        TilesKind::Speedup if cell.number > 0 => {
            let max = if cell.extra > 0 {
                cell.extra.to_string()
            } else {
                String::new()
            };
            (cell.number.to_string(), max)
        }
        _ => Default::default(),
    };
    if !matches!(
        tiles.kind,
        TilesKind::Tele | TilesKind::Tune | TilesKind::Switch | TilesKind::Speedup
    ) {
        return;
    }
    each_visible(painter, t, tiles, at, |rect, cell| {
        let (number, top) = text(cell);
        // Tele tiles have a label at the bottom that has to stay readable.
        let (align, at) = match tiles.kind {
            TilesKind::Tele | TilesKind::Tune => (Align2::CENTER_CENTER, rect.center()),
            _ => (Align2::CENTER_BOTTOM, rect.center_bottom()),
        };
        let font = FontId::proportional((rect.height() * 0.4).round());
        for (text, align, position) in [
            (number, align, at),
            (top, Align2::CENTER_TOP, rect.center_top()),
        ] {
            if !text.is_empty() {
                let shadow = position + vec2(0.7, 0.7);
                painter.text(shadow, align, &text, font.clone(), Color32::BLACK);
                painter.text(position, align, text, font.clone(), Color32::WHITE);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_layer_below_the_mouse_gets_selected() {
        let layers = [Id(5), Id(3), Id(8)];
        assert_eq!(next_layer(&layers, None), Some(Id(5)));
        assert_eq!(next_layer(&layers, Some(Id(5))), Some(Id(3)));
        assert_eq!(next_layer(&layers, Some(Id(8))), Some(Id(5)));
        // Another one was selected in the list.
        assert_eq!(next_layer(&layers, Some(Id(1))), Some(Id(5)));
        assert_eq!(next_layer(&[], Some(Id(1))), None);
    }

    #[test]
    fn lines_have_no_gaps() {
        let mut last = [3, -2];
        for p in line([3, -2], [-20, 9]) {
            assert!((p[0] - last[0]).abs() <= 1 && (p[1] - last[1]).abs() <= 1);
            last = p;
        }
        assert_eq!(last, [-20, 9]);
        assert_eq!(line([1, 1], [1, 1]).count(), 0);
    }

    #[test]
    fn selections_cover_at_least_one_tile() {
        assert_eq!(tiles_between([33.0, 5.0], [33.0, 5.0]), [1, 0, 1, 1]);
        assert_eq!(tiles_between([64.0, 64.0], [10.0, -1.0]), [0, -1, 2, 3]);
    }
}
