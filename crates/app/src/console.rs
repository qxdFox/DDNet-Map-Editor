//! DDNet's console, for the commands and settings of its client. It is there while mapping as well.

use crate::app::Editor;
use crate::assets;
use client::{Action, Client, SETTINGS};
use eframe::egui::*;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const FONT: f32 = 10.0;
const ROW: f32 = 13.0;
const MARGIN: f32 = 6.0;
/// The name of a completion that is chosen, as in DDNet
const CHOSEN: Color32 = Color32::from_rgb(255, 191, 0);

#[derive(Default)]
pub struct Console {
    pub open: bool,
    input: String,
    /// What was entered, and which of it is shown now, counted from the end
    history: Vec<String>,
    recalled: usize,
    /// What was typed before Tab chose something, and what it chose
    completion: Option<(String, usize)>,
    focus: bool,
    cursor_to_end: bool,
    /// When the files were changed that the settings are from
    stamps: Vec<Option<SystemTime>>,
}

fn stamps(folder: Option<&Path>) -> Vec<Option<SystemTime>> {
    let changed = |name: &&str| {
        let file = std::fs::metadata(folder?.join(name)).ok()?;
        file.modified().ok()
    };
    SETTINGS.iter().map(changed).collect()
}

/// A file inside of DDNet's folder, by a path as it is in a config
fn find(folder: &Path, name: &str) -> Option<PathBuf> {
    let name = name.trim().replace('\\', "/");
    let mut parts = name.split('/').filter(|p| !p.is_empty() && *p != ".");
    let is_inside = !name.starts_with('/') && !parts.any(|p| p == ".." || p.contains(':'));
    is_inside.then(|| folder.join(name))
}

/// DDNet's client as it starts
pub fn read_client() -> Client {
    let folder = assets::ddnet_folder();
    let read = move |name: &str| {
        let bytes = std::fs::read(find(folder.as_deref()?, name)?).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    };
    Client::new(Box::new(read))
}

impl Editor {
    /// DDNet's client with the settings of the player. They are only read.
    pub fn ddnet(&mut self) -> &mut Client {
        let (console, changed) = (&mut self.console, &self.settings.ddnet);
        self.ddnet.get_or_insert_with(|| {
            console.stamps = stamps(assets::ddnet_folder().as_deref());
            let mut client = read_client();
            for (name, value) in changed {
                client.variables.set_number(name, *value);
            }
            client
        })
    }

    /// Follows changes that were made in the game in the meantime.
    pub fn reload_ddnet(&mut self) {
        if stamps(assets::ddnet_folder().as_deref()) != self.console.stamps {
            self.ddnet = None;
        }
        self.ddnet();
    }

    pub fn toggle_console(&mut self) {
        let console = &mut self.console;
        console.open ^= true;
        console.focus = console.open;
        if console.open {
            self.ddnet();
            // The key that opens it must not be written.
            let is_key = |e: &Event| matches!(e, Event::Key { .. } | Event::Text(_));
            self.ctx.input_mut(|i| i.events.retain(|e| !is_key(e)));
        }
    }

    /// Does what the commands have asked for.
    pub fn run_actions(&mut self) {
        let actions = self.ddnet.as_mut().map(Client::take_actions);
        for action in actions.unwrap_or_default() {
            match action {
                Action::ToggleConsole => self.toggle_console(),
                Action::OpenChat(text) => self.open_chat(&text),
                Action::Say(text) => self.say(&text),
                Action::Echo(text) if self.play.is_some() => self.chat.note(text),
                Action::Echo(_) => {}
                action if self.play.is_some() => self.play_action(action),
                _ => self.ddnet().print("This only works while testing a map."),
            }
        }
    }

    pub fn show_console(&mut self, ctx: &Context) {
        if !self.console.open {
            return;
        }
        let console = &mut self.console;
        let Some(client) = &mut self.ddnet else {
            return;
        };
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            console.open = false;
            return;
        }
        let screen = ctx.screen_rect();
        let height = (screen.height() * 0.6).round();
        let rect = Rect::from_min_size(screen.min, vec2(screen.width(), height));
        let area = Area::new("console".into())
            .order(Order::Foreground)
            .fixed_pos(rect.min);
        let background = self.background.id();
        area.show(ctx, |ui| {
            ui.interact(rect, "console".into(), Sense::click_and_drag());
            let tint = Color32::from_rgba_unmultiplied(51, 51, 51, 230);
            let uv = Rect::from_min_max(rect.min / 80.0, rect.max / 80.0);
            ui.painter().image(background, rect, uv, tint);
            let edge = Rect::from_min_size(rect.left_bottom(), vec2(rect.width(), 1.0));
            ui.painter()
                .rect_filled(edge, 0.0, Color32::from_black_alpha(230));
            let inside = rect.shrink(MARGIN);
            let hints = Rect::from_min_max(pos2(inside.left(), inside.bottom() - ROW), inside.max);
            let prompt = hints.translate(vec2(0.0, -ROW - 2.0));
            let mut lines = inside;
            lines.max.y = prompt.top() - 4.0;
            show_lines(ui, lines, &client.lines);
            let entered = console.prompt(ui, prompt, client);
            console.show_hints(ui, hints, client);
            if let Some(line) = entered {
                client.print(format!("> {line}"));
                client.run(&line);
            }
        });
    }
}

