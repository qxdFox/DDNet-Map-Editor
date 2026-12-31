//! Sets of tiles that are not only rectangles, for drawing and selecting.

use ddmap::Tiles;
use serde::{Deserialize, Serialize};

/// Tiles of a row, from the first one to the one after the last
pub type Span = [i32; 2];

/// Shapes bigger than this are only shown as rectangles.
const MAX_SIZE: i64 = 1 << 17;

#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    /// Everything is inside of it: x, y, width, height
    pub area: [i32; 4],
    /// The spans of each row of the area. They are sorted and do not touch.
    rows: Vec<Vec<Span>>,
}

/// A shape between two tiles
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub kind: Kind,
    /// Whether it is empty inside
    pub is_outline: bool,
    /// Whether it is as wide as high, or a line in one of eight directions
    pub is_even: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Rectangle,
    Ellipse,
    Line,
}

impl Shape {
    pub const RECTANGLE: Self = Self {
        kind: Kind::Rectangle,
        is_outline: false,
        is_even: false,
    };

    /// Where the shape ends if the mouse is at `to`
    pub fn end(self, from: [i32; 2], to: [i32; 2]) -> [i32; 2] {
        if !self.is_even {
            return to;
        }
        let by = [0, 1].map(|i| to[i].saturating_sub(from[i]));
        let [x, y] = by.map(i32::saturating_abs);
        let longest = x.max(y);
        let is_straight = self.kind == Kind::Line && x.min(y) < longest / 2;
        [0, 1].map(|i| {
            let is_shorter = [x, y][i] < longest;
            match is_shorter && is_straight {
                true => from[i],
                false if by[i] < 0 => from[i].saturating_sub(longest),
                false => from[i].saturating_add(longest),
            }
        })
    }

    /// The tiles of the shape. `brush` is the size of what a line is drawn with. There is nothing
    /// if it would be far too big.
    pub fn region(self, from: [i32; 2], to: [i32; 2], brush: [i32; 2]) -> Option<Region> {
        let to = self.end(from, to);
        let size = [0, 1].map(|i| (to[i] as i64 - from[i] as i64).abs() + 1);
        if size.iter().any(|s| *s > MAX_SIZE) {
            return None;
        }
        let [w, h] = size.map(|s| s as i32);
        let [x, y] = [0, 1].map(|i| from[i].min(to[i]));
        let region = match self.kind {
            Kind::Rectangle => Region::rectangle([x, y, w, h]),
            Kind::Ellipse => Region::ellipse([x, y, w, h]),
            Kind::Line => {
                let stamps = std::iter::once(from).chain(line(from, to));
                let [w, h] = brush.map(|v| v.max(1));
                return Region::new(
                    stamps.flat_map(|[x, y]| (y..y + h).map(move |y| (y, [x, x + w]))),
                );
            }
        };
        Some(match self.is_outline {
            true => region.outline(),
            false => region,
        })
    }
}

/// All tiles on the line between two tiles, without the first one
pub fn line(from: [i32; 2], to: [i32; 2]) -> impl Iterator<Item = [i32; 2]> {
    let steps = (to[0] - from[0]).abs().max((to[1] - from[1]).abs());
    (1..=steps).map(move |i| {
        let at = |a: i32, b: i32| a + ((b - a) as f64 * i as f64 / steps as f64).round() as i32;
        [at(from[0], to[0]), at(from[1], to[1])]
    })
}

/// What two rows have in common
fn common(a: &[Span], b: &[Span]) -> Vec<Span> {
    let (mut i, mut j, mut both) = (0, 0, vec![]);
    while let (Some(x), Some(y)) = (a.get(i), b.get(j)) {
        let span = [x[0].max(y[0]), x[1].min(y[1])];
        if span[0] < span[1] {
            both.push(span);
        }
        match x[1] < y[1] {
            true => i += 1,
            false => j += 1,
        }
    }
    both
}

