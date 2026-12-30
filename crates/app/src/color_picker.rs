//! The button that shows a color, and its popup, which is laid out like the one of DDNet.

use crate::pipette::{copied, copy, hex};
use crate::widgets::{self, Corners, Look, line_width, set_tooltip, snap};
use eframe::egui::containers::menu::{MenuState, find_menu_root, is_in_menu};
use eframe::egui::*;

type Rgba = [u8; 4];

const WIDTH: f32 = 160.0;
const HEIGHT: f32 = 130.0;
/// Width of the bar for the hue, and height of the one for the opacity
const BAR: f32 = 14.0;
const GAP: f32 = 4.0;
const ROW: f32 = 14.0;
const CHECKER: [Color32; 2] = [Color32::from_gray(110), Color32::from_gray(170)];

#[derive(Clone, Copy, PartialEq, Default)]
enum Mode {
    #[default]
    Rgb,
    Hsv,
    Hsl,
}

/// What an open popup remembers
#[derive(Clone)]
struct State {
    /// Kept apart from the color, as gray and black would lose the hue
    hsv: [f32; 3],
    /// The color that belongs to it
    color: Rgba,
    /// The color from when the popup was opened
    before: Rgba,
    /// While it is typed
    hex: Option<String>,
    last_pass: u64,
}

fn to_hsv([r, g, b]: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = [r, g, b].map(|c| c as f32 / 255.0);
    let value = r.max(g).max(b);
    let range = value - r.min(g).min(b);
    if range == 0.0 {
        return [0.0, 0.0, value];
    }
    let sector = if value == r {
        (g - b) / range
    } else if value == g {
        (b - r) / range + 2.0
    } else {
        (r - g) / range + 4.0
    };
    [(sector / 6.0).rem_euclid(1.0), range / value, value]
}

fn from_hsv([h, s, v]: [f32; 3]) -> [u8; 3] {
    [5.0, 3.0, 1.0].map(|n: f32| {
        let k = (n + h * 6.0) % 6.0;
        let channel = v - v * s * k.min(4.0 - k).clamp(0.0, 1.0);
        (channel * 255.0).round() as u8
    })
}

fn hsv_to_hsl([h, s, v]: [f32; 3]) -> [f32; 3] {
    let l = v * (1.0 - s / 2.0);
    let most = l.min(1.0 - l);
    [h, if most <= 0.0 { 0.0 } else { (v - l) / most }, l]
}

fn hsl_to_hsv([h, s, l]: [f32; 3]) -> [f32; 3] {
    let v = l + s * l.min(1.0 - l);
    [h, if v <= 0.0 { 0.0 } else { 2.0 * (1.0 - l / v) }, v]
}

/// Reads RRGGBB or RRGGBBAA, also with the `#` of websites or the `$` of DDNet's console.
fn parse_hex(text: &str, alpha: u8) -> Option<Rgba> {
    let text = text.trim().trim_start_matches(['#', '$']);
    if !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(text, 16).ok()?;
    match text.len() {
        6 => Some((value << 8 | alpha as u32).to_be_bytes()),
        8 => Some(value.to_be_bytes()),
        _ => None,
    }
}

impl State {
    fn new(color: Rgba) -> Self {
        let [r, g, b, _] = color;
        Self {
            hsv: to_hsv([r, g, b]),
            color,
            before: color,
            hex: None,
            last_pass: 0,
        }
    }

    /// Follows a color that was changed somewhere else. Some values are stored less precisely
    /// than here, which must not move anything.
    fn follow(&mut self, color: Rgba) {
        let near = |i: usize| self.color[i].abs_diff(color[i]) <= 1;
        if !(0..3).all(near) {
            self.set_rgb(color);
        }
        self.color = color;
    }

    fn set_rgb(&mut self, color: Rgba) {
        let [r, g, b, _] = color;
        let [h, s, v] = to_hsv([r, g, b]);
        let [old_h, old_s, _] = self.hsv;
        self.hsv = [
            if s == 0.0 { old_h } else { h },
            if v == 0.0 { old_s } else { s },
            v,
        ];
        self.color = color;
    }

    fn set_hsv(&mut self, hsv: [f32; 3]) {
        self.hsv = hsv.map(|v| v.clamp(0.0, 1.0));
        let [r, g, b] = from_hsv(self.hsv);
        self.color = [r, g, b, self.color[3]];
    }

