//! Pictures of names with the letters and the outline of DDNet's `text.cpp`. egui has no outlines,
//! and its font sizes mean the height of a line instead of the size of the letters.

use crate::widgets::icon;
use ab_glyph_rasterizer::{Point, Rasterizer, point};
use eframe::egui::*;
use skrifa::charmap::Charmap;
use skrifa::instance::{LocationRef, Size};
use skrifa::metrics::GlyphMetrics;
use skrifa::outline::{DrawSettings, HintingInstance, OutlineGlyphCollection, OutlinePen, Target};
use skrifa::{FontRef, MetadataProvider};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// How dark the outline of name plates is
const OUTLINE: f32 = 0.5;
/// So many are kept, which is far more than there are players.
const KEPT: usize = 128;

pub struct NamePicture {
    texture: TextureHandle,
    /// Without the space around it, in pixels
    width: f32,
    /// The size of the font in pixels, which is also the height
    height: f32,
    /// Around the text, for outlines and letters that go below or above the others
    space: f32,
}

#[derive(Default)]
pub struct NamePictures(RefCell<HashMap<(String, u32), Rc<NamePicture>>>);

impl NamePictures {
    pub fn get(&self, ctx: &Context, name: &str, size: u32) -> Rc<NamePicture> {
        let mut all = self.0.borrow_mut();
        let key = (name.to_owned(), size);
        if let Some(found) = all.get(&key) {
            return found.clone();
        }
        if all.len() >= KEPT {
            all.clear();
        }
        let new = Rc::new(NamePicture::new(ctx, name, size));
        all.insert(key, new.clone());
        new
    }
}

/// The closed lines around a letter
#[derive(Default)]
struct Outline(Vec<Vec<Point>>);

fn mix(a: Point, b: Point, amount: f32) -> Point {
    let mix = |a: f32, b: f32| a + (b - a) * amount;
    point(mix(a.x, b.x), mix(a.y, b.y))
}

impl Outline {
    fn curve(&mut self, at: impl Fn(f32, Point) -> Point) {
        const STEPS: usize = 8;
        let Some(line) = self.0.last_mut() else {
            return;
        };
        let from = line[line.len() - 1];
        line.extend((1..=STEPS).map(|i| at(i as f32 / STEPS as f32, from)));
    }
}

impl OutlinePen for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(vec![point(x, y)]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        if let Some(line) = self.0.last_mut() {
            line.push(point(x, y));
        }
    }

    fn quad_to(&mut self, bx: f32, by: f32, x: f32, y: f32) {
        self.curve(|i, a| {
            let (b, c) = (point(bx, by), point(x, y));
            let (ab, bc) = (mix(a, b, i), mix(b, c, i));
            mix(ab, bc, i)
        });
    }

    fn curve_to(&mut self, bx: f32, by: f32, cx: f32, cy: f32, x: f32, y: f32) {
        self.curve(|i, a| {
            let (b, c, d) = (point(bx, by), point(cx, cy), point(x, y));
            let (ab, bc, cd) = (mix(a, b, i), mix(b, c, i), mix(c, d, i));
            let (abc, bcd) = (mix(ab, bc, i), mix(bc, cd, i));
            mix(abc, bcd, i)
        });
    }

    fn close(&mut self) {}
}

/// The letters of DDNet's font in one size
pub struct Letters<'a> {
    glyphs: OutlineGlyphCollection<'a>,
    chars: Charmap<'a>,
    metrics: GlyphMetrics<'a>,
    /// FreeType does the same: it moves strokes to whole pixels, so that they are sharp.
    hinting: Option<HintingInstance>,
    scale: Size,
}

