//! Playing the map inside of the editor. The physics are in the crate `physics` and what DDNet's
//! client does with keys in the crate `client`; this gives them the keyboard, the mouse and the
//! time, and draws the tees.

mod bind_wheel;
mod early;
mod emotes;
mod hook_lines;
mod hud;
mod others;
mod presence;
pub mod rest;
mod smoothing;
mod sounds;
mod spectator;
mod statistics;
mod stillness;
mod together;
pub use presence::Presence;
pub use together::Joining;

use crate::app::Editor;
use crate::camera::Camera;
use crate::canvas::Transform;
use crate::effects::{Doing, Effects, Order};
use crate::freeze_bar::FreezeBars;
use crate::held_mouse::move_mouse;
use crate::items::{self, Colors};
use crate::keybinds::Bind;
use crate::keys::Raw;
use crate::name_plate::{self, Hook, Plate, Plates};
use crate::render::{Paint, Scene, is_physics};
use crate::tee::{self, Pictures};
use crate::widgets::{Button, Corners, Cut, Look};
use client::{Action, Client, TEES, unpack};
use eframe::egui::*;
use eframe::egui_wgpu::Callback;
use physics::{Act, Core, Game, Input, NextMap, Pause, Race, TICKS_PER_SECOND, Weapon, playable};
use session::Session;
use session::net::{Cursor, ToServer, Tool};
use std::rc::Rc;
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(1000 / TICKS_PER_SECOND as u64);
/// After a longer pause the game does not catch up.
const MAX_TICKS: u32 = 10;
/// How long to wait at least before changes of others get into the running game
const RELOAD: Duration = Duration::from_millis(500);
/// How much closer one step of the zoom gets, and the level without zoom, as in DDNet
const ZOOM_STEP: f32 = 0.866025;
const ZOOM_NORMAL: f32 = 10.0;
/// The height of the bar with buttons that Escape opens
const MENU: f32 = 38.0;

type Cores = Vec<Option<Core>>;
/// The name above a tee
pub struct TeeName {
    pub id: usize,
    pub name: String,
    pub color: Color32,
    /// In milliseconds, if it is shown
    pub ping: Option<u32>,
}

pub struct Play {
    document: u64,
    game: Game,
    /// The revision of the map that is played, and when it may be loaded again
    revision: (u64, Instant),
    /// A changed map that is being read
    reading: Option<NextMap>,
    /// The own player and the dummy
    ids: [usize; TEES],
    has_dummy: bool,
    /// How it was in the tick before, to draw what is between two of them
    before: Cores,
    /// How it will probably be in the next ticks, for fast input
    ahead: Vec<Cores>,
    /// The rest about the tees in the same ticks
    states: Vec<Vec<Option<early::State>>>,
    foretold: early::Foretold,
    antiping: together::Antiping,
    /// How far the own tees and the others are ahead of the game
    fast_input: [f32; 2],
    corrections: together::Corrections,
    /// What was tried out is not up to date.
    is_outdated: bool,
    /// The connection to the others, when testing together
    together: Option<together::Together>,
    effects: Effects,
    sounds: sounds::Sounds,
    /// When the effects were moved for the last time
    drawn: Instant,
    statistics: statistics::Statistics,
    /// When the next tick is due
    next: Instant,
    /// Where the tee is, or the free camera
    position: Vec2,
    /// Where the tee was put in the editor, until it is there
    start: Option<physics::Vec2>,
    /// Looks around without the tee.
    is_free: bool,
    /// Which of the own tees sit or have left the game, while the player looks around
    spectating: [bool; TEES],
    /// The one that was played in the last frame
    active: usize,
    /// The tee that the free camera follows
    follows: Option<usize>,
    /// Where the free camera was when that has changed, and when
    glide: Option<(Vec2, Instant)>,
    stillness: stillness::Stillness,
    zoom: f32,
    /// The wheel to choose an emote from
    wheel: emotes::Wheel,
    bind_wheel: bind_wheel::BindWheel,
    spectator: spectator::Menu,
    /// How the editor was before
    editor_camera: Camera,
    grabbed: bool,
    /// Whether the menu of the Escape key is open. The game goes on behind it.
    menu: bool,
    /// Whether it was open in the last frame, and where the mouse was when it was closed
    was_menu: bool,
    menu_mouse: Option<Pos2>,
    /// Where the mouse was in the editor
    editor_mouse: Option<Pos2>,
    /// The controls while the map is edited
    resting: Option<client::Controls>,
    pictures: Rc<Pictures>,
    shows_hitboxes: bool,
}

fn seed() -> [u64; 2] {
    use std::hash::{BuildHasher, RandomState};
    [0, 1].map(|i| RandomState::new().hash_one(i))
}

fn to_egui(v: physics::Vec2) -> Vec2 {
    vec2(v.x, v.y)
}

/// How much bigger the picture is at a level of the zoom, where 10 is normal
fn zoom_at(level: f32) -> f32 {
    ZOOM_STEP.powf(level - ZOOM_NORMAL)
}

/// Where the mouse can be, seen from the tee
fn limit_aim(client: &Client, aim: Vec2) -> Vec2 {
    let number = |name: &str| client.variables.number(name) as f32;
    let kind = match client.variables.is_on("cl_dyncam") {
        true => "dyncam",
        false => "mouse",
    };
    let get = |name: &str| number(&format!("cl_{kind}_{name}"));
    let mut max = get("max_distance");
    let (follow, dead) = follow_factor(client);
    if follow > 0.0 {
        max = max.min(200.0 / follow + dead);
    }
    let length = aim.length();
    match length < 0.001 {
        true => vec2(0.001f32.max(get("min_distance")), 0.0),
        false => aim * (length.max(get("min_distance")).min(max) / length),
    }
}

/// How much the camera follows the mouse, and from which distance on
fn follow_factor(client: &Client) -> (f32, f32) {
    let names = match client.variables.is_on("cl_dyncam") {
        true => ["cl_dyncam_follow_factor", "cl_dyncam_deadzone"],
        false => ["cl_mouse_followfactor", "cl_mouse_deadzone"],
    };
    let [follow, dead] = names.map(|n| client.variables.number(n) as f32);
    (follow / 100.0, dead)
}

/// How far the camera is from the tee
fn camera_offset(client: &Client) -> Vec2 {
    let aim: Vec2 = client.aim().into();
    let (follow, dead) = follow_factor(client);
    aim.normalized() * (aim.length() - dead).max(0.0) * follow
}

impl Play {
    /// Runs all ticks that are due.
    fn advance(&mut self, client: &mut Client) {
        let now = Instant::now();
        if now > self.next + TICK * MAX_TICKS {
            self.next = now;
        }
        while self.next <= now {
            self.next += TICK;
            let inputs = client.tick(self.own_positions(), self.has_dummy);
            self.tick(client, inputs);
            self.go_to_start();
        }
    }

    fn own_positions(&self) -> [Option<physics::Vec2>; TEES] {
        self.ids.map(|id| self.game.core(id).map(|c| c.position))
    }