    fn numbers(&self, mode: Mode) -> [u8; 3] {
        let [r, g, b, _] = self.color;
        let bytes = |values: [f32; 3]| values.map(|v| (v * 255.0).round() as u8);
        match mode {
            Mode::Rgb => [r, g, b],
            Mode::Hsv => bytes(self.hsv),
            Mode::Hsl => bytes(hsv_to_hsl(self.hsv)),
        }
    }

    fn set_number(&mut self, mode: Mode, index: usize, number: u8) {
        let value = number as f32 / 255.0;
        match mode {
            Mode::Rgb => {
                let mut color = self.color;
                color[index] = number;
                self.set_rgb(color);
            }
            Mode::Hsv => {
                let mut hsv = self.hsv;
                hsv[index] = value;
                self.set_hsv(hsv);
            }
            Mode::Hsl => {
                let mut hsl = hsv_to_hsl(self.hsv);
                hsl[index] = value;
                self.set_hsv(hsl_to_hsv(hsl));
            }
        }
    }
}

fn opaque([r, g, b, _]: Rgba) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn transparent([r, g, b, a]: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// The squares behind transparent colors. Only the outer corners are round.
fn checker(painter: &Painter, rect: Rect, corners: CornerRadius) {
    painter.rect_filled(rect, corners, CHECKER[0]);
    let size = rect.height() / 2.0;
    let columns = (rect.width() / size).round().max(1.0) as usize;
    let size = vec2(rect.width() / columns as f32, size);
    for x in 0..columns {
        let y = x % 2;
        let min = rect.min + vec2(x as f32, y as f32) * size;
        let (first, last) = (x == 0, x + 1 == columns);
        let round = |here: bool, radius| if here { radius } else { 0 };
        let corners = CornerRadius {
            nw: round(first && y == 0, corners.nw),
            sw: round(first && y == 1, corners.sw),
            ne: round(last && y == 0, corners.ne),
            se: round(last && y == 1, corners.se),
        };
        painter.rect_filled(Rect::from_min_size(min, size), corners, CHECKER[1]);
    }
}

/// Shows a color. The right half of a transparent one shows what is behind it.
fn show_color(painter: &Painter, rect: Rect, color: Rgba, corners: CornerRadius) {
    if color[3] == 255 {
        painter.rect_filled(rect, corners, opaque(color));
        return;
    }
    checker(painter, rect, corners);
    let (left, right) = rect.split_left_right_at_fraction(0.5);
    let CornerRadius { nw, ne, sw, se } = corners;
    let left_corners = CornerRadius {
        nw,
        sw,
        ne: 0,
        se: 0,
    };
    let right_corners = CornerRadius {
        nw: 0,
        sw: 0,
        ne,
        se,
    };
    painter.rect_filled(left, left_corners, opaque(color));
    painter.rect_filled(right, right_corners, transparent(color));
}

/// A rectangle whose colors change evenly from one corner to the next: top left, top right,
/// bottom left and bottom right.
fn gradient(painter: &Painter, rect: Rect, colors: [Color32; 4]) {
    let mut mesh = Mesh::default();
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.left_bottom(),
        rect.right_bottom(),
    ];
    for (corner, color) in corners.into_iter().zip(colors) {
        mesh.colored_vertex(corner, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(2, 1, 3);
    painter.add(mesh);
}

/// A field to drag in, with a thin frame. Returns its inside, and where the mouse is in it, from
/// 0 to 1.
fn field(ui: &mut Ui, size: Vec2) -> (Rect, Option<Vec2>) {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let scale = ui.ctx().pixels_per_point();
    let rect = Rect::from_min_max(snap(scale, rect.min), snap(scale, rect.max));
    let frame = Color32::from_black_alpha(160);
    ui.painter().rect_filled(rect, 0.0, frame);
    let inner = rect.shrink(line_width(scale));
    let mouse = response.interact_pointer_pos();
    let mouse = mouse.filter(|_| response.is_pointer_button_down_on());
    let at = mouse.map(|m| ((m - inner.min) / inner.size()).clamp(Vec2::ZERO, Vec2::splat(1.0)));
    (inner, at)
}

/// Shows the chosen place on a bar.
fn marker(painter: &Painter, rect: Rect, color: Color32) {
    painter.rect_filled(rect.expand(1.0), 2.0, Color32::from_black_alpha(200));
    painter.rect_filled(rect, 1.5, Color32::WHITE);
    painter.rect_filled(rect.shrink(1.0), 0.5, color);
}

fn pick_shade(ui: &mut Ui, state: &mut State) {
    let size = vec2(WIDTH - BAR - GAP, HEIGHT);
    let (rect, at) = field(ui, size);
    if let Some(at) = at {
        state.set_hsv([state.hsv[0], at.x, 1.0 - at.y]);
    }
    let [h, s, v] = state.hsv;
    let [r, g, b] = from_hsv([h, 1.0, 1.0]);
    let hue = Color32::from_rgb(r, g, b);
    let painter = ui.painter();
    let (clear, black) = (Color32::TRANSPARENT, Color32::BLACK);
    gradient(painter, rect, [Color32::WHITE, hue, Color32::WHITE, hue]);
    gradient(painter, rect, [clear, clear, black, black]);
    let center = rect.min + vec2(s, 1.0 - v) * rect.size();
    let outline = if v > 0.5 { black } else { Color32::WHITE };
    painter.circle_filled(center, 4.5, outline);
    painter.circle_filled(center, 3.5, opaque(state.color));
}

fn pick_hue(ui: &mut Ui, state: &mut State) {
    let (rect, at) = field(ui, vec2(BAR, HEIGHT));
    if let Some(at) = at {
        state.set_hsv([1.0 - at.y, state.hsv[1], state.hsv[2]]);
    }
    let color = |hue: f32| {
        let [r, g, b] = from_hsv([hue, 1.0, 1.0]);
        Color32::from_rgb(r, g, b)
    };
    let height = rect.height() / 6.0;
    for i in 0..6 {
        let top = rect.top() + i as f32 * height;
        let part = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), height));
        let [a, b] = [i, i + 1].map(|i| color(1.0 - i as f32 / 6.0));
        gradient(ui.painter(), part, [a, a, b, b]);
    }
    let y = rect.top() + (1.0 - state.hsv[0]) * rect.height();
    let at = Rect::from_center_size(pos2(rect.center().x, y), vec2(BAR + 2.0, 5.0));
    marker(ui.painter(), at, color(state.hsv[0]));
}

