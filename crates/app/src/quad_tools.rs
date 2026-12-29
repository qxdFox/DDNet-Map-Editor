//! Calculations for editing quads: snapping to others, cutting with the knife, and quad art.

use crate::assets::Pixels;
use ddmap::{Id, Quad};
use std::collections::BTreeMap;

pub type Point = [i32; 2];

/// How far moved points have to be shifted to line up with others.
#[derive(Default)]
pub struct Alignment {
    pub shift: Point,
    /// Lines between the points that are in line afterwards
    pub lines: Vec<[Point; 2]>,
}

/// Finds the smallest shift for each axis that puts one of `moved` in line with one of `targets`.
pub fn align(moved: &[Point], targets: &[Point], reach: [i32; 2]) -> Alignment {
    let mut alignment = Alignment::default();
    let mut aligned = [false; 2];
    for axis in 0..2 {
        // Layers can have many thousands of quads, so not every pair can be compared.
        let mut values: Vec<i32> = moved.iter().map(|p| p[axis]).collect();
        values.sort_unstable();
        values.dedup();
        let nearest = targets.iter().filter_map(|target| {
            let next = values.partition_point(|v| *v < target[axis]);
            let around = values.get(next.wrapping_sub(1)).into_iter();
            let around = around.chain(values.get(next));
            let shifts = around.map(|v| target[axis] as i64 - *v as i64);
            shifts.min_by_key(|d| d.abs())
        });
        let best = nearest.min_by_key(|d| d.abs());
        if let Some(shift) = best.filter(|d| d.abs() <= reach[axis] as i64) {
            alignment.shift[axis] = shift as i32;
            aligned[axis] = true;
        }
    }
    let shift = alignment.shift;
    let moved: Vec<Point> = moved
        .iter()
        .map(|p| [0, 1].map(|i| p[i].saturating_add(shift[i])))
        .collect();
    for axis in (0..2).filter(|axis| aligned[*axis]) {
        // Everything at the same place needs only one line.
        let mut ranges = BTreeMap::<i32, [i32; 2]>::new();
        for p in &moved {
            let range = ranges.entry(p[axis]).or_insert([p[1 - axis]; 2]);
            *range = [range[0].min(p[1 - axis]), range[1].max(p[1 - axis])];
        }
        let mut reached = BTreeMap::<i32, [i32; 2]>::new();
        for p in targets {
            if let Some(own) = ranges.get(&p[axis]) {
                let range = reached.entry(p[axis]).or_insert(*own);
                *range = [range[0].min(p[1 - axis]), range[1].max(p[1 - axis])];
            }
        }
        for (at, range) in reached {
            alignment.lines.push(range.map(|other| match axis {
                0 => [at, other],
                _ => [other, at],
            }));
        }
    }
    alignment
}

/// The corners and the center of a rectangle: left, top, right and bottom
pub fn rectangle_points([left, top, right, bottom]: [i32; 4]) -> [Point; 5] {
    let middle = |a: i32, b: i32| ((a as i64 + b as i64) / 2) as i32;
    [
        [left, top],
        [right, top],
        [left, bottom],
        [right, bottom],
        [middle(left, right), middle(top, bottom)],
    ]
}

type Vector = [f64; 2];

fn cross(a: Vector, b: Vector, c: Vector) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])
}

/// How much each corner of a triangle counts at a point. `None` if the point is outside.
fn weights(point: Vector, [a, b, c]: [Vector; 3]) -> Option<[f64; 3]> {
    let area = cross(a, b, c);
    if area.abs() < 1e-9 {
        return None;
    }
    let weights = [
        cross(point, b, c) / area,
        cross(point, c, a) / area,
        cross(point, a, b) / area,
    ];
    weights.iter().all(|w| *w > -1e-4).then_some(weights)
}

/// Cuts pieces out of a quad.
pub struct Knife {
    pub quad: Id,
    /// Where was clicked, in world units
    pub points: Vec<Vector>,
}

/// The order in which the corners of a quad surround it
const AROUND: [usize; 4] = [0, 1, 3, 2];

fn corners(quad: &Quad) -> [Vector; 4] {
    std::array::from_fn(|i| quad.points[i].map(|v| v as f64 / 1024.0))
}

