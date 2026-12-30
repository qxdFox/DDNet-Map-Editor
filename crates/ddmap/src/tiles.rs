//! The tiles of a layer, stored in square blocks.
//!
//! Big maps have over 250 million tiles, nearly all of them empty. A block whose tiles are all the
//! same needs only a few bytes. Blocks are shared between copies of a layer, for example to save it
//! in the background, until one of the copies changes them.

use crate::{Cell, TilesKind};
use rayon::prelude::*;
use std::sync::Arc;

/// Width and height of a block
pub const BLOCK: u32 = 64;
pub const BLOCK_CELLS: usize = (BLOCK * BLOCK) as usize;

#[derive(Debug, Clone)]
pub(crate) enum Block {
    /// All tiles are the same.
    Same(Cell),
    /// Row by row. Tiles outside of the layer can have any value.
    Cells(Arc<[Cell; BLOCK_CELLS]>),
}

impl Block {
    fn get(&self, x: u32, y: u32) -> Cell {
        match self {
            Self::Same(cell) => *cell,
            Self::Cells(cells) => cells[(y * BLOCK + x) as usize],
        }
    }

    fn is_empty(&self) -> bool {
        matches!(self, Self::Same(cell) if *cell == Cell::default())
    }

    fn cells_mut(&mut self) -> &mut [Cell; BLOCK_CELLS] {
        if let Self::Same(cell) = self {
            *self = Self::Cells(Arc::new([*cell; BLOCK_CELLS]));
        }
        match self {
            Self::Cells(cells) => Arc::make_mut(cells),
            Self::Same(_) => unreachable!(),
        }
    }

    /// Row by row, only what is inside of the layer
    pub(crate) fn rows(&self, [width, height]: [u32; 2]) -> impl Iterator<Item = &[Cell]> {
        let cells = match self {
            Self::Same(_) => None,
            Self::Cells(cells) => Some(cells),
        };
        let rows = cells.into_iter().flat_map(|c| c.chunks(BLOCK as usize));
        rows.take(height as usize)
            .map(move |row| &row[..width as usize])
    }

    /// Forgets the single tiles if they are all the same.
    fn simplify(&mut self, size: [u32; 2]) {
        let first = self.get(0, 0);
        if matches!(self, Self::Cells(_)) && self.rows(size).flatten().all(|c| *c == first) {
            *self = Self::Same(first);
        }
    }
}

#[derive(Debug, Clone)]
pub struct Tiles {
    pub kind: TilesKind,
    /// Only [`Self::resized`] changes the size.
    pub width: u32,
    pub height: u32,
    /// Row by row
    blocks: Arc<Vec<Block>>,
}

impl PartialEq for Tiles {
    fn eq(&self, other: &Self) -> bool {
        let same = |i| self.same_block(other, i);
        (self.kind, self.width, self.height) == (other.kind, other.width, other.height)
            && (Arc::ptr_eq(&self.blocks, &other.blocks) || (0..self.blocks.len()).all(same))
    }
}

impl Tiles {
    pub fn new(kind: TilesKind, width: u32, height: u32) -> Self {
        let count = width.div_ceil(BLOCK) as usize * height.div_ceil(BLOCK) as usize;
        Self {
            kind,
            width,
            height,
            blocks: Arc::new(vec![Block::Same(Cell::default()); count]),
        }
    }

    /// The other tiles need to have the same size.
    fn same_block(&self, other: &Self, i: usize) -> bool {
        let size = self.block_size(i);
        match (&self.blocks[i], &other.blocks[i]) {
            (Block::Same(a), Block::Same(b)) => a == b,
            (Block::Same(a), cells) | (cells, Block::Same(a)) => {
                cells.rows(size).flatten().all(|b| a == b)
            }
            (Block::Cells(a), Block::Cells(b)) if Arc::ptr_eq(a, b) => true,
            (a, b) => a.rows(size).eq(b.rows(size)),
        }
    }