impl Letters<'_> {
    pub fn new(size: u32) -> Self {
        Self::of(crate::assets::FONT, size)
    }

    fn of(font: &'static [u8], size: u32) -> Self {
        let font = FontRef::new(font).expect("a font");
        let (scale, place) = (Size::new(size as f32), LocationRef::default());
        let glyphs = font.outline_glyphs();
        Self {
            hinting: HintingInstance::new(&glyphs, scale, place, Target::default()).ok(),
            glyphs,
            chars: font.charmap(),
            metrics: font.glyph_metrics(scale, place),
            scale,
        }
    }

    /// Its lines, and how far the next letter is away in pixels
    fn outline(&self, c: char) -> (Outline, i32) {
        let glyph = self.chars.map(c).unwrap_or_default();
        let mut advance = self.metrics.advance_width(glyph);
        let mut outline = Outline::default();
        if let Some(glyph) = self.glyphs.get(glyph) {
            let settings = match &self.hinting {
                Some(hinting) => DrawSettings::hinted(hinting, false),
                None => DrawSettings::unhinted(self.scale, LocationRef::default()),
            };
            if let Ok(adjusted) = glyph.draw(settings, &mut outline) {
                advance = adjusted.advance_width.or(advance);
            }
        }
        (outline, advance.unwrap_or_default().round() as i32)
    }

    /// Only the pixels it covers: how many are in a row, and how much of each is covered
    pub fn fill(&self, c: char) -> Option<(usize, Vec<f32>)> {
        let letter = Letter::new(&self.outline(c).0, 0)?;
        Some((letter.width, letter.fill))
    }
}

/// One letter on its own pixels, with a border that its outline fits into
struct Letter {
    width: usize,
    height: usize,
    fill: Vec<f32>,
    /// Where it starts and ends, seen from the pen on the baseline
    left: i32,
    bottom: i32,
}

impl Letter {
    fn new(lines: &Outline, border: usize) -> Option<Self> {
        let points = lines.0.iter().flat_map(|line| line.iter());
        let (mut min, mut max) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in points {
            min = [min[0].min(p.x), min[1].min(p.y)];
            max = [max[0].max(p.x), max[1].max(p.y)];
        }
        if min[0] > max[0] {
            return None;
        }
        let (min, max) = (min.map(f32::floor), max.map(f32::ceil));
        let [width, height] = [0, 1].map(|i| (max[i] - min[i]) as usize + 2 * border);
        let mut canvas = Rasterizer::new(width, height);
        let to = |p: Point| {
            let border = border as f32;
            // Fonts count upwards.
            point(p.x - min[0] + border, max[1] - p.y + border)
        };
        for line in &lines.0 {
            for (a, b) in line.iter().zip(line.iter().cycle().skip(1)) {
                canvas.draw_line(to(*a), to(*b));
            }
        }
        let mut fill = vec![0.0; width * height];
        canvas.for_each_pixel(|i, amount| fill[i] = amount.min(1.0));
        Some(Self {
            width,
            height,
            fill,
            left: min[0] as i32,
            bottom: -min[1] as i32,
        })
    }

    /// `CGlyphMap::Grow`: the strongest pixel in a circle around this one
    fn outline(&self, x: usize, y: usize, thickness: i32) -> f32 {
        let mut most = 0.0f32;
        for dy in -thickness..=thickness {
            for dx in -thickness..=thickness {
                let (x, y) = (x as i32 + dx, y as i32 + dy);
                if (0..self.width as i32).contains(&x) && (0..self.height as i32).contains(&y) {
                    let distance = ((dx * dx + dy * dy) as f32).sqrt();
                    let amount = 1.0 - (distance - thickness as f32).clamp(0.0, 1.0);
                    most = most.max(self.fill[y as usize * self.width + x as usize] * amount);
                }
            }
        }
        most
    }
}

/// How thick the outline is for a size of the font
fn thickness(size: u32) -> usize {
    match size {
        49.. => 4,
        18.. => 2,
        _ => 1,
    }
}

