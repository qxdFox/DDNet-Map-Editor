//! Playing the map inside of the editor. The physics are in the crate `physics`; this gives them
//! the keyboard, the mouse and the time, and draws the tees.

use crate::app::{Editor, load_texture};
use crate::camera::Camera;
use crate::canvas::{Transform, checker_colors};
use crate::keybinds::Bind;
use crate::render::{Paint, Scene};
use crate::widgets::{Button, Cut, Look};
use eframe::egui::*;
use eframe::egui_wgpu::Callback;
use physics::{Core, Game, HookState, Input, Race, TICKS_PER_SECOND};
use session::net::{Cursor, Tool};
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(1000 / TICKS_PER_SECOND as u64);
/// After a longer pause the game does not catch up.
const MAX_TICKS: u32 = 10;
/// How long to wait at least before changes of others get into the running game
const RELOAD: Duration = Duration::from_millis(500);
/// The own player. There can be others later.
const ID: usize = 0;

/// DDNet's settings for the mouse. They are only read.
struct Mouse {
    /// In percent
    sensitivity: f32,
    max_distance: f32,
}

impl Mouse {
    fn new(config: &str) -> Self {
        let number = |name: &str, default: f32| {
            let values = config.lines().rev().filter_map(|l| {
                let (found, value) = l.trim().split_once(' ')?;
                (found == name).then(|| value.trim().parse().ok())?
            });
            values.into_iter().next().unwrap_or(default)
        };
        Self {
            sensitivity: number("inp_mousesens", 200.0),
            max_distance: number("cl_mouse_max_distance", 400.0),
        }
    }
}

pub struct Play {
    document: u64,
    game: Game,
    /// The revision of the map that is played, and when it may be loaded again
    revision: (u64, Instant),
    /// How it was in the tick before, to draw what is between two of them
    before: Option<Core>,
    /// When the next tick is due
    next: Instant,
    /// Where the player looks, seen from the tee
    aim: Vec2,
    mouse: Mouse,
    /// How the editor was before
    editor_camera: Camera,
    position: Vec2,
    grabbed: bool,
    /// Whether the menu of the Escape key is open. The game goes on behind it.
    menu: bool,
    /// Has the crosshair and the hook
    sprites: TextureHandle,
}

fn seed() -> [u64; 2] {
    use std::hash::{BuildHasher, RandomState};
    [0, 1].map(|i| RandomState::new().hash_one(i))
}

fn to_egui(v: physics::Vec2) -> Vec2 {
    vec2(v.x, v.y)
}

impl Play {
    /// Runs all ticks that are due.
    fn advance(&mut self, input: Input) {
        let now = Instant::now();
        if now > self.next + TICK * MAX_TICKS {
            self.next = now;
        }
        while self.next <= now {
            self.next += TICK;
            self.before = self.game.core(ID).cloned();
            self.game.set_input(ID, input);
            self.game.tick();
        }
    }

    /// How much of the time between the last two ticks is over
    fn progress(&self) -> f32 {
        let left = self.next.saturating_duration_since(Instant::now());
        1.0 - (left.as_secs_f32() / TICK.as_secs_f32()).min(1.0)
    }

    /// Where the tee and its hook are drawn
    fn positions(&self) -> Option<[Vec2; 2]> {
        let core = self.game.core(ID)?;
        let now = [core.position, core.hook_position].map(to_egui);
        let Some(before) = &self.before else {
            return Some(now);
        };
        let old = [before.position, before.hook_position].map(to_egui);
        let amount = self.progress();
        let between = |i: usize, limit: f32| match (now[i] - old[i]).length() <= limit {
            true => old[i] + (now[i] - old[i]) * amount,
            // Teleported
            false => now[i],
        };
        let speed = core.velocity.length().max(before.velocity.length());
        let flies = core.hook_state == HookState::Flying && before.hook_state == HookState::Flying;
        let holds = before.hook_state == HookState::Grabbed || flies;
        let hook = if holds { between(1, 200.0) } else { now[1] };
        Some([between(0, speed * 1.5 + 32.0), hook])
    }
}