    /// The tiles of `new` that are different here, or `None` if it has another size
    pub fn changes(&self, new: &Self) -> Option<Vec<(u16, u16, Cell)>> {
        if (self.width, self.height) != (new.width, new.height) {
            return None;
        }
        let columns = new.width.div_ceil(BLOCK).max(1);
        let mut changed = vec![];
        for i in (0..new.blocks.len()).filter(|i| !self.same_block(new, *i)) {
            let [x0, y0] = [i as u32 % columns * BLOCK, i as u32 / columns * BLOCK];
            for y in y0..(y0 + BLOCK).min(new.height) {
                for x in x0..(x0 + BLOCK).min(new.width) {
                    let [old, cell] = [self, new].map(|t| t.get(x as i32, y as i32));
                    if let Some(cell) = cell.filter(|c| old != Some(*c)) {
                        changed.push((x as u16, y as u16, cell));
                    }
                }
            }
        }
        Some(changed)
    }

    /// Takes over the tiles that differ between `old` and `new`, as far as they fit. Returns
    /// false if these two do not have the same size.
    pub fn take_changes(&mut self, old: &Self, new: &Self) -> bool {
        let Some(mut changed) = old.changes(new) else {
            return false;
        };
        changed.retain(|(x, y, _)| (*x as u32) < self.width && (*y as u32) < self.height);
        if !changed.is_empty() {
            self.set_many(&changed);
        }
        true
    }

    /// Asks for the tiles row by row.
    pub fn from_fn(
        kind: TilesKind,
        width: u32,
        height: u32,
        mut cell: impl FnMut(u32, u32) -> Cell,
    ) -> Self {
        let mut tiles = Self::new(kind, width, height);
        let columns = width.div_ceil(BLOCK).max(1) as usize;
        let mut buffer = vec![Cell::default(); width as usize * BLOCK as usize];
        let blocks = Arc::make_mut(&mut tiles.blocks);
        for (i, blocks) in blocks.chunks_mut(columns).enumerate() {
            let first = i as u32 * BLOCK;
            let rows = first..height.min(first + BLOCK);
            for (y, row) in rows.zip(buffer.chunks_mut(width as usize)) {
                for (x, out) in (0..).zip(row) {
                    *out = cell(x, y);
                }
            }
            split(&buffer, width, height.min(first + BLOCK) - first, blocks);
        }
        tiles
    }

    /// Asks for the tiles of whole rows, on several threads and in any order.
    pub fn from_rows(
        kind: TilesKind,
        width: u32,
        height: u32,
        read: impl Fn(u32, &mut [Cell]) + Sync,
    ) -> Self {
        let mut tiles = Self::new(kind, width, height);
        let columns = width.div_ceil(BLOCK).max(1) as usize;
        let blocks = Arc::make_mut(&mut tiles.blocks);
        let buffer = || vec![Cell::default(); width as usize * BLOCK as usize];
        blocks
            .par_chunks_mut(columns)
            .enumerate()
            .for_each_init(buffer, |buffer, (i, blocks)| {
                let first = i as u32 * BLOCK;
                let rows = first..height.min(first + BLOCK);
                for (y, row) in rows.zip(buffer.chunks_mut(width as usize)) {
                    read(y, row);
                }
                split(buffer, width, height.min(first + BLOCK) - first, blocks);
            });
        tiles
    }

    /// The number of tiles
    pub fn count(&self) -> usize {
        self.width as usize * self.height as usize
    }

    /// Which block has a tile
    fn block_at(&self, x: u32, y: u32) -> usize {
        (y / BLOCK * self.width.div_ceil(BLOCK) + x / BLOCK) as usize
    }

    /// How much of a block is inside of the layer
    fn block_size(&self, index: usize) -> [u32; 2] {
        let columns = self.width.div_ceil(BLOCK);
        let at = [index as u32 % columns, index as u32 / columns];
        [
            (self.width - at[0] * BLOCK).min(BLOCK),
            (self.height - at[1] * BLOCK).min(BLOCK),
        ]
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height
    }

