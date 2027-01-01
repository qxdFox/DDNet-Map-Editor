//! Shows how fast the editor draws, in the corner of the map.

use crate::app::Editor;
use crate::widgets::{line_width, snap};
use ddmap::{Layer, LayerContent};
use eframe::egui::{Align2, Color32, FontId, Rect, Ui, pos2, vec2};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Bars of the graph, one for each frame
const GRAPH_FRAMES: usize = 240;
const GRAPH_HEIGHT: f32 = 50.0;
/// Numbers that change with every frame could not be read.
const REFRESH: Duration = Duration::from_millis(250);
/// How long frames count for the numbers
const PERIOD: f32 = 1000.0;

/// Times in milliseconds
#[derive(Clone, Copy)]
struct Frame {
    /// Since the frame before
    interval: f32,
    /// What the editor needed to calculate it, without waiting
    work: f32,
}

#[derive(Default)]
pub struct State {
    last: Option<Instant>,
    frames: VecDeque<Frame>,
    lines: Vec<String>,
    refreshed: Option<Instant>,
}

#[derive(Debug, PartialEq)]
struct Stats {
    fps: f32,
    average: f32,
    longest: f32,
    /// Frames per second during the slowest hundredth of the frames
    low: f32,
    work: f32,
    longest_work: f32,
}

fn stats(frames: &[Frame]) -> Option<Stats> {
    let count = frames.len() as f32;
    let mut intervals: Vec<f32> = frames.iter().map(|f| f.interval).collect();
    let average = intervals.iter().sum::<f32>() / count;
    if frames.is_empty() || average <= 0.0 {
        return None;
    }
    intervals.sort_by(|a, b| b.total_cmp(a));
    let slowest = &intervals[..frames.len().div_ceil(100)];
    let slowest = slowest.iter().sum::<f32>() / slowest.len() as f32;
    let work = frames.iter().map(|f| f.work);
    Some(Stats {
        fps: 1000.0 / average,
        average,
        longest: intervals[0],
        low: 1000.0 / slowest,
        work: work.clone().sum::<f32>() / count,
        longest_work: work.fold(0.0, f32::max),
    })
}

/// The height of the graph in milliseconds: the first round number above everything in it
fn scale(longest: f32) -> f32 {
    let steps = [5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0];
    steps.into_iter().find(|s| *s >= longest).unwrap_or(1000.0)
}

fn color(interval: f32) -> Color32 {
    match interval {
        // 120 and 60 frames per second
        t if t <= 8.4 => Color32::from_rgb(90, 220, 90),
        t if t <= 16.8 => Color32::from_rgb(240, 200, 60),
        _ => Color32::from_rgb(240, 80, 80),
    }
}

impl State {
    /// Has to be called in every frame. `work` belongs to the one before.
    fn add(&mut self, work: Option<f32>) {
        let now = Instant::now();
        if let Some(last) = self.last.replace(now) {
            self.frames.push_back(Frame {
                interval: (now - last).as_secs_f32() * 1000.0,
                work: work.unwrap_or_default() * 1000.0,
            });
        }
        let mut sum: f32 = self.frames.iter().map(|f| f.interval).sum();
        while self.frames.len() > GRAPH_FRAMES && sum > PERIOD {
            sum -= self.frames.pop_front().map_or(0.0, |f| f.interval);
        }
    }
}

impl Editor {
    pub fn update_debug_info(&mut self, work: Option<f32>) {
        if !self.settings.show_fps {
            // Nothing is measured while it is off.
            if self.debug_info.last.is_some() {
                self.debug_info = State::default();
            }
            return;
        }
        self.debug_info.add(work);
        let refreshed = self.debug_info.refreshed;
        if refreshed.is_none_or(|time| time.elapsed() > REFRESH) {
            self.debug_info.refreshed = Some(Instant::now());
            self.debug_info.lines = self.debug_lines();
        }
    }

    fn debug_lines(&self) -> Vec<String> {
        // Those of the last second
        let mut time = 0.0;
        let recent = self.debug_info.frames.iter().rev().take_while(|f| {
            let counts = time < PERIOD;
            time += f.interval;
            counts
        });
        let recent: Vec<Frame> = recent.copied().collect();
        let Some(stats) = stats(&recent) else {
            return vec![];
        };
        let mut lines = vec![
            format!("{:.0} FPS, 1% low {:.0}", stats.fps, stats.low),
            format!(
                "Frame {:.2} ms, longest {:.2} ms",
                stats.average, stats.longest
            ),
            format!(
                "CPU {:.2} ms, longest {:.2} ms",
                stats.work, stats.longest_work
            ),
        ];
        if !self.settings.debug_details {
            return lines;
        }
        lines.push(format!("Frame limit {}", self.pace.rate()));
        let (size, scale) = self.ctx.input(|i| {
            (
                i.screen_rect.size() * i.pixels_per_point,
                i.pixels_per_point,
            )
        });
        lines.push(format!(
            "Window {:.0} x {:.0}, scale {scale:.2}",
            size.x, size.y
        ));
        lines.push(self.graphics_card.clone());
        let map = self.doc.session.map();
        let (mut quads, mut tiles) = (0, 0);
        for layer in map.layers() {
            match &layer.content {
                LayerContent::Quads(all) => quads += all.len(),
                _ => tiles += Layer::tiles(layer).map_or(0, |t| t.count()),
            }
        }
        lines.push(format!(
            "{} groups, {} layers, {quads} quads",
            map.groups.len(),
            map.layers().count()
        ));
        lines.push(format!(
            "{:.1} million tiles, {} images, {} sounds",
            tiles as f32 / 1e6,
            map.images.len(),
            map.sounds.len()
        ));
        if let Some(coop) = self.coop.as_ref().filter(|c| c.is_connected()) {
            let ping = coop.client.latency().unwrap_or_default();
            lines.push(format!(
                "Coop: {} people, ping {ping} ms{}",
                coop.peers.len() + 1,
                if coop.client.uses_udp() { ", UDP" } else { "" }
            ));
        }
        lines
    }

