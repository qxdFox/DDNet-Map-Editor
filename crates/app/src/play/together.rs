//! Testing the map together with the others in coop. The host decides what happens in each tick.
//! Everybody computes it as well, and shows the own tees as they will be once the own keys have
//! arrived at the host.

use super::smoothing::{Options, Tee};
use super::to_egui;
use super::{Cores, Play};
use crate::app::Editor;
use client::{Client, TEES};
use eframe::egui::Vec2;
use physics::{Act, Game, HookState, Input, NextMap, Step, TICKS_PER_SECOND, playable};
use session::net::ToServer;
use std::collections::VecDeque;
use std::time::Instant;

const TICKS: f64 = TICKS_PER_SECOND as f64;
/// How much earlier than needed the keys are sent, in seconds, besides the margin from the
/// settings. A frame of the host and one of this editor can be in between.
const MARGIN: f64 = 0.01;
/// How close tees are that can push each other, and for how many ticks they stay predicted then
const CLOSE: f32 = 48.0;
const STAYS: i32 = 25;
/// With a worse connection the own tee does not run further ahead.
const MAX_LAG: f64 = 0.6;
/// From which difference on the clock jumps instead of getting closer slowly
const JUMP: f64 = 0.25;

/// How quickly tees glide to where they really are, and from how far away at most
const GLIDE: f32 = 15.0;
const MAX_GLIDE: f32 = 150.0;

/// The connection to the game of the others
pub struct Together {
    start: Instant,
    /// When tick 0 would have arrived, in seconds after the start
    zero: Option<f64>,
    /// How long it takes to the host and back, which changes slowly
    lag: f64,
    margin: f64,
    updated: f64,
    /// The own keys that were sent, by the tick for which they are
    inputs: VecDeque<(i32, [Input; TEES])>,
    sent: i32,
    /// When the whole game was asked for, as this one is different
    asked: Option<Instant>,
}

impl Together {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
            zero: None,
            lag: 0.0,
            margin: MARGIN,
            updated: 0.0,
            inputs: VecDeque::new(),
            sent: 0,
            asked: None,
        }
    }

    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn arrived(&mut self, tick: i32, now: f64) {
        let zero = now - tick as f64 / TICKS;
        self.zero = Some(match self.zero {
            Some(old) if (zero - old).abs() < JUMP => old + (zero - old) * 0.05,
            _ => zero,
        });
    }

    /// What time it is at the host, in ticks, as far as it has arrived here
    fn clock(&self, now: f64) -> f64 {
        self.zero.map_or(0.0, |zero| (now - zero) * TICKS)
    }

    fn update_lag(&mut self, latency: Option<u32>, now: f64) {
        let latency = latency.map_or(0.1, |l| l as f64 / 1000.0).min(MAX_LAG);
        let passed = now - std::mem::replace(&mut self.updated, now);
        match self.sent {
            0 => self.lag = latency,
            _ => self.lag += (latency - self.lag) * (passed * 2.0).min(1.0),
        }
    }

    /// The tick for which keys have to be sent now
    fn own_clock(&self, now: f64) -> f64 {
        self.clock(now) + (self.lag + self.margin) * TICKS
    }

    fn input(&self, tick: i32) -> Option<[Input; TEES]> {
        let mut inputs = self.inputs.iter().rev();
        inputs.find(|(t, _)| *t <= tick).map(|(_, input)| *input)
    }
}

/// Hides that tees were not where they were expected to be, as they glide to the right place.
#[derive(Default)]
pub(super) struct Corrections {
    /// How far each tee is drawn from where it is
    offsets: Vec<Vec2>,
    /// Where they were drawn before something has arrived from the host, and whether that was
    /// predicted
    before: Option<Vec<Option<(Vec2, bool)>>>,
}

impl Corrections {
    pub fn get(&self, id: usize) -> Vec2 {
        self.offsets.get(id).copied().unwrap_or_default()
    }
}

