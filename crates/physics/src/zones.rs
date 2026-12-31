//! What the quads in `quads.rs` do to tees, in the order of FoxNet: the solid ones, death and
//! checkpoints before everybody moves, and freeze and the ones that push after that.

use crate::core::BOX;
use crate::quads::{Placed, QuadZone};
use crate::{Core, Game, SIZE, Tee, Vec2, vec2};
use serde::{Deserialize, Serialize};

/// The parts of a tee that only these quads need
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QuadState {
    /// Inside of a quad that freezes, after the last tick
    pub(crate) in_freeze: bool,
    /// The tiles that it was on before it moved
    on_freeze: bool,
    on_unfreeze: bool,
    /// Speed from a solid quad, and in which tick. It keeps that when it leaves the quad.
    pub(crate) carried: Option<(Vec2, i32)>,
    /// The part of its movement that is not a whole number yet
    pub(crate) rest: Vec2,
}

impl QuadState {
    pub(crate) fn stands_on(&mut self, freeze: bool, unfreeze: bool) {
        (self.on_freeze, self.on_unfreeze) = (freeze, unfreeze);
    }
}

/// How close the middle of a tee can get to quads that push it
const RADIUS: f32 = SIZE * 0.55;
/// A fast tee is tested at several places on its way. Limits for the distance and the number of them
const MIN_STEP: f32 = 4.0;
const MAX_STEPS: i32 = 64;

fn lower(a: Vec2, b: Vec2) -> Vec2 {
    vec2(a.x.min(b.x), a.y.min(b.y))
}

fn higher(a: Vec2, b: Vec2) -> Vec2 {
    vec2(a.x.max(b.x), a.y.max(b.y))
}

fn put((tee, core): (&mut Tee, &mut Core), at: Vec2) {
    tee.position = at;
    core.position = at;
}

fn settle((tee, core): (&mut Tee, &mut Core)) {
    core.quantize();
    tee.position = core.position;
}

impl Game {
    /// How far the animations of the map are in milliseconds, if its quads are a part of the game.
    /// Everything has to be drawn like that then. The tick can be between two of them.
    pub fn map_time(&self, tick: f64) -> Option<f64> {
        let quads = &self.collision.quads;
        quads.exist().then(|| match quads.rules().stopped {
            true => f64::MIN,
            false => tick * 1000.0 / crate::TICKS_PER_SECOND as f64,
        })
    }

    fn alive(&self) -> Vec<usize> {
        let ids = 0..self.players.len();
        ids.filter(|id| self.tee(*id).is_some()).collect()
    }

    /// Moves the quads, and does what comes before everything else in a tick.
    pub(crate) fn tick_quads(&mut self) {
        if !self.collision.quads.exist() {
            return;
        }
        // Everything big in there is shared, so this is cheap even if somebody else has it.
        std::sync::Arc::make_mut(&mut self.collision)
            .quads
            .go_to(self.tick);
        let quads = &self.collision.quads;
        if quads.has_moving(QuadZone::Hookable) {
            for id in self.alive() {
                self.carry(id);
            }
        }
        for (id, _) in self.inside(QuadZone::Death, Some(SIZE / 3.0)) {
            if self.tee(id).is_some() {
                self.die(id);
            }
        }
        for (id, _) in self.inside(QuadZone::Checkpoint, None) {
            if self.tee(id).is_some_and(|t| !t.invincible) {
                self.go_to_checkpoint(id);
            }
        }
    }

    /// Who is in which quads of a zone, in the order of these. The size is that around the middle.
    fn inside(&self, zone: QuadZone, size: Option<f32>) -> Vec<(usize, u32)> {
        let quads = &self.collision.quads;
        if !quads.has(zone) {
            return vec![];
        }
        let mut all = vec![];
        for id in self.alive() {
            let Some(at) = self.tee(id).map(|t| t.position) else {
                continue;
            };
            let half = size.map_or(Vec2::ZERO, |s| vec2(s, s));
            let near = quads.near(zone, at - half, at + half).into_iter();
            let near = near.filter(|(_, p)| match size {
                Some(_) => p.touches_box(at, half),
                None => p.has(at),
            });
            all.extend(near.map(|(i, _)| (id, i)));
        }
        all.sort_by_key(|(id, quad)| (*quad, *id));
        all
    }