/// What is only in the first of two rows
pub fn without(a: &[Span], b: &[Span]) -> Vec<Span> {
    let (mut rest, mut first) = (vec![], 0);
    for &[mut start, end] in a {
        while b.get(first).is_some_and(|s| s[1] <= start) {
            first += 1;
        }
        for hole in b[first..].iter().take_while(|s| s[0] < end) {
            if start < hole[0] {
                rest.push([start, hole[0]]);
            }
            start = hole[1];
        }
        if start < end {
            rest.push([start, end]);
        }
    }
    rest
}

impl Region {
    /// All of these spans together, or nothing if there are none
    pub fn new(spans: impl IntoIterator<Item = (i32, Span)>) -> Option<Self> {
        let spans = spans.into_iter().filter(|(_, s)| s[0] < s[1]);
        let mut spans: Vec<_> = spans.collect();
        spans.sort_unstable();
        let (top, bottom) = (spans.first()?.0, spans.last()?.0);
        let mut rows: Vec<Vec<Span>> = vec![vec![]; (bottom - top + 1) as usize];
        for (y, span) in &spans {
            let row = &mut rows[(y - top) as usize];
            match row.last_mut().filter(|last| last[1] >= span[0]) {
                Some(last) => last[1] = last[1].max(span[1]),
                None => row.push(*span),
            }
        }
        let left = spans.iter().map(|s| s.1[0]).min()?;
        let right = spans.iter().map(|s| s.1[1]).max()?;
        Some(Self {
            area: [left, top, right - left, bottom - top + 1],
            rows,
        })
    }

    pub fn rectangle(area: [i32; 4]) -> Self {
        let [x, _, w, h] = area;
        Self {
            area,
            rows: vec![vec![[x, x + w]]; h.max(0) as usize],
        }
    }

    /// As big as the area. A tile belongs to it if its middle does.
    pub fn ellipse(area: [i32; 4]) -> Self {
        let [x, _, w, h] = area;
        let row = |i: i32| {
            let away = (2 * i + 1 - h) as f64 / h as f64;
            let half = (1.0 - away * away).max(0.0).sqrt() * w as f64 / 2.0;
            // From the edge to the first tile whose middle is inside
            let cut = (w as f64 / 2.0 - half - 0.5).ceil().max(0.0) as i32;
            let cut = match (2 * i + 1 - h).abs() <= 1 {
                true => 0,
                false => cut.min((w - 1) / 2),
            };
            vec![[x + cut, x + w - cut]]
        };
        Self {
            area,
            rows: (0..h).map(row).collect(),
        }
    }

    /// What a path goes around, together with the tiles that it touches. Positions are in tiles.
    pub fn freehand(path: &[[f32; 2]]) -> Option<Self> {
        let tile = |p: &[f32; 2]| p.map(|v| v.floor() as i32);
        let first = tile(path.first()?);
        let is_far = |p: &[f32; 2]| p.iter().any(|v| v.abs() > MAX_SIZE as f32);
        if path.iter().any(is_far) {
            return None;
        }
        let next = path.iter().cycle().skip(1);
        let edges = path.iter().zip(next);
        let touched = edges.clone().flat_map(|(a, b)| line(tile(a), tile(b)));
        let touched = std::iter::once(first).chain(touched);
        let mut spans: Vec<_> = touched.map(|[x, y]| (y, [x, x + 1])).collect();
        // Where the closed path crosses the middle of each row
        let mut crossings = vec![];
        for (a, b) in edges {
            let (a, b) = if a[1] < b[1] { (a, b) } else { (b, a) };
            let rows = (a[1] - 0.5).ceil() as i32..(b[1] - 0.5).ceil() as i32;
            crossings.extend(rows.map(|y| {
                let part = (y as f32 + 0.5 - a[1]) / (b[1] - a[1]);
                (y, a[0] + (b[0] - a[0]) * part)
            }));
        }
        crossings.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        // Between the first and second one it is inside, then outside and so on.
        spans.extend(crossings.chunks_exact(2).map(|pair| {
            let [from, to] = [pair[0].1, pair[1].1].map(|x| (x - 0.5).ceil() as i32);
            (pair[0].0, [from, to])
        }));
        Self::new(spans)
    }