/// Which of the others are shown ahead of what has arrived, and how
#[derive(Default)]
pub(super) struct Antiping {
    /// Until which tick, by the id of the tee
    until: Vec<i32>,
    smooths: bool,
    /// The last tick that was tried out with keys that were really sent
    known: i32,
    /// How many ticks later than the own tee they are shown
    pub(super) less: f32,
    tees: Vec<Tee>,
    /// The tick that is smoothed, and the game as it was expected for it
    tick: i32,
    expected: Option<Game>,
    /// The game in the tick of the own tee, to show weapons early
    game: Option<Game>,
}

impl Antiping {
    /// Decides who is predicted. In mode 2 it is who affects the own tees, also through others,
    /// and in mode 3 also who is frozen.
    fn choose(&mut self, mode: i64, own: &[usize], game: &Game) {
        let count = game.world.cores.len();
        self.until.resize(count, 0);
        if mode < 2 {
            let until = if mode == 1 { i32::MAX } else { 0 };
            return self.until.fill(until);
        }
        let mut affects: Vec<_> = (0..count).map(|id| own.contains(&id)).collect();
        let are_linked = |a: usize, b: usize| {
            let (Some(x), Some(y)) = (game.core(a), game.core(b)) else {
                return false;
            };
            let hooks = |c: &physics::Core, id| {
                c.hook_state == HookState::Grabbed && c.hooked_player == Some(id)
            };
            let is_close = (x.position - y.position).length() < CLOSE;
            game.can_collide(a, b) && (is_close || hooks(x, b) || hooks(y, a))
        };
        let mut open: Vec<_> = own.to_vec();
        while let Some(a) = open.pop() {
            for b in 0..count {
                if !affects[b] && are_linked(a, b) {
                    affects[b] = true;
                    open.push(b);
                }
            }
        }
        for (id, until) in self.until.iter_mut().enumerate() {
            let is_frozen = game.tee(id).is_some_and(|t| t.freeze_ticks > 0);
            *until = (*until).min(game.tick + STAYS);
            if affects[id] || mode == 3 && is_frozen {
                *until = game.tick + STAYS;
            }
        }
    }
}

impl Play {
    /// Whether one of the others is shown as early as the own tee
    pub(super) fn predicts(&self, id: usize) -> bool {
        let until = self.antiping.until.get(id);
        self.together.is_some() && until.is_some_and(|until| *until > self.game.tick)
    }

    pub fn settings_changed(&mut self) {
        self.is_outdated = true;
    }

    /// How much of the time between the last two ticks of the own tee is over
    fn own_progress(&self) -> Option<f32> {
        let together = self.together.as_ref()?;
        let since = together.own_clock(together.now()) - together.sent as f64;
        Some(since.clamp(0.0, 1.0) as f32)
    }

    pub(super) fn smooth_position(&self, id: usize) -> Option<Vec2> {
        let is_smooth = self.antiping.smooths && self.own(id).is_none() && self.predicts(id);
        let tee = self.antiping.tees.get(id).filter(|_| is_smooth)?;
        self.game.core(id)?;
        let [old, new] = tee.shown?;
        Some(to_egui(old + (new - old) * self.own_progress()?))
    }

    /// The game as early as the own tee, if weapons are predicted
    pub(super) fn predicted_game(&self) -> Option<(&Game, f32)> {
        Some((self.antiping.game.as_ref()?, self.own_progress()?))
    }

    fn set_own_inputs(&self, game: &mut Game, tick: i32) {
        let inputs = self.together.as_ref().and_then(|t| t.input(tick));
        for (id, input) in self.ids.into_iter().zip(inputs.into_iter().flatten()) {
            game.set_input(id, input);
        }
    }

