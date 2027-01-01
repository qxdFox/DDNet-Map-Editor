//! The window under Settings > More settings: what is rarely changed, and the keys.

use crate::app::Editor;
use crate::assets;
use crate::keybinds::{BINDS, Bind, Chord, Info, Keybinds};
use crate::list_search::matches;
use crate::settings::{SCALES, Settings};
use crate::widgets::{Button, Choice, Corners, Cut, Look, checkbox, set_tooltip};
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{
    Align2, Color32, Context, DragValue, Event, EventFilter, FontId, Frame, Key, PointerButton,
    Response, ScrollArea, Sense, TextEdit, Ui, Window, vec2,
};
use session::net::{NAME_BYTES, cut};

const WIDTH: f32 = 420.0;
/// The columns behind the name of an action: the space for the scroll bar, the button to reset it
/// with a gap, and its two keys
const SCROLL_BAR: f32 = 10.0;
const RESET: f32 = 36.0;
const GAP: f32 = 4.0;
const SLOT: f32 = 102.0;
const INDENT: f32 = 5.0;

/// Where the values of a page start
const COLUMN: f32 = 150.0;

/// The bar above settings that belong together
pub fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 15.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(bar, 2.0, Color32::from_white_alpha(26));
    let at = bar.left_center() + vec2(5.0, 0.0);
    painter.text(
        at,
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(10.0),
        Color32::WHITE,
    );
    ui.add_space(1.0);
}

/// A name with its value, where all values are below each other
pub fn row(ui: &mut Ui, label: &str, value: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.label(label);
        // Also for those that are indented
        let place = ui.clip_rect().left() + COLUMN;
        ui.add_space((place - ui.cursor().left()).max(0.0));
        value(ui);
    });
}

/// Settings that only matter if the one above is on
pub fn below(ui: &mut Ui, is_on: bool, settings: impl FnOnce(&mut Ui)) {
    ui.add_enabled_ui(is_on, |ui| {
        ui.visuals_mut().indent_has_left_vline = false;
        ui.spacing_mut().indent = 13.0;
        let id = ui.next_auto_id();
        ui.indent(id, settings);
    });
}

/// Scrolls if the window is too small for a page.
fn page(ui: &mut Ui, show: impl FnOnce(&mut Ui)) {
    let height = (ui.ctx().screen_rect().height() - 150.0).max(100.0);
    ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, true])
        .show(ui, show);
}

fn label_font() -> FontId {
    FontId::proportional(10.0)
}

