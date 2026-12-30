//! Playing the map inside of the editor. The physics are in the crate `physics`; this gives them
//! the keyboard, the mouse and the time, and draws the tees.

use crate::app::Editor;
use crate::camera::Camera;
use crate::canvas::Transform;
use crate::effects::{Effects, Order};
use crate::items::{self, Colors};
use crate::keybinds::Bind;
use crate::render::{Paint, Scene, is_physics};
use crate::tee::{self, Eyes, Pictures};
use crate::widgets::{Button, Corners, Cut, Look};
use eframe::egui::*;
use eframe::egui_wgpu::Callback;
use physics::{Core, Game, Input, Race, TICKS_PER_SECOND, Weapon};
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
    lasers: Colors,
}

/// DDNet stores colors as hue, saturation and lightness, with a byte for each.
pub fn color(packed: u32) -> Color32 {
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
            lasers: Colors::new(|name, default| number(config, name, default)),
        }
    }
}

pub struct Play {
    document: u64,
    game: Game,
    /// The revision of the map that is played, and when it may be loaded again
    revision: (u64, Instant),
    /// How it was in the tick before, to draw what is between two of them
    before: Vec<Option<Core>>,
    input: Input,
    effects: Effects,
    /// When the effects were moved for the last time
    drawn: Instant,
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
    fn advance(&mut self) {
        let now = Instant::now();
        if now > self.next + TICK * MAX_TICKS {
            self.next = now;
        }
        while self.next <= now {
            self.next += TICK;
            self.before.clone_from(&self.game.world.cores);
            self.game.set_input(ID, self.input);
            self.game.tick();
            for event in &self.game.events {
                self.effects.happen(*event, &self.game.collision);
            }
        }
    }

    /// How much of the time between the last two ticks is over
    fn progress(&self) -> f32 {
        let left = self.next.saturating_duration_since(Instant::now());
        1.0 - (left.as_secs_f32() / TICK.as_secs_f32()).min(1.0)
    }

    fn before(&self, id: usize) -> Option<&Core> {
        self.before.get(id)?.as_ref()
    }

    /// What is between the last two ticks, if it did not go further than a limit
    fn between(&self, old: Vec2, new: Vec2, limit: f32) -> Vec2 {
        match (new - old).length() <= limit {
            true => old + (new - old) * self.progress(),
            // Teleported
            false => new,
        }
    }

    /// Where a tee is drawn
    fn position(&self, id: usize) -> Option<Vec2> {
        let core = self.game.core(id)?;
        let now = to_egui(core.position);
        let Some(before) = self.before(id) else {
            return Some(now);
        };
        let speed = core.velocity.length().max(before.velocity.length());
        let limit = speed * 1.5 + 32.0;
        Some(self.between(to_egui(before.position), now, limit))
    }

    /// Where its hook is drawn
    fn hook(&self, id: usize) -> Option<Vec2> {
        let core = self.game.core(id)?;
        if let Some(hooked) = core.hooked_player {
            return self.position(hooked);
        }
        let now = to_egui(core.hook_position);
        Some(match self.before(id) {
            Some(before) => self.between(to_egui(before.hook_position), now, 200.0),
            None => now,
        })
    }

    /// All tees, with the own one last, as it is in front of the others
    fn tees(&self) -> Vec<usize> {
        let count = self.game.world.cores.len();
        let mut ids: Vec<_> = (0..count)
            .filter(|id| self.game.core(*id).is_some())
            .collect();
        ids.sort_by_key(|id| *id == ID);
        ids
    }

    /// Everything of the game that is between the background and the foreground of the map
    fn draw(&self, painter: &Painter, t: &Transform) {
        self.effects.draw(painter, t, &self.pictures, Order::Trails);
        let canvas = items::Canvas {
            painter,
            t,
            pictures: &self.pictures,
            game: &self.game,
            progress: self.progress(),
            team: self.game.team(ID),
            colors: &self.client.lasers,
        };
        canvas.draw_items();
        let tees = self.tees();
        let look = |id| Some((self.game.core(id)?, self.look(id)?));
        for id in &tees {
            if let (Some((core, look)), Some(hook)) = (look(*id), self.hook(*id)) {
                self.pictures.draw_hook(painter, t, core, &look, hook);
            }
        }
        for (core, look) in tees.iter().filter_map(|id| look(*id)) {
            self.pictures.draw_tee(painter, t, core, &look);
        }
    }

