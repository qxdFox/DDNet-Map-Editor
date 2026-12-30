//! Where a hook would go, which DDNet's client draws as a line

use crate::math::round;
use crate::{Core, Game, SIZE, TICKS_PER_SECOND, Vec2, tile, vec2};

/// What a hook hits
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Nothing,
    Ground,
    Tee,
    /// There are several ways out of a teleporter.
    Unknown,
}

#[derive(Debug, Clone)]
pub struct HookLine {
    pub lines: Vec<[Vec2; 2]>,
    /// Where the hook only gets to while it returns
    pub tip: Option<[Vec2; 2]>,
    pub outcome: Outcome,
}

fn whole(v: Vec2) -> Vec2 {
    vec2(round(v.x) as f32, round(v.y) as f32)
}

/// Where a line enters a circle, or the end of the line if it does not
fn enter_circle(from: Vec2, to: Vec2, center: Vec2, radius: f32) -> Option<Vec2> {
    let (way, offset) = (to - from, from - center);
    let (a, b) = (way.dot(way), 2.0 * offset.dot(way));
    let c = offset.dot(offset) - radius * radius;
    let root = b * b - 4.0 * a * c;
    if a == 0.0 || root < 0.0 {
        return None;
    }
    let ways = [-1.0, 1.0].map(|side| (-b + side * root.sqrt()) / (2.0 * a));
    let hit = ways.into_iter().find(|t| (0.0..=1.0).contains(t))?;
    Some(from + way * hit)
}

impl Game {
    /// `positions` is where the tees are drawn.
    pub fn hook_line(
        &self,
        id: usize,
        core: &Core,
        direction: Vec2,
        positions: &[Option<Vec2>],
    ) -> Option<HookLine> {
        let position = (*positions.get(id)?)?;
        let start = SIZE * 1.5;
        let (length, speed) = (core.tuning.hook_length, core.tuning.hook_fire_speed);
        if length < start || speed <= 0.0 {
            return None;
        }
        // The first other tee on the way, where it is and where the line comes closest to it
        let find_tee = |from: Vec2, to: Vec2| {
            let others = positions.iter().enumerate().filter_map(|(i, p)| {
                let other = self.core(i).filter(|_| i != id)?;
                let is_super = core.is_super || other.is_super;
                let hooks = is_super || self.can_collide(id, i) && !core.hook_hit_disabled;
                let at = (*p)?;
                let near = at.closest_on_line(from, to).filter(|_| hooks)?;
                (at.distance(near) < SIZE + 2.0).then_some((from.distance(at), at, near))
            });
            others.min_by(|a, b| a.0.total_cmp(&b.0))
        };
        let mut new = HookLine {
            lines: vec![],
            tip: None,
            outcome: Outcome::Nothing,
        };
        let to_tee = |from: Vec2, to: Vec2, at: Vec2, near: Vec2| {
            [
                from,
                enter_circle(from, to, at, SIZE * 1.45 / 2.0).unwrap_or(near),
            ]
        };
        let mut way = direction;
        let mut base = position;
        let mut line_start = base + direction * start;
        let mut at = line_start;
        let mut went_through = false;
        let mut is_done = false;
        for tick in 0..5 * TICKS_PER_SECOND {
            is_done = true;
            let next = at + way * speed;
            if base.distance(next) > length {
                if !went_through {
                    let end = base + (next - base).normalize() * length;
                    let hit = self.collision.intersect_hook(at, end);
                    if let Some((_, tee, near)) = find_tee(at, hit.position) {
                        new.outcome = Outcome::Tee;
                        new.lines.push(to_tee(line_start, next, tee, near));
                        break;
                    }
                    let is_solid = hit.index != 0 && hit.index != tile::TELE_IN_HOOK;
                    new.tip = Some([at, if is_solid { hit.position } else { end }]);
                }
                new.lines.push([line_start, at]);
                break;
            }
            let hit = self.collision.intersect_hook(at, next);
            if let Some((_, tee, near)) = find_tee(at, hit.position) {
                new.outcome = Outcome::Tee;
                new.lines.push(to_tee(line_start, hit.position, tee, near));
                break;
            }
            // Positions and directions are only sent with some digits.
            let rounded = |v: Vec2| whole(v * 256.0) * (1.0 / 256.0);
            if hit.index == 0 {
                at = whole(next);
                if tick == 0 {
                    way = rounded(way);
                }
                is_done = false;
                continue;
            }
            new.lines.push([line_start, hit.position]);
            if hit.index != tile::TELE_IN_HOOK {
                if hit.index != tile::NOHOOK {
                    new.outcome = Outcome::Ground;
                }
                break;
            }
            went_through = true;
            match self.collision.tele_outs(hit.tele) {
                [] => {
                    new.outcome = Outcome::Ground;
                    break;
                }
                [out] => base = *out,
                _ => {
                    new.outcome = Outcome::Unknown;
                    break;
                }
            }
            line_start = base;
            at = whole(base + direction * start);
            if tick == 0 {
                way = rounded(way);
            }
            is_done = false;
        }
        if !is_done && new.lines.is_empty() {
            new.outcome = Outcome::Unknown;
            new.lines.push([line_start, base + way * length]);
        }
        new.lines.push([position, position + direction * start]);
        Some(new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_ends_where_the_hook_does() {
        let walls = (0..50).flat_map(|y| [(35, y, tile::SOLID), (21, y, tile::NOHOOK)]);
        let map = crate::test_map::map(walls.chain([(28, 25, tile::ENTITY_OFFSET + 1)]));
        let mut game = Game::new(&map, [1, 2]).expect("a game layer");
        game.join(0);
        game.tick();
        let at = game.tee(0).unwrap().position;
        let core = game.core(0).unwrap().clone();
        let right = vec2(1.0, 0.0);
        let line = |game: &Game, way, positions: &[Option<Vec2>]| {
            game.hook_line(0, &core, way, positions).expect("a line")
        };
        let hit = line(&game, right, &[Some(at)]);
        assert_eq!(hit.outcome, Outcome::Ground);
        assert!((hit.lines[0][1].x - 1120.0).abs() < 2.0, "{hit:?}");
        let blocked = line(&game, vec2(-1.0, 0.0), &[Some(at)]);
        assert_eq!(blocked.outcome, Outcome::Nothing);
        assert!((blocked.lines[0][1].x - 704.0).abs() < 2.0, "{blocked:?}");
        let up = line(&game, vec2(0.0, -1.0), &[Some(at)]);
        assert_eq!(up.outcome, Outcome::Nothing);
        let tip = up.tip.expect("the way back")[1];
        assert!((at.distance(tip) - core.tuning.hook_length).abs() < 0.01);

        game.join(1);
        game.tick();
        let other = at + vec2(150.0, 0.0);
        let tee = line(&game, right, &[Some(at), Some(other)]);
        assert_eq!(tee.outcome, Outcome::Tee);
        // It stops at the tee, or where the hook is in the tick that reaches it.
        let end = other.x - tee.lines[0][1].x;
        assert!((20.0..30.0).contains(&end), "{tee:?}");
    }
}
