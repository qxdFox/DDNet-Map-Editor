//! Tiles sent to others: equal ones in a row are stored once, together with their number.
//!
//! Big maps have hundreds of millions of tiles, most of them empty.

use crate::Cell;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serializer};
use std::cell::Cell as Shared;
use std::sync::Arc;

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

pub fn serialize<S: Serializer>(cells: &Arc<Vec<Cell>>, serializer: S) -> Result<S::Ok, S::Error> {
    let runs = || cells.chunk_by(|a, b| a == b);
    let mut sequence = serializer.serialize_seq(Some(runs().count()))?;
    for run in runs() {
        serde::ser::SerializeSeq::serialize_element(&mut sequence, &(run.len() as u32, run[0]))?;
    }
    serde::ser::SerializeSeq::end(sequence)
}

pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Arc<Vec<Cell>>, D::Error> {
    let runs = Vec::<(u32, Cell)>::deserialize(deserializer)?;
    let count = runs
        .iter()
        .try_fold(0usize, |sum, (n, _)| sum.checked_add(*n as usize));
    let left = count.and_then(|count| BUDGET.get().checked_sub(count));
    let (Some(count), Some(left)) = (count, left) else {
        return Err(D::Error::custom("too many tiles"));
    };
    BUDGET.set(left);
    let mut cells = Vec::with_capacity(count);
    for (n, cell) in runs {
        cells.resize(cells.len() + n as usize, cell);
    }
    Ok(Arc::new(cells))
}
