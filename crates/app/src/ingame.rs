//! Shows weapons, shields, hearts, flags and doors as they look in the game.

use crate::app::Editor;
use crate::render::{INGAME, Renderer};
use ddmap::*;
use session::Change;
use std::collections::BTreeMap;

/// Tile of the first entity
pub const ENTITIES: u8 = 191;
const DOOR: u8 = ENTITIES + 49;
/// Lasers next to a door, which make it 3, 6 or 9 tiles long
const LASERS: std::ops::RangeInclusive<u8> = ENTITIES + 19..=ENTITIES + 21;
const NINJA: u8 = ENTITIES + 10;
const FLAGS: std::ops::RangeInclusive<u8> = ENTITIES + 4..=ENTITIES + 5;
const TILE: f32 = 32.0;
/// DDNet's default colors of doors
const DOOR_OUTLINE: [i32; 4] = [0, 34, 25, 255];
const DOOR_INNER: [i32; 4] = [164, 226, 211, 255];

/// Which layers were shown in what way when the quads were made
type Key = (u64, bool, [Option<Id>; 3]);

/// Pictures and lasers
type Found = [Vec<Quad>; 2];

#[derive(Default)]
pub struct State {
    shown: Option<Key>,
    /// By layer, row and column of the blocks. Searching a huge map takes longer than a frame, so
    /// only blocks that were changed are searched again.
    found: BTreeMap<(usize, u32, u32), Found>,
}

/// The part of game.png (x, y, width and height of 32 x 16 squares) and the size in the game
pub fn sprite(tile: u8, freeze: bool) -> Option<([i32; 4], f32)> {
    Some(match tile.checked_sub(ENTITIES)? {
        4 => ([16, 8, 4, 8], 0.0),
        5 => ([12, 8, 4, 8], 0.0),
        6 => ([12, 2, 2, 2], 64.0),
        7 if freeze => ([6, 2, 2, 2], 64.0),
        7 => ([10, 2, 2, 2], 64.0),
        8 => ([2, 6, 8, 2], 96.0),
        9 => ([2, 8, 7, 2], 96.0),
        10 => ([2, 10, 8, 2], 128.0),
        11 => ([2, 12, 7, 3], 92.0),
        35 if freeze => ([15, 2, 2, 2], 64.0),
        36 if freeze => ([17, 2, 2, 2], 64.0),
        37 if freeze => ([10, 10, 2, 2], 64.0),
        38 if freeze => ([19, 2, 2, 2], 64.0),
        _ => return None,
    })
}

fn quad(corners: [[f32; 2]; 4]) -> Quad {
    let [a, b, c, d] = corners.map(|p| p.map(|v| (v * 1024.0).round() as i32));
    Quad::new(Id(0), [a, b, c, d, a])
}

/// The picture of an entity. `freeze` is whether hearts freeze, as in DDNet.
fn entity(cell: Cell, x: i32, y: i32, freeze: bool) -> Option<Quad> {
    let ([left, top, width, height], size) = sprite(cell.index, freeze)?;
    let mut center = [x, y].map(|v| (v as f32 + 0.5) * TILE);
    let is_flag = FLAGS.contains(&cell.index);
    let flags = if is_flag { 0 } else { cell.flags };
    let turned = flags & TILEFLAG_ROTATE != 0;
    let [w, h] = match is_flag {
        true => [42.0, 84.0],
        false => {
            let length = (width as f32).hypot(height as f32);
            [width, height].map(|v| v as f32 / length * size)
        }
    };
    if is_flag {
        center[1] -= h / 2.0 * 0.75;
    }
    if cell.index == NINJA {
        let flipped = flags & TILEFLAG_XFLIP != 0;
        center[turned as usize] += if flipped { 10.0 } else { -10.0 };
    }
    let corners = [[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]].map(|[x, y]| {
        let [x, y] = [x * w / 2.0, y * h / 2.0];
        let [x, y] = if turned { [-y, x] } else { [x, y] };
        [center[0] + x, center[1] + y]
    });
    let mut quad = quad(corners);
    let sides = |start: i32, length: i32, count: i32, flipped: bool| {
        let sides = [start, start + length].map(|v| v * 1024 / count);
        if flipped { [sides[1], sides[0]] } else { sides }
    };
    let u = sides(left, width, 32, flags & TILEFLAG_XFLIP != 0);
    let v = sides(top, height, 16, flags & TILEFLAG_YFLIP != 0);
    quad.texcoords = [[u[0], v[0]], [u[1], v[0]], [u[0], v[1]], [u[1], v[1]]];
    Some(quad)
}

