//! Text mode: the keyboard places the letters of a font instead of using shortcuts.

use crate::app::{Editor, load_texture};
use crate::canvas::{TILE, Transform, tile_at};
use crate::keybinds::{Bind, Chord};
use crate::tools::Dialog;
use crate::widgets::is_free;
use ddmap::*;
use eframe::egui::{Color32, Event, Key, Painter, Pos2, Rect, Response, TextureHandle};
use session::typing::Typing;
use std::time::{Duration, Instant};

/// How long the cursor is visible and hidden
const BLINK: Duration = Duration::from_millis(500);

pub struct TextMode {
    typing: Typing,
    /// When the cursor became visible
    shown: Instant,
    symbol: TextureHandle,
}

impl Editor {
    /// Asks first if this layer was never written on.
    pub fn start_text_mode(&mut self) {
        let Some(layer) = self.selected_layer() else {
            return;
        };
        let design = layer.tiles().is_some_and(|t| t.kind == TilesKind::Tiles);
        if !design {
            return;
        }
        if layer.props.image.is_none() {
            return self.notify("Text mode needs a layer with the image of a font".into());
        }
        let at = tile_at(self.canvas.cursor.map_or([0.0; 2], |c| c.target));
        match self.doc.text_layers.contains(&layer.id) {
            true => self.write_on(layer.id, at),
            false => self.dialog = Some(Dialog::TextMode(layer.id, at)),
        }
    }

    pub fn write_on(&mut self, layer: Id, at: [i32; 2]) {
        self.stop_text_mode();
        self.doc.text_layers.insert(layer);
        self.doc.session.begin_group("Text");
        let mut typing = Typing::new(layer, at);
        // The mouse may be outside of the layer.
        typing.step(&self.doc.session, [0, 0], false);
        self.text_mode = Some(TextMode {
            typing,
            shown: Instant::now(),
            symbol: load_texture(&self.ctx, "cursor_text"),
        });
    }

    pub fn stop_text_mode(&mut self) {
        if self.text_mode.take().is_some() {
            self.doc.session.end_group();
        }
    }

    /// Handles the keyboard. Returns whether shortcuts are switched off.
    pub fn use_text_mode(&mut self) -> bool {
        let Some(mode) = &mut self.text_mode else {
            return false;
        };
        if self.doc.selected != Some(mode.typing.layer) || self.ctx.wants_keyboard_input() {
            self.stop_text_mode();
            return false;
        }
        let events = self.ctx.input(|i| i.events.clone());
        let session = &mut self.doc.session;
        let typing = &mut mode.typing;
        let mut used = false;
        for event in events {
            let (key, modifiers) = match event {
                Event::Paste(text) => {
                    typing.write(session, &text);
                    used = true;
                    continue;
                }
                Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    ..
                } => (key, modifiers),
                _ => continue,
            };
            used = true;
            let step = match key {
                Key::ArrowLeft => [-1, 0],
                Key::ArrowRight => [1, 0],
                Key::ArrowUp => [0, -1],
                Key::ArrowDown => [0, 1],
                _ => [0, 0],
            };
            if step != [0, 0] {
                typing.step(session, step, modifiers.command);
                continue;
            }
            // Letters are written instead, whatever else they do.
            let chord = Chord::new(key, modifiers);
            let keys = self.settings.keys.get(Bind::Values);
            let ends = keys.contains(&Some(chord)) && !chord.writes_text();
            if key == Key::Escape || modifiers.command || ends {
                self.stop_text_mode();
                // Other shortcuts do what they always do, also in this frame.
                return key == Key::Escape || ends;
            }
            match key {
                Key::Backspace => typing.delete(session, true),
                Key::Delete => typing.delete(session, false),
                Key::Home => typing.go_to_edge(session, false),
                Key::End => typing.go_to_edge(session, true),
                Key::Enter => typing.write(session, "\n"),
                Key::Space => typing.write(session, " "),
                _ if key.name().len() == 1 => typing.write(session, key.name()),
                _ => {}
            }
        }
        if used {
            mode.shown = Instant::now();
            let at = typing.at.map(|v| v as f32 * TILE);
            let camera = &mut self.doc.camera;
            let away = [0, 1].map(|i| (at[i] - camera.position[i] - camera.shift[i]) / TILE);
            if away[0].hypot(away[1]) / camera.zoom > 10.0 {
                camera.position = [0, 1].map(|i| at[i] - camera.shift[i]);
            }
        }
        true
    }

    /// Clicking moves the cursor. Clicks on anything else than the map end the text mode.
    pub fn click_in_text(&mut self, response: &Response, mouse: Option<[f32; 2]>) {
        let pressed = response.ctx.input(|i| i.pointer.primary_pressed());
        let Some(mode) = self.text_mode.as_mut().filter(|_| pressed) else {
            return;
        };
        match mouse.filter(|_| is_free(response)) {
            Some(mouse) => {
                mode.typing = Typing::new(mode.typing.layer, tile_at(mouse));
                mode.typing.step(&self.doc.session, [0, 0], false);
                mode.shown = Instant::now();
            }
            None => self.stop_text_mode(),
        }
    }

    pub fn draw_text_cursor(&self, painter: &Painter, t: &Transform) {
        let Some(mode) = &self.text_mode else {
            return;
        };
        let blinks = mode.shown.elapsed().as_millis() / BLINK.as_millis();
        if blinks % 2 == 0 {
            let [x, y] = mode.typing.at;
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            painter.image(mode.symbol.id(), t.tiles([x, y, 1, 1]), uv, Color32::WHITE);
        }
        painter.ctx().request_repaint_after(BLINK / 4);
    }
}
