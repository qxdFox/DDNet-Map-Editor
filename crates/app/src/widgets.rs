//! The look of DDNet's editor: sizes, colors and buttons.

use eframe::egui::*;

/// All sizes are for a window height of 600, like in DDNet, and scale with the window.
pub const DESIGN_HEIGHT: f32 = 600.0;

pub mod icon {
    pub const ROTATE_LEFT: &str = "\u{f0e2}";
    pub const ROTATE_RIGHT: &str = "\u{f01e}";
    pub const FLIP_X: &str = "\u{f337}";
    pub const FLIP_Y: &str = "\u{f07d}";
    pub const TO_START: &str = "\u{f048}";
    pub const GRID: &str = "\u{f84c}";
    pub const BRUSH: &str = "\u{f55d}";
    pub const EYE: &str = "\u{f06e}";
    pub const EYE_SLASH: &str = "\u{f070}";
    pub const IMAGE: &str = "\u{f03e}";
    pub const LAYERS: &str = "\u{f5fd}";
    pub const MAGNIFIER: &str = "\u{f002}";
    pub const PAUSE: &str = "\u{f04c}";
    pub const PLAY: &str = "\u{f04b}";
    pub const REDO: &str = "\u{f2f9}";
    pub const UNDO: &str = "\u{f2ea}";
}

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Normal,
    Selected,
    /// Physics layers in the list
    Dim,
    DimSelected,
    Good,
    Disabled,
}

impl Look {
    pub fn selected(selected: bool) -> Self {
        if selected {
            Self::Selected
        } else {
            Self::Normal
        }
    }

    pub fn enabled(enabled: bool) -> Self {
        if enabled {
            Self::Normal
        } else {
            Self::Disabled
        }
    }

    fn color(self, hovered: bool) -> Color32 {
        let ((r, g, b), alpha, hover) = match self {
            Self::Normal => ((1, 1, 1), 0.5, 0.75),
            Self::Selected => ((1, 0, 0), 0.5, 0.75),
            Self::Dim => ((1, 1, 1), 0.2, 0.4),
            Self::DimSelected => ((1, 0, 0), 0.2, 0.4),
            Self::Good => ((0, 1, 0), 0.5, 0.75),
            Self::Disabled => ((0, 0, 0), 0.5, 0.5),
        };
        let alpha = if hovered { hover } else { alpha };
        Color32::from_rgba_unmultiplied(r * 255, g * 255, b * 255, (alpha * 255.0) as u8)
    }
}

fn font(text: &str, size: f32) -> FontId {
    let is_icon = text
        .chars()
        .next()
        .is_some_and(|c| ('\u{e000}'..'\u{f900}').contains(&c));
    let family = if is_icon {
        FontFamily::Name("icons".into())
    } else {
        FontFamily::Proportional
    };
    FontId::new(size, family)
}

pub struct Button<'a> {
    pub text: &'a str,
    pub look: Look,
    pub tooltip: &'a str,
    pub size: f32,
    pub left_aligned: bool,
}

impl<'a> Button<'a> {
    pub fn new(text: &'a str, look: Look, tooltip: &'a str) -> Self {
        Self {
            text,
            look,
            tooltip,
            size: 10.0,
            left_aligned: false,
        }
    }

    pub fn show(self, ui: &Ui, rect: Rect, id: impl std::hash::Hash) -> Response {
        let response = ui.interact(rect, ui.id().with(id), Sense::click());
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(rect, 3.0, self.look.color(response.hovered()));
        let (align, position) = match self.left_aligned {
            true => (Align2::LEFT_CENTER, rect.left_center() + vec2(4.0, 0.0)),
            false => (Align2::CENTER_CENTER, rect.center()),
        };
        let color = if self.look == Look::Disabled {
            Color32::GRAY
        } else {
            Color32::WHITE
        };
        painter.text(
            position,
            align,
            self.text,
            font(self.text, self.size),
            color,
        );
        if self.tooltip.is_empty() {
            response
        } else {
            response.on_hover_text(self.tooltip)
        }
    }
}

/// Cuts pieces off a rectangle, the way DDNet lays out its interface.
pub trait Cut {
    fn cut_left(&mut self, width: f32) -> Rect;
    fn cut_right(&mut self, width: f32) -> Rect;
    fn cut_top(&mut self, height: f32) -> Rect;
    fn cut_bottom(&mut self, height: f32) -> Rect;
}

impl Cut for Rect {
    fn cut_left(&mut self, width: f32) -> Rect {
        let (cut, rest) = self.split_left_right_at_x((self.left() + width).min(self.right()));
        *self = rest;
        cut
    }

    fn cut_right(&mut self, width: f32) -> Rect {
        let (rest, cut) = self.split_left_right_at_x((self.right() - width).max(self.left()));
        *self = rest;
        cut
    }

    fn cut_top(&mut self, height: f32) -> Rect {
        let (cut, rest) = self.split_top_bottom_at_y((self.top() + height).min(self.bottom()));
        *self = rest;
        cut
    }

    fn cut_bottom(&mut self, height: f32) -> Rect {
        let (rest, cut) = self.split_top_bottom_at_y((self.bottom() - height).max(self.top()));
        *self = rest;
        cut
    }
}

pub fn setup(ctx: &Context) {
    let mut fonts = FontDefinitions::empty();
    fonts.font_data.insert(
        "text".into(),
        FontData::from_static(crate::assets::FONT).into(),
    );
    fonts.font_data.insert(
        "icons".into(),
        FontData::from_static(crate::assets::ICON_FONT).into(),
    );
    let text = vec!["text".to_owned(), "icons".to_owned()];
    fonts
        .families
        .insert(FontFamily::Proportional, text.clone());
    fonts.families.insert(FontFamily::Monospace, text);
    fonts.families.insert(
        FontFamily::Name("icons".into()),
        vec!["icons".into(), "text".into()],
    );
    ctx.set_fonts(fonts);

    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.set_theme(Theme::Dark);
    ctx.all_styles_mut(|style| {
        for font in style.text_styles.values_mut() {
            font.size = 9.0;
        }
        style.animation_time = 0.0;
        style.spacing.item_spacing = vec2(4.0, 3.0);
        style.spacing.button_padding = vec2(4.0, 1.0);
        style.spacing.interact_size = vec2(24.0, 13.0);
        style.spacing.icon_width = 9.0;
        style.spacing.icon_width_inner = 5.0;
        style.spacing.menu_margin = Margin::same(5);
        style.spacing.window_margin = Margin::same(6);
        style.interaction.selectable_labels = false;
        let visuals = &mut style.visuals;
        visuals.window_fill = Color32::from_black_alpha(235);
        visuals.panel_fill = Color32::BLACK;
        visuals.window_stroke = Stroke::new(1.0, Color32::from_gray(110));
        visuals.window_shadow = Shadow::NONE;
        visuals.popup_shadow = Shadow::NONE;
        visuals.window_corner_radius = CornerRadius::same(3);
        visuals.menu_corner_radius = CornerRadius::same(3);
        visuals.override_text_color = Some(Color32::WHITE);
        visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(255, 0, 0, 128);
        let w = &mut visuals.widgets;
        for (state, alpha) in [
            (&mut w.inactive, 70),
            (&mut w.hovered, 110),
            (&mut w.active, 130),
            (&mut w.open, 90),
        ] {
            let fill = Color32::from_white_alpha(alpha);
            (state.bg_fill, state.weak_bg_fill) = (fill, fill);
            state.bg_stroke = Stroke::NONE;
            state.corner_radius = CornerRadius::same(3);
            state.expansion = 0.0;
        }
    });
}