/// Quads are drawn as two triangles, which share the diagonal from the first to the last corner.
fn find_triangle(quad: &Quad, point: Vector) -> Option<([usize; 3], [f64; 3])> {
    let c = corners(quad);
    [[0, 3, 1], [0, 3, 2]]
        .into_iter()
        .find_map(|t| Some((t, weights(point, t.map(|i| c[i]))?)))
}

pub fn is_inside(quad: &Quad, point: Vector) -> bool {
    find_triangle(quad, point).is_some()
}

/// Where the knife goes if the mouse is at a point: with a grid to its next crossing, or to where
/// its lines meet the edges of the quad. Without one to close corners and edges.
pub fn knife_position(quad: &Quad, mouse: Vector, grid: Option<f64>, reach: f64) -> Option<Vector> {
    let c = corners(quad);
    let edges: [[Vector; 2]; 4] = std::array::from_fn(|i| [c[AROUND[i]], c[AROUND[(i + 1) % 4]]]);
    let nearest = |candidates: Vec<(f64, Vector)>, reach: f64| {
        let near = candidates.into_iter().filter(|(d, _)| *d <= reach);
        near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, p)| p)
    };
    let distance = |p: Vector| (p[0] - mouse[0]).hypot(p[1] - mouse[1]);
    let point = if let Some(spacing) = grid {
        let on_grid = mouse.map(|v| (v / spacing).round() * spacing);
        if is_inside(quad, on_grid) {
            return Some(on_grid);
        }
        let mut found = vec![];
        for [a, b] in edges {
            for axis in 0..2 {
                let length = b[axis] - a[axis];
                let t = (on_grid[axis] - a[axis]) / length;
                if length.abs() > 1e-6 && (0.0..=1.0).contains(&t) {
                    let mut p = on_grid;
                    p[1 - axis] = a[1 - axis] + t * (b[1 - axis] - a[1 - axis]);
                    found.push(((p[1 - axis] - on_grid[1 - axis]).abs(), p));
                }
            }
        }
        nearest(found, spacing)
    } else {
        nearest(c.map(|p| (distance(p), p)).into(), reach).or_else(|| {
            let on_edge = edges.iter().filter_map(|[a, b]| {
                let along = [b[0] - a[0], b[1] - a[1]];
                let length = along[0] * along[0] + along[1] * along[1];
                let t = (0..2).map(|i| (mouse[i] - a[i]) * along[i]).sum::<f64>() / length;
                let p = [a[0] + t * along[0], a[1] + t * along[1]];
                (0.0..=1.0).contains(&t).then_some((distance(p), p))
            });
            nearest(on_edge.collect(), reach)
        })
    };
    point
        .or(Some(mouse))
        .filter(|point| is_inside(quad, *point))
}

/// A new quad with four points of an existing one as its corners. Colors and texture stay the
/// same at every point.
pub fn slice(quad: &Quad, points: [Vector; 4], id: Id) -> Option<Quad> {
    let [mut a, mut b, mut c, mut d] = points;
    // The shared edge of the two triangles has to be inside, also if one corner points inwards.
    if weights(d, [a, b, c]).is_some() || weights(b, [a, c, d]).is_some() {
        (a, b, c, d) = (b, c, d, a);
    }
    // From the order around it to the one that quads use
    let ordered = [a, b, d, c];
    let mut new = Quad {
        id,
        pos_env: -1,
        pos_env_offset: 0,
        color_env: -1,
        color_env_offset: 0,
        ..*quad
    };
    for (i, point) in ordered.into_iter().enumerate() {
        let (triangle, weights) = find_triangle(quad, point)?;
        let mix = |value: &dyn Fn(usize) -> i32| {
            let parts = triangle.iter().zip(weights);
            parts
                .map(|(c, w)| value(*c) as f64 * w)
                .sum::<f64>()
                .round() as i32
        };
        new.colors[i] = std::array::from_fn(|c| mix(&|corner| quad.colors[corner][c]));
        new.texcoords[i] = std::array::from_fn(|c| mix(&|corner| quad.texcoords[corner][c]));
        new.points[i] = point.map(|v| (v * 1024.0).round() as i32);
    }
    new.points[4] = [0, 1].map(|axis| {
        let sum: i64 = new.points[..4].iter().map(|p| p[axis] as i64).sum();
        (sum / 4) as i32
    });
    Some(new)
}