    fn tick(&mut self, client: &mut Client, inputs: [Input; TEES]) {
        let ids = self.ids;
        self.is_outdated = true;
        self.run_tick(client, |game| {
            for (id, input) in ids.into_iter().zip(inputs) {
                game.set_input(id, input);
            }
            game.tick();
        });
    }

    fn run_tick(&mut self, client: &mut Client, play: impl FnOnce(&mut Game)) {
        self.before.clone_from(&self.game.world.cores);
        play(&mut self.game);
        if self.together.is_none() {
            self.states.clear();
            self.notice_weapons(client);
        }
        self.events_arrive();
    }

    /// Tries out what happens next with the keys that are held now.
    fn look_ahead(&mut self, client: &Client) {
        self.fast_input = match self.resting {
            Some(_) => [0.0; 2],
            None => client.fast_input(),
        };
        self.is_outdated = false;
        let ticks = self.fast_input[0].max(self.fast_input[1]).ceil() as usize;
        self.ahead.clear();
        self.states.clear();
        if ticks == 0 && self.together.is_none() {
            return;
        }
        let mut game = self.game.clone();
        self.catch_up(&mut game, client);
        for inputs in client.predict(ticks, self.own_positions(), self.has_dummy) {
            for (id, input) in self.ids.into_iter().zip(inputs) {
                game.set_input(id, input);
            }
            let next = game.tick + 1;
            self.set_early(&mut game, next);
            game.tick();
            self.ahead.push(game.world.cores.clone());
            self.states.push(early::State::all(&game));
        }
    }

    /// Follows edits, and not too often as that takes longer for huge maps.
    fn update_map(&mut self, session: &Session, at_once: bool) {
        let (revision, now) = (session.revision(), Instant::now());
        if at_once {
            if self.revision.0 != revision {
                self.game.change_map(session.map());
                (self.revision, self.reading) = ((revision, now + RELOAD), None);
                self.is_outdated = true;
            }
            return;
        }
        // Reading a huge map takes much longer than a frame.
        if let Some(took) = self.reading.as_ref().and_then(NextMap::duration) {
            if let Some(map) = self.reading.take() {
                self.game.change_map_at(self.game.tick + 1, map);
                self.revision.1 = now + RELOAD.max(took * 5);
                self.is_outdated = true;
            }
        }
        if self.revision.0 != revision && self.revision.1 < now && self.reading.is_none() {
            self.reading = Some(NextMap::read(playable(session.map())));
            self.revision.0 = revision;
        }
    }

    /// How much of the time between the last two ticks is over
    fn progress(&self) -> f32 {
        self.times()[0].min(1.0)
    }

    /// How far the animations of the map are, if its quads are a part of the game. They are as early
    /// as the own tee, or as the others in the free view.
    pub(super) fn map_time(&self) -> Option<f64> {
        let [others, own] = self.times();
        let time = match self.is_free {
            true => others,
            false => own + self.fast_input[0],
        };
        self.game
            .map_time((self.game.tick - 1) as f64 + time as f64)
    }

    fn local_progress(&self) -> f32 {
        let left = self.next.saturating_duration_since(Instant::now());
        1.0 - (left.as_secs_f32() / TICK.as_secs_f32()).min(1.0)
    }

    /// Whether it is the player or the dummy
    fn own(&self, id: usize) -> Option<usize> {
        let count = if self.has_dummy { TEES } else { 1 };
        self.ids[..count].iter().position(|own| *own == id)
    }

    /// The cores of the last tick, this one or a later one
    fn cores(&self, i: usize) -> Option<&Cores> {
        match i {
            0 => Some(&self.before),
            1 => Some(&self.game.world.cores),
            _ => self.ahead.get(i - 2),
        }
    }

    /// The two states of a tee between which it is shown, and how much of the time between them
    /// is over. The number is that of the second one for [`Self::cores`].
    fn between(&self, id: usize) -> Option<(usize, &Core, &Core, f32)> {
        let other = self.own(id).is_none() as usize;
        let [others, own] = self.times();
        let time = [
            own,
            if self.predicts(id) {
                (own - self.antiping.less).max(0.0)
            } else {
                others
            },
        ][other];
        let time = time + self.fast_input[other];
        let core = |i| self.cores(i)?.get(id)?.as_ref();
        let first = time as usize;
        // It may die in the next ticks, which is not certain yet.
        let new = (1..=first + 1).rev().find_map(|i| Some((i, core(i)?)));
        let (last, new) = new?;
        Some(match core(last - 1) {
            Some(old) if last == first + 1 => (last, old, new, time.fract()),
            _ => (last, new, new, 0.0),
        })
    }

    fn shown_core(&self, id: usize) -> Option<&Core> {
        Some(self.between(id)?.2)
    }

    /// Where a tee is drawn
    fn position(&self, id: usize) -> Option<Vec2> {
        Some(self.exact_position(id)? + self.corrections.get(id))
    }

    fn exact_position(&self, id: usize) -> Option<Vec2> {
        if let Some(smooth) = self.smooth_position(id) {
            return Some(smooth);
        }
        let (_, old, new, progress) = self.between(id)?;
        let progress = if was_teleported(old, new) {
            1.0
        } else {
            progress
        };
        let speed = new.velocity.length().max(old.velocity.length());
        // Ninjas have no speed while they move by 50 units in a tick.
        let limit = speed * 1.5 + 56.0;
        Some(mix(old.position, new.position, progress, limit))
    }

    /// Where its hook is drawn
    fn hook(&self, id: usize) -> Option<Vec2> {
        let (_, old, new, progress) = self.between(id)?;
        if let Some(hooked) = new.hooked_player {
            return self.position(hooked);
        }
        let progress = if was_teleported(old, new) {
            1.0
        } else {
            progress
        };
        Some(mix(old.hook_position, new.hook_position, progress, 200.0))
    }

    /// All tees, with the one that is played last, as it is in front of the others
    fn tees(&self, client: &Client) -> Vec<usize> {
        let count = self.game.world.cores.len();
        let mut ids: Vec<_> = (0..count)
            .filter(|id| self.game.core(*id).is_some())
            .collect();
        ids.sort_by_key(|id| (self.own(*id).is_some(), *id == self.ids[client.active()]));
        ids
    }

