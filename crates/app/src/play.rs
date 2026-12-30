//! Playing the map inside of the editor. The physics are in the crate `physics`; this gives them
//! the keyboard, the mouse and the time, and draws the tees.

use crate::app::Editor;
use crate::camera::Camera;
use crate::canvas::Transform;
use crate::keybinds::Bind;
use crate::render::{Paint, Scene, is_physics};
use crate::tee::{self, Eyes, Pictures};
use crate::widgets::{Button, Corners, Cut, Look};
use eframe::egui::*;
use eframe::egui_wgpu::Callback;
use physics::{Core, Game, Input, Race, TICKS_PER_SECOND};
use session::net::{Cursor, Tool};
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(1000 / TICKS_PER_SECOND as u64);
/// After a longer pause the game does not catch up.
const MAX_TICKS: u32 = 10;
/// How long to wait at least before changes of others get into the running game
const RELOAD: Duration = Duration::from_millis(500);
/// The own player. There can be others later.
const ID: usize = 0;

/// DDNet's settings for the mouse and the background. They are only read.
struct Client {
    /// In percent
    sensitivity: f32,
    max_distance: f32,
    /// Behind the design and behind the entities
    backgrounds: [Color32; 2],
}

/// DDNet stores colors as hue, saturation and lightness, with a byte for each.
fn color(packed: u32) -> Color32 {
    let [_, h, s, l] = packed.to_be_bytes().map(|b| b as f32 / 255.0);
    let strength = s * l.min(1.0 - l);
    let [r, g, b] = [0.0, 8.0, 4.0].map(|n| {
        let k = (n + h * 12.0) % 12.0;
        let value = l - strength * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
        (value * 255.0).round() as u8
    });
    Color32::from_rgb(r, g, b)
}