    /// Moves the smoothed tees to a tick. `predicted` is the game in it.
    fn smooth(&mut self, predicted: &Game, options: Options) {
        let tick = predicted.tick;
        let passed = tick - self.antiping.tick;
        if passed <= 0 && passed > -TICKS_PER_SECOND {
            return;
        }
        // What the last prediction says about this tick, with the own keys that came since then.
        // Then only what the others did is a surprise.
        let mut expected = self.antiping.expected.take();
        if let Some(game) = expected.as_mut().filter(|_| (1..=5).contains(&passed)) {
            while game.tick < tick {
                self.set_own_inputs(game, game.tick + 1);
                game.tick();
            }
        } else {
            expected = None;
            self.antiping.tees.iter_mut().for_each(|t| t.shown = None);
        }
        let mut tees = std::mem::take(&mut self.antiping.tees);
        tees.resize_with(self.game.world.cores.len(), Tee::default);
        for (id, tee) in tees.iter_mut().enumerate() {
            let place = |cores: &Cores| Some(cores.get(id)?.as_ref()?.position);
            let own_tick = self.game.tick;
            let games = [&self.game.world.cores].into_iter().chain(&self.ahead);
            let path = games.take((tick - own_tick).max(0) as usize + 1);
            let path: Vec<_> = path.map_while(place).collect();
            if path.is_empty() {
                *tee = Tee::default();
                continue;
            }
            let expected = expected.as_ref().and_then(|g| place(&g.world.cores));
            let collision = &self.game.collision;
            let size = physics::vec2(physics::SIZE, physics::SIZE);
            let is_stuck = |at| collision.is_box_stuck(at, size);
            tee.advance(&path, expected, options, is_stuck);
        }
        self.antiping.tees = tees;
        self.antiping.tick = tick;
        self.antiping.expected = Some(predicted.clone());
    }

    /// Remembers where the tees are drawn, before that changes.
    fn hold_tees(&mut self) {
        if self.corrections.before.is_none() {
            let count = self.game.world.cores.len();
            let shown = (0..count)
                .map(|id| Some((self.position(id)?, self.predicts(id))))
                .collect();
            self.corrections.before = Some(shown);
        }
    }

    pub(super) fn correct(&mut self, keys_changed: bool) {
        let fade = (-self.drawn.elapsed().as_secs_f32() * GLIDE).exp();
        for offset in &mut self.corrections.offsets {
            *offset *= fade;
        }
        let Some(before) = self.corrections.before.take() else {
            return;
        };
        let offset = |(id, old): (usize, Option<(Vec2, bool)>)| {
            // The own keys have to be visible at once.
            let is_late = !(keys_changed && self.own(id).is_some());
            let (old, was_predicted) = old?;
            // Antiping has its own smoothing, or none. Only getting in and out of it glides.
            if self.own(id).is_none() && self.predicts(id) && was_predicted {
                return Some(self.corrections.get(id));
            }
            let offset = old - self.exact_position(id)?;
            // Further away, it was teleported.
            (is_late && offset.length() < MAX_GLIDE).then_some(offset)
        };
        let offsets = before.into_iter().enumerate();
        self.corrections.offsets = offsets.map(|o| offset(o).unwrap_or_default()).collect();
    }

    /// Where between the last tick and the next ones the others and the own tees are, where 1 is
    /// the current tick
    pub(super) fn times(&self) -> [f32; 2] {
        let Some(together) = &self.together else {
            return [self.local_progress(); 2];
        };
        let now = together.now();
        let base = (self.game.tick - 1) as f64;
        let ahead = self.ahead.len() as f64 + 0.999;
        let others = (together.clock(now) - 1.0 - base).clamp(0.0, ahead);
        let own = (together.own_clock(now) - 1.0 - base).clamp(0.0, ahead);
        [others as f32, own as f32]
    }