    /// Everything of the game that is between the background and the foreground of the map. The
    /// editor draws what belongs to the map itself.
    fn draw(
        &self,
        painter: &Painter,
        t: &Transform,
        client: &Client,
        presence: &Presence,
        in_editor: bool,
    ) {
        for order in Order::BEHIND {
            self.effects.draw(painter, t, &self.pictures, order);
        }
        let colors = Colors::new(client);
        // Everything of those that the player cannot touch is drawn with less strength.
        let others = self.others(client);
        let faded = others.painter(painter, true);
        let painter_of = |id| {
            if others.are_apart(self, id) {
                &faded
            } else {
                painter
            }
        };
        let canvas = |game, progress, painter| items::Canvas {
            painter,
            t,
            pictures: &self.pictures,
            game,
            progress,
            team: self.game.team(self.ids[client.active()]),
            colors: &colors,
        };
        let now = canvas(&self.game, self.progress(), painter);
        let predicted = self
            .predicted_game()
            .map(|(g, progress)| canvas(g, progress, painter));
        let early = predicted.as_ref().unwrap_or(&now);
        if !in_editor {
            early.draw_placed();
        }
        // What the own tees or the map shoot is always early, and the rest if the player wants it.
        let is_on = |name| client.variables.is_on(name);
        let weapons = is_on("cl_antiping") && is_on("cl_antiping_weapons");
        let grenades = weapons && is_on("cl_antiping_grenade");
        let is_early = |owner: Option<usize>, weapon: Weapon| {
            let is_own = owner.is_none_or(|id| self.own(id).is_some());
            is_own
                || if weapon == Weapon::Grenade {
                    grenades
                } else {
                    weapons
                }
        };
        let is_faded = |owner: Option<usize>| owner.is_some_and(|id| others.are_apart(self, id));
        for (painter, fades) in [(&faded, true), (painter, false)] {
            let is_it = |owner| is_faded(owner) == fades;
            let [early, now] = [early, &now].map(|c| canvas(c.game, c.progress, painter));
            early.draw_shots(|owner, weapon| is_it(owner) && is_early(owner, weapon));
            now.draw_shots(|owner, weapon| is_it(owner) && !is_early(owner, weapon));
        }
        let tees = self.tees(client);
        let count = self.game.world.cores.len();
        let positions = (0..count).map(|id| self.position(id));
        let positions: Vec<_> = positions
            .map(|p| p.map(|p| physics::vec2(p.x, p.y)))
            .collect();
        for id in tees.iter().filter(|_| !in_editor) {
            self.draw_hook_line(painter_of(*id), t, client, *id, &positions);
        }
        let look = |id| Some((self.shown_core(id)?, self.look(client, id)?));
        for id in &tees {
            if let (Some((core, look)), Some(hook)) = (look(*id), self.hook(*id)) {
                self.pictures
                    .draw_hook(painter_of(*id), t, core, &look, hook);
            }
        }
        for id in 0..count {
            if let Some(at) = self.game.spectator(id) {
                self.pictures.draw_spectator(painter_of(id), t, to_egui(at));
            }
        }
        for id in &tees {
            if let Some((core, look)) = look(*id) {
                let painter = painter_of(*id);
                self.pictures.draw_tee(painter, t, core, &look);
                self.draw_emoticon(painter, t, *id, look.position);
                presence.draw(painter, t, &self.pictures, *id, look.position);
            }
        }
        if self.shows_hitboxes && !in_editor {
            now.draw_pickup_ranges();
        }
    }

    /// What is in front of the whole map, and must not be hidden by anything
    fn draw_front(
        &self,
        painter: &Painter,
        t: &Transform,
        client: &Client,
        names: &[TeeName],
        presence: &Presence,
    ) {
        let (bars, plates) = (FreezeBars::new(client), Plates::new(client));
        let tees = self.tees(client);
        let others = self.others(client);
        let painter_of = |id| others.painter(painter, others.are_apart(self, id));
        for id in &tees {
            if let Some(look) = self.look(client, *id) {
                let id = *id;
                let own = self.own(id);
                let (direction, jumps) = match own {
                    Some(own) => client.keys(own),
                    None => {
                        let (direction, jumps) = self.game.keys(id);
                        (direction as i32, jumps)
                    }
                };
                let plate = Plate {
                    name: names.iter().find(|n| n.id == id),
                    is_controlled: presence.controls(id),
                    keys: name_plate::keys(direction, jumps),
                    is_own: own == Some(client.active()),
                    hook: self.hook_against(client, id),
                };
                let (painter, at) = (painter_of(id), look.position);
                plates.draw(&painter, t, &self.pictures, at, plate);
            }
        }
        for id in 0..self.game.world.cores.len() {
            let is_other = self.own(id).is_none();
            if let Some(at) = self.game.spectator(id) {
                let name = names.iter().find(|n| n.id == id && is_other);
                plates.draw_spectator(&painter_of(id), t, &self.pictures, to_egui(at), name);
            }
        }
        for order in Order::FRONT {
            self.effects.draw(painter, t, &self.pictures, order);
        }
        for id in tees {
            if let Some(at) = self.position(id) {
                let freeze = self.state(id).and_then(|s| s.freeze);
                bars.draw(&painter_of(id), t, &self.pictures, at, freeze);
            }
        }
    }

    /// Whether the player, or who is followed, has the strong hook against somebody
    fn hook_against(&self, client: &Client, id: usize) -> Option<(Hook, usize)> {
        if self.resting.is_some() {
            return None;
        }
        let followed = self.follows.filter(|_| self.is_free);
        let own = followed.unwrap_or(self.ids[client.active()]);
        let rank = self.game.hook_rank(id)?;
        Some((Hook::new(self.game.hook_rank(own)?, rank), rank))
    }

    fn dummy_changed(&mut self, client: &mut Client, connected: bool) {
        (self.has_dummy, self.is_outdated) = (connected, true);
        self.spectating[1] = false;
        client.has_dummy = connected;
        client.new_dummy();
        if !connected {
            client.variables.set_number("cl_dummy", 0);
        }
    }

    pub fn shows_menu(&self) -> bool {
        self.menu
    }

    /// The place in the world where the mouse is, or the middle of the free camera
    fn cursor(&self, client: &Client) -> Vec2 {
        if self.is_free {
            return self.position;
        }
        let offset = camera_offset(client);
        self.position + offset + (Vec2::from(client.aim()) - offset) * self.zoom
    }

    fn set_free(&mut self, is_free: bool) {
        self.is_free = is_free;
        (self.follows, self.glide) = (None, None);
        self.wheel.close();
        self.bind_wheel.close();
        self.spectator.close();
    }

    /// Follows the tee that is closest to the middle of the window, or stops it.
    fn follow_nearest(&mut self) {
        self.glide = Some((self.position, Instant::now()));
        if self.follows.take().is_some() {
            return;
        }
        let count = self.game.world.cores.len();
        let distance = |id| Some(((self.position(id)? - self.position).length_sq(), id));
        let nearest = (0..count).filter_map(distance);
        self.follows = nearest.min_by(|a, b| a.0.total_cmp(&b.0)).map(|n| n.1);
    }

    /// The free camera, on its way to who it follows
    fn glide(&mut self, client: &Client) -> Vec2 {
        let Some((from, since)) = self.glide else {
            return self.position;
        };
        let all = client.variables.number("cl_smooth_spectating_time") as f32 / 1000.0;
        let time = since.elapsed().as_secs_f32() / all.max(0.001);
        if time >= 1.0 {
            self.glide = None;
            return self.position;
        }
        let eased = time * time * (3.0 - 2.0 * time);
        from + (self.position - from) * eased
    }
}

fn was_teleported(old: &Core, new: &Core) -> bool {
    old.teleports != new.teleports
}

/// What is between two places, unless something was teleported
pub fn mix(old: physics::Vec2, new: physics::Vec2, amount: f32, limit: f32) -> Vec2 {
    let (old, new) = (to_egui(old), to_egui(new));
    match (new - old).length() <= limit {
        true => old + (new - old) * amount,
        false => new,
    }
}

