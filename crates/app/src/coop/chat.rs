//! The chat at the bottom left of the map. New messages show up for a while, and it can be opened to
//! write and to read older ones.

use super::{Coop, peer_color};
use crate::app::Editor;
use eframe::egui::emath::GuiRounding;
use eframe::egui::text::LayoutJob;
use eframe::egui::*;
use physics::suggest;
use session::net::{CHAT_BYTES, ToServer, clean_chat, cut};
use std::sync::Arc;
use std::time::{Duration, Instant};

const KEPT: usize = 200;
/// As in DDNet
const SHOWN: f32 = 16.0;
const FADES: f32 = 2.0;
const WIDTH: f32 = 260.0;
const MARGIN: f32 = 5.0;
const FONT: f32 = 11.0;
/// The height of the text field
const FIELD: f32 = 20.0;
/// The space above and below the text of a message
const ABOVE: f32 = 1.5;
/// How dark the boxes are
const SHADE: f32 = 120.0;
/// How many commands are suggested
const SUGGESTED: usize = 3;
/// What the editor itself writes, in the color of DDNet's server messages
const NOTE: Color32 = Color32::from_rgb(255, 255, 128);

struct Line {
    /// Who wrote it, unless it is a note
    author: Option<(String, Color32)>,
    text: String,
    color: Color32,
    time: Instant,
}

/// Adds a text with the color codes that Entity Client has.
pub fn append_colored(job: &mut LayoutJob, text: &str, size: f32, normal: Color32) {
    for (color, part) in client::color_codes(text) {
        let color = color.map_or(normal, |[r, g, b]| Color32::from_rgb(r, g, b));
        job.append(
            part,
            0.0,
            TextFormat::simple(FontId::proportional(size), color),
        );
    }
}

#[derive(Default)]
pub struct Chat {
    lines: Vec<Line>,
    /// What is being written, also while it is closed
    draft: String,
    open: bool,
    focus: bool,
    /// What was typed before a command was chosen with Tab, and which one it is
    completion: Option<(String, usize)>,
    cursor_to_end: bool,
}

impl Chat {
    fn add(&mut self, author: Option<(String, Color32)>, text: String, color: Color32) {
        let excess = (self.lines.len() + 1).saturating_sub(KEPT);
        self.lines.drain(..excess);
        self.lines.push(Line {
            author,
            text,
            color,
            time: Instant::now(),
        });
    }

    pub fn note(&mut self, text: String) {
        self.add(None, format!("*** {text}"), NOTE);
    }

    /// What a bind says, or the echo command
    pub fn echo(&mut self, text: &str, [r, g, b]: [u8; 3]) {
        self.add(None, format!("— {text}"), Color32::from_rgb(r, g, b));
    }

