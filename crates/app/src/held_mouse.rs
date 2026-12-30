//! Keeps the mouse in place while a number is dragged, so that it never reaches the edge of the
//! screen. It is moved back to the middle of the window whenever it gets too far away,
//! while egui is told about a mouse that just goes on.
//!
//! Also makes numbers stop at their limits. egui only shows them that way, and one would have to
//! drag back all the way that they went too far.

use eframe::egui::*;

/// When to try again if the mouse was not moved, in seconds
const RETRY: f64 = 0.2;

#[derive(Default)]
pub struct HeldMouse {
    held: Option<Held>,
    /// The number that is dragged, and whether it is at one of its limits
    number: Option<(Id, bool)>,
}

struct Held {
    /// Where it appears again
    start: Pos2,
    /// Where it really is
    last: Pos2,
    /// From there to where egui believes it to be
    offset: Vec2,
    /// Where it is kept, and how far it may get away from there
    center: Pos2,
    limit: f32,
    /// When it was last moved back, until it has arrived
    moved_back: Option<f64>,
}

impl Held {
    fn new(start: Pos2, last: Pos2, window: Rect) -> Self {
        Self {
            start,
            last,
            offset: Vec2::ZERO,
            center: window.center(),
            limit: window.size().min_elem() / 4.0,
            moved_back: None,
        }
    }

    /// Where the mouse would be if nobody had moved it back
    fn follow(&mut self, pos: Pos2) -> Pos2 {
        let step = pos - self.last;
        let closer = pos.distance(self.center) < self.last.distance(self.center);
        if self.moved_back.is_some() && closer && step.length() > self.limit / 2.0 {
            self.offset += self.last - self.center;
            self.moved_back = None;
        }
        self.last = pos;
        pos + self.offset
    }

    fn has_to_move_back(&mut self, time: f64) -> bool {
        let waits = self.moved_back.is_some_and(|t| time < t + RETRY);
        let far = !waits && self.last.distance(self.center) > self.limit;
        if far {
            self.moved_back = Some(time);
        }
        far
    }
}

impl HeldMouse {
    /// Has to see all input before egui does.
    pub fn update_input(&mut self, ctx: &Context, input: &mut RawInput) {
        let dragged = input.focused && self.number.is_some();
        if dragged && self.held.is_none() {
            let positions = ctx.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos()));
            if let (Some(start), Some(last)) = positions {
                self.held = Some(Held::new(start, last, ctx.screen_rect()));
            }
        }
        let Some(held) = &mut self.held else {
            return;
        };
        let mut released = !dragged;
        input.events.retain_mut(|event| match event {
            // These are from where it was kept.
            Event::PointerMoved(_) if released => false,
            Event::PointerMoved(pos) => {
                *pos = held.follow(*pos);
                true
            }
            Event::PointerButton { pos, pressed, .. } => {
                *pos += held.offset;
                released |= !*pressed;
                true
            }
            Event::PointerGone => false,
            _ => true,
        });
        if released {
            move_mouse(ctx, held.start);
            input.events.push(Event::PointerMoved(held.start));
            self.held = None;
        } else if held.has_to_move_back(ctx.input(|i| i.time)) {
            move_mouse(ctx, held.center);
        }
    }

    /// Has to come after everything with numbers.
    pub fn update(&mut self, ctx: &Context) {
        self.number = ctx.dragged_id().and_then(|id| {
            let old = self.number.filter(|n| n.0 == id);
            // `DragValue` remembers its exact value under its own id while it is dragged, nothing
            // else does.
            let exact = ctx.data(|d| d.get_temp::<f64>(id)).is_some();
            (exact || old.is_some()).then(|| (id, stop_at_limit(ctx, id, old.is_some_and(|n| n.1))))
        });
    }

    /// Where the mouse stays for the user while it is held
    pub fn place(&self) -> Option<Pos2> {
        self.held.as_ref().map(|h| h.start)
    }
}

/// Returns whether the number is at one of its limits.
fn stop_at_limit(ctx: &Context, id: Id, was_at_limit: bool) -> bool {
    let delta = ctx.input(|i| i.pointer.delta());
    let change = delta.x - delta.y;
    // `DragValue` shows with the cursor in which directions it can go.
    let outward = match ctx.output(|o| o.cursor_icon) {
        CursorIcon::ResizeEast => change < 0.0,
        CursorIcon::ResizeWest => change > 0.0,
        _ => return false,
    };
    if outward || !was_at_limit {
        // Without it, the next change starts at the number that is shown.
        ctx.data_mut(|d| d.remove::<f64>(id));
    }
    true
}