impl Editor {
    pub fn toggle_play(&mut self) {
        if self.play.is_some() {
            return self.stop_playing();
        }
        let shown = self.shown_coop();
        if shown.is_some_and(crate::coop::Coop::is_connected) {
            // Pressing it again before the game has arrived calls it off.
            if std::mem::take(&mut self.joining.plays) {
                return;
            }
            if !self.doc.rest.is_together() {
                return self.join_test(true);
            }
        }
        let game = self.wake_game();
        self.start_play(game);
    }

    fn new_play(&mut self) -> Option<Play> {
        let Some(game) = Game::new(self.doc.session.map(), seed()) else {
            self.notify("The map has no game layer.".into());
            return None;
        };
        Some(self.play_alone(game))
    }

    fn play_alone(&mut self, mut game: Game) -> Play {
        if !game.has_spawn() {
            let [x, y] = self.doc.camera.position;
            game.add_spawn(physics::vec2(x.round(), y.round()));
        }
        game.join(0);
        self.play_of(game)
    }

    fn play_of(&mut self, game: Game) -> Play {
        let zoom = zoom_at(self.ddnet().variables.number("cl_default_zoom") as f32);
        Play {
            document: self.doc.id,
            game,
            revision: (self.doc.session.revision(), Instant::now()),
            reading: None,
            ids: [0, 1],
            has_dummy: false,
            before: vec![],
            ahead: vec![],
            states: vec![],
            foretold: Default::default(),
            antiping: Default::default(),
            fast_input: [0.0; 2],
            corrections: Default::default(),
            is_outdated: true,
            together: None,
            effects: Effects::new(),
            sounds: Default::default(),
            drawn: Instant::now(),
            statistics: Default::default(),
            next: Instant::now(),
            position: self.doc.camera.position.into(),
            start: None,
            is_free: false,
            spectating: Default::default(),
            active: 0,
            follows: None,
            glide: None,
            stillness: Default::default(),
            zoom,
            wheel: Default::default(),
            bind_wheel: Default::default(),
            spectator: Default::default(),
            editor_camera: self.doc.camera.clone(),
            grabbed: false,
            menu: false,
            was_menu: false,
            menu_mouse: None,
            editor_mouse: None,
            resting: None,
            pictures: self.pictures(),
            shows_hitboxes: self.settings.show_hitboxes,
        }
    }

    /// Continues a game, or starts a new one where the tee was put.
    fn start_play(&mut self, game: Option<Play>) {
        self.reload_ddnet();
        self.update_player_assets(true);
        let entities = self.settings.entities as i32;
        let aim = self.doc.rest.aim();
        let client = self.ddnet();
        client.start();
        let mut game = game;
        let resumed = game.as_mut().and_then(|play| play.resting.take());
        match resumed {
            Some(controls) => client.resume(controls),
            // Only where the tee looks stays, as a new one has no shots yet.
            None => client.set_aim(aim.unwrap_or([100.0, 0.0])),
        }
        client.variables.set_number("cl_overlay_entities", entities);
        let start = self.doc.rest.place();
        let Some(mut play) = game.or_else(|| self.new_play()) else {
            return;
        };
        self.doc.rest = Default::default();
        if play.game.tee(play.ids[0]).is_none() {
            play.start = play.start.or(start);
        }
        play.editor_camera = self.doc.camera.clone();
        play.editor_mouse = self.ctx.pointer_latest_pos();
        // Pictures can be others in the meantime.
        play.pictures = self.pictures();
        let zoom = play.zoom;
        self.play = Some(play);
        self.doc.camera = Camera::ingame(self.doc.camera.position);
        let window = self.ctx.screen_rect();
        self.limit_zoom(window.width() / window.height());
        self.doc.camera.zoom_to(zoom);
    }

    pub fn stop_playing(&mut self) {
        let spectating = self.play.as_ref().map(|p| p.spectating);
        for (tee, _) in spectating.iter().flatten().enumerate().filter(|(_, s)| **s) {
            self.player_command(tee, "pause 0");
        }
        if let Some(play) = self.play.take() {
            let mouse = play.editor_mouse.filter(|_| play.grabbed);
            let mut docs = std::iter::once(&mut self.doc).chain(&mut self.other_docs);
            if let Some(doc) = docs.find(|d| d.id == play.document) {
                // The editor continues where the game was looked at.
                doc.camera = play.editor_camera.clone();
                doc.camera.position = play.position.into();
                let controls = self.ddnet.as_mut().map(|c| c.pause());
                doc.rest = play.rest(controls.unwrap_or_default());
            }
            self.ctx
                .send_viewport_cmd(ViewportCommand::CursorGrab(CursorGrab::None));
            if let Some(mouse) = mouse {
                move_mouse(&self.ctx, mouse);
            }
        }
    }

    /// Does something for the player that is played, or for the dummy. Without a slash.
    fn player_command(&mut self, tee: usize, text: &str) {
        let Some(play) = &mut self.play else { return };
        if play.together.is_some() {
            let act = Act::Command(text.to_owned());
            let is_dummy = tee == 1;
            play.expect_act(play.ids[tee], &act);
            return self.send_play(ToServer::PlayAct { is_dummy, act });
        }
        play.is_outdated = true;
        if let Some(answer) = play.game.command(play.ids[tee], text) {
            self.answer(answer);
        }
    }

    fn answer(&mut self, answer: String) {
        self.chat.note(answer.clone());
        self.ddnet().print(answer);
    }

