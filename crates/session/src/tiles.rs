//! Which tiles exist on which layer; mirrors DDNet's `mapitems.cpp`.

use ddmap::TilesKind;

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

pub fn is_tele_checkpoint(index: u8) -> bool {
    matches!(index, TELE_CHECK | TELE_CHECK_OUT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_can_start_and_end() {
        for kind in [TilesKind::Game, TilesKind::Front] {
            assert!(is_valid(kind, 21) && is_valid(kind, 22));
            assert!(!is_valid(kind, 23));
        }
    }
}