    pub fn get(&self, x: i32, y: i32) -> Option<Cell> {
        self.contains(x, y).then(|| {
            let (x, y) = (x as u32, y as u32);
            self.blocks[self.block_at(x, y)].get(x % BLOCK, y % BLOCK)
        })
    }

    /// Changes one tile. Returns the old one, or nothing outside of the layer.
    pub fn set(&mut self, x: i32, y: i32, cell: Cell) -> Option<Cell> {
        let old = self.get(x, y)?;
        if old != cell {
            let (x, y) = (x as u32, y as u32);
            let index = self.block_at(x, y);
            let cells = Arc::make_mut(&mut self.blocks)[index].cells_mut();
            cells[(y % BLOCK * BLOCK + x % BLOCK) as usize] = cell;
        }
        Some(old)
    }

    /// Changes many tiles. Returns what was there before, in the same order. Those outside of the
    /// layer are left out.
    pub fn set_many(&mut self, cells: &[(u16, u16, Cell)]) -> Vec<(u16, u16, Cell)> {
        let mut old = Vec::with_capacity(cells.len());
        let mut changed = vec![];
        for (x, y, cell) in cells {
            if let Some(before) = self.set(*x as i32, *y as i32, *cell) {
                old.push((*x, *y, before));
                let block = self.block_at(*x as u32, *y as u32);
                if before != *cell && changed.last() != Some(&block) {
                    changed.push(block);
                }
            }
        }
        changed.sort_unstable();
        changed.dedup();
        for index in changed {
            let size = self.block_size(index);
            Arc::make_mut(&mut self.blocks)[index].simplify(size);
        }
        old
    }

    /// Changes every tile, depending only on what it was before.
    pub fn change_all(&mut self, mut change: impl FnMut(&mut Cell)) {
        for block in Arc::make_mut(&mut self.blocks) {
            match block {
                Block::Same(cell) => change(cell),
                Block::Cells(cells) => Arc::make_mut(cells).iter_mut().for_each(&mut change),
            }
        }
    }

    /// Reads tiles next to each other, which have to be inside of the layer.
    pub fn read_row(&self, x: u32, y: u32, out: &mut [Cell]) {
        assert!(x as usize + out.len() <= self.width as usize && y < self.height);
        let (mut x, mut out) = (x, out);
        while !out.is_empty() {
            let count = out.len().min((BLOCK - x % BLOCK) as usize);
            let (part, rest) = out.split_at_mut(count);
            match &self.blocks[self.block_at(x, y)] {
                Block::Same(cell) => part.fill(*cell),
                Block::Cells(cells) => {
                    let start = (y % BLOCK * BLOCK + x % BLOCK) as usize;
                    part.copy_from_slice(&cells[start..start + count]);
                }
            }
            x += count as u32;
            out = rest;
        }
    }

    /// All tiles row by row
    pub fn iter(&self) -> impl Iterator<Item = Cell> {
        let columns = self.width;
        (0..self.height)
            .flat_map(move |y| (0..columns).map(move |x| (x, y)))
            .map(|(x, y)| self.blocks[self.block_at(x, y)].get(x % BLOCK, y % BLOCK))
    }

    /// The tiles that are not empty, with their positions, row by row. Empty blocks cost nothing.
    pub fn used(&self) -> impl Iterator<Item = (u32, u32, Cell)> {
        let starts = (0..self.height)
            .flat_map(|y| (0..self.width).step_by(BLOCK as usize).map(move |x| (x, y)));
        let used = starts.filter(|(x, y)| !self.blocks[self.block_at(*x, *y)].is_empty());
        used.flat_map(|(start, y)| {
            let block = &self.blocks[self.block_at(start, y)];
            let columns = start..self.width.min(start + BLOCK);
            columns.map(move |x| (x, y, block.get(x % BLOCK, y % BLOCK)))
        })
        .filter(|(_, _, cell)| *cell != Cell::default())
    }

    /// The number of blocks in each direction
    pub fn block_counts(&self) -> [u32; 2] {
        [self.width.div_ceil(BLOCK), self.height.div_ceil(BLOCK)]
    }

