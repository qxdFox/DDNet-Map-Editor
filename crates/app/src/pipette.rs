//! Picking colors from the screen, and the colors that were picked before.

use crate::app::Editor;
use crate::widgets::{self, Corners, Look, icon, set_tooltip};
use eframe::egui::*;
use std::sync::Arc;

/// The color that is inserted by clicking on another one with Shift
fn copied() -> Id {
    Id::new("copied color")
}

fn hex([r, g, b, a]: [u8; 4]) -> String {
    format!("{r:02X}{g:02X}{b:02X}{a:02X}")
}

/// Evenly distributed colors to start with
pub fn default_colors() -> [[u8; 4]; 8] {
    std::array::from_fn(|i| {
        let color = ecolor::Hsva::new(i as f32 / 8.0, 1.0, 1.0, 1.0);
        color.to_srgba_unmultiplied()
    })
}

/// Puts a color first, without having it twice.
fn remember(colors: &mut [[u8; 4]; 8], color: [u8; 4]) {
    let last = colors.iter().position(|c| *c == color).unwrap_or(7);
    colors[..=last].rotate_right(1);
    colors[0] = color;
}

/// Makes a color available for other color buttons and other programs.
pub fn copy(ctx: &Context, color: [u8; 4]) {
    ctx.copy_text(hex(color));
    ctx.data_mut(|d| d.insert_temp(copied(), color));
}

/// A button that opens a color picker
fn edit_button(ui: &mut Ui, color: &mut [u8; 4]) -> Response {
    let in_menu = |s: &UiStack| matches!(s.kind(), Some(UiKind::Menu | UiKind::Popup));
    if !ui.stack().iter().any(in_menu) {
        return ui.color_edit_button_srgba_unmultiplied(color);
    }
    // The popup of that button would close the options in which it is.
    let [r, g, b, a] = *color;
    let button = Button::new("").min_size(ui.spacing().interact_size);
    let (button, _) = containers::menu::SubMenuButton::from_button(button).ui(ui, |ui| {
        // Gray and black have no hue, so the last one has to be remembered.
        let key = ui.id().with("color");
        let known = ui.data(|d| d.get_temp::<ecolor::Hsva>(key));
        let known = known.filter(|c| c.to_srgba_unmultiplied() == *color);
        let mut new = known.unwrap_or_else(|| ecolor::Hsva::from_srgba_unmultiplied(*color));
        ui.spacing_mut().slider_width = 200.0;
        if color_picker::color_picker_hsva_2d(ui, &mut new, color_picker::Alpha::OnlyBlend) {
            *color = new.to_srgba_unmultiplied();
        }
        ui.data_mut(|d| d.insert_temp(key, new));
    });
    let shown = Color32::from_rgba_unmultiplied(r, g, b, a);
    color_picker::show_color_at(ui.painter(), shown, button.rect);
    button
}

/// A button to edit a color. With Shift, a right click copies it and a left click inserts the
/// copied one. Returns whether it was changed.
pub fn color_button(ui: &mut Ui, color: &mut [u8; 4]) -> bool {
    let old = *color;
    // The button of egui would open its popup.
    if ui.input(|i| i.modifiers.shift) {
        let size = ui.spacing().interact_size;
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let [r, g, b, a] = old;
        let shown = Color32::from_rgba_unmultiplied(r, g, b, a);
        color_picker::show_color_at(ui.painter(), shown, rect);
        if response.secondary_clicked() {
            copy(ui.ctx(), old);
        }
        if response.clicked() {
            *color = ui.data(|d| d.get_temp(copied())).unwrap_or(old);
        }
        if response.hovered() {
            let text = "Shift+right click to copy this color. Shift+left click to insert the copied color.";
            set_tooltip(ui.ctx(), text);
        }
    } else if edit_button(ui, color).hovered() {
        let text = "Click to edit the color. Shift+right click to copy it. Shift+left click to insert the copied color.";
        set_tooltip(ui.ctx(), text);
    }
    *color != old
}

/// A picture of the window from when the pipette was started, once it exists
#[derive(Default)]
pub struct Pipette {
    image: Option<Arc<ColorImage>>,
}

impl Editor {
    pub fn toggle_pipette(&mut self) {
        if self.pipette.take().is_none() {
            // Colors are taken from one picture, so nothing may move meanwhile.
            self.doc.animate = false;
            self.pipette = Some(Pipette::default());
            self.ctx
                .send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
        }
    }

