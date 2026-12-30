//! Keys and the mouse as DDNet knows them. egui does not tell apart both shift keys or the numbers
//! of the keypad, so this listens to the window before egui does.

use eframe::UserEvent;
use eframe::egui::{Vec2, vec2};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{
    DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, StartCause, WindowEvent,
};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::WindowId;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Raw {
    /// A key or button by its name in DDNet. Holding a key repeats that it went down.
    Key(&'static str, bool),
    /// How far the mouse went, as it reports it
    Mouse(Vec2),
    /// Where the mouse is from the middle of the window. Only scripts have that.
    #[cfg(feature = "script")]
    Position(Vec2),
    /// The window is not in front anymore.
    Away,
}

/// What happened since the last frame, in order
pub type Queue = Arc<Mutex<Vec<Raw>>>;

/// Passes everything on to the real application.
pub struct Listener<'a> {
    pub inner: eframe::EframeWinitApplication<'a>,
    pub queue: Queue,
    pub limit: crate::pace::Limit,
}

impl Listener<'_> {
    fn add(&self, raw: Raw) {
        self.queue.lock().unwrap().push(raw);
    }

    fn click(&self, name: &'static str, times: f32) {
        for _ in 0..(times.abs().round() as u32).min(50) {
            self.add(Raw::Key(name, true));
            self.add(Raw::Key(name, false));
        }
    }
}

impl ApplicationHandler<UserEvent> for Listener<'_> {
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        match &event {
            WindowEvent::KeyboardInput {
                event: key,
                is_synthetic,
                ..
            } => {
                let down = key.state == ElementState::Pressed;
                // Keys that were held before the window came to the front do not count.
                if let Some(name) = key_name(key.physical_key).filter(|_| !(down && *is_synthetic))
                {
                    self.add(Raw::Key(name, down));
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let name = match button {
                    MouseButton::Left => Some("mouse1"),
                    MouseButton::Right => Some("mouse2"),
                    MouseButton::Middle => Some("mouse3"),
                    MouseButton::Back => Some("mouse4"),
                    MouseButton::Forward => Some("mouse5"),
                    MouseButton::Other(_) => None,
                };
                if let Some(name) = name {
                    self.add(Raw::Key(name, *state == ElementState::Pressed));
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let steps = match delta {
                    MouseScrollDelta::LineDelta(x, y) => vec2(*x, *y),
                    MouseScrollDelta::PixelDelta(at) => vec2(at.x as f32, at.y as f32) / 50.0,
                };
                let up = steps.y > 0.0;
                self.click(if up { "mousewheelup" } else { "mousewheeldown" }, steps.y);
                let left = steps.x > 0.0;
                let name = if left {
                    "mousewheelleft"
                } else {
                    "mousewheelright"
                };
                self.click(name, steps.x);
            }
            WindowEvent::Focused(false) => self.add(Raw::Away),
            WindowEvent::RedrawRequested if !self.limit.allows(Instant::now()) => return,
            _ => {}
        }
        self.inner.window_event(event_loop, id, event);
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (x, y) } = event {
            self.add(Raw::Mouse(vec2(x as f32, y as f32)));
        }
        self.inner.device_event(event_loop, id, event);
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.inner.resumed(event_loop);
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.inner.suspended(event_loop);
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        self.inner.new_events(event_loop, cause);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        crate::pace::noticed();
        self.inner.user_event(event_loop, event);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.inner.about_to_wait(event_loop);
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.inner.exiting(event_loop);
    }

    fn memory_warning(&mut self, event_loop: &ActiveEventLoop) {
        self.inner.memory_warning(event_loop);
    }
}

