//! Shows the tees of those who test the map to the others, who go on mapping. The host sends what
//! can be seen of its game, which is shown slightly in the past to move evenly.

use crate::app::Editor;
use crate::canvas::Transform;
use crate::effects::{Doing, Effects, Order};
use crate::freeze_bar::FreezeBars;
use crate::items::{self, Colors};
use crate::name_plate::{self, Plate, Plates};
use crate::play::{Presence, TeeName, mix};
use crate::tee::{Look, Pictures};
use client::Client;
use eframe::egui::*;
use physics::{Core, HookState, SEEN_INTERVAL, Seen, SeenTee, TICKS_PER_SECOND, Weapon};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Instant;

const TICKS: f64 = TICKS_PER_SECOND as f64;
/// After this many seconds without anything new, the test is over.
const TIMEOUT: f64 = 1.0;
/// From which difference on, in seconds, the clock jumps instead of getting closer slowly
const JUMP: f64 = 0.5;
/// How many ticks it is shown in the past at most because of an uneven connection
const MAX_LATE: f64 = 15.0;

pub struct Watched {
    frames: VecDeque<Seen>,
    start: Instant,
    /// When tick 0 would have arrived
    zero: f64,
    /// When the last one has arrived
    last: f64,
    /// How many ticks later than usual something arrives sometimes
    late: f64,
    pictures: Rc<Pictures>,
    colors: Colors,
    effects: RefCell<Shown>,
}

/// The particles, and up to when they are complete
struct Shown {
    effects: Effects,
    /// In seconds
    time: f64,
    tick: i32,
}

/// What is shown right now: two pictures of the game and the time between them
struct Moment<'a> {
    old: &'a Seen,
    new: &'a Seen,
    time: f64,
}

impl Moment<'_> {
    fn progress(&self) -> f32 {
        let length = (self.new.tick - self.old.tick).max(1) as f64;
        ((self.time - self.old.tick as f64) / length).clamp(0.0, 1.0) as f32
    }

    /// How many ticks ago something happened that is `age` ticks old in the newer picture
    fn age(&self, age: i32) -> f32 {
        (age as f64 - (self.new.tick as f64 - self.time).max(0.0)) as f32
    }

    /// A tee as the drawing needs it, and where its hook is
    fn tee(&self, new: &SeenTee) -> (Core, Look, Option<Vec2>) {
        let old = self.old.tees.iter().find(|t| t.id == new.id).unwrap_or(new);
        let was_teleported = old.teleports != new.teleports;
        let progress = if was_teleported { 1.0 } else { self.progress() };
        let ticks = (self.new.tick - self.old.tick).max(1) as f32;
        let speed = old.velocity.length().max(new.velocity.length());
        let position = mix(
            old.position,
            new.position,
            progress,
            speed * 1.5 * ticks + 32.0,
        );
        let mut core = Core::new(new.position);
        core.velocity = new.velocity;
        core.direction = new.direction as i32;
        core.jumped = if new.has_jumps { 0 } else { 2 };
        if new.hook.is_some() {
            core.hook_state = HookState::Flying;
        }
        let hook = new.hook.map(|hook| {
            let old = old.hook.unwrap_or(old.position);
            mix(old, hook, progress, 200.0 * ticks)
        });
        let [x, y] = new.target.map(|v| v as f32);
        let direction = match vec2(x, y) {
            Vec2::ZERO => vec2(1.0, 0.0),
            target => target.normalized(),
        };
        let since_shot = self.age(new.shot_age);
        let look = Look {
            position,
            speed: old.velocity.mix(new.velocity, progress).x,
            moved: vec2(
                new.position.x - old.position.x,
                new.position.y - old.position.y,
            ),
            direction,
            frozen: new.is_frozen,
            spectates: false,
            sits: new.sits,
            weapon: new.weapon,
            // It is only fired after this moment.
            since_shot: if since_shot < 0.0 { 1000.0 } else { since_shot },
            random: self.new.tick as usize,
            eyes: new.eyes,
            in_air: new.in_air,
        };
        (core, look, hook)
    }
}

/// The two pictures around a time
fn moment(frames: &VecDeque<Seen>, time: f64) -> Option<Moment<'_>> {
    let new = frames.iter().position(|f| f.tick as f64 >= time);
    let new = new.unwrap_or(frames.len().checked_sub(1)?);
    let old = new.saturating_sub(1);
    Some(Moment {
        old: &frames[old],
        new: &frames[new],
        time,
    })
}

