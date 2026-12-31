//! Better physics for solid quads that move, for maps with `sv_quad_solid_smooth 1`. Without it they
//! stay as they always were on FoxNet, as maps can depend on that.
//!
//! A tee takes part in the whole movement of what it stands on, walks up and down slopes, and is
//! pushed to the side where it was, but never through tiles. FoxNet has the same code in
//! `quad_solids.cpp`. Everything is tested at whole numbers, where tees are after each tick, so
//! rounding never puts them into a quad.

use crate::collision::Solid;
use crate::core::BOX;
use crate::quads::{Placed, QuadZone};
use crate::{Collision, Game, SIZE, Vec2, vec2};

/// How far up or down a step to the side can lead, and how much of that in one tick, for each unit
const STEP: i32 = 2;
const CLIMB: f32 = 1.2;
/// Surfaces that are steeper than those a tee can climb. This is how much they look up.
const STEEP: f32 = 0.62;
/// Pushing a tee to one side can bring it into the next quad.
const MAX_PUSHES: usize = 4;

fn up(distance: i32) -> Vec2 {
    vec2(0.0, -distance as f32)
}

/// How far a box is away from a quad in a direction. It is negative if they overlap.
fn gap(points: [Vec2; 4], at: Vec2, half: Vec2, direction: Vec2) -> f32 {
    let end = points.iter().map(|p| p.dot(direction));
    let end = end.fold(f32::MIN, f32::max);
    at.dot(direction) - direction.x.abs() * half.x - direction.y.abs() * half.y - end
}

impl Placed {
    fn corners(&self) -> [Vec2; 4] {
        [0, 1, 2, 3].map(|i| self.points[i])
    }

    /// All ways out of it for a box, with how far that is now, and how far away it was in that
    /// direction before the quad moved
    fn ways_out(&self, at: Vec2, half: Vec2) -> Vec<(Vec2, f32, f32)> {
        let now = self.corners();
        let before = now.map(|p| self.before(p));
        let flat = [(0.0, -1.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0)].map(|(x, y)| vec2(x, y));
        let flat = flat.map(|direction| (direction, direction));
        let sides = self.sides().map(|(from, to, inwards)| {
            let side = self.before(to) - self.before(from);
            (-inwards, vec2(side.y, -side.x).normalize())
        });
        let all = flat.into_iter().chain(sides);
        all.map(|(direction, old)| {
            let depth = -gap(now, at, half, direction);
            (direction, depth, gap(before, at, half, old))
        })
        .collect()
    }

    /// Which way the surface looks that a box has hit
    fn normal(&self, at: Vec2, half: Vec2) -> Vec2 {
        let ways = self.ways_out(at, half).into_iter();
        let closest = ways.reduce(|a, b| if b.1 < a.1 { b } else { a });
        closest.map_or(up(1), |(direction, ..)| direction)
    }
}