/// Wide enough for the longest name of an action
fn width(ui: &Ui) -> f32 {
    let width = |info: &Info| {
        let label = info.label.to_owned();
        let galley = ui.fonts(|f| f.layout_no_wrap(label, label_font(), Color32::WHITE));
        galley.size().x
    };
    let longest = BINDS.iter().map(width).fold(0.0, f32::max);
    let columns = SCROLL_BAR + RESET + GAP + 2.0 * SLOT;
    WIDTH.max((INDENT + longest + 2.0 * GAP + columns).ceil())
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Tab {
    #[default]
    General,
    Keybinds,
    Testing,
    Prediction,
}

/// Waits for the new key of an action.
struct Capture {
    bind: Bind,
    slot: usize,
    /// There is one, but it is still held down and must not do anything yet.
    done: bool,
}

#[derive(Default)]
pub struct State {
    pub open: bool,
    tab: Tab,
    filter: String,
    focus_filter: bool,
    capture: Option<Capture>,
}

enum Pressed {
    Chord(Chord),
    /// The system uses it for pasting, and does not always tell about it.
    Paste,
    Cancel,
}

fn pressed_key(events: &[Event], ctrl: bool) -> Option<Pressed> {
    let control = |key| {
        Pressed::Chord(Chord {
            ctrl: true,
            shift: false,
            alt: false,
            key,
        })
    };
    events.iter().find_map(|event| match event {
        Event::Key {
            key: Key::Escape,
            pressed: true,
            ..
        } => Some(Pressed::Cancel),
        Event::Key {
            key,
            pressed: true,
            repeat: false,
            modifiers,
            ..
        } => Some(Pressed::Chord(Chord::new(*key, *modifiers))),
        Event::Copy if ctrl => Some(control(Key::C)),
        Event::Cut if ctrl => Some(control(Key::X)),
        Event::Paste(_) => Some(Pressed::Paste),
        _ => None,
    })
}

impl State {
    pub fn show_testing(&mut self) {
        (self.open, self.tab) = (true, Tab::Testing);
    }
}

impl Editor {
    pub fn show_more_settings(&mut self) {
        if !self.more_settings.open {
            self.more_settings.capture = None;
            return;
        }
        let mut open = true;
        let mut settings = self.settings.clone();
        let ctx = self.ctx.clone();
        let mut chords = self.settings.keys.get(Bind::Search).into_iter().flatten();
        let writes = chords.any(|c| c.writes_text()) && ctx.wants_keyboard_input();
        if self.pressed(Bind::Search) && !writes && self.more_settings.capture.is_none() {
            self.more_settings.tab = Tab::Keybinds;
            self.more_settings.focus_filter = true;
        }
        // The map would make it hard to read.
        let mut frame = Frame::window(&ctx.style());
        frame.fill = Color32::from_gray(if settings.dark_mode { 24 } else { 38 });
        Window::new("More settings")
            .frame(frame)
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .default_pos([110.0, 80.0])
            .show(&ctx, |ui| {
                ui.set_width(width(ui));
                ui.horizontal(|ui| {
                    let tab = &mut self.more_settings.tab;
                    ui.choice_value(tab, Tab::General, "General");
                    ui.choice_value(tab, Tab::Keybinds, "Keybinds");
                    ui.choice_value(tab, Tab::Testing, "Testing");
                    ui.choice_value(tab, Tab::Prediction, "Prediction");
                });
                match self.more_settings.tab {
                    Tab::General => {
                        self.more_settings.capture = None;
                        page(ui, |ui| self.general_settings(ui, &mut settings));
                    }
                    Tab::Keybinds => self.keybind_settings(ui, &mut settings.keys),
                    tab => {
                        self.more_settings.capture = None;
                        let predicts = tab == Tab::Prediction;
                        page(ui, |ui| self.play_settings(ui, &mut settings, predicts));
                    }
                }
            });
        self.more_settings.open &= open;
        if settings != self.settings {
            self.change_settings(settings);
        }
    }

    fn general_settings(&mut self, ui: &mut Ui, settings: &mut Settings) {
        let tip = |response: Response, text| {
            if response.hovered() {
                set_tooltip(&response.ctx, text);
            }
        };
        heading(ui, "Files");
        row(ui, "Autosave every", |ui| {
            let minutes = DragValue::new(&mut settings.autosave_minutes)
                .range(0..=120)
                .speed(0.1)
                .custom_formatter(|n, _| match n as u32 {
                    0 => "Off".into(),
                    1 => "1 minute".into(),
                    n => format!("{n} minutes"),
                })
                .custom_parser(|text| match text.trim().to_lowercase().as_str() {
                    "off" => Some(0.0),
                    text => text.split(' ').next()?.parse().ok(),
                });
            let text = "How often maps with unsaved changes are saved to a folder of the editor. The map file itself stays as it is.";
            tip(ui.add(minutes), text);
        });
        row(ui, "Autosaves per map", |ui| {
            let count = DragValue::new(&mut settings.autosave_count)
                .range(1..=100)
                .speed(0.1);
            let text =
                "How many autosaves of each map are kept. The next autosave deletes older ones.";
            tip(ui.add(count), text);
        });
        row(ui, "Autosave folder", |ui| {
            if ui.button("Open").clicked() {
                self.open_autosaves();
            }
        });
        let response = checkbox(ui, &mut settings.reopen_maps, "Open the last maps at start");
        tip(
            response,
            "Start with the maps that were open the last time.",
        );

        heading(ui, "Look");
        row(ui, "Interface size", |ui| {
            for scale in SCALES {
                let text = format!("{scale}%");
                ui.choice_value(&mut settings.scale, scale, text);
            }
        });
        checkbox(ui, &mut settings.dark_mode, "Dark mode");

        heading(ui, "View");
        for (label, value, text) in [
            (
                "Zoom speed",
                &mut settings.zoom_speed,
                "How fast the mouse wheel and the keys zoom the map.",
            ),
            (
                "Move speed",
                &mut settings.move_speed,
                "How far the keys move the view. With Shift it is three times as far.",
            ),
        ] {
            row(ui, label, |ui| {
                let field = DragValue::new(value).range(25..=400).suffix("%");
                tip(ui.add(field), text);
            });
        }
        let response = checkbox(ui, &mut settings.zoom_to_cursor, "Zoom to the cursor");
        tip(
            response,
            "Zoom to where the mouse is. Without this, the view zooms into the middle of the screen, as in DDNet.",
        );

        heading(ui, "Coop");
        row(ui, "Your name", |ui| {
            let name = TextEdit::singleline(&mut settings.coop_name).char_limit(NAME_BYTES);
            let text = "What others see. Changes count from the next time you host or join.";
            tip(ui.add(name.desired_width(150.0)), text);
            settings.coop_name = cut(&settings.coop_name, NAME_BYTES);
        });
        row(ui, "Port", |ui| {
            let port = DragValue::new(&mut settings.coop_port).range(1024..=65535);
            tip(ui.add(port), "The TCP port that you host maps on.");
        });

        heading(ui, "Envelopes");
        let response = checkbox(ui, &mut settings.free_points, "Drag points freely");
        tip(
            response,
            "Drag envelope points in both directions. Without this, only the value changes, or the time with shift, as in DDNet.",
        );
        let response = checkbox(ui, &mut settings.snap_points, "Snap points");
        tip(
            response,
            "Envelope points and the time snap to the grid, to other points and to the current time. Hold alt to ignore it.",
        );

        heading(ui, "Debug");
        let response = checkbox(ui, &mut settings.show_fps, "Show FPS and frame times");
        tip(
            response,
            "[{debug_info}] Show how fast the editor draws, in the corner of the map.",
        );
        below(ui, settings.show_fps, |ui| {
            let response = checkbox(ui, &mut settings.debug_graph, "Graph");
            let text = "One bar for each frame. Blue is what the editor calculates, and the rest is waiting for the next frame.";
            tip(response, text);
            let response = checkbox(ui, &mut settings.debug_details, "Details");
            tip(
                response,
                "The window, graphics card, size of the map and coop.",
            );
        });
        ui.add_space(6.0);
        let reset = ui.button("Reset to defaults");
        if reset.clicked() {
            let old = settings.clone();
            let new = Settings::default();
            *settings = Settings {
                autosave_minutes: new.autosave_minutes,
                autosave_count: new.autosave_count,
                reopen_maps: new.reopen_maps,
                dark_mode: new.dark_mode,
                scale: new.scale,
                zoom_to_cursor: new.zoom_to_cursor,
                zoom_speed: new.zoom_speed,
                move_speed: new.move_speed,
                show_fps: new.show_fps,
                debug_graph: new.debug_graph,
                debug_details: new.debug_details,
                coop_port: new.coop_port,
                ..old
            };
        }
        tip(
            reset,
            "Reset everything on this page except for your name. Keybinds stay as they are.",
        );
    }

    fn open_autosaves(&mut self) {
        let Some(folder) = assets::data_folder().map(|f| f.join("auto")) else {
            return;
        };
        let program = match () {
            _ if cfg!(windows) => "explorer",
            _ if cfg!(target_os = "macos") => "open",
            _ => "xdg-open",
        };
        // Before the first autosave there is no folder yet.
        let result = std::fs::create_dir_all(&folder)
            .and_then(|_| std::process::Command::new(program).arg(&folder).spawn());
        if let Err(e) = result {
            self.notify(format!("Could not open '{}': {e}", folder.display()));
        }
    }

    fn keybind_settings(&mut self, ui: &mut Ui, keys: &mut Keybinds) {
        let conflict = |keys: &Keybinds, bind| {
            let chords = keys.get(bind).into_iter().flatten();
            chords.flat_map(|c| keys.conflicts(bind, c)).next()
        };
        ui.horizontal(|ui| {
            let filter = TextEdit::singleline(&mut self.more_settings.filter)
                .hint_text("Search by name or key")
                .desired_width(200.0)
                .show(ui);
            if std::mem::take(&mut self.more_settings.focus_filter) {
                let end = CCursor::new(self.more_settings.filter.chars().count());
                let all = CCursorRange::two(CCursor::default(), end);
                let mut state = filter.state;
                state.cursor.set_char_range(Some(all));
                state.store(ui.ctx(), filter.response.id);
                filter.response.request_focus();
            }
            if ui.button("Reset all").clicked() {
                *keys = Keybinds::default();
                self.more_settings.capture = None;
            }
            let double = BINDS.iter().filter(|b| conflict(keys, b.bind).is_some());
            let double = double.count();
            if double > 0 {
                let text = format!("{double} actions share a key");
                ui.colored_label(Color32::from_rgb(255, 120, 120), text);
            }
        });
        ui.add_space(3.0);

        let filter = self.more_settings.filter.clone();
        let found = |info: &&Info| {
            let keys = keys
                .get(info.bind)
                .map(|c| c.map_or(String::new(), Chord::text));
            matches(
                &format!("{} {} {}", info.section, info.label, keys.join(" ")),
                &filter,
            )
        };
        let found: Vec<_> = BINDS.iter().filter(found).collect();
        let height = (ui.ctx().screen_rect().height() - 190.0).clamp(100.0, 330.0);
        let mut shown = false;
        ScrollArea::vertical()
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let mut section = "";
                for info in &found {
                    if info.section != section {
                        section = info.section;
                        heading(ui, section);
                    }
                    shown |= self.keybind_row(ui, keys, info);
                }
                if found.is_empty() {
                    ui.weak("Nothing found");
                }
            });
        if !shown {
            self.more_settings.capture = None;
        }
        ui.add_space(3.0);
        ui.small("Click a key to change it, right click to remove it. Keys while typing, such as Enter and Escape, and mouse buttons stay as they are.");
    }

    /// Returns whether this is the one that gets a new key.
    fn keybind_row(&mut self, ui: &mut Ui, keys: &mut Keybinds, info: &Info) -> bool {
        let bind = info.bind;
        let size = vec2(ui.available_width(), 13.0);
        let (mut row, _) = ui.allocate_exact_size(size, Sense::hover());
        row.cut_right(SCROLL_BAR);
        let reset = row.cut_right(RESET);
        if !keys.is_default(bind) {
            let button = Button::new("Reset", Look::Normal, "Go back to the default keys.");
            if button.show(ui, reset, (bind as usize, "reset")).clicked() {
                keys.reset(bind);
            }
        }
        row.cut_right(GAP);
        let mut slots = row.cut_right(2.0 * SLOT);
        let mut captures = false;
        for slot in 0..2 {
            let mut rect = slots.cut_left(SLOT);
            rect.cut_right(2.0);
            let chord = keys.get(bind)[slot];
            let waits = self.more_settings.capture.as_ref();
            let waits = waits.filter(|c| c.bind == bind && c.slot == slot);
            let asks = waits.is_some_and(|c| !c.done);
            let other = chord.and_then(|c| keys.conflicts(bind, c).next());
            let text = match chord {
                _ if asks => "Press a key...".into(),
                Some(chord) => chord.text(),
                None => String::new(),
            };
            let tooltip = match other {
                _ if asks => {
                    "Press the new key, with Ctrl, Shift or Alt if you like. Escape cancels.".into()
                }
                Some(other) => format!("Also used for: {}.", other.label),
                None => "Click to change the key, right click to remove it.".into(),
            };
            let look = match other {
                _ if asks => Look::Good,
                Some(_) => Look::Selected,
                None => Look::Normal,
            };
            let response = Button::new(&text, look, &tooltip)
                .corners(Corners::All)
                .show(ui, rect, (bind as usize, slot));
            if self
                .more_settings
                .capture
                .as_ref()
                .is_some_and(|c| c.bind == bind && c.slot == slot)
            {
                captures = true;
                self.capture_key(&response, keys);
            } else if response.clicked_by(PointerButton::Primary) {
                captures = true;
                self.more_settings.capture = Some(Capture {
                    bind,
                    slot,
                    done: false,
                });
            } else if response.clicked_by(PointerButton::Secondary) {
                keys.set(bind, slot, None);
            }
        }
        ui.painter_at(row).text(
            row.left_center() + vec2(INDENT, 0.0),
            Align2::LEFT_CENTER,
            info.label,
            label_font(),
            Color32::WHITE,
        );
        captures
    }

    fn capture_key(&mut self, response: &Response, keys: &mut Keybinds) {
        let Some(capture) = &mut self.more_settings.capture else {
            return;
        };
        let ctx: &Context = &response.ctx;
        // Like a text field, so that the keys do nothing else.
        response.request_focus();
        let filter = EventFilter {
            tab: true,
            horizontal_arrows: true,
            vertical_arrows: true,
            escape: true,
        };
        ctx.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
        let (key, modifiers, released, clicked) = ctx.input(|i| {
            let released = i.keys_down.is_empty() && !i.modifiers.any();
            let key = pressed_key(&i.events, i.modifiers.command);
            (key, i.modifiers, released, i.pointer.any_pressed())
        });
        if clicked || (capture.done && released) {
            self.more_settings.capture = None;
            return response.surrender_focus();
        }
        if capture.done {
            return;
        }
        match key {
            Some(Pressed::Chord(chord)) => {
                let chord = Chord::new(chord.key, modifiers);
                keys.set(capture.bind, capture.slot, Some(chord));
                capture.done = true;
            }
            Some(Pressed::Paste) => self.notify("Ctrl+V is only for pasting text.".into()),
            Some(Pressed::Cancel) => capture.done = true,
            None => {}
        }
    }
}
