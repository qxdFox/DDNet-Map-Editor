//! Which tiles exist on which layer; mirrors DDNet's `mapitems.cpp`.

use ddmap::{Cell, TilesKind};

pub const NOHOOK: u8 = 3;
/// "Special hookthrough": lives on the front layer, on top of unhookable game tiles.
pub const THROUGH_CUT: u8 = 5;
pub const JUMP: u8 = 7;
pub const TELE_CHECK: u8 = 29;
pub const TELE_CHECK_OUT: u8 = 30;

const ENTITY_OFFSET: u8 = 255 - 16 * 4;

fn is_entity(index: u8) -> bool {
    index >= ENTITY_OFFSET && matches!(index - ENTITY_OFFSET, 1..=27 | 29..=38 | 42..=47 | 49)
}

pub fn is_valid(kind: TilesKind, index: u8) -> bool {
    match kind {
        TilesKind::Tiles => true,
        TilesKind::Game => {
            matches!(index, 0..=6 | 9 | 11..=13 | 144..=145 | 16..=22 | 32..=62 | 64..=67 | 71..=76
                | 88..=91 | 96..=97 | 112..=113 | 128..=129 | 104..=107 | 190..=191)
                || is_entity(index)
        }
        TilesKind::Front => {
            matches!(index, 0 | 2 | 4..=6 | 9 | 11..=13 | 144..=145 | 16..=22 | 32..=62 | 64..=67
                | 71..=76 | 88..=91 | 96..=99 | 112..=113 | 128..=129 | 104..=107 | 190..=191)
                || is_entity(index)
        }
        TilesKind::Tele => matches!(index, 0 | 10 | 14 | 15 | 26 | 27 | 29 | 30 | 31 | 63),
        TilesKind::Speedup => matches!(index, 0 | 28 | 29),
        TilesKind::Switch => {
            matches!(
                index,
                0 | 7 | 9 | 12 | 13 | 144 | 145 | 19 | 20 | 22..=25 | 79 | 95 | 98 | 99
            ) || (is_entity(index) && index >= ENTITY_OFFSET + 6)
        }
        TilesKind::Tune => matches!(index, 0 | 68),
    }
}

/// Whether flipping and rotating means anything for a tile of a physics layer.
pub fn is_rotatable(index: u8) -> bool {
    matches!(index, 60 | 61 | 64 | 65 | 67 | 190 | 191)
        || (index >= ENTITY_OFFSET && matches!(index - ENTITY_OFFSET, 6..=11 | 33..=38))
}

/// Tele tiles without a number go to the last checkpoint instead.
pub fn tele_uses_number(index: u8) -> bool {
    !matches!(index, 31 | 63)
}

/// The numbers of a tile that do something, or 0: the one at the top or in the middle, and the one
/// at the bottom.
pub fn used_numbers(kind: TilesKind, cell: Cell) -> [u8; 2] {
    let (index, number, extra) = (cell.index, cell.number, cell.extra);
    match kind {
        TilesKind::Tele if index != 0 && tele_uses_number(index) => [number, 0],
        TilesKind::Tune if index != 0 => [number, 0],
        TilesKind::Switch if index != 0 => {
            // Jumps, hitting others and teleport guns are for all switches.
            let has_number = !matches!(index, 7 | 19 | 20 | 98 | 99);
            // Deep freeze does not end by itself.
            let has_delay = !matches!(index, 12 | 13);
            [number * has_number as u8, extra * has_delay as u8]
        }
        TilesKind::Speedup if speedup_works(cell) => [extra, number],
        _ => [0; 2],
    }
}

/// Newer speedups also slow down to the maximum without a force.
pub fn speedup_works(cell: Cell) -> bool {
    const OLD: u8 = 28;
    const NEW: u8 = 29;
    match cell.index {
        OLD => cell.number > 0,
        NEW => cell.number > 0 || cell.extra > 0,
        _ => false,
    }
}

pub fn is_tele_checkpoint(index: u8) -> bool {
    matches!(index, TELE_CHECK | TELE_CHECK_OUT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_without_an_effect_are_not_used() {
        let used = |kind, index, number, extra| {
            let cell = Cell {
                index,
                number,
                extra,
                ..Cell::default()
            };
            used_numbers(kind, cell)
        };
        assert_eq!(used(TilesKind::Tele, 26, 7, 0), [7, 0]);
        assert_eq!(used(TilesKind::Tele, 63, 7, 0), [0, 0]);
        assert_eq!(used(TilesKind::Tele, 0, 7, 0), [0, 0]);
        // The maximum speed is at the top.
        assert_eq!(used(TilesKind::Speedup, 28, 20, 0), [0, 20]);
        assert_eq!(used(TilesKind::Speedup, 28, 20, 50), [50, 20]);
        assert_eq!(used(TilesKind::Speedup, 28, 0, 50), [0, 0]);
        assert_eq!(used(TilesKind::Speedup, 29, 0, 50), [50, 0]);
        assert_eq!(used(TilesKind::Switch, 22, 3, 5), [3, 5]);
        assert_eq!(used(TilesKind::Switch, 7, 3, 5), [0, 5]);
        assert_eq!(used(TilesKind::Switch, 12, 3, 5), [3, 0]);
        assert_eq!(used(TilesKind::Game, 1, 3, 5), [0, 0]);
    }

    #[test]
    fn solo_can_start_and_end() {
        for kind in [TilesKind::Game, TilesKind::Front] {
            assert!(is_valid(kind, 21) && is_valid(kind, 22));
            assert!(!is_valid(kind, 23));
        }
    }
}