fn key_name(key: PhysicalKey) -> Option<&'static str> {
    let PhysicalKey::Code(code) = key else {
        return None;
    };
    Some(match code {
        KeyCode::KeyA => "a",
        KeyCode::KeyB => "b",
        KeyCode::KeyC => "c",
        KeyCode::KeyD => "d",
        KeyCode::KeyE => "e",
        KeyCode::KeyF => "f",
        KeyCode::KeyG => "g",
        KeyCode::KeyH => "h",
        KeyCode::KeyI => "i",
        KeyCode::KeyJ => "j",
        KeyCode::KeyK => "k",
        KeyCode::KeyL => "l",
        KeyCode::KeyM => "m",
        KeyCode::KeyN => "n",
        KeyCode::KeyO => "o",
        KeyCode::KeyP => "p",
        KeyCode::KeyQ => "q",
        KeyCode::KeyR => "r",
        KeyCode::KeyS => "s",
        KeyCode::KeyT => "t",
        KeyCode::KeyU => "u",
        KeyCode::KeyV => "v",
        KeyCode::KeyW => "w",
        KeyCode::KeyX => "x",
        KeyCode::KeyY => "y",
        KeyCode::KeyZ => "z",
        KeyCode::Digit0 => "0",
        KeyCode::Digit1 => "1",
        KeyCode::Digit2 => "2",
        KeyCode::Digit3 => "3",
        KeyCode::Digit4 => "4",
        KeyCode::Digit5 => "5",
        KeyCode::Digit6 => "6",
        KeyCode::Digit7 => "7",
        KeyCode::Digit8 => "8",
        KeyCode::Digit9 => "9",
        KeyCode::Enter => "return",
        KeyCode::Escape => "escape",
        KeyCode::Backspace => "backspace",
        KeyCode::Tab => "tab",
        KeyCode::Space => "space",
        KeyCode::Minus => "minus",
        KeyCode::Equal => "equals",
        KeyCode::BracketLeft => "leftbracket",
        KeyCode::BracketRight => "rightbracket",
        KeyCode::Backslash => "backslash",
        KeyCode::Semicolon => "semicolon",
        KeyCode::Quote => "apostrophe",
        KeyCode::Backquote => "grave",
        KeyCode::Comma => "comma",
        KeyCode::Period => "period",
        KeyCode::Slash => "slash",
        KeyCode::CapsLock => "capslock",
        KeyCode::F1 => "f1",
        KeyCode::F2 => "f2",
        KeyCode::F3 => "f3",
        KeyCode::F4 => "f4",
        KeyCode::F5 => "f5",
        KeyCode::F6 => "f6",
        KeyCode::F7 => "f7",
        KeyCode::F8 => "f8",
        KeyCode::F9 => "f9",
        KeyCode::F10 => "f10",
        KeyCode::F11 => "f11",
        KeyCode::F12 => "f12",
        KeyCode::F13 => "f13",
        KeyCode::F14 => "f14",
        KeyCode::F15 => "f15",
        KeyCode::F16 => "f16",
        KeyCode::F17 => "f17",
        KeyCode::F18 => "f18",
        KeyCode::F19 => "f19",
        KeyCode::F20 => "f20",
        KeyCode::F21 => "f21",
        KeyCode::F22 => "f22",
        KeyCode::F23 => "f23",
        KeyCode::F24 => "f24",
        KeyCode::PrintScreen => "printscreen",
        KeyCode::ScrollLock => "scrolllock",
        KeyCode::Pause => "pause",
        KeyCode::Insert => "insert",
        KeyCode::Home => "home",
        KeyCode::PageUp => "pageup",
        KeyCode::Delete => "delete",
        KeyCode::End => "end",
        KeyCode::PageDown => "pagedown",
        KeyCode::ArrowRight => "right",
        KeyCode::ArrowLeft => "left",
        KeyCode::ArrowDown => "down",
        KeyCode::ArrowUp => "up",
        KeyCode::NumLock => "numlockclear",
        KeyCode::NumpadDivide => "kp_divide",
        KeyCode::NumpadMultiply => "kp_multiply",
        KeyCode::NumpadSubtract => "kp_minus",
        KeyCode::NumpadAdd => "kp_plus",
        KeyCode::NumpadEnter => "kp_enter",
        KeyCode::NumpadEqual => "kp_equals",
        KeyCode::NumpadDecimal => "kp_period",
        KeyCode::Numpad0 => "kp_0",
        KeyCode::Numpad1 => "kp_1",
        KeyCode::Numpad2 => "kp_2",
        KeyCode::Numpad3 => "kp_3",
        KeyCode::Numpad4 => "kp_4",
        KeyCode::Numpad5 => "kp_5",
        KeyCode::Numpad6 => "kp_6",
        KeyCode::Numpad7 => "kp_7",
        KeyCode::Numpad8 => "kp_8",
        KeyCode::Numpad9 => "kp_9",
        KeyCode::IntlBackslash => "nonusbackslash",
        KeyCode::ContextMenu => "application",
        KeyCode::ControlLeft => "lctrl",
        KeyCode::ControlRight => "rctrl",
        KeyCode::ShiftLeft => "lshift",
        KeyCode::ShiftRight => "rshift",
        KeyCode::AltLeft => "lalt",
        KeyCode::AltRight => "ralt",
        KeyCode::SuperLeft => "lgui",
        KeyCode::SuperRight => "rgui",
        _ => return None,
    })
}

/// The same from the events that a script makes up for egui
#[cfg(feature = "script")]
pub fn from_script(input: &eframe::egui::RawInput) -> Vec<Raw> {
    use eframe::egui::{Event, Key, PointerButton};
    let mut keys = vec![];
    let middle = input.screen_rect.map_or(Default::default(), |r| r.center());
    for event in &input.events {
        match event {
            Event::Key { key, pressed, .. } => {
                let name = match key {
                    Key::Enter => "return".to_owned(),
                    key => key.name().to_ascii_lowercase(),
                };
                let known = client::KEYS.iter().find(|k| **k == name);
                keys.extend(known.map(|k| Raw::Key(k, *pressed)));
            }
            Event::PointerButton {
                button, pressed, ..
            } => {
                let name = match button {
                    PointerButton::Primary => "mouse1",
                    PointerButton::Secondary => "mouse2",
                    _ => "mouse3",
                };
                keys.push(Raw::Key(name, *pressed));
            }
            Event::MouseWheel { delta, .. } => {
                let up = delta.y > 0.0;
                let name = if up { "mousewheelup" } else { "mousewheeldown" };
                keys.extend([true, false].map(|down| Raw::Key(name, down)));
            }
            Event::PointerMoved(at) => keys.push(Raw::Position(*at - middle)),
            _ => {}
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_keys_have_a_name_of_ddnet() {
        let codes = [
            KeyCode::KeyA,
            KeyCode::Digit0,
            KeyCode::NumpadAdd,
            KeyCode::ShiftRight,
            KeyCode::Enter,
            KeyCode::ArrowUp,
        ];
        let names = codes.map(|c| key_name(PhysicalKey::Code(c)).unwrap());
        assert_eq!(names, ["a", "0", "kp_plus", "rshift", "return", "up"]);
        for name in names {
            assert!(client::KEYS.contains(&name), "{name}");
        }
    }
}