#[derive(Clone, Copy)]
pub struct QuadArt {
    /// Pixels of the image that become one pixel of the quad art
    pub image_pixel: u32,
    /// World units of one pixel of the quad art
    pub quad_pixel: u32,
    /// Uses one quad for neighbouring pixels of the same color.
    pub optimize: bool,
    /// Gives all quads the same pivot.
    pub centralize: bool,
}

impl Default for QuadArt {
    fn default() -> Self {
        Self {
            image_pixel: 1,
            quad_pixel: 4,
            optimize: true,
            centralize: false,
        }
    }
}

impl QuadArt {
    /// Pixels of the quad art for an image
    fn size(&self, image: &Pixels) -> [u32; 2] {
        [image.width, image.height].map(|v| v.div_ceil(self.image_pixel))
    }

    pub fn max_quads(&self, image: &Pixels) -> u64 {
        let [w, h] = self.size(image);
        w as u64 * h as u64
    }

    /// Width and height in the world
    pub fn world_size(&self, image: &Pixels) -> [i32; 2] {
        self.size(image)
            .map(|v| v.saturating_mul(self.quad_pixel).min(i32::MAX as u32 / 2) as i32)
    }

    pub fn create(&self, image: &Pixels, mut new_id: impl FnMut() -> Id) -> Vec<Quad> {
        let [w, h] = self.size(image).map(|v| v as usize);
        let step = self.image_pixel as usize;
        let color = |x: usize, y: usize| -> [u8; 4] {
            let at = (y * step * image.width as usize + x * step) * 4;
            image.data[at..at + 4].try_into().unwrap()
        };
        let mut used = vec![false; w * h];
        let mut quads = vec![];
        for y in 0..h {
            for x in 0..w {
                let pixel = color(x, y);
                if used[y * w + x] || pixel[3] == 0 {
                    continue;
                }
                let (mut width, mut height) = (1, 1);
                if self.optimize {
                    let free = |x: usize, y: usize| !used[y * w + x] && color(x, y) == pixel;
                    while y + height < h && free(x, y + height) {
                        height += 1;
                    }
                    while x + width < w && (y..y + height).all(|y| free(x + width, y)) {
                        width += 1;
                    }
                    for y in y..y + height {
                        used[y * w + x..y * w + x + width].fill(true);
                    }
                }
                let fixed = |v: usize| (v as i64 * self.quad_pixel as i64 * 1024) as i32;
                let b = [fixed(x), fixed(y), fixed(x + width), fixed(y + height)];
                let mut points = rectangle_points(b);
                if self.centralize {
                    points[4] = [-1024; 2];
                }
                quads.push(Quad {
                    id: new_id(),
                    points,
                    colors: [pixel.map(i32::from); 4],
                    texcoords: [[0, 0], [1024, 0], [0, 1024], [1024, 1024]],
                    pos_env: -1,
                    pos_env_offset: 0,
                    color_env: -1,
                    color_env_offset: 0,
                });
            }
        }
        quads
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(points: [Point; 4]) -> Quad {
        Quad {
            id: Id(1),
            points: std::array::from_fn(|i| points.get(i).map_or([0; 2], |p| p.map(|v| v * 1024))),
            colors: [[0; 4], [255; 4], [0; 4], [255; 4]],
            texcoords: [[0, 0], [1024, 0], [0, 1024], [1024, 1024]],
            pos_env: 3,
            pos_env_offset: 0,
            color_env: -1,
            color_env_offset: 0,
        }
    }

    #[test]
    fn moved_points_snap_to_the_nearest_target() {
        let targets = [[100, 0], [103, 50], [500, 500]];
        let result = align(&[[96, 20], [300, 300]], &targets, [10, 10]);
        assert_eq!(result.shift, [4, 0]);
        assert_eq!(result.lines, [[[100, 0], [100, 20]]]);
        // Nothing is moved if it is too far, or if the grid allows no shift.
        assert!(align(&[[80, 20]], &targets, [10, 10]).lines.is_empty());
        assert_eq!(align(&[[96, 20]], &targets, [0, 0]).shift, [0, 0]);
        let exact = align(&[[100, 50]], &targets, [0, 0]);
        assert_eq!(exact.lines.len(), 2);
        assert!(align(&[], &targets, [10, 10]).lines.is_empty());
    }

    #[test]
    fn slices_keep_colors_and_texture() {
        let quad = quad([[0, 0], [100, 0], [0, 100], [100, 100]]);
        let points = [[50.0, 0.0], [100.0, 0.0], [100.0, 50.0], [50.0, 50.0]];
        let new = slice(&quad, points, Id(9)).unwrap();
        assert_eq!(
            new.texcoords,
            [[512, 0], [1024, 0], [512, 512], [1024, 512]]
        );
        assert_eq!(new.colors, [[128; 4], [255; 4], [128; 4], [255; 4]]);
        assert_eq!(new.points[4], [75 << 10, 25 << 10]);
        assert_eq!((new.id, new.pos_env), (Id(9), -1));
        assert!(slice(&quad, points.map(|p| p.map(|v| v + 60.0)), Id(9)).is_none());
    }

    /// Whatever the order of the clicks, the triangles of a slice cover its outline once.
    #[test]
    fn slices_with_a_dent_are_filled_correctly() {
        let quad = quad([[0, 0], [100, 0], [0, 100], [100, 100]]);
        let dent = [[10.0, 10.0], [50.0, 40.0], [90.0, 10.0], [50.0, 90.0]];
        for start in 0..4 {
            let points = std::array::from_fn(|i| dent[(start + i) % 4]);
            let new = slice(&quad, points, Id(2)).unwrap();
            assert!(!is_inside(&new, [50.0, 25.0]), "{start}");
            for inside in [[30.0, 35.0], [70.0, 35.0], [50.0, 60.0]] {
                assert!(is_inside(&new, inside), "{start} {inside:?}");
            }
        }
    }

    #[test]
    fn the_knife_snaps() {
        let quad = quad([[0, 0], [100, 0], [0, 100], [100, 100]]);
        let at = |mouse, grid| knife_position(&quad, mouse, grid, 4.0);
        assert_eq!(at([2.0, -1.0], None), Some([0.0, 0.0]));
        assert_eq!(at([50.0, 101.0], None), Some([50.0, 100.0]));
        assert_eq!(at([50.0, 45.0], None), Some([50.0, 45.0]));
        assert_eq!(at([50.0, 120.0], None), None);
        assert_eq!(at([50.0, 45.0], Some(32.0)), Some([64.0, 32.0]));
        // The next crossing is outside, but its line meets the edge.
        assert_eq!(at([125.0, 32.0], Some(32.0)), Some([100.0, 32.0]));
    }

    #[test]
    fn quad_art_covers_every_visible_pixel_once() {
        let (r, g, none) = ([255, 0, 0, 255], [0, 255, 0, 255], [9, 9, 9, 0]);
        let image = Pixels {
            width: 3,
            height: 3,
            data: [r, r, g, r, r, g, none, r, r].concat(),
        };
        for optimize in [false, true] {
            let art = QuadArt {
                optimize,
                ..Default::default()
            };
            let mut next = 0;
            let quads = art.create(&image, || {
                next += 1;
                Id(next)
            });
            assert_eq!(quads.len(), if optimize { 3 } else { 8 });
            for y in 0..3 {
                for x in 0..3 {
                    let center = [x, y].map(|v| v as f64 * 4.0 + 2.0);
                    let hits: Vec<_> = quads.iter().filter(|q| is_inside(q, center)).collect();
                    let at = (y * 3 + x) * 4;
                    if image.data[at + 3] == 0 {
                        assert!(hits.is_empty());
                    } else {
                        assert_eq!(hits.len(), 1);
                        assert_eq!(hits[0].colors[0][0], image.data[at] as i32);
                    }
                }
            }
        }
        let art = QuadArt {
            image_pixel: 2,
            ..Default::default()
        };
        assert_eq!(art.world_size(&image), [8, 8]);
        assert_eq!(art.max_quads(&image), 4);
    }
}