fn pick_opacity(ui: &mut Ui, state: &mut State) {
    let (rect, at) = field(ui, vec2(WIDTH, 11.0));
    if let Some(at) = at {
        state.color[3] = (at.x * 255.0).round() as u8;
    }
    checker(ui.painter(), rect, CornerRadius::ZERO);
    let (clear, full) = (Color32::TRANSPARENT, opaque(state.color));
    gradient(ui.painter(), rect, [clear, full, clear, full]);
    let x = rect.left() + state.color[3] as f32 / 255.0 * rect.width();
    let at = Rect::from_center_size(pos2(x, rect.center().y), vec2(5.0, 13.0));
    marker(ui.painter(), at, full);
}

fn edit_numbers(ui: &mut Ui, state: &mut State, mode: Mode) {
    let names = match mode {
        Mode::Rgb => ["R", "G", "B"],
        Mode::Hsv => ["H", "S", "V"],
        Mode::Hsl => ["H", "S", "L"],
    };
    let size = vec2((WIDTH - 3.0 * GAP) / 4.0, ROW);
    let number = |ui: &mut Ui, name: &str, old: u8| {
        let mut new = old;
        let value = DragValue::new(&mut new).prefix(format!("{name} "));
        ui.add_sized(size, value);
        (new != old).then_some(new)
    };
    ui.horizontal(|ui| {
        // Wide numbers would not fit with the usual margin.
        ui.spacing_mut().button_padding.x = 1.0;
        let numbers = state.numbers(mode);
        for (i, name) in names.into_iter().enumerate() {
            if let Some(new) = number(ui, name, numbers[i]) {
                state.set_number(mode, i, new);
            }
        }
        if let Some(new) = number(ui, "A", state.color[3]) {
            state.color[3] = new;
        }
    });
}

