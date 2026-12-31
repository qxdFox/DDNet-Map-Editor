//! Tools to draw and select more than rectangles. With a brush they draw their shape, and without
//! one they select it. DDNet does not have them, only what [`DrawTool::Brush`] does.

use crate::app::Editor;
use crate::canvas::{TILE, Transform, tile_at};
use crate::keybinds::Bind;
use crate::widgets::{Button, Corners, Cut, Look, icon, snap};
use ddmap::Layer;
use eframe::egui::{Color32, Mesh, Painter, Pos2, Rect, Shape as Drawing, Stroke, Ui, pos2, vec2};
use session::brush::{Brush, grab_layers};
use session::shapes::{Kind, Region, Shape, line, without};

#[derive(Clone, Copy, Default, PartialEq)]
pub enum DrawTool {
    /// Paints with the brush, and selects rectangles
    #[default]
    Brush,
    Line,
    Rectangle,
    Ellipse,
    Freehand,
    Bucket,
}

pub struct Info {
    pub tool: DrawTool,
    pub bind: Bind,
    pub name: &'static str,
    pub tooltip: &'static str,
}

const fn info(tool: DrawTool, bind: Bind, name: &'static str, tooltip: &'static str) -> Info {
    Info {
        tool,
        bind,
        name,
        tooltip,
    }
}

pub const TOOLS: [Info; 6] = [
    info(
        DrawTool::Brush,
        Bind::ToolBrush,
        "Brush",
        "[{tool_brush}] Paint freely, or select a rectangle.",
    ),
    info(
        DrawTool::Line,
        Bind::ToolLine,
        "Line",
        "[{tool_line}] Draw or select a line. Hold alt for straight ones.",
    ),
    info(
        DrawTool::Rectangle,
        Bind::ToolRectangle,
        "Rectangle",
        "[{tool_rectangle}] Draw or select a rectangle. Click again for only its outline. Hold alt for a square.",
    ),
    info(
        DrawTool::Ellipse,
        Bind::ToolEllipse,
        "Ellipse",
        "[{tool_ellipse}] Draw or select an ellipse. Click again for only its outline. Hold alt for a circle.",
    ),
    info(
        DrawTool::Freehand,
        Bind::ToolFreehand,
        "Freehand",
        "[{tool_freehand}] Fill or select what you go around with the mouse.",
    ),
    info(
        DrawTool::Bucket,
        Bind::ToolBucket,
        "Bucket",
        "[{tool_bucket}] Fill or select connected tiles that are the same.",
    ),
];

#[derive(Default)]
pub struct State {
    tool: DrawTool,
    /// Whether rectangles and ellipses are empty inside
    is_outline: bool,
    /// Whether the brush was just selected with one of the tools. It is placed then, and the tool
    /// is back when the brush is gone.
    pub is_placing: bool,
    /// Where the mouse was while drawing freehand, in tiles
    path: Vec<[f32; 2]>,
}

impl Editor {
    /// What the left mouse button does on tiles
    pub fn tool(&self) -> DrawTool {
        match self.draw_tools.is_placing && !self.brush.is_empty() {
            true => DrawTool::Brush,
            false => self.draw_tools.tool,
        }
    }

    pub fn choose_tool(&mut self, tool: DrawTool) {
        if !self.canvas.is_idle() {
            return;
        }
        let has_outline = matches!(tool, DrawTool::Rectangle | DrawTool::Ellipse);
        // Choosing it again changes it, and all others start filled.
        let is_again = has_outline && self.tool() == tool;
        self.draw_tools.is_outline = is_again && !self.draw_tools.is_outline;
        self.draw_tools.tool = tool;
        self.draw_tools.is_placing = false;
    }

    /// The shape that is drawn between two tiles, if the tool has one
    pub fn drawn_shape(&self) -> Option<Shape> {
        let state = &self.draw_tools;
        let kind = match self.tool() {
            DrawTool::Brush => return Some(Shape::RECTANGLE),
            DrawTool::Line => Kind::Line,
            DrawTool::Rectangle => Kind::Rectangle,
            DrawTool::Ellipse => Kind::Ellipse,
            DrawTool::Freehand | DrawTool::Bucket => return None,
        };
        Some(Shape {
            kind,
            is_outline: state.is_outline && kind != Kind::Line,
            is_even: self.ctx.input(|i| i.modifiers.alt),
        })
    }