    /// The own keys for the ticks until now. Returns what has to be sent.
    pub(super) fn control(
        &mut self,
        client: &mut Client,
        rests: bool,
        latency: Option<u32>,
    ) -> Vec<ToServer> {
        let Some(together) = &mut self.together else {
            return vec![];
        };
        let now = together.now();
        together.update_lag(latency, now);
        let margin = client.variables.number("cl_prediction_margin");
        together.margin = MARGIN + margin as f64 / 1000.0;
        if together.zero.is_none() {
            return vec![];
        }
        let until = together.own_clock(now) as i32;
        // After a pause it is too late for most of them.
        together.sent = together.sent.max(until - 10);
        let from = together.sent + 1;
        together.sent = together.sent.max(until);
        let known = |cores: &Cores, id: usize| Some(cores.get(id)?.as_ref()?.position);
        let last = self.ahead.last().unwrap_or(&self.game.world.cores);
        let positions = self.ids.map(|id| known(last, id));
        let mut messages = vec![];
        for tick in from..=until {
            if rests {
                client.rest();
            }
            let inputs = client.tick(positions, self.has_dummy);
            // The host goes on with the last one.
            if together.inputs.back().map(|(_, last)| *last) != Some(inputs) {
                messages.push(ToServer::PlayInput { tick, inputs });
            }
            together.inputs.push_back((tick, inputs));
        }
        messages
    }

    /// Whether keys were pressed for ticks that were not tried out yet
    pub(super) fn is_short(&self) -> bool {
        let sent = self.together.as_ref().map(|t| t.sent);
        sent.is_some_and(|sent| self.antiping.known < sent)
    }

    /// Tries out the ticks for which the own keys are already known.
    pub(super) fn catch_up(&mut self, game: &mut Game, client: &Client) {
        let Some(sent) = self.together.as_ref().map(|t| t.sent) else {
            self.antiping = Antiping::default();
            return;
        };
        self.antiping.known = sent;
        let number = |name| client.variables.number(name);
        let is_on = |name| client.variables.is_on(name);
        let antiping = is_on("cl_antiping");
        let mode = number("cl_antiping_players") * antiping as i64;
        let own = &self.ids[..if self.has_dummy { TEES } else { 1 }];
        self.antiping.choose(mode, own, game);
        let flux = is_on("ec_fast_input") && is_on("ec_fast_input_mode");
        let uncapped = is_on("ec_fast_input_others") && is_on("ec_flux_input_others_uncapped");
        self.antiping.smooths = mode > 0
            && (is_on("ec_antiping_improved") || is_on("cl_antiping_smooth"))
            && !(flux && uncapped);

        // Others can be predicted for less than the whole ping.
        let ticks = (sent - game.tick).max(0);
        let lead = self.together.as_ref().map_or(0.0, |t| t.lag + t.margin) * TICKS;
        let less = match number("cl_antiping_limit") {
            0 => lead * (100 - number("cl_antiping_percent")) as f64 / 100.0,
            limit => limit as f64 * TICKS / 1000.0,
        };
        // Between two numbers it must not change all the time.
        if (less - self.antiping.less as f64).abs() > 0.75 {
            self.antiping.less = less.round() as f32;
        }
        let less = (self.antiping.less as i32).min(ticks - 1).max(0);
        let options = Options {
            stable_direction: is_on("ec_antiping_stable_direction"),
            negative_buffer: is_on("ec_antiping_negative_buffer"),
            scale: number("ec_antiping_uncertainty_scale") as f32 / 100.0,
        };
        let smooths_at = sent - less;
        while game.tick < sent {
            self.set_own_inputs(game, game.tick + 1);
            game.tick();
            self.ahead.push(game.world.cores.clone());
            if game.tick == smooths_at && self.antiping.smooths {
                self.smooth(game, options);
            }
        }
        let weapons = antiping && is_on("cl_antiping_weapons");
        self.antiping.game = weapons.then(|| game.clone());
    }
}

impl Editor {
    /// Asks the host to take part in the test of the others.
    pub(super) fn join_test(&mut self) {
        let at = self.doc.camera.position;
        self.wants_test = true;
        let start = self.doc.rest.place().map(|p| [p.x, p.y]);
        self.send_play(ToServer::PlayJoin { at, start });
    }

