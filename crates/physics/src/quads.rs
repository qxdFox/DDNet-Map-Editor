//! The moving tiles of FoxNet: quads that act like tiles, by the name of their layer. This has where
//! they are and what is inside of them, and `zones.rs` what they do.
//!
//! A port of FoxNet's own code (`quad_data.cpp`, `zones` and `collision.cpp`), by the author of both.
//! Where a quad is only depends on the tick, so everybody who plays together has it at the same place.

use crate::math::{cos, sin};
use crate::{TICKS_PER_SECOND, Vec2, vec2};
use ddmap::{CURVE_BEZIER, EnvPoint, Envelope, Group, Layer, LayerContent, Map};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::Arc;

/// What the quads of a layer do
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuadZone {
    Freeze,
    Unfreeze,
    Death,
    /// Pushes tees out.
    Stop,
    /// Goes to the last checkpoint.
    Checkpoint,
    Hookable,
    Unhookable,
}

impl QuadZone {
    /// The names of the layers, exactly as FoxNet needs them
    pub const NAMES: [(&'static str, Self); 7] = [
        ("QFr", Self::Freeze),
        ("QUnFr", Self::Unfreeze),
        ("QDeath", Self::Death),
        ("QStopa", Self::Stop),
        ("QCfrm", Self::Checkpoint),
        ("QHook", Self::Hookable),
        ("QUnHook", Self::Unhookable),
    ];

    /// What a layer does, if the map turns them on
    pub fn of_layer(group: &Group, layer: &Layer) -> Option<Self> {
        let is_quads = matches!(layer.content, LayerContent::Quads(_));
        let is_game = GAMES.contains(&group.props.name.as_str());
        let zone = Self::of_name(&layer.props.name);
        zone.filter(|_| is_quads && !is_game)
    }

    fn of_name(name: &str) -> Option<Self> {
        let mut names = Self::NAMES.iter();
        names.find(|(n, _)| *n == name).map(|(_, zone)| *zone)
    }

    pub fn is_solid(self) -> bool {
        self == Self::Hookable || self == Self::Unhookable
    }
}

/// Groups with these names are games of FoxNet, whose quads are something else.
const GAMES: [&str; 3] = ["#Roulette", "#MoneyWheel", "#HideNSeek"];

/// The settings of a map for them
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuadRules {
    pub enabled: bool,
    /// All of them stay where they are.
    pub stopped: bool,
    pub stoppers_give_jump: bool,
    /// Freeze also works for tees that are too fast to end a tick in it.
    pub freezes_on_path: bool,
    /// The whole tee bumps into them, and not only its corners.
    pub has_solid_box: bool,
    /// The better physics of `solids.rs`
    pub smooth_solids: bool,
}

impl Default for QuadRules {
    fn default() -> Self {
        Self {
            enabled: false,
            stopped: false,
            stoppers_give_jump: false,
            freezes_on_path: true,
            has_solid_box: false,
            smooth_solids: false,
        }
    }
}

/// Side of the squares in which quads that never move are looked up
const CELL: f32 = 128.0;
/// Quads that cover more squares than this are always looked at.
const MAX_CELLS: usize = 1024;

/// Where a quad is in one tick
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Placed {
    /// Around it, and the pivot
    pub(crate) points: [Vec2; 5],
    turn: Turn,
    old_pivot: Vec2,
    old_turn: Turn,
    /// It was put there, and has not moved there.
    has_jumped: bool,
    pub(crate) min: Vec2,
    pub(crate) max: Vec2,
}

/// An angle, with what is needed to turn something by it
#[derive(Debug, Clone, Copy, PartialEq)]
struct Turn {
    angle: f32,
    sin: f32,
    cos: f32,
}

impl Turn {
    const NONE: Self = Self {
        angle: 0.0,
        sin: 0.0,
        cos: 1.0,
    };

    fn new(angle: f32) -> Self {
        Self {
            angle,
            sin: sin(angle),
            cos: cos(angle),
        }
    }

    fn turn(self, v: Vec2) -> Vec2 {
        vec2(
            v.x * self.cos - v.y * self.sin,
            v.x * self.sin + v.y * self.cos,
        )
    }

    fn turn_back(self, v: Vec2) -> Vec2 {
        vec2(
            v.x * self.cos + v.y * self.sin,
            v.y * self.cos - v.x * self.sin,
        )
    }
}

impl Placed {
    fn new(local: &[Vec2; 5], now: Pose, before: Pose, has_jumped: bool) -> Self {
        let mut points = local.map(|p| now.offset + p);
        let pivot = points[4];
        if now.turn.angle != 0.0 {
            for point in &mut points[..4] {
                *point = now.turn.turn(*point - pivot) + pivot;
            }
        }
        let (mut min, mut max) = (points[0], points[0]);
        for p in &points[1..4] {
            min = vec2(min.x.min(p.x), min.y.min(p.y));
            max = vec2(max.x.max(p.x), max.y.max(p.y));
        }
        Self {
            points,
            turn: now.turn,
            old_pivot: before.offset + local[4],
            old_turn: before.turn,
            has_jumped,
            min,
            max,
        }
    }

    pub(crate) fn pivot(&self) -> Vec2 {
        self.points[4]
    }