    /// Has to happen in every frame while the mouse button is down.
    pub fn follow_path(&mut self, at: [f32; 2], is_new: bool) {
        let path = &mut self.draw_tools.path;
        if is_new {
            path.clear();
        }
        let at = at.map(|v| v / TILE);
        let is_near = |p: &[f32; 2]| (p[0] - at[0]).hypot(p[1] - at[1]) < 0.2;
        if self.draw_tools.tool == DrawTool::Freehand && !path.last().is_some_and(is_near) {
            path.push(at);
        }
    }

    /// The tiles between two positions, or on the path of the mouse
    pub fn drawn_region(&self, from: [f32; 2], to: [f32; 2], is_filled: bool) -> Option<Region> {
        let size = self.brush_size().filter(|_| is_filled).unwrap_or([1; 2]);
        match self.drawn_shape() {
            Some(shape) => shape.region(tile_at(from), tile_at(to), size),
            None => Region::freehand(&self.draw_tools.path),
        }
    }

    /// Paints a shape, or clears it without a brush.
    pub fn fill_shape(&mut self, from: [f32; 2], to: [f32; 2]) {
        let shape = self.drawn_shape();
        self.doc.session.begin_group("Draw shape");
        match shape.filter(|s| s.kind == Kind::Line && !self.brush.is_empty()) {
            Some(shape) => {
                let [from, to] = [from, to].map(tile_at);
                self.paint_at(from);
                line(from, shape.end(from, to)).for_each(|p| self.paint_at(p));
            }
            None => {
                if let Some(region) = self.drawn_region(from, to, true) {
                    self.paint_area(region.area, Some(&region));
                }
            }
        }
        self.doc.session.end_group();
    }

    /// Copies a shape from the map into the brush.
    pub fn select_region(&mut self, region: &Region) {
        self.brush = self.copy_tiles(region.area, Some(region).filter(|r| !r.is_rectangle()));
        // One tile is what the tools draw with.
        self.draw_tools.is_placing = region.area[2..] != [1, 1];
    }

    pub fn copy_tiles(&self, area: [i32; 4], region: Option<&Region>) -> Vec<Brush> {
        let hookthrough = self.painting_rules().hookthrough;
        let layers = self.tile_layers().into_iter();
        let layers: Vec<_> = layers.map(|l| (l.0, self.doc.tile_offset(l.0))).collect();
        let map = self.doc.session.map();
        grab_layers(map, &layers, area, region, hookthrough)
    }

    /// Fills or selects everything that is connected with the tile at a position.
    pub fn use_bucket(&mut self, at: [f32; 2], is_filled: bool) {
        let Some(id) = self.doc.selected else { return };
        let [x, y] = tile_at(at);
        let offset = self.doc.tile_offset(id);
        let Some(tiles) = self.selected_layer().and_then(Layer::tiles) else {
            return;
        };
        let at = [x - offset[0], y - offset[1]];
        let is_air = tiles.get(at[0], at[1]).is_none_or(|c| c.index == 0);
        if is_air && !is_filled {
            return;
        }
        let Some(region) = Region::connected(tiles, at) else {
            return;
        };
        let region = region.moved(offset);
        if is_filled {
            self.doc.session.begin_group("Fill");
            self.paint_area(region.area, Some(&region));
            self.doc.session.end_group();
        } else {
            self.select_region(&region);
        }
    }

    /// The buttons at the start of a row, unless there is not enough space
    pub fn show_draw_tools(&mut self, ui: &Ui, row: &mut Rect) {
        const WIDTH: f32 = 20.0;
        if row.width() < WIDTH * TOOLS.len() as f32 {
            return;
        }
        let on_tiles = self.selected_layer().is_some_and(|l| l.tiles().is_some());
        for (i, info) in TOOLS.iter().enumerate() {
            let is_chosen = self.draw_tools.tool == info.tool;
            let look = match on_tiles {
                true => Look::selected(is_chosen),
                false => Look::Disabled,
            };
            let text = match info.tool {
                DrawTool::Brush => icon::PAINTBRUSH,
                DrawTool::Bucket => icon::BUCKET,
                _ => "",
            };
            let corners = match i {
                0 => Corners::Left,
                _ if i + 1 == TOOLS.len() => Corners::Right,
                _ => Corners::None,
            };
            let rect = row.cut_left(WIDTH);
            let button = Button::new(text, look, info.tooltip).corners(corners);
            let is_clicked = button.show(ui, rect, ("tool", i)).clicked();
            let is_outline = is_chosen && self.draw_tools.is_outline;
            draw_icon(ui.painter(), rect, info.tool, is_outline);
            if is_clicked && on_tiles {
                self.choose_tool(info.tool);
            }
        }
    }