    pub(super) fn send_play(&self, message: ToServer) {
        if let Some(coop) = self.coop.as_ref().filter(|c| c.is_connected()) {
            coop.client.send(message);
        }
    }

    /// The whole game has arrived, at the start or because the own one was different.
    pub fn receive_game(&mut self, place: u8, state: &[u8]) {
        if !self.wants_test {
            return;
        }
        let is_new = self.play.is_none();
        if is_new {
            if !self.is_shared(self.doc.id) {
                self.wants_test = false;
                return self.send_play(ToServer::PlayLeave);
            }
            self.start_play(None);
        }
        let Some(play) = &mut self.play else { return };
        if play.together.is_none() && !is_new {
            return;
        }
        let ids = [place as usize * 2, place as usize * 2 + 1];
        play.ids = ids;
        play.update_map(&self.doc.session, true);
        let fits = play.game.load(state);
        let together = play.together.get_or_insert_with(Together::new);
        // Otherwise the map is not the same yet, and the next check tells when it is.
        together.asked = None;
        if fits {
            play.before.clone_from(&play.game.world.cores);
        }
        if is_new {
            let now = together.now();
            together.arrived(play.game.tick, now);
            play.ahead.clear();
        }
    }

    /// The current map gets into the game in this tick, for everybody at the same time.
    pub fn receive_game_map(&mut self, tick: i32) {
        let Some(play) = self.play.as_mut().filter(|p| p.together.is_some()) else {
            return;
        };
        let map = playable(&self.doc.session.confirmed());
        play.game.change_map_at(tick, NextMap::read(map));
        play.is_outdated = true;
    }

    /// Plays the next tick as the host has decided.
    pub fn receive_step(&mut self, step: &Step) {
        let (Some(play), Some(client)) = (&mut self.play, &mut self.ddnet) else {
            return;
        };
        let Some(together) = &mut play.together else {
            return;
        };
        let now = together.now();
        if step.tick <= play.game.tick {
            return;
        }
        together.arrived(step.tick, now);
        play.hold_tees();
        let Some(together) = &mut play.together else {
            return;
        };
        while together.inputs.len() > 1 && together.inputs[1].0 <= step.tick {
            together.inputs.pop_front();
        }
        for (id, act) in &step.acts {
            if *id as usize == play.ids[1] && matches!(act, Act::Join | Act::Leave) {
                play.dummy_changed(client, *act == Act::Join);
            }
        }
        let own = play.ids;
        let mut answers = vec![];
        play.run_tick(client, |game| answers = game.step(step));
        play.antiping
            .tees
            .resize_with(play.game.world.cores.len(), Tee::default);
        for (tee, core) in play.antiping.tees.iter_mut().zip(&play.game.world.cores) {
            match core {
                Some(core) => tee.record(step.tick, core.position),
                None => *tee = Tee::default(),
            }
        }
        let waits = |t: &Together| t.asked.is_some_and(|a| a.elapsed().as_secs() < 2);
        let mut asks = false;
        if let Some(together) = &mut play.together {
            let is_same = step.check.is_none_or(|check| check == play.game.check());
            if !is_same && !waits(together) {
                together.asked = Some(Instant::now());
                asks = true;
            }
        }
        play.is_outdated = true;
        if asks {
            self.send_play(ToServer::PlayLost);
        }
        for (id, answer) in answers {
            if own.contains(&id) {
                self.answer(answer);
            }
        }
    }

    /// Goes on alone when the connection is lost or the host cannot go on.
    pub fn end_together(&mut self) {
        self.wants_test = false;
        self.testers.clear();
        let Some(play) = self.play.as_mut().filter(|p| p.together.is_some()) else {
            return;
        };
        play.together = None;
        play.next = Instant::now();
        for id in 0..play.game.world.cores.len() {
            if !play.ids.contains(&id) {
                play.game.leave(id);
            }
        }
        play.is_outdated = true;
        self.chat.note("You are testing alone now".into());
    }

