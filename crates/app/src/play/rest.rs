//! Goes back and forth between testing and editing. The game goes on in the editor, without keys,
//! where its tee can be carried around with the mouse.

use super::{MAX_TICKS, Play, Presence, TICK, TeeName};
use crate::app::Editor;
use crate::canvas::Transform;
use crate::coop::peer_color;
use crate::keybinds::Bind;
use client::{Client, Controls};
use eframe::egui::{Color32, Painter, PointerButton, Pos2, Rect, Response, pos2, vec2};
use physics::{Act, NextMap, TICKS_PER_SECOND, playable};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How much of the last movement decides how fast a tee is thrown
const SWING: Duration = Duration::from_millis(80);

/// The test of a map while it is edited
#[derive(Default)]
pub struct Rest {
    game: Option<Box<Play>>,
    /// The map for a new game, while it is read
    reading: Option<NextMap>,
    /// Where the tee has to go, as soon as there is a game
    at: Option<physics::Vec2>,
    /// Whether the mouse holds the tee, and where it was in the last moments
    is_held: bool,
    swing: VecDeque<(Instant, physics::Vec2)>,
    /// When the others heard about it for the last time
    sent: Option<Instant>,
}

impl Rest {
    /// Where the tee will continue
    pub(super) fn place(&self) -> Option<physics::Vec2> {
        let core = |play: &Play| Some(play.game.core(play.ids[0])?.position);
        self.at.or_else(|| core(self.game.as_ref()?))
    }

    pub(super) fn aim(&self) -> Option<[f32; 2]> {
        Some(self.game.as_ref()?.resting.as_ref()?.aim[0])
    }

    /// The game, if it is the one of the others
    pub(super) fn together(&mut self) -> Option<&mut Play> {
        let game = self.game.as_deref_mut();
        game.filter(|p| p.together.is_some())
    }

    /// The own tee
    pub(super) fn id(&self) -> Option<usize> {
        Some(self.game.as_ref()?.ids[0])
    }

    pub(super) fn map_time(&self) -> Option<f64> {
        self.game.as_ref()?.map_time()
    }

    pub fn is_together(&self) -> bool {
        self.game.as_ref().is_some_and(|p| p.together.is_some())
    }

    pub(super) fn take_game(&mut self) -> Option<Play> {
        self.game.take().map(|p| *p)
    }

    /// Goes on with the game of the others. A new one has no controls yet, and the numbers of
    /// shots start again.
    pub(super) fn go_on_with(&mut self, mut play: Play, is_new: bool) {
        let aim = play.resting.as_ref().map(|c| c.aim).filter(|_| !is_new);
        play.resting = Some(Controls::looking(aim.unwrap_or([[100.0, 0.0]; 2])));
        self.game = Some(Box::new(play));
    }

    /// Where the tee is held, and how fast it moves there, in units per tick
    fn carried(&self) -> Option<(physics::Vec2, physics::Vec2)> {
        let ((first, from), (_, at)) = (self.swing.front()?, self.swing.back()?);
        // The last frame can be long ago if the mouse did not move.
        let ticks = first.elapsed().as_secs_f32() * TICKS_PER_SECOND as f32;
        Some((*at, (*at - *from) * (1.0 / ticks.max(1.0))))
    }
}

impl Play {
    /// In coop, it stays part of the test of the others.
    pub(super) fn rest(mut self, controls: Controls) -> Rest {
        self.resting = Some(controls);
        self.sounds.stop();
        self.ahead.clear();
        self.states.clear();
        self.fast_input = [0.0; 2];
        self.is_outdated = true;
        self.next = Instant::now() + TICK;
        self.set_free(false);
        self.spectating = Default::default();
        Rest {
            game: Some(Box::new(self)),
            ..Rest::default()
        }
    }

    /// Continues with keys.
    fn wake(&mut self) {
        self.corrections = Default::default();
        self.is_outdated = true;
        self.menu = false;
        self.was_menu = false;
        self.grabbed = false;
    }