impl Watched {
    fn new(pictures: Rc<Pictures>, colors: Colors) -> Self {
        Self {
            frames: VecDeque::new(),
            start: Instant::now(),
            zero: 0.0,
            last: f64::NEG_INFINITY,
            late: 0.0,
            pictures,
            colors,
            effects: RefCell::new(Shown {
                effects: Effects::new(),
                time: 0.0,
                tick: i32::MAX,
            }),
        }
    }

    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn push(&mut self, now: f64, seen: Seen) {
        let zero = now - seen.tick as f64 / TICKS;
        let is_older = self.frames.back().is_some_and(|f| f.tick >= seen.tick);
        // Another test has started, or it was interrupted.
        if is_older || (zero - self.zero).abs() > JUMP || now - self.last > TIMEOUT {
            self.frames.clear();
            (self.zero, self.late) = (zero, 0.0);
        }
        let late = (zero - self.zero) * TICKS;
        self.late = late.max(self.late * 0.995).min(MAX_LATE);
        self.zero += (zero - self.zero) * 0.05;
        self.last = now;
        self.frames.push_back(seen);
        let time = self.time(now);
        while self.frames.get(1).is_some_and(|f| (f.tick as f64) < time) {
            self.frames.pop_front();
        }
    }

    /// The tick that is shown
    fn time(&self, now: f64) -> f64 {
        (now - self.zero) * TICKS - SEEN_INTERVAL as f64 - self.late - 0.5
    }

    fn moment(&self) -> Option<Moment<'_>> {
        let now = self.now();
        let is_over = now - self.last > TIMEOUT;
        moment(&self.frames, self.time(now)).filter(|_| !is_over)
    }

    /// Adds the particles of what has happened until now.
    fn update_effects(&self, shown: &mut Shown, moment: &Moment, t: &Transform) {
        let now = self.now();
        let [x, y, w, h] = t.view;
        let view = Rect::from_min_size(pos2(x, y), vec2(w, h));
        let seconds = (now - shown.time) as f32;
        shown.time = now;
        let effects = &mut shown.effects;
        effects.update(seconds, None, view);
        let time = moment.time.ceil() as i32;
        // After a break, or in another test, there is nothing to catch up on.
        if (time - shown.tick).unsigned_abs() > TICKS as u32 {
            shown.tick = time;
        }
        for frame in &self.frames {
            if frame.tick > shown.tick && frame.tick <= time {
                shown.tick = frame.tick;
                for event in &frame.events {
                    effects.happen(*event, None);
                }
            }
        }
        for tee in &moment.new.tees {
            let (core, look, _) = moment.tee(tee);
            effects.tee(&Doing {
                at: look.position,
                speed: vec2(core.velocity.x, core.velocity.y),
                direction: core.direction,
                mirrored: look.direction.x < 0.0,
                is_frozen: look.frozen,
                is_live_frozen: tee.is_live_frozen,
                is_invincible: tee.is_invincible,
                is_ninja: look.weapon == Weapon::Ninja,
                in_air: look.in_air,
                strength: 1.0,
            });
        }
    }

    fn draw(&self, painter: &Painter, t: &Transform, presence: &Presence) {
        let Some(moment) = self.moment() else { return };
        let shown = &mut *self.effects.borrow_mut();
        self.update_effects(shown, &moment, t);
        let effects = |order| shown.effects.draw(painter, t, &self.pictures, order);
        Order::BEHIND.into_iter().for_each(effects);
        for laser in &moment.new.lasers {
            let [from, to] = [laser.from, laser.to].map(|v| vec2(v.x, v.y));
            let age = moment.age(laser.age);
            if age >= 0.0 {
                let colors = self.colors.shot(laser.weapon);
                items::draw_beam(painter, t, from, to, colors, age, items::LASER_TIME);
                items::draw_splat(painter, t, &self.pictures, to, colors, moment.new.tick);
            }
        }
        for bullet in &moment.new.bullets {
            let at = mix(bullet.from, bullet.to, moment.progress(), f32::MAX);
            let way = vec2(bullet.to.x - bullet.from.x, bullet.to.y - bullet.from.y);
            let seconds = moment.age(bullet.age) / TICKS_PER_SECOND as f32;
            if seconds >= 0.0 {
                items::draw_bullet(painter, t, &self.pictures, bullet.weapon, at, way, seconds);
            }
        }
        let tees: Vec<_> = moment.new.tees.iter().map(|t| (t, moment.tee(t))).collect();
        for (_, (core, look, hook)) in &tees {
            if let Some(hook) = hook {
                self.pictures.draw_hook(painter, t, core, look, *hook);
            }
        }
        for (_, at) in &moment.new.spectators {
            self.pictures.draw_spectator(painter, t, vec2(at.x, at.y));
        }
        for (tee, (core, look, _)) in &tees {
            self.pictures.draw_tee(painter, t, core, look);
            let id = tee.id as usize;
            presence.draw(painter, t, &self.pictures, id, look.position);
            if let Some((picture, age)) = tee.emote {
                let age = moment.age(age);
                self.pictures
                    .draw_emoticon(painter, t, picture, age, look.position);
            }
        }
    }

    /// What must not be hidden by the map
    fn draw_front(
        &self,
        painter: &Painter,
        t: &Transform,
        client: &Client,
        names: &[TeeName],
        presence: &Presence,
    ) {
        let Some(moment) = self.moment() else { return };
        let (plates, bars) = (Plates::new(client), FreezeBars::new(client));
        let tees: Vec<_> = moment.new.tees.iter().map(|t| (t, moment.tee(t))).collect();
        for (tee, (_, look, _)) in &tees {
            let plate = Plate {
                name: names.iter().find(|n| n.id == tee.id as usize),
                keys: name_plate::keys(tee.keys.0 as i32, tee.keys.1),
                is_own: false,
                is_controlled: presence.controls(tee.id as usize),
                hook: None,
            };
            let pictures = &self.pictures;
            plates.draw(painter, t, pictures, look.position, plate);
        }
        for (id, at) in &moment.new.spectators {
            let name = names.iter().find(|n| n.id == *id as usize);
            plates.draw_spectator(painter, t, &self.pictures, vec2(at.x, at.y), name);
        }
        let effects = &self.effects.borrow().effects;
        for order in Order::FRONT {
            effects.draw(painter, t, &self.pictures, order);
        }
        for (tee, (_, look, _)) in &tees {
            bars.draw(painter, t, &self.pictures, look.position, tee.freeze);
        }
    }
}