/// The lasers of a door go in the direction of each laser tile around it.
fn doors(tiles: &Tiles, x: i32, y: i32, quads: &mut Vec<Quad>) {
    let from = [x, y].map(|v| (v as f32 + 0.5) * TILE);
    let around = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| [dx, dy]));
    for [dx, dy] in around {
        let laser = tiles.get(x + dx, y + dy).map_or(0, |c| c.index);
        if !LASERS.contains(&laser) {
            continue;
        }
        let tiles = (laser - LASERS.start() + 1) as f32 * 3.0;
        let length = (dx as f32).hypot(dy as f32);
        let direction = [dx as f32 / length, dy as f32 / length];
        for (color, half, start) in [(DOOR_OUTLINE, 7.0, 0.0), (DOOR_INNER, 5.0, 1.0)] {
            let at = |along: f32, side: f32| {
                [
                    from[0] + direction[0] * along - direction[1] * side,
                    from[1] + direction[1] * along + direction[0] * side,
                ]
            };
            let end = tiles * TILE;
            let mut laser = quad([
                at(start, -half),
                at(end, -half),
                at(start, half),
                at(end, half),
            ]);
            laser.colors = [color; 4];
            quads.push(laser);
        }
        for (color, half) in [(DOOR_OUTLINE, 8.0), (DOOR_INNER, 6.0)] {
            let [x, y] = from;
            let mut head = quad([
                [x - half, y - half],
                [x + half, y - half],
                [x - half, y + half],
                [x + half, y + half],
            ]);
            head.colors = [color; 4];
            quads.push(head);
        }
    }
}

/// The pictures and the lasers in a block of a layer
fn collect(tiles: &Tiles, [bx, by]: [u32; 2], freeze: bool) -> Found {
    let [mut pictures, mut lasers] = Found::default();
    if tiles.is_block_empty([bx, by]) {
        return [pictures, lasers];
    }
    for (i, cell) in tiles.read_block([bx, by]).into_iter().enumerate() {
        let i = i as u32;
        let (x, y) = (bx * BLOCK + i % BLOCK, by * BLOCK + i / BLOCK);
        if cell.index < ENTITIES || x >= tiles.width || y >= tiles.height {
            continue;
        }
        let (x, y) = (x as i32, y as i32);
        if cell.index == DOOR {
            doors(tiles, x, y, &mut lasers);
        } else if tiles.kind != TilesKind::Switch || !FLAGS.contains(&cell.index) {
            pictures.extend(entity(cell, x, y, freeze));
        }
    }
    [pictures, lasers]
}

/// The blocks with these tiles, and with those next to them, as they decide about doors
fn blocks(tiles: &Tiles, min: [u16; 2], max: [u16; 2]) -> impl Iterator<Item = [u32; 2]> {
    let counts = tiles.block_counts();
    let range = |i: usize| {
        let first = (min[i] as u32).saturating_sub(1) / BLOCK;
        first..((max[i] as u32 + 1) / BLOCK + 1).min(counts[i])
    };
    let columns = range(0);
    range(1).flat_map(move |y| columns.clone().map(move |x| [x, y]))
}

impl State {
    /// Looks at some blocks of a layer again. Returns whether something is different there.
    fn search(
        &mut self,
        place: usize,
        tiles: &Tiles,
        freeze: bool,
        blocks: impl Iterator<Item = [u32; 2]>,
    ) -> bool {
        let mut is_different = false;
        for [x, y] in blocks {
            let key = (place, y, x);
            let found = collect(tiles, [x, y], freeze);
            let old = match found.iter().all(Vec::is_empty) {
                true => self.found.remove(&key),
                false if self.found.get(&key) == Some(&found) => continue,
                false => {
                    self.found.insert(key, found);
                    is_different = true;
                    continue;
                }
            };
            is_different |= old.is_some();
        }
        is_different
    }
}

