//! Tiles sent to others: equal ones in a row are stored once, together with their number.
//!
//! Big maps have hundreds of millions of tiles, most of them empty.

use crate::tiles::{BLOCK, BLOCK_CELLS};
use crate::{Cell, MAX_LAYER_DIMENSION, Tiles, TilesKind};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cell::Cell as Shared;

thread_local! {
    static BUDGET: Shared<usize> = const { Shared::new(0) };
}

/// Reads something that contains up to `cells` tiles altogether. Outside of this, no tiles can be
/// read: a few bytes can stand for any number of them, so there always has to be a limit.
pub fn with_limit<T>(cells: usize, read: impl FnOnce() -> T) -> T {
    BUDGET.set(cells);
    let result = read();
    BUDGET.set(0);
    result
}

#[derive(Serialize, Deserialize)]
struct Sent {
    kind: TilesKind,
    width: u32,
    height: u32,
    runs: Vec<(u32, Cell)>,
}

impl Serialize for Tiles {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let sent = Sent {
            kind: self.kind,
            width: self.width,
            height: self.height,
            runs: self.runs(),
        };
        sent.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Tiles {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let sent = Sent::deserialize(deserializer)?;
        let valid = 1..=MAX_LAYER_DIMENSION;
        if !valid.contains(&sent.width) || !valid.contains(&sent.height) {
            return Err(D::Error::custom("invalid size of a layer"));
        }
        // Whole blocks, as that is what they can need in memory.
        let blocks = [sent.width, sent.height].map(|v| v.div_ceil(BLOCK) as usize);
        let count = blocks[0] * blocks[1] * BLOCK_CELLS;
        let Some(left) = BUDGET.get().checked_sub(count) else {
            return Err(D::Error::custom("too many tiles"));
        };
        BUDGET.set(left);
        Tiles::from_runs(sent.kind, sent.width, sent.height, sent.runs)
            .ok_or_else(|| D::Error::custom("wrong number of tiles"))
    }
}