    pub fn tool_hint(&self) -> &'static str {
        let has_brush = !self.brush.is_empty();
        match self.tool() {
            _ if self.draw_tools.is_placing && has_brush => {
                "Left mouse button places the selection. Right click clears it, to select again."
            }
            DrawTool::Brush if has_brush => {
                "Left mouse button paints, with Shift it fills an area. Right click clears the brush."
            }
            DrawTool::Brush => {
                "Drag to create a brush, Space picks tiles. Right click moves your tee, with Ctrl it selects a layer."
            }
            DrawTool::Bucket if has_brush => {
                "Click to fill connected tiles that are the same. Right click clears the brush."
            }
            DrawTool::Bucket => {
                "Click to select connected tiles that are the same, or hold Space to pick one to fill with."
            }
            _ if has_brush => {
                "Drag to draw the shape. Right click cancels it, or clears the brush."
            }
            _ => "Drag to select the shape, or hold Space to pick a tile to draw it with.",
        }
    }
}

/// The signs for shapes, which look like what is drawn
fn draw_icon(painter: &Painter, rect: Rect, tool: DrawTool, is_outline: bool) {
    let middle = rect.center();
    let stroke = Stroke::new(1.4, Color32::WHITE);
    let points = |points: &[[f32; 2]]| -> Vec<Pos2> {
        points.iter().map(|p| middle + vec2(p[0], p[1])).collect()
    };
    match tool {
        DrawTool::Line => drop(painter.line(points(&[[-4.5, 4.5], [4.5, -4.5]]), stroke)),
        DrawTool::Rectangle => {
            let shape = points(&[[-4.5, -4.0], [4.5, -4.0], [4.5, 4.0], [-4.5, 4.0]]);
            painter.add(match is_outline {
                true => Drawing::closed_line(shape, stroke),
                false => Drawing::convex_polygon(shape, Color32::WHITE, Stroke::NONE),
            });
        }
        DrawTool::Ellipse if is_outline => drop(painter.circle_stroke(middle, 4.5, stroke)),
        DrawTool::Ellipse => drop(painter.circle_filled(middle, 5.0, Color32::WHITE)),
        DrawTool::Freehand => {
            // A loop with a tail, like the lasso of other programs
            let turn = |i: i32| {
                let angle = i as f32 / 20.0 * std::f32::consts::TAU;
                [angle.cos() * 5.5, angle.sin() * 3.5 - 1.5]
            };
            let ring: Vec<_> = (0..20).map(turn).collect();
            painter.add(Drawing::closed_line(points(&ring), stroke));
            painter.line(points(&[[-3.0, 1.5], [-4.0, 3.5], [-2.0, 5.5]]), stroke);
        }
        DrawTool::Brush | DrawTool::Bucket => {}
    }
}

/// Draws tiles with an edge of exactly one pixel, in whole pixels like all outlines.
pub fn draw_region(
    painter: &Painter,
    t: &Transform,
    region: &Region,
    fill: Color32,
    edge: Color32,
) {
    let scale = painter.pixels_per_point();
    let pixel = 1.0 / scale;
    let clip = painter.clip_rect();
    let point = |x: i32, y: i32| snap(scale, t.screen([x, y].map(|v| v as f32 * TILE)));
    let [_, top, _, height] = region.area;
    let first = tile_at(t.world(clip.min))[1].max(top);
    let last = tile_at(t.world(clip.max))[1].min(top + height - 1);
    let mut mesh = Mesh::default();
    let mut add = |min: Pos2, max: Pos2, color: Color32| {
        let rect = Rect::from_min_max(min, max).intersect(clip);
        if rect.is_positive() && color != Color32::TRANSPARENT {
            mesh.add_colored_rect(rect, color);
        }
    };
    for y in first..=last {
        let row = region.row(y);
        for [start, end] in row {
            let (min, max) = (point(*start, y), point(*end, y + 1));
            add(min, max, fill);
            add(min, pos2(min.x + pixel, max.y), edge);
            add(pos2(max.x - pixel, min.y), max, edge);
        }
        for (next, is_below) in [(y - 1, false), (y + 1, true)] {
            for [start, end] in without(row, region.row(next)) {
                let (mut min, mut max) = (point(start, y), point(end, y + 1));
                // Where the edge turns, its parts have to meet.
                min.x -= pixel * region.contains(start - 1, y) as u8 as f32;
                max.x += pixel * region.contains(end, y) as u8 as f32;
                match is_below {
                    true => min.y = max.y - pixel,
                    false => max.y = min.y + pixel,
                }
                add(min, max, edge);
            }
        }
    }
    painter.add(mesh);
}