impl Collision {
    fn hits_tiles(&self, at: Vec2, size: Vec2) -> bool {
        let half = size * 0.5;
        let corners = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)];
        let corners = corners.map(|(x, y)| at + vec2(half.x * x, half.y * y));
        corners.iter().any(|at| self.is_solid_tile(*at))
    }

    /// Goes there unless there is a tile in between.
    fn can_go(&self, from: Vec2, to: Vec2, size: Vec2) -> bool {
        let steps = (from.distance(to) / 8.0).ceil().max(1.0) as i32;
        let mut parts = (1..=steps).map(|i| from.mix(to, i as f32 / steps as f32));
        parts.all(|at| !self.hits_tiles(at, size))
    }

    /// `move_box` for these physics. What carries a tee has already done that.
    pub(crate) fn move_box_smoothly(
        &self,
        at: &mut Vec2,
        velocity: &mut Vec2,
        size: Vec2,
        elasticity: Vec2,
    ) -> bool {
        let distance = velocity.length();
        if distance <= 0.00001 || distance.is_nan() {
            return false;
        }
        let mut grounded = false;
        let mut stands = velocity.y >= 0.0 && self.is_box_stuck(*at - up(STEP), size);
        let mut climb = velocity.x.abs() * CLIMB + STEP as f32;
        let steps = distance as i32;
        let fraction = 1.0 / (steps + 1) as f32;
        let elasticity = vec2(elasticity.x.clamp(-1.0, 1.0), elasticity.y.clamp(-1.0, 1.0));
        for _ in 0..=steps {
            if *velocity == Vec2::ZERO {
                break;
            }
            let old = *at;
            let mut new = old + *velocity * fraction;
            if new == old {
                break;
            }
            if let Some(hit) = self.stops_box(new, size) {
                let mut below = self.stops_box(vec2(old.x, new.y), size);
                let mut beside = self.stops_box(vec2(new.x, old.y), size);
                if below.is_none() && beside.is_none() {
                    (below, beside) = (Some(hit), Some(hit));
                }
                let mut is_sliding = false;
                if let Some(below) = below {
                    let slide = match below {
                        Solid::Quad(i) if velocity.y > 0.0 => self.slide(i, old, new.y, size),
                        _ => None,
                    };
                    if let Some(place) = slide {
                        new = place;
                        is_sliding = true;
                    } else {
                        let bounces = elasticity.y > 0.0 || matches!(below, Solid::Quad(_));
                        grounded |= bounces && velocity.y > 0.0;
                        stands |= velocity.y > 0.0;
                        new.y = old.y;
                        velocity.y *= -elasticity.y;
                    }
                }
                if let (Some(beside), false) = (beside, is_sliding) {
                    let is_quad = matches!(beside, Solid::Quad(_));
                    let start = vec2(new.x, old.rounded().y);
                    let step = (1..=STEP).find(|i| {
                        let is_free = !self.is_box_stuck(start + up(*i), size);
                        is_quad && stands && *i as f32 <= climb && is_free
                    });
                    if let Some(step) = step {
                        climb -= step as f32;
                        new = start + up(step);
                    } else {
                        new.x = old.x;
                        velocity.x *= -elasticity.x;
                    }
                }
            } else if stands && velocity.x != 0.0 && velocity.y >= 0.0 {
                // Follows a slope down.
                let start = vec2(new.x, new.rounded().y);
                let is_ground = |i: &i32| self.is_box_stuck(start - up(*i), size);
                let step = (1..=STEP + 1).find(is_ground);
                if let Some(step) = step {
                    new = start - up(step - 1);
                    velocity.y = 0.0;
                } else {
                    stands = false;
                }
            }
            *at = new;
        }
        grounded
    }

    /// Where a box goes that falls on something that is too steep to stand on
    fn slide(&self, quad: u32, from: Vec2, y: f32, size: Vec2) -> Option<Vec2> {
        let normal = self.quads.solid(quad)?.normal(vec2(from.x, y), size * 0.5);
        if normal.y >= 0.0 || normal.y <= -STEEP {
            return None;
        }
        let side = normal.x.signum();
        let distance = (y - from.y) * (normal.y / normal.x).abs();
        let mut ways = [distance, 1.0].into_iter();
        let to = |distance: f32| vec2(from.x + side * distance, y);
        ways.find(|d| !self.is_box_stuck(to(*d), size)).map(to)
    }
}