    /// Whether a block, given by its column and row, has nothing in it
    pub fn is_block_empty(&self, [x, y]: [u32; 2]) -> bool {
        self.blocks[self.block_at(x * BLOCK, y * BLOCK)].is_empty()
    }

    /// The tiles of a block row by row. Those outside of the layer can have any value.
    pub fn read_block(&self, [x, y]: [u32; 2]) -> [Cell; BLOCK_CELLS] {
        match &self.blocks[self.block_at(x * BLOCK, y * BLOCK)] {
            Block::Same(cell) => [*cell; BLOCK_CELLS],
            Block::Cells(cells) => **cells,
        }
    }

    pub fn resized(&self, width: u32, height: u32) -> Self {
        let mut new = Self::new(self.kind, width, height);
        let columns = width.div_ceil(BLOCK).max(1);
        let sizes: Vec<_> = (0..new.blocks.len()).map(|i| new.block_size(i)).collect();
        let blocks = Arc::make_mut(&mut new.blocks);
        for ((i, block), size) in blocks.iter_mut().enumerate().zip(sizes) {
            let at = [i as u32 % columns * BLOCK, i as u32 / columns * BLOCK];
            if at[0] >= self.width || at[1] >= self.height {
                continue;
            }
            let old = self.block_at(at[0], at[1]);
            let old_size = self.block_size(old);
            *block = self.blocks[old].clone();
            // What was outside of the layer before is empty.
            if (0..2).any(|i| size[i] > old_size[i]) && !block.is_empty() {
                let cells = block.cells_mut().chunks_mut(BLOCK as usize);
                for (y, row) in (0..).zip(cells) {
                    let kept = if y < old_size[1] { old_size[0] } else { 0 };
                    row[kept as usize..].fill(Cell::default());
                }
            }
            block.simplify(size);
        }
        new
    }

    /// Equal tiles next to each other, block by block, for sending them to others
    pub(crate) fn runs(&self) -> Vec<(u32, Cell)> {
        let mut runs: Vec<(u32, Cell)> = vec![];
        let mut add = |count, cell| match runs.last_mut() {
            Some((n, last)) if *last == cell => *n += count,
            _ => runs.push((count, cell)),
        };
        for (i, block) in self.blocks.iter().enumerate() {
            let size = self.block_size(i);
            match block {
                Block::Same(cell) => add(size[0] * size[1], *cell),
                block => block.rows(size).flatten().for_each(|c| add(1, *c)),
            }
        }
        runs
    }

    /// The opposite of [`Self::runs`]. Returns nothing if the numbers do not fit the size.
    pub(crate) fn from_runs(
        kind: TilesKind,
        width: u32,
        height: u32,
        runs: Vec<(u32, Cell)>,
    ) -> Option<Self> {
        let mut tiles = Self::new(kind, width, height);
        let sizes: Vec<_> = (0..tiles.blocks.len())
            .map(|i| tiles.block_size(i))
            .collect();
        let mut runs = runs.into_iter().filter(|(count, _)| *count > 0);
        let mut run = (0, Cell::default());
        for (block, size) in Arc::make_mut(&mut tiles.blocks).iter_mut().zip(sizes) {
            if run.0 == 0 {
                run = runs.next()?;
            }
            *block = Block::Same(run.1);
            if run.0 >= size[0] * size[1] {
                run.0 -= size[0] * size[1];
                continue;
            }
            let rows = block.cells_mut().chunks_mut(BLOCK as usize);
            for row in rows.take(size[1] as usize) {
                for cell in &mut row[..size[0] as usize] {
                    if run.0 == 0 {
                        run = runs.next()?;
                    }
                    *cell = run.1;
                    run.0 -= 1;
                }
            }
        }
        (run.0 == 0 && runs.next().is_none()).then_some(tiles)
    }
}