    /// Runs all ticks that are due, while nobody plays.
    fn go_on(&mut self, client: &mut Client, carried: Option<Act>) {
        let now = Instant::now();
        if now > self.next + TICK * MAX_TICKS {
            self.next = now;
        }
        while self.next <= now {
            self.next += TICK;
            if let Some(act) = &carried {
                self.game.act(self.ids[0], act);
            }
            let inputs = self.resting.as_ref().map(Controls::still);
            self.tick(client, inputs.unwrap_or_default());
            self.go_to_start();
        }
    }

    /// Takes the tee to where it was put, as soon as there is one.
    pub(super) fn go_to_start(&mut self) {
        let id = self.ids[0];
        if let (Some(at), true) = (self.start, self.game.tee(id).is_some()) {
            self.start = None;
            self.game.teleport_tee(id, at);
            self.before.clone_from(&self.game.world.cores);
            self.is_outdated = true;
        }
    }

    /// Only what belongs to the tees, as the editor draws the rest of the map itself
    fn draw_rest(
        &mut self,
        painter: &Painter,
        t: &Transform,
        client: &Client,
        presence: &Presence,
    ) {
        let seconds = self.drawn.elapsed().as_secs_f32();
        self.drawn = Instant::now();
        let [x, y, w, h] = t.view;
        let view = Rect::from_min_size(pos2(x, y), vec2(w, h));
        let collision = Some(&self.game.collision);
        self.effects.shows_freezing = client.variables.is_on("cl_freeze_stars");
        self.effects.update(seconds, collision.map(|c| &**c), view);
        let progress = self.progress();
        self.effects.trails(&self.game, progress, |_| 1.0);
        for id in self.tees(client) {
            if let Some(doing) = self.doing(client, id) {
                self.effects.tee(&doing);
            }
        }
        self.draw(painter, t, client, presence, true);
    }
}

impl Editor {
    /// The game of this map, with all changes that were made to the map since then
    pub(super) fn wake_game(&mut self) -> Option<Play> {
        let mut play = *self.doc.rest.game.take()?;
        play.wake();
        if play.together.is_none() {
            play.update_map(&self.doc.session, false);
        }
        Some(play)
    }

    /// Whether a right click on the map would do nothing else
    pub fn right_click_is_free(&self) -> bool {
        self.brush.is_empty()
            && self.quad_brush.is_empty()
            && self.source_brush.is_empty()
            && !self.has_canvas_menu()
    }

    /// Holding the right mouse button carries the tee, and the key for it puts the tee there.
    /// `was_free` tells whether the click had no other use before the tools have seen it.
    pub fn place_tee(&mut self, response: &Response, t: &Transform, was_free: bool, typing: bool) {
        let (clicked, is_down) = response.ctx.input(|i| {
            let p = &i.pointer;
            let clicked = p.button_pressed(PointerButton::Secondary) && !i.modifiers.any();
            (clicked, p.button_down(PointerButton::Secondary))
        });
        let starts = clicked && response.hovered() && was_free && self.right_click_is_free();
        let pressed = !typing && response.hovered() && self.pressed(Bind::TeleportToCursor);
        let rest = &mut self.doc.rest;
        let mouse = response.ctx.pointer_latest_pos().map(|m| place_at(t, m));
        if starts || pressed {
            rest.at = mouse;
        }
        let was_held = rest.is_held;
        rest.is_held = starts || was_held && is_down;
        if starts {
            rest.swing.clear();
        }
        if let Some(mouse) = mouse.filter(|_| rest.is_held || was_held) {
            let now = Instant::now();
            rest.swing.push_back((now, mouse));
            while rest.swing.len() > 2 && now - rest.swing[1].0 > SWING {
                rest.swing.pop_front();
            }
        }
        // Letting go throws it.
        self.run_rest(was_held && !is_down);
    }

    /// Whether the map is shared at the moment, so that there is only one game for all
    pub(super) fn is_in_coop(&self) -> bool {
        self.shown_coop().is_some_and(|c| c.is_connected())
    }