    /// Something that somebody known wrote
    pub fn message(&mut self, author: Option<(String, Color32)>, text: &str) {
        if let (Some(author), Some(text)) = (author, clean_chat(text)) {
            self.add(Some(author), text, Color32::WHITE);
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn close(&mut self) {
        self.open = false;
    }
}

impl Line {
    fn galley(&self, ui: &Ui, width: f32) -> Arc<Galley> {
        let mut job = LayoutJob::default();
        let format = |color| TextFormat::simple(FontId::proportional(FONT), color);
        if let Some((name, color)) = &self.author {
            job.append(&format!("{name}: "), 0.0, format(*color));
        }
        append_colored(&mut job, &self.text, FONT, self.color);
        job.wrap.max_width = width;
        ui.fonts(|f| f.layout_job(job))
    }

    /// The text in a box, which is the same whether the chat is open or not. Everything is a whole
    /// number of pixels, so that all gaps are the same.
    fn boxed(&self, ui: &Ui, width: f32) -> (Arc<Galley>, Vec2) {
        let round = |v: f32| v.round_to_pixels(ui.ctx().pixels_per_point());
        let galley = self.galley(ui, width - 2.0 * MARGIN);
        let size = galley.size();
        let above = round(ABOVE);
        let size = vec2(round(size.x + 2.0 * MARGIN), round(size.y) + 2.0 * above);
        (galley, size)
    }

    /// From 1 to 0 at the end of the time it is shown
    fn strength(&self) -> f32 {
        ((SHOWN - self.time.elapsed().as_secs_f32()) / FADES).clamp(0.0, 1.0)
    }
}

impl Coop {
    pub(super) fn author(&self, client: u32) -> Option<(String, Color32)> {
        let own = self.id == Some(client);
        let name = match self.peers.get(&client) {
            Some(peer) => peer.name.clone(),
            None if own => self.login.name.clone(),
            None => return None,
        };
        Some((name, peer_color(client)))
    }
}

impl Editor {
    pub fn open_chat(&mut self, text: &str) {
        let in_coop = self.coop.as_ref().is_some_and(|c| c.document.is_some());
        if !in_coop && self.play.is_none() {
            return self.notify("The chat is there while you map together with others.".into());
        }
        (self.chat.open, self.chat.focus) = (true, true);
        if !text.is_empty() {
            self.chat.draft = text.to_owned();
        }
        // The key that opens it must not be written, or send a message right away.
        let is_key = |e: &Event| matches!(e, Event::Key { .. } | Event::Text(_));
        self.ctx.input_mut(|i| i.events.retain(|e| !is_key(e)));
    }

    pub fn show_chat(&mut self, ui: &Ui, area: Rect) {
        if self.coop.is_none() && self.play.is_none() {
            return;
        }
        let pixels = ui.ctx().pixels_per_point();
        let round = |v: f32| v.round_to_pixels(pixels);
        let width = round(WIDTH.min(area.width() - 2.0 * MARGIN));
        let corner = area.left_bottom() + vec2(MARGIN, -MARGIN);
        let corner = pos2(round(corner.x), round(corner.y));
        if self.chat.open {
            let runs_commands = self.play.is_some();
            let size = vec2(width, area.height() * 0.6);
            if let Some(text) = self.chat.write(ui.ctx(), corner, size, runs_commands) {
                self.say(&text);
            }
            return;
        }
        let painter = ui.painter().with_clip_rect(area);
        // The place of the text field stays free, so that nothing moves when it opens.
        let gap = gap(ui);
        let mut bottom = corner.y - round(FIELD) - gap;
        for line in self.chat.lines.iter().rev() {
            let strength = line.strength();
            if strength == 0.0 || bottom < area.center().y {
                break;
            }
            let (galley, size) = line.boxed(ui, width);
            let rect = Rect::from_min_size(pos2(corner.x, bottom - size.y), size);
            bottom = rect.top() - gap;
            draw_line(&painter, rect, galley, strength);
            let wait = (SHOWN - FADES - line.time.elapsed().as_secs_f32()).max(0.0);
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f32(wait));
        }
    }
}

/// Between two boxes
fn gap(ui: &Ui) -> f32 {
    let pixels = ui.ctx().pixels_per_point();
    1.0f32.round_to_pixels(pixels).max(1.0 / pixels)
}

fn draw_line(painter: &Painter, rect: Rect, galley: Arc<Galley>, strength: f32) {
    let shade = Color32::from_black_alpha((SHADE * strength) as u8);
    painter.rect_filled(rect, 3.0, shade);
    let round = |v: f32| v.round_to_pixels(painter.pixels_per_point());
    let at = rect.min + vec2(round(MARGIN), round(ABOVE));
    let text = epaint::TextShape::new(at, galley, Color32::WHITE);
    painter.add(text.with_opacity_factor(strength));
}

impl Editor {
    /// Sends a message to the others. While testing a map, a slash starts a command.
    pub fn say(&mut self, text: &str) {
        let Some(text) = clean_chat(text) else { return };
        if let Some(command) = text.strip_prefix('/').filter(|_| self.play.is_some()) {
            return self.play_command(command);
        }
        match &mut self.coop {
            Some(coop) if coop.is_connected() => coop.client.send(ToServer::Chat(text)),
            Some(_) => {
                let problem = "Coop: Not sent, as there is no connection right now.";
                self.notify(problem.into());
            }
            None => {
                let name = self.settings.coop_name.clone();
                self.chat.message(Some((name, peer_color(0))), &text);
            }
        }
    }
}

impl Chat {
    /// The open chat. Returns what was sent.
    fn write(
        &mut self,
        ctx: &Context,
        corner: Pos2,
        size: Vec2,
        runs_commands: bool,
    ) -> Option<String> {
        let chat = self;
        let mut message = None;
        let window = Area::new("chat".into())
            .order(Order::Middle)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(corner);
        let show = |ui: &mut Ui| {
            let width = size.x;
            ui.set_width(width);
            let pixels = ui.ctx().pixels_per_point();
            ui.spacing_mut().item_spacing.y = gap(ui);
            ScrollArea::vertical()
                .max_height(size.y)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in &chat.lines {
                        let (galley, size) = line.boxed(ui, width);
                        let row = ui.allocate_space(vec2(width, size.y)).1;
                        let rect = Rect::from_min_size(row.min, size);
                        draw_line(ui.painter(), rect, galley, 1.0);
                    }
                });
            if runs_commands {
                chat.suggest(ui, width);
            }
            let field = TextEdit::singleline(&mut chat.draft)
                .id("chat text".into())
                .char_limit(CHAT_BYTES)
                .hint_text("Chat")
                .lock_focus(runs_commands)
                .desired_width(width);
            let response = ui.add_sized(vec2(width, FIELD.round_to_pixels(pixels)), field);
            if response.changed() {
                chat.completion = None;
            }
            if std::mem::take(&mut chat.cursor_to_end) {
                if let Some(mut state) = TextEdit::load_state(ui.ctx(), response.id) {
                    let end = text::CCursor::new(chat.draft.chars().count());
                    let range = text::CCursorRange::one(end);
                    state.cursor.set_char_range(Some(range));
                    state.store(ui.ctx(), response.id);
                }
            }
            if chat.focus {
                response.request_focus();
                // In its first frame, an area is only measured and cannot keep the focus.
                chat.focus = ui.is_sizing_pass() || !ui.is_enabled();
            } else if !ui.memory(|m| m.has_focus(response.id)) {
                // It stays open while another window is in front.
                (chat.open, chat.completion) = (false, None);
                let sent = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if sent {
                    message = Some(std::mem::take(&mut chat.draft));
                }
            }
            chat.draft = cut(&chat.draft, CHAT_BYTES);
        };
        window.show(ctx, show);
        message
    }

    /// The commands of the server that fit best. Tab goes through them.
    fn suggest(&mut self, ui: &mut Ui, width: f32) {
        let back = ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Tab));
        let next = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab));
        let typed = match &self.completion {
            Some((typed, _)) => typed.clone(),
            None => self.draft.clone(),
        };
        let Some(typed) = typed.strip_prefix('/') else {
            return;
        };
        let (name, rest) = typed.split_once(' ').unwrap_or((typed, ""));
        let mut found = suggest(name);
        if typed.contains(' ') {
            // Only how to go on with the one that is there
            found.retain(|c| c.name == name && rest.is_empty());
        }
        found.truncate(SUGGESTED);
        let count = found.len();
        if (next || back) && !typed.contains(' ') && count > 0 {
            let chosen = match &self.completion {
                Some((_, chosen)) if back => (chosen + count - 1) % count,
                Some((_, chosen)) => (chosen + 1) % count,
                None if back => count - 1,
                None => 0,
            };
            self.completion = Some((format!("/{typed}"), chosen));
            self.draft = format!("/{}", found[chosen].name);
            self.cursor_to_end = true;
        }
        let chosen = self.completion.as_ref().map(|c| c.1);
        let gray = Color32::from_gray(170);
        // The best one is next to the text field.
        for (i, command) in found.iter().enumerate().rev() {
            let mut job = LayoutJob::default();
            let mut add = |text: &str, color| {
                job.append(
                    text,
                    0.0,
                    TextFormat::simple(FontId::proportional(FONT), color),
                );
            };
            let name = if chosen == Some(i) {
                NOTE
            } else {
                Color32::WHITE
            };
            add(&format!("/{} ", command.name), name);
            add(command.usage, gray);
            add(if command.usage.is_empty() { "" } else { "  " }, gray);
            add(command.help, gray);
            job.wrap = text::TextWrapping::truncate_at_width(width - 2.0 * MARGIN);
            let galley = ui.fonts(|f| f.layout_job(job));
            let round = |v: f32| v.round_to_pixels(ui.ctx().pixels_per_point());
            let height = round(galley.size().y) + 2.0 * round(ABOVE);
            let rect = ui.allocate_space(vec2(width, height)).1;
            draw_line(ui.painter(), rect, galley, 1.4);
        }
    }
}