    /// Looks around, or goes on playing. The tee sits down meanwhile, or leaves the game with `/spec`
    /// if that is allowed.
    fn toggle_spectating(&mut self, may_leave: bool) {
        let (Some(play), Some(client)) = (&mut self.play, &mut self.ddnet) else {
            return;
        };
        let active = client.active();
        let starts = !play.is_free;
        play.set_free(starts);
        play.spectating[active] = starts;
        client.hold(starts);
        let is_allowed = play.game.settings.pauseable || client.variables.is_on("sv_pauseable");
        let pause = match (starts, may_leave && is_allowed) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => 2,
        };
        self.player_command(active, &format!("pause {pause}"));
    }

    /// A command of the server, for the tee that is played
    pub fn play_command(&mut self, text: &str) {
        let names = self.tee_names();
        let (Some(play), Some(client)) = (&mut self.play, &self.ddnet) else {
            return;
        };
        let text = text.trim();
        let (name, rest) = text.split_once(' ').unwrap_or((text, ""));
        let name = name.to_ascii_lowercase();
        let active = client.active();
        let mut text = text.to_owned();
        match name.as_str() {
            "spec" | "pause" => return self.toggle_spectating(name == "spec"),
            // Only the client knows where that is.
            "tc" | "telecursor" | "tp" | "teleport" => {
                let to = play.cursor(client);
                match rest.trim() {
                    "" => text = format!("tc {} {}", to.x, to.y),
                    "dummy" => text = format!("tc #{}", play.ids[1 - active]),
                    name => {
                        if let Some(id) = together::find_player(&names, name) {
                            text = format!("tc #{id}");
                        }
                    }
                }
            }
            _ => {}
        }
        self.player_command(active, &text);
    }

    pub fn play_action(&mut self, action: Action) {
        let (Some(play), Some(client)) = (&mut self.play, &mut self.ddnet) else {
            return;
        };
        let active = client.active();
        match action {
            Action::Kill => self.play_command("kill"),
            Action::ConnectDummy | Action::DisconnectDummy => {
                let connects = action == Action::ConnectDummy;
                if connects == play.has_dummy {
                    return;
                }
                let act = if connects { Act::Join } else { Act::Leave };
                if play.together.is_none() {
                    play.game.act(play.ids[1], &act);
                    return play.dummy_changed(client, connects);
                }
                let is_dummy = true;
                self.send_play(ToServer::PlayAct { is_dummy, act });
            }
            Action::Zoom(steps) => {
                let factor = ZOOM_STEP.powf(steps.clamp(-100.0, 100.0));
                self.doc.camera.zoom_by(factor, [0.5; 2]);
            }
            Action::SetZoom(level) => self.doc.camera.zoom_to(zoom_at(level)),
            Action::Rcon(text) => self.play_command(&text),
            Action::RunHovered => {
                if let Some(bind) = play.bind_wheel.hovered(&client.wheel) {
                    let command = bind.command.clone();
                    client.run(&command);
                }
            }
            Action::Spectate(number) => play.spectate(match usize::try_from(number) {
                Ok(id) => spectator::Choice::Tee(id),
                Err(_) => spectator::Choice::Free,
            }),
            Action::SpectateNext { back } => play.spectate_next(back),
            Action::SpectateClosest => play.spectate_closest(),
            Action::Emoticon(number) => self.show_emote(&format!("emoticon {number}")),
            Action::TeleportToCursor { other: false } => self.play_command("tc"),
            Action::TeleportToCursor { other: true } => {
                if !play.has_dummy {
                    return client.print("The dummy is not connected.");
                }
                let to = play.cursor(client);
                self.player_command(1 - active, &format!("tc {} {}", to.x, to.y));
            }
            Action::Leave => self.stop_playing(),
            Action::Say(_) | Action::Echo(..) | Action::OpenChat(_) | Action::ToggleConsole => {}
        }
    }

    /// The dummy does the same if it copies the moves.
    fn show_emote(&mut self, command: &str) {
        let Some(client) = &self.ddnet else { return };
        let active = client.active();
        let copies = client.variables.is_on("cl_dummy_copy_moves");
        self.player_command(active, command);
        if copies {
            self.player_command(1 - active, command);
        }
    }

    /// What can be set under Settings > More settings, for testing without any chat command
    fn test_keys(&mut self) {
        let switches = |tee: &physics::Tee, core: &Core| {
            [
                (Bind::Rescue, "rescue"),
                (Bind::Invincible, "invincible"),
                (Bind::Respawn, "kill"),
                (Bind::Unfreeze, "unfreeze"),
                (
                    Bind::ToggleWeapons,
                    // Those that both commands are about
                    match [Weapon::Shotgun, Weapon::Grenade, Weapon::Laser]
                        .iter()
                        .all(|w| tee.weapons.got[*w as usize])
                    {
                        true => "unweapons",
                        false => "weapons",
                    },
                ),
                (
                    Bind::EndlessHook,
                    if tee.endless_hook {
                        "unendless"
                    } else {
                        "endless"
                    },
                ),
                (
                    Bind::EndlessJump,
                    if tee.endless_jump {
                        "uninfjump"
                    } else {
                        "infjump"
                    },
                ),
                (Bind::Solo, if core.solo { "unsolo" } else { "solo" }),
            ]
        };
        let (Some(play), Some(client)) = (&self.play, &self.ddnet) else {
            return;
        };
        let id = play.ids[client.active()];
        if let Some((tee, core)) = play.game.tee(id).zip(play.game.core(id)) {
            for (bind, command) in switches(tee, core) {
                if self.pressed_in_test(bind) {
                    self.play_command(command);
                }
            }
        }
        if self.pressed_in_test(Bind::Hitboxes) {
            let mut settings = self.settings.clone();
            settings.show_hitboxes ^= true;
            self.change_settings(settings);
        }
        if self.pressed_in_test(Bind::TeleportToCursor) {
            self.play_command("tc");
        }
        if self.pressed_in_test(Bind::TeleportDummy) {
            self.play_action(Action::TeleportToCursor { other: true });
        }
        if self.pressed_in_test(Bind::FreeView) {
            self.play_command("spec");
        }
        if self.pressed_in_test(Bind::ConnectDummy) {
            let connected = self.play.as_ref().is_some_and(|p| p.has_dummy);
            self.play_action(match connected {
                true => Action::DisconnectDummy,
                false => Action::ConnectDummy,
            });
        }
    }

    /// Gives the keys and the mouse to the game. Returns whether one of the player's binds was used.
    fn play_keys(&mut self) -> bool {
        let raw = std::mem::take(&mut *self.keys.lock().unwrap());
        let mut used = false;
        for raw in raw {
            let writes = self.console.open || self.chat.is_open();
            let focused = self.ctx.input(|i| i.focused);
            // Keys that are set for testing are not also something else.
            let taken = self.test_key_is_down();
            let (Some(play), Some(client)) = (&mut self.play, &mut self.ddnet) else {
                return used;
            };
            let aims = focused && !writes && !play.menu;
            match raw {
                Raw::Away if writes || play.menu => client.forget_all(),
                Raw::Away => client.release_all(),
                Raw::Mouse(delta) if aims => {
                    let number = |name| client.variables.number(name) as f32 / 100.0;
                    let sensitivity = number("inp_mousesens");
                    if play.spectator.is_open {
                        let count = play.players().len();
                        // The window is twice as high there as for the wheels.
                        let delta = delta * number("ui_mousesens") * 2.0;
                        play.spectator.move_by(delta, count);
                    } else if play.wheel.is_open {
                        play.wheel.move_by(delta * number("ui_mousesens"));
                    } else if play.bind_wheel.is_open {
                        play.bind_wheel.move_by(delta * number("ui_mousesens"));
                    } else if play.is_free && play.follows.is_none() {
                        play.position += delta * sensitivity * play.zoom;
                    } else {
                        let aim = Vec2::from(client.aim()) + delta * sensitivity;
                        client.set_aim(limit_aim(client, aim).into());
                    }
                }
                #[cfg(feature = "script")]
                Raw::Position(at) if aims && play.spectator.is_open => {
                    let count = play.players().len();
                    play.spectator.mouse = Vec2::ZERO;
                    play.spectator.move_by(at, count);
                }
                #[cfg(feature = "script")]
                Raw::Position(at) if aims && play.bind_wheel.is_open => {
                    play.bind_wheel.mouse = Vec2::ZERO;
                    play.bind_wheel.move_by(at);
                }
                #[cfg(feature = "script")]
                Raw::Position(at) if aims => match play.wheel.is_open {
                    true => {
                        play.wheel.mouse = Vec2::ZERO;
                        play.wheel.move_by(at);
                    }
                    false => client.set_aim(limit_aim(client, at).into()),
                },
                #[cfg(feature = "script")]
                Raw::Position(_) => {}
                Raw::Mouse(_) => {}
                Raw::Key(name, false) if writes || play.menu => client.forget_key(name),
                Raw::Key(name, false) => {
                    client.key(name, false);
                }
                Raw::Key("escape", true) => {
                    if self.chat.is_open() {
                        self.chat.close();
                    } else if play.wheel.close() | play.bind_wheel.close() | play.spectator.close()
                    {
                        // The key may still be held.
                        client.close_wheels();
                    } else if !self.console.open {
                        play.menu ^= true;
                    }
                }
                Raw::Key("mouse1", true) if aims && play.spectator.is_open => {
                    if let Some(choice) = play.spectator.choice(&play.players()) {
                        play.spectate(choice);
                    }
                }
                Raw::Key("mouse1", true)
                    if aims
                        && play.is_free
                        && !play.is_choosing()
                        && client.variables.is_on("cl_spectator_mouseclicks") =>
                {
                    play.follow_nearest();
                }
                Raw::Key(name, true) => {
                    let bind = client.bind(name).unwrap_or_default();
                    let is_console = bind.contains("_console");
                    if (aims || is_console && !self.chat.is_open()) && !taken {
                        used |= client.key(name, true);
                    }
                }
            }
            let (Some(play), Some(client)) = (&mut self.play, &mut self.ddnet) else {
                return used;
            };
            if client.shows_emotes() && !play.wheel.is_open && aims {
                play.wheel.is_open = true;
            } else if !client.shows_emotes() {
                if let Some(command) = play.choose_emote(client) {
                    self.show_emote(&command);
                }
            }
            let (Some(play), Some(client)) = (&mut self.play, &mut self.ddnet) else {
                return used;
            };
            if client.shows_wheel() && aims {
                play.bind_wheel.is_open = true;
            } else if !client.shows_wheel() {
                if let Some(command) = play.bind_wheel.choose(client) {
                    client.run(&command);
                }
            }
            if let (Some(play), Some(client)) = (&mut self.play, &self.ddnet) {
                if client.shows_spectator() && aims && play.is_free {
                    play.spectator.is_open = true;
                } else if !client.shows_spectator() && play.spectator.close() {
                    if let Some(choice) = play.spectator.choice(&play.players()) {
                        play.spectate(choice);
                    }
                }
            }
            // The next key can depend on what this one has done.
            self.run_actions();
        }
        used
    }

    fn test_key_is_down(&self) -> bool {
        let binds = crate::keybinds::BINDS.iter();
        let mut testing = binds.filter(|b| b.section == crate::keybinds::TESTING);
        testing.any(|b| self.pressed_in_test(b.bind))
    }

    fn pressed_in_test(&self, bind: Bind) -> bool {
        let keys = &self.settings.keys;
        self.ctx.input(|i| keys.pressed_in_test(i, bind))
    }

    /// Takes the place of the editor's own keys while playing.
    pub fn update_play(&mut self) {
        let ctx = self.ctx.clone();
        let other_map = |p: &Play| p.document != self.doc.id;
        let writes = self.console.open || self.chat.is_open();
        let leaves = self.pressed(Bind::Play) && !writes;
        if leaves || self.play.as_ref().is_some_and(other_map) {
            return self.stop_playing();
        }
        if self.pressed(Bind::Fullscreen) {
            self.toggle_fullscreen();
        }
        if self.pressed(Bind::DebugInfo) {
            self.toggle_debug_info();
        }
        let menu = self.play.as_ref().is_some_and(|p| p.menu);
        if !writes && !menu {
            self.test_keys();
        }
        let has_dummy = self.play.as_ref().is_some_and(|p| p.has_dummy);
        self.ddnet().has_dummy = has_dummy;
        let before = self.ddnet().buttons();
        let used = self.play_keys();
        if !used && !writes && self.pressed(Bind::Entities) {
            self.toggle_entities();
        }
        let writes = self.console.open || self.chat.is_open();
        let pictures = self.pictures();
        let (Some(play), Some(client)) = (&mut self.play, &mut self.ddnet) else {
            return;
        };
        play.pictures = pictures;
        self.settings.entities = client.variables.number("cl_overlay_entities") as _;

        // The host decides when changes get into the game of all.
        let is_alone = play.together.is_none();
        if is_alone {
            play.update_map(&self.doc.session, false);
        }
        if is_alone && self.is_in_coop() {
            // For example when the connection is back
            self.join_test(true);
        }
        let (Some(play), Some(client)) = (&mut self.play, &mut self.ddnet) else {
            return;
        };

        // In the menu, the keys and the mouse do not control the tee.
        let focused = ctx.input(|i| i.focused) && !play.menu && !writes;
        let mouse = ctx.pointer_latest_pos();
        let closes = play.was_menu && !play.menu;
        let opens = std::mem::replace(&mut play.was_menu, play.menu) != play.menu && play.menu;
        if closes {
            play.menu_mouse = mouse;
        }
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
        // The mouse has moved on without being seen.
        if let (Some(place), true) = (play.menu_mouse, opens) {
            move_mouse(&ctx, place);
        }
        let mut messages = vec![];
        match play.together {
            Some(_) => {
                let latency = self.coop.as_ref().and_then(|c| c.client.latency());
                messages = play.control(client, latency);
                play.is_outdated |= !messages.is_empty();
            }
            None => play.advance(client),
        }
        if play.is_outdated || play.is_short() || before != client.buttons() {
            play.look_ahead(client);
            if play.together.is_some() {
                play.notice_weapons(client);
            }
        }
        let smooths_own = client.variables.is_on(together::SMOOTH_OWN);
        play.correct(before != client.buttons(), smooths_own);
        let active = client.active();
        if active != std::mem::replace(&mut play.active, active) {
            // The other one may spectate while this one plays.
            play.set_free(play.spectating[active]);
            let id = play.ids[active];
            let spectator = play.game.spectator(id).map(to_egui);
            play.position = play.position(id).or(spectator).unwrap_or(play.position);
        }
        let mut camera = play.position;
        if !play.is_free {
            if let Some(tee) = play.position(play.ids[client.active()]) {
                play.position = tee;
            }
            camera = play.position + camera_offset(client);
        } else if let Some(id) = play.follows {
            match play.position(id) {
                Some(tee) => play.position = tee,
                None => play.follows = None,
            }
            camera = play.glide(client);
        }
        let is_focused = ctx.input(|i| i.focused);
        play.sounds.update(client, camera, is_focused);
        play.zoom = self.doc.camera.zoom;
        play.shows_hitboxes = self.settings.show_hitboxes;
        self.doc.camera.position = camera.into();
        for message in messages {
            self.send_play(message);
        }
        ctx.request_repaint();
    }

    /// How far the animations are in milliseconds. A game decides about that if it has moving tiles,
    /// also while the map is edited, unless they are stopped there.
    pub fn map_millis(&self) -> f64 {
        let time = match &self.play {
            Some(play) => play.map_time(),
            None if self.doc.animate => self.doc.rest.map_time(),
            None => None,
        };
        time.unwrap_or(self.doc.millis)
    }

    fn toggle_entities(&mut self) {
        let entities = if self.settings.entities == 0 { 100 } else { 0 };
        self.set_entities_strength(entities);
    }

    fn set_entities_strength(&mut self, entities: i32) {
        self.settings.entities = entities as _;
        let variables = &mut self.ddnet().variables;
        variables.set_number("cl_overlay_entities", entities);
    }

    /// The map as the player sees it, in the whole window
    pub fn show_play(&mut self, ui: &mut Ui) {
        let window = ui.max_rect();
        let ctx = ui.ctx().clone();
        let aspect = window.width() / window.height();
        self.limit_zoom(aspect);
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
        let background = match entities {
            0 => "cl_background_color",
            _ => "cl_background_entities_color",
        };
        let [r, g, b] = unpack(self.ddnet().variables.number(background) as u32);
        let background = Color32::from_rgb(r, g, b);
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
            millis: self.map_millis(),
            holds_envelopes: false,
            keeps_loops: false,
            window: pixels.into(),
            moving_tiles: self.play.as_ref().is_some_and(|p| p.map_time().is_some()),
        };
        let opacity = [100 - entities, entities].map(|v| v as f32 / 100.0);
        let [behind, in_front] = renderer.draw_game(&scene, opacity);
        show(behind);
        renderer.end_frame();
        drop(renderer);

        let names = self.tee_names();
        let presence = self.presence();
        let followed = self.play.as_ref().and_then(|p| p.follows);
        // Those who look around themselves aim at nothing.
        let is_playing = |id: &usize| {
            let play = self.play.as_ref();
            play.is_some_and(|p| p.game.pause(*id) == Pause::Plays)
        };
        let followed = followed.filter(is_playing);
        let followed_zoom = followed.map(|id| self.zoom_of(id));
        let (Some(play), Some(client)) = (&mut self.play, &self.ddnet) else {
            return;
        };
        let seconds = play.drawn.elapsed().as_secs_f32();
        play.drawn = Instant::now();
        play.statistics.frame(play.drawn);
        play.stillness.update(play.position, seconds.min(0.1));
        let group = game_group.map(|g| g.props.clone()).unwrap_or_default();
        let t = Transform {
            view: self.doc.camera.view(&group, aspect),
            window,
        };
        let [x, y, w, h] = t.view;
        let view = Rect::from_min_size(pos2(x, y), vec2(w, h));
        play.effects.shows_freezing = client.variables.is_on("cl_freeze_stars");
        play.effects
            .update(seconds, Some(&play.game.collision), view);
        let progress = play.progress();
        let others = play.others(client);
        let strengths: Vec<f32> = (0..play.game.world.cores.len())
            .map(|id| others.strength(others.are_apart(play, id)))
            .collect();
        let strength = |id: usize| strengths.get(id).copied().unwrap_or(1.0);
        play.effects.trails(&play.game, progress, strength);
        for id in 0..play.game.world.cores.len() {
            if let Some(doing) = play.doing(client, id) {
                if play.effects.tee(&doing) {
                    play.sounds.skid(doing.at);
                }
            }
        }
        let Some(play) = &self.play else { return };
        play.draw(&painter, &t, client, &presence, false);
        show(in_front);
        let mut above = self.plate_names();
        for name in &mut above {
            name.ping = self.tester_ping(name.id);
        }
        play.draw_front(&painter, &t, client, &above, &presence);
        self.draw_peers(&painter, &t, Some(play.stillness.strength));
        self.draw_edge_marks(&painter, window, &t);
        // Like in DDNet, the crosshair keeps its size and distance when zooming.
        let points = window.width() / crate::camera::screen_size(aspect)[0];
        if let Some(zoom) = followed_zoom {
            play.draw_followed_crosshair(&painter, &t, client, zoom, points);
        }
        if !play.menu && !play.is_free && !play.is_choosing() {
            let at = window.center() + (Vec2::from(client.aim()) - camera_offset(client)) * points;
            // DDNet makes the diagonal of the picture that long.
            let size = Vec2::splat(64.0 * std::f32::consts::FRAC_1_SQRT_2) * points;
            let weapon = play
                .state(play.ids[client.active()])
                .map(|s| s.tee.weapons.active);
            let part = tee::crosshair(weapon);
            play.pictures.game_sprite(&painter, part, at, size, 0.0);
        }
        // The option of Entity Client for a crosshair in the middle of the free view
        let opacity = client.variables.number("ec_cursor_opacity_spec") as f32 / 100.0;
        let rests = play.menu || play.is_choosing();
        if play.is_free && play.follows.is_none() && !rests && opacity > 0.0 {
            let size = Vec2::splat(64.0 * std::f32::consts::FRAC_1_SQRT_2) * points;
            let sprite = (tee::Sheet::Game, [0, 4, 2, 2]);
            let tint = Color32::WHITE.gamma_multiply(opacity);
            let pictures = &play.pictures;
            pictures.draw_flat(&painter, sprite, window.center(), size, 0.0, tint);
        }
        let mut inside = window;
        if play.menu {
            inside.cut_top(MENU);
        }
        play.draw_hud(&painter, inside, client, &names);
        play.draw_time(&painter, inside, client);
        // The debug information has the same numbers.
        if !self.settings.show_fps {
            let ping = play.together.as_ref().and(self.coop.as_ref());
            let ping = ping.map(|c| c.client.latency().unwrap_or_default());
            play.statistics.draw(&painter, inside, client, ping);
        }
        if play.wheel.is_open {
            let has_eyes = client.variables.is_on("cl_eye_wheel");
            let cursor = &self.mouse_cursor;
            play.wheel
                .draw(&painter, window, &play.pictures, cursor, has_eyes);
        }
        play.draw_spectator_menu(&painter, window, &names, &self.mouse_cursor);
        if let Some(play) = &mut self.play {
            let cursor = &self.mouse_cursor;
            play.bind_wheel
                .draw(&painter, window, client, cursor, seconds);
        }
        let Some(play) = &self.play else { return };
        if play.grabbed {
            ctx.set_cursor_icon(CursorIcon::None);
        }
        // Where the tee is, or the free camera
        let position = play.position;
        let tool = match play.is_free {
            true => Tool::Spectate,
            false => Tool::Play,
        };
        self.canvas.cursor = Some(Cursor {
            position: position.into(),
            target: position.into(),
            layer: None,
            tool,
            is_typing: false,
            on_dummy: self.ddnet.as_ref().is_some_and(|c| c.active() == 1),
            view: self.doc.camera.shared(None),
        });
        let menu = play.menu;
        self.show_chat(ui, window);
        if menu {
            self.play_menu(ui, window);
        }
    }

    /// The bar with buttons at the top that DDNet has as well
    fn play_menu(&mut self, ui: &mut Ui, mut window: Rect) {
        let bar = window.cut_top(MENU);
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
        // All but the slider, which gets what is left. In narrow windows, everything is smaller.
        let scale = (bar.width() / 645.0).min(1.0);
        let button = |ui: &Ui, rect, text| {
            let button = Button::new(text, Look::Normal, "");
            button.show(ui, rect, text).clicked()
        };
        let resume = button(ui, bar.cut_left(100.0 * scale), "Continue");
        bar.cut_left(5.0 * scale);
        let respawn = button(ui, bar.cut_left(100.0 * scale), "Respawn");
        bar.cut_left(5.0 * scale);
        let has_dummy = self.play.as_ref().is_some_and(|p| p.has_dummy);
        let text = match has_dummy {
            true => "Disconnect dummy",
            false => "Connect dummy",
        };
        let dummy = button(ui, bar.cut_left(120.0 * scale), text);
        bar.cut_left(15.0 * scale);
        let look = Look::selected(self.settings.entities > 0);
        let switch = Button::new("Entities", look, "").corners(Corners::Left);
        if switch
            .show(ui, bar.cut_left(60.0 * scale), "entities")
            .clicked()
        {
            self.toggle_entities();
        }
        let entities = self.settings.entities;
        let value = DragValue::new(&mut self.settings.entities)
            .range(0..=100)
            .suffix("%");
        let place = bar.cut_left(45.0 * scale);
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
        bar.cut_left(5.0 * scale);
        let leave = button(ui, bar.cut_right(100.0 * scale), "Back to editor");
        bar.cut_right(5.0 * scale);
        let settings = button(ui, bar.cut_right(80.0 * scale), "Settings");
        bar.cut_right(5.0 * scale);
        let width = bar.width().min(140.0);
        if width > 40.0 {
            let slider = Slider::new(&mut self.settings.entities, 0..=100).show_value(false);
            ui.spacing_mut().slider_width = width;
            ui.put(bar.cut_left(width), slider);
        }
        if self.settings.entities != entities {
            self.set_entities_strength(self.settings.entities as i32);
        }
        if leave {
            return self.stop_playing();
        }
        if settings {
            self.more_settings.show_testing();
        }
        if respawn {
            self.play_command("kill");
        }
        if dummy {
            self.play_action(match has_dummy {
                true => Action::DisconnectDummy,
                false => Action::ConnectDummy,
            });
        }
        if let Some(play) = &mut self.play {
            play.menu &= !(resume || respawn || dummy);
        }
    }
}