    /// What solid quads do that have moved
    fn carry(&mut self, id: usize) {
        if self.collision.quads.rules().smooth_solids {
            return self.ride(id);
        }
        let tick = self.tick;
        if self.push_out_of_solid(id) {
            return;
        }
        let collision = self.collision.clone();
        let Some((tee, core)) = self.both(id) else {
            return;
        };
        let at = tee.position;
        let below = collision.quads.below(at, SIZE);
        if let Some(quad) = below.and_then(|i| collision.quads.solid(i)) {
            tee.quads.carried = Some((vec2(quad.motion_at(at).x, 0.0), tick));
        } else if let Some((speed, _)) = tee.quads.carried.filter(|(_, t)| *t == tick - 1) {
            core.velocity += speed;
            tee.quads.carried = None;
        }
    }

    /// A solid quad that has moved into a tee takes it along, or lets it out at the other side.
    fn push_out_of_solid(&mut self, id: usize) -> bool {
        let collision = self.collision.clone();
        let Some(at) = self.tee(id).map(|t| t.position) else {
            return false;
        };
        for quad in collision.quads.moving_solid() {
            let motion = quad.motion_at(at);
            let length = motion.length();
            if length <= 0.001 || length.is_nan() || !quad.touches_box(at, BOX * 0.5) {
                continue;
            }
            let axis = motion * (1.0 / length);
            let max = (quad.max - quad.min).length() + SIZE;
            let mut best: Option<(f32, Vec2)> = None;
            for way in [axis, -axis] {
                let is_stuck = |distance: f32| collision.is_box_stuck(at + way * distance, BOX);
                let (mut distance, mut reached) = (1.0, 0.0);
                while distance <= max && is_stuck(distance) {
                    (reached, distance) = (distance, distance * 2.0);
                }
                if distance > max {
                    continue;
                }
                let (mut low, mut high) = (reached, distance);
                for _ in 0..8 {
                    let middle = (low + high) * 0.5;
                    match is_stuck(middle) {
                        true => low = middle,
                        false => high = middle,
                    }
                }
                if best.is_none_or(|(d, _)| high < d) {
                    best = Some((high, way));
                }
            }
            if let Some((distance, way)) = best {
                let tick = self.tick;
                if let Some((tee, core)) = self.both(id) {
                    tee.quads.carried = Some((way * distance, tick));
                    put((tee, core), at + way * distance);
                }
                return true;
            }
        }
        false
    }

    /// What comes after everybody has moved. `starts` has where they were before that.
    pub(crate) fn touch_quads(&mut self, mut starts: Vec<(usize, Vec2)>) {
        let quads = &self.collision.quads;
        if !quads.exist() {
            return;
        }
        let rules = quads.rules();
        let pushes = quads.has(QuadZone::Stop);
        starts.sort_by_key(|(id, _)| *id);
        starts.retain(|(id, _)| self.tee(*id).is_some());
        for zone in [QuadZone::Freeze, QuadZone::Unfreeze] {
            for (id, start) in &starts {
                let collision = self.collision.clone();
                let Some(tee) = self.tee_mut(*id) else {
                    continue;
                };
                let freezes = zone == QuadZone::Freeze;
                if freezes {
                    tee.quads.in_freeze = false;
                }
                let is_off = match freezes {
                    true => tee.quads.on_unfreeze,
                    false => tee.freeze_ticks == 0 && !tee.quads.in_freeze,
                };
                if is_off || tee.quads.on_freeze || tee.deep_frozen || tee.live_frozen {
                    continue;
                }
                let to = tee.position;
                let from = if rules.freezes_on_path { *start } else { to };
                let near = collision
                    .quads
                    .near(zone, lower(from, to), higher(from, to));
                let mut near = near.into_iter();
                let touches = near.any(|(_, p)| match rules.freezes_on_path {
                    true => p.touches_line(from, to),
                    false => p.has(to),
                });
                if !touches {
                    continue;
                }
                tee.quads.in_freeze = freezes;
                match freezes {
                    true => self.freeze(*id),
                    false => self.unfreeze(*id),
                }
            }
        }
        if pushes {
            for (id, start) in starts {
                self.sweep(id, start);
            }
        }
    }

