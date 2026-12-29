//! Typed, editable representation of a map.
//!
//! Groups, layers and images carry an [`Id`] that stays the same while other objects are
//! added, removed or reordered. Files store plain indices; the conversion happens on load
//! and save. Stable ids are what allows several people to edit one map at the same time.

use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Id(pub u64);

pub const TILEFLAG_XFLIP: u8 = 1;
pub const TILEFLAG_YFLIP: u8 = 2;
pub const TILEFLAG_OPAQUE: u8 = 4;
pub const TILEFLAG_ROTATE: u8 = 8;

/// Both axes use the same limit as DDNet.
pub const MAX_LAYER_DIMENSION: u32 = (1 << 16) - 2;
/// Total tile limit per layer, bounding memory for files and network peers.
pub const MAX_LAYER_TILES: u64 = 100_000_000;
pub const MAX_IMAGES: usize = 64;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Map {
    pub info: Info,
    /// Commands that the server executes when it loads the map
    pub settings: Vec<Setting>,
    pub images: Vec<Image>,
    pub sounds: Vec<Sound>,
    pub groups: Vec<Group>,
    pub envelopes: Vec<Envelope>,
}

/// Strings are bytes because old maps contain text that is not valid UTF-8.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Info {
    pub author: Vec<u8>,
    pub version: Vec<u8>,
    pub credits: Vec<u8>,
    pub license: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Setting {
    pub id: Id,
    pub command: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Image {
    pub id: Id,
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// External images are referenced by name and not stored in the map file.
    pub external: bool,
    /// RGBA pixels. For external images this is `None` until the editor has found the file.
    pub pixels: Option<Arc<Vec<u8>>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sound {
    pub id: Id,
    pub name: String,
    pub external: bool,
    pub data: Arc<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub id: Id,
    pub props: GroupProps,
    pub layers: Vec<Layer>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupProps {
    pub name: String,
    pub offset: [i32; 2],
    pub parallax: [i32; 2],
    pub clipping: bool,
    /// x, y, width, height
    pub clip: [i32; 4],
}

impl Default for GroupProps {
    fn default() -> Self {
        Self {
            name: String::new(),
            offset: [0; 2],
            parallax: [100; 2],
            clipping: false,
            clip: [0; 4],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub id: Id,
    pub props: LayerProps,
    pub content: LayerContent,
}

/// Properties of all layer types. The ones a layer type has no use for keep their defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerProps {
    pub name: String,
    /// Raw layer flags; bit 0 marks the layer as detail.
    pub flags: i32,
    pub image: Option<Id>,
    pub color: [i32; 4],
    /// References to objects that are gone are kept, so that undoing their removal restores them.
    pub color_env: Option<Id>,
    pub color_env_offset: i32,
    pub automapper: Option<Automapper>,
}

impl Default for LayerProps {
    fn default() -> Self {
        Self {
            name: String::new(),
            flags: 0,
            image: None,
            color: [255; 4],
            color_env: None,
            color_env_offset: 0,
            automapper: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Automapper {
    pub config: i32,
    pub seed: i32,
    pub flags: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LayerContent {
    Tiles(Tiles),
    Quads(Vec<Quad>),
    Sounds {
        sound: Option<Id>,
        sources: Vec<SoundSource>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TilesKind {
    Tiles,
    Game,
    Front,
    Tele,
    Speedup,
    Switch,
    Tune,
}

impl TilesKind {
    pub fn is_physics(self) -> bool {
        self != Self::Tiles
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Tiles => "Tiles",
            Self::Game => "Game",
            Self::Front => "Front",
            Self::Tele => "Tele",
            Self::Speedup => "Speedup",
            Self::Switch => "Switch",
            Self::Tune => "Tune",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tiles {
    pub kind: TilesKind,
    pub width: u32,
    pub height: u32,
    /// Shared, as big maps have over 100 million tiles: copies of a map, for example to save it in
    /// the background, only cost something for the layers that are edited afterwards.
    #[serde(with = "crate::runs")]
    pub cells: Arc<Vec<Cell>>,
}

impl Tiles {
    pub fn new(kind: TilesKind, width: u32, height: u32) -> Self {
        Self {
            kind,
            width,
            height,
            cells: Arc::new(vec![Cell::default(); width as usize * height as usize]),
        }
    }

    pub fn cells_mut(&mut self) -> &mut [Cell] {
        Arc::<Vec<Cell>>::make_mut(&mut self.cells)
    }

    pub fn get(&self, x: i32, y: i32) -> Option<Cell> {
        self.index(x, y).map(|i| self.cells[i as usize])
    }

    pub fn index(&self, x: i32, y: i32) -> Option<u32> {
        (x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height)
            .then(|| y as u32 * self.width + x as u32)
    }

    pub fn resized(&self, width: u32, height: u32) -> Self {
        let mut new = Self::new(self.kind, width, height);
        let columns = width.min(self.width) as usize;
        let cells = new.cells_mut();
        for y in 0..height.min(self.height) as usize {
            let (from, to) = (y * self.width as usize, y * width as usize);
            cells[to..to + columns].copy_from_slice(&self.cells[from..from + columns]);
        }
        new
    }
}

/// One tile of any tile layer type. What `number`, `extra` and `angle` hold depends on the type:
///
/// | layer   | number | extra     | angle |
/// |---------|--------|-----------|-------|
/// | tele    | number | -         | -     |
/// | speedup | force  | max speed | angle |
/// | switch  | number | delay     | -     |
/// | tune    | number | -         | -     |
/// | others  | the two unused bytes of the tile (kept as is) | | - |
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub index: u8,
    pub flags: u8,
    pub number: u8,
    pub extra: u8,
    pub angle: i16,
}

/// Coordinates are 22.10 fixed point (positions) and 1/1024 (texture coordinates).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Quad {
    pub id: Id,
    /// Top left, top right, bottom left, bottom right, pivot
    pub points: [[i32; 2]; 5],
    pub colors: [[i32; 4]; 4],
    pub texcoords: [[i32; 2]; 4],
    pub pos_env: Option<Id>,
    pub pos_env_offset: i32,
    pub color_env: Option<Id>,
    pub color_env_offset: i32,
}

impl Quad {
    /// A white quad that shows the whole image
    pub fn new(id: Id, points: [[i32; 2]; 5]) -> Self {
        Self {
            id,
            points,
            colors: [[255; 4]; 4],
            texcoords: [[0, 0], [1024, 0], [0, 1024], [1024, 1024]],
            pos_env: None,
            pos_env_offset: 0,
            color_env: None,
            color_env_offset: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SoundSource {
    pub id: Id,
    pub position: [i32; 2],
    pub looped: i32,
    pub pan: i32,
    pub delay: i32,
    pub falloff: i32,
    pub pos_env: Option<Id>,
    pub pos_env_offset: i32,
    pub sound_env: Option<Id>,
    pub sound_env_offset: i32,
    /// 0 = rectangle (width, height), 1 = circle (radius, unused)
    pub shape: [i32; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub id: Id,
    pub name: String,
    pub channels: i32,
    pub synchronized: bool,
    pub points: Vec<EnvPoint>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct EnvPoint {
    /// Milliseconds
    pub time: i32,
    pub curve: i32,
    pub values: [i32; 4],
    /// In dx, in dy, out dx, out dy; four channels each
    pub bezier: [[i32; 4]; 4],
}

pub const CURVE_BEZIER: i32 = 5;

impl EnvPoint {
    fn value(&self, channel: usize) -> f32 {
        self.values[channel] as f32 / 1024.0
    }
}

impl Envelope {
    /// Value of all channels after `millis` of animation, or `None` for an empty envelope.
    pub fn eval(&self, millis: f64) -> Option<[f32; 4]> {
        let last = self.points.last()?;
        let all = |p: &EnvPoint| std::array::from_fn(|c| p.value(c));
        let millis = if last.time > 0 {
            millis.rem_euclid(last.time as f64)
        } else {
            0.0
        };
        let next = self.points.partition_point(|p| p.time as f64 <= millis);
        if next == 0 {
            return Some(all(&self.points[0]));
        }
        let Some(p1) = self.points.get(next) else {
            return Some(all(last));
        };
        let p0 = &self.points[next - 1];
        let t = ((millis - p0.time as f64) / (p1.time as f64 - p0.time as f64)) as f32;
        let a = match p0.curve {
            0 => 0.0,
            2 => t * t * t,
            3 => 1.0 - (1.0 - t).powi(3),
            4 => t * t * (3.0 - 2.0 * t),
            CURVE_BEZIER => {
                return Some(std::array::from_fn(|c| {
                    eval_bezier(p0, p1, c, millis as f32)
                }));
            }
            _ => t,
        };
        Some(std::array::from_fn(|c| {
            p0.value(c) + (p1.value(c) - p0.value(c)) * a
        }))
    }
}

fn eval_bezier(p0: &EnvPoint, p1: &EnvPoint, c: usize, time: f32) -> f32 {
    let (x0, x3) = (p0.time as f32, p1.time as f32);
    let x1 = (x0 + p0.bezier[2][c] as f32).clamp(x0, x3);
    let x2 = (x3 + p1.bezier[0][c] as f32).clamp(x0, x3);
    let curve = |a: f32, b: f32, c: f32, d: f32, t: f32| {
        let s = 1.0 - t;
        s * s * s * a + 3.0 * s * s * t * b + 3.0 * s * t * t * c + t * t * t * d
    };
    // x(t) never decreases because the control points are clamped, so bisection always converges.
    let (mut low, mut high) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (low + high) / 2.0;
        if curve(x0, x1, x2, x3, mid) < time {
            low = mid
        } else {
            high = mid
        }
    }
    let y1 = p0.value(c) + p0.bezier[3][c] as f32 / 1024.0;
    let y2 = p1.value(c) + p1.bezier[1][c] as f32 / 1024.0;
    curve(p0.value(c), y1, y2, p1.value(c), (low + high) / 2.0)
}

impl Map {
    pub fn layers(&self) -> impl Iterator<Item = &Layer> {
        self.groups.iter().flat_map(|g| &g.layers)
    }

    pub fn layer(&self, id: Id) -> Option<&Layer> {
        self.layers().find(|l| l.id == id)
    }

    pub fn layer_mut(&mut self, id: Id) -> Option<&mut Layer> {
        self.groups
            .iter_mut()
            .flat_map(|g| &mut g.layers)
            .find(|l| l.id == id)
    }

    /// Position of a layer as (group index, layer index).
    pub fn locate(&self, id: Id) -> Option<(usize, usize)> {
        self.groups
            .iter()
            .enumerate()
            .find_map(|(g, group)| Some((g, group.layers.iter().position(|l| l.id == id)?)))
    }

    pub fn envelope(&self, id: Id) -> Option<&Envelope> {
        self.envelopes.iter().find(|e| e.id == id)
    }

    pub fn physics_layer(&self, kind: TilesKind) -> Option<&Layer> {
        self.layers()
            .find(|l| l.tiles().is_some_and(|t| t.kind == kind))
    }

    pub fn game_group(&self) -> Option<&Group> {
        self.groups.iter().find(|g| {
            g.layers
                .iter()
                .any(|l| l.tiles().is_some_and(|t| t.kind == TilesKind::Game))
        })
    }

    /// The map the editor starts with: a sky quad and an empty 50x50 game layer, like in DDNet.
    pub fn default_map() -> Self {
        let sky = |c: [i32; 3]| [c[0], c[1], c[2], 255];
        let (top, bottom) = (sky([94, 132, 174]), sky([204, 232, 255]));
        let (w, h) = (800 << 10, 600 << 10);
        let quad = Quad {
            colors: [top, top, bottom, bottom],
            ..Quad::new(Id(5), [[-w, -h], [w, -h], [-w, h], [w, h], [0, 0]])
        };
        let layer = |id, name: &str, content| Layer {
            id: Id(id),
            props: LayerProps {
                name: name.into(),
                ..Default::default()
            },
            content,
        };
        Self {
            groups: vec![
                Group {
                    id: Id(1),
                    props: GroupProps {
                        parallax: [0, 0],
                        ..Default::default()
                    },
                    layers: vec![layer(2, "", LayerContent::Quads(vec![quad]))],
                },
                Group {
                    id: Id(3),
                    props: GroupProps {
                        name: "Game".into(),
                        ..Default::default()
                    },
                    layers: vec![layer(
                        4,
                        "Game",
                        LayerContent::Tiles(Tiles::new(TilesKind::Game, 50, 50)),
                    )],
                },
            ],
            ..Default::default()
        }
    }
}

impl Layer {
    pub fn tiles(&self) -> Option<&Tiles> {
        match &self.content {
            LayerContent::Tiles(tiles) => Some(tiles),
            _ => None,
        }
    }
}