    /// How far the quad has moved in this tick, at a point that moves with it
    pub(crate) fn motion_at(&self, at: Vec2) -> Vec2 {
        if self.has_jumped {
            return Vec2::ZERO;
        }
        if self.turn.angle == 0.0 && self.old_turn.angle == 0.0 {
            return self.pivot() - self.old_pivot;
        }
        let local = self.old_turn.turn_back(at - self.old_pivot);
        self.pivot() + self.turn.turn(local) - at
    }

    /// Where a point of it was in the last tick
    pub(crate) fn before(&self, at: Vec2) -> Vec2 {
        match self.has_jumped {
            true => at,
            false => self.old_pivot + self.old_turn.turn(self.local(at)),
        }
    }

    /// A point seen from the quad, which stays the same while that moves
    pub(crate) fn local(&self, at: Vec2) -> Vec2 {
        self.turn.turn_back(at - self.pivot())
    }

    pub(crate) fn global(&self, local: Vec2) -> Vec2 {
        self.pivot() + self.turn.turn(local)
    }

    /// How far something that stands on it is carried to the side. Tees are at whole numbers, so this
    /// is as well.
    pub(crate) fn carries(&self, feet: Vec2) -> f32 {
        let (now, before) = (self.pivot(), self.old_pivot);
        if now.distance(before) > 32.0 || (now.y - before.y).abs() > 1.0 {
            return 0.0;
        }
        let [now, before] = [now, before].map(Vec2::rounded);
        let local = self.old_turn.turn_back(feet - before);
        (now + self.turn.turn(local)).x - feet.x
    }

    fn may_have(&self, at: Vec2) -> bool {
        at.x >= self.min.x && at.x <= self.max.x && at.y >= self.min.y && at.y <= self.max.y
    }

    fn may_touch(&self, min: Vec2, max: Vec2) -> bool {
        max.x >= self.min.x && min.x <= self.max.x && max.y >= self.min.y && min.y <= self.max.y
    }

    pub(crate) fn has(&self, at: Vec2) -> bool {
        self.may_have(at) && self.has_inside(at)
    }

    fn has_inside(&self, at: Vec2) -> bool {
        let mut is_inside = false;
        let mut last = self.points[3];
        for p in &self.points[..4] {
            let crosses = (p.y > at.y) != (last.y > at.y)
                && at.x < (last.x - p.x) * (at.y - p.y) / (last.y - p.y) + p.x;
            is_inside ^= crosses;
            last = *p;
        }
        is_inside
    }

    /// Whether any part of a box is inside. The size is from its middle to its sides.
    pub(crate) fn touches_box(&self, at: Vec2, size: Vec2) -> bool {
        let (min, max) = (at - size, at + size);
        if !self.may_touch(min, max) {
            return false;
        }
        let corners = [min, vec2(max.x, min.y), max, vec2(min.x, max.y)];
        if corners.iter().any(|c| self.has_inside(*c)) {
            return true;
        }
        let in_box = |p: &Vec2| p.x >= min.x && p.x <= max.x && p.y >= min.y && p.y <= max.y;
        if self.points[..4].iter().any(in_box) {
            return true;
        }
        let side = |a: Vec2, b: Vec2, p: Vec2| {
            let cross = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
            (cross > 0.0) as i32 - (cross < 0.0) as i32
        };
        (0..4).any(|i| {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            (0..4).any(|k| {
                let (c, d) = (self.points[k], self.points[(k + 1) % 4]);
                side(a, b, c) * side(a, b, d) < 0 && side(c, d, a) * side(c, d, b) < 0
            })
        })
    }

    /// Whether a line touches it anywhere
    pub(crate) fn touches_line(&self, from: Vec2, to: Vec2) -> bool {
        let min = vec2(from.x.min(to.x), from.y.min(to.y));
        let max = vec2(from.x.max(to.x), from.y.max(to.y));
        self.may_touch(min, max)
            && TRIANGLES.iter().any(|t| {
                let points = t.map(|i| self.points[i]);
                touches_triangle(from, to, points)
            })
    }

    /// The four sides, with the direction from each of them to the inside
    pub(crate) fn sides(&self) -> impl Iterator<Item = (Vec2, Vec2, Vec2)> {
        (0..4).filter_map(|i| {
            let (from, to) = (self.points[i], self.points[(i + 1) % 4]);
            let side = to - from;
            let inwards = vec2(-side.y, side.x).normalize();
            (side.dot(side) > 1e-6).then_some((from, to, inwards))
        })
    }