pub fn move_mouse(ctx: &Context, pos: Pos2) {
    // Scripts have a mouse of their own.
    if cfg!(not(feature = "script")) {
        ctx.send_viewport_cmd(ViewportCommand::CursorPosition(pos));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held() -> Held {
        let window = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0));
        Held::new(pos2(50.0, 100.0), pos2(60.0, 100.0), window)
    }

    #[test]
    fn moving_back_is_not_noticed() {
        let mut held = held();
        assert_eq!(held.follow(pos2(70.0, 100.0)), pos2(70.0, 100.0));
        assert!(held.has_to_move_back(0.0));
        assert!(!held.has_to_move_back(0.1));
        // Still on its way
        assert_eq!(held.follow(pos2(75.0, 100.0)), pos2(75.0, 100.0));
        assert_eq!(held.follow(pos2(600.0, 400.0)), pos2(75.0, 100.0));
        assert_eq!(held.follow(pos2(610.0, 395.0)), pos2(85.0, 95.0));
        assert!(!held.has_to_move_back(1.0));
    }

    #[test]
    fn goes_on_without_end() {
        let mut held = held();
        let mut real = pos2(60.0, 100.0);
        for i in 1..=1000 {
            real.x += 30.0;
            assert_eq!(held.follow(real).x, 60.0 + 30.0 * i as f32);
            if held.has_to_move_back(i as f64) {
                real = held.center;
                held.follow(real);
            }
            assert!(real.x < 1000.0);
        }
    }

    #[test]
    fn tries_again_when_it_was_not_moved() {
        let mut held = held();
        assert!(held.has_to_move_back(0.0));
        assert_eq!(held.follow(pos2(65.0, 100.0)), pos2(65.0, 100.0));
        assert!(held.has_to_move_back(0.3));
    }

    /// A window with a number and a mouse that can be moved back
    #[cfg(not(feature = "script"))]
    struct Window {
        ctx: Context,
        held: HeldMouse,
        value: f64,
        mouse: Pos2,
        time: f64,
        is_held: bool,
    }

    #[cfg(not(feature = "script"))]
    impl Window {
        fn new(value: f64) -> Self {
            let mut window = Self {
                ctx: Context::default(),
                held: HeldMouse::default(),
                value,
                mouse: pos2(20.0, 20.0),
                time: 0.0,
                is_held: false,
            };
            window.drag(0.0);
            window.drag(0.0);
            window
        }

        fn frame(&mut self, event: Event) {
            self.time += 0.01;
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0))),
                time: Some(self.time),
                events: vec![event],
                ..Default::default()
            };
            self.held.update_input(&self.ctx, &mut input);
            let output = self.ctx.run(input, |ctx| {
                let number = DragValue::new(&mut self.value).range(0.0..=10_000.0);
                CentralPanel::default().show(ctx, |ui| ui.add(number));
                self.held.update(ctx);
            });
            for command in &output.viewport_output[&ViewportId::ROOT].commands {
                if let ViewportCommand::CursorPosition(pos) = command {
                    self.mouse = *pos;
                }
            }
            self.is_held = self.held.place().is_some();
        }

        fn drag(&mut self, distance: f32) {
            self.mouse.x += distance;
            self.frame(Event::PointerMoved(self.mouse));
        }

        fn press(&mut self, pressed: bool) {
            self.frame(Event::PointerButton {
                pos: self.mouse,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
    }

    // These also show whether egui still behaves the way that this needs it to.

    #[cfg(not(feature = "script"))]
    #[test]
    fn numbers_can_be_dragged_on_and_on() {
        let mut window = Window::new(0.0);
        window.press(true);
        assert!(!window.is_held);
        for _ in 0..500 {
            window.drag(10.0);
            assert!(window.mouse.x < 1000.0);
        }
        window.drag(0.0);
        assert!(window.is_held);
        let value = window.value;
        assert!((value - 5000.0).abs() < 20.0, "{value}");
        window.press(false);
        assert_eq!((window.value, window.mouse), (value, pos2(20.0, 20.0)));
        window.drag(0.0);
        assert!(!window.is_held && window.value == value);
    }

    #[cfg(not(feature = "script"))]
    #[test]
    fn numbers_stop_at_their_limits() {
        for (start, limit, direction) in [(50.0, 0.0, -1.0), (9_950.0, 10_000.0, 1.0)] {
            let mut window = Window::new(start);
            window.press(true);
            for _ in 0..100 {
                window.drag(10.0 * direction);
            }
            assert_eq!(window.value, limit);
            assert!(window.is_held);
            // Back again, as slowly as possible
            for _ in 0..20 {
                window.drag(-direction);
            }
            let moved = (window.value - limit).abs();
            assert!((17.0..=21.0).contains(&moved), "{moved}");
            assert!(window.is_held);
        }
    }
}