fn show_lines(ui: &mut Ui, rect: Rect, lines: &[String]) {
    let mut ui = ui.new_child(UiBuilder::new().max_rect(rect));
    ui.set_clip_rect(rect);
    ui.spacing_mut().item_spacing.y = 2.0;
    ScrollArea::vertical()
        .auto_shrink([false; 2])
        .stick_to_bottom(true)
        .show(&mut ui, |ui| {
            // The newest line is right above the prompt.
            let free = ui.available_height() - lines.len() as f32 * ROW;
            if free > 0.0 {
                ui.add_space(free);
            }
            for line in lines {
                let text = RichText::new(line).size(FONT).color(Color32::WHITE);
                ui.add(Label::new(text).wrap().selectable(true));
            }
        });
}

impl Console {
    /// Returns what was entered.
    fn prompt(&mut self, ui: &mut Ui, rect: Rect, client: &Client) -> Option<String> {
        let pressed = |ui: &Ui, key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let back = ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Tab));
        if pressed(ui, Key::Tab) || back {
            self.complete(client, back);
        }
        let step = pressed(ui, Key::ArrowUp) as i32 - pressed(ui, Key::ArrowDown) as i32;
        if step != 0 {
            let count = self.history.len() as i32;
            self.recalled = (self.recalled as i32 + step).clamp(0, count) as usize;
            let line = self.history.iter().rev().nth(self.recalled.wrapping_sub(1));
            self.input = line.cloned().unwrap_or_default();
            (self.completion, self.cursor_to_end) = (None, true);
        }
        let entered = pressed(ui, Key::Enter);

        let font = FontId::proportional(FONT);
        let sign = ui.painter().text(
            rect.left_center(),
            Align2::LEFT_CENTER,
            "> ",
            font.clone(),
            Color32::WHITE,
        );
        let mut place = rect;
        place.min.x = sign.right() + 2.0;
        let field = TextEdit::singleline(&mut self.input)
            .id("console text".into())
            .font(font)
            .text_color(Color32::WHITE)
            .frame(false)
            .margin(Margin::ZERO)
            .vertical_align(Align::Center)
            .lock_focus(true)
            .desired_width(place.width());
        let response = ui.put(place, field);
        if self.focus || !response.has_focus() && !ui.input(|i| i.pointer.any_down()) {
            response.request_focus();
            // In its first frame, an area is only measured and cannot keep the focus.
            self.focus = ui.is_sizing_pass() || !ui.is_enabled();
        }
        if response.changed() {
            self.completion = None;
        }
        if std::mem::take(&mut self.cursor_to_end) {
            if let Some(mut state) = TextEdit::load_state(ui.ctx(), response.id) {
                let end = text::CCursor::new(self.input.chars().count());
                let range = text::CCursorRange::one(end);
                state.cursor.set_char_range(Some(range));
                state.store(ui.ctx(), response.id);
            }
        }
        if !entered || self.input.trim().is_empty() {
            return None;
        }
        (self.recalled, self.completion) = (0, None);
        let line = std::mem::take(&mut self.input);
        if self.history.last() != Some(&line) {
            self.history.push(line.clone());
        }
        Some(line)
    }

    fn complete(&mut self, client: &Client, back: bool) {
        let (typed, chosen) = match self.completion.take() {
            Some((typed, chosen)) => (typed, Some(chosen)),
            None => (self.input.clone(), None),
        };
        let found = client.complete(&typed);
        let count = found.names.len();
        if count == 0 {
            return;
        }
        let chosen = match chosen {
            Some(chosen) if back => (chosen + count - 1) % count,
            Some(chosen) => (chosen + 1) % count,
            None if back => count - 1,
            None => 0,
        };
        self.input = format!("{}{}", &typed[..found.start], found.names[chosen]);
        self.cursor_to_end = true;
        self.completion = Some((typed, chosen));
    }

    /// The commands that begin like that, or how to use the one that is there
    fn show_hints(&self, ui: &Ui, rect: Rect, client: &Client) {
        let painter = ui.painter().with_clip_rect(rect);
        let gray = Color32::from_gray(191);
        let mut x = rect.left();
        let mut show = |text: &str, color| {
            let at = pos2(x, rect.center().y);
            let font = FontId::proportional(FONT);
            let place = painter.text(at, Align2::LEFT_CENTER, text, font, color);
            x = place.right() + 8.0;
            x < rect.right()
        };
        if let (None, Some(help)) = (&self.completion, client.help(&self.input)) {
            show(&help, gray);
            return;
        }
        let (typed, chosen) = match &self.completion {
            Some((typed, chosen)) => (typed, Some(*chosen)),
            None => (&self.input, None),
        };
        if typed.is_empty() {
            return;
        }
        let names = client.complete(typed).names;
        // The chosen one is always visible.
        let first = chosen.unwrap_or(0).saturating_sub(2);
        for (i, name) in names.iter().enumerate().skip(first) {
            let color = if chosen == Some(i) { CHOSEN } else { gray };
            if !show(name, color) {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_only_read_from_the_folder_of_ddnet() {
        let folder = Path::new("ddnet");
        let expected = folder.join("Binds/Dummy/on 2.cfg");
        assert_eq!(find(folder, "Binds\\Dummy\\on 2.cfg "), Some(expected));
        for name in ["../secret", "a\\..\\..\\b", "/etc/passwd", "C:\\x.cfg"] {
            assert_eq!(find(folder, name), None, "{name}");
        }
    }
}