    /// Lets the game go on in the background.
    fn run_rest(&mut self, is_thrown: bool) {
        let rest = &self.doc.rest;
        if rest.game.is_none() && rest.at.is_none() {
            return;
        }
        self.ctx.request_repaint();
        if self.is_in_coop() && !rest.is_together() {
            self.join_test(false);
            if self.doc.rest.game.is_none() {
                return;
            }
        }
        if self.doc.rest.game.is_none() {
            // Reading a huge map takes much longer than a frame.
            let map = self.doc.session.map();
            let reading = &mut self.doc.rest.reading;
            let reading = reading.get_or_insert_with(|| NextMap::read(playable(map)));
            if reading.duration().is_none() {
                return;
            }
            let game = reading.game(super::seed());
            self.doc.rest.reading = None;
            let Some(game) = game else {
                self.notify("The map has no game layer.".into());
                self.doc.rest = Rest::default();
                return;
            };
            let play = self.play_alone(game);
            self.doc.rest.go_on_with(play, true);
        }
        self.ddnet();
        let latency = self.coop.as_ref().and_then(|c| c.client.latency());
        let rest = &mut self.doc.rest;
        let carried = rest.carried();
        let (Some(play), Some(client)) = (&mut rest.game, &mut self.ddnet) else {
            return;
        };
        let id = play.ids[0];
        let is_alive = play.game.tee(id).is_some();
        let mut act = None;
        if let Some(at) = rest.at.filter(|_| is_alive) {
            act = Some(Act::Command(format!("tc {} {}", at.x, at.y)));
            rest.at = None;
        } else if is_alive && (rest.is_held || is_thrown) {
            let carry = |(at, velocity)| Act::Carry { at, velocity };
            act = carried.map(carry);
        }
        if play.together.is_none() {
            play.update_map(&self.doc.session, false);
            play.start = rest.at.take().or(play.start);
            // Carrying takes part in every tick, and the rest happens once.
            let carries = matches!(act, Some(Act::Carry { .. })) && !is_thrown;
            if let Some(act) = act.take_if(|_| !carries) {
                play.game.act(id, &act);
                if matches!(act, Act::Command(_)) {
                    play.before.clone_from(&play.game.world.cores);
                }
            }
            return play.go_on(client, act);
        }
        // More often than once in a tick, it would not matter.
        let is_due = rest.sent.is_none_or(|s| s.elapsed() >= TICK);
        let act = act.filter(|a| is_thrown || is_due || matches!(a, Act::Command(_)));
        if act.is_some() {
            rest.sent = Some(Instant::now());
        }
        for message in play.go_on_together(client, latency, act) {
            self.send_play(message);
        }
    }

    /// What is above the tees of the others and above the own dummy
    pub(super) fn plate_names(&self) -> Vec<TeeName> {
        let own = match &self.play {
            Some(play) => Some(play.ids[1]),
            None => self.doc.rest.id().map(|id| id + 1),
        };
        let own = own.map(|id| (id, self.settings.coop_name.clone()));
        let names = self.tee_names().into_iter().chain(own);
        let names = names.map(|(id, name)| TeeName {
            id,
            // Like the names that DDNet makes up for dummies
            name: if id % 2 == 1 {
                format!("[D] {name}")
            } else {
                name
            },
            color: Color32::WHITE,
            ping: None,
        });
        names.collect()
    }

    /// The same in the colors of the cursors of the others
    pub fn colored_names(&self) -> Vec<TeeName> {
        let mut names = self.plate_names();
        let own = self.doc.rest.id();
        for name in names
            .iter_mut()
            .filter(|n| Some(n.id / 2) != own.map(|o| o / 2))
        {
            let mut testers = self.testers.iter();
            let client = testers.find(|(place, _)| *place as usize == name.id / 2);
            name.color = peer_color(client.map_or(0, |c| c.1));
        }
        names
    }

    /// Like [`Self::draw_rest`], but in front of the whole map
    pub fn draw_rest_front(&self, painter: &Painter, t: &Transform) {
        if let (Some(play), Some(client)) = (&self.doc.rest.game, &self.ddnet) {
            play.draw_front(painter, t, client, &self.colored_names(), &self.presence());
        }
    }

    pub fn draw_rest(&mut self, painter: &Painter, t: &Transform) {
        let presence = self.presence();
        if let (Some(play), Some(client)) = (&mut self.doc.rest.game, &self.ddnet) {
            play.draw_rest(painter, t, client, &presence);
        }
    }
}

fn place_at(t: &Transform, mouse: Pos2) -> physics::Vec2 {
    let [x, y] = t.world(mouse);
    physics::vec2(x.round(), y.round())
}