impl Play {
    fn moves_with_mouse(&self, tee: usize, active: usize, copies: bool) -> bool {
        let moves = self.resting.is_none() && !self.spectating[active];
        moves && (tee == active || copies)
    }

    /// Where a tee looks, seen from it
    fn aim(&self, client: &Client, id: usize) -> Vec2 {
        let active = client.active();
        let copies = client.variables.is_on("cl_dummy_copy_moves");
        // The mouse is newer than what the game knows.
        let aim: Vec2 = match self.own(id) {
            Some(tee) if self.moves_with_mouse(tee, active, copies) => client.aim().into(),
            _ => {
                let target = self.shown_core(id).map(|c| c.input.target);
                target.unwrap_or_default().map(|v| v as f32).into()
            }
        };
        // Whole numbers are sent to the server.
        match vec2(aim.x.trunc(), aim.y.trunc()) {
            Vec2::ZERO => vec2(1.0, 0.0),
            aim => aim,
        }
    }

    /// How a tee looks right now
    fn look(&self, client: &Client, id: usize) -> Option<tee::Look> {
        let (_, old, core, progress) = self.between(id)?;
        let state = self.state(id)?;
        let info = &state.tee;
        Some(tee::Look {
            position: self.position(id)?,
            speed: old.velocity.mix(core.velocity, progress).x,
            moved: to_egui(core.position - old.position),
            direction: self.aim(client, id).normalized(),
            frozen: info.freeze_ticks > 0 || info.deep_frozen,
            spectates: false,
            sits: self.game.pause(id) == Pause::Sits,
            weapon: info.weapons.active,
            since_shot: state.shot_age as f32 - 1.0 + progress,
            random: state.tick as usize,
            eyes: state.eyes,
            in_air: self.game.is_in_air(core),
        })
    }