    /// Where a laser goes that hits it from a position
    pub(crate) fn bounce(&self, from: Vec2, hit: Vec2, direction: Vec2) -> Option<Vec2> {
        let mut way = hit - from;
        if way.dot(way) <= 1e-6 {
            way = direction;
        }
        if way.dot(way) <= 1e-6 {
            return None;
        }
        let way = way.normalize();
        // Distance, how directly it hits the side, and which way that looks
        let mut best: Option<(f32, f32, Vec2)> = None;
        for (a, b, inwards) in self.sides() {
            let Some(closest) = hit.closest_on_line(a, b) else {
                continue;
            };
            let normal = match way.dot(inwards) > 0.0 {
                true => -inwards,
                false => inwards,
            };
            let impact = -way.dot(normal);
            let distance = (closest - hit).dot(closest - hit);
            let is_better = best.is_none_or(|(d, i, _)| {
                distance < d - 0.01 || (distance - d).abs() <= 0.01 && impact > i
            });
            if is_better {
                best = Some((distance, impact, normal));
            }
        }
        let (.., normal) = best?;
        let new = direction - normal * (2.0 * direction.dot(normal));
        (new.dot(new) > 1e-6).then(|| new.normalize())
    }
}

/// A quad can be concave, but its halves cannot.
const TRIANGLES: [[usize; 3]; 2] = [[0, 1, 2], [0, 2, 3]];

fn touches_triangle(from: Vec2, to: Vec2, points: [Vec2; 3]) -> bool {
    let (mut enter, mut exit) = (0.0f32, 1.0f32);
    for i in 0..3 {
        let (a, b) = (points[i], points[(i + 1) % 3]);
        let outwards = vec2(b.y - a.y, a.x - b.x);
        if outwards.dot(outwards) <= 1e-6 {
            return false;
        }
        let plane = outwards.dot(a);
        let [start, end] = [from, to].map(|p| outwards.dot(p) - plane);
        if start > 0.0 && end > 0.0 {
            return false;
        }
        if start <= 0.0 && end <= 0.0 {
            continue;
        }
        let time = start / (start - end);
        match start > 0.0 {
            true => enter = enter.max(time),
            false => exit = exit.min(time),
        }
    }
    enter <= exit
}

/// By how much an envelope moves a quad
#[derive(Debug, Clone, Copy)]
struct Pose {
    offset: Vec2,
    turn: Turn,
}

impl Pose {
    const NONE: Self = Self {
        offset: Vec2::ZERO,
        turn: Turn::NONE,
    };

    fn new([x, y, angle]: [f32; 3]) -> Self {
        let angle = angle / 360.0 * PI * 2.0;
        Self {
            offset: vec2(x, y),
            turn: match angle == 0.0 {
                true => Turn::NONE,
                false => Turn::new(angle),
            },
        }
    }
}

/// Where an envelope is in one tick
struct Moment {
    pose: Pose,
    /// Not negative, unless it does not move
    millis: f64,
    segment: usize,
    /// The next point has other values, and there is nothing in between.
    jumps_at_end: bool,
}

fn values(point: &EnvPoint) -> [f32; 3] {
    [0, 1, 2].map(|c| point.values[c] as f32 / 1024.0)
}

/// An envelope with the time offset of a quad
#[derive(Debug)]
struct Motion {
    points: Arc<Vec<EnvPoint>>,
    offset: i32,
}

impl Motion {
    fn at(&self, tick: i32) -> Moment {
        let still = |pose| Moment {
            pose,
            millis: -1.0,
            segment: 0,
            jumps_at_end: false,
        };
        let points = &self.points;
        let last = match &points[..] {
            [] => return still(Pose::NONE),
            [only] => return still(Pose::new(values(only))),
            [.., last] => last,
        };
        let seconds = tick as f64 / TICKS_PER_SECOND as f64 + self.offset as f64 / 1000.0;
        let millis = match last.time > 0 {
            true => (seconds * 1000.0) % last.time as f64,
            false => 0.0,
        };
        let whole = millis as i32;
        let segment = points.partition_point(|p| p.time <= whole);
        if segment == 0 || segment == points.len() {
            return Moment {
                pose: Pose::new(values(last)),
                millis,
                segment: points.len() - 1,
                jumps_at_end: false,
            };
        }
        let segment = segment - 1;
        let (now, next) = (&points[segment], &points[segment + 1]);
        let (from, to) = (values(now), values(next));
        let mut part = (millis - now.time as f64) as f32 / (next.time - now.time) as f32;
        match now.curve {
            0 => part = 0.0,
            2 => part = part * part * part,
            3 => {
                part = 1.0 - part;
                part = 1.0 - part * part * part;
            }
            4 => part = -2.0 * part * part * part + 3.0 * part * part,
            _ => {}
        }
        let new = match now.curve {
            CURVE_BEZIER => [0, 1, 2].map(|c| bezier(now, next, c, millis as f32)),
            _ => [0, 1, 2].map(|c| from[c] + (to[c] - from[c]) * part),
        };
        Moment {
            pose: Pose::new(new),
            millis,
            segment,
            jumps_at_end: now.curve == 0 && from != to,
        }
    }