    /// Pushes a tee out of quads, also those that it would have skipped.
    fn sweep(&mut self, id: usize, from: Vec2) {
        let Some(to) = self.tee(id).map(|t| t.position) else {
            return;
        };
        let way = to - from;
        let length = way.length();
        let mut steps = 1;
        if length > RADIUS {
            let around = vec2(RADIUS, RADIUS);
            let (min, max) = (lower(from, to) - around, higher(from, to) + around);
            let quads = &self.collision.quads;
            let near = quads.near(QuadZone::Stop, min, max).into_iter();
            let step = near.map(|(i, _)| RADIUS + quads.waist(QuadZone::Stop, i) * 0.5);
            if let Some(step) = step.reduce(f32::min) {
                let count = (length / step.max(MIN_STEP)).ceil() as i32;
                steps = count.clamp(1, MAX_STEPS);
            }
        }
        if steps <= 1 {
            return self.push_out(id);
        }
        let mut offset = Vec2::ZERO;
        for step in 1..=steps {
            let target = from + way * (step as f32 / steps as f32) + offset;
            let Some(both) = self.both(id) else { return };
            put(both, target);
            self.push_out(id);
            if let Some(tee) = self.tee(id) {
                offset += tee.position - target;
            }
        }
        if let (true, Some(both)) = (offset != Vec2::ZERO, self.both(id)) {
            settle(both);
        }
    }

    fn push_out(&mut self, id: usize) {
        let Some(at) = self.tee(id).map(|t| t.position) else {
            return;
        };
        let size = vec2(RADIUS, RADIUS);
        let collision = self.collision.clone();
        let near = collision
            .quads
            .near(QuadZone::Stop, at - size * 2.0, at + size * 2.0);
        for (i, quad) in near {
            // Every one of them can move it.
            let at = self.tee(id).map(|t| t.position);
            if at.is_some_and(|at| quad.touches_box(at, size)) {
                self.push_out_of(id, i, quad);
            }
        }
    }