    fn doing(&self, client: &Client, id: usize) -> Option<Doing> {
        let look = self.look(client, id)?;
        let core = self.shown_core(id)?;
        let tee = self.state(id)?.tee;
        Some(Doing {
            at: look.position,
            speed: to_egui(core.velocity),
            direction: core.direction,
            mirrored: look.direction.x < 0.0,
            is_frozen: look.frozen,
            is_live_frozen: tee.live_frozen,
            is_invincible: tee.invincible,
            is_ninja: look.weapon == Weapon::Ninja,
            in_air: look.in_air,
            strength: {
                let others = self.others(client);
                others.strength(others.are_apart(self, id))
            },
        })
    }

    /// The time of the race, and how long the tee stays frozen
    fn draw_time(&self, painter: &Painter, window: Rect, client: &Client) {
        let is_on = |name| client.variables.is_on(name);
        if !is_on("cl_showhud") || !is_on("cl_showhud_timer") {
            return;
        }
        let state = self.state(self.ids[client.active()]);
        let now = state.as_ref().map_or(0, |s| s.tick);
        let ticks = match state.map(|s| s.tee.race) {
            Some(Race::Started { tick }) => now - tick,
            Some(Race::Finished { ticks }) => ticks,
            _ => return,
        };
        let hundredths = ticks * 100 / TICKS_PER_SECOND;
        let (minutes, rest) = (hundredths / 6000, hundredths % 6000);
        painter.text(
            window.center_top() + vec2(0.0, 4.0),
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

    fn client(config: &'static str) -> Client {
        let read = move |name: &str| (name == "settings_ddnet.cfg").then(|| config.to_owned());
        Client::new(Box::new(read))
    }

    #[test]
    fn the_mouse_stays_in_its_limits() {
        let near = client("cl_mouse_max_distance 100\ncl_mouse_min_distance 10");
        assert_eq!(limit_aim(&near, vec2(0.0, 500.0)), vec2(0.0, 100.0));
        assert_eq!(limit_aim(&near, vec2(3.0, 0.0)), vec2(10.0, 0.0));
        assert_eq!(limit_aim(&near, vec2(30.0, 0.0)), vec2(30.0, 0.0));
        let mut follows = client("cl_mouse_followfactor 50\ncl_mouse_deadzone 100");
        assert_eq!(limit_aim(&follows, vec2(900.0, 0.0)), vec2(400.0, 0.0));
        follows.set_aim([300.0, 0.0]);
        assert_eq!(camera_offset(&follows), vec2(100.0, 0.0));
    }

    #[test]
    fn colors_are_read_as_in_ddnet() {
        assert_eq!(unpack(128), [128; 3]);
        assert_eq!(unpack(0x00ff80), [255, 1, 1]);
        assert_eq!(unpack(0x55ff80), [1, 255, 1]);
        assert_eq!(unpack(0xaaff80), [1, 1, 255]);
    }
}