impl Editor {
    /// Finds the entities again if something about them has changed.
    pub fn update_ingame(&mut self, renderer: &mut Renderer, changes: &[Change]) {
        if !self.settings.show_ingame {
            self.canvas.ingame = State::default();
            return;
        }
        let map = self.doc.session.map();
        let freeze = self.entities.has_ddnet_tiles();
        let kinds = [TilesKind::Game, TilesKind::Front, TilesKind::Switch];
        let layers = kinds.map(|k| {
            map.physics_layer(k)
                .filter(|l| !self.doc.hidden.contains(&l.id))
        });
        let key = (self.doc.id, freeze, layers.map(|l| l.map(|l| l.id)));
        let state = &mut self.canvas.ingame;
        let is_new = state.shown != Some(key) || changes.contains(&Change::Map);
        if is_new {
            state.found.clear();
        }
        let mut is_different = is_new;
        for (place, layer) in layers.into_iter().enumerate() {
            let Some((id, tiles)) = layer.and_then(|l| Some((l.id, l.tiles()?))) else {
                continue;
            };
            let whole = ([0; 2], [u16::MAX; 2]);
            let areas = changes.iter().filter_map(|change| match change {
                Change::Cells { layer, min, max } if *layer == id => Some((*min, *max)),
                Change::Layer(layer) if *layer == id => Some(whole),
                _ => None,
            });
            let areas = match is_new {
                true => vec![whole],
                false => areas.collect(),
            };
            for (min, max) in areas {
                if (min, max) == whole {
                    // It can be smaller than before.
                    state.found.retain(|(p, ..), _| *p != place);
                    is_different = true;
                }
                is_different |= state.search(place, tiles, freeze, blocks(tiles, min, max));
            }
        }
        if !is_different {
            return;
        }
        for (i, id) in INGAME.into_iter().enumerate() {
            let quads: Vec<_> = state.found.values().flat_map(|f| &f[i]).cloned().collect();
            renderer.upload_quads(id, &quads);
        }
        self.canvas.ingame.shown = Some(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(index: u8, flags: u8) -> Cell {
        Cell {
            index,
            flags,
            ..Default::default()
        }
    }

    #[test]
    fn hearts_freeze_only_in_ddnet() {
        let at = |freeze| {
            entity(cell(ENTITIES + 7, 0), 0, 0, freeze)
                .unwrap()
                .texcoords[0][0]
        };
        assert_eq!((at(true), at(false)), (6 * 32, 10 * 32));
        assert!(entity(cell(ENTITIES + 35, 0), 0, 0, false).is_none());
        assert!(entity(cell(1, 0), 0, 0, true).is_none());
    }

    #[test]
    fn rotated_weapons_stay_in_the_middle_of_the_tile() {
        for flags in [0, TILEFLAG_ROTATE, TILEFLAG_XFLIP | TILEFLAG_ROTATE] {
            let quad = entity(cell(ENTITIES + 8, flags), 1, 2, true).unwrap();
            let middle = [0, 1].map(|i| (quad.points[0][i] + quad.points[3][i]) as f32 / 2048.0);
            assert_eq!(middle.map(f32::round), [48.0, 80.0]);
            let wide = quad.points[0][0].abs_diff(quad.points[3][0]);
            let high = quad.points[0][1].abs_diff(quad.points[3][1]);
            assert_eq!(wide > high, flags & TILEFLAG_ROTATE == 0);
        }
    }

    #[test]
    fn doors_end_after_some_tiles() {
        let mut tiles = Tiles::new(TilesKind::Switch, 20, 20);
        tiles.set(5, 5, cell(DOOR, 0));
        assert!(collect(&tiles, [0; 2], true)[1].is_empty());
        tiles.set(6, 5, cell(ENTITIES + 20, 0));
        let quads = collect(&tiles, [0; 2], true);
        assert!(quads[0].is_empty());
        let right = quads[1].iter().flat_map(|q| q.points).map(|p| p[0]).max();
        assert_eq!(right, Some((5 * 32 + 16 + 6 * 32) * 1024));
    }

    #[test]
    fn only_changed_blocks_are_searched_again() {
        let mut tiles = Tiles::new(TilesKind::Switch, 200, 100);
        // The door is at the left edge of the second block.
        tiles.set(64, 5, cell(DOOR, 0));
        tiles.set(150, 90, cell(ENTITIES + 8, 0));
        let mut state = State::default();
        let all = |tiles: &Tiles| blocks(tiles, [0; 2], [u16::MAX; 2]).collect::<Vec<_>>();
        assert!(state.search(0, &tiles, true, all(&tiles).into_iter()));
        assert_eq!(state.found.len(), 1);
        // Its laser is in the first one.
        tiles.set(63, 5, cell(ENTITIES + 20, 0));
        let around: Vec<_> = blocks(&tiles, [63, 5], [63, 5]).collect();
        assert_eq!(around, [[0, 0], [1, 0]]);
        assert!(state.search(0, &tiles, true, around.clone().into_iter()));
        assert!(!state.search(0, &tiles, true, around.into_iter()));
        let mut fresh = State::default();
        fresh.search(0, &tiles, true, all(&tiles).into_iter());
        assert!(state.found == fresh.found);
        tiles.set(150, 90, Cell::default());
        assert!(state.search(0, &tiles, true, blocks(&tiles, [150, 90], [150, 90])));
        assert_eq!(state.found.len(), 1);
    }
}
