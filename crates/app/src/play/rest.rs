//! Goes back and forth between testing and editing. The game goes on in the editor, without keys,
//! where its tee can be carried around with the mouse.

use super::{MAX_TICKS, Play, TICK, early};
use crate::app::Editor;
use crate::canvas::Transform;
use crate::effects::Order;
use crate::freeze_bar::FreezeBars;
use crate::keybinds::Bind;
use client::{Client, Controls};
use eframe::egui::{Painter, PointerButton, Pos2, Rect, Response, pos2, vec2};
use std::time::Instant;

/// The test of a map while it is edited
#[derive(Default)]
pub struct Rest {
    game: Option<Box<Play>>,
    /// Where the tee has to go, as soon as there is a game
    at: Option<physics::Vec2>,
    /// Where it looks, if it needs a new game
    aim: Option<[f32; 2]>,
    /// Whether the mouse holds the tee
    is_held: bool,
}

impl Rest {
    /// Where the tee will continue
    pub(super) fn place(&self) -> Option<physics::Vec2> {
        let core = |play: &Play| Some(play.game.core(play.ids[0])?.position);
        self.at.or_else(|| core(self.game.as_ref()?))
    }

    pub(super) fn aim(&self) -> Option<[f32; 2]> {
        let resting = |play: &Play| Some(play.resting.as_ref()?.aim[0]);
        self.aim.or_else(|| resting(self.game.as_ref()?))
    }
}

impl Play {
    /// In coop, the others go on without this tee, so that it needs another game.
    pub(super) fn rest(mut self, controls: Controls) -> Rest {
        if self.together.is_some() {
            let at = self.state(self.ids[0]).map(|s| s.tee.position);
            return Rest {
                at,
                aim: Some(controls.aim[0]),
                ..Rest::default()
            };
        }
        self.resting = Some(controls);
        self.sounds.stop();
        self.ahead.clear();
        self.states.clear();
        self.next = Instant::now() + TICK;
        self.set_free(false);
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
    fn go_on(&mut self, client: &mut Client, held_at: Option<physics::Vec2>) {
        let now = Instant::now();
        if now > self.next + TICK * MAX_TICKS {
            self.next = now;
        }
        while self.next <= now {
            self.next += TICK;
            let inputs = self.resting.as_ref().map(Controls::still);
            self.tick(client, inputs.unwrap_or_default());
            self.go_to_start();
            if let Some(at) = held_at {
                self.game.teleport_tee(self.ids[0], at);
            }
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
    fn draw_rest(&mut self, painter: &Painter, t: &Transform, client: &Client) {
        let seconds = self.drawn.elapsed().as_secs_f32();
        self.drawn = Instant::now();
        let [x, y, w, h] = t.view;
        let view = Rect::from_min_size(pos2(x, y), vec2(w, h));
        let collision = Some(&self.game.collision);
        self.effects.shows_freezing = client.variables.is_on("cl_freeze_stars");
        self.effects.update(seconds, collision.map(|c| &**c), view);
        for id in self.ids {
            if let Some(doing) = self.doing(client, id) {
                self.effects.tee(&doing);
            }
        }
        let draw = |order| self.effects.draw(painter, t, &self.pictures, order);
        Order::BEHIND.into_iter().for_each(draw);
        let bars = FreezeBars::new(client);
        for id in self.tees(client) {
            let core = self.shown_core(id).cloned();
            if let Some((core, look)) = core.zip(self.look(client, id)) {
                self.pictures.draw_tee(painter, t, &core, &look);
                let freeze = self.state(id).and_then(|s: early::State| s.freeze);
                bars.draw(painter, t, &self.pictures, look.position, freeze);
            }
        }
        Order::FRONT.into_iter().for_each(draw);
    }
}

impl Editor {
    /// The game of this map, with all changes that were made to the map since then
    pub(super) fn wake_game(&mut self) -> Option<Play> {
        let mut play = *self.doc.rest.game.take()?;
        play.wake();
        play.update_map(&self.doc.session, true);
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
        rest.is_held = starts || rest.is_held && is_down;
        if rest.is_held || pressed {
            if let Some(mouse) = response.ctx.pointer_latest_pos() {
                rest.at = Some(place_at(t, mouse));
            }
        }
        self.run_rest();
    }

    /// Lets the game go on in the background.
    fn run_rest(&mut self) {
        if self.doc.rest.game.is_none() {
            if self.doc.rest.at.is_none() {
                return;
            }
            let game = self.new_play();
            if game.is_none() {
                self.doc.rest = Rest::default();
            }
            let aim = self.doc.rest.aim;
            self.doc.rest.game = game.map(|mut game| {
                let controls = game.resting.insert(Controls::default());
                controls.aim[0] = aim.unwrap_or(controls.aim[0]);
                Box::new(game)
            });
        }
        self.ddnet();
        let rest = &mut self.doc.rest;
        let (Some(play), Some(client)) = (&mut rest.game, &mut self.ddnet) else {
            return;
        };
        play.update_map(&self.doc.session, false);
        if let Some(at) = rest.at.take() {
            match play.game.tee(play.ids[0]) {
                Some(_) => {
                    play.game.teleport_tee(play.ids[0], at);
                    play.before.clone_from(&play.game.world.cores);
                }
                None => play.start = Some(at),
            }
        }
        let place = play.game.core(play.ids[0]).map(|c| c.position);
        play.go_on(client, place.filter(|_| rest.is_held));
        self.ctx.request_repaint();
    }

    pub fn draw_rest(&mut self, painter: &Painter, t: &Transform) {
        if let (Some(play), Some(client)) = (&mut self.doc.rest.game, &self.ddnet) {
            play.draw_rest(painter, t, client);
        }
    }
}

fn place_at(t: &Transform, mouse: Pos2) -> physics::Vec2 {
    let [x, y] = t.world(mouse);
    physics::vec2(x.round(), y.round())
}
