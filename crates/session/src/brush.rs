//! Picking up, transforming and painting tiles, with the rules of the DDNet editor.

use crate::shapes::Region;
use crate::tiles::*;
use crate::{Op, Session};
use ddmap::*;

/// Values given to newly picked special tiles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Numbers {
    pub tele: u8,
    pub tele_checkpoint: u8,
    pub switch: u8,
    pub switch_delay: u8,
    pub tune: u8,
    pub force: u8,
    pub max_speed: u8,
    pub angle: i16,
}

impl Default for Numbers {
    fn default() -> Self {
        Self {
            tele: 1,
            tele_checkpoint: 1,
            switch: 1,
            switch_delay: 0,
            tune: 1,
            force: 50,
            max_speed: 0,
            angle: 0,
        }
    }
}

impl Numbers {
    /// Cell for a tile that was picked from the tileset.
    pub fn picked(&self, kind: TilesKind, index: u8) -> Cell {
        let mut cell = Cell {
            index,
            ..Default::default()
        };
        if index == 0 || !is_valid(kind, index) {
            return cell;
        }
        match kind {
            TilesKind::Tele if is_tele_checkpoint(index) => cell.number = self.tele_checkpoint,
            TilesKind::Tele if tele_uses_number(index) => cell.number = self.tele,
            TilesKind::Switch => (cell.number, cell.extra) = (self.switch, self.switch_delay),
            TilesKind::Tune => cell.number = self.tune,
            TilesKind::Speedup => {
                (cell.number, cell.extra, cell.angle) = (self.force, self.max_speed, self.angle);
            }
            _ => {}
        }
        cell
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Brush {
    pub tiles: Tiles,
    /// The layer that it was copied from, and how many were selected then
    pub source: Option<(Id, usize)>,
    /// Which tiles belong to it, if it is not a rectangle
    pub mask: Option<Region>,
}

impl From<Tiles> for Brush {
    fn from(tiles: Tiles) -> Self {
        Self {
            tiles,
            source: None,
            mask: None,
        }
    }
}

/// Copies an area of several layers at once, for each of which it is given where it starts. All of
/// the copies have the same size, and there is none of layers that do not reach into the area.
/// `region` limits them to a shape.
pub fn grab_layers(
    map: &Map,
    layers: &[(Id, [i32; 2])],
    [x, y, w, h]: [i32; 4],
    region: Option<&Region>,
    hookthrough: bool,
) -> Vec<Brush> {
    let tiles = |id| map.layer(id).and_then(Layer::tiles);
    let parts: Vec<_> = layers
        .iter()
        .filter_map(|&(id, [dx, dy])| {
            let tiles = tiles(id)?;
            let (left, top) = (x.max(dx), y.max(dy));
            let right = (x + w).min(dx.saturating_add(tiles.width as i32));
            let bottom = (y + h).min(dy.saturating_add(tiles.height as i32));
            let is_inside = left < right && top < bottom;
            is_inside.then_some((id, tiles, [dx, dy], [left, top, right, bottom]))
        })
        .collect();
    let edges = parts.iter().map(|p| p.3);
    let Some([left, top, right, bottom]) = edges.reduce(|a, b| {
        let [left, top] = [0, 1].map(|i| a[i].min(b[i]));
        let [right, bottom] = [2, 3].map(|i| a[i].max(b[i]));
        [left, top, right, bottom]
    }) else {
        return vec![];
    };
    // With both of its layers, special hookthrough is copied as it is.
    let has_front = parts.iter().any(|p| p.1.kind == TilesKind::Front);
    let front = map.physics_layer(TilesKind::Front).and_then(Layer::tiles);
    let front = front.filter(|_| hookthrough && !has_front);
    let mask = region.map(|r| r.cut([left, top, right - left, bottom - top]));
    let copy = |&(id, from, [dx, dy], _): &(Id, &Tiles, [i32; 2], [i32; 4])| {
        let size = [right - left, bottom - top].map(|v| v as u32);
        let front = front.filter(|_| from.kind == TilesKind::Game);
        let tiles = Tiles::from_fn(from.kind, size[0], size[1], |x, y| {
            let is_inside = |m: &Region| m.contains(x as i32, y as i32);
            if !mask.as_ref().is_none_or(is_inside) {
                return Cell::default();
            }
            let (x, y) = (left + x as i32 - dx, top + y as i32 - dy);
            let cell = from.get(x, y).unwrap_or_default();
            // As in DDNet, it is one tile of the game layer, so that painting it gives both again.
            let on_front = front.and_then(|f| f.get(x, y));
            let on_front = on_front.filter(|f| f.index == THROUGH_CUT);
            on_front
                .filter(|_| matches!(cell.index, 0 | NOHOOK))
                .unwrap_or(cell)
        });
        Brush {
            tiles,
            source: Some((id, layers.len())),
            mask: mask.clone(),
        }
    };
    parts.iter().map(copy).collect()
}

/// Which brush belongs to each of the layers. Those that did not reach into the copied area are
/// left out.
pub fn brushes_for(brushes: &[Brush], layers: &[(Id, TilesKind)]) -> Vec<(Id, Option<usize>)> {
    let source = |b: &Brush| b.source.map(|s| s.0);
    let from = |id| brushes.iter().position(|b| source(b) == Some(id));
    let selected = brushes.first().and_then(|b| b.source).map(|s| s.1);
    let is_same = selected == Some(layers.len()) && layers.iter().any(|l| from(l.0).is_some());
    let count = layers.len();
    let layers = layers.iter().enumerate();
    layers
        .filter_map(|(i, &(id, kind))| {
            let brush = if brushes.is_empty() {
                None
            } else if brushes.len() == count {
                Some(i)
            } else if is_same {
                Some(from(id)?)
            } else {
                let fitting = || brushes.iter().position(|b| b.fits(kind));
                from(id).or_else(fitting).or(Some(0))
            };
            Some((id, brush))
        })
        .collect()
}

impl Brush {
    /// Copies the rectangle at the given tile position, limited to the layer.
    pub fn grab(from: &Tiles, x: i32, y: i32, w: i32, h: i32) -> Option<Self> {
        let (x0, y0) = (x.max(0), y.max(0));
        let (x1, y1) = (
            (x + w).min(from.width as i32),
            (y + h).min(from.height as i32),
        );
        if x0 >= x1 || y0 >= y1 {
            return None;
        }
        let (width, height) = ((x1 - x0) as u32, (y1 - y0) as u32);
        let tiles = Tiles::from_fn(from.kind, width, height, |x, y| {
            from.get(x0 + x as i32, y0 + y as i32).unwrap_or_default()
        });
        Some(tiles.into())
    }

    /// Copies a rectangle of the 16x16 tileset.
    pub fn pick(
        kind: TilesKind,
        numbers: &Numbers,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) -> Option<Self> {
        let palette = Tiles::from_fn(kind, 16, 16, |x, y| {
            numbers.picked(kind, (y * 16 + x) as u8)
        });
        Self::grab(&palette, x, y, w, h)
    }

    pub fn is_blank(&self) -> bool {
        self.tiles.used().all(|(_, _, c)| c.index == 0)
    }

    /// Game and front tiles are interchangeable, everything else only fits its own layer type.
    pub fn fits(&self, kind: TilesKind) -> bool {
        let class = |k| {
            if k == TilesKind::Front {
                TilesKind::Game
            } else {
                k
            }
        };
        class(self.tiles.kind) == class(kind)
    }

    fn flip(&mut self, horizontal: bool) {
        let old = &self.tiles;
        let (kind, last) = (old.kind, [old.width - 1, old.height - 1]);
        self.tiles = Tiles::from_fn(kind, old.width, old.height, |x, y| {
            let from = match horizontal {
                true => (last[0] - x, y),
                false => (x, last[1] - y),
            };
            let mut cell = old.get(from.0 as i32, from.1 as i32).unwrap_or_default();
            match kind {
                TilesKind::Tele | TilesKind::Tune => {}
                TilesKind::Speedup if cell.index == 0 => {}
                TilesKind::Speedup => {
                    let mirror = if horizontal { 180 } else { 360 };
                    cell.angle = (mirror - cell.angle % 360 + 360) % 360;
                }
                kind if kind.is_physics() && !is_rotatable(cell.index) => cell.flags = 0,
                _ => {
                    let sideways = cell.flags & TILEFLAG_ROTATE != 0;
                    cell.flags ^= if horizontal != sideways {
                        TILEFLAG_XFLIP
                    } else {
                        TILEFLAG_YFLIP
                    };
                }
            }
            cell
        });
        self.turn_mask(|x, y| match horizontal {
            true => [last[0] - x, y],
            false => [x, last[1] - y],
        });
    }

    /// Moves the tiles of the mask, where `from` tells which one was at a new position.
    fn turn_mask(&mut self, from: impl Fn(u32, u32) -> [u32; 2]) {
        let size = [self.tiles.width, self.tiles.height];
        if let Some(mask) = &mut self.mask {
            *mask = Region::from_fn(size, |x, y| {
                let [x, y] = from(x, y).map(|v| v as i32);
                mask.contains(x, y)
            });
        }
    }

    pub fn flip_x(&mut self) {
        self.flip(true);
    }

    pub fn flip_y(&mut self) {
        self.flip(false);
    }

    pub fn rotate_cw(&mut self) {
        let old = &self.tiles;
        let last = old.height - 1;
        self.tiles = Tiles::from_fn(old.kind, old.height, old.width, |x, y| {
            let from = (y as i32, (old.height - 1 - x) as i32);
            let mut cell = old.get(from.0, from.1).unwrap_or_default();
            match old.kind {
                TilesKind::Tele | TilesKind::Tune => {}
                TilesKind::Speedup if cell.index == 0 => {}
                TilesKind::Speedup => cell.angle = (cell.angle + 90).rem_euclid(360),
                kind if kind.is_physics() && !is_rotatable(cell.index) => cell.flags = 0,
                _ => {
                    if cell.flags & TILEFLAG_ROTATE != 0 {
                        cell.flags ^= TILEFLAG_XFLIP | TILEFLAG_YFLIP;
                    }
                    cell.flags ^= TILEFLAG_ROTATE;
                }
            }
            cell
        });
        self.turn_mask(|x, y| [y, last - x]);
    }

    pub fn rotate_ccw(&mut self) {
        (0..3).for_each(|_| self.rotate_cw());
    }

    /// Shift + mouse wheel: changes the numbers of special tiles, or the angle of speedups.
    pub fn adjust(&mut self, by: i16) {
        let kind = self.tiles.kind;
        self.tiles.change_all(|cell| {
            if cell.index == 0 {
                return;
            }
            match kind {
                TilesKind::Speedup => cell.angle = (cell.angle + by).rem_euclid(360),
                TilesKind::Tele | TilesKind::Switch | TilesKind::Tune if cell.number != 0 => {
                    cell.number = ((cell.number as i16 - 1 + by).rem_euclid(255) + 1) as u8;
                }
                _ => {}
            }
        });
    }

    /// Whether it has tiles that a layer should not have
    pub fn has_unused(&self, kind: TilesKind) -> bool {
        self.tiles.used().any(|(_, _, c)| !is_valid(kind, c.index))
    }

    /// Changes only the numbers of teleporters, switches and tune zones.
    pub fn renumber(&mut self, numbers: &Numbers) {
        let kind = self.tiles.kind;
        self.tiles.change_all(|cell| {
            if cell.index == 0 {
                return;
            }
            match kind {
                TilesKind::Tele | TilesKind::Switch | TilesKind::Tune => {
                    cell.number = numbers.picked(kind, cell.index).number;
                }
                _ => {}
            }
        });
    }

    /// Gives all tiles the current values, after those were edited.
    pub fn apply_numbers(&mut self, numbers: &Numbers) {
        let kind = self.tiles.kind;
        self.tiles.change_all(|cell| {
            if cell.index == 0 {
                return;
            }
            let fresh = numbers.picked(kind, cell.index);
            (cell.number, cell.extra, cell.angle) = match kind {
                TilesKind::Tele | TilesKind::Tune | TilesKind::Switch | TilesKind::Speedup => {
                    (fresh.number, fresh.extra, fresh.angle)
                }
                _ => (cell.number, cell.extra, cell.angle),
            };
        });
    }
}

/// What painting does to the map
#[derive(Debug, Clone, Copy)]
pub struct Rules {
    /// Whether existing tiles are replaced
    pub destructive: bool,
    /// Whether physics layers can have tiles that DDNet does not know
    pub any_tile: bool,
    /// Whether a hookthrough tile of the game layer consists of two tiles, like in DDNet
    pub hookthrough: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            destructive: true,
            any_tile: false,
            hookthrough: true,
        }
    }
}