    /// Counts presses and releases of a button, so that none is lost between two ticks.
    fn press(counter: &mut u8, down: bool) {
        if (*counter & 1 != 0) != down {
            *counter = (*counter + 1) & 63;
        }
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
            before: vec![],
            input: Input::default(),
            effects: Effects::new(),
            drawn: Instant::now(),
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
        let zoom = self.pressed(Bind::ZoomIn) as i32 - self.pressed(Bind::ZoomOut) as i32;
        // The same steps as in DDNet
        if zoom != 0 && !menu {
            self.doc.camera.zoom_by(0.866025f32.powi(zoom), [0.5; 2]);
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
        let wheel = crate::widgets::wheel(&ctx);
        ctx.input(|i| {
            let down = |key| focused && i.key_down(key);
            let input = &mut play.input;
            input.direction = down(Key::D) as i32 - down(Key::A) as i32;
            input.jump = down(Key::Space);
            input.hook = focused && i.pointer.secondary_down();
            input.target = [play.aim.x as i32, play.aim.y as i32];
            Play::press(&mut input.fire, focused && i.pointer.primary_down());
            let weapons = [
                (Key::Num1, Weapon::Hammer),
                (Key::Num2, Weapon::Gun),
                (Key::Num3, Weapon::Shotgun),
                (Key::Num4, Weapon::Grenade),
                (Key::Num5, Weapon::Laser),
            ];
            let wanted = weapons.into_iter().find(|(key, _)| down(*key));
            input.wanted_weapon = wanted.map_or(0, |(_, weapon)| weapon as u8 + 1);
            let steps = if focused { wheel.round() as i32 } else { 0 };
            for _ in 0..steps.unsigned_abs() {
                let counter = match steps > 0 {
                    true => &mut input.previous_weapon,
                    false => &mut input.next_weapon,
                };
                *counter = (*counter + 2) & 63;
            }
        });
        play.advance();
        if let Some(tee) = play.position(ID) {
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
            // The game draws them itself.
            show_ingame: false,
            millis: self.doc.millis,
            window: pixels.into(),
        };
        let opacity = [100 - entities, entities].map(|v| v as f32 / 100.0);
        let [behind, in_front] = renderer.draw_game(&scene, opacity);
        show(behind);
        renderer.end_frame();
        drop(renderer);

        let Some(play) = &mut self.play else { return };
        let seconds = play.drawn.elapsed().as_secs_f32();
        play.drawn = Instant::now();
        play.effects.update(seconds, &play.game.collision);
        let progress = play.progress();
        play.effects.trails(&play.game, progress, seconds);
        let play = &*play;
        let group = game_group.map(|g| g.props.clone()).unwrap_or_default();
        let t = Transform {
            view: self.doc.camera.view(&group, aspect),
            window,
        };
        play.draw(&painter, &t);
        show(in_front);
        for order in [Order::Explosions, Order::General] {
            play.effects.draw(&painter, &t, &play.pictures, order);
        }
        // Like in DDNet, the crosshair keeps its size and distance when zooming.
        if !play.menu {
            let points = window.width() / crate::camera::screen_size(aspect)[0];
            let at = window.center() + play.aim * points;
            let size = Vec2::splat(64.0) * points;
            let weapon = play.game.tee(ID).map(|t| t.weapons.active);
            let part = match weapon {
                Some(Weapon::Hammer) | None => [0, 0, 2, 2],
                Some(Weapon::Gun) => [0, 4, 2, 2],
                Some(Weapon::Shotgun) => [0, 6, 2, 2],
                Some(Weapon::Grenade) => [0, 8, 2, 2],
                Some(Weapon::Laser) => [0, 12, 2, 2],
                Some(Weapon::Ninja) => [0, 10, 2, 2],
            };
            play.pictures.game_sprite(&painter, part, at, size, 0.0);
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
        let place = bar.cut_left(45.0);
        ui.scope(|ui| {
            // It touches the button.
            let widgets = &mut ui.visuals_mut().widgets;
            for state in [
                &mut widgets.inactive,
                &mut widgets.hovered,
                &mut widgets.active,
                &mut widgets.open,
            ] {
                state.corner_radius = Corners::Right.into();
            }
            ui.put(place, value);
        });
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
    /// How a tee looks right now
    fn look(&self, id: usize) -> Option<tee::Look> {
        let (core, info) = (self.game.core(id)?, self.game.tee(id)?);
        let tick = self.game.tick;
        let since_shot = info.weapons.shot_tick.map_or(i32::MAX / 2, |t| tick - t);
        // DDNet's server decides about the eyes.
        let eyes = if tick < info.pain_until || info.deep_frozen || info.live_frozen {
            Eyes::Pain
        } else if info.freeze_ticks > 0 || since_shot.min(tick) % 250 > 245 {
            Eyes::Blink
        } else {
            Eyes::Normal
        };
        let before = self.before(id);
        let speed = before.map_or(core.velocity, |b| b.velocity);
        let moved = before.map_or(core.velocity, |b| core.position - b.position);
        // Whole numbers are sent to the server.
        let aim = match id == ID {
            true => vec2(self.aim.x.trunc(), self.aim.y.trunc()),
            false => core.input.target.map(|v| v as f32).into(),
        };
        let below = physics::vec2(core.position.x, core.position.y + 16.0);
        Some(tee::Look {
            position: self.position(id)?,
            speed: speed.mix(core.velocity, self.progress()).x,
            moved: to_egui(moved),
            direction: match aim == Vec2::ZERO {
                true => vec2(1.0, 0.0),
                false => aim.normalized(),
            },
            frozen: info.freeze_ticks > 0 || info.deep_frozen,
            weapon: info.weapons.active,
            since_shot: since_shot as f32 - 1.0 + self.progress(),
            random: tick as usize,
            eyes,
            in_air: !self.game.collision.is_solid(below),
        })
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