/// The pixels with the space around them, and the width without it
fn draw(name: &str, size: u32) -> (ColorImage, usize, usize) {
    let font = match name {
        icon::GAMEPAD => Letters::of(crate::assets::ICON_FONT, size),
        _ => Letters::new(size),
    };
    let thickness = thickness(size);
    let border = thickness + 1;
    let space = size as usize / 2 + border;

    // DDNet places letters on whole pixels, starts at the first one and ends after the last one.
    let mut letters = vec![];
    let (mut pen, mut width) = (0, 0);
    let count = name.chars().count();
    for (i, c) in name.chars().enumerate() {
        let (outline, advance) = font.outline(c);
        let Some(letter) = Letter::new(&outline, border) else {
            pen += advance;
            width = width.max(pen);
            continue;
        };
        if i == 0 {
            pen -= letter.left;
        }
        let left = pen + letter.left;
        pen += advance;
        let end = left + letter.width as i32;
        width = width.max(if i + 1 == count { end } else { pen });
        letters.push((left, letter));
    }

    let picture_width = width as usize + 2 * space;
    let picture_height = size as usize + 2 * space;
    // The white part and how much is covered, as the outline is black
    let mut pixels = vec![[0.0f32; 2]; picture_width * picture_height];
    for (left, letter) in letters {
        let x0 = left + space as i32;
        // Its border counts as well, which moves all letters up a little.
        let y0 = (space + size as usize) as i32 + letter.bottom - letter.height as i32;
        for y in 0..letter.height {
            for x in 0..letter.width {
                let (to_x, to_y) = (x0 + x as i32, y0 + y as i32);
                let is_inside = (0..picture_width as i32).contains(&to_x)
                    && (0..picture_height as i32).contains(&to_y);
                if !is_inside {
                    continue;
                }
                let fill = letter.fill[y * letter.width + x];
                let outline = letter.outline(x, y, thickness as i32) * OUTLINE * (1.0 - fill);
                let to = &mut pixels[to_y as usize * picture_width + to_x as usize];
                let covered = fill + outline;
                *to = [
                    fill + to[0] * (1.0 - covered),
                    covered + to[1] * (1.0 - covered),
                ];
            }
        }
    }
    let color = |[white, covered]: [f32; 2]| {
        let [white, covered] = [white, covered].map(|v| (v * 255.0).round() as u8);
        Color32::from_rgba_premultiplied(white, white, white, covered)
    };
    let pixels = pixels.into_iter().map(color).collect();
    let image = ColorImage::new([picture_width, picture_height], pixels);
    (image, width as usize, space)
}

impl NamePicture {
    fn new(ctx: &Context, name: &str, size: u32) -> Self {
        let (image, width, space) = draw(name, size);
        Self {
            texture: ctx.load_texture("name", image, TextureOptions::LINEAR),
            width: width as f32,
            height: size as f32,
            space: space as f32,
        }
    }

    /// In pixels, like the size of the font
    pub fn width(&self) -> f32 {
        self.width
    }

    /// Draws it around a place, where one of its pixels has a size of `scale`.
    pub fn draw(&self, painter: &Painter, at: Pos2, scale: f32, tint: Color32) {
        let size = vec2(self.width, self.height) + Vec2::splat(2.0 * self.space);
        let rect = Rect::from_center_size(at, size * scale);
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        painter.image(self.texture.id(), rect, uv, tint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_have_a_faint_even_outline() {
        let (image, width, space) = draw("l", 21);
        let row = |y: usize| &image.pixels[y * image.size[0]..][..image.size[0]];
        // The middle of an l: the outline, the letter and the outline again
        let line = row(space + 21 / 2);
        let alpha: Vec<_> = line.iter().map(|p| p.a()).collect();
        let first = alpha.iter().position(|a| *a > 0).unwrap();
        let last = alpha.iter().rposition(|a| *a > 0).unwrap();
        assert!(alpha[first..=last].contains(&255));
        assert!((1..=128).contains(&alpha[first]) && line[first].r() == 0);
        // The letter and two pixels at each side
        assert!((5..=8).contains(&(last - first + 1)), "{alpha:?}");
        assert!(first >= space && last < space + width);
        // Nothing is cut off, also below and above.
        let (image, ..) = draw("jÅ", 21);
        let [w, h] = image.size;
        let edge = (0..w).flat_map(|x| [x, x + (h - 1) * w]);
        assert!(edge.map(|i| image.pixels[i].a()).all(|a| a == 0));
        assert_eq!(draw("", 16).1, 0);
        // The sign is wider than high, and has its own font.
        let (image, width, _) = draw(icon::GAMEPAD, 20);
        assert!((24..=32).contains(&width), "{width}");
        assert!(image.pixels.iter().any(|p| p.a() == 255));
    }
}