impl Editor {
    pub fn toggle_play(&mut self) {
        if self.play.is_some() {
            return self.stop_playing();
        }
        let Some(mut game) = Game::new(self.doc.session.map(), seed()) else {
            return self.notify("The map has no game layer.".into());
        };
        if !game.has_spawn() {
            let [x, y] = self.doc.camera.position;
            game.add_spawn(physics::vec2(x.round(), y.round()));
        }
        game.join(ID);
        let config = crate::assets::ddnet_folder()
            .and_then(|f| std::fs::read_to_string(f.join("settings_ddnet.cfg")).ok());
        self.play = Some(Play {
            document: self.doc.id,
            game,
            revision: (self.doc.session.revision(), Instant::now()),
            before: None,
            next: Instant::now(),
            aim: vec2(100.0, 0.0),
            mouse: Mouse::new(&config.unwrap_or_default()),
            editor_camera: self.doc.camera.clone(),
            position: self.doc.camera.position.into(),
            grabbed: false,
            menu: false,
            sprites: load_texture(&self.ctx, "game"),
        });
        self.doc.camera = Camera::ingame(self.doc.camera.position);
    }

    pub fn stop_playing(&mut self) {
        if let Some(play) = self.play.take() {
            if self.doc.id == play.document {
                self.doc.camera = play.editor_camera;
            }
            self.ctx
                .send_viewport_cmd(ViewportCommand::CursorGrab(CursorGrab::None));
        }
    }

    /// Takes the place of the editor's own keys while playing.
    pub fn update_play(&mut self) {
        let ctx = self.ctx.clone();
        let other_map = |p: &Play| p.document != self.doc.id;
        if self.pressed(Bind::Play) || self.play.as_ref().is_some_and(other_map) {
            return self.stop_playing();
        }
        if self.pressed(Bind::Fullscreen) {
            self.toggle_fullscreen();
        }
        if self.pressed(Bind::DebugInfo) {
            self.toggle_debug_info();
        }
        let Some(play) = &mut self.play else { return };
        play.menu ^= ctx.input(|i| i.key_pressed(Key::Escape));
        let menu = play.menu;
        let wheel = crate::widgets::wheel(&ctx);
        let zoom = self.pressed(Bind::ZoomIn) as i32 - self.pressed(Bind::ZoomOut) as i32;
        // The same steps as in DDNet
        let steps = zoom as f32 + wheel;
        if steps != 0.0 && !menu {
            self.doc.camera.zoom_by(0.866025f32.powf(steps), [0.5; 2]);
        }

        let revision = self.doc.session.revision();
        let Some(play) = &mut self.play else { return };
        let start = Instant::now();
        if play.revision.0 != revision && play.revision.1 < start {
            play.game.change_map(self.doc.session.map());
            // Huge maps take longer, and would stutter all the time.
            let wait = RELOAD.max(start.elapsed() * 20);
            play.revision = (revision, start + wait);
        }

        // In the menu, the keys and the mouse do not control the tee.
        let focused = ctx.input(|i| i.focused) && !menu;
        // Windows lets go of the mouse when the window loses the focus.
        if focused != play.grabbed {
            let grab = match focused {
                true if cfg!(target_os = "macos") => CursorGrab::Locked,
                true => CursorGrab::Confined,
                false => CursorGrab::None,
            };
            if cfg!(not(feature = "script")) {
                ctx.send_viewport_cmd(ViewportCommand::CursorGrab(grab));
            }
            play.grabbed = focused;
        }
        ctx.input(|i| {
            for event in i.events.iter().filter(|_| focused) {
                match event {
                    // As the mouse reports it, not in points
                    Event::MouseMoved(delta) => {
                        play.aim += *delta * play.mouse.sensitivity / 100.0;
                    }
                    // Scripts only have a position.
                    Event::PointerMoved(at) if cfg!(feature = "script") => {
                        play.aim = *at - i.screen_rect().center();
                    }
                    _ => {}
                }
            }
        });
        let length = play.aim.length();
        if length > play.mouse.max_distance {
            play.aim *= play.mouse.max_distance / length;
        }

        if !menu && ctx.input(|i| i.key_pressed(Key::K)) {
            play.game.kill(ID);
        }
        let (left, right, jump, hook) = ctx.input(|i| {
            let down = |key| focused && i.key_down(key);
            let hook = focused && i.pointer.secondary_down();
            (down(Key::A), down(Key::D), down(Key::Space), hook)
        });
        play.advance(Input {
            direction: right as i32 - left as i32,
            target: [play.aim.x as i32, play.aim.y as i32],
            jump,
            hook,
        });
        if let Some([tee, _]) = play.positions() {
            play.position = tee;
        }
        self.doc.camera.position = play.position.into();
        ctx.request_repaint();
    }

