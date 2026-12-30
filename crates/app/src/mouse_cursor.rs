//! Draws DDNet's cursor in place of the one of the system.

use crate::app::Editor;
use crate::assets;
use eframe::egui::*;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

const SIZE: f32 = 16.0;

pub struct MouseCursor {
    normal: TextureHandle,
    resize: TextureHandle,
    /// The one of the game, for testing
    game: TextureHandle,
}

impl MouseCursor {
    pub fn new(ctx: &Context) -> Self {
        let load = |name| {
            let pixels = assets::editor_image(name);
            let size = [pixels.width as usize, pixels.height as usize];
            let image = ColorImage::from_rgba_unmultiplied(size, &pixels.data);
            ctx.load_texture(name, image, TextureOptions::LINEAR)
        };
        Self {
            normal: load("cursor"),
            resize: load("cursor_resize"),
            game: load("gui_cursor"),
        }
    }

    /// The tip is at the position.
    pub fn draw_game(&self, painter: &Painter, tip: Pos2, size: f32) {
        draw(painter, &self.game, tip, size, Color32::WHITE);
    }

    /// The cursor of somebody else
    pub fn draw_peer(&self, painter: &Painter, tip: Pos2, color: Color32) {
        draw(painter, &self.normal, tip, SIZE, color);
    }

    fn draw_resize(&self, painter: &Painter, middle: Pos2, angle: f32) {
        let mut mesh = Mesh::with_texture(self.resize.id());
        let rect = Rect::from_center_size(middle, Vec2::splat(SIZE));
        mesh.add_rect_with_uv(rect, WHOLE, Color32::WHITE);
        mesh.rotate(emath::Rot2::from_angle(angle), middle);
        painter.add(mesh);
    }
}

const WHOLE: Rect = Rect {
    min: Pos2::ZERO,
    max: pos2(1.0, 1.0),
};

fn draw(painter: &Painter, picture: &TextureHandle, tip: Pos2, size: f32, color: Color32) {
    let rect = Rect::from_min_size(tip, Vec2::splat(size));
    painter.image(picture.id(), rect, WHOLE, color);
}

/// How the arrows are turned if something can be resized or dragged
fn resize_angle(icon: CursorIcon) -> Option<f32> {
    use CursorIcon::*;
    Some(match icon {
        ResizeHorizontal | ResizeColumn | ResizeEast | ResizeWest => 0.0,
        ResizeVertical | ResizeRow | ResizeNorth | ResizeSouth => FRAC_PI_2,
        ResizeNwSe | ResizeNorthWest | ResizeSouthEast => FRAC_PI_4,
        ResizeNeSw | ResizeNorthEast | ResizeSouthWest => -FRAC_PI_4,
        _ => return Option::None,
    })
}

impl Editor {
    /// Has to come after everything that chooses a cursor.
    pub fn show_mouse_cursor(&self) {
        let ctx = &self.ctx;
        let icon = ctx.output(|o| o.cursor_icon);
        let place = self.held_mouse.place().or(ctx.pointer_latest_pos());
        // The system still shows its own when something is dragged out of the window.
        let Some(at) = place.filter(|at| ctx.screen_rect().contains(*at)) else {
            return;
        };
        if icon == CursorIcon::None {
            return;
        }
        ctx.set_cursor_icon(CursorIcon::None);
        // It must not get into the picture that colors are taken from.
        if self.pipette.as_ref().is_some_and(|p| p.is_waiting()) {
            return;
        }
        let painter = ctx.layer_painter(LayerId::debug());
        let cursor = &self.mouse_cursor;
        match resize_angle(icon) {
            Some(angle) => cursor.draw_resize(&painter, at, angle),
            None if self.play.is_some() => cursor.draw_game(&painter, at, SIZE),
            None => draw(&painter, &cursor.normal, at, SIZE, Color32::WHITE),
        }
    }
}