    pub fn show_debug_info(&self, ui: &Ui, area: Rect) {
        const ROW: f32 = 12.0;
        const MARGIN: f32 = 5.0;
        let state = &self.debug_info;
        if !self.settings.show_fps || state.lines.is_empty() {
            return;
        }
        let scale_factor = ui.ctx().pixels_per_point();
        let snap = |position| snap(scale_factor, position);
        // Bars of whole pixels have no gaps between them.
        let bar = (scale_factor * 0.8).round().max(1.0) / scale_factor;
        let graph = match self.settings.debug_graph {
            true => GRAPH_HEIGHT + MARGIN,
            false => 0.0,
        };
        let width = (GRAPH_FRAMES as f32 * bar).max(205.0) + 2.0 * MARGIN;
        let height = state.lines.len() as f32 * ROW + graph + 2.0 * MARGIN;
        let min = snap(pos2(area.right() - width - MARGIN, area.top() + MARGIN));
        let rect = Rect::from_min_size(min, vec2(width, height));
        let painter = ui.painter().with_clip_rect(area);
        painter.rect_filled(rect, 3.0, Color32::from_black_alpha(170));
        for (i, line) in state.lines.iter().enumerate() {
            painter.text(
                rect.min + vec2(MARGIN, MARGIN + i as f32 * ROW),
                Align2::LEFT_TOP,
                line,
                FontId::proportional(10.0),
                Color32::WHITE,
            );
        }
        if !self.settings.debug_graph {
            return;
        }
        let bottom = snap(rect.right_bottom() - vec2(MARGIN, MARGIN));
        let frames = || state.frames.iter().rev().take(GRAPH_FRAMES);
        let top = scale(frames().map(|f| f.interval).fold(0.0, f32::max));
        // The newest frame is on the right.
        for (i, frame) in frames().enumerate() {
            let right = bottom.x - i as f32 * bar;
            let column = |time: f32| {
                let height = (time / top).min(1.0) * GRAPH_HEIGHT;
                Rect::from_min_max(pos2(right - bar, bottom.y - height), pos2(right, bottom.y))
            };
            painter.rect_filled(column(frame.interval), 0.0, color(frame.interval));
            let work = Color32::from_rgb(60, 120, 230);
            painter.rect_filled(column(frame.work.min(frame.interval)), 0.0, work);
        }
        let line = Rect::from_min_max(
            pos2(rect.left() + MARGIN, bottom.y - GRAPH_HEIGHT),
            pos2(bottom.x, bottom.y - GRAPH_HEIGHT + line_width(scale_factor)),
        );
        painter.rect_filled(line, 0.0, Color32::from_white_alpha(80));
        painter.text(
            line.left_bottom() + vec2(1.0, 1.0),
            Align2::LEFT_TOP,
            format!("{top:.0} ms"),
            FontId::proportional(8.0),
            Color32::from_white_alpha(200),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(intervals: &[f32]) -> Vec<Frame> {
        let frame = |interval: &f32| Frame {
            interval: *interval,
            work: interval / 2.0,
        };
        intervals.iter().map(frame).collect()
    }

    #[test]
    fn slow_frames_are_noticed() {
        let mut intervals = vec![2.0; 198];
        intervals.extend([52.0, 48.0]);
        let stats = stats(&frames(&intervals)).unwrap();
        assert!((stats.average - 2.48).abs() < 0.001);
        assert!((stats.fps - 403.2).abs() < 0.1);
        assert_eq!((stats.longest, stats.longest_work), (52.0, 26.0));
        assert_eq!(stats.low, 20.0);
    }

    #[test]
    fn nothing_was_measured_yet() {
        assert_eq!(stats(&[]), None);
        assert_eq!(stats(&frames(&[0.0])), None);
    }

    #[test]
    fn the_graph_has_space_for_every_frame() {
        assert_eq!(
            [0.0, 5.0, 5.1, 70.0, 9e9].map(scale),
            [5.0, 5.0, 10.0, 100.0, 1000.0]
        );
    }
}