impl Game {
    /// Moves a tee with what it stands on, and out of the way of solid quads.
    pub(crate) fn ride(&mut self, id: usize) {
        let collision = self.collision.clone();
        let tick = self.tick;
        let Some((tee, core)) = self.both(id) else {
            return;
        };
        let start = tee.position;
        let mut at = start;
        let mut carried = None;
        let ridden = collision.quads.below_before(at, SIZE);
        if let Some(quad) = ridden.and_then(|i| collision.quads.solid(i)) {
            let motion = quad.motion_at(at + vec2(0.0, SIZE * 0.5));
            let wanted = motion + tee.quads.rest;
            let step = wanted.rounded();
            tee.quads.rest = wanted - step;
            for part in [vec2(0.0, step.y), vec2(step.x, 0.0)] {
                let count = part.length() as i32;
                let one = part * (1.0 / count.max(1) as f32);
                for _ in 0..count {
                    if collision.hits_tiles(at + one, BOX) {
                        tee.quads.rest = Vec2::ZERO;
                        break;
                    }
                    at += one;
                }
            }
            // Who falls with it does not get faster by leaving it.
            carried = Some(vec2(motion.x, motion.y.min(0.0)));
        } else {
            tee.quads.rest = Vec2::ZERO;
        }

        let half = BOX * 0.5;
        for _ in 0..MAX_PUSHES {
            let near = collision
                .quads
                .near(QuadZone::Hookable, at - half, at + half);
            let hit = near.into_iter().find(|(_, quad)| {
                let has_moved = at != start || quad.motion_at(at) != Vec2::ZERO;
                has_moved && quad.touches_box(at, half)
            });
            let Some((i, quad)) = hit else { break };
            let Some((to, direction)) = collision.way_out(quad, at) else {
                break;
            };
            at = to;
            if ridden != Some(i) {
                let speed = quad.motion_at(at).dot(direction).max(0.0);
                carried = Some(direction * speed);
            }
        }

        if at != start {
            tee.position = at;
            core.position = at;
        }
        match (carried, tee.quads.carried) {
            (Some(speed), _) => tee.quads.carried = Some((speed, tick)),
            (None, Some((speed, last))) if last == tick - 1 => {
                core.velocity += speed;
                tee.quads.carried = None;
            }
            _ => {}
        }
    }
}