/// Paints a `w` x `h` area at the given tile position, repeating the brush, or clears the area
/// if there is none. Without `destructive`, existing tiles are kept.
pub fn paint(
    session: &mut Session,
    layer: Id,
    brush: Option<&Brush>,
    area: [i32; 4],
    rules: Rules,
) {
    paint_inside(session, layer, brush, area, rules, |_, _| true);
}

/// The same for only a part of the area
pub fn paint_inside(
    session: &mut Session,
    layer: Id,
    brush: Option<&Brush>,
    [x, y, w, h]: [i32; 4],
    rules: Rules,
    is_inside: impl Fn(i32, i32) -> bool,
) {
    let tiles = session.map().layer(layer).and_then(Layer::tiles);
    if !tiles.is_some_and(|t| brush.is_none_or(|b| b.fits(t.kind))) {
        return;
    }
    let destructive = rules.destructive || brush.is_none_or(Brush::is_blank);
    let rules = Rules {
        destructive,
        ..rules
    };
    place(session, layer, [x, y, w, h], rules, |tx, ty| {
        if !is_inside(tx, ty) {
            return None;
        }
        let Some(Brush { tiles, mask, .. }) = brush else {
            return Some(Cell::default());
        };
        let bx = ((tx - x) as u32 % tiles.width) as i32;
        let by = ((ty - y) as u32 % tiles.height) as i32;
        let is_part = mask.as_ref().is_none_or(|m| m.contains(bx, by));
        tiles.get(bx, by).filter(|_| is_part)
    });
}

