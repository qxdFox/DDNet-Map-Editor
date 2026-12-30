//! The look of DDNet's editor: sizes, colors and buttons.

use eframe::egui::*;
use std::sync::Arc;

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
    pub const EYE_DROPPER: &str = "\u{f1fb}";
    pub const EYE: &str = "\u{f06e}";
    pub const GAMEPAD: &str = "\u{f11b}";
    pub const EYE_SLASH: &str = "\u{f070}";
    pub const IMAGE: &str = "\u{f03e}";
    pub const LAYERS: &str = "\u{f5fd}";
    pub const MAGNIFIER: &str = "\u{f002}";
    pub const PAUSE: &str = "\u{f04c}";
    pub const STOP: &str = "\u{f04d}";
    pub const PLAY: &str = "\u{f04b}";
    pub const REDO: &str = "\u{f2f9}";
    pub const CHEVRON_DOWN: &str = "\u{f13a}";
    pub const CIRCLE: &str = "\u{f111}";
    pub const MINUS: &str = "\u{f068}";
    pub const MUSIC: &str = "\u{f001}";
    pub const TRASH: &str = "\u{f1f8}";
    pub const SORT_UP: &str = "\u{f0de}";
    pub const SORT_DOWN: &str = "\u{f0dd}";
    pub const PENCIL: &str = "\u{f303}";
    pub const ARROWS_ROTATE: &str = "\u{f021}";
    pub const PLUS: &str = "\u{2b}";
    pub const XMARK: &str = "\u{f00d}";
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
    /// Images and sounds that no layer uses
    Unused,
    SelectedUnused,
    /// Images that not everybody has
    Wrong,
    /// With its own color
    Color(Color32),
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

    /// For everything that is not a [`Button`]
    pub fn fill(self, ui: &Ui, hovered: bool) -> Color32 {
        self.color(hovered, ui.visuals().dark_mode)
    }

    fn color(self, hovered: bool, dark: bool) -> Color32 {
        if let Self::Color(color) = self {
            return color.gamma_multiply(if hovered { 1.0 } else { 0.75 });
        }
        let ((r, g, b), alpha, hover) = match self {
            Self::Normal if dark => ((1, 1, 1), 0.13, 0.25),
            Self::Dim if dark => ((1, 1, 1), 0.06, 0.15),
            Self::Selected if dark => ((1, 0, 0), 0.42, 0.6),
            Self::Good if dark => ((0, 1, 0), 0.3, 0.45),
            Self::Normal => ((1, 1, 1), 0.5, 0.75),
            Self::Selected => ((1, 0, 0), 0.5, 0.75),
            Self::Dim => ((1, 1, 1), 0.2, 0.4),
            Self::DimSelected => ((1, 0, 0), 0.2, 0.4),
            Self::Good => ((0, 1, 0), 0.5, 0.75),
            Self::Unused => ((0, 0, 1), 0.5, 0.75),
            Self::SelectedUnused => ((1, 0, 1), 0.5, 0.75),
            Self::Wrong => ((1, 0, 0), 0.875, 1.0),
            Self::Disabled | Self::Color(_) => ((0, 0, 0), 0.5, 0.5),
        };
        let alpha = if hovered { hover } else { alpha };
        Color32::from_rgba_unmultiplied(r * 255, g * 255, b * 255, (alpha * 255.0) as u8)
    }
}

fn font(text: &str, size: f32) -> FontId {
    let is_icon = text
        .chars()
        .next()
        .is_some_and(|c| ('\u{e000}'..'\u{f900}').contains(&c) || text == icon::PLUS);
    let family = if is_icon {
        FontFamily::Name("icons".into())
    } else {
        FontFamily::Proportional
    };
    FontId::new(size, family)
}

/// Which corners of a button are round. Buttons that belong together touch each other, and only
/// the outer corners of such a group are round.
#[derive(Clone, Copy)]
pub enum Corners {
    All,
    None,
    Left,
    Right,
    Top,
}

impl From<Corners> for CornerRadius {
    fn from(corners: Corners) -> Self {
        let [nw, ne, sw, se] = match corners {
            Corners::All => [3; 4],
            Corners::None => [0; 4],
            Corners::Left => [3, 0, 3, 0],
            Corners::Right => [0, 3, 0, 3],
            Corners::Top => [3, 3, 0, 0],
        };
        Self { nw, ne, sw, se }
    }
}

pub struct Button<'a> {
    pub text: &'a str,
    pub look: Look,
    pub tooltip: &'a str,
    pub size: f32,
    pub left_aligned: bool,
    pub corners: Corners,
    /// Kept free on the left and right of the text
    pub margin: f32,
    /// Whether it can be dragged to another place
    pub movable: bool,
}

