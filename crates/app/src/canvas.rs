//! The map view: camera, painting, the tile picker and everything drawn on top of the map.

use crate::app::Editor;
use crate::coop::peer_color;
use crate::render::{BRUSH, Paint, Renderer, Scene, peer_brush};
use crate::widgets::{line_width, snap};
use ddmap::*;
use eframe::egui::{
    Align2, Color32, FontId, Key, MouseWheelUnit, Painter, PointerButton, Pos2, Rect, Response,
    Sense, Stroke, StrokeKind, Ui, Vec2, vec2,
};
use eframe::egui_wgpu::Callback;
use session::brush::{Brush, paint};
use session::net::{Cursor, Tool};
use std::collections::HashMap;

pub const TILE: f32 = 32.0;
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
    pub quads: crate::quads::State,
    uploaded_brush: Option<Brush>,
    /// The brushes of others, by client number
    uploaded_peers: HashMap<u32, Tiles>,
    /// What the others are told about the mouse
    pub cursor: Option<Cursor>,
}

impl State {
    pub fn is_idle(&self) -> bool {
        matches!(self.drag, Drag::None | Drag::Pan) && self.quads.is_idle()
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

    fn tiles(&self, [x, y, w, h]: [i32; 4]) -> Rect {
        self.rect([x, y, w, h].map(|v| v as f32 * TILE))
    }
}

fn tile_at(world: [f32; 2]) -> [i32; 2] {
    world.map(|v| (v / TILE).floor() as i32)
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

fn show_selection(painter: &Painter, t: &Transform, area: [i32; 4]) {
    let rect = t.tiles(area);
    painter.rect_filled(
        rect,
        0.0,
        Color32::from_rgba_unmultiplied(255, 255, 255, 102),
    );
    let text = format!("{}⨯{}", area[2], area[3]);
    painter.text(
        rect.min + vec2(3.0, 3.0),
        Align2::LEFT_TOP,
        text,
        FontId::proportional(10.0),
        Color32::WHITE,
    );
}

impl Editor {
    /// Shows the map and handles the mouse on it. Returns the mouse's position in the world.
    pub fn show_canvas(&mut self, ui: &mut Ui, area: Rect) -> Option<[f32; 2]> {
        let window = ui.ctx().screen_rect();
        let aspect = window.width() / window.height();
        let response = ui.interact(area, ui.id().with("canvas"), Sense::click_and_drag());
        let ctx = ui.ctx().clone();
        let typing = ctx.wants_keyboard_input();
        let (seconds, space) =
            ctx.input(|i| (i.stable_dt.min(0.1), i.key_down(Key::Space) && !typing));

        let on_tiles = self.selected_layer().is_some_and(|l| l.tiles().is_some());
        let on_quads = self.quads().is_some();
        self.update_quad_layer();
        let picking = (space || self.picker_pinned) && on_tiles;
        let sizes = self.doc.session.map().layers().filter_map(Layer::tiles);
        let map_size = sizes.fold([0.0f32; 2], |size, t| {
            [
                size[0].max(t.width as f32 * TILE),
                size[1].max(t.height as f32 * TILE),
            ]
        });
        self.doc.camera.set_map_size(map_size, aspect);
        if !picking {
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
        self.use_layer_tools(&response);
        let on_proof = !picking && self.use_proof(&response, &game);
        if on_proof {
            self.canvas.quads.hot = None;
        } else if let (true, Some(mouse)) = (on_tiles, mouse) {
            self.use_tool(&response, active.world(mouse), picking);
        } else if on_quads {
            self.use_quads(&response, &world, typing);
        }

        // Changes have to be uploaded after all edits of this frame were made.
        let changes = self.doc.session.take_changes();
        self.update_proof(&changes);
        let renderer = self.renderer.clone();
        let mut renderer = renderer.lock().unwrap();
        renderer.update(self.doc.session.map(), &changes);
        self.upload_quad_brush(&mut renderer);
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
        let checker = match self.settings.dark_mode {
            true => DARK_CHECKER,
            false => CHECKER,
        };
        show(renderer.draw_checker(window.size().into(), checker));
        if picking {
            self.draw_picker(&mut renderer, &picker, &mut show);
        } else {
            let pixels = window.size() * ctx.pixels_per_point();
            show(renderer.draw_map(&Scene {
                map: self.doc.session.map(),
                view: &|group| self.doc.camera.view(group, aspect),
                visible: &|id| !self.doc.hidden.contains(&id),
                show_detail: self.doc.show_detail,
                millis: self.doc.millis,
                window: pixels.into(),
            }));
            self.draw_overlays(&painter, &world, &game, &selected_group);
            self.draw_quad_handles(&mut renderer, &painter, &world, &mut show);
        }
        let hovered = response.hovered() && !on_proof || !self.canvas.is_idle();
        self.canvas.cursor = mouse.map(|mouse| {
            let tool = match self.canvas.drag {
                _ if picking => Tool::Pick,
                Drag::Grab(from) => Tool::Grab(from),
                Drag::Fill(from) => Tool::Fill(from),
                _ if hovered && on_tiles => Tool::Brush,
                _ if hovered && on_quads => Tool::Quads,
                _ => Tool::Away,
            };
            match self.canvas.cursor {
                // The mouse is on the tileset, not on the map.
                Some(last) if picking => Cursor { tool, ..last },
                _ => Cursor {
                    position: game.world(mouse),
                    target: world.world(mouse),
                    layer: self.doc.selected,
                    tool,
                },
            }
        });
        if !picking {
            self.draw_peer_tools(&mut renderer, &painter, window, &mut show);
        }
        if let Some(mouse) = mouse {
            if on_quads {
                if hovered {
                    let at = world.world(mouse);
                    self.draw_quad_tool(&mut renderer, &painter, &world, at, &mut show);
                }
            } else if hovered {
                self.draw_tool(
                    &mut renderer,
                    &painter,
                    &active,
                    active.world(mouse),
                    picking,
                    &mut show,
                );
            }
        }
        renderer.end_frame();
        drop(renderer);
        if !picking {
            self.draw_proof(&painter, &game);
            self.draw_peers(&painter, &game, window);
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
        let anchor = ((mouse - window.min) / window.size()).into();
        let wheel: f32 = ctx.input(|i| {
            let lines = i.events.iter().map(|e| match e {
                eframe::egui::Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta,
                    ..
                } => delta.y / 50.0,
                // Shift turns the wheel sideways on some systems.
                eframe::egui::Event::MouseWheel { delta, .. } if delta.y == 0.0 => delta.x,
                eframe::egui::Event::MouseWheel { delta, .. } => delta.y,
                _ => 0.0,
            });
            lines.sum()
        });
        if wheel != 0.0 {
            match &mut self.brush {
                Some(brush) if modifiers.shift => brush.adjust(wheel.signum() as i16),
                _ => self.doc.camera.zoom_by(1.1f32.powf(-wheel), anchor),
            }
        }
        if typing || modifiers.command {
            return;
        }
        let pressed = |key| ctx.input(|i| i.key_pressed(key));
        let step = if modifiers.shift { 200.0 } else { 64.0 } * scale;
        for (key, x, y) in [
            (Key::A, -1.0, 0.0),
            (Key::D, 1.0, 0.0),
            (Key::W, 0.0, -1.0),
            (Key::S, 0.0, 1.0),
        ] {
            if pressed(key) {
                self.doc.camera.position[0] += x * step;
                self.doc.camera.position[1] += y * step;
            }
        }
        if pressed(Key::Minus) {
            self.doc.camera.zoom_by(1.331, anchor);
        }
        if pressed(Key::Plus) || pressed(Key::Equals) {
            self.doc.camera.zoom_by(1.0 / 1.331, anchor);
        }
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
        if command && response.contains_pointer() {
            if secondary {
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
        let Some(layer) = self.doc.selected else {
            return;
        };
        if response.hovered() && secondary && !modifiers.command {
            self.brush = None;
        }
        if self.canvas.drag == Drag::None && response.contains_pointer() && pressed {
            let fits = |b: &Brush| {
                let kind = self.selected_layer().and_then(Layer::tiles).map(|t| t.kind);
                kind.is_some_and(|k| b.fits(k))
            };
            self.canvas.drag = if modifiers.shift && !picking {
                Drag::Fill(mouse)
            } else if self.brush.as_ref().is_some_and(fits) && !picking {
                self.doc.session.begin_group("Brush");
                let at = tile_at(mouse);
                self.paint_at(layer, at);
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
                line(last, at).for_each(|p| self.paint_at(layer, p));
                self.canvas.drag = Drag::Draw(at);
                if !down {
                    self.doc.session.end_group();
                }
            }
            Drag::Grab(start) if !down => {
                let [x, y, w, h] = tiles_between(start, mouse);
                let Some(tiles) = self.selected_layer().and_then(Layer::tiles) else {
                    return;
                };
                self.brush = match picking {
                    true => Brush::pick(tiles.kind, &self.numbers, x, y, w, h),
                    false => Brush::grab(tiles, x, y, w, h),
                };
                self.picker_pinned = false;
            }
            Drag::Fill(start) if !down => {
                self.doc.session.begin_group("Fill");
                let area = tiles_between(start, mouse);
                paint(
                    &mut self.doc.session,
                    layer,
                    self.brush.as_ref(),
                    area,
                    self.destructive,
                );
                self.doc.session.end_group();
            }
            _ => {}
        }
        if !down {
            self.canvas.drag = Drag::None;
        }
    }

    fn paint_at(&mut self, layer: Id, [x, y]: [i32; 2]) {
        let Some(brush) = &self.brush else { return };
        let area = [x, y, brush.tiles.width as i32, brush.tiles.height as i32];
        paint(
            &mut self.doc.session,
            layer,
            Some(brush),
            area,
            self.destructive,
        );
    }

    /// Selects the topmost layer that has a tile under the mouse.
    fn select_layer_at(&mut self, response: &Response) {
        let Some(mouse) = response.interact_pointer_pos().or(response.hover_pos()) else {
            return;
        };
        let window = response.ctx.screen_rect();
        let aspect = window.width() / window.height();
        let found = self
            .doc
            .session
            .map()
            .groups
            .iter()
            .rev()
            .find_map(|group| {
                let t = Transform {
                    view: self.doc.camera.view(&group.props, aspect),
                    window,
                };
                let [x, y] = tile_at(t.world(mouse));
                let hit = |l: &&Layer| {
                    let tile = l.tiles().and_then(|t| t.get(x, y));
                    !self.doc.hidden.contains(&l.id) && tile.is_some_and(|c| c.index != 0)
                };
                if self.doc.hidden.contains(&group.id) {
                    None
                } else {
                    group.layers.iter().rev().find(hit)
                }
            });
        if let Some(layer) = found {
            self.doc.selected = Some(layer.id);
        }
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
            self.canvas.uploaded_brush = Some(palette);
        }
        show(renderer.draw_tiles(BRUSH, kind, image, [1.0; 4], t.view, [0.0; 2], None));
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
            return show_selection(painter, t, tiles_between(start, mouse));
        }
        if picking {
            if (0..16).contains(&x) && (0..16).contains(&y) {
                let rect = t.tiles([x, y, 1, 1]);
                outline(painter, rect, Color32::WHITE);
                let text = format!("{}", y * 16 + x);
                painter.text(
                    rect.min,
                    Align2::LEFT_TOP,
                    text,
                    FontId::proportional(8.0),
                    Color32::WHITE,
                );
            }
            return;
        }
        let Some(brush) = &self.brush else { return };
        let (kind, image) = self.tile_look();
        if !brush.fits(kind) {
            return;
        }
        if self.canvas.uploaded_brush.as_ref() != Some(brush) {
            renderer.upload_tiles(BRUSH, &brush.tiles);
            self.canvas.uploaded_brush = Some(brush.clone());
        }
        show(renderer.draw_tiles(
            BRUSH,
            kind,
            image,
            [1.0; 4],
            t.view,
            [x as f32, y as f32],
            None,
        ));
        outline(
            painter,
            t.tiles([x, y, brush.tiles.width as i32, brush.tiles.height as i32]),
            Color32::WHITE,
        );
        draw_numbers(
            painter,
            t,
            &Tiles {
                kind,
                ..brush.tiles.clone()
            },
            [x, y],
        );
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
        match self.selected_layer().map(|l| &l.content) {
            Some(LayerContent::Tiles(tiles)) => {
                let size = [0, 0, tiles.width as i32, tiles.height as i32];
                outline(painter, world.tiles(size), Color32::WHITE);
                if self.show_info {
                    each_visible(painter, world, tiles, [0, 0], |rect, cell| {
                        let font = FontId::proportional(rect.height() * 0.3);
                        painter.text(rect.min, Align2::LEFT_TOP, cell.index, font, Color32::WHITE);
                    });
                }
            }
            Some(LayerContent::Sounds { sources, .. }) => {
                for source in sources {
                    let scale = painter.pixels_per_point();
                    let at = world.screen(source.position.map(|v| v as f32 / 1024.0));
                    painter.circle(
                        snap(scale, at),
                        5.0,
                        Color32::from_black_alpha(150),
                        Stroke::new(line_width(scale), Color32::WHITE),
                    );
                }
            }
            _ => {}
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
    fn layer_transform(&self, layer: Id, window: Rect) -> Option<Transform> {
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
            let brush = held.tiles.clone().map(|tiles| Brush { tiles });
            if brush.as_ref().is_some_and(|b| !b.fits(kind)) {
                continue;
            }
            if let Some(Brush { tiles }) = brush {
                let id = peer_brush(client);
                if uploaded.get(&client) != Some(&tiles) {
                    renderer.upload_tiles(id, &tiles);
                    uploaded.insert(client, tiles.clone());
                }
                let (at, tint) = ([x as f32, y as f32], [1.0, 1.0, 1.0, 0.6]);
                show(renderer.draw_tiles(id, kind, image, tint, t.view, at, None));
                draw_numbers(painter, &t, &Tiles { kind, ..tiles }, [x, y]);
            }
            let area = t.tiles([x, y, held.size[0] as i32, held.size[1] as i32]);
            painter.rect_filled(area, 0.0, color.gamma_multiply(0.15));
            outline(painter, area, color);
        }
        self.canvas.uploaded_peers = uploaded;
    }

    fn draw_peers(&self, painter: &Painter, game: &Transform, window: Rect) {
        for (id, peer) in self.other_peers() {
            let Some(cursor) = peer.cursor else { continue };
            // Points at the tiles that it changes, even if their group moves differently.
            let on_layer = cursor.layer.and_then(|l| self.layer_transform(l, window));
            let at = match on_layer {
                Some(t) => t.screen(cursor.target),
                None => game.screen(cursor.position),
            };
            let color = match cursor.tool {
                Tool::Away | Tool::Pick => peer_color(id).gamma_multiply(0.5),
                _ => peer_color(id),
            };
            let scale = painter.pixels_per_point();
            let at = snap(scale, at);
            let shape = vec![
                at,
                at + vec2(0.0, 11.0),
                at + vec2(3.0, 8.5),
                at + vec2(8.0, 8.0),
            ];
            let outline = Stroke::new(line_width(scale), Color32::BLACK);
            painter.add(eframe::egui::Shape::convex_polygon(shape, color, outline));
            let layer = cursor.layer.and_then(|l| self.doc.session.map().layer(l));
            let text = match layer {
                Some(layer) => format!("{} ({})", peer.name, self.layer_label(layer)),
                None => peer.name.clone(),
            };
            let text = match cursor.tool {
                Tool::Pick => format!("{text}: picking tiles"),
                _ => text,
            };
            let galley = painter.layout_no_wrap(text, FontId::proportional(8.0), color);
            let position = at + vec2(9.0, 8.0);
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