/// The color from before and the new one next to each other, and the new one as text
fn compare(ui: &mut Ui, state: &mut State) {
    ui.horizontal(|ui| {
        let size = vec2((WIDTH - GAP) / 2.0, ROW);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let (left, right) = rect.split_left_right_at_fraction(0.5);
        show_color(ui.painter(), left, state.before, Corners::Left.into());
        show_color(ui.painter(), right, state.color, Corners::Right.into());
        if response.hovered() {
            set_tooltip(
                ui.ctx(),
                "The color from before and the new one. Click to go back.",
            );
        }
        if response.clicked() {
            state.set_rgb(state.before);
        }
        let mut text = state.hex.take().unwrap_or_else(|| hex(state.color));
        let edit = TextEdit::singleline(&mut text)
            .char_limit(9)
            .horizontal_align(Align::Center)
            .margin(Margin::symmetric(4, 1));
        let response = ui.add_sized(size, edit);
        if response.hovered() {
            let text = "The color as RRGGBBAA. Without the last two digits, the opacity stays.";
            set_tooltip(ui.ctx(), text);
        }
        if let (true, Some(color)) = (response.changed(), parse_hex(&text, state.color[3])) {
            state.set_rgb(color);
        }
        state.hex = response.has_focus().then_some(text);
    });
}

fn choose_mode(ui: &mut Ui, mode: &mut Mode) {
    let (mut rect, _) = ui.allocate_exact_size(vec2(WIDTH, ROW), Sense::hover());
    let modes = [
        (Mode::Rgb, "RGB", Corners::Left, "Red, green and blue."),
        (
            Mode::Hsv,
            "HSV",
            Corners::None,
            "Hue, saturation and value.",
        ),
        (
            Mode::Hsl,
            "HSL",
            Corners::Right,
            "Hue, saturation and lightness.",
        ),
    ];
    for (this, name, corners, tooltip) in modes {
        let at = widgets::Cut::cut_left(&mut rect, WIDTH / 3.0);
        let look = Look::selected(*mode == this);
        let button = widgets::Button::new(name, look, tooltip).corners(corners);
        if button.show(ui, at, name).clicked() {
            *mode = this;
        }
    }
}

fn show_picker(ui: &mut Ui, state: &mut State) {
    let key = Id::new("color picker mode");
    let mut mode: Mode = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    ui.set_width(WIDTH);
    ui.spacing_mut().item_spacing = Vec2::splat(GAP);
    ui.horizontal(|ui| {
        pick_shade(ui, state);
        pick_hue(ui, state);
    });
    pick_opacity(ui, state);
    edit_numbers(ui, state, mode);
    compare(ui, state);
    choose_mode(ui, &mut mode);
    ui.data_mut(|d| d.insert_temp(key, mode));
}

/// Shows the popup of a button while it is open.
fn popup(ui: &Ui, button: &Response, color: &mut Rgba) {
    let ctx = ui.ctx();
    let id = button.id.with("color picker");
    let pass = ctx.cumulative_pass_nr();
    let state = ctx.data(|d| d.get_temp::<State>(id));
    // If the button was not shown for a while, neither was the popup.
    let state = state.filter(|s| s.last_pass + 1 >= pass);
    let toggled = button.clicked() && !ctx.input(|i| i.modifiers.shift);
    let was_open = state.is_some();
    // Popups in which the button is must not close because of clicks in this one.
    let menu = is_in_menu(ui);
    let set_child = |open: bool| {
        if menu {
            MenuState::from_ui(ui, |menu, _| match open {
                true => menu.open_item = Some(id),
                false if menu.open_item == Some(id) => menu.open_item = None,
                false => {}
            });
        }
    };
    if was_open == toggled {
        if was_open {
            ctx.data_mut(|d| d.remove::<State>(id));
            set_child(false);
        }
        return;
    }
    let mut state = state.unwrap_or_else(|| State::new(*color));
    state.follow(*color);
    set_child(true);

    let root = ctx.read_response(find_menu_root(ui).id);
    let popup = Popup::from_response(button).id(id).open(true).gap(GAP);
    let popup = match root.filter(|_| menu) {
        // Next to the popup with the button, so that it does not cover it
        Some(root) => {
            let beside = Rect::from_x_y_ranges(root.rect.x_range(), button.rect.y_range());
            popup.anchor(beside).align(RectAlign::RIGHT_START)
        }
        None => popup.align(RectAlign::BOTTOM_END),
    };
    let popup = popup
        .style(style::StyleModifier::default())
        .close_behavior(PopupCloseBehavior::IgnoreClicks)
        .show(|ui| {
            if toggled {
                ui.ctx().move_to_top(ui.layer_id());
            }
            show_picker(ui, &mut state);
        });
    let outside = popup.is_some_and(|p| p.response.clicked_elsewhere());
    let escape = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    *color = state.color;
    state.last_pass = pass;
    if escape || outside && !toggled {
        ctx.data_mut(|d| d.remove::<State>(id));
        set_child(false);
    } else {
        ctx.data_mut(|d| d.insert_temp(id, state));
    }
}

