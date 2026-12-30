//! Goes back and forth between testing and editing. The game waits where it was left, and its tee
//! can be put somewhere else in the editor.

use super::Play;
use crate::app::Editor;
use crate::canvas::Transform;
use crate::keybinds::Bind;
use crate::tee;
use client::TEES;
use eframe::egui::{Painter, PointerButton, Response, Vec2, vec2};
use physics::{Core, Eyes, Weapon, vec2 as point};
use std::time::Instant;

/// The test of a map while it is edited
#[derive(Default)]
pub struct Rest {
    game: Option<Box<Play>>,
    /// Where the tee will be, if that is not where the game has it
    at: Option<physics::Vec2>,
}

impl Rest {
    pub(super) fn at(place: Vec2) -> Self {
        let at = Some(point(place.x, place.y));
        Self { game: None, at }
    }

    /// Where the tee will continue
    pub(super) fn place(&self) -> Option<physics::Vec2> {
        let core = |play: &Play| Some(play.game.core(play.ids[0])?.position);
        self.at.or_else(|| core(self.game.as_ref()?))
    }

    /// The tees with whether they are frozen and what they hold
    fn tees(&self) -> Vec<(physics::Vec2, bool, Weapon)> {
        let own = |tee: usize| {
            let play = self.game.as_ref()?;
            let id = play.ids[tee];
            let (info, core) = play.game.tee(id).zip(play.game.core(id))?;
            let is_frozen = info.freeze_ticks > 0 || info.deep_frozen;
            Some((core.position, is_frozen, info.weapons.active))
        };
        let mut tees: Vec<_> = (0..TEES).rev().filter_map(own).collect();
        if let Some(at) = self.at {
            // The player is the last one, as it is in front of the dummy.
            if own(0).is_some() {
                tees.pop();
            }
            tees.push((at, false, Weapon::Gun));
        }
        tees
    }
}

impl Play {
    /// Leaves the game as it is until [`Self::wake`]. In coop it goes on without this tee.
    pub(super) fn rest(mut self) -> Rest {
        if self.together.is_some() {
            let at = self.position(self.ids[0]);
            return at.map(Rest::at).unwrap_or_default();
        }
        self.ahead.clear();
        let (game, at) = (Some(Box::new(self)), None);
        Rest { game, at }
    }

    /// Continues with the time of now.
    fn wake(&mut self) {
        let now = Instant::now();
        (self.next, self.drawn) = (now, now);
        self.before.clone_from(&self.game.world.cores);
        self.corrections = Default::default();
        self.is_outdated = true;
        self.menu = false;
        self.grabbed = false;
        self.set_free(false);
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
}

impl Editor {
    /// The game that waits for this map, with all changes that were made to the map since then
    pub(super) fn wake_game(&mut self) -> Option<Play> {
        let mut play = *self.doc.rest.game.take()?;
        play.start = self.doc.rest.at.take();
        play.wake();
        play.update_map(&self.doc.session, true);
        play.go_to_start();
        Some(play)
    }

    /// Whether a right click on the map would do nothing else
    pub fn right_click_is_free(&self) -> bool {
        self.brush.is_empty()
            && self.quad_brush.is_empty()
            && self.source_brush.is_empty()
            && !self.has_canvas_menu()
    }

    /// A right click or the key for it puts the tee there. `was_free` tells whether the click had
    /// no other use before the tools have seen it.
    pub fn place_tee(&mut self, response: &Response, t: &Transform, was_free: bool, typing: bool) {
        let ctx = &response.ctx;
        let clicked =
            ctx.input(|i| i.pointer.button_pressed(PointerButton::Secondary) && !i.modifiers.any());
        let clicked = clicked && was_free && self.right_click_is_free();
        let pressed = !typing && self.pressed(Bind::TeleportToCursor);
        let mouse = ctx.pointer_latest_pos().filter(|_| response.hovered());
        if let (Some(mouse), true) = (mouse, clicked || pressed) {
            let [x, y] = t.world(mouse);
            self.doc.rest.at = Some(point(x.round(), y.round()));
        }
    }

    /// The tee that will continue there
    pub fn draw_rest(&mut self, painter: &Painter, t: &Transform) {
        let tees = self.doc.rest.tees();
        if tees.is_empty() {
            return;
        }
        let pictures = self.pictures();
        for (at, frozen, weapon) in tees {
            let look = tee::Look {
                position: vec2(at.x, at.y),
                speed: 0.0,
                moved: Vec2::ZERO,
                direction: vec2(1.0, 0.0),
                frozen,
                weapon,
                since_shot: 1000.0,
                random: 0,
                eyes: Eyes::Normal,
                in_air: false,
            };
            pictures.draw_tee(painter, t, &Core::new(at), &look);
        }
    }
}
