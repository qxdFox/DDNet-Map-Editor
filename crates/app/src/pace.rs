//! Draws all the time, like DDNet does, and not only when something changes.
//!
//! Monitors with a variable refresh rate (G-Sync, FreeSync) follow the frames of the window. With
//! irregular frames they change their speed all the time, which shows as flicker and makes the
//! whole desktop stutter. Vsync is off, as waiting for it would block Windows while it moves the
//! window.

use eframe::UserEvent;
use eframe::egui::{Context, ViewportId};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use winit::event_loop::EventLoopProxy;

/// Frames per second. Above the refresh rate of nearly all monitors, so they stay at their maximum.
const ACTIVE: u32 = 480;
/// The same as DDNet's default for `cl_refresh_rate_inactive`
const INACTIVE: u32 = 120;
const MINIMIZED: u32 = 10;

static RATE: AtomicU32 = AtomicU32::new(ACTIVE);
/// The way to the thread of the window
static WINDOW: OnceLock<EventLoopProxy<UserEvent>> = OnceLock::new();
static CONTEXT: OnceLock<Context> = OnceLock::new();
/// Whether the window still has to notice that a frame was asked for
static ASKED: AtomicBool = AtomicBool::new(false);

pub fn set_window(window: EventLoopProxy<UserEvent>) {
    WINDOW.set(window).ok();
}

/// egui itself would not ask again for a frame that `Limit` has left out.
fn ask(when: Instant) {
    if let (Some(window), Some(ctx)) = (WINDOW.get(), CONTEXT.get()) {
        let request = UserEvent::RequestRepaint {
            viewport_id: ViewportId::ROOT,
            when,
            cumulative_pass_nr: ctx.cumulative_pass_nr(),
        };
        window.send_event(request).ok();
    }
}

/// The window has noticed it.
pub fn noticed() {
    ASKED.store(false, Ordering::Relaxed);
}

pub struct Pace;

impl Pace {
    /// Starts a thread that asks for frames. Unlike timers of the window's own event loop, it also
    /// works while the window is being moved.
    pub fn start(ctx: Context) -> Self {
        CONTEXT.set(ctx).ok();
        std::thread::spawn(|| {
            let mut next = Instant::now();
            loop {
                let interval = Duration::from_secs(1) / RATE.load(Ordering::Relaxed);
                // Being late once must not cause a burst of frames.
                next = (next + interval).max(Instant::now());
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
                if !ASKED.swap(true, Ordering::Relaxed) {
                    ask(Instant::now());
                }
            }
        });
        Self
    }

    /// How many frames per second there are at most
    pub fn rate(&self) -> u32 {
        RATE.load(Ordering::Relaxed)
    }

    pub fn update(&self, ctx: &Context) {
        let (focused, minimized) = ctx.input(|i| (i.focused, i.viewport().minimized == Some(true)));
        let rate = match (minimized, focused) {
            (true, _) => MINIMIZED,
            (false, true) => ACTIVE,
            (false, false) => INACTIVE,
        };
        RATE.store(rate, Ordering::Relaxed);
    }
}

/// Leaves out frames that come too early. Each movement of the mouse asks for one as well, and too
/// many would keep the graphics card busy all the time.
#[derive(Default)]
pub struct Limit {
    /// When the next frame may come
    due: Option<Instant>,
}

impl Limit {
    /// Whether to draw now. Otherwise, it asks for a frame at the right time.
    pub fn allows(&mut self, now: Instant) -> bool {
        // Timers can be early by that much.
        const TOLERANCE: Duration = Duration::from_micros(100);
        let due = self.due.unwrap_or(now);
        if now + TOLERANCE < due {
            ask(due);
            return false;
        }
        let interval = Duration::from_secs(1) / RATE.load(Ordering::Relaxed);
        // Small delays are made up for, so that the rate stays the same.
        self.due = Some(due.max(now.checked_sub(interval / 2).unwrap_or(now)) + interval);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mice_do_not_cause_more_frames() {
        let (mut limit, start) = (Limit::default(), Instant::now());
        // A mouse that reports 8000 times in each second
        let times = (0..8000).map(|i| start + Duration::from_micros(i * 125));
        let frames = times.filter(|now| limit.allows(*now)).count();
        assert!((470..=481).contains(&frames), "{frames}");
        // After a break it goes on right away, without a burst.
        let later = start + Duration::from_secs(5);
        assert!(limit.allows(later));
        assert!(!limit.allows(later + Duration::from_micros(500)));
    }
}