    /// The map as the player sees it, in the whole window
    pub fn show_play(&mut self, ui: &mut Ui) {
        let window = ui.max_rect();
        let ctx = ui.ctx().clone();
        let aspect = window.width() / window.height();
        self.doc
            .camera
            .animate(ctx.input(|i| i.stable_dt.min(0.1)), aspect);
        let changes = self.doc.session.take_changes();
        let renderer = self.renderer.clone();
        let mut renderer = renderer.lock().unwrap();
        renderer.update(self.doc.session.map(), &changes);
        self.update_ingame(&mut renderer, &changes);
        renderer.begin_frame();
        let painter = ui.painter_at(window);
        let shared = self.renderer.clone();
        let show = |calls| {
            painter.add(Callback::new_paint_callback(
                window,
                Paint {
                    renderer: shared.clone(),
                    calls,
                },
            ));
        };
        show(renderer.draw_checker(
            window.size().into(),
            checker_colors(self.settings.dark_mode),
        ));
        let pixels = window.size() * ctx.pixels_per_point();
        show(renderer.draw_map(&Scene {
            map: self.doc.session.map(),
            view: &|group| self.doc.camera.view(group, aspect),
            visible: &|id| !self.doc.hidden.contains(&id),
            show_detail: self.doc.show_detail,
            show_ingame: self.settings.show_ingame,
            millis: self.doc.millis,
            window: pixels.into(),
        }));
        renderer.end_frame();
        drop(renderer);

        let Some(play) = &self.play else { return };
        let game_group = self.doc.session.map().game_group();
        let group = game_group.map(|g| g.props.clone()).unwrap_or_default();
        let t = Transform {
            view: self.doc.camera.view(&group, aspect),
            window,
        };
        if let (Some(core), Some([tee, hook])) = (play.game.core(ID), play.positions()) {
            play.draw_hook(&painter, &t, core, tee, hook);
            play.draw_tee(&painter, &t, core, tee);
        }
        // Like in DDNet, the crosshair keeps its size and distance when zooming.
        if !play.menu {
            let points = window.width() / crate::camera::screen_size(aspect)[0];
            let at = window.center() + play.aim * points;
            play.sprite(&painter, [0, 4, 2, 2], at, vec2(64.0, 64.0) * points, 0.0);
        }
        play.draw_time(&painter, window);
        if play.grabbed {
            ctx.set_cursor_icon(CursorIcon::None);
        }
        let position = play.position + play.aim;
        self.canvas.cursor = Some(Cursor {
            position: position.into(),
            target: position.into(),
            layer: self.doc.selected,
            tool: Tool::Away,
            view: self.doc.camera.shared(None),
        });
        if play.menu {
            self.play_menu(ui, window);
        }
    }

    /// The bar with buttons at the top that DDNet has as well
    fn play_menu(&mut self, ui: &mut Ui, mut window: Rect) {
        let bar = window.cut_top(38.0);
        let below = CornerRadius {
            sw: 8,
            se: 8,
            ..CornerRadius::ZERO
        };
        ui.painter()
            .rect_filled(bar, below, Color32::from_black_alpha(130));
        // Clicks next to the buttons do nothing.
        ui.interact(bar, ui.id().with("play menu"), Sense::click());
        let mut bar = bar.shrink(8.0);
        let button = |rect, text| {
            let button = Button::new(text, Look::Normal, "");
            button.show(ui, rect, text).clicked()
        };
        let resume = button(bar.cut_left(100.0), "Continue");
        bar.cut_left(5.0);
        let respawn = button(bar.cut_left(100.0), "Respawn");
        if button(bar.cut_right(100.0), "Back to editor") {
            return self.stop_playing();
        }
        let Some(play) = &mut self.play else { return };
        if respawn {
            play.game.kill(ID);
        }
        play.menu &= !(resume || respawn);
    }
}

impl Play {
    /// Draws a part of game.png, given in its 32 x 16 squares.
    fn sprite(&self, painter: &Painter, part: [u8; 4], at: Pos2, size: Vec2, angle: f32) {
        let [x, y, w, h] = part.map(f32::from);
        let uv = Rect::from_min_max(
            pos2(x / 32.0, y / 16.0),
            pos2((x + w) / 32.0, (y + h) / 16.0),
        );
        let mut mesh = Mesh::with_texture(self.sprites.id());
        mesh.add_rect_with_uv(Rect::from_center_size(at, size), uv, Color32::WHITE);
        mesh.rotate(emath::Rot2::from_angle(angle), at);
        painter.add(mesh);
    }