impl<'a> Button<'a> {
    pub fn new(text: &'a str, look: Look, tooltip: &'a str) -> Self {
        Self {
            text,
            look,
            tooltip,
            size: 10.0,
            left_aligned: false,
            corners: Corners::All,
            margin: 1.0,
            movable: false,
        }
    }

    pub fn corners(self, corners: Corners) -> Self {
        Self { corners, ..self }
    }

    pub fn margin(self, margin: f32) -> Self {
        Self { margin, ..self }
    }

    pub fn movable(self) -> Self {
        Self {
            movable: true,
            ..self
        }
    }

    pub fn size(self, size: f32) -> Self {
        Self { size, ..self }
    }

    pub fn show(self, ui: &Ui, rect: Rect, id: impl std::hash::Hash) -> Response {
        let response = ui.interact(rect, ui.id().with(id), Sense::click_and_drag());
        if !self.movable {
            crate::held_button::is_only_clicked(&response);
        }
        let painter = ui.painter();
        painter.rect_filled(
            rect,
            self.corners,
            self.look.color(response.hovered(), ui.visuals().dark_mode),
        );
        let inner = rect.shrink2(vec2(self.margin, 0.0));
        let font = font(self.text, self.size);
        let mut job = text::LayoutJob::simple_singleline(self.text.into(), font, Color32::WHITE);
        job.wrap = text::TextWrapping::truncate_at_width(inner.width());
        let galley = painter.layout_job(job);
        let align = match self.left_aligned {
            true => Align2::LEFT_CENTER,
            false => Align2::CENTER_CENTER,
        };
        let position = align.align_size_within_rect(galley.size(), inner).min;
        painter.galley(position, galley, Color32::WHITE);
        if response.hovered() && !self.tooltip.is_empty() {
            set_tooltip(ui.ctx(), self.tooltip);
        }
        response
    }
}

/// Buttons of the same width that touch each other and fill the row. Returns which one was clicked.
pub fn button_row(
    ui: &mut Ui,
    height: f32,
    id: &str,
    buttons: &[(&str, Look, &str)],
) -> Option<usize> {
    let size = vec2(ui.available_width(), height);
    let mut rest = ui.allocate_space(size).1;
    let width = size.x / buttons.len() as f32;
    let last = buttons.len().saturating_sub(1);
    let mut clicked = None;
    for (i, (text, look, tooltip)) in buttons.iter().enumerate() {
        let corners = match i {
            _ if last == 0 => Corners::All,
            0 => Corners::Left,
            _ if i == last => Corners::Right,
            _ => Corners::None,
        };
        let rect = if i == last {
            rest
        } else {
            rest.cut_left(width)
        };
        let button = Button::new(text, *look, tooltip).corners(corners);
        if button.show(ui, rect, (id, i)).clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

/// Whether the mouse is over a widget and not used by another one, such as an edge that is dragged
pub fn is_free(response: &Response) -> bool {
    response.contains_pointer() && response.hovered()
}

/// Behind what is chosen in menus and popups
pub fn chosen_color() -> Color32 {
    Color32::from_rgba_unmultiplied(255, 0, 0, 128)
}

/// Entries that are red when they are chosen. Those of egui have the color of selected text.
pub trait Choice {
    fn choice(&mut self, chosen: bool, text: impl Into<WidgetText>) -> Response;

    fn choice_value<V: PartialEq>(
        &mut self,
        current: &mut V,
        value: V,
        text: impl Into<WidgetText>,
    ) -> Response;
}

impl Choice for Ui {
    fn choice(&mut self, chosen: bool, text: impl Into<WidgetText>) -> Response {
        let mut button = eframe::egui::Button::selectable(chosen, text.into());
        if chosen {
            button = button.fill(chosen_color());
        }
        self.add(button)
    }

    fn choice_value<V: PartialEq>(
        &mut self,
        current: &mut V,
        value: V,
        text: impl Into<WidgetText>,
    ) -> Response {
        let mut response = self.choice(*current == value, text);
        if response.clicked() && *current != value {
            *current = value;
            response.mark_changed();
        }
        response
    }
}

/// The title of a part of a list
pub fn list_title(ui: &mut Ui, text: &str) {
    let rect = ui.allocate_space(vec2(ui.available_width(), 15.0)).1;
    let font = FontId::proportional(12.0);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        font,
        Color32::WHITE,
    );
}

/// The line below a part of a list
pub fn list_separator(ui: &mut Ui) {
    let rect = ui.allocate_space(vec2(ui.available_width(), 5.0)).1;
    let scale = ui.ctx().pixels_per_point();
    let line = Rect::from_min_size(
        snap(scale, rect.left_center()),
        vec2(rect.width(), line_width(scale)),
    );
    ui.painter().rect_filled(line, 0.0, Color32::WHITE);
}

/// A row of a list with text in several colors, cut off where it does not fit
pub fn list_row(ui: &mut Ui, height: f32, chosen: bool, parts: &[(&str, Color32)]) -> Response {
    let size = vec2(ui.available_width(), height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = match chosen {
        true => Some(chosen_color()),
        false if response.hovered() => Some(ui.visuals().widgets.hovered.weak_bg_fill),
        false => None,
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, 3.0, fill);
    }
    let mut text = text::LayoutJob::default();
    for (part, color) in parts {
        let format = TextFormat::simple(FontId::proportional(10.0), *color);
        text.append(&part.replace(['\n', '\r'], " "), 0.0, format);
    }
    text.wrap = text::TextWrapping::truncate_at_width(size.x - 6.0);
    let text = ui.fonts(|f| f.layout_job(text));
    let at = rect.left_center() + vec2(3.0, -text.size().y / 2.0);
    ui.painter().galley(at, text, Color32::WHITE);
    response
}

/// Whether a row of a list has to be shown. Long lists are mostly scrolled out of view, but a row has
/// to stay as long as its popup is open. A few more rows on both sides are there before they come into
/// view.
pub fn is_row_needed(ui: &Ui, rect: Rect) -> bool {
    const MARGIN: f32 = 40.0;
    ui.is_rect_visible(rect.expand2(vec2(0.0, MARGIN))) || Popup::is_any_open(ui.ctx())
}

/// How far the mouse wheel was turned in this frame
pub fn wheel(ctx: &Context) -> f32 {
    ctx.input(|i| {
        let lines = i.events.iter().map(|e| match e {
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta,
                ..
            } => delta.y / 50.0,
            // Shift turns the wheel sideways on some systems.
            Event::MouseWheel { delta, .. } if delta.y == 0.0 => delta.x,
            Event::MouseWheel { delta, .. } => delta.y,
            _ => 0.0,
        });
        lines.sum()
    })
}