    /// Where it is in a tick and in the one before, and whether it has jumped in between
    fn between(&self, tick: i32) -> (Pose, Pose, bool) {
        let now = self.at(tick);
        if tick <= 1 {
            return (now.pose, now.pose, true);
        }
        let before = self.at(tick - 1);
        let ends = self.points.first().zip(self.points.last());
        let starts_elsewhere = ends.is_some_and(|(a, b)| values(a) != values(b));
        let has_jumped = before.millis < 0.0
            || now.millis < before.millis && starts_elsewhere
            || before.jumps_at_end && now.segment != before.segment;
        (now.pose, before.pose, has_jumped)
    }
}

fn bezier(now: &EnvPoint, next: &EnvPoint, c: usize, time: f32) -> f32 {
    let (x0, x3) = (now.time as f32, next.time as f32);
    let x1 = (x0 + now.bezier[2][c] as f32).clamp(x0, x3);
    let x2 = (x3 + next.bezier[0][c] as f32).clamp(x0, x3);
    let (y0, y3) = (values(now)[c], values(next)[c]);
    let y1 = y0 + now.bezier[3][c] as f32 / 1024.0;
    let y2 = y3 + next.bezier[1][c] as f32 / 1024.0;
    let t = solve_bezier(time as f64, [x0, x1, x2, x3].map(f64::from)).clamp(0.0, 1.0) as f32;
    let mix = |a: f32, b: f32| a + (b - a) * t;
    let (a, b, c) = (mix(y0, y1), mix(y1, y2), mix(y2, y3));
    mix(mix(a, b), mix(b, c))
}

/// Where on the curve it is at a time
fn solve_bezier(x: f64, [p0, p1, p2, p3]: [f64; 4]) -> f64 {
    let x3 = -p0 + 3.0 * p1 - 3.0 * p2 + p3;
    let x2 = 3.0 * p0 - 6.0 * p1 + 3.0 * p2;
    let x1 = -3.0 * p0 + 3.0 * p1;
    let x0 = p0 - x;
    let is_part = |t: f64| (0.0..=1.0001).contains(&t);
    if x3 == 0.0 && x2 == 0.0 {
        return if x1 == 0.0 { 0.0 } else { -x0 / x1 };
    }
    if x3 == 0.0 {
        let (b, c) = (x1 / x2, x0 / x2);
        if c == 0.0 {
            return 0.0;
        }
        let root = (b * b - 4.0 * c).sqrt();
        let t = (-b + root) / 2.0;
        return if is_part(t) { t } else { (-b - root) / 2.0 };
    }
    let (a, b, c) = (x2 / x3, x1 / x3, x0 / x3);
    let third = a / 3.0;
    let p = b / 3.0 - a * a / 9.0;
    let q = (2.0 * a * a * a / 27.0 - a * b / 3.0 + c) / 2.0;
    let d = q * q + p * p * p;
    if d > 0.0 {
        let s = d.sqrt();
        (s - q).cbrt() - (s + q).cbrt() - third
    } else if d == 0.0 {
        let s = (-q).cbrt();
        let t = 2.0 * s - third;
        if is_part(t) { t } else { -s - third }
    } else {
        let phi = (-q / (-(p * p * p)).sqrt()).acos() / 3.0;
        let s = 2.0 * (-p).sqrt();
        let pi = PI as f64;
        let first = s * phi.cos() - third;
        let second = -s * (phi + pi / 3.0).cos() - third;
        match (is_part(first), is_part(second)) {
            (true, _) => first,
            (_, true) => second,
            _ => -s * (phi - pi / 3.0).cos() - third,
        }
    }
}

#[derive(Debug)]
struct Shape {
    local: [Vec2; 5],
    /// The narrowest way through it
    waist: f32,
    /// The index in [`Shared::motions`]
    motion: Option<usize>,
    /// Where it is, or its place in the list of those that move
    place: Result<Placed, usize>,
    can_be_hooked: bool,
}

impl Shape {
    fn new(points: &[[i32; 2]; 5], can_be_hooked: bool) -> Self {
        let mut local = points.map(|[x, y]| vec2(x as f32 / 1024.0, y as f32 / 1024.0));
        local.swap(2, 3);
        let mut last = local[3];
        let area = local[..4].iter().fold(0.0, |sum, p| {
            let part = last.x * p.y - p.x * last.y;
            last = *p;
            sum + part
        });
        // All of them have to go around in the same direction.
        if area < 0.0 {
            local.swap(1, 3);
        }
        let waists = TRIANGLES.iter().filter_map(|t| {
            let [a, b, c] = t.map(|i| local[i]);
            let area = ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs();
            let longest = a.distance(b).max(b.distance(c)).max(c.distance(a));
            (area > 1e-3 && longest > 1e-3).then(|| area / longest)
        });
        Self {
            local,
            waist: waists.reduce(f32::min).unwrap_or(0.0),
            motion: None,
            place: Ok(Placed::new(&local, Pose::NONE, Pose::NONE, false)),
            can_be_hooked,
        }
    }
}

/// All quads that do the same
#[derive(Debug, Default)]
struct Zone {
    shapes: Vec<Shape>,
    /// Those that move
    moving: Vec<usize>,
    /// Those that never move, by the squares that they are in
    cells: HashMap<[i32; 2], Vec<u32>>,
    /// Those that never move and are too big for that
    big: Vec<u32>,
}

fn cell(at: Vec2) -> [i32; 2] {
    [at.x, at.y].map(|v| (v / CELL).floor() as i32)
}

impl Zone {
    fn sort_in(&mut self) {
        for (i, shape) in self.shapes.iter().enumerate() {
            let Ok(placed) = &shape.place else { continue };
            let ([x0, y0], [x1, y1]) = (cell(placed.min), cell(placed.max));
            let size = |a: i32, b: i32| (b as i64 - a as i64 + 1) as usize;
            if size(x0, x1).saturating_mul(size(y0, y1)) > MAX_CELLS {
                self.big.push(i as u32);
                continue;
            }
            for y in y0..=y1 {
                for x in x0..=x1 {
                    self.cells.entry([x, y]).or_default().push(i as u32);
                }
            }
        }
    }
}

/// What does not change while the game goes on
#[derive(Debug, Default)]
struct Shared {
    rules: QuadRules,
    zones: [Zone; 6],
    motions: Vec<Motion>,
}

/// Where all quads of a zone are that move
#[derive(Debug, Default)]
struct Moving {
    placed: Vec<Placed>,
    min: Vec2,
    max: Vec2,
}

/// The quads that act like tiles, as they are in one tick. Copies are cheap.
#[derive(Debug, Clone, Default)]
pub struct Quads {
    /// Nothing, if the map does not turn them on
    shared: Option<Arc<Shared>>,
    moving: Arc<[Moving; 6]>,
}

fn index(zone: QuadZone) -> usize {
    match zone {
        QuadZone::Freeze => 0,
        QuadZone::Unfreeze => 1,
        QuadZone::Death => 2,
        QuadZone::Stop => 3,
        QuadZone::Checkpoint => 4,
        // They are one list, so that the first in the map comes first.
        QuadZone::Hookable | QuadZone::Unhookable => 5,
    }
}

/// The quads of a map that act like tiles, with what they do
pub(crate) fn layers(map: &Map) -> impl Iterator<Item = (QuadZone, &[ddmap::Quad])> {
    let layers = map
        .groups
        .iter()
        .flat_map(|g| g.layers.iter().map(move |l| (g, l)));
    layers.filter_map(|(group, layer)| {
        let zone = QuadZone::of_layer(group, layer)?;
        match &layer.content {
            LayerContent::Quads(quads) => Some((zone, &quads[..])),
            _ => None,
        }
    })
}

pub(crate) fn layers_exist(groups: &[Group]) -> bool {
    let mut layers = groups.iter().flat_map(|g| &g.layers);
    layers.any(|l| matches!(l.content, LayerContent::Quads(_)))
}

impl Quads {
    pub(crate) fn new(map: &Map, rules: QuadRules) -> Self {
        if !rules.enabled {
            return Self::default();
        }
        let mut shared = Shared {
            rules,
            ..Shared::default()
        };
        let mut points: HashMap<_, Arc<Vec<EnvPoint>>> = HashMap::new();
        let mut motions: HashMap<_, usize> = HashMap::new();
        for (zone, quads) in layers(map) {
            let target = &mut shared.zones[index(zone)];
            for quad in quads {
                let mut shape = Shape::new(&quad.points, zone == QuadZone::Hookable);
                if let Some(id) = quad.pos_env {
                    let of = |e: &Envelope| Arc::new(e.points.clone());
                    let points = points
                        .entry(id)
                        .or_insert_with(|| map.envelope(id).map(of).unwrap_or_default());
                    let offset = quad.pos_env_offset;
                    let motion = *motions.entry((id, offset)).or_insert_with(|| {
                        let points = points.clone();
                        shared.motions.push(Motion { points, offset });
                        shared.motions.len() - 1
                    });
                    shape.motion = Some(motion);
                    shape.place = Err(target.moving.len());
                    target.moving.push(target.shapes.len());
                }
                target.shapes.push(shape);
            }
        }
        if shared.zones.iter().all(|z| z.shapes.is_empty()) {
            return Self::default();
        }
        shared.zones.iter_mut().for_each(Zone::sort_in);
        let mut new = Self {
            shared: Some(Arc::new(shared)),
            moving: Default::default(),
        };
        new.go_to(0);
        new
    }