impl Collision {
    /// Where a tee has to go that a quad has moved into: to the side where it was, or if there are
    /// tiles, the shortest other way.
    fn way_out(&self, quad: &Placed, at: Vec2) -> Option<(Vec2, Vec2)> {
        let half = BOX * 0.5;
        let mut ways = quad.ways_out(at, half);
        let outside = ways.iter().map(|w| w.2).fold(f32::MIN, f32::max);
        ways.sort_by(|a, b| a.1.total_cmp(&b.1));
        if outside >= -1.0 {
            let first = ways.iter().position(|w| w.2 == outside)?;
            ways[..=first].rotate_right(1);
        }
        ways.into_iter().find_map(|(direction, depth, _)| {
            let mut places = (0..=6).map(|i| {
                let distance = depth.max(0.0) + i as f32 * 0.5;
                (at + direction * distance).rounded()
            });
            let to = places.find(|to| !quad.touches_box(*to, half))?;
            self.can_go(at, to, BOX).then_some((to, direction))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quads::tests::quad;
    use crate::zones::tests::{at, game, map, run, setting};
    use crate::{Input, tile};
    use ddmap::{LayerContent, Map, Quad};

    fn smooth(name: &str, quads: Vec<Quad>, moves: &[(i32, [f32; 3])]) -> Map {
        let mut map = map(name, quads, moves);
        setting(&mut map, "sv_quad_solid_smooth 1");
        map
    }

    fn walks(direction: i32) -> Input {
        Input {
            direction,
            ..Input::default()
        }
    }

    /// Higher on the right by this much
    fn slope(height: i32) -> Quad {
        let mut slope = quad(1, [800.0, 1000.0], [600.0, 40.0]);
        for i in [1, 3] {
            slope.points[i][1] -= height << 10;
        }
        slope
    }

    #[test]
    fn a_platform_takes_a_tee_along_in_every_direction() {
        for [x, y] in [
            [600.0, 450.0],
            [600.0, -450.0],
            [-300.0, 200.0],
            [0.0, 600.0],
        ] {
            let platform = vec![quad(1, [700.0, 700.0], [200.0, 40.0])];
            let map = smooth("QHook", platform, &[(0, [0.0; 3]), (3000, [x, y, 0.0])]);
            let mut game = game(&map, [700.0, 660.0]);
            run(&mut game, 25);
            let start = at(&game);
            for tick in 1..=120 {
                game.tick();
                let expected = start + vec2(x, y) * (tick as f32 / 150.0);
                assert!((at(&game) - expected).length() <= 1.5, "{x} {y} {tick}");
                assert!(game.collision.is_on_ground(at(&game), SIZE));
            }
        }
    }

    #[test]
    fn tees_walk_up_and_down_slopes_but_not_walls() {
        for (height, climbs) in [(60, true), (200, true), (500, true), (1500, false)] {
            let map = smooth("QUnHook", vec![slope(height)], &[]);
            let mut game = game(&map, [600.0, 940.0 - height as f32 / 6.0]);
            run(&mut game, 15);
            let start = at(&game);
            game.set_input(0, walks(1));
            run(&mut game, 30);
            let top = at(&game);
            assert_eq!(top.x - start.x > 250.0 && top.y < start.y, climbs);
            if !climbs {
                continue;
            }
            game.set_input(0, walks(-1));
            for _ in 0..25 {
                game.tick();
                assert!(game.collision.is_on_ground(at(&game), SIZE), "{height}");
            }
            assert!(at(&game).x < top.x - 150.0);
        }
    }

    #[test]
    fn nobody_is_pushed_through_tiles() {
        // Down onto the floor, and against a wall
        for moves in [[0.0, 700.0, 0.0], [700.0, 0.0, 0.0]] {
            let press = vec![quad(1, [500.0, 1000.0], [300.0, 540.0])];
            let mut map = smooth("QHook", press, &[(0, [0.0; 3]), (3000, moves)]);
            for layer in map.groups.iter_mut().flat_map(|g| &mut g.layers) {
                if let LayerContent::Tiles(tiles) = &mut layer.content {
                    let wall = ddmap::Cell {
                        index: tile::SOLID,
                        ..Default::default()
                    };
                    for y in 20..40 {
                        tiles.set(25, y, wall);
                    }
                }
            }
            let start = if moves[0] == 0.0 { 500.0 } else { 760.0 };
            if moves[0] == 0.0 {
                // Room for the tee below it
                let LayerContent::Quads(quads) =
                    &mut map.groups.last_mut().unwrap().layers[0].content
                else {
                    unreachable!()
                };
                quads[0].points.iter_mut().for_each(|p| p[1] -= 100 << 10);
            }
            let mut game = game(&map, [start, 1260.0]);
            for _ in 0..140 {
                game.tick();
                assert!(at(&game).y <= 1265.0 && at(&game).x <= 785.0);
                assert!(!game.collision.hits_tiles(at(&game), BOX));
            }
        }
    }

    #[test]
    fn tees_stand_on_what_is_thinner_than_them() {
        let post = || vec![quad(1, [400.0, 1000.0], [8.0, 100.0])];
        let map = smooth("QHook", post(), &[]);
        let mut game = game(&map, [400.0, 900.0]);
        run(&mut game, 60);
        assert_eq!(at(&game).y, 935.0);
        // Older maps stay as they are.
        let old = crate::zones::tests::map("QHook", post(), &[]);
        let mut game = crate::zones::tests::game(&old, [400.0, 900.0]);
        run(&mut game, 60);
        assert_eq!(at(&game).y, 1265.0);
    }

    #[test]
    fn jumping_off_keeps_the_speed() {
        let platform = vec![quad(1, [400.0, 1000.0], [200.0, 40.0])];
        let map = smooth(
            "QHook",
            platform,
            &[(0, [0.0; 3]), (3000, [600.0, 0.0, 0.0])],
        );
        let mut game = game(&map, [400.0, 960.0]);
        run(&mut game, 30);
        let jump = Input {
            jump: true,
            ..Input::default()
        };
        game.set_input(0, jump);
        run(&mut game, 3);
        let velocity = game.core(0).unwrap().velocity;
        assert!(velocity.x > 3.0 && velocity.y < -10.0);
    }
}