impl Client {
    fn new(config: &str) -> Self {
        fn number<T: std::str::FromStr>(config: &str, name: &str, default: T) -> T {
            let values = config.lines().rev().filter_map(|l| {
                let (found, value) = l.trim().split_once(' ')?;
                (found == name).then(|| value.trim().parse().ok())?
            });
            values.into_iter().next().unwrap_or(default)
        }
        let background = |name| color(number(config, name, 128));
        Self {
            sensitivity: number(config, "inp_mousesens", 200.0),
            max_distance: number(config, "cl_mouse_max_distance", 400.0),
            backgrounds: ["cl_background_color", "cl_background_entities_color"].map(background),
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
    client: Client,
    /// How the editor was before
    editor_camera: Camera,
    position: Vec2,
    grabbed: bool,
    /// Whether the menu of the Escape key is open. The game goes on behind it.
    menu: bool,
    pictures: Pictures,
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
        Some([between(0, speed * 1.5 + 32.0), between(1, 200.0)])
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
            client: Client::new(&config.unwrap_or_default()),
            editor_camera: self.doc.camera.clone(),
            position: self.doc.camera.position.into(),
            grabbed: false,
            menu: false,
            pictures: Pictures::new(&self.ctx),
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
        if self.pressed(Bind::Entities) {
            self.toggle_entities();
        }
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
                        play.aim += *delta * play.client.sensitivity / 100.0;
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
        if length > play.client.max_distance {
            play.aim *= play.client.max_distance / length;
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

    fn toggle_entities(&mut self) {
        self.settings.entities = if self.settings.entities == 0 { 100 } else { 0 };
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
        let entities = self.settings.entities;
        let background = self.play.as_ref().map(|p| p.client.backgrounds);
        let background = background.unwrap_or_default()[(entities > 0) as usize];
        let map = self.doc.session.map();
        let game_group = map.game_group();
        // The physics layers depend on the entities here, not on what the editor shows.
        let visible = |id| {
            let hidden = |id| self.doc.hidden.contains(&id);
            match game_group {
                Some(group) if group.id == id => true,
                Some(group) => match group.layers.iter().find(|l| l.id == id) {
                    Some(layer) => is_physics(layer) || !hidden(id) && !hidden(group.id),
                    None => !hidden(id),
                },
                None => !hidden(id),
            }
        };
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
        show(renderer.draw_checker(window.size().into(), [background; 2]));
        let pixels = window.size() * ctx.pixels_per_point();
        let scene = Scene {
            map,
            view: &|group| self.doc.camera.view(group, aspect),
            visible: &visible,
            show_detail: self.doc.show_detail,
            show_ingame: true,
            millis: self.doc.millis,
            window: pixels.into(),
        };
        let opacity = [100 - entities, entities].map(|v| v as f32 / 100.0);
        let [behind, in_front] = renderer.draw_game(&scene, opacity);
        show(behind);
        renderer.end_frame();
        drop(renderer);

        let Some(play) = &self.play else { return };
        let group = game_group.map(|g| g.props.clone()).unwrap_or_default();
        let t = Transform {
            view: self.doc.camera.view(&group, aspect),
            window,
        };
        if let (Some(core), Some([tee, hook])) = (play.game.core(ID), play.positions()) {
            let look = play.look(core, tee);
            play.pictures.draw_hook(&painter, &t, core, &look, hook);
            play.pictures.draw_tee(&painter, &t, core, &look);
        }
        show(in_front);
        // Like in DDNet, the crosshair keeps its size and distance when zooming.
        if !play.menu {
            let points = window.width() / crate::camera::screen_size(aspect)[0];
            let at = window.center() + play.aim * points;
            let size = Vec2::splat(64.0) * points;
            play.pictures
                .game_sprite(&painter, [0, 4, 2, 2], at, size, 0.0);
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
        let button = |ui: &Ui, rect, text| {
            let button = Button::new(text, Look::Normal, "");
            button.show(ui, rect, text).clicked()
        };
        let resume = button(ui, bar.cut_left(100.0), "Continue");
        bar.cut_left(5.0);
        let respawn = button(ui, bar.cut_left(100.0), "Respawn");
        bar.cut_left(15.0);
        let look = Look::selected(self.settings.entities > 0);
        let switch = Button::new("Entities", look, "").corners(Corners::Left);
        if switch.show(ui, bar.cut_left(60.0), "entities").clicked() {
            self.toggle_entities();
        }
        let value = DragValue::new(&mut self.settings.entities)
            .range(0..=100)
            .suffix("%");
        ui.put(bar.cut_left(45.0), value);
        bar.cut_left(5.0);
        let slider = Slider::new(&mut self.settings.entities, 0..=100).show_value(false);
        ui.spacing_mut().slider_width = 140.0;
        ui.put(bar.cut_left(140.0), slider);
        if button(ui, bar.cut_right(100.0), "Back to editor") {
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
    /// How the own tee looks right now
    fn look(&self, core: &Core, position: Vec2) -> tee::Look {
        let info = self.game.tee(ID);
        let has = |what: fn(&physics::Tee) -> bool| info.is_some_and(what);
        // DDNet's server decides about the eyes. Without attacks, the last action is the start.
        let eyes = if has(|t| t.deep_frozen || t.live_frozen) {
            Eyes::Pain
        } else if has(|t| t.freeze_ticks > 0) || self.game.tick % 250 > 245 {
            Eyes::Blink
        } else {
            Eyes::Normal
        };
        let before = self.before.as_ref().map_or(core.velocity, |b| b.velocity);
        // Whole numbers are sent to the server.
        let aim = vec2(self.aim.x.trunc(), self.aim.y.trunc());
        let below = physics::vec2(core.position.x, core.position.y + 16.0);
        tee::Look {
            position,
            speed: before.mix(core.velocity, self.progress()).x,
            direction: match aim == Vec2::ZERO {
                true => vec2(1.0, 0.0),
                false => aim.normalized(),
            },
            frozen: has(|t| t.freeze_ticks > 0 || t.deep_frozen),
            eyes,
            in_air: !self.game.collision.is_solid(below),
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
        let mouse =
            Client::new("inp_mousesens 100\r\ncl_mouse_max_distance x\ninp_mousesens 150\n");
        assert_eq!((mouse.sensitivity, mouse.max_distance), (150.0, 400.0));
    }

    #[test]
    fn colors_are_read_as_in_ddnet() {
        assert_eq!(color(128), Color32::from_gray(128));
        assert_eq!(color(0x00ff80), Color32::from_rgb(255, 1, 1));
        assert_eq!(color(0x55ff80), Color32::from_rgb(1, 255, 1));
        assert_eq!(color(0xaaff80), Color32::from_rgb(1, 1, 255));
    }
}
