use crate::entities::SIDES;
use crate::math::{cos, round, sin, truncate};
use crate::quads::Quads;
use crate::tile::{self, ROTATION_0, ROTATION_90, ROTATION_180, ROTATION_270};
use crate::{Vec2, vec2};
use ddmap::{Cell, LayerContent, Map, TILEFLAG_ROTATE, TILEFLAG_YFLIP, TilesKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Directions in which a tee cannot move
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restrictions(u8);

impl Restrictions {
    pub const NONE: Self = Self(0);
    pub const LEFT: Self = Self(1);
    pub const RIGHT: Self = Self(2);
    pub const UP: Self = Self(4);
    pub const DOWN: Self = Self(8);

    pub const fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    pub const fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub fn has(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// Stops what goes into one of the directions.
    pub fn clamp(self, mut velocity: Vec2) -> Vec2 {
        if velocity.x > 0.0 && self.has(Self::RIGHT) || velocity.x < 0.0 && self.has(Self::LEFT) {
            velocity.x = 0.0;
        }
        if velocity.y > 0.0 && self.has(Self::DOWN) || velocity.y < 0.0 && self.has(Self::UP) {
            velocity.y = 0.0;
        }
        velocity
    }

    /// What a stopper does, without looking at where the tee is
    fn of_tile(index: u8, flags: u8) -> Self {
        let vertical = Self::UP.or(Self::DOWN);
        let horizontal = Self::LEFT.or(Self::RIGHT);
        match index {
            tile::STOP => match (flags & TILEFLAG_ROTATE != 0, flags & TILEFLAG_YFLIP != 0) {
                (false, false) => Self::DOWN,
                (false, true) => Self::UP,
                (true, false) => Self::LEFT,
                (true, true) => Self::RIGHT,
            },
            tile::STOPS if flags & TILEFLAG_ROTATE != 0 => horizontal,
            tile::STOPS => vertical,
            tile::STOPA => horizontal.or(vertical),
            _ => Self::NONE,
        }
    }
}

/// Settings of old maps
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rules {
    /// Hooks go through all teleporters (`sv_old_teleport_hook`).
    pub old_teleport_hook: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tile {
    pub index: u8,
    pub flags: u8,
}

/// A tile of the tele or tune layer
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TypedTile {
    pub kind: u8,
    pub number: u8,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpeedupTile {
    pub kind: u8,
    pub force: u8,
    pub max_speed: u8,
    pub angle: i16,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SwitchTile {
    pub kind: u8,
    pub number: u8,
    pub delay: u8,
    pub flags: u8,
}

/// A part of a closed door
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DoorTile {
    pub tile: Tile,
    pub number: u8,
}

/// What a line hits first
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    /// The tile, or 0 if there is nothing in the way
    pub index: u8,
    pub position: Vec2,
    /// The number of the teleporter for [`tile::TELE_IN_HOOK`]
    pub tele: u8,
    /// The solid quad that it is
    pub(crate) quad: Option<u32>,
}

/// Something that tees cannot go into
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Solid {
    Tile,
    Quad(u32),
}

/// The physics layers of a map, stored for fast access. Copies are cheap.
#[derive(Debug, Clone, Default)]
pub struct Collision {
    pub rules: Rules,
    width: i32,
    height: i32,
    game: Arc<Vec<Tile>>,
    front: Option<Arc<Vec<Tile>>>,
    tele: Option<Arc<Vec<TypedTile>>>,
    speedup: Option<Arc<Vec<SpeedupTile>>>,
    switch: Option<Arc<Vec<SwitchTile>>>,
    tune: Option<Arc<Vec<TypedTile>>>,
    doors: Option<Arc<Vec<DoorTile>>>,
    highest_switch: u8,
    /// The middle of all exits by the number of the teleporter
    tele_outs: Arc<Exits>,
    tele_check_outs: Arc<Exits>,
    /// What moves in a map
    pub(crate) quads: Quads,
}

type Exits = BTreeMap<u8, Vec<Vec2>>;

impl Collision {
    /// `None` if there is no game layer
    pub fn new(map: &Map) -> Option<Self> {
        let layers = || map.groups.iter().flat_map(|g| &g.layers);
        let find = |kind| {
            layers().find_map(|l| match &l.content {
                LayerContent::Tiles(tiles) if tiles.kind == kind => Some(tiles),
                _ => None,
            })
        };
        let game = find(TilesKind::Game)?;
        let (width, height) = (game.width, game.height);
        if width == 0 || height == 0 {
            return None;
        }
        let read = |kind| {
            let tiles = find(kind)?;
            let mut cells = vec![Cell::default(); width as usize * height as usize];
            for (x, y, cell) in tiles.used() {
                if x < width && y < height {
                    cells[(y * width + x) as usize] = cell;
                }
            }
            Some(cells)
        };
        fn convert<T>(cells: Vec<Cell>, to: impl Fn(Cell) -> T) -> Arc<Vec<T>> {
            Arc::new(cells.into_iter().map(to).collect())
        }
        let plain = |c: Cell| Tile {
            index: c.index,
            flags: c.flags,
        };
        let typed = |c: Cell| TypedTile {
            kind: c.index,
            number: c.number,
        };
        let mut new = Self {
            rules: Rules::default(),
            width: width as i32,
            height: height as i32,
            game: convert(read(TilesKind::Game)?, plain),
            front: read(TilesKind::Front).map(|c| convert(c, plain)),
            tele: read(TilesKind::Tele).map(|c| convert(c, typed)),
            speedup: read(TilesKind::Speedup).map(|c| {
                convert(c, |c| SpeedupTile {
                    kind: c.index,
                    force: c.number,
                    max_speed: c.extra,
                    angle: c.angle,
                })
            }),
            switch: read(TilesKind::Switch).map(|c| {
                convert(c, |c| SwitchTile {
                    kind: c.index,
                    number: c.number,
                    delay: c.extra,
                    flags: c.flags,
                })
            }),
            tune: read(TilesKind::Tune).map(|c| convert(c, typed)),
            ..Self::default()
        };
        new.find_switches();
        new.find_exits();
        new.close_doors();
        Some(new)
    }

    fn find_switches(&mut self) {
        let Some(switch) = &mut self.switch else {
            return;
        };
        self.doors = Some(Arc::new(vec![DoorTile::default(); switch.len()]));
        for tile in Arc::make_mut(switch) {
            self.highest_switch = self.highest_switch.max(tile.number);
            // Most tiles of the game layer do nothing in here.
            let known = (tile::JUMP..=tile::SUBTRACT_TIME).contains(&tile.kind)
                || [tile::ALLOW_TELE_GUN, tile::ALLOW_BLUE_TELE_GUN].contains(&tile.kind);
            if tile.kind <= tile::HOOKING_ENABLE && !known {
                tile.kind = 0;
            }
        }
    }

    fn find_exits(&mut self) {
        let width = self.width as usize;
        let [outs, check_outs] =
            [&mut self.tele_outs, &mut self.tele_check_outs].map(Arc::make_mut);
        for (i, tele) in self.tele.iter().flat_map(|t| t.iter()).enumerate() {
            let exits = match tele.kind {
                tile::TELE_OUT => &mut *outs,
                tile::TELE_CHECK_OUT => &mut *check_outs,
                _ => continue,
            };
            if tele.number != 0 {
                let (x, y) = (i % width, i / width);
                let middle = vec2(x as f32 * 32.0 + 16.0, y as f32 * 32.0 + 16.0);
                exits.entry(tele.number).or_default().push(middle);
            }
        }
    }

    pub(crate) fn tile_count(&self) -> usize {
        self.game.len()
    }

    /// The entities of all layers with the tile that they are on
    pub(crate) fn entities(&self) -> impl Iterator<Item = (u8, usize)> {
        (0..self.game.len()).flat_map(|i| {
            let layers = [
                self.game[i].index,
                self.front_tile(i).index,
                self.switch_tile(i).kind,
            ];
            let entities = layers.into_iter();
            entities.filter_map(move |index| Some((index.checked_sub(tile::ENTITY_OFFSET)?, i)))
        })
    }

    pub(crate) fn coordinates(&self, i: usize) -> [i32; 2] {
        [i as i32 % self.width, i as i32 / self.width]
    }

    /// The index of a tile, if it is inside of the map
    pub(crate) fn checked_tile(&self, [x, y]: [i32; 2]) -> Option<usize> {
        let is_inside = (0..self.width).contains(&x) && (0..self.height).contains(&y);
        is_inside.then_some((y * self.width + x) as usize)
    }

    pub fn tune_zone(&self, at: Vec2) -> u8 {
        let zone = self.active_tile_at(at).map(|i| self.tune_tile(i));
        zone.filter(|t| t.kind != 0).map_or(0, |t| t.number)
    }

    pub fn middle(&self, i: usize) -> Vec2 {
        let (x, y) = (i % self.width as usize, i / self.width as usize);
        vec2(x as f32 * 32.0 + 16.0, y as f32 * 32.0 + 16.0)
    }

    fn close_doors(&mut self) {
        let mut doors = Vec::new();
        for (i, game) in self.game.iter().enumerate() {
            let front = self.front_tile(i);
            let switch = self.switch_tile(i);
            // A door needs an empty tile to start from.
            let blocked = (tile::SOLID..=tile::NOLASER).contains(&game.index)
                || [tile::DEATH, tile::NOLASER].contains(&front.index);
            let door = tile::ENTITY_OFFSET + tile::DOOR;
            let layers = [
                (game.index, 0),
                (front.index, 0),
                (switch.kind, switch.number),
            ];
            for (layer, (index, number)) in layers.into_iter().enumerate() {
                if index != door || blocked {
                    continue;
                }
                let [x, y] = self.coordinates(i);
                for (side, [dx, dy]) in SIDES.into_iter().enumerate() {
                    let Some(at) = self.checked_tile([x + dx, y + dy]) else {
                        continue;
                    };
                    let short = tile::ENTITY_OFFSET + tile::LASER_SHORT;
                    let index = match layer {
                        0 => self.game[at].index,
                        1 => self.front_tile(at).index,
                        _ => self.switch_tile(at).kind,
                    };
                    if (short..=short + 2).contains(&index) {
                        let length = 96 + 96 * (index - short) as i32;
                        doors.push((self.middle(i), side, length, number));
                    }
                }
            }
        }
        for (from, side, length, number) in doors {
            let angle = std::f32::consts::PI / 4.0 * side as f32;
            let direction = vec2(sin(angle), cos(angle));
            for step in 0..length - 1 {
                let at = from + direction * step as f32;
                if self.is_solid(at) {
                    break;
                }
                let tile = Tile {
                    index: tile::STOPA,
                    flags: 0,
                };
                self.set_door(at, tile, number);
            }
        }
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// The highest number that is used in the switch layer
    pub fn highest_switch(&self) -> u8 {
        self.highest_switch
    }

    /// Where a teleporter leads to
    pub fn tele_outs(&self, number: u8) -> &[Vec2] {
        self.tele_outs.get(&number).map_or(&[], Vec::as_slice)
    }

    /// Whether there are teleporters that go to the last checkpoint
    pub fn has_checkpoints(&self) -> bool {
        !self.tele_check_outs.is_empty()
    }

    pub fn tele_check_outs(&self, number: u8) -> &[Vec2] {
        self.tele_check_outs.get(&number).map_or(&[], Vec::as_slice)
    }

    /// Closes a part of a door, or opens it with an empty tile.
    pub fn set_door(&mut self, at: Vec2, tile: Tile, number: u8) {
        let i = self.tile_at(at);
        if let Some(doors) = &mut self.doors {
            Arc::make_mut(doors)[i] = DoorTile { tile, number };
        }
    }

    /// The index of the closest tile
    pub fn tile_at(&self, at: Vec2) -> usize {
        self.tile_at_pixel(round(at.x), round(at.y))
    }

    fn tile_at_pixel(&self, x: i32, y: i32) -> usize {
        let x = (x / 32).clamp(0, self.width - 1);
        let y = (y / 32).clamp(0, self.height - 1);
        y as usize * self.width as usize + x as usize
    }

    /// Like [`Self::tile_at`], but without rounding first. The original uses both.
    pub(crate) fn tile_below(&self, at: Vec2) -> usize {
        self.tile_at_pixel(at.x as i32, at.y as i32)
    }

    /// The tile at the position, if anything in it or next to it could affect a tee
    pub fn active_tile_at(&self, at: Vec2) -> Option<usize> {
        let i = self.tile_below(at);
        self.is_active(i).then_some(i)
    }

    /// All active tiles on the way, so that none is skipped by moving fast
    pub fn active_tiles_between(&self, from: Vec2, to: Vec2) -> Vec<usize> {
        let distance = from.distance(to);
        if distance == 0.0 {
            return self.active_tile_at(to).into_iter().collect();
        }
        let mut found = Vec::new();
        let mut last = 0;
        for step in 0..(distance + 1.0) as i32 {
            let i = self.tile_below(from.mix(to, step as f32 / distance));
            if i != last && self.is_active(i) {
                found.push(i);
                last = i;
            }
        }
        found
    }

    fn is_active(&self, i: usize) -> bool {
        let known = |t: Tile| {
            (tile::FREEZE..=tile::TELE_LASER_DISABLE).contains(&t.index)
                || (tile::LIVE_FREEZE..=tile::LIVE_UNFREEZE).contains(&t.index)
        };
        known(self.game[i])
            || known(self.front_tile(i))
            || matches!(
                self.tele_tile(i).kind,
                tile::TELE_IN
                    | tile::TELE_IN_EVIL
                    | tile::TELE_CHECK_IN_EVIL
                    | tile::TELE_CHECK
                    | tile::TELE_CHECK_IN
            )
            || self.speedup_tile(i).force > 0
            || self.doors.as_ref().is_some_and(|d| d[i].tile.index != 0)
            || self.switch_tile(i).kind != 0
            || self.tune_tile(i).kind != 0
            || self.is_next_to_stopper(i)
    }

    fn is_next_to_stopper(&self, i: usize) -> bool {
        let (width, count) = (self.width as usize, self.game.len());
        let inside = |at: usize| if at < count { at } else { i };
        // The first tile does not count as a neighbour, as in the original.
        let before = |distance| match i.checked_sub(distance) {
            Some(at) if at > 0 => at,
            _ => i,
        };
        let neighbours = [
            (inside(i + 1), ROTATION_270),
            (before(1), ROTATION_90),
            (inside(i + width), ROTATION_0),
            (before(width), ROTATION_180),
        ];
        neighbours.iter().any(|(at, towards)| {
            let stops = |t: Tile| {
                t.index == tile::STOPA
                    || t.index == tile::STOPS
                    || t.index == tile::STOP && t.flags == *towards
            };
            stops(self.game[*at])
                || stops(self.front_tile(*at))
                || self.doors.as_ref().is_some_and(|d| stops(d[*at].tile))
        })
    }

    pub fn game_tile(&self, i: usize) -> Tile {
        self.game[i]
    }

    pub fn front_tile(&self, i: usize) -> Tile {
        self.front.as_ref().map_or(Tile::default(), |f| f[i])
    }

    pub fn tele_tile(&self, i: usize) -> TypedTile {
        self.tele.as_ref().map_or(TypedTile::default(), |t| t[i])
    }

    pub fn speedup_tile(&self, i: usize) -> SpeedupTile {
        self.speedup
            .as_ref()
            .map_or(SpeedupTile::default(), |s| s[i])
    }

    pub fn switch_tile(&self, i: usize) -> SwitchTile {
        self.switch.as_ref().map_or(SwitchTile::default(), |s| s[i])
    }

    pub fn tune_tile(&self, i: usize) -> TypedTile {
        self.tune.as_ref().map_or(TypedTile::default(), |t| t[i])
    }

    fn solid_pixel(&self, x: i32, y: i32) -> Option<Solid> {
        if self.quads.has_solid() {
            if let Some(quad) = self.quads.solid_at(vec2(x as f32, y as f32)) {
                return Some(Solid::Quad(quad));
            }
        }
        self.is_solid_pixel(x, y).then_some(Solid::Tile)
    }

    fn is_solid_pixel(&self, x: i32, y: i32) -> bool {
        let index = self.game[self.tile_at_pixel(x, y)].index;
        index == tile::SOLID || index == tile::NOHOOK
    }

    pub(crate) fn is_solid_tile(&self, at: Vec2) -> bool {
        self.is_solid_pixel(round(at.x), round(at.y))
    }

    pub(crate) fn solid_at(&self, at: Vec2) -> Option<Solid> {
        self.solid_pixel(round(at.x), round(at.y))
    }

    pub fn is_solid(&self, at: Vec2) -> bool {
        self.solid_at(at).is_some()
    }

    /// Whether one of the corners of a box is in something solid
    pub fn is_box_stuck(&self, at: Vec2, size: Vec2) -> bool {
        self.stops_box(at, size).is_some()
    }

    /// What one of the corners of a box is in
    pub(crate) fn stops_box(&self, at: Vec2, size: Vec2) -> Option<Solid> {
        let size = size * 0.5;
        self.solid_at(vec2(at.x - size.x, at.y - size.y))
            .or_else(|| self.solid_at(vec2(at.x + size.x, at.y - size.y)))
            .or_else(|| self.solid_at(vec2(at.x - size.x, at.y + size.y)))
            .or_else(|| self.solid_at(vec2(at.x + size.x, at.y + size.y)))
            .or_else(|| {
                let rules = self.quads.rules();
                let is_whole = rules.has_solid_box || rules.smooth_solids;
                let has_box = self.quads.has_solid() && is_whole;
                let quad = has_box.then(|| self.quads.solid_in_box(at, size));
                quad.flatten().map(Solid::Quad)
            })
    }

    pub fn is_on_ground(&self, at: Vec2, size: f32) -> bool {
        self.ground(at, size).is_some()
    }

    /// Whether it stands on something that stays there
    pub(crate) fn is_on_tiles(&self, at: Vec2, size: f32) -> bool {
        self.ground(at, size) == Some(Solid::Tile)
    }

    fn ground(&self, at: Vec2, size: f32) -> Option<Solid> {
        let y = at.y + size / 2.0 + 5.0;
        self.solid_at(vec2(at.x + size / 2.0, y))
            .or_else(|| self.solid_at(vec2(at.x - size / 2.0, y)))
            .or_else(|| self.quads.below(at, size).map(Solid::Quad))
    }

    /// Moves a box until it hits something. Says whether it bounced off the ground.
    pub fn move_box(
        &self,
        at: &mut Vec2,
        velocity: &mut Vec2,
        size: Vec2,
        elasticity: Vec2,
    ) -> bool {
        if self.quads.has_solid() && self.quads.rules().smooth_solids {
            return self.move_box_smoothly(at, velocity, size, elasticity);
        }
        if self.quads.has_solid() {
            return self.move_box_with_quads(at, velocity, size, elasticity);
        }
        let mut bounced = false;
        let distance = velocity.length();
        if distance <= 0.00001 || distance.is_nan() {
            return false;
        }
        let steps = truncate(distance);
        let fraction = 1.0 / (steps + 1) as f32;
        let elasticity = vec2(elasticity.x.clamp(-1.0, 1.0), elasticity.y.clamp(-1.0, 1.0));
        for _ in 0..=steps {
            if *velocity == Vec2::ZERO {
                break;
            }
            let mut new = *at + *velocity * fraction;
            // The step can be too small to change anything.
            if new == *at {
                break;
            }
            if self.is_box_stuck(new, size) {
                let old = *at;
                let mut hits = [
                    self.is_box_stuck(vec2(old.x, new.y), size),
                    self.is_box_stuck(vec2(new.x, old.y), size),
                ];
                if hits == [false; 2] {
                    // Exactly a corner
                    hits = [true; 2];
                }
                if hits[0] {
                    bounced |= elasticity.y > 0.0 && velocity.y > 0.0;
                    new.y = old.y;
                    velocity.y *= -elasticity.y;
                }
                if hits[1] {
                    new.x = old.x;
                    velocity.x *= -elasticity.x;
                }
            }
            *at = new;
        }
        bounced
    }

    /// The same for maps with solid quads, which carry what stands on them.
    fn move_box_with_quads(
        &self,
        at: &mut Vec2,
        velocity: &mut Vec2,
        size: Vec2,
        elasticity: Vec2,
    ) -> bool {
        let carried = |at: Vec2| {
            let quad = self.quads.below(at, size.x);
            let feet = vec2(at.x, at.y + size.y * 0.55);
            quad.and_then(|i| self.quads.solid(i))
                .map_or(0.0, |quad| quad.carries(feet))
        };
        let mut grounded = false;
        let distance = velocity.length();
        let is_carried = carried(*at) != 0.0;
        if distance.is_nan() || distance <= 0.00001 && !is_carried {
            return false;
        }
        let steps = truncate(distance);
        let fraction = 1.0 / (steps + 1) as f32;
        let elasticity = vec2(elasticity.x.clamp(-1.0, 1.0), elasticity.y.clamp(-1.0, 1.0));
        for _ in 0..=steps {
            if *velocity == Vec2::ZERO && !is_carried {
                break;
            }
            let old = *at;
            let mut new = old + *velocity * fraction;
            new.x += carried(old) * fraction;
            if new == old {
                break;
            }
            if self.is_box_stuck(new, size) {
                let below = self.stops_box(vec2(old.x, new.y), size);
                let beside = self.stops_box(vec2(new.x, old.y), size);
                let is_corner = below.is_none() && beside.is_none();
                if below.is_some() || is_corner {
                    let bounces = elasticity.y > 0.0 || matches!(below, Some(Solid::Quad(_)));
                    grounded |= bounces && velocity.y > 0.0;
                    new.y = old.y;
                    velocity.y *= -elasticity.y;
                }
                if beside.is_some() || is_corner {
                    new.x = old.x;
                    velocity.x *= -elasticity.x;
                }
            }
            *at = new;
        }
        grounded
    }

    /// Follows the hook from one position to another.
    pub fn intersect_hook(&self, from: Vec2, to: Vec2) -> Hit {
        let steps = (from.distance(to) + 1.0) as i32;
        let behind = behind(from, to);
        for i in 0..=steps {
            let position = from.mix(to, i as f32 / steps as f32);
            let (x, y) = (round(position.x), round(position.y));
            let tele = self.tele_tile(self.tile_at_pixel(x, y));
            let wanted = match self.rules.old_teleport_hook {
                true => tile::TELE_IN,
                false => tile::TELE_IN_HOOK,
            };
            let mut hit = Hit {
                index: 0,
                position,
                tele: 0,
                quad: None,
            };
            let solid = || self.solid_pixel(x, y);
            if tele.kind == wanted && tele.number != 0 {
                hit.index = tile::TELE_IN_HOOK;
                hit.tele = tele.number;
            } else if let Some(solid) = solid() {
                if !self.is_hook_through([x, y], behind, from, to) {
                    (hit.index, hit.quad) = match solid {
                        Solid::Tile => (self.game[self.tile_at_pixel(x, y)].index, None),
                        Solid::Quad(i) if self.quads.can_be_hooked(i) => (tile::SOLID, Some(i)),
                        Solid::Quad(i) => (tile::NOHOOK, Some(i)),
                    };
                }
            } else if self.blocks_hook([x, y], from, to) {
                hit.index = tile::NOHOOK;
            }
            if hit.index != 0 {
                return hit;
            }
        }
        Hit {
            index: 0,
            position: to,
            tele: 0,
            quad: None,
        }
    }

    /// Whether the hook can enter something solid here
    fn is_hook_through(&self, [x, y]: [i32; 2], behind: [i32; 2], from: Vec2, to: Vec2) -> bool {
        let front = self.front_tile(self.tile_at_pixel(x, y));
        if front.index == tile::THROUGH_ALL || front.index == tile::THROUGH_CUT {
            return true;
        }
        if front.index == tile::THROUGH_DIR && points_along(front.flags, from, to) {
            return true;
        }
        let i = self.tile_at_pixel(x + behind[0], y + behind[1]);
        self.game[i].index == tile::THROUGH || self.front_tile(i).index == tile::THROUGH
    }

    /// Whether the hook cannot pass here although it is not solid
    fn blocks_hook(&self, [x, y]: [i32; 2], from: Vec2, to: Vec2) -> bool {
        let i = self.tile_at_pixel(x, y);
        [self.game[i], self.front_tile(i)].iter().any(|t| {
            t.index == tile::THROUGH_ALL
                || t.index == tile::THROUGH_DIR && points_along(t.flags, to, from)
        })
    }

    /// Where stoppers and closed doors keep a tee from going. `center` replaces the tile at the
    /// position.
    pub fn restrictions(
        &self,
        is_switch_active: Option<&dyn Fn(u8) -> bool>,
        at: Vec2,
        distance: f32,
        center: Option<usize>,
    ) -> Restrictions {
        let directions = [
            (vec2(0.0, 0.0), Restrictions::NONE),
            (vec2(1.0, 0.0), Restrictions::RIGHT),
            (vec2(0.0, 1.0), Restrictions::DOWN),
            (vec2(-1.0, 0.0), Restrictions::LEFT),
            (vec2(0.0, -1.0), Restrictions::UP),
        ];
        let mut all = Restrictions::NONE;
        for (direction, mask) in directions {
            let here = mask == Restrictions::NONE;
            let i = match center.filter(|_| here) {
                Some(center) => center,
                None => self.tile_at(at + direction * distance),
            };
            let mut add = |tile: Tile| {
                let found = Restrictions::of_tile(tile.index, tile.flags);
                // Stoppers only keep tees from moving onto them, except for one-way ones, which
                // also work while a tee is on them.
                all = all.or(match here && tile.index == tile::STOP {
                    true => found,
                    false => found.and(mask),
                });
            };
            add(self.game[i]);
            add(self.front_tile(i));
            if let (Some(is_active), Some(doors)) = (is_switch_active, &self.doors) {
                let door = doors[i];
                if door.tile.index != 0
                    && door.number <= self.highest_switch
                    && is_active(door.number)
                {
                    add(door.tile);
                }
            }
        }
        all
    }
}

/// Whether the way to the target is where the arrow of a directional tile points to
fn points_along(flags: u8, from: Vec2, to: Vec2) -> bool {
    match flags {
        ROTATION_0 => from.y > to.y,
        ROTATION_90 => from.x < to.x,
        ROTATION_180 => from.y < to.y,
        ROTATION_270 => from.x > to.x,
        _ => false,
    }
}

/// The way to the tile that the hook comes from
fn behind(from: Vec2, to: Vec2) -> [i32; 2] {
    let way = from - to;
    if way.x.abs() > way.y.abs() {
        [if way.x < 0.0 { -32 } else { 32 }, 0]
    } else {
        [0, if way.y < 0.0 { -32 } else { 32 }]
    }
}