    /// All tiles like the one at a position that are connected with it, not over corners
    pub fn connected(tiles: &Tiles, [x, y]: [i32; 2]) -> Option<Self> {
        let look = |x, y| tiles.get(x, y).map(|c| (c.index, c.number));
        let wanted = look(x, y)?;
        let [w, h] = [tiles.width as i32, tiles.height as i32];
        let mut is_done = vec![false; tiles.count()];
        let place = |x: i32, y: i32| y as usize * w as usize + x as usize;
        let mut open = vec![[x, y]];
        let mut spans = vec![];
        while let Some([x, y]) = open.pop() {
            if is_done[place(x, y)] {
                continue;
            }
            let is_same = |x| look(x, y) == Some(wanted);
            let start = (0..x).rev().take_while(|x| is_same(*x)).last().unwrap_or(x);
            let end = (x + 1..w).find(|x| !is_same(*x)).unwrap_or(w);
            is_done[place(start, y)..place(end - 1, y) + 1].fill(true);
            spans.push((y, [start, end]));
            for y in [y - 1, y + 1].into_iter().filter(|y| (0..h).contains(y)) {
                let mut was_open = false;
                for x in start..end {
                    let is_open = !is_done[place(x, y)] && look(x, y) == Some(wanted);
                    if is_open && !was_open {
                        open.push([x, y]);
                    }
                    was_open = is_open;
                }
            }
        }
        Self::new(spans)
    }

    pub fn row(&self, y: i32) -> &[Span] {
        let row = usize::try_from(y as i64 - self.area[1] as i64).ok();
        row.and_then(|i| self.rows.get(i))
            .map_or(&[], Vec::as_slice)
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        let row = self.row(y);
        let next = row.partition_point(|s| s[1] <= x);
        row.get(next).is_some_and(|s| s[0] <= x)
    }

    pub fn is_rectangle(&self) -> bool {
        let [x, _, w, _] = self.area;
        self.rows.iter().all(|r| r[..] == [[x, x + w]])
    }

    /// Only the tiles at the edge
    pub fn outline(&self) -> Self {
        let [_, top, _, h] = self.area;
        let row = |y: i32| {
            let shrink = |s: &Span| [s[0] + 1, s[1] - 1];
            let inner = self.row(y).iter().map(shrink).filter(|s| s[0] < s[1]);
            let inner: Vec<_> = inner.collect();
            let inner = common(&common(&inner, self.row(y - 1)), self.row(y + 1));
            without(self.row(y), &inner)
        };
        Self {
            area: self.area,
            rows: (top..top + h).map(row).collect(),
        }
    }

    /// The part inside of an area, with positions relative to it
    pub fn cut(&self, [x, y, w, h]: [i32; 4]) -> Self {
        let row = |i: i32| {
            let row = common(self.row(y + i), &[[x, x + w]]);
            row.into_iter().map(|s| s.map(|v| v - x)).collect()
        };
        Self {
            area: [0, 0, w, h],
            rows: (0..h).map(row).collect(),
        }
    }

    pub fn moved(&self, [dx, dy]: [i32; 2]) -> Self {
        let [x, y, w, h] = self.area;
        let rows = self.rows.iter();
        let row = |r: &Vec<Span>| r.iter().map(|s| s.map(|v| v + dx)).collect();
        Self {
            area: [x + dx, y + dy, w, h],
            rows: rows.map(row).collect(),
        }
    }