/// Splits rows of a layer into the blocks next to each other.
fn split(rows: &[Cell], width: u32, height: u32, blocks: &mut [Block]) {
    for (i, block) in blocks.iter_mut().enumerate() {
        let start = i * BLOCK as usize;
        let count = (width as usize - start).min(BLOCK as usize);
        let rows = || {
            let rows = rows.chunks(width as usize).take(height as usize);
            rows.map(|row| &row[start..start + count])
        };
        let first = rows().next().map_or(Cell::default(), |row| row[0]);
        *block = Block::Same(first);
        if !rows().flatten().all(|c| *c == first) {
            let cells = block.cells_mut().chunks_mut(BLOCK as usize);
            cells
                .zip(rows())
                .for_each(|(out, row)| out[..count].copy_from_slice(row));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(index: u32) -> Cell {
        Cell {
            index: index as u8,
            ..Default::default()
        }
    }

    /// Empty in the middle, with sizes that are no multiple of a block
    fn example(width: u32, height: u32) -> Tiles {
        Tiles::from_fn(TilesKind::Tiles, width, height, |x, y| {
            match (70..200).contains(&x) && y > 3 {
                true => cell(0),
                false => cell(x * 7 + y * 3),
            }
        })
    }

    fn simple_blocks(tiles: &Tiles) -> usize {
        let blocks = tiles.blocks.iter();
        blocks.filter(|b| matches!(b, Block::Same(_))).count()
    }

    #[test]
    fn changes_are_taken_over_as_far_as_they_fit() {
        let cell = |index: u32| Cell {
            index: index as u8,
            ..Default::default()
        };
        let all = |w, h| Tiles::from_fn(TilesKind::Tiles, w, h, |x, y| cell(x * 3 + y * 5));
        let old = all(300, 200);
        let mut new = old.clone();
        let changes = [(0, 0), (99, 149), (100, 3), (299, 199), (70, 150)];
        new.set_many(&changes.map(|(x, y)| (x, y, cell(255 - (x * 3 + y * 5) as u32 % 256))));
        let mut smaller = all(100, 150);
        assert!(smaller.take_changes(&old, &new));
        for (x, y) in (0..150).flat_map(|y| (0..100).map(move |x| (x, y))) {
            assert_eq!(smaller.get(x, y), new.get(x, y), "{x} {y}");
        }
        let mut bigger = old.resized(400, 400);
        assert!(bigger.take_changes(&old, &new) && bigger == new.resized(400, 400));
        assert!(!bigger.take_changes(&old, &smaller));
    }

    #[test]
    fn all_ways_to_create_and_read_tiles_agree() {
        let tiles = example(210, 130);
        let rows = Tiles::from_rows(TilesKind::Tiles, 210, 130, |y, row| {
            for (x, out) in row.iter_mut().enumerate() {
                *out = tiles.get(x as i32, y as i32).unwrap();
            }
        });
        assert_eq!(rows, tiles);
        assert_eq!(simple_blocks(&rows), 2);
        let mut single = Tiles::new(TilesKind::Tiles, 210, 130);
        for (x, y, cell) in tiles.used() {
            assert_eq!(single.set(x as i32, y as i32, cell), Some(Cell::default()));
        }
        assert_eq!(single, tiles);
        let all: Vec<Cell> = tiles.iter().collect();
        assert_eq!(all.len(), tiles.count());
        let used = all.iter().filter(|c| c.index != 0).count();
        assert_eq!(tiles.used().count(), used);
        for (from, count) in [(0, 210), (63, 2), (5, 0), (100, 110)] {
            let mut row = vec![cell(9); count];
            tiles.read_row(from as u32, 77, &mut row);
            assert_eq!(row, all[77 * 210 + from..][..count]);
        }
        assert_eq!(tiles.get(210, 0), None);
        assert_eq!(tiles.get(0, -1), None);
        assert_eq!(single.set(0, 130, cell(1)), None);
    }

    #[test]
    fn copies_do_not_change_each_other() {
        let tiles = example(210, 130);
        let mut copy = tiles.clone();
        copy.set(3, 3, cell(99));
        assert_ne!(copy, tiles);
        let shared = |i: usize| match (&tiles.blocks[i], &copy.blocks[i]) {
            (Block::Cells(a), Block::Cells(b)) => Arc::ptr_eq(a, b),
            _ => true,
        };
        assert!(!shared(0) && (1..tiles.blocks.len()).all(shared));
        copy.set(3, 3, tiles.get(3, 3).unwrap());
        assert_eq!(copy, tiles);
    }

    #[test]
    fn blocks_become_simple_again() {
        let mut tiles = Tiles::new(TilesKind::Tiles, 100, 100);
        let changes = [(99, 99, cell(1)), (0, 0, cell(2)), (99, 99, cell(3))];
        let old = tiles.set_many(&changes);
        assert_eq!(old, [(99, 99, cell(0)), (0, 0, cell(0)), (99, 99, cell(1))]);
        assert_eq!(simple_blocks(&tiles), 2);
        let outside = [(100, 0, cell(5)), (99, 99, cell(0)), (0, 0, cell(0))];
        assert_eq!(tiles.set_many(&outside).len(), 2);
        assert_eq!(simple_blocks(&tiles), 4);
        assert_eq!(tiles, Tiles::new(TilesKind::Tiles, 100, 100));
        // A block at the edge is full when the part inside of the layer is.
        let full: Vec<_> = (64..100)
            .flat_map(|x| (64..100).map(move |y| (x, y, cell(1))))
            .collect();
        tiles.set_many(&full);
        assert_eq!(simple_blocks(&tiles), 4);
    }

    #[test]
    fn resizing_keeps_what_still_fits() {
        let old = example(210, 130);
        for (width, height) in [
            (210, 130),
            (1, 1),
            (211, 131),
            (64, 128),
            (65, 300),
            (400, 20),
        ] {
            let new = old.resized(width, height);
            let expected = Tiles::from_fn(TilesKind::Tiles, width, height, |x, y| {
                old.get(x as i32, y as i32).unwrap_or_default()
            });
            assert_eq!(new, expected);
            // What was cut off does not come back.
            let mut again = new.resized(500, 500);
            assert_eq!(again, expected.resized(500, 500));
            let outside = again.used().filter(|(x, y, _)| *x >= width || *y >= height);
            assert_eq!(outside.count(), 0);
            again.change_all(|c| c.index = 1);
            assert!(again.iter().all(|c| c == cell(1)));
        }
        let mut full = Tiles::new(TilesKind::Tiles, 10, 10);
        full.change_all(|c| c.index = 1);
        assert_eq!(full.resized(20, 20).used().count(), 100);
    }

    #[test]
    fn blocks_have_the_tiles_of_their_place() {
        let tiles = example(210, 130);
        assert_eq!(tiles.block_counts(), [4, 3]);
        assert!(tiles.is_block_empty([2, 1]));
        assert!(!tiles.is_block_empty([2, 0]) && !tiles.is_block_empty([3, 1]));
        let block = tiles.read_block([1, 2]);
        assert_eq!(Some(block[64 + 3]), tiles.get(64 + 3, 128 + 1));
        assert_eq!(tiles.read_block([2, 1]), [cell(0); BLOCK_CELLS]);
    }

    #[test]
    fn runs_are_only_valid_with_the_right_size() {
        for (width, height) in [(210, 130), (1, 1), (64, 64), (300, 2)] {
            let tiles = example(width, height);
            let runs = tiles.runs();
            let read = |w, h, runs| Tiles::from_runs(TilesKind::Tiles, w, h, runs);
            assert_eq!(read(width, height, runs.clone()), Some(tiles));
            assert_eq!(read(width + 1, height, runs.clone()), None);
            assert_eq!(read(width, height, runs[1..].to_vec()), None);
            let mut more = runs;
            more.push((1, cell(1)));
            assert_eq!(read(width, height, more), None);
        }
        let empty = Tiles::new(TilesKind::Tiles, 5000, 5000);
        assert_eq!(empty.runs().len(), 1);
        assert_eq!(empty.runs()[0].0, 25_000_000);
    }
}