    pub fn exist(&self) -> bool {
        self.shared.is_some()
    }

    pub(crate) fn rules(&self) -> QuadRules {
        self.shared.as_ref().map(|s| s.rules).unwrap_or_default()
    }

    fn zone(&self, zone: QuadZone) -> Option<(&Zone, &Moving)> {
        let i = index(zone);
        let zone = &self.shared.as_ref()?.zones[i];
        (!zone.shapes.is_empty()).then_some((zone, &self.moving[i]))
    }

    pub(crate) fn has(&self, zone: QuadZone) -> bool {
        self.zone(zone).is_some()
    }

    pub(crate) fn has_solid(&self) -> bool {
        self.has(QuadZone::Hookable)
    }

    pub(crate) fn has_moving(&self, zone: QuadZone) -> bool {
        self.zone(zone).is_some_and(|(z, _)| !z.moving.is_empty())
    }

    /// Puts them to where they are in a tick.
    pub(crate) fn go_to(&mut self, tick: i32) {
        let Some(shared) = &self.shared else { return };
        if shared.motions.is_empty() {
            return;
        }
        let motions = shared.motions.iter().map(|m| match shared.rules.stopped {
            true => {
                let last = m.points.last().map(|p| Pose::new(values(p)));
                let pose = last.unwrap_or(Pose::NONE);
                (pose, pose, true)
            }
            false => m.between(tick),
        });
        let motions: Vec<_> = motions.collect();
        self.moving = Arc::new([0, 1, 2, 3, 4, 5].map(|i| {
            let zone = &shared.zones[i];
            let placed = zone.moving.iter().filter_map(|i| {
                let shape = &zone.shapes[*i];
                let (now, before, has_jumped) = motions[shape.motion?];
                Some(Placed::new(&shape.local, now, before, has_jumped))
            });
            let placed: Vec<_> = placed.collect();
            let min = |get: fn(&Placed) -> f32| placed.iter().map(get).fold(f32::MAX, f32::min);
            let max = |get: fn(&Placed) -> f32| placed.iter().map(get).fold(f32::MIN, f32::max);
            Moving {
                min: vec2(min(|p| p.min.x), min(|p| p.min.y)),
                max: vec2(max(|p| p.max.x), max(|p| p.max.y)),
                placed,
            }
        }));
    }