impl Editor {
    /// Something new of the game of those who test the map
    pub fn receive_seen(&mut self, seen: Seen) {
        if self.watched.is_none() {
            let pictures = self.pictures();
            let colors = Colors::new(self.ddnet());
            self.watched = Some(Watched::new(pictures, colors));
        }
        if let Some(watched) = &mut self.watched {
            let now = watched.now();
            watched.push(now, seen);
        }
    }

    /// What is known about the test of the others while this editor does not take part
    fn watched(&self) -> Option<&Watched> {
        self.shown_coop()?;
        let watched = self.watched.as_ref()?;
        watched
            .moment()
            .is_some_and(|_| !self.doc.rest.is_together())
            .then_some(watched)
    }

    /// The tees of those who test the shared map, while this editor does not
    pub fn draw_watched(&self, painter: &Painter, t: &Transform) {
        let Some(watched) = self.watched() else {
            return;
        };
        let client = self.ddnet.as_ref();
        let shows = client.is_some_and(|c| c.variables.is_on("cl_freeze_stars"));
        watched.effects.borrow_mut().effects.shows_freezing = shows;
        watched.draw(painter, t, &self.presence());
        painter.ctx().request_repaint();
    }

    pub fn draw_watched_front(&self, painter: &Painter, t: &Transform) {
        if let Some((watched, client)) = self.watched().zip(self.ddnet.as_ref()) {
            watched.draw_front(painter, t, client, &self.colored_names(), &self.presence());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(tick: i32) -> Seen {
        Seen {
            tick,
            tees: vec![],
            bullets: vec![],
            lasers: vec![],
            spectators: vec![],
            events: vec![],
        }
    }

    #[test]
    fn a_moment_is_between_two_pictures() {
        let frames: VecDeque<_> = [10, 12, 14].map(seen).into();
        let at = |time| {
            let m = moment(&frames, time).unwrap();
            (m.old.tick, m.new.tick, m.progress())
        };
        assert_eq!(at(13.0), (12, 14, 0.5));
        assert_eq!(at(12.0), (10, 12, 1.0));
        // It stops at the first and the last one.
        assert_eq!(at(3.0), (10, 10, 0.0));
        assert_eq!(at(20.0), (12, 14, 1.0));
        assert!(moment(&VecDeque::new(), 1.0).is_none());
    }
}
