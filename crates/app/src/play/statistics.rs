//! Frames per second, ping and how often the host sends the game, in the corner of the window. This
//! follows `performance_statistics.cpp` of Entity Client.

use super::bind_wheel::LETTERS;
use client::Client;
use eframe::egui::emath::GuiRounding;
use eframe::egui::*;
use std::time::{Duration, Instant};

/// The height of the window in the units of the client
const HEIGHT: f32 = 1800.0;
const TEXT: f32 = 23.5;
const PADDING: f32 = 22.0;
/// The numbers stay readable in small windows, in points.
const SMALLEST: f32 = 8.0;
const VALUE: Color32 = Color32::from_rgb(77, 204, 153);
/// Numbers that change with every frame could not be read.
const REFRESH: Duration = Duration::from_millis(50);
const SECOND: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct Statistics {
    last: Option<Instant>,
    /// How long a frame takes, in seconds
    average: f32,
    fps: i32,
    refreshed: Option<Instant>,
    /// How often something has arrived from the host, since when, and in the second before that
    count: u32,
    since: Option<Instant>,
    rate: i32,
}

impl Statistics {
    /// Has to be called in every frame.
    pub fn frame(&mut self, now: Instant) {
        let since = *self.since.get_or_insert(now);
        let Some(last) = self.last.replace(now) else {
            return;
        };
        let took = (now - last).as_secs_f32();
        if now - last >= SECOND {
            // It was not shown for a while, so everything is measured again.
            (self.average, self.count, self.since) = (0.0, 0, Some(now));
            return;
        }
        self.average = match self.average {
            average if average > 0.0 => average * 0.9 + took * 0.1,
            _ => took,
        };
        let is_due = |t: Instant| now - t >= REFRESH;
        if self.refreshed.is_none_or(is_due) && self.average > 0.0 {
            self.refreshed = Some(now);
            self.fps = (1.0 / self.average).round() as i32;
        }
        if now - since >= SECOND {
            self.rate = (self.count as f32 / (now - since).as_secs_f32()).round() as i32;
            (self.count, self.since) = (0, Some(now));
        }
    }

    /// The next tick has arrived from the host.
    pub fn arrived(&mut self) {
        self.count += 1;
    }

    /// `ping` is missing while nobody else decides about the game. Then nothing arrives either.
    pub fn draw(&self, painter: &Painter, window: Rect, client: &Client, ping: Option<u32>) {
        let ctx = painter.ctx();
        let unit = ctx.screen_rect().height() / HEIGHT;
        let unit = unit.max(SMALLEST / (TEXT * LETTERS));
        let pixels = ctx.pixels_per_point();
        let all = [
            ("ec_statistics_show_fps", "FPS: ", Some(self.fps)),
            ("ec_statistics_show_ping", "Ping: ", ping.map(|p| p as i32)),
            (
                "ec_statistics_show_snap_rate",
                "Snap Rate: ",
                ping.map(|_| self.rate),
            ),
        ];
        let font = FontId::proportional(TEXT * LETTERS * unit);
        let mut left = PADDING * unit;
        for (name, label, value) in all {
            let Some(value) = value.filter(|_| client.variables.is_on(name)) else {
                continue;
            };
            let value = value.to_string();
            // All digits are equally wide, so the box only changes with their number.
            let mut job = text::LayoutJob::default();
            for (text, color) in [(label, Color32::WHITE), (&value, VALUE)] {
                job.append(text, 0.0, TextFormat::simple(font.clone(), color));
            }
            let text = painter.layout_job(job);
            let size = vec2(text.size().x + TEXT * unit, TEXT * 1.35 * unit);
            let rect = Rect::from_min_size(window.min + vec2(left, 0.0), size);
            let rect = rect.round_to_pixels(pixels);
            painter.rect_filled(rect, 0.0, Color32::from_white_alpha(38));
            let at = rect.center() - text.size() / 2.0;
            painter.galley(at.round_to_pixels(pixels), text, Color32::WHITE);
            left += size.x + PADDING * unit;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_and_ticks_are_counted_by_time() {
        let (mut all, start) = (Statistics::default(), Instant::now());
        for i in 0..=400u64 {
            all.frame(start + Duration::from_millis(5 * i));
            if i % 4 == 0 {
                all.arrived();
            }
        }
        assert_eq!((all.fps, all.rate), (200, 50));
        // A break does not count as a slow frame.
        all.frame(start + Duration::from_secs(60));
        all.frame(start + Duration::from_millis(60_005));
        assert_eq!((all.fps, all.rate), (200, 50));
    }
}