    fn push_out_of(&mut self, id: usize, i: u32, quad: &Placed) {
        let collision = self.collision.clone();
        let Some((tee, core)) = self.both(id) else {
            return;
        };
        let at = tee.position;
        // Where quads are connected is no way out.
        let mut others = collision.quads.near(QuadZone::Stop, quad.min, quad.max);
        others.retain(|(other, _)| *other != i);
        let is_covered = |at: Vec2| others.iter().any(|(_, p)| p.has(at));
        let is_seam = |from: Vec2, to: Vec2, outwards: Vec2| {
            !others.is_empty()
                && [0.25, 0.5, 0.75]
                    .iter()
                    .all(|part| is_covered(from.mix(to, *part) + outwards))
        };

        let is_inside = quad
            .sides()
            .all(|(a, _, inwards)| (at - a).dot(inwards) >= 0.0);
        let mut best: Option<(f32, Vec2, Vec2)> = None;
        if is_inside {
            for (a, b, inwards) in quad.sides() {
                if is_seam(a, b, -inwards) {
                    continue;
                }
                let depth = (at - a).dot(inwards) + RADIUS;
                if best.is_none_or(|(d, ..)| depth < d) {
                    best = Some((depth, -inwards, b - a));
                }
            }
        } else {
            let mut nearest: Option<(f32, Vec2, Vec2, Vec2)> = None;
            for (a, b, inwards) in quad.sides() {
                let Some(point) = at.closest_on_line(a, b) else {
                    continue;
                };
                let distance = at.distance(point);
                if nearest.is_none_or(|(d, ..)| distance < d) {
                    nearest = Some((distance, point, inwards, b - a));
                }
            }
            if let Some((distance, point, inwards, side)) = nearest {
                if distance < RADIUS && !is_covered(point - inwards) {
                    let direction = match distance > 0.0001 {
                        true => (at - point) * (1.0 / distance),
                        false => -inwards,
                    };
                    best = Some((RADIUS - distance, direction, side));
                }
            }
        }
        let Some((depth, direction, side)) = best.filter(|(depth, ..)| *depth > 0.0) else {
            return;
        };

        let push = direction * depth;
        let mut new = at;
        let can_be_at = |at: Vec2| !collision.is_box_stuck(at, BOX);
        // As far as the walls let it
        let mut go = |by: Vec2| {
            if by == Vec2::ZERO {
                return false;
            }
            if can_be_at(new + by) {
                new += by;
                return true;
            }
            let (mut low, mut high) = (0.0, 1.0);
            for _ in 0..10 {
                let middle = (low + high) * 0.5;
                match can_be_at(new + by * middle) {
                    true => low = middle,
                    false => high = middle,
                }
            }
            new += by * low;
            low > 0.0
        };
        let moved_x = go(vec2(push.x, 0.0));
        let moved_y = go(vec2(0.0, push.y));

        let was_falling = core.velocity.y >= 0.0;
        let wanted = quad.motion_at(at).dot(direction).max(0.0);
        let speed = core.velocity.dot(direction);
        if speed < wanted {
            core.velocity += direction * (wanted - speed);
        }
        if !moved_x && push.x != 0.0 {
            core.velocity.x = 0.0;
        }
        if !moved_y && push.y != 0.0 {
            core.velocity.y = 0.0;
        }
        let is_flat = side.y.abs() / side.length() <= 0.6;
        if collision.quads.rules().stoppers_give_jump
            && direction.y <= -0.35
            && is_flat
            && moved_y
            && was_falling
        {
            (core.jumped, core.jumped_total) = (0, 0);
        }
        put((tee, core), new);
        settle((tee, core));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::quads::tests::{add_layer, envelope, quad};
    use crate::{HookState, Input, NextMap, Weapon, playable, test_map, tile};
    use ddmap::{Id, Map, Quad, Setting};

    pub(crate) fn setting(map: &mut Map, command: &str) {
        map.settings.push(Setting {
            id: Id(8000 + map.settings.len() as u64),
            command: command.as_bytes().to_vec(),
        });
    }

    /// A map with a floor at 1280 and one layer of quads, of which the last can move
    pub(crate) fn map(name: &str, mut quads: Vec<Quad>, moves: &[(i32, [f32; 3])]) -> Map {
        let mut map = test_map::map((0..50).map(|x| (x, 40, tile::SOLID)));
        setting(&mut map, "sv_moving_tiles 1");
        if !moves.is_empty() {
            map.envelopes.push(envelope(900, moves));
            quads.last_mut().unwrap().pos_env = Some(Id(900));
        }
        add_layer(&mut map, name, quads);
        map
    }

    /// With one tee, that has just spawned
    pub(crate) fn game(map: &Map, at: [f32; 2]) -> Game {
        let mut game = Game::new(map, [1, 2]).unwrap();
        game.add_spawn(vec2(at[0], at[1]));
        game.join(0);
        game.tick();
        assert!(game.tee(0).is_some());
        game
    }

    pub(crate) fn at(game: &Game) -> Vec2 {
        game.core(0).unwrap().position
    }

    pub(crate) fn run(game: &mut Game, ticks: i32) {
        (0..ticks).for_each(|_| game.tick());
    }

    #[test]
    fn a_platform_takes_a_tee_along_and_gives_it_speed() {
        let platform = || vec![quad(1, [400.0, 600.0], [200.0, 40.0])];
        let moves = [(0, [0.0; 3]), (4000, [800.0, 0.0, 0.0])];
        for name in ["QHook", "QUnHook"] {
            let map = map(name, platform(), &moves);
            let mut game = game(&map, [400.0, 560.0]);
            run(&mut game, 40);
            let start = at(&game);
            assert_eq!(start.y, 565.0, "it stands on it");
            run(&mut game, 50);
            // 4 units for each tick
            assert!((at(&game).x - start.x - 200.0).abs() <= 2.0);
            assert_eq!(at(&game).y, 565.0);
            let jump = Input {
                jump: true,
                ..Input::default()
            };
            game.set_input(0, jump);
            run(&mut game, 6);
            assert!(at(&game).y < 540.0);
            assert!(game.core(0).unwrap().velocity.x > 2.0);
        }
        // Nothing of that is there without the setting.
        let mut off = map("QHook", platform(), &moves);
        off.settings.clear();
        let mut game = game(&off, [400.0, 560.0]);
        run(&mut game, 100);
        assert_eq!(at(&game).y, 1265.0);
        assert_eq!(game.map_time(10.0), None);
    }

    #[test]
    fn a_solid_quad_pushes_who_is_in_its_way() {
        let wall = vec![quad(1, [300.0, 1200.0], [40.0, 158.0])];
        let moves = [(0, [0.0; 3]), (2000, [600.0, 0.0, 0.0])];
        let map = map("QUnHook", wall, &moves);
        let mut game = game(&map, [500.0, 1260.0]);
        for tick in 2..95 {
            game.tick();
            let front = 320.0 + 6.0 * tick as f32;
            assert!(at(&game).x + 14.0 >= front - 1.0, "{tick}");
        }
        assert!(at(&game).x > 850.0);
    }

    #[test]
    fn hooks_hold_on_to_quads_that_move() {
        let moves = [(0, [0.0; 3]), (4000, [0.0, -400.0, 0.0])];
        for (name, holds) in [("QHook", true), ("QUnHook", false)] {
            let above = vec![quad(1, [400.0, 1000.0], [200.0, 40.0])];
            let map = map(name, above, &moves);
            let mut game = game(&map, [400.0, 1260.0]);
            let hook = Input {
                hook: true,
                target: [0, -100],
                ..Input::default()
            };
            game.set_input(0, hook);
            run(&mut game, 9);
            let core = game.core(0).unwrap();
            assert_eq!(core.hook_state == HookState::Grabbed, holds, "{name}");
            if !holds {
                continue;
            }
            let hooked = core.hook_position;
            run(&mut game, 10);
            let moved = game.core(0).unwrap().hook_position - hooked;
            assert!((moved.y + 20.0).abs() <= 1.0 && moved.x == 0.0);
        }
    }

    #[test]
    fn stoppers_push_tees_out_even_fast_ones() {
        let thin = || vec![quad(1, [400.0, 800.0], [400.0, 6.0])];
        for speed in [0.0, 30.0, 90.0] {
            let map = map("QStopa", thin(), &[]);
            let mut game = game(&map, [400.0, 600.0]);
            game.world.cores[0].as_mut().unwrap().velocity.y = speed;
            run(&mut game, 100);
            assert!((at(&game).y - 782.0).abs() <= 1.0, "{speed}");
            assert_eq!(game.core(0).unwrap().velocity.y, 0.0);
        }
        // One that moves gives its speed, and a wall behind the tee stops both.
        let moves = [(0, [0.0; 3]), (1000, [0.0, -500.0, 0.0])];
        let map = map("QStopa", thin(), &moves);
        let mut game = game(&map, [400.0, 700.0]);
        run(&mut game, 25);
        assert!(game.core(0).unwrap().velocity.y < -8.0);
    }

    #[test]
    fn stoppers_only_give_a_jump_with_the_setting() {
        for gives in [false, true] {
            let mut map = map("QStopa", vec![quad(1, [400.0, 800.0], [400.0, 60.0])], &[]);
            if gives {
                setting(&mut map, "sv_qstopa_gives_dj 1");
            }
            let mut game = game(&map, [400.0, 740.0]);
            run(&mut game, 20);
            let core = game.world.cores[0].as_mut().unwrap();
            (core.jumped, core.jumped_total) = (3, 1);
            run(&mut game, 2);
            assert_eq!(game.core(0).unwrap().jumped == 0, gives);
        }
    }

    #[test]
    fn freeze_and_unfreeze_work_on_the_way() {
        let mut map = map("QFr", vec![quad(1, [400.0, 700.0], [400.0, 4.0])], &[]);
        add_layer(
            &mut map,
            "QUnFr",
            vec![quad(2, [400.0, 900.0], [400.0, 4.0])],
        );
        for skips in [false, true] {
            if skips {
                setting(&mut map, "sv_quad_freeze_path 0");
            }
            let mut game = game(&map, [400.0, 620.0]);
            game.world.cores[0].as_mut().unwrap().velocity.y = 50.0;
            let mut was_frozen = false;
            while at(&game).y < 890.0 {
                game.tick();
                was_frozen |= game.tee(0).unwrap().freeze_ticks > 0;
            }
            assert_eq!(was_frozen, !skips);
            run(&mut game, 5);
            assert_eq!(game.tee(0).unwrap().freeze_ticks, 0);
        }
    }

    #[test]
    fn death_and_checkpoints() {
        let middle = || vec![quad(1, [400.0, 700.0], [400.0, 100.0])];
        let deadly = map("QDeath", middle(), &[]);
        let mut game = super::tests::game(&deadly, [400.0, 500.0]);
        while game.tee(0).is_some() {
            game.tick();
            assert!(game.tick < 100);
        }
        // Without any checkpoint, it goes back to the spawn.
        let checkpoint = map("QCfrm", middle(), &[]);
        let mut game = super::tests::game(&checkpoint, [400.0, 500.0]);
        let mut last = at(&game).y;
        loop {
            game.tick();
            assert!(game.tick < 100);
            if at(&game).y < last {
                break;
            }
            last = at(&game).y;
        }
        assert!(at(&game).y < 510.0 && last > 600.0);
        assert_eq!(game.core(0).unwrap().teleports, 1);
        // Nobody who is invincible
        let mut game = super::tests::game(&checkpoint, [400.0, 500.0]);
        game.tee_mut(0).unwrap().invincible = true;
        run(&mut game, 100);
        assert_eq!(at(&game).y, 1265.0);
    }

    #[test]
    fn copies_have_the_same_quads() {
        let moves = [
            (0, [0.0; 3]),
            (700, [200.0, 30.0, 40.0]),
            (1900, [-90.0, 0.0, 0.0]),
        ];
        let mut full = map(
            "QHook",
            vec![quad(1, [400.0, 600.0], [300.0, 40.0])],
            &moves,
        );
        let mut slope = quad(2, [600.0, 900.0], [500.0, 60.0]);
        slope.points[1][1] -= 200 << 10;
        slope.pos_env = Some(Id(900));
        add_layer(&mut full, "QStopa", vec![slope]);
        add_layer(&mut full, "Quads", vec![quad(3, [0.0; 2], [9.0; 2])]);
        let mut a = game(&full, [400.0, 560.0]);
        a.join(1);
        run(&mut a, 13);
        let part = playable(&full);
        assert_eq!(part.layers().count(), 3);
        assert!(part == playable(&part));
        let mut b = NextMap::read(part).game([7, 7]).unwrap();
        assert!(b.load(&a.save()));
        for tick in 0..600 {
            let input = Input {
                direction: tick / 40 % 3 - 1,
                jump: tick % 30 < 5,
                hook: tick % 50 > 20,
                target: [tick % 70 - 35, -40],
                wanted_weapon: 1 + Weapon::Gun as u8,
                ..Input::default()
            };
            for game in [&mut a, &mut b] {
                game.set_input(0, input);
                game.tick();
            }
            assert_eq!(a.check(), b.check(), "{tick}");
        }
    }
}