    fn draw_hook(&self, painter: &Painter, t: &Transform, core: &Core, tee: Vec2, hook: Vec2) {
        if !matches!(core.hook_state, HookState::Flying | HookState::Grabbed) {
            return;
        }
        let way = tee - hook;
        let size = vec2(24.0, 16.0) / t.scale();
        let angle = way.angle() + std::f32::consts::PI;
        let at = |distance: f32| t.screen((hook + way.normalized() * distance).into());
        self.sprite(painter, [3, 0, 2, 1], at(0.0), size, angle);
        let links = (way.length() / 24.0).ceil() as i32;
        for i in 1..links {
            self.sprite(painter, [2, 0, 1, 1], at(i as f32 * 24.0), size, angle);
        }
    }

    fn draw_tee(&self, painter: &Painter, t: &Transform, core: &Core, tee: Vec2) {
        let info = self.game.tee(ID);
        let frozen = info.is_some_and(|t| t.freeze_ticks > 0 || t.deep_frozen);
        let (body, mut feet) = match frozen {
            true => (
                Color32::from_rgb(120, 160, 215),
                Color32::from_rgb(90, 125, 180),
            ),
            false => (
                Color32::from_rgb(200, 145, 90),
                Color32::from_rgb(230, 175, 60),
            ),
        };
        // Dark feet mean that there is no jump left.
        if core.jumped & 2 != 0 {
            feet = feet.gamma_multiply(0.45).to_opaque();
        }
        let scale = 1.0 / t.scale();
        let at = |x: f32, y: f32| t.screen((tee + vec2(x, y)).into());
        let outline = Stroke::new(2.5 * scale, Color32::BLACK);
        // One step every 100 units, as in DDNet
        let grounded = self
            .game
            .collision
            .is_on_ground(core.position, physics::SIZE);
        let step = match grounded && core.velocity.x.abs() > 0.5 {
            true => tee.x / 100.0 * std::f32::consts::TAU,
            false => 0.0,
        };
        let foot = |side: f32| {
            let phase = step
                + if side > 0.0 {
                    std::f32::consts::PI
                } else {
                    0.0
                };
            let (x, y) = match step == 0.0 {
                true => (side * 9.0, if grounded { 0.0 } else { -2.0 }),
                false => (phase.cos() * 10.0, phase.sin().min(0.0) * 6.0),
            };
            let shape = epaint::EllipseShape {
                center: at(x, 11.0 + y),
                radius: vec2(11.0, 6.0) * scale,
                fill: feet,
                stroke: outline,
            };
            painter.add(shape);
        };
        foot(-1.0);
        painter.circle(at(0.0, -4.0), 20.0 * scale, body, outline);
        foot(1.0);
        let look = self.aim.normalized();
        for side in [-1.0, 1.0] {
            let x = look.x * 8.0 + side * (4.5 - look.x.abs());
            painter.add(epaint::EllipseShape::filled(
                at(x, look.y * 6.0 - 6.0),
                vec2(3.0, 5.5) * scale,
                Color32::from_rgb(25, 25, 30),
            ));
        }
    }

    /// The time of the race, and how long the tee stays frozen
    fn draw_time(&self, painter: &Painter, window: Rect) {
        let ticks = match self.game.tee(ID).map(|t| t.race) {
            Some(Race::Started { tick }) => self.game.tick - tick,
            Some(Race::Finished { ticks }) => ticks,
            _ => return,
        };
        let hundredths = ticks * 100 / TICKS_PER_SECOND;
        let (minutes, rest) = (hundredths / 6000, hundredths % 6000);
        painter.text(
            window.center_top() + vec2(0.0, if self.menu { 42.0 } else { 4.0 }),
            Align2::CENTER_TOP,
            format!("{minutes:02}:{:02}.{:02}", rest / 100, rest % 100),
            FontId::proportional(16.0),
            Color32::WHITE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mouse_is_set_as_in_ddnet() {
        let mouse = Mouse::new("inp_mousesens 100\r\ncl_mouse_max_distance x\ninp_mousesens 150\n");
        assert_eq!((mouse.sensitivity, mouse.max_distance), (150.0, 400.0));
    }
}