    pub(crate) fn placed(&self, zone: QuadZone, i: u32) -> Option<&Placed> {
        let (zone, moving) = self.zone(zone)?;
        match &zone.shapes.get(i as usize)?.place {
            Ok(placed) => Some(placed),
            Err(i) => moving.placed.get(*i),
        }
    }

    pub(crate) fn solid(&self, i: u32) -> Option<&Placed> {
        self.placed(QuadZone::Hookable, i)
    }

    /// All solid ones that move, in the order of the map
    pub(crate) fn moving_solid(&self) -> &[Placed] {
        let zone = self.zone(QuadZone::Hookable);
        zone.map_or(&[], |(_, moving)| &moving.placed)
    }

    pub(crate) fn can_be_hooked(&self, i: u32) -> bool {
        let zone = self.zone(QuadZone::Hookable);
        zone.and_then(|(z, _)| z.shapes.get(i as usize))
            .is_some_and(|s| s.can_be_hooked)
    }

    pub(crate) fn waist(&self, zone: QuadZone, i: u32) -> f32 {
        let zone = self.zone(zone);
        zone.and_then(|(z, _)| z.shapes.get(i as usize))
            .map_or(0.0, |s| s.waist)
    }

    /// All that could reach into a box, in the order of the map
    pub(crate) fn near(&self, zone: QuadZone, min: Vec2, max: Vec2) -> Vec<(u32, &Placed)> {
        let Some((zone, moving)) = self.zone(zone) else {
            return vec![];
        };
        let mut found = vec![];
        let still = |i: &u32| Some((*i, zone.shapes[*i as usize].place.as_ref().ok()?));
        let touches = |(_, p): &(u32, &Placed)| p.may_touch(min, max);
        if !zone.cells.is_empty() {
            let ([x0, y0], [x1, y1]) = (cell(min), cell(max));
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let here = zone.cells.get(&[x, y]).into_iter().flatten();
                    found.extend(here.filter_map(still).filter(touches));
                }
            }
        }
        found.extend(zone.big.iter().filter_map(still).filter(touches));
        let placed = zone.moving.iter().map(|i| *i as u32).zip(&moving.placed);
        found.extend(placed.filter(touches));
        found.sort_by_key(|(i, _)| *i);
        found.dedup_by_key(|(i, _)| *i);
        found
    }

    /// The first solid one that has a point inside. This is asked for every point of a hook.
    pub(crate) fn solid_at(&self, at: Vec2) -> Option<u32> {
        let (zone, moving) = self.zone(QuadZone::Hookable)?;
        let still = |i: &&u32| {
            let place = zone.shapes[**i as usize].place.as_ref();
            place.is_ok_and(|p| p.has(at))
        };
        let mut first = None;
        if !zone.cells.is_empty() {
            let here = zone.cells.get(&cell(at)).into_iter().flatten();
            first = here.into_iter().find(still).copied();
        }
        let mut add = |i: Option<u32>| {
            first = first.into_iter().chain(i).min();
        };
        add(zone.big.iter().find(still).copied());
        let (min, max) = (moving.min, moving.max);
        if at.x >= min.x && at.x <= max.x && at.y >= min.y && at.y <= max.y {
            let i = moving.placed.iter().position(|p| p.has(at));
            add(i.map(|i| zone.moving[i] as u32));
        }
        first
    }

    /// The first solid one that any part of a tee is in. The size is from its middle to its sides.
    pub(crate) fn solid_in_box(&self, at: Vec2, size: Vec2) -> Option<u32> {
        let at = match self.rules().smooth_solids {
            true => at.rounded(),
            false => at,
        };
        let near = self.near(QuadZone::Hookable, at - size, at + size);
        let mut near = near.into_iter();
        near.find(|(_, p)| p.touches_box(at, size)).map(|(i, _)| i)
    }

    /// The first solid one that a tee has stood on before everything moved
    pub(crate) fn below_before(&self, at: Vec2, size: f32) -> Option<u32> {
        let (zone, moving) = self.zone(QuadZone::Hookable)?;
        // Not something beside it
        let end = vec2(size / 2.0 - 0.1, 0.0);
        let feet = at + vec2(0.0, size / 2.0 + 5.0);
        let below = moving.placed.iter().position(|p| {
            let [left, right] = [feet - end, feet + end].map(|at| at + p.motion_at(at));
            p.touches_line(left, right)
        });
        below.map(|i| zone.moving[i] as u32)
    }

    /// The first solid one that a tee stands on, or will after it has moved with it
    pub(crate) fn below(&self, at: Vec2, size: f32) -> Option<u32> {
        if self.rules().smooth_solids {
            let feet = vec2(at.x, at.y + size / 2.0 + 5.0);
            let end = vec2(size / 2.0, 0.0);
            let near = self.near(QuadZone::Hookable, feet - end, feet + end);
            let mut near = near.into_iter();
            let below = near.find(|(_, p)| p.touches_line(feet - end, feet + end));
            return below.map(|(i, _)| i);
        }
        let (zone, moving) = self.zone(QuadZone::Hookable)?;
        let feet = vec2(at.x, at.y + size / 2.0 + 5.0);
        let ends = |motion: Vec2| [-size / 2.0, size / 2.0].map(|x| feet + vec2(x, 0.0) + motion);
        let is_whole = self.rules().has_solid_box;
        let stands_on = |p: &Placed, [left, right]: [Vec2; 2]| match is_whole {
            true => p.touches_line(left, right),
            false => p.has(right) || p.has(left),
        };
        let [left, right] = ends(Vec2::ZERO);
        let still = match zone.cells.is_empty() && zone.big.is_empty() {
            true => vec![],
            false => self.near(QuadZone::Hookable, left, right),
        };
        let still = still.into_iter().filter(|(i, _)| {
            let shape = &zone.shapes[*i as usize];
            shape.motion.is_none()
        });
        let still = { still }.find(|(_, p)| stands_on(p, [left, right]));
        let moves = |p: &Placed| stands_on(p, ends(p.motion_at(at)));
        let moving = moving.placed.iter().position(moves);
        let moving = moving.map(|i| zone.moving[i] as u32);
        still.map(|(i, _)| i).into_iter().chain(moving).min()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ddmap::{GroupProps, Id, LayerProps, Quad};

    pub(crate) fn quad(id: u64, [x, y]: [f32; 2], [w, h]: [f32; 2]) -> Quad {
        let point = |x: f32, y: f32| [(x * 1024.0) as i32, (y * 1024.0) as i32];
        let (l, t, r, b) = (x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0);
        let points = [
            point(l, t),
            point(r, t),
            point(l, b),
            point(r, b),
            point(x, y),
        ];
        Quad::new(Id(id), points)
    }

    pub(crate) fn add_layer(map: &mut Map, name: &str, quads: Vec<Quad>) {
        let id = Id(5000 + map.layers().count() as u64 * 2);
        map.groups.push(Group {
            id,
            props: GroupProps::default(),
            layers: vec![Layer {
                id: Id(id.0 + 1),
                props: LayerProps {
                    name: name.into(),
                    ..LayerProps::default()
                },
                content: LayerContent::Quads(quads),
            }],
        });
    }

    /// Linear, from time and values
    pub(crate) fn envelope(id: u64, points: &[(i32, [f32; 3])]) -> Envelope {
        let points = points.iter().map(|(time, [x, y, angle])| EnvPoint {
            time: *time,
            curve: 1,
            values: [*x, *y, *angle, 0.0].map(|v| (v * 1024.0) as i32),
            ..EnvPoint::default()
        });
        Envelope {
            id: Id(id),
            name: String::new(),
            channels: 3,
            synchronized: false,
            points: points.collect(),
        }
    }

    const ON: QuadRules = QuadRules {
        enabled: true,
        stopped: false,
        stoppers_give_jump: false,
        freezes_on_path: true,
        has_solid_box: false,
        smooth_solids: false,
    };

    #[test]
    fn only_layers_with_the_right_name_count_and_only_if_enabled() {
        let mut map = Map::default_map();
        add_layer(&mut map, "QUnfr", vec![quad(1, [0.0; 2], [64.0; 2])]);
        assert!(!Quads::new(&map, ON).exist());
        add_layer(&mut map, "QUnFr", vec![quad(2, [0.0; 2], [64.0; 2])]);
        assert!(!Quads::new(&map, QuadRules::default()).exist());
        let quads = Quads::new(&map, ON);
        assert!(quads.has(QuadZone::Unfreeze) && !quads.has_solid());
        map.groups.last_mut().unwrap().props.name = "#Roulette".into();
        assert!(!Quads::new(&map, ON).exist());
    }

    #[test]
    fn quads_follow_their_envelope() {
        let mut map = Map::default_map();
        let points = [(0, [0.0; 3]), (1000, [100.0, 50.0, 90.0])];
        map.envelopes.push(envelope(900, &points));
        let mut moving = quad(1, [200.0, 200.0], [40.0, 20.0]);
        moving.pos_env = Some(Id(900));
        add_layer(&mut map, "QHook", vec![moving]);
        let mut quads = Quads::new(&map, ON);
        quads.go_to(25);
        let placed = *quads.solid(0).unwrap();
        assert_eq!(placed.pivot(), vec2(250.0, 225.0));
        // It has turned by 45 degrees around its middle.
        let corner = vec2(-20.0, -10.0);
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let expected = vec2(
            (corner.x - corner.y) * half + 250.0,
            (corner.x + corner.y) * half + 225.0,
        );
        assert!(placed.points[0].distance(expected) < 0.001);
        // What is known about the motion fits to the tick before.
        quads.go_to(24);
        let before = *quads.solid(0).unwrap();
        for i in 0..4 {
            let motion = placed.motion_at(before.points[i]);
            let moved = before.points[i] + motion;
            assert!(moved.distance(placed.points[i]) < 0.001);
        }
        // At the end it jumps back, which is no motion.
        quads.go_to(50);
        let back = quads.solid(0).unwrap();
        assert_eq!(back.pivot(), vec2(200.0, 200.0));
        assert_eq!(back.motion_at(vec2(200.0, 200.0)), Vec2::ZERO);
        let rules = QuadRules {
            stopped: true,
            ..ON
        };
        let mut stopped = Quads::new(&map, rules);
        for tick in [0, 7, 50] {
            stopped.go_to(tick);
            assert_eq!(stopped.solid(0).unwrap().pivot(), vec2(300.0, 250.0));
        }
    }

    #[test]
    fn curves_are_the_same_as_in_the_picture() {
        for curve in 0..=5 {
            let mut e = envelope(1, &[(0, [0.0; 3]), (1000, [100.0, -50.0, 0.0])]);
            e.points[0].curve = curve;
            e.points[0].bezier[2] = [600; 4];
            e.points[0].bezier[3] = [20 << 10; 4];
            e.points[1].bezier[0] = [-300; 4];
            e.points[1].bezier[1] = [-90 << 10; 4];
            let motion = Motion {
                points: Arc::new(e.points.clone()),
                offset: 130,
            };
            for tick in 0..100 {
                let shown = e.eval(tick as f64 * 20.0 + 130.0).unwrap();
                let at = motion.at(tick).pose.offset;
                assert!(at.distance(vec2(shown[0], shown[1])) < 0.01, "{curve}");
            }
        }
    }

    #[test]
    fn lookups_find_the_same_as_trying_all() {
        let mut map = Map::default_map();
        map.envelopes.push(envelope(
            900,
            &[(0, [0.0; 3]), (3000, [300.0, -80.0, 720.0])],
        ));
        let mut state = 1u32;
        let mut random = |max: f32| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 8) as f32 / (1 << 24) as f32 * max
        };
        let mut all = vec![];
        for i in 0..80 {
            let at = [random(1500.0), random(1500.0)];
            let mut new = quad(i, at, [random(300.0), random(300.0)]);
            new.points[1][1] += (random(200.0) * 1024.0) as i32;
            if i % 4 == 0 {
                new.pos_env = Some(Id(900));
                new.pos_env_offset = i as i32 * 100;
            }
            all.push(new);
        }
        all.push(quad(99, [500.0, 500.0], [90000.0, 10.0]));
        add_layer(&mut map, "QUnHook", all);
        let mut quads = Quads::new(&map, ON);
        for tick in 1..40 {
            quads.go_to(tick * 7);
            let placed: Vec<_> = (0..81).map(|i| *quads.solid(i).unwrap()).collect();
            for _ in 0..50 {
                let at = vec2(random(1600.0), random(1600.0));
                let first = placed.iter().position(|p| p.has(at)).map(|i| i as u32);
                assert_eq!(quads.solid_at(at), first);
                let size = vec2(14.0, 14.0);
                let first = placed.iter().position(|p| p.touches_box(at, size));
                assert_eq!(quads.solid_in_box(at, size), first.map(|i| i as u32));
                let stands = |p: &Placed| {
                    let feet = at + vec2(0.0, 19.0) + p.motion_at(at);
                    p.has(feet + vec2(14.0, 0.0)) || p.has(feet - vec2(14.0, 0.0))
                };
                let first = placed.iter().position(stands).map(|i| i as u32);
                assert_eq!(quads.below(at, 28.0), first);
            }
        }
    }

    #[test]
    fn lines_cannot_skip_a_thin_quad() {
        let mut map = Map::default_map();
        add_layer(&mut map, "QFr", vec![quad(1, [100.0, 100.0], [4.0, 200.0])]);
        let quads = Quads::new(&map, ON);
        let thin = quads.placed(QuadZone::Freeze, 0).unwrap();
        assert!(thin.touches_line(vec2(50.0, 100.0), vec2(150.0, 110.0)));
        assert!(!thin.touches_line(vec2(50.0, 100.0), vec2(90.0, 110.0)));
        assert!(!thin.touches_line(vec2(50.0, 220.0), vec2(150.0, 210.0)));
        // Bigger than the quad, which has no corner inside
        assert!(thin.touches_box(vec2(100.0, 100.0), vec2(14.0, 14.0)));
        assert!(!thin.touches_box(vec2(120.0, 100.0), vec2(14.0, 14.0)));
    }

    #[test]
    fn lasers_bounce_off_slopes() {
        let mut map = Map::default_map();
        let mut slope = quad(1, [100.0, 100.0], [100.0, 100.0]);
        // From the bottom left to the top right
        slope.points[0] = slope.points[2];
        add_layer(&mut map, "QHook", vec![slope]);
        let quads = Quads::new(&map, ON);
        let placed = quads.solid(0).unwrap();
        let way = placed.bounce(vec2(100.0, 0.0), vec2(100.0, 101.0), vec2(0.0, 1.0));
        assert!(way.unwrap().distance(vec2(-1.0, 0.0)) < 0.001);
    }
}