    /// The button for the pipette and as many colors as there is space for
    pub fn show_palette(&mut self, ui: &mut Ui, mut row: Rect) {
        const COLOR: f32 = 20.0;
        const GAP: f32 = 2.0;
        let count = ((row.width() - 40.0) / (COLOR + GAP)).clamp(0.0, 8.0) as usize;
        row.min.x = row.max.x - count as f32 * (COLOR + GAP) - 32.0;
        let tooltip =
            "[Ctrl+Shift+C] Color pipette. Pick a color from the screen by clicking on it.";
        let mut rect = row;
        rect.max.x = rect.min.x + 30.0;
        let look = Look::selected(self.pipette.is_some());
        let button = widgets::Button::new(icon::EYE_DROPPER, look, tooltip).corners(Corners::All);
        if button.show(ui, rect, "pipette").clicked() {
            self.toggle_pipette();
        }
        for (i, color) in self.saved_colors.iter_mut().take(count).enumerate() {
            let left = rect.max.x + GAP + i as f32 * (COLOR + GAP);
            let at = Rect::from_min_size(pos2(left, row.min.y), vec2(COLOR, row.height()));
            let builder = UiBuilder::new().max_rect(at).id_salt(("color", i));
            ui.scope_builder(builder, |ui| {
                ui.spacing_mut().interact_size = at.size();
                color_button(ui, color);
            });
        }
    }

    pub fn show_pipette(&mut self) {
        let Some(pipette) = &mut self.pipette else {
            return;
        };
        let ctx = self.ctx.clone();
        for event in ctx.input(|i| i.raw.events.clone()) {
            if let Event::Screenshot { image, .. } = event {
                pipette.image = Some(image);
            }
        }
        if pipette.image.is_none() {
            ctx.request_repaint();
        }
        let screen = ctx.screen_rect();
        let scale = ctx.pixels_per_point();
        let mut picked = None;
        let area = Area::new("pipette".into())
            .order(Order::Tooltip)
            .fixed_pos(screen.min)
            .constrain(false);
        let response = area.show(&ctx, |ui| {
            let response = ui.allocate_response(screen.size(), Sense::click());
            let (Some(image), Some(mouse)) = (&pipette.image, ctx.pointer_latest_pos()) else {
                return response;
            };
            let [width, height] = image.size;
            let at = (mouse - screen.min) * scale;
            let pixel = |v: f32, size: usize| (v.max(0.0) as usize).min(size - 1);
            let color = image[(pixel(at.x, width), pixel(at.y, height))];
            let [r, g, b, _] = color.to_array();
            picked = Some([r, g, b, 255]);
            let size = vec2(80.0, 22.0);
            // On the other side of the mouse at the edges of the window
            let side = |v: f32, size: f32, end: f32| match v + 12.0 + size > end {
                true => v - 8.0 - size,
                false => v + 12.0,
            };
            let corner = pos2(
                side(mouse.x, size.x, screen.max.x),
                side(mouse.y, size.y, screen.max.y),
            );
            let label = Rect::from_min_size(corner, size);
            let painter = ui.painter();
            painter.rect_filled(label, 3.0, Color32::from_black_alpha(200));
            let square = Rect::from_min_size(corner + Vec2::splat(4.0), Vec2::splat(14.0));
            painter.rect_filled(square, 2.0, color);
            painter.text(
                pos2(square.max.x + 5.0, square.center().y),
                Align2::LEFT_CENTER,
                format!("#{r:02X}{g:02X}{b:02X}"),
                FontId::proportional(10.0),
                Color32::WHITE,
            );
            response
        });
        ctx.set_cursor_icon(CursorIcon::Crosshair);
        let text = "Left click to pick a color from the screen. Right click to cancel.";
        set_tooltip(&ctx, text);
        let response = response.inner;
        if let Some(color) = picked.filter(|_| response.clicked()) {
            copy(&ctx, color);
            remember(&mut self.saved_colors, color);
            self.pipette = None;
            self.notify(format!(
                "Copied #{}. Shift+click on another color to insert it.",
                &hex(color)[..6]
            ));
        } else if response.secondary_clicked() || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.pipette = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_remembered_once() {
        let mut colors: [[u8; 4]; 8] = std::array::from_fn(|i| [i as u8; 4]);
        remember(&mut colors, [3; 4]);
        assert_eq!(colors.map(|c| c[0]), [3, 0, 1, 2, 4, 5, 6, 7]);
        remember(&mut colors, [9; 4]);
        assert_eq!(colors.map(|c| c[0]), [9, 3, 0, 1, 2, 4, 5, 6]);
        assert_eq!(hex([255, 0, 16, 171]), "FF0010AB");
    }
}
