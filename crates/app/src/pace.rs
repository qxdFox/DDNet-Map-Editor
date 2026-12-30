//! Draws all the time, like DDNet does, and not only when something changes.
//!
//! Monitors with a variable refresh rate (G-Sync, FreeSync) follow the frames of the window. With
//! irregular frames they change their speed all the time, which shows as flicker and makes the
//! whole desktop stutter. Vsync is off, as waiting for it would block Windows while it moves the
//! window.

use eframe::egui::Context;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Frames per second. Above the refresh rate of nearly all monitors, so they stay at their maximum.
const ACTIVE: u32 = 480;
/// The same as DDNet's default for `cl_refresh_rate_inactive`
const INACTIVE: u32 = 120;
const MINIMIZED: u32 = 10;

pub struct Pace {
    rate: Arc<AtomicU32>,
}

impl Pace {
    /// Starts a thread that asks for frames. Unlike timers of the window's own event loop, it also
    /// works while the window is being moved.
    pub fn start(ctx: Context) -> Self {
        let rate = Arc::new(AtomicU32::new(ACTIVE));
        let shared = rate.clone();
        std::thread::spawn(move || {
            let mut next = Instant::now();
            loop {
                let interval = Duration::from_secs(1) / shared.load(Ordering::Relaxed);
                // Being late once must not cause a burst of frames.
                next = (next + interval).max(Instant::now());
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
                // Without any delay, egui would draw two frames.
                ctx.request_repaint_after(Duration::from_nanos(1));
            }
        });
        Self { rate }
    }

    /// How many frames per second there are at most
    pub fn rate(&self) -> u32 {
        self.rate.load(Ordering::Relaxed)
    }

    pub fn update(&self, ctx: &Context) {
        let (focused, minimized) = ctx.input(|i| (i.focused, i.viewport().minimized == Some(true)));
        let rate = match (minimized, focused) {
            (true, _) => MINIMIZED,
            (false, true) => ACTIVE,
            (false, false) => INACTIVE,
        };
        self.rate.store(rate, Ordering::Relaxed);
    }
}