/// A button to edit a color. With Shift, a right click copies it and a left click inserts the
/// copied one. Returns whether it was changed.
pub fn color_button(ui: &mut Ui, color: &mut Rgba, size: Vec2) -> bool {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let shift = ui.input(|i| i.modifiers.shift);
    let old = *color;
    if shift && response.secondary_clicked() {
        copy(ui.ctx(), old);
    }
    if shift && response.clicked() {
        *color = copied(ui.ctx()).unwrap_or(old);
    }
    popup(ui, &response, color);
    let scale = ui.ctx().pixels_per_point();
    let rect = Rect::from_min_max(snap(scale, rect.min), snap(scale, rect.max));
    let frame = Look::Normal.fill(ui, response.hovered());
    ui.painter().rect_filled(rect, 3.0, frame);
    let inner = rect.shrink(line_width(scale));
    show_color(ui.painter(), inner, *color, CornerRadius::same(2));
    if response.hovered() {
        let text = "Click to edit the color. Shift+right click to copy it. Shift+left click to insert the copied color.";
        set_tooltip(ui.ctx(), text);
    }
    *color != old
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_survive_the_conversions() {
        let steps = || (0..=255u8).step_by(15);
        for r in steps() {
            for g in steps() {
                for b in steps() {
                    let hsv = to_hsv([r, g, b]);
                    assert!(hsv.iter().all(|v| (0.0..=1.0).contains(v)), "{hsv:?}");
                    assert_eq!(from_hsv(hsv), [r, g, b]);
                    assert_eq!(from_hsv(hsl_to_hsv(hsv_to_hsl(hsv))), [r, g, b]);
                }
            }
        }
        assert_eq!(from_hsv([1.0 / 6.0, 1.0, 1.0]), [255, 255, 0]);
        assert_eq!(from_hsv([1.0, 1.0, 1.0]), [255, 0, 0]);
        assert_eq!(hsv_to_hsl(to_hsv([255, 0, 0])), [0.0, 1.0, 0.5]);
    }

    #[test]
    fn gray_and_black_keep_the_hue() {
        let mut state = State::new([0, 0, 255, 100]);
        let [hue, ..] = state.hsv;
        for (index, number) in [(1, 0), (1, 255), (2, 0), (2, 255)] {
            state.set_number(Mode::Hsv, index, number);
            state.follow(state.color);
        }
        assert_eq!((state.hsv[0], state.color), (hue, [0, 0, 255, 100]));
        state.set_rgb([80, 80, 80, 255]);
        assert_eq!(state.hsv[0], hue);
        // Rounded by whoever stores it, and really changed
        state.set_hsv([hue, 0.5, 0.5]);
        let hsv = state.hsv;
        let [r, g, b, a] = state.color;
        state.follow([r + 1, g, b - 1, a]);
        assert_eq!(state.hsv, hsv);
        state.follow([255, 0, 0, 255]);
        assert_eq!(state.hsv, [0.0, 1.0, 1.0]);
    }

    #[test]
    fn numbers_change_only_what_they_are_for() {
        let mut state = State::new([200, 100, 50, 255]);
        state.set_number(Mode::Rgb, 1, 120);
        assert_eq!(state.color, [200, 120, 50, 255]);
        for mode in [Mode::Hsv, Mode::Hsl] {
            let before = state.numbers(mode);
            state.set_number(mode, 0, 170);
            let after = state.numbers(mode);
            assert_eq!(after, [170, before[1], before[2]]);
        }
    }

    #[test]
    fn hexadecimal_colors_are_read() {
        let color = [0x12, 0xAB, 0xFF, 0x80];
        assert_eq!(parse_hex(&hex(color), 1), Some(color));
        assert_eq!(parse_hex(" #12abff ", 7), Some([0x12, 0xAB, 0xFF, 7]));
        assert_eq!(parse_hex("$12abff80", 7), Some(color));
        for text in ["", "#", "12abf", "12abff8", "+12abf", "xyzxyz", "123456789"] {
            assert_eq!(parse_hex(text, 7), None, "{text}");
        }
    }
}