/// A rounded square with an X in it when it is checked, like in DDNet's menus.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, label: &str) -> Response {
    const BOX: f32 = 12.0;
    let galley = ui
        .painter()
        .layout_no_wrap(label.into(), font(label, 10.0), Color32::WHITE);
    let gap = if label.is_empty() { 0.0 } else { 5.0 };
    let size = vec2(BOX + gap + galley.size().x, BOX.max(galley.size().y));
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *checked ^= true;
        response.mark_changed();
    }
    let square = Align2::LEFT_CENTER.align_size_within_rect(Vec2::splat(BOX), rect);
    let alpha = if response.hovered() { 96 } else { 64 };
    let fill = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
    let painter = ui.painter();
    painter.rect_filled(square, 3.0, fill);
    if *checked {
        painter.text(
            square.center(),
            Align2::CENTER_CENTER,
            icon::XMARK,
            font(icon::XMARK, BOX * 0.8),
            Color32::WHITE,
        );
    }
    let position = pos2(
        square.right() + gap,
        rect.center().y - galley.size().y / 2.0,
    );
    painter.galley(position, galley, Color32::WHITE);
    response
}

fn tooltip_id() -> Id {
    Id::new("tooltip in the status bar")
}

/// Like DDNet, tooltips are not shown at the mouse but in the status bar.
pub fn set_tooltip(ctx: &Context, text: &str) {
    ctx.data_mut(|d| d.insert_temp(tooltip_id(), text.to_owned()));
}

pub fn take_tooltip(ctx: &Context) -> Option<String> {
    ctx.data_mut(|d| d.remove_temp(tooltip_id()))
}

/// Width in points of outlines that are one point thick, rounded to whole pixels. Together with
/// [`snap`], this makes them look the same on all sides, everywhere and in every resolution.
pub fn line_width(pixels_per_point: f32) -> f32 {
    pixels_per_point.round().max(1.0) / pixels_per_point
}

/// The corner between pixels that is closest to a position
pub fn snap(pixels_per_point: f32, position: Pos2) -> Pos2 {
    (position * pixels_per_point).round() / pixels_per_point
}

/// Gives all text of this frame the faint dark outline of DDNet's text. `skip` is the number of
/// shapes on the background that stay as they are.
pub fn outline_text(ctx: &Context, background: LayerId, skip: usize) {
    let pixel = 1.0 / ctx.pixels_per_point();
    let layers: Vec<LayerId> = ctx.memory(|m| m.layer_ids().collect());
    let others = layers.into_iter().filter(|l| *l != background);
    ctx.graphics_mut(|graphics| {
        for (layer, skip) in others.map(|l| (l, 0)).chain([(background, skip)]) {
            let Some(list) = graphics.get_mut(layer) else {
                continue;
            };
            for index in skip..list.next_idx().0 {
                list.mutate_shape(layers::ShapeIdx(index), |s| {
                    // Long lists are mostly scrolled out of view.
                    if s.clip_rect.intersects(s.shape.visual_bounding_rect()) {
                        add_outline(&mut s.shape, pixel);
                    }
                });
            }
        }
    });
}