/// Sets the cells of an area, with the rules for tiles that belong together. Those for which `new`
/// returns nothing stay as they are.
pub(crate) fn place(
    session: &mut Session,
    layer: Id,
    [x, y, w, h]: [i32; 4],
    rules: Rules,
    new: impl Fn(i32, i32) -> Option<Cell>,
) {
    let map = session.map();
    let Some(tiles) = map.layer(layer).and_then(Layer::tiles) else {
        return;
    };
    let kind = tiles.kind;
    let front = map
        .physics_layer(TilesKind::Front)
        .map(|l| (l.id, l.tiles().unwrap()));
    let game = map.physics_layer(TilesKind::Game);
    let game_id = game.map(|l| l.id);
    let game = game.and_then(Layer::tiles);

    let mut cells = vec![];
    let mut front_cells = vec![];
    let mut game_cells = vec![];
    for ty in y.max(0)..y.saturating_add(h).min(tiles.height as i32) {
        for tx in x.max(0)..x.saturating_add(w).min(tiles.width as i32) {
            let Some(mut new) = new(tx, ty) else {
                continue;
            };
            if !rules.any_tile && !is_valid(kind, new.index) {
                new = Cell::default();
            }
            let old = tiles.get(tx, ty).unwrap_or_default();
            let on_front = front.and_then(|(_, t)| t.get(tx, ty)).unwrap_or_default();
            let mut occupied = old.index != 0;
            if rules.hookthrough && new.index == THROUGH_CUT {
                occupied |= match kind {
                    TilesKind::Game => on_front.index != 0,
                    TilesKind::Front => game
                        .and_then(|g| g.get(tx, ty))
                        .is_some_and(|c| c.index != 0),
                    _ => false,
                };
            }
            if occupied && !rules.destructive {
                continue;
            }
            let at = (tx as u16, ty as u16);
            if rules.hookthrough && kind == TilesKind::Game {
                // Special hookthrough consists of two tiles that are placed and removed together.
                if new.index == THROUGH_CUT {
                    front_cells.push((at.0, at.1, new));
                    new = Cell {
                        index: NOHOOK,
                        ..Default::default()
                    };
                } else if on_front.index == THROUGH_CUT {
                    front_cells.push((at.0, at.1, Cell::default()));
                }
            }
            if rules.hookthrough && kind == TilesKind::Front {
                let below = match (new.index, old.index) {
                    (THROUGH_CUT, _) => Some(NOHOOK),
                    (0, THROUGH_CUT) => Some(0),
                    _ => None,
                };
                let below = below.map(|index| Cell {
                    index,
                    ..Cell::default()
                });
                let before = game.and_then(|g| g.get(tx, ty));
                let below = below.filter(|new| before.is_some_and(|b| b != *new));
                game_cells.extend(below.map(|new| (at.0, at.1, new)));
            }
            if new != old {
                cells.push((at.0, at.1, new));
            }
        }
    }
    let front_id = front.map(|(id, _)| id);
    if !front_cells.is_empty() {
        let front_id = match front_id {
            Some(id) => id,
            None => match add_physics_layer(session, TilesKind::Front) {
                Some(id) => id,
                None => return,
            },
        };
        session.edit(
            "Brush",
            Op::SetCells {
                layer: front_id,
                cells: front_cells,
            },
        );
    }
    if let Some(layer) = game_id.filter(|_| !game_cells.is_empty()) {
        let cells = game_cells;
        session.edit("Brush", Op::SetCells { layer, cells });
    }
    if !cells.is_empty() {
        session.edit("Brush", Op::SetCells { layer, cells });
    }
}

pub fn add_physics_layer(session: &mut Session, kind: TilesKind) -> Option<Id> {
    let id = session.new_id();
    let group = session.map().game_group()?;
    let game = session.map().physics_layer(TilesKind::Game)?.tiles()?;
    let layer = Layer {
        id,
        props: LayerProps {
            name: kind.name().into(),
            ..Default::default()
        },
        content: LayerContent::Tiles(Tiles::new(kind, game.width, game.height)),
    };
    let op = Op::InsertLayer {
        group: group.id,
        index: group.layers.len() as u32,
        layer: Box::new(layer),
    };
    session
        .edit(&format!("Add {} layer", kind.name()), op)
        .then_some(id)
}
