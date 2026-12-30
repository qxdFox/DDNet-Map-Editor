//! The chat at the bottom left of the map. New messages show up for a while, and it can be opened to
//! write and to read older ones.

use super::{Coop, peer_color};
use crate::app::Editor;
use eframe::egui::text::LayoutJob;
use eframe::egui::*;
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
/// What the editor itself writes, in the color of DDNet's server messages
const NOTE: Color32 = Color32::from_rgb(255, 255, 128);

struct Line {
    /// Who wrote it, unless it is a note
    author: Option<(String, Color32)>,
    text: String,
    time: Instant,
}

#[derive(Default)]
pub struct Chat {
    lines: Vec<Line>,
    /// What is being written, also while it is closed
    draft: String,
    open: bool,
    focus: bool,
}

impl Chat {
    fn add(&mut self, author: Option<(String, Color32)>, text: String) {
        let excess = (self.lines.len() + 1).saturating_sub(KEPT);
        self.lines.drain(..excess);
        self.lines.push(Line {
            author,
            text,
            time: Instant::now(),
        });
    }

    pub fn note(&mut self, text: String) {
        self.add(None, format!("*** {text}"));
    }
}

impl Line {
    fn galley(&self, ui: &Ui, width: f32) -> Arc<Galley> {
        let mut job = LayoutJob::default();
        let format = |color| TextFormat::simple(FontId::proportional(FONT), color);
        let color = match &self.author {
            Some((name, color)) => {
                job.append(&format!("{name}: "), 0.0, format(*color));
                Color32::WHITE
            }
            None => NOTE,
        };
        job.append(&self.text, 0.0, format(color));
        job.wrap.max_width = width;
        ui.fonts(|f| f.layout_job(job))
    }

    /// From 1 to 0 at the end of the time it is shown
    fn strength(&self) -> f32 {
        ((SHOWN - self.time.elapsed().as_secs_f32()) / FADES).clamp(0.0, 1.0)
    }
}

impl Coop {
    pub(super) fn chat_message(&mut self, client: u32, text: &str) {
        let own = self.id == Some(client);
        let name = match self.peers.get(&client) {
            Some(peer) => peer.name.clone(),
            None if own => self.login.name.clone(),
            None => return,
        };
        if let Some(text) = clean_chat(text) {
            self.chat.add(Some((name, peer_color(client))), text);
        }
    }
}

impl Editor {
    pub fn open_chat(&mut self) {
        let Some(coop) = self.coop.as_mut().filter(|c| c.document.is_some()) else {
            return self.notify("The chat is there while you map together with others.".into());
        };
        (coop.chat.open, coop.chat.focus) = (true, true);
        // The key that opens it must not be written, or send a message right away.
        let is_key = |e: &Event| matches!(e, Event::Key { .. } | Event::Text(_));
        self.ctx.input_mut(|i| i.events.retain(|e| !is_key(e)));
    }

    pub fn show_chat(&mut self, ui: &Ui, area: Rect) {
        let Some(coop) = &mut self.coop else { return };
        let width = WIDTH.min(area.width() - 2.0 * MARGIN);
        let corner = area.left_bottom() + vec2(MARGIN, -MARGIN);
        if coop.chat.open {
            let height = area.height() * 0.6;
            if let Some(problem) = coop.write_chat(ui.ctx(), corner, vec2(width, height)) {
                self.notify(problem.into());
            }
            return;
        }
        let painter = ui.painter().with_clip_rect(area);
        let mut bottom = corner.y;
        for line in coop.chat.lines.iter().rev() {
            let strength = line.strength();
            if strength == 0.0 || bottom < area.center().y {
                break;
            }
            let galley = line.galley(ui, width - 2.0 * MARGIN);
            let size = galley.size() + vec2(2.0 * MARGIN, 3.0);
            let rect = Rect::from_min_size(pos2(corner.x, bottom - size.y), size);
            bottom = rect.top() - 1.0;
            let shade = Color32::from_black_alpha((120.0 * strength) as u8);
            painter.rect_filled(rect, 3.0, shade);
            let at = rect.min + vec2(MARGIN, 1.5);
            let text = epaint::TextShape::new(at, galley, Color32::WHITE);
            painter.add(text.with_opacity_factor(strength));
            let wait = (SHOWN - FADES - line.time.elapsed().as_secs_f32()).max(0.0);
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f32(wait));
        }
    }
}

impl Coop {
    /// The open chat. Returns why a message could not be sent.
    fn write_chat(&mut self, ctx: &Context, corner: Pos2, size: Vec2) -> Option<&'static str> {
        let connected = self.is_connected();
        let chat = &mut self.chat;
        let mut problem = None;
        let window = Area::new("chat".into())
            .order(Order::Middle)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(corner);
        let frame = Frame::new()
            .fill(Color32::from_black_alpha(170))
            .corner_radius(3.0)
            .inner_margin(MARGIN);
        let show = |ui: &mut Ui| {
            let width = size.x - 2.0 * MARGIN;
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 3.0;
            ScrollArea::vertical()
                .max_height(size.y)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in &chat.lines {
                        let galley = line.galley(ui, width - 8.0);
                        let row = vec2(width - 8.0, galley.size().y);
                        let rect = ui.allocate_space(row).1;
                        ui.painter().galley(rect.min, galley, Color32::WHITE);
                    }
                });
            let field = TextEdit::singleline(&mut chat.draft)
                .id("chat text".into())
                .char_limit(CHAT_BYTES)
                .hint_text("Chat")
                .desired_width(width);
            let response = ui.add(field);
            if chat.focus {
                response.request_focus();
                // In its first frame, an area is only measured and cannot keep the focus.
                chat.focus = ui.is_sizing_pass() || !ui.is_enabled();
            } else if !ui.memory(|m| m.has_focus(response.id)) {
                // It stays open while another window is in front.
                chat.open = false;
                let sent = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if sent && !connected {
                    problem = Some("Coop: Not sent, as there is no connection right now.");
                } else if sent {
                    if let Some(text) = clean_chat(&chat.draft) {
                        self.client.send(ToServer::Chat(text));
                    }
                    chat.draft.clear();
                }
            }
            chat.draft = cut(&chat.draft, CHAT_BYTES);
        };
        window.show(ctx, |ui| frame.show(ui, show));
        problem
    }
}
