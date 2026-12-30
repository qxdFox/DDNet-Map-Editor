//! Pictures of the numbers 1 to 255, which are drawn on tiles while testing. They have the size and
//! place of DDNet's, see `CMapImages::UpdateEntityLayerText`.

use crate::name_picture::Letters;
use crate::render::{Mipmapped, Premultiplied};
use rayon::prelude::*;

/// Pixels of a tile
const TILE: usize = 64;

/// Numbers in the middle, at the top and at the bottom of tiles, for `cl_text_entities_size`
pub fn pictures(percent: u32) -> [Mipmapped; 3] {
    let size = (TILE * percent as usize / 100).clamp(2, TILE);
    let offset = (TILE - size) / 2 + size / 10;
    let places = [
        (size, offset),
        (size / 2, offset / 2),
        (size / 2, TILE / 2 + offset / 2),
    ];
    let mut done = places
        .into_par_iter()
        .map(|(size, top)| {
            let side = 16 * TILE as u32;
            Premultiplied::new(side, side, &draw(size, top)).tileset()
        })
        .collect::<Vec<_>>()
        .into_iter();
    std::array::from_fn(|_| done.next().expect("one for each"))
}

/// The biggest size in which a text is not wider than a tile
fn fitting(text: &str, size: usize) -> usize {
    const MEASURED: usize = 100;
    let width = width(&Letters::new(MEASURED as u32), text);
    size.min(MEASURED * TILE / width.max(1))
}

fn width(letters: &Letters, text: &str) -> usize {
    let widths = text.chars().filter_map(|c| letters.fill(c));
    widths.map(|(width, _)| width + 1).sum()
}

/// All of them in one white picture, with 16 in each row
fn draw(size: usize, top: usize) -> Vec<u8> {
    let row = 16 * TILE;
    let mut data = [255, 255, 255, 0].repeat(row * row);
    for numbers in [1..=9, 10..=99, 100..=255usize] {
        // So small that all numbers with as many digits fit
        let own = fitting(&numbers.start().to_string(), size) * 92 / 100;
        if own == 0 {
            continue;
        }
        let letters = Letters::new(own as u32);
        let top = top + (size - own) / 2;
        for number in numbers {
            let text = number.to_string();
            let mut left = (TILE - width(&letters, &text).min(TILE)) / 2;
            for (width, fill) in text.chars().filter_map(|c| letters.fill(c)) {
                for (i, amount) in fill.iter().enumerate() {
                    let (x, y) = (left + i % width, top + i / width);
                    if x < TILE && y < TILE {
                        let (x, y) = (number % 16 * TILE + x, number / 16 * TILE + y);
                        data[(y * row + x) * 4 + 3] = (amount * 255.0).round() as u8;
                    }
                }
                left += width + 1;
            }
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first and last row and column with something in it
    fn area(data: &[u8], number: usize) -> [usize; 4] {
        let mut area = [TILE, TILE, 0, 0];
        for (x, y) in (0..TILE * TILE).map(|i| (i % TILE, i / TILE)) {
            let (px, py) = (number % 16 * TILE + x, number / 16 * TILE + y);
            if data[(py * 16 * TILE + px) * 4 + 3] > 0 {
                area = [
                    area[0].min(x),
                    area[1].min(y),
                    area[2].max(x),
                    area[3].max(y),
                ];
            }
        }
        area
    }

    #[test]
    fn numbers_fit_and_are_in_the_middle() {
        for (size, top) in [(64, 6), (32, 3), (32, 35), (12, 27), (2, 31)] {
            let data = draw(size, top);
            for number in [1, 7, 10, 88, 100, 200, 255] {
                let [left, first, right, last] = area(&data, number);
                assert!(left <= right, "{number} is missing at {size}");
                let sides = left as i32 - (TILE - 1 - right) as i32;
                assert!(sides.abs() <= 2, "{number} at {size}: {left} to {right}");
                assert!(first >= top && last <= top + size);
            }
            let [left, _, right, _] = area(&data, 0);
            assert!(left > right);
        }
    }
}
