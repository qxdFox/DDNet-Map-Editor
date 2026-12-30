//! Drives the real editor from a file, for tests and measurements (feature `script`).
//!
//! One command per line, positions in points:
//! `move X Y`, `down|up left|right|middle`, `wheel LINES`, `key [ctrl+][shift+]NAME`,
//! `hold NAME`, `release NAME`, `text WORDS`, `wait FRAMES`, `shot FILE.png`, `fullscreen`, `size WIDTH HEIGHT` in pixels, `fps FRAMES`,
//! `idle SECONDS` (counts the frames that are drawn without input), `quit`

use eframe::egui::*;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Opens the window where the file `position` of the script folder says, and without taking the
/// focus, so that it is not in the way of whoever uses the computer.
pub fn place_window(viewport: &mut ViewportBuilder) {
    let file = crate::assets::data_folder().map(|f| f.join("position"));
    let text = file.and_then(|f| std::fs::read_to_string(f).ok());
    let place: Vec<f32> = text
        .iter()
        .flat_map(|t| t.split_whitespace())
        .filter_map(|n| n.parse().ok())
        .collect();
    let mut new = viewport.clone().with_active(false);
    if let [x, y] = place[..] {
        new = new.with_position([x, y]);
    }
    *viewport = new;
}

pub struct Script {
    lines: VecDeque<String>,
    wait: u32,
    shot: Option<String>,
    fps: Option<(u32, u32, Instant)>,
    /// Until when, and the times between the frames in ms
    idle: Option<(Instant, Vec<f64>)>,
    last_frame: Instant,
    /// When the last frame began, so that what it did counts as well
    previous: Instant,
    longest: f64,
    mouse: Pos2,
    /// Held down since the last `hold`
    modifiers: Modifiers,
}

impl Script {
    pub fn from_env() -> Option<Self> {
        let text =
            std::fs::read_to_string(std::env::var_os("DDMAP_SCRIPT")?).expect("readable script");
        let lines = text
            .lines()
            .map(|l| l.trim().to_owned())
            .filter(|l| !l.is_empty())
            .collect();
        Some(Self {
            lines,
            wait: 10,
            shot: None,
            fps: None,
            idle: None,
            last_frame: Instant::now(),
            previous: Instant::now(),
            longest: 0.0,
            mouse: Pos2::ZERO,
            modifiers: Modifiers::NONE,
        })
    }

    pub fn step(&mut self, ctx: &Context, input: &mut RawInput) {
        let previous = std::mem::replace(&mut self.previous, Instant::now());
        // The real mouse must not interfere, and neither must other windows.
        input
            .events
            .retain(|e| matches!(e, Event::Screenshot { .. }));
        input.focused = true;
        input.modifiers = self.modifiers;
        if let Some((end, times)) = &mut self.idle {
            let now = Instant::now();
            times.push((now - self.last_frame).as_secs_f64() * 1000.0);
            self.last_frame = now;
            if now < *end {
                ctx.request_repaint_after(*end - now);
                return;
            }
            times.sort_by(f64::total_cmp);
            let slowest = &times[times.len() - times.len().div_ceil(100)..];
            let low = 1000.0 * slowest.len() as f64 / slowest.iter().sum::<f64>();
            println!(
                "{} frames, longest gap {:.1} ms, 1% low {low:.0}",
                times.len(),
                times[times.len() - 1]
            );
            self.idle = None;
        }
        ctx.request_repaint();
        for event in &input.events {
            if let (Event::Screenshot { image, .. }, Some(path)) = (event, &self.shot) {
                let [w, h] = image.size.map(|s| s as u32);
                let bytes: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
                image::save_buffer(path, &bytes, w, h, image::ColorType::Rgba8)
                    .expect("saved screenshot");
            }
        }
        // Without a command for it, the editor itself wants the picture.
        if self.shot.take_if(|_| !input.events.is_empty()).is_some() {
            input.events.clear();
        }
        let frame = self.last_frame.elapsed().as_secs_f64() * 1000.0;
        self.last_frame = Instant::now();
        self.longest = self.longest.max(frame);
        if let Some((total, left, start)) = &mut self.fps {
            *left -= 1;
            if *left > 0 {
                return;
            }
            let millis = start.elapsed().as_secs_f64() * 1000.0 / *total as f64;
            println!(
                "{total} frames, {millis:.3} ms per frame, longest {:.1} ms",
                self.longest
            );
            self.longest = 0.0;
            self.fps = None;
        }
        if self.shot.is_some() {
            return;
        }
        if self.wait > 0 {
            self.wait -= 1;
            return;
        }
        let Some(line) = self.lines.pop_front() else {
            return;
        };
        let (command, rest) = line.split_once(' ').unwrap_or((&line, ""));
        let number = |i: usize| {
            rest.split(' ')
                .nth(i)
                .and_then(|n| n.parse::<f32>().ok())
                .expect("number")
        };
        match command {
            "move" => {
                self.mouse = pos2(number(0), number(1));
                input.events.push(Event::PointerMoved(self.mouse));
            }
            "down" | "up" => input.events.push(Event::PointerButton {
                pos: self.mouse,
                button: match rest {
                    "right" => PointerButton::Secondary,
                    "middle" => PointerButton::Middle,
                    _ => PointerButton::Primary,
                },
                pressed: command == "down",
                modifiers: input.modifiers,
            }),
            "size" => ctx.send_viewport_cmd(ViewportCommand::InnerSize(
                vec2(number(0), number(1)) / ctx.pixels_per_point(),
            )),
            "fullscreen" => ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true)),
            "wheel" => input.events.push(Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0.0, number(0)),
                modifiers: input.modifiers,
            }),
            "key" | "hold" | "release" => {
                let mut modifiers = Modifiers::NONE;
                let mut key = None;
                for part in rest.split('+') {
                    match part {
                        "ctrl" => {
                            modifiers |= Modifiers {
                                ctrl: true,
                                command: true,
                                ..Modifiers::NONE
                            }
                        }
                        "shift" => modifiers |= Modifiers::SHIFT,
                        "alt" => modifiers |= Modifiers::ALT,
                        name => key = Key::from_name(name),
                    }
                }
                input.modifiers = modifiers;
                self.modifiers = if command == "hold" {
                    modifiers
                } else {
                    Modifiers::NONE
                };
                let event = |pressed| Event::Key {
                    key: key.expect("known key"),
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                };
                // Real windows send this instead of the key.
                let copies = modifiers.command && key == Some(Key::C);
                match command {
                    "release" => {}
                    _ if copies => input.events.push(Event::Copy),
                    _ => input.events.push(event(true)),
                }
                if command != "hold" {
                    input.events.push(event(false));
                }
            }
            "text" => input.events.push(Event::Text(rest.into())),
            "wait" => self.wait = number(0) as u32,
            "fps" => self.fps = Some((number(0) as u32, number(0) as u32, Instant::now())),
            "shot" => {
                self.shot = Some(rest.into());
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
            }
            "idle" => {
                self.last_frame = previous;
                self.idle = Some((Instant::now() + Duration::from_secs_f32(number(0)), vec![]));
            }
            "quit" => std::process::exit(0),
            _ => panic!("unknown script command '{line}'"),
        }
    }
}