/// Whether something is drawn behind the letters, like the color of selected text
fn has_background(row: &epaint::text::PlacedRow) -> bool {
    let (mesh, letters) = (&row.visuals.mesh, &row.visuals.glyph_vertex_range);
    // egui adds it before the letters, but with vertices after theirs.
    let first = mesh.indices.first();
    first.is_some_and(|i| !letters.contains(&(*i as usize)))
}

fn add_outline(shape: &mut Shape, pixel: f32) {
    let text = match shape {
        Shape::Text(text) => text,
        Shape::Vec(shapes) => return shapes.iter_mut().for_each(|s| add_outline(s, pixel)),
        _ => return,
    };
    let size = text
        .galley
        .job
        .sections
        .first()
        .map_or(0.0, |s| s.format.font_id.size);
    // DDNet's outline gets thicker at 18 pixels.
    let width = if size / pixel >= 17.9 { 2.0 } else { 1.0 } * pixel;
    let mut plain = text.clone();
    // Only the letters get an outline. What is behind selected ones would add up to a solid color.
    if plain.galley.rows.iter().any(has_background) {
        let galley = Arc::make_mut(&mut plain.galley);
        for row in galley.rows.iter_mut().filter(|r| has_background(r)) {
            let visuals = &mut Arc::make_mut(&mut row.row).visuals;
            let letters = visuals.glyph_vertex_range.clone();
            let indices = &mut visuals.mesh.indices;
            indices.retain(|i| letters.contains(&(*i as usize)));
            visuals.glyph_index_start = 0;
        }
    }
    let mut shapes = Vec::with_capacity(9);
    for i in 0..8 {
        let mut copy = plain.clone();
        copy.pos += Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4) * width;
        // About three of the copies overlap next to an edge, which gives DDNet's 30%.
        copy.override_text_color = Some(Color32::from_black_alpha(32));
        shapes.push(Shape::Text(copy));
    }
    shapes.push(shape.clone());
    *shape = Shape::Vec(shapes);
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

/// The two styles are in egui's slots for light and dark, so `dark_mode` in the visuals tells
/// which one is used. "Light" is how DDNet looks.
pub fn set_dark_mode(ctx: &Context, dark: bool) {
    let (theme, title_bar) = match dark {
        true => (Theme::Dark, SystemTheme::Dark),
        false => (Theme::Light, SystemTheme::SystemDefault),
    };
    ctx.set_theme(theme);
    ctx.send_viewport_cmd(ViewportCommand::SetTheme(title_bar));
}

/// How bright the texture of the panels is drawn
pub fn panel_tint(ui: &Ui) -> Color32 {
    Color32::from_gray(if ui.visuals().dark_mode { 34 } else { 66 })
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
    ctx.all_styles_mut(|style| {
        let dark = style.visuals.dark_mode;
        style.visuals = Visuals {
            dark_mode: dark,
            ..Visuals::dark()
        };
        for font in style.text_styles.values_mut() {
            font.size = 10.0;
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
        let border = if dark { 75 } else { 128 };
        let visuals = &mut style.visuals;
        visuals.window_fill = Color32::from_black_alpha(if dark { 225 } else { 191 });
        visuals.panel_fill = Color32::BLACK;
        if dark {
            // Text fields would not stand out from the windows.
            visuals.extreme_bg_color = Color32::from_gray(38);
        }
        visuals.window_stroke = Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(border, border, border, 191),
        );
        visuals.window_shadow = Shadow::NONE;
        visuals.popup_shadow = Shadow::NONE;
        visuals.window_corner_radius = CornerRadius::same(3);
        visuals.menu_corner_radius = CornerRadius::same(3);
        // DDNet does not make light text bolder.
        visuals.text_alpha_from_coverage = epaint::AlphaFromCoverage::Linear;
        visuals.override_text_color = Some(Color32::WHITE);
        // Behind selected text, as in DDNet
        visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 128);
        let w = &mut visuals.widgets;
        for (state, alpha) in [
            (&mut w.inactive, 70),
            (&mut w.hovered, 110),
            (&mut w.active, 130),
            (&mut w.open, 90),
        ] {
            let fill = Color32::from_white_alpha(if dark { alpha / 2 } else { alpha });
            (state.bg_fill, state.weak_bg_fill) = (fill, fill);
            state.bg_stroke = Stroke::NONE;
            state.corner_radius = CornerRadius::same(3);
            state.expansion = 0.0;
        }
    });
}
