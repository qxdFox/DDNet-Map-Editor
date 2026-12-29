//! Finding the numbers of teleporters, switches and tune zones.

use crate::tiles::*;
use ddmap::*;

/// Tiles closer than this belong together when going from one to the next.
const CLUSTER: i64 = 10;

/// Whether the number of a tile means something. Checkpoints are counted separately.
fn uses_number(kind: TilesKind, index: u8, checkpoint: bool) -> bool {
    index != 0
        && is_valid(kind, index)
        && match kind {
            TilesKind::Tele => tele_uses_number(index) && is_tele_checkpoint(index) == checkpoint,
            TilesKind::Switch => !matches!(index, JUMP | 19 | 20 | 98 | 99),
            TilesKind::Tune => true,
            _ => false,
        }
}

/// Which numbers occur in a layer
pub fn used(tiles: &Tiles, checkpoint: bool) -> [bool; 256] {
    let mut used = [false; 256];
    for cell in tiles.cells.iter() {
        if uses_number(tiles.kind, cell.index, checkpoint) {
            used[cell.number as usize] = true;
        }
    }
    used
}

pub fn next_free(tiles: &Tiles, checkpoint: bool) -> Option<u8> {
    let used = used(tiles, checkpoint);
    (1..=255).find(|n| !used[*n as usize])
}

/// The next tile with a number after a position, preferably one that is not right next to it. After
/// the last one it starts again.
pub fn find(tiles: &Tiles, number: u8, after: Option<[i32; 2]>) -> Option<[i32; 2]> {
    let width = tiles.width as usize;
    let matches = |i: &usize| {
        let cell = &tiles.cells[*i];
        let used = |checkpoint| uses_number(tiles.kind, cell.index, checkpoint);
        number != 0 && cell.number == number && (used(false) || used(true))
    };
    let position = |i: usize| [(i % width) as i32, (i / width) as i32];
    let count = tiles.cells.len();
    let start = after.map_or(0, |[x, y]| y as usize * width + x as usize + 1);
    let all = || (start..count).chain(0..start.min(count)).filter(matches);
    let far = |i: &usize| {
        let at = position(*i);
        after.is_none_or(|a| {
            let [x, y] = [0, 1].map(|i| (at[i] - a[i]) as i64);
            x * x + y * y >= CLUSTER * CLUSTER
        })
    };
    let next = all().find(far).or_else(|| all().next());
    next.map(position)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tele(cells: &[(u32, u32, u8, u8)]) -> Tiles {
        let mut tiles = Tiles::new(TilesKind::Tele, 40, 3);
        for (x, y, index, number) in cells {
            tiles.cells_mut()[(y * 40 + x) as usize] = Cell {
                index: *index,
                number: *number,
                ..Default::default()
            };
        }
        tiles
    }

    #[test]
    fn free_numbers_are_separate_for_checkpoints() {
        // The third one has no meaning for this kind of tile.
        let tiles = tele(&[(0, 0, 26, 1), (1, 0, 27, 2), (2, 0, 63, 3), (3, 0, 29, 1)]);
        assert_eq!(next_free(&tiles, false), Some(3));
        assert_eq!(next_free(&tiles, true), Some(2));
        let full: Vec<_> = (0..120)
            .map(|i| (i % 40, i / 40, 26, i as u8 + 1))
            .collect();
        assert_eq!(next_free(&tele(&full), false), Some(121));
    }

    #[test]
    fn tiles_with_a_number_are_visited_in_turn() {
        let tiles = tele(&[(0, 0, 26, 5), (1, 0, 26, 5), (30, 0, 27, 5), (20, 2, 27, 5)]);
        let mut at = None;
        let visited = [0; 4].map(|_| {
            at = find(&tiles, 5, at);
            at.unwrap()
        });
        assert_eq!(visited, [[0, 0], [30, 0], [20, 2], [0, 0]]);
        assert_eq!(find(&tiles, 6, None), None);
        // A single one is found again and again.
        let one = tele(&[(3, 1, 26, 7)]);
        assert_eq!(find(&one, 7, Some([3, 1])), Some([3, 1]));
        assert_eq!(find(&one, 7, Some([39, 2])), Some([3, 1]));
    }
}