    /// The tiles from (0, 0) up to a size for which this is true
    pub fn from_fn([w, h]: [u32; 2], is_inside: impl Fn(u32, u32) -> bool) -> Self {
        let row = |y| {
            let mut spans: Vec<Span> = vec![];
            for x in (0..w).filter(|x| is_inside(*x, y)).map(|x| x as i32) {
                match spans.last_mut().filter(|s| s[1] == x) {
                    Some(last) => last[1] += 1,
                    None => spans.push([x, x + 1]),
                }
            }
            spans
        };
        Self {
            area: [0, 0, w as i32, h as i32],
            rows: (0..h).map(row).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddmap::{Cell, TilesKind};

    fn picture(region: &Region) -> Vec<String> {
        let [x, y, w, h] = region.area;
        let tile = |x, y| if region.contains(x, y) { '#' } else { '.' };
        let row = |y| (x..x + w).map(|x| tile(x, y)).collect();
        (y..y + h).map(row).collect()
    }

    fn shape(kind: Kind, is_outline: bool, to: [i32; 2]) -> Vec<String> {
        let shape = Shape {
            kind,
            is_outline,
            is_even: false,
        };
        picture(&shape.region([0, 0], to, [1, 1]).unwrap())
    }

    #[test]
    fn ellipses_are_round_and_fill_their_area() {
        let expected = [".###.", "#####", "#####", "#####", ".###."];
        assert_eq!(shape(Kind::Ellipse, false, [4, 4]), expected);
        let expected = [".##.", "#..#", "#..#", ".##."];
        assert_eq!(shape(Kind::Ellipse, true, [3, 3]), expected);
        for w in 1..40 {
            for h in 1..40 {
                let rows = shape(Kind::Ellipse, false, [w - 1, h - 1]);
                assert!(rows.iter().all(|r| r.contains('#')), "{w} {h}");
                assert!(rows.iter().any(|r| !r.contains('.')), "{w} {h}");
                assert!(rows.iter().eq(rows.iter().rev()), "{w} {h}");
                let is_mirrored = |r: &String| r.chars().eq(r.chars().rev());
                assert!(rows.iter().all(is_mirrored), "{w} {h}");
                let column = |i: usize| rows.iter().any(|r| r.as_bytes()[i] == b'#');
                assert!((0..w as usize).all(column), "{w} {h}");
            }
        }
    }

    #[test]
    fn outlines_are_one_tile_wide() {
        assert_eq!(
            shape(Kind::Rectangle, true, [3, -2]),
            ["####", "#..#", "####"]
        );
        assert_eq!(shape(Kind::Rectangle, true, [1, 1]), ["##", "##"]);
        assert_eq!(shape(Kind::Rectangle, true, [0, 0]), ["#"]);
    }

    #[test]
    fn lines_are_as_wide_as_the_brush() {
        assert_eq!(shape(Kind::Line, false, [2, 2]), ["#..", ".#.", "..#"]);
        let line = Shape {
            kind: Kind::Line,
            ..Shape::RECTANGLE
        };
        let region = line.region([0, 0], [-2, 0], [2, 2]).unwrap();
        assert_eq!(region.area, [-2, 0, 4, 2]);
        assert!(region.is_rectangle());
    }

    #[test]
    fn lines_have_no_gaps() {
        let mut last = [3, -2];
        for p in line([3, -2], [-20, 9]) {
            assert!((p[0] - last[0]).abs() <= 1 && (p[1] - last[1]).abs() <= 1);
            last = p;
        }
        assert_eq!(last, [-20, 9]);
        assert_eq!(line([1, 1], [1, 1]).count(), 0);
    }

    #[test]
    fn even_shapes_go_where_the_mouse_is() {
        let end = |kind, to| {
            let shape = Shape {
                kind,
                is_outline: false,
                is_even: true,
            };
            shape.end([10, 10], to)
        };
        assert_eq!(end(Kind::Ellipse, [15, 8]), [15, 5]);
        assert_eq!(end(Kind::Ellipse, [10, 14]), [14, 14]);
        assert_eq!(end(Kind::Line, [20, 12]), [20, 10]);
        assert_eq!(end(Kind::Line, [3, 18]), [2, 18]);
        assert_eq!(end(Kind::Line, [10, 10]), [10, 10]);
    }

    #[test]
    fn huge_shapes_are_refused() {
        let far = [i32::MAX, i32::MIN];
        assert_eq!(Shape::RECTANGLE.region([0, 0], far, [1, 1]), None);
        let even = Shape {
            is_even: true,
            ..Shape::RECTANGLE
        };
        assert_eq!(even.region([-5, 5], far, [1, 1]), None);
        assert_eq!(Region::freehand(&[[0.0, 1e9], [0.0, 0.0]]), None);
    }

    #[test]
    fn paths_are_closed_and_filled() {
        // A triangle that is open at the bottom
        let path = [[0.5, 4.5], [2.5, 0.5], [4.5, 4.5]];
        let region = Region::freehand(&path).unwrap();
        assert_eq!(region.area, [0, 0, 5, 5]);
        assert_eq!(picture(&region)[4], "#####");
        assert_eq!(picture(&region)[0], "..#..");
        // Only a click, and a line to a side and back
        let one = Region::freehand(&[[-0.5, 7.2]]).unwrap();
        assert_eq!((one.area, picture(&one)), ([-1, 7, 1, 1], vec!["#".into()]));
        let line = Region::freehand(&[[0.5, 0.5], [3.5, 0.5], [0.5, 0.5]]).unwrap();
        assert_eq!(picture(&line), ["####"]);
        // The loops of an eight are both filled.
        let eight = [[0.5, 0.5], [8.5, 6.5], [8.5, 0.5], [0.5, 6.5]];
        let eight = Region::freehand(&eight).unwrap();
        assert!(eight.contains(1, 3) && eight.contains(7, 3) && !eight.contains(4, 1));
    }

    #[test]
    fn a_bucket_stays_inside_of_walls() {
        let map = ["#####..", "#...#..", "#.#.#..", "#...##.", "####..#"];
        let tiles = Tiles::from_fn(TilesKind::Tiles, 7, 5, |x, y| Cell {
            index: (map[y as usize].as_bytes()[x as usize] == b'#') as u8,
            ..Cell::default()
        });
        let ring = Region::connected(&tiles, [1, 1]).unwrap();
        assert_eq!(picture(&ring), ["###", "#.#", "###"]);
        let wall = Region::connected(&tiles, [0, 0]).unwrap();
        assert_eq!(wall.area, [0, 0, 6, 5]);
        assert!(!wall.contains(2, 2) && !wall.contains(6, 4) && wall.contains(5, 3));
        // The outside is only connected over a corner.
        let outside = Region::connected(&tiles, [6, 0]).unwrap();
        assert!(outside.contains(6, 3) && !outside.contains(5, 4));
        assert_eq!(Region::connected(&tiles, [7, 0]), None);
    }

    #[test]
    fn parts_and_their_differences_fit_together() {
        let circle = Region::ellipse([10, 20, 9, 9]);
        let part = circle.cut([12, 18, 20, 5]);
        for x in 0..20 {
            for y in 0..5 {
                assert_eq!(part.contains(x, y), circle.contains(12 + x, 18 + y));
            }
        }
        assert_eq!(circle.moved([-10, -20]), Region::ellipse([0, 0, 9, 9]));
        let copy = Region::from_fn([9, 9], |x, y| circle.contains(10 + x as i32, 20 + y as i32));
        assert_eq!(copy, Region::ellipse([0, 0, 9, 9]));
        assert_eq!(
            without(&[[0, 9]], &[[-3, 1], [4, 5], [8, 20]]),
            [[1, 4], [5, 8]]
        );
        assert_eq!(common(&[[0, 4], [6, 9]], &[[2, 7]]), [[2, 4], [6, 7]]);
    }
}