    /// Who tests the map together, by their place
    pub fn receive_testers(&mut self, testers: Vec<(u8, u32)>) {
        let own = self.coop.as_ref().and_then(|c| c.own_id());
        let is_new = |(_, client): &&(u8, u32)| {
            Some(*client) != own && !self.testers.iter().any(|(_, c)| c == client)
        };
        let new: Vec<_> = testers.iter().filter(is_new).map(|t| t.1).collect();
        let in_test = own.is_some_and(|own| testers.iter().any(|(_, c)| *c == own));
        let was_in = own.is_some_and(|own| self.testers.iter().any(|(_, c)| *c == own));
        self.testers = testers;
        for client in new {
            if let Some(name) = self.peer_name(client) {
                self.chat.note(format!("{name} is testing the map"));
            }
        }
        if was_in && !in_test {
            self.end_together();
        }
    }

    fn peer_name(&self, client: u32) -> Option<&str> {
        let peer = self.coop.as_ref()?.peers.get(&client)?;
        Some(&peer.name)
    }

    /// The names of the others in the test, by the ids of their tees
    pub fn tee_names(&self) -> Vec<(usize, String)> {
        let testers = self.testers.iter();
        let names = testers.filter_map(|(place, client)| {
            let name = self.peer_name(*client)?;
            let id = *place as usize * 2;
            Some([(id, name.to_owned()), (id + 1, name.to_owned())])
        });
        names.flatten().collect()
    }
}

/// Where somebody is whose name starts like that
pub(super) fn find_player(names: &[(usize, String)], text: &str) -> Option<usize> {
    let text = text.trim().to_lowercase();
    let fits = |(_, name): &&(usize, String)| name.to_lowercase().starts_with(&text);
    names.iter().find(fits).map(|(id, _)| *id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_follows_the_host_and_ignores_uneven_arrivals() {
        let mut together = Together::new();
        for tick in 100..1100 {
            let late = if tick % 7 == 0 { 0.03 } else { 0.0 };
            together.arrived(tick, tick as f64 / TICKS + 5.0 + late);
        }
        let now = 1100.0 / TICKS + 5.0;
        assert!((together.clock(now) - 1100.0).abs() < 1.0);
        // The keys for a tick are sent early enough to arrive before it.
        together.update_lag(Some(100), now);
        assert!(together.own_clock(now) >= together.clock(now) + 5.0);
        // After a pause it does not take long to be right again.
        together.arrived(1101, now + 2.0);
        assert!((together.clock(now + 2.0) - 1101.0).abs() < 0.1);
    }

    #[test]
    fn antiping_can_be_only_for_those_who_affect_the_own_tee() {
        let mut game = Game::new(&ddmap::Map::default_map(), [1, 2]).unwrap();
        game.add_spawn(physics::vec2(300.0, 300.0));
        for id in 0..4 {
            game.act(id, &Act::Join);
        }
        for _ in 0..100 {
            game.tick();
        }
        for id in 0..4 {
            let core = game.world.cores[id].as_mut().unwrap();
            // The first three stand next to each other.
            let x = if id == 3 {
                900.0
            } else {
                300.0 + 40.0 * id as f32
            };
            core.position = physics::vec2(x, 300.0);
        }
        let mut antiping = Antiping::default();
        let mut chosen = |mode| {
            antiping.choose(mode, &[0], &game);
            let until = antiping.until.iter();
            until.map(|until| *until > game.tick).collect::<Vec<_>>()
        };
        assert_eq!(chosen(0), [false; 4]);
        assert_eq!(chosen(1), [true; 4]);
        assert!(!chosen(0)[1]);
        assert_eq!(chosen(2)[1..], [true, true, false]);
    }

    #[test]
    fn players_are_found_by_the_start_of_their_name() {
        let names = [(0, "Alice".to_owned()), (2, "bob".to_owned())];
        assert_eq!(find_player(&names, " B"), Some(2));
        assert_eq!(find_player(&names, "carol"), None);
    }
}
