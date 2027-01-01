//! Draws maps with the GPU.
//!
//! The cost of a tile layer depends on the pixels it covers, not on its size: the tile indices
//! are in textures and the layer is a single rectangle. Empty blocks of 64x64 tiles are not stored.
//! Editing tiles uploads only the blocks they are in.

use bytemuck::{Pod, Zeroable};
use ddmap::*;
use eframe::egui::Color32;
use eframe::egui_wgpu::{CallbackTrait, RenderState, wgpu};
use physics::QuadZone;
use rayon::prelude::*;
use session::Change;
use session::tiles::{speedup_works, used_numbers};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wgpu::util::DeviceExt;

/// Tile layers are drawn in parts of this size, as positions in bigger ones would be inaccurate.
const CHUNK: u32 = 4096;
/// Tiles next to each other of which is known whether there are any
const PART: u32 = 8;
/// So many tiles away from the map, everything dies.
const DEATH: i32 = 201;
/// How far away from the map something is drawn, in tiles
const OUTSIDE: i32 = 300;
/// With more of these in the view, looking for empty ones would take too long.
const MANY_PARTS: usize = 1024;
/// Blocks of tiles next to each other in a texture, also in `shader.wgsl`
const PAGE: u32 = 16;
const PAGE_BLOCKS: u32 = PAGE * PAGE;
/// From this many changed blocks on, a layer is uploaded again completely.
const MANY_BLOCKS: u32 = 256;
const UNIFORM_STRIDE: u64 = 256;
/// How long new images and layers may take in each frame, so that opening a map does not block the
/// window
const LOADING_TIME: Duration = Duration::from_millis(4);
/// The same for the first frame of a map that was open before
const RETURN_TIME: Duration = Duration::from_millis(150);

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DrawUniform {
    view: [f32; 4],
    color: [f32; 4],
    origin: [f32; 2],
    size: [f32; 2],
    part: u32,
    padding: u32,
    first: [f32; 2],
    second_color: [f32; 4],
    limit: [f32; 2],
    padding_at_end: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct QuadInstance {
    points: [[f32; 2]; 5],
    texcoords: [[f32; 2]; 4],
    colors: [[f32; 4]; 4],
    slots: [u32; 2],
}

struct Texture {
    /// All 256 tiles as an array; the fallback for sizes that are not divisible by 16
    tileset: wgpu::BindGroup,
    image: wgpu::BindGroup,
    /// Identifies the uploaded pixels
    source: Option<Arc<Vec<u8>>>,
}

struct TileBuffer {
    size: [u32; 2],
    /// The value of each texel of `table`: where the block is in `cells`, counted from 1. Empty
    /// blocks have 0.
    places: Vec<u32>,
    table: wgpu::Texture,
    cells: wgpu::Texture,
    bind: wgpu::BindGroup,
    /// How many blocks are in `cells`, and how many fit
    used: u32,
    capacity: u32,
    /// Which parts of each used block have tiles, with a bit for each 8x8 of them
    filled: Vec<u64>,
}

/// The size of a texture for some blocks
fn cells_size(blocks: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: blocks.min(PAGE) * BLOCK,
        height: blocks.div_ceil(PAGE).min(PAGE) * BLOCK,
        depth_or_array_layers: blocks.div_ceil(PAGE_BLOCKS),
    }
}

struct QuadBuffer {
    count: u32,
    buffer: wgpu::Buffer,
    /// What it uses of `Buffers::slot_keys`
    slots: HashSet<SlotKey>,
}

/// Color or position, number and time offset of an envelope
type SlotKey = (bool, Id, i32);

/// Which built-in tileset the physics layers use.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Builtin {
    Entities,
    Front,
    Tele,
    Speedup,
    Switch,
    Tune,
    Arrows,
    /// Weapons, shields and so on as in the game
    Ingame,
}

enum Item {
    Checker,
    Tiles {
        texture: wgpu::BindGroup,
        cells: wgpu::BindGroup,
    },
    Quads {
        texture: wgpu::BindGroup,
        buffer: wgpu::Buffer,
        count: u32,
    },
    /// The points of quads
    Handles {
        buffer: wgpu::Buffer,
        count: u32,
    },
}

struct DrawCall {
    item: Item,
    /// Part of the window in pixels: x, y, width, height
    clip: Option<[f32; 4]>,
}

/// Everything of one map on the graphics card. Each open map has its own, so that switching between
/// them does not upload them again.
#[derive(Default)]
pub struct Buffers {
    images: HashMap<Id, Texture>,
    tiles: HashMap<Id, TileBuffer>,
    quads: HashMap<Id, QuadBuffer>,
    /// The slot of `Renderer::slots` for each used envelope
    slot_keys: HashMap<SlotKey, u32>,
    /// Numbers below the highest one in `slot_keys` that are not used anymore
    free_slots: Vec<u32>,
    /// Whether some images or layers may still be missing
    incomplete: bool,
    /// The map is shown now, so its layers must not appear one after the other.
    is_urgent: bool,
    preparing: Preparing,
}

/// Images that other threads get ready for the graphics card
struct Preparing {
    /// What was given to them and has not been uploaded yet
    images: HashMap<Id, Arc<Vec<u8>>>,
    sender: Sender<(Id, PreparedImage)>,
    receiver: Receiver<(Id, PreparedImage)>,
}

impl Default for Preparing {
    fn default() -> Self {
        let (sender, receiver) = channel();
        Self {
            images: HashMap::new(),
            sender,
            receiver,
        }
    }
}

impl Buffers {
    /// Nothing of a map, so that everything is uploaded once it is shown again
    pub fn released() -> Self {
        Self {
            incomplete: true,
            is_urgent: true,
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.images.is_empty() && self.tiles.is_empty() && self.quads.is_empty()
    }

    /// Removes the brushes, which are uploaded again when they are needed.
    pub fn forget_tools(&mut self) {
        self.tiles
            .retain(|id, _| *id != BRUSH && id.0 <= MORE_BRUSHES);
    }
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    checker_pipeline: wgpu::RenderPipeline,
    tile_pipeline: wgpu::RenderPipeline,
    quad_pipeline: wgpu::RenderPipeline,
    handle_pipeline: wgpu::RenderPipeline,
    frame_layout: wgpu::BindGroupLayout,
    cells_layout: wgpu::BindGroupLayout,
    tileset_layout: wgpu::BindGroupLayout,
    image_layout: wgpu::BindGroupLayout,
    samplers: [wgpu::Sampler; 2],
    frame_bind: Option<wgpu::BindGroup>,
    blank: Texture,
    builtin: HashMap<Builtin, Texture>,
    /// For switches and for all others
    play_entities: Option<[wgpu::BindGroup; 2]>,
    /// While testing: numbers in the middle, at the top and at the bottom of tiles
    play_numbers: Option<[wgpu::BindGroup; 3]>,
    /// Whether the map is drawn as in the game
    is_game: bool,
    start: Instant,
    /// The map that is shown
    pub map: Buffers,
    /// Envelope values the quads refer to. The first two are "no movement" and "no tint".
    slots: Vec<[f32; 4]>,
    uniforms: Vec<DrawUniform>,
    calls: Vec<DrawCall>,
}

/// What is visible and how, for drawing a map.
pub struct Scene<'a> {
    pub map: &'a Map,
    /// World rectangle that the window shows for a group
    pub view: &'a dyn Fn(&GroupProps) -> [f32; 4],
    pub visible: &'a dyn Fn(Id) -> bool,
    pub show_detail: bool,
    /// Whether to show what was uploaded as `INGAME`
    pub show_ingame: bool,
    pub millis: f64,
    /// Whether envelopes stay at their end instead of starting again
    pub holds_envelopes: bool,
    /// Whether seamless loops start again anyway
    pub keeps_loops: bool,
    pub window: [f32; 2],
    /// Whether some of the quads act like tiles, which also belong to the entities then
    pub moving_tiles: bool,
}

impl Scene<'_> {
    /// The part of the world that the window shows for a group, and the pixels it is clipped to
    fn place(&self, group: &Group) -> ([f32; 4], Option<[f32; 4]>) {
        let clip = group.props.clipping.then(|| {
            let game = self.map.game_group();
            let game_view = game.map_or([0.0, 0.0, 1.0, 1.0], |g| (self.view)(&g.props));
            let [x, y, w, h] = group.props.clip.map(|v| v as f32);
            let scale = [0, 1].map(|i| self.window[i] / game_view[i + 2]);
            [
                (x - game_view[0]) * scale[0],
                (y - game_view[1]) * scale[1],
                w * scale[0],
                h * scale[1],
            ]
        });
        ((self.view)(&group.props), clip)
    }

    fn shows_detail(&self, layer: &Layer) -> bool {
        self.show_detail || layer.props.flags & 1 == 0
    }
}

pub fn is_physics(layer: &Layer) -> bool {
    layer.tiles().is_some_and(|t| t.kind.is_physics())
}

/// Which of the 8x8 parts of a block have tiles
fn filled_parts(cells: &[Cell]) -> u64 {
    let mut filled = 0;
    for (i, cell) in cells.iter().enumerate() {
        if *cell != Cell::default() {
            let [x, y] = [i as u32 % BLOCK, i as u32 / BLOCK].map(|v| v / PART);
            filled |= 1 << (y * (BLOCK / PART) + x);
        }
    }
    filled
}

/// Where the tiles of a layer are
struct Filled<'a> {
    size: [u32; 2],
    /// See `TileBuffer`
    places: &'a [u32],
    parts: &'a [u64],
}

impl Filled<'_> {
    /// The smallest area, from the first tile to the one after the last, that has all tiles in the
    /// view. Its left and right side and its top and bottom are given in tiles of the layer.
    fn visible_part(&self, view: [[f32; 2]; 2]) -> Option<[[u32; 2]; 2]> {
        const SIDE: u32 = BLOCK / PART;
        let columns = self.size[0].div_ceil(BLOCK);
        let range = |i: usize| {
            let [start, end] = view[i].map(|v| v.max(0.0) / PART as f32);
            start as u32..(end.ceil() as u32).min(self.size[i].div_ceil(PART))
        };
        let (xs, ys) = (range(0), range(1));
        let mut area: Option<[[u32; 2]; 2]> = None;
        if xs.len() * ys.len() > MANY_PARTS {
            area = Some([[xs.start, ys.start], [xs.end, ys.end]]);
        } else {
            for [x, y] in ys.flat_map(|y| xs.clone().map(move |x| [x, y])) {
                let place = self.places[(y / SIDE * columns + x / SIDE) as usize];
                let Some(used) = place.checked_sub(1) else {
                    continue;
                };
                let bit = y % SIDE * SIDE + x % SIDE;
                if self.parts[used as usize] >> bit & 1 == 0 {
                    continue;
                }
                let [min, max] = area.unwrap_or([[x, y], [x + 1, y + 1]]);
                area = Some([
                    [min[0].min(x), min[1].min(y)],
                    [max[0].max(x + 1), max[1].max(y + 1)],
                ]);
            }
        }
        let [min, max] = area?;
        let max = [0, 1].map(|i| (max[i] * PART).min(self.size[i]));
        Some([min.map(|v| v * PART), max])
    }

    /// The same for the game, where a layer goes on with the tiles at its edges: the areas that
    /// have tiles, inside of the layer and on each side of it.
    fn extended_parts(&self, view: [[f32; 2]; 2]) -> Vec<[[i32; 2]; 2]> {
        // The areas along one axis, and the tiles that are shown there
        let ranges = |i: usize| {
            let size = self.size[i] as i32;
            let start = (view[i][0].floor() as i32).max(-OUTSIDE);
            let end = (view[i][1].ceil() as i32).min(size + OUTSIDE);
            let all = [
                (start..end.min(0), Some(0)),
                (start.max(0)..end.min(size), None),
                (start.max(size)..end, Some(size - 1)),
            ];
            all.into_iter().filter(|(range, _)| !range.is_empty())
        };
        let mut parts = vec![];
        for ((xs, column), (ys, row)) in
            ranges(1).flat_map(|y| ranges(0).map(move |x| (x, y.clone())))
        {
            let axes = [(&xs, column), (&ys, row)];
            let source = axes.map(|(range, edge)| {
                let range = edge.map_or(range.clone(), |edge| edge..edge + 1);
                [range.start as f32, range.end as f32]
            });
            let Some([min, max]) = self.visible_part(source) else {
                continue;
            };
            let part = [0, 1].map(|i| match axes[i] {
                (range, Some(_)) => [range.start, range.end],
                _ => [min[i] as i32, max[i] as i32],
            });
            parts.push([0, 1].map(|side| part.map(|range| range[side])));
        }
        parts
    }
}

/// What is so far away from the map that everything dies
fn deadly_parts(view: [[f32; 2]; 2], size: [i32; 2]) -> Vec<[[i32; 2]; 2]> {
    let shown = [0, 1].map(|i| {
        let limits = |v: f32| (v as i32).clamp(-OUTSIDE, size[i] + OUTSIDE);
        [limits(view[i][0].floor()), limits(view[i][1].ceil())]
    });
    let [xs, ys] = shown;
    let [left, top] = [-DEATH; 2];
    let [right, bottom] = size.map(|v| v + DEATH);
    let middle = [xs[0].max(left), xs[1].min(right)];
    let parts = [
        [[xs[0], xs[1].min(left)], ys],
        [middle, [ys[0], ys[1].min(top)]],
        [[xs[0].max(right), xs[1]], ys],
        [middle, [ys[0].max(bottom), ys[1]]],
    ];
    let parts = parts.into_iter().filter(|p| p.iter().all(|r| r[0] < r[1]));
    parts.map(|[x, y]| [[x[0], y[0]], [x[1], y[1]]]).collect()
}

/// What is drawn of a tile, see `Draw::part` in shader.wgsl
const WHOLE: u32 = 0;
const ARROW: u32 = 1;
const SPEEDUP: u32 = 2;
/// The number at the top or in the middle
const TOP: u32 = 3;
const BOTTOM: u32 = 4;

/// The index, the flags, and both numbers. Speedups have their angle instead of the flags, and
/// whether it is at least 180 degrees in the highest bit of the index.
fn cell_bytes(kind: TilesKind, cell: Cell) -> [u8; 4] {
    if kind != TilesKind::Speedup {
        // Tele and tune tiles have no flags, their field is always 0.
        let [top, bottom] = used_numbers(kind, cell);
        return [cell.index, cell.flags, top, bottom];
    }
    if !speedup_works(cell) {
        return [0; 4];
    }
    let [top, bottom] = used_numbers(kind, cell);
    let angle = (cell.angle as i32).rem_euclid(360);
    let index = cell.index | ((angle >= 180) as u8 * 128);
    [index, (angle % 180) as u8, top, bottom]
}

fn normalized(color: [i32; 4]) -> [f32; 4] {
    color.map(|c| c as f32 / 255.0)
}

fn envelope(
    envelope: Option<&Envelope>,
    offset: i32,
    scene: &Scene,
    default: [f32; 4],
) -> [f32; 4] {
    let Some(envelope) = envelope else {
        return default;
    };
    let millis = scene.millis + offset as f64;
    let goes_on = || scene.keeps_loops && crate::motion::is_loop(envelope);
    let values = match scene.holds_envelopes && !goes_on() {
        true => crate::envelopes::held(envelope, millis),
        false => envelope.eval(millis),
    };
    let Some(values) = values else {
        return default;
    };
    std::array::from_fn(|c| {
        if (c as i32) < envelope.channels {
            values[c]
        } else {
            default[c]
        }
    })
}

impl Renderer {
    pub fn new(state: &RenderState) -> Self {
        let device = state.device.clone();
        let shader = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));
        let texture_entry = |sample_type, view_dimension| wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let buffer_entry = |binding, visibility, ty, dynamic| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: dynamic,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = |entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries,
            })
        };
        let frame_layout = layout(&[
            buffer_entry(
                0,
                wgpu::ShaderStages::VERTEX_FRAGMENT,
                wgpu::BufferBindingType::Uniform,
                true,
            ),
            sampler_entry(1),
            sampler_entry(2),
            buffer_entry(
                3,
                wgpu::ShaderStages::VERTEX,
                wgpu::BufferBindingType::Storage { read_only: true },
                false,
            ),
        ]);
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let uint = wgpu::TextureSampleType::Uint;
        let cells_layout = layout(&[
            texture_entry(uint, wgpu::TextureViewDimension::D2),
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                ..texture_entry(uint, wgpu::TextureViewDimension::D2Array)
            },
        ]);
        let tileset_layout = layout(&[texture_entry(float, wgpu::TextureViewDimension::D2Array)]);
        let image_layout = layout(&[texture_entry(float, wgpu::TextureViewDimension::D2)]);

        let pipeline = |name: &str, layouts: &[&wgpu::BindGroupLayout], topology, buffers: &[_]| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: layouts,
                push_constant_ranges: &[],
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(&format!("vs_{name}")),
                    compilation_options: Default::default(),
                    buffers,
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(&format!("fs_{name}")),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: state.target_format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x2, 3 => Float32x4, 4 => Float32x4,
            5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4, 9 => Uint32x2
        ];
        let instances = wgpu::VertexBufferLayout {
            array_stride: size_of::<QuadInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &attributes,
        };
        let checker_pipeline = pipeline(
            "checker",
            &[&frame_layout],
            wgpu::PrimitiveTopology::TriangleStrip,
            &[],
        );
        let tile_pipeline = pipeline(
            "tiles",
            &[&frame_layout, &cells_layout, &tileset_layout],
            wgpu::PrimitiveTopology::TriangleStrip,
            &[],
        );
        let quad_pipeline = pipeline(
            "quads",
            &[&frame_layout, &image_layout],
            wgpu::PrimitiveTopology::TriangleList,
            std::slice::from_ref(&instances),
        );
        let handle_pipeline = pipeline(
            "handles",
            &[&frame_layout],
            wgpu::PrimitiveTopology::TriangleList,
            &[instances],
        );
        let samplers = [wgpu::AddressMode::ClampToEdge, wgpu::AddressMode::Repeat].map(|mode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: mode,
                address_mode_v: mode,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            })
        });
        let upload = |w, h, pixels: &[u8]| {
            create_texture(
                &device,
                &state.queue,
                [&tileset_layout, &image_layout],
                &prepare_image(w, h, pixels),
            )
        };
        let builtin = [
            (Builtin::Entities, "entities/DDNet"),
            (Builtin::Front, "front"),
            (Builtin::Tele, "tele"),
            (Builtin::Speedup, "speedup"),
            (Builtin::Switch, "switch"),
            (Builtin::Tune, "tune"),
            (Builtin::Arrows, "speed_arrow_array"),
            (Builtin::Ingame, "game"),
        ];
        let builtin = builtin.map(|(key, name)| {
            let image = crate::assets::editor_image(name);
            (key, upload(image.width, image.height, &image.data))
        });
        Self {
            blank: upload(16, 16, &[255; 16 * 16 * 4]),
            builtin: builtin.into(),
            play_entities: None,
            play_numbers: None,
            is_game: false,
            start: Instant::now(),
            queue: state.queue.clone(),
            checker_pipeline,
            tile_pipeline,
            quad_pipeline,
            handle_pipeline,
            frame_layout,
            cells_layout,
            tileset_layout,
            image_layout,
            samplers,
            frame_bind: None,
            map: Buffers::default(),
            slots: vec![],
            uniforms: vec![],
            calls: vec![],
            device,
        }
    }

    /// Changes the tiles of the game layer.
    pub fn set_entities(&mut self, image: &crate::assets::Pixels) {
        let texture = create_texture(
            &self.device,
            &self.queue,
            [&self.tileset_layout, &self.image_layout],
            &prepare_image(image.width, image.height, &image.data),
        );
        self.builtin.insert(Builtin::Entities, texture);
    }

    /// Changes the tiles of the physics layers while testing: first of the switches, then of all
    /// others. The numbers are for the middle, the top and the bottom.
    pub fn set_play_entities(
        &mut self,
        [switches, others]: &[Mipmapped; 2],
        numbers: Option<&[Mipmapped; 3]>,
    ) {
        let array = || wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        };
        let bind = |tileset| {
            let texture = upload(&self.device, &self.queue, tileset);
            bind_texture(&self.device, &self.tileset_layout, &texture, array())
        };
        self.play_entities = Some([bind(switches), bind(others)]);
        self.play_numbers = numbers.map(|n| [bind(&n[0]), bind(&n[1]), bind(&n[2])]);
    }

    /// Uploads what has changed since the last call.
    pub fn update(&mut self, map: &Map, changes: &[Change]) {
        if changes.contains(&Change::Map) {
            self.remove_old(map);
            self.map.incomplete = true;
        }
        for change in changes {
            let (layer, area) = match change {
                Change::Cells { layer, min, max } => (*layer, Some((*min, *max))),
                Change::Layer(layer) => (*layer, None),
                Change::Map => continue,
            };
            match (map.layer(layer).map(|l| &l.content), area) {
                (Some(LayerContent::Tiles(tiles)), Some((min, max))) => {
                    self.update_cells(layer, tiles, min, max);
                }
                (Some(LayerContent::Tiles(tiles)), None) => self.upload_tiles(layer, tiles),
                (Some(LayerContent::Quads(quads)), _) => {
                    self.upload_quads(layer, quads);
                    self.remove_quads(visible_copy(layer));
                }
                _ => {}
            }
        }
        if self.map.incomplete {
            let start = Instant::now();
            let limit = match std::mem::take(&mut self.map.is_urgent) {
                true => RETURN_TIME,
                false => LOADING_TIME,
            };
            self.map.incomplete = !self.add_new(map, || start.elapsed() < limit);
        }
    }

    /// Whether some images or layers are not shown yet
    pub fn is_loading(&self) -> bool {
        self.map.incomplete
    }

    /// Frees images and layers that are gone.
    fn remove_old(&mut self, map: &Map) {
        self.map
            .images
            .retain(|id, _| map.images.iter().any(|i| i.id == *id));
        self.map
            .tiles
            .retain(|id, _| *id == BRUSH || id.0 > MORE_BRUSHES || map.layer(*id).is_some());
        self.map
            .quads
            .retain(|id, _| *id == BRUSH || id.0 >= QUAD_IMAGE.0 || map.layer(*id).is_some());
    }

    /// Uploads new images and layers for as long as there is time. Returns whether nothing is
    /// missing anymore.
    fn add_new(&mut self, map: &Map, has_time: impl Fn() -> bool) -> bool {
        self.prepare_images(map);
        while let Ok((id, prepared)) = self.map.preparing.receiver.try_recv() {
            let source = self.map.preparing.images.remove(&id);
            // It could have been removed or replaced in the meantime.
            let image = map.images.iter().find(|i| i.id == id);
            let current = image.and_then(|i| i.pixels.as_ref());
            if source
                .as_ref()
                .zip(current)
                .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
            {
                let layouts = [&self.tileset_layout, &self.image_layout];
                let mut texture = create_texture(&self.device, &self.queue, layouts, &prepared);
                texture.source = source;
                self.map.images.insert(id, texture);
            }
            if !has_time() {
                return false;
            }
        }
        for layer in map.layers() {
            if self.map.tiles.contains_key(&layer.id) || self.map.quads.contains_key(&layer.id) {
                continue;
            }
            match &layer.content {
                LayerContent::Tiles(tiles) => self.upload_tiles(layer.id, tiles),
                LayerContent::Quads(quads) => self.upload_quads(layer.id, quads),
                LayerContent::Sounds { .. } => continue,
            }
            if !has_time() {
                return false;
            }
        }
        self.prepare_images(map);
        self.map.preparing.images.is_empty()
    }

    /// Gives new images to other threads, but only a few at a time, as the prepared copies need
    /// much memory.
    fn prepare_images(&mut self, map: &Map) {
        let limit = self.device.limits().max_texture_dimension_2d;
        let preparing = &mut self.map.preparing;
        for image in &map.images {
            // Some threads stay free for everything else.
            if preparing.images.len() >= rayon::current_num_threads().div_ceil(2) {
                return;
            }
            let Some(pixels) = &image.pixels else {
                continue;
            };
            let fits = (1..=limit).contains(&image.width) && (1..=limit).contains(&image.height);
            let known = self.map.images.get(&image.id);
            let known = known.and_then(|t| t.source.as_ref());
            if !fits
                || known.is_some_and(|known| Arc::ptr_eq(known, pixels))
                || preparing.images.contains_key(&image.id)
            {
                continue;
            }
            preparing.images.insert(image.id, pixels.clone());
            let (sender, pixels) = (preparing.sender.clone(), pixels.clone());
            let (id, width, height) = (image.id, image.width, image.height);
            rayon::spawn(move || {
                let _ = sender.send((id, prepare_image(width, height, &pixels)));
            });
        }
    }

    pub fn remove_tiles(&mut self, id: Id) {
        self.map.tiles.remove(&id);
    }

    pub fn upload_tiles(&mut self, id: Id, tiles: &Tiles) {
        self.upload_blocks(id, tiles, false);
    }

    /// Uploads a complete tile layer, reusing its textures if they fit. `spare` leaves some space
    /// for more blocks.
    fn upload_blocks(&mut self, id: Id, tiles: &Tiles, spare: bool) {
        let size = [tiles.width, tiles.height];
        let [columns, rows] = tiles.block_counts();
        let all = (0..rows).flat_map(|y| (0..columns).map(move |x| [x, y]));
        let mut places = vec![0; (columns * rows) as usize];
        let mut used = vec![];
        for (block, place) in all.zip(&mut places) {
            if !tiles.is_block_empty(block) {
                used.push(block);
                *place = used.len() as u32;
            }
        }
        let count = used.len() as u32;
        let old = self.map.tiles.remove(&id).filter(|b| {
            let fits = count <= b.capacity && b.capacity <= 4 * count.max(PAGE_BLOCKS);
            b.size == size && fits && !spare
        });
        let mut buffer = old.unwrap_or_else(|| {
            let more = if spare { count / 4 + PAGE } else { 0 };
            self.create_tile_buffer(size, [columns, rows], (count + more).max(1))
        });
        buffer.places = places;
        buffer.used = count;
        buffer.filled = vec![0; count as usize];
        let whole = wgpu::Extent3d {
            width: columns,
            height: rows,
            depth_or_array_layers: 1,
        };
        let table = bytemuck::cast_slice(&buffer.places);
        write_texture(&self.queue, &buffer.table, [0; 3], table, whole);
        if count > 0 {
            let whole = cells_size(count);
            let row = (whole.width * 4) as usize;
            let row_of_blocks = row * BLOCK as usize;
            let mut data = vec![0; row * (whole.height * whole.depth_or_array_layers) as usize];
            data.par_chunks_exact_mut(row_of_blocks)
                .zip(used.par_chunks(PAGE as usize))
                .zip(buffer.filled.par_chunks_mut(PAGE as usize))
                .for_each(|((out, blocks), filled)| {
                    for (i, block) in blocks.iter().enumerate() {
                        let cells = tiles.read_block(*block);
                        filled[i] = filled_parts(&cells);
                        let rows = cells.chunks_exact(BLOCK as usize);
                        for (y, cells) in rows.enumerate() {
                            let start = y * row + i * BLOCK as usize * 4;
                            let out = &mut out[start..start + BLOCK as usize * 4];
                            for (out, cell) in out.chunks_exact_mut(4).zip(cells) {
                                out.copy_from_slice(&cell_bytes(tiles.kind, *cell));
                            }
                        }
                    }
                });
            write_texture(&self.queue, &buffer.cells, [0; 3], &data, whole);
        }
        self.map.tiles.insert(id, buffer);
    }

    fn create_tile_buffer(&self, size: [u32; 2], blocks: [u32; 2], capacity: u32) -> TileBuffer {
        let texture = |size, format| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("cells"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let table_size = wgpu::Extent3d {
            width: blocks[0],
            height: blocks[1],
            depth_or_array_layers: 1,
        };
        let table = texture(table_size, wgpu::TextureFormat::R32Uint);
        let cells = texture(cells_size(capacity), wgpu::TextureFormat::Rgba8Uint);
        let views = [
            table.create_view(&Default::default()),
            cells.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            }),
        ];
        let entry = |binding: usize| wgpu::BindGroupEntry {
            binding: binding as u32,
            resource: wgpu::BindingResource::TextureView(&views[binding]),
        };
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.cells_layout,
            entries: &[entry(0), entry(1)],
        });
        TileBuffer {
            size,
            places: vec![],
            table,
            cells,
            bind,
            used: 0,
            capacity,
            filled: vec![],
        }
    }

    /// Uploads the blocks that have the tiles from `min` to `max`.
    fn update_cells(&mut self, id: Id, tiles: &Tiles, min: [u16; 2], max: [u16; 2]) {
        let size = [tiles.width, tiles.height];
        let Some(buffer) = self.map.tiles.get_mut(&id).filter(|b| b.size == size) else {
            return;
        };
        let columns = tiles.block_counts()[0];
        let range = |i: usize| {
            let end = (max[i] as u32 + 1).min(size[i]).div_ceil(BLOCK);
            min[i] as u32 / BLOCK..end
        };
        if range(0).len() as u32 * range(1).len() as u32 > MANY_BLOCKS {
            return self.upload_tiles(id, tiles);
        }
        let single = |size| wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        };
        for block in range(1).flat_map(|y| range(0).map(move |x| [x, y])) {
            let place = &mut buffer.places[(block[1] * columns + block[0]) as usize];
            if *place == 0 {
                if tiles.is_block_empty(block) {
                    continue;
                }
                if buffer.used == buffer.capacity {
                    return self.upload_blocks(id, tiles, true);
                }
                buffer.used += 1;
                buffer.filled.push(0);
                *place = buffer.used;
                let at = [block[0], block[1], 0];
                let place = place.to_ne_bytes();
                write_texture(&self.queue, &buffer.table, at, &place, single(1));
            }
            let cells = tiles.read_block(block);
            let data: Vec<_> = cells.iter().map(|c| cell_bytes(tiles.kind, *c)).collect();
            let n = *place - 1;
            buffer.filled[n as usize] = filled_parts(&cells);
            let at = [n % PAGE * BLOCK, n / PAGE % PAGE * BLOCK, n / PAGE_BLOCKS];
            let data = data.as_flattened();
            write_texture(&self.queue, &buffer.cells, at, data, single(BLOCK));
        }
    }

    fn slot(&mut self, color: bool, envelope: Option<Id>, offset: i32) -> u32 {
        let Some(envelope) = envelope else {
            return color as u32;
        };
        let key = (color, envelope, offset);
        if let Some(slot) = self.map.slot_keys.get(&key) {
            return *slot;
        }
        let next = (self.map.slot_keys.len() + self.map.free_slots.len()) as u32 + 2;
        let slot = self.map.free_slots.pop().unwrap_or(next);
        self.map.slot_keys.insert(key, slot);
        slot
    }

    /// Editing a time offset would use up more and more slots without this.
    fn free_slots(&mut self, old: HashSet<SlotKey>) {
        for key in old {
            if !self.map.quads.values().any(|b| b.slots.contains(&key)) {
                self.map.free_slots.extend(self.map.slot_keys.remove(&key));
            }
        }
    }

    pub fn upload_quads(&mut self, id: Id, quads: &[Quad]) {
        let instances: Vec<QuadInstance> = quads
            .iter()
            .map(|q| QuadInstance {
                points: q.points.map(|p| p.map(|v| v as f32 / 1024.0)),
                texcoords: q.texcoords.map(|p| p.map(|v| v as f32 / 1024.0)),
                colors: q.colors.map(normalized),
                slots: [
                    self.slot(false, q.pos_env, q.pos_env_offset),
                    self.slot(true, q.color_env, q.color_env_offset),
                ],
            })
            .collect();
        let buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("quads"),
                contents: bytemuck::cast_slice(&instances),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let slots = quads.iter().flat_map(|q| {
            [
                (false, q.pos_env, q.pos_env_offset),
                (true, q.color_env, q.color_env_offset),
            ]
        });
        let new = QuadBuffer {
            count: quads.len() as u32,
            buffer,
            slots: slots
                .filter_map(|(color, envelope, offset)| Some((color, envelope?, offset)))
                .collect(),
        };
        if let Some(old) = self.map.quads.insert(id, new) {
            self.free_slots(old.slots);
        }
    }

    fn remove_quads(&mut self, id: Id) {
        if let Some(old) = self.map.quads.remove(&id) {
            self.free_slots(old.slots);
        }
    }

    /// Uploads the quads of several layers, except for those that are already there.
    pub fn upload_parts(
        &mut self,
        id: fn(usize) -> Id,
        uploaded: &mut Vec<Vec<Quad>>,
        parts: &[Vec<Quad>],
    ) {
        for i in 0..uploaded.len().max(parts.len()) {
            let new = parts.get(i).map_or(&[][..], |p| p);
            if uploaded.get(i).map_or(&[][..], |p| p) != new {
                self.upload_quads(id(i), new);
            }
        }
        if uploaded != parts {
            *uploaded = parts.to_vec();
        }
    }

    pub fn begin_frame(&mut self) {
        self.uniforms.clear();
        self.calls.clear();
    }

    /// Queues the squares behind the map. They cover the window, whose size is given in points.
    pub fn draw_checker(&mut self, window: [f32; 2], colors: [Color32; 2]) -> Range<usize> {
        let start = self.calls.len();
        let [color, second_color] = colors.map(|c| c.to_array().map(|v| v as f32 / 255.0));
        let uniform = DrawUniform {
            size: window,
            color,
            second_color,
            ..Zeroable::zeroed()
        };
        self.push(Item::Checker, uniform, None);
        start..self.calls.len()
    }

    /// Queues all layers of a map. The physics layers come last, as in DDNet's editor. The players
    /// are between the two parts, at the place of the game layer.
    pub fn draw_map(&mut self, scene: &Scene) -> [Range<usize>; 2] {
        let start = self.calls.len();
        let mut middle = None;
        self.set_envelopes(scene);
        for physics in [false, true] {
            for group in &scene.map.groups {
                if !(scene.visible)(group.id) {
                    if !physics && scene.map.game_group().is_some_and(|g| g.id == group.id) {
                        middle.get_or_insert(self.calls.len());
                    }
                    continue;
                }
                let (view, clip) = scene.place(group);
                let clip = clip.filter(|_| !physics);
                let is_game = scene.map.game_group().is_some_and(|g| g.id == group.id);
                if scene.show_ingame && is_game && !physics {
                    self.draw_ingame(view, clip);
                }
                for layer in &group.layers {
                    if layer.tiles().is_some_and(|t| t.kind == TilesKind::Game) {
                        middle.get_or_insert(self.calls.len());
                    }
                    if !(scene.visible)(layer.id) {
                        continue;
                    }
                    if is_physics(layer) == physics && scene.shows_detail(layer) {
                        self.draw_layer(scene, layer, view, clip, 1.0);
                    }
                }
            }
        }
        let middle = middle.unwrap_or(self.calls.len());
        [start..middle, middle..self.calls.len()]
    }

    /// Queues the map in the order of the game: what is behind the players, and what is in front of
    /// them, which starts with the game layer. The opacity is that of the design and of the physics
    /// layers.
    pub fn draw_game(&mut self, scene: &Scene, opacity: [f32; 2]) -> [Range<usize>; 2] {
        let start = self.calls.len();
        let shows_moving = scene.moving_tiles && opacity[1] > 0.0;
        if shows_moving {
            self.show_invisible(scene.map);
        }
        self.set_envelopes(scene);
        self.is_game = true;
        let mut middle = start;
        for group in &scene.map.groups {
            let (view, clip) = scene.place(group);
            for layer in &group.layers {
                if layer.tiles().is_some_and(|t| t.kind == TilesKind::Game) {
                    if shows_moving {
                        self.draw_moving_tiles(scene, false, opacity[1]);
                    }
                    middle = self.calls.len();
                }
                let opacity = opacity[is_physics(layer) as usize];
                let visible = (scene.visible)(group.id) && (scene.visible)(layer.id);
                if visible && opacity > 0.0 && scene.shows_detail(layer) {
                    self.draw_layer(scene, layer, view, clip, opacity);
                    // DDNet does this before, so that a wall at the edge hides it.
                    if let Some(tiles) = layer.tiles().filter(|t| t.kind == TilesKind::Game) {
                        self.draw_death([tiles.width, tiles.height], view, clip, opacity);
                    }
                }
            }
        }
        if shows_moving {
            self.draw_moving_tiles(scene, true, opacity[1]);
        }
        self.is_game = false;
        [start..middle, middle..self.calls.len()]
    }

    /// Makes copies of the moving tiles that nobody would see, with the color of their entity.
    fn show_invisible(&mut self, map: &Map) {
        let is_invisible = |quad: &Quad| quad.colors.iter().all(|c| c[3] <= 0);
        for group in &map.groups {
            for layer in &group.layers {
                let (Some(zone), LayerContent::Quads(quads)) =
                    (QuadZone::of_layer(group, layer), &layer.content)
                else {
                    continue;
                };
                let copy = visible_copy(layer.id);
                if self.map.quads.contains_key(&copy) || !quads.iter().any(is_invisible) {
                    continue;
                }
                let mut quads = quads.clone();
                for quad in quads.iter_mut().filter(|q| is_invisible(q)) {
                    quad.colors = [zone_color(zone); 4];
                }
                self.upload_quads(copy, &quads);
            }
        }
    }

    /// Those that are solid are in front of the tiles, as in Entity Client.
    fn draw_moving_tiles(&mut self, scene: &Scene, solid: bool, opacity: f32) {
        for group in &scene.map.groups {
            let (view, clip) = scene.place(group);
            for layer in &group.layers {
                let zone = QuadZone::of_layer(group, layer);
                if zone.is_none_or(|z| z.is_solid() != solid) {
                    continue;
                }
                let image = layer.props.image.and_then(|id| self.map.images.get(&id));
                let texture = image.unwrap_or(&self.blank).image.clone();
                let copy = visible_copy(layer.id);
                let id = match self.map.quads.contains_key(&copy) {
                    true => copy,
                    false => layer.id,
                };
                self.push_quads(id, texture, view, clip, opacity);
            }
        }
    }

    fn set_envelopes(&mut self, scene: &Scene) {
        self.slots = vec![[0.0; 4]; self.map.slot_keys.len() + self.map.free_slots.len() + 2];
        self.slots[1] = [1.0; 4];
        let envelopes: HashMap<Id, &Envelope> =
            scene.map.envelopes.iter().map(|e| (e.id, e)).collect();
        for ((color, id, offset), slot) in &self.map.slot_keys {
            let default = if *color { [1.0; 4] } else { [0.0; 4] };
            let mut values = envelope(envelopes.get(id).copied(), *offset, scene, default);
            if !color {
                values[2] = values[2].to_radians();
            }
            self.slots[*slot as usize] = values;
        }
    }

    /// Weapons, shields and so on
    fn draw_ingame(&mut self, view: [f32; 4], clip: Option<[f32; 4]>) {
        let pictures = self.builtin[&Builtin::Ingame].image.clone();
        let textures = [self.blank.image.clone(), pictures];
        // Lasers first, as they are behind the weapons.
        for (id, texture) in INGAME.into_iter().rev().zip(textures) {
            self.push_quads(id, texture, view, clip, 1.0);
        }
    }

    fn draw_layer(
        &mut self,
        scene: &Scene,
        layer: &Layer,
        view: [f32; 4],
        clip: Option<[f32; 4]>,
        opacity: f32,
    ) {
        let map = scene.map;
        let p = &layer.props;
        if self.map.incomplete {
            // Without its image, a layer would be white until that is ready.
            let missing = p.image.filter(|id| !self.map.images.contains_key(id));
            let mut images = map.images.iter();
            if images.any(|i| Some(i.id) == missing && i.pixels.is_some()) {
                return;
            }
        }
        match &layer.content {
            LayerContent::Tiles(tiles) => {
                let color_env = p.color_env.and_then(|id| map.envelope(id));
                let tint = envelope(color_env, p.color_env_offset, scene, [1.0; 4]);
                let color = normalized(p.color);
                let mut color: [f32; 4] = std::array::from_fn(|i| color[i] * tint[i]);
                color[3] *= opacity;
                self.draw_tiles(layer.id, tiles.kind, p.image, color, view, [0.0; 2], clip);
            }
            LayerContent::Quads(_) => {
                let texture = p.image.and_then(|id| self.map.images.get(&id));
                let texture = texture.unwrap_or(&self.blank).image.clone();
                self.push_quads(layer.id, texture, view, clip, opacity);
            }
            LayerContent::Sounds { .. } => {}
        }
    }

    /// Queues an uploaded quads layer.
    pub fn draw_quads(
        &mut self,
        id: Id,
        image: Option<Id>,
        view: [f32; 4],
        clip: Option<[f32; 4]>,
    ) -> Range<usize> {
        let start = self.calls.len();
        let texture = image
            .and_then(|id| self.map.images.get(&id))
            .unwrap_or(&self.blank);
        self.push_quads(id, texture.image.clone(), view, clip, 1.0);
        start..self.calls.len()
    }

    fn push_quads(
        &mut self,
        id: Id,
        texture: wgpu::BindGroup,
        view: [f32; 4],
        clip: Option<[f32; 4]>,
        opacity: f32,
    ) {
        if let Some(quads) = self.map.quads.get(&id).filter(|q| q.count > 0) {
            let item = Item::Quads {
                texture,
                buffer: quads.buffer.clone(),
                count: quads.count,
            };
            let uniform = DrawUniform {
                view,
                color: [1.0, 1.0, 1.0, opacity],
                ..Zeroable::zeroed()
            };
            self.push(item, uniform, clip);
        }
    }

    /// Queues the points of a quads layer as squares. Their size and that of the window are given
    /// in pixels.
    pub fn draw_quad_handles(
        &mut self,
        id: Id,
        view: [f32; 4],
        window: [f32; 2],
        size: f32,
    ) -> Range<usize> {
        let start = self.calls.len();
        if let Some(quads) = self.map.quads.get(&id).filter(|q| q.count > 0) {
            let item = Item::Handles {
                buffer: quads.buffer.clone(),
                count: quads.count,
            };
            let uniform = DrawUniform {
                view,
                origin: window,
                size: [size; 2],
                ..Zeroable::zeroed()
            };
            self.push(item, uniform, None);
        }
        start..self.calls.len()
    }

    /// Queues an uploaded tile layer, moved by `position` (in tiles).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_tiles(
        &mut self,
        id: Id,
        kind: TilesKind,
        image: Option<Id>,
        color: [f32; 4],
        view: [f32; 4],
        position: [f32; 2],
        clip: Option<[f32; 4]>,
    ) -> Range<usize> {
        let start = self.calls.len();
        let builtin = |b| &self.builtin[&b];
        let texture = match kind {
            TilesKind::Tiles => image
                .and_then(|id| self.map.images.get(&id))
                .unwrap_or(&self.blank),
            TilesKind::Game => builtin(Builtin::Entities),
            TilesKind::Front => builtin(Builtin::Front),
            TilesKind::Tele => builtin(Builtin::Tele),
            TilesKind::Speedup => builtin(Builtin::Speedup),
            TilesKind::Switch => builtin(Builtin::Switch),
            TilesKind::Tune => builtin(Builtin::Tune),
        };
        let entities = self.play_entities.as_ref().filter(|_| self.is_game);
        let mut passes = match (kind, entities) {
            (TilesKind::Tiles, _) | (_, None) if kind != TilesKind::Speedup => {
                vec![(texture.tileset.clone(), WHOLE)]
            }
            (_, None) => vec![(texture.tileset.clone(), SPEEDUP)],
            // The game only shows the arrows.
            (TilesKind::Speedup, _) => vec![],
            (TilesKind::Switch, Some([switches, _])) => vec![(switches.clone(), WHOLE)],
            (_, Some([_, others])) => vec![(others.clone(), WHOLE)],
        };
        if kind == TilesKind::Speedup {
            passes.push((builtin(Builtin::Arrows).tileset.clone(), ARROW));
        }
        if let Some([middle, top, bottom]) = self.play_numbers.as_ref().filter(|_| self.is_game) {
            match kind {
                TilesKind::Tele => passes.push((middle.clone(), TOP)),
                TilesKind::Switch | TilesKind::Speedup => {
                    passes.extend([(top.clone(), TOP), (bottom.clone(), BOTTOM)]);
                }
                _ => {}
            }
        }
        let Some(buffer) = self.map.tiles.get(&id).filter(|b| b.used > 0) else {
            return start..start;
        };
        // Layers without tiles in the view would take as long to draw as full ones.
        let tiles = [0, 1].map(|i| {
            let start = view[i] / 32.0 - position[i];
            [start, start + view[i + 2] / 32.0]
        });
        let filled = Filled {
            size: buffer.size,
            places: &buffer.places,
            parts: &buffer.filled,
        };
        let parts = match self.is_game {
            true => filled.extended_parts(tiles),
            false => {
                let part = filled.visible_part(tiles).into_iter();
                part.map(|p| p.map(|v| v.map(|v| v as i32))).collect()
            }
        };
        let (cells, limit) = (buffer.bind.clone(), buffer.size.map(|v| v as f32));
        for (texture, part) in passes {
            let uniform = DrawUniform {
                view,
                color,
                part,
                limit,
                ..Zeroable::zeroed()
            };
            self.push_tiles([&texture, &cells], &parts, uniform, position, clip);
        }
        start..self.calls.len()
    }

    fn push_tiles(
        &mut self,
        [texture, cells]: [&wgpu::BindGroup; 2],
        parts: &[[[i32; 2]; 2]],
        uniform: DrawUniform,
        position: [f32; 2],
        clip: Option<[f32; 4]>,
    ) {
        for [min, max] in parts {
            let columns = || (min[0]..max[0]).step_by(CHUNK as usize);
            let rows = (min[1]..max[1]).step_by(CHUNK as usize);
            for first in rows.flat_map(|y| columns().map(move |x| [x, y])) {
                let uniform = DrawUniform {
                    origin: [0, 1].map(|i| first[i] as f32 + position[i]),
                    size: [0, 1].map(|i| (max[i] - first[i]).min(CHUNK as i32) as f32),
                    first: first.map(|v| v as f32),
                    ..uniform
                };
                let (texture, cells) = (texture.clone(), cells.clone());
                self.push(Item::Tiles { texture, cells }, uniform, clip);
            }
        }
    }

    /// Shows where tees die outside of the map. It blinks slowly, as it is not a part of the map.
    fn draw_death(&mut self, size: [u32; 2], view: [f32; 4], clip: Option<[f32; 4]>, opacity: f32) {
        let tiles = [0, 1].map(|i| [view[i] / 32.0, (view[i] + view[i + 2]) / 32.0]);
        let parts = deadly_parts(tiles, size.map(|v| v as i32));
        let Some([_, entities]) = self.play_entities.clone().filter(|_| !parts.is_empty()) else {
            return;
        };
        if !self.map.tiles.contains_key(&DEATH_TILE) {
            let mut tile = Tiles::new(TilesKind::Game, 1, 1);
            let cell = Cell {
                index: 2,
                ..Cell::default()
            };
            tile.set(0, 0, cell);
            self.upload_tiles(DEATH_TILE, &tile);
        }
        let cells = self.map.tiles[&DEATH_TILE].bind.clone();
        let blink = (std::f32::consts::TAU * self.start.elapsed().as_secs_f32() / 3.0).sin();
        let uniform = DrawUniform {
            view,
            color: [1.0, 1.0, 1.0, (0.65 + 0.35 * blink) * opacity],
            limit: [1.0; 2],
            ..Zeroable::zeroed()
        };
        self.push_tiles([&entities, &cells], &parts, uniform, [0.0; 2], clip);
    }

    fn push(&mut self, item: Item, uniform: DrawUniform, clip: Option<[f32; 4]>) {
        self.calls.push(DrawCall { item, clip });
        self.uniforms.push(uniform);
    }

    /// Uploads the parameters of all queued draws.
    pub fn end_frame(&mut self) {
        let mut data = vec![0; self.uniforms.len().max(1) * UNIFORM_STRIDE as usize];
        for (slot, uniform) in data
            .chunks_exact_mut(UNIFORM_STRIDE as usize)
            .zip(&self.uniforms)
        {
            slot[..size_of::<DrawUniform>()].copy_from_slice(bytemuck::bytes_of(uniform));
        }
        let buffer = |contents: &[u8], usage| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents,
                    usage,
                })
        };
        let uniforms = buffer(&data, wgpu::BufferUsages::UNIFORM);
        let slots = if self.slots.is_empty() {
            vec![[0.0; 4]; 2]
        } else {
            self.slots.clone()
        };
        let slots = buffer(bytemuck::cast_slice(&slots), wgpu::BufferUsages::STORAGE);
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        self.frame_bind = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.frame_layout,
            entries: &[
                entry(
                    0,
                    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &uniforms,
                        offset: 0,
                        size: std::num::NonZeroU64::new(size_of::<DrawUniform>() as u64),
                    }),
                ),
                entry(1, wgpu::BindingResource::Sampler(&self.samplers[0])),
                entry(2, wgpu::BindingResource::Sampler(&self.samplers[1])),
                entry(3, slots.as_entire_binding()),
            ],
        }));
    }
}

/// Id under which the brush is uploaded. Ids of maps start at 1.
pub const BRUSH: Id = Id(0);
/// The most layers that are painted at once
pub const MAX_BRUSHES: usize = 128;
const MORE_BRUSHES: u64 = PEER_BRUSHES - MAX_BRUSHES as u64;

/// Id for one of several brushes
pub fn brush(index: usize) -> Id {
    match index {
        0 => BRUSH,
        _ => Id(MORE_BRUSHES + index.min(MAX_BRUSHES) as u64),
    }
}

const PATHS: u64 = MORE_BRUSHES - 2 - MAX_BRUSHES as u64;

/// The quad that shows the whole image of a layer
pub const QUAD_IMAGE: Id = Id(PATHS - 1);

/// Id for the ways of the quads in one of several layers
pub fn paths(index: usize) -> Id {
    Id(PATHS + index.min(MAX_BRUSHES - 1) as u64)
}

/// The quads of a layer in which all are visible
fn visible_copy(layer: Id) -> Id {
    Id(layer.0 ^ (1 << 62))
}

/// The color of the tile that does the same
fn zone_color(zone: QuadZone) -> [i32; 4] {
    match zone {
        QuadZone::Freeze => [0, 0, 0, 122],
        QuadZone::Unfreeze => [0, 0, 0, 61],
        QuadZone::Death => [255, 0, 0, 128],
        QuadZone::Stop => [37, 145, 255, 179],
        QuadZone::Checkpoint => [176, 0, 0, 68],
        QuadZone::Hookable => [157, 141, 102, 255],
        QuadZone::Unhookable => [125, 126, 134, 255],
    }
}

/// Pictures and lasers of the entities in the game
pub const INGAME: [Id; 2] = [Id(MORE_BRUSHES - 2), Id(MORE_BRUSHES - 1)];

/// The brushes of others are uploaded with ids above this one, plus their client number.
const PEER_BRUSHES: u64 = u64::MAX - u32::MAX as u64 - 1;

/// A layer with one deadly tile
const DEATH_TILE: Id = Id(PEER_BRUSHES);

pub fn peer_brush(client: u32) -> Id {
    Id(PEER_BRUSHES + 1 + client as u64)
}

fn bind_texture(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    texture: &wgpu::Texture,
    view: wgpu::TextureViewDescriptor,
) -> wgpu::BindGroup {
    let view = texture.create_view(&view);
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&view),
        }],
    })
}

/// Changes a part of a texture whose texels have four bytes.
fn write_texture(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    [x, y, z]: [u32; 3],
    data: &[u8],
    size: wgpu::Extent3d,
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z },
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.width * 4),
            rows_per_image: Some(size.height),
        },
        size,
    );
}

/// Halves an image, averaging four pixels each.
fn halve(pixels: &[u8], w: usize, h: usize) -> (Vec<u8>, usize, usize) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = Vec::with_capacity(nw * nh * 4);
    for y in 0..nh {
        for x in 0..nw {
            let (x0, y0) = (x * 2, y * 2);
            let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
            for c in 0..4 {
                let at = |x, y| pixels[(y * w + x) * 4 + c] as u32;
                out.push(((at(x0, y0) + at(x1, y0) + at(x0, y1) + at(x1, y1) + 2) / 4) as u8);
            }
        }
    }
    (out, nw, nh)
}

/// An image with all its mipmaps, ready for the GPU.
pub struct Mipmapped {
    width: usize,
    height: usize,
    layers: usize,
    data: Vec<u8>,
}

fn mipmapped(layers: Vec<Vec<u8>>, width: usize, height: usize) -> Mipmapped {
    let count = layers.len();
    let mips = width.max(height).ilog2() + 1;
    let mut data: Vec<Vec<u8>> = vec![vec![]; mips as usize];
    for layer in layers {
        let (mut pixels, mut w, mut h) = (layer, width, height);
        for (level, out) in data.iter_mut().enumerate() {
            if level > 0 {
                (pixels, w, h) = halve(&pixels, w, h);
            }
            out.extend_from_slice(&pixels);
        }
    }
    Mipmapped {
        width,
        height,
        layers: count,
        data: data.concat(),
    }
}

fn upload(device: &wgpu::Device, queue: &wgpu::Queue, image: &Mipmapped) -> wgpu::Texture {
    device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("image"),
            size: wgpu::Extent3d {
                width: image.width as u32,
                height: image.height as u32,
                depth_or_array_layers: image.layers as u32,
            },
            mip_level_count: image.width.max(image.height).ilog2() + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // Not sRGB: DDNet blends and filters the stored values directly.
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::MipMajor,
        &image.data,
    )
}

/// An image as a tileset and as a whole. Preparing it is slow, but can be done on any thread.
struct PreparedImage {
    tileset: Mipmapped,
    image: Mipmapped,
}

fn prepare_image(width: u32, height: u32, pixels: &[u8]) -> PreparedImage {
    let image = Premultiplied::new(width, height, pixels);
    PreparedImage {
        tileset: image.tileset(),
        image: image.picture(),
    }
}

/// Premultiplied alpha prevents dark or bright edges from transparent pixels.
pub struct Premultiplied {
    width: usize,
    height: usize,
    data: Vec<u8>,
}

impl Premultiplied {
    pub fn new(width: u32, height: u32, pixels: &[u8]) -> Self {
        let mut data = pixels.to_vec();
        for p in data.chunks_exact_mut(4) {
            let a = p[3] as u32;
            for c in &mut p[..3] {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
        Self {
            width: width as usize,
            height: height as usize,
            data,
        }
    }

    pub fn picture(self) -> Mipmapped {
        mipmapped(vec![self.data], self.width, self.height)
    }

    /// Its 256 tiles
    pub fn tileset(&self) -> Mipmapped {
        let (w, h) = (self.width, self.height);
        // DDNet draws tiles of images with unsuitable sizes as plain rectangles.
        let suitable = w % 16 == 0 && h % 16 == 0;
        let (tw, th) = if suitable { (w / 16, h / 16) } else { (1, 1) };
        let tiles = (0..256).map(|i| {
            if !suitable {
                return vec![255; 4];
            }
            let (x, y) = (i % 16 * tw, i / 16 * th);
            let mut tile = Vec::with_capacity(tw * th * 4);
            for y in y..y + th {
                tile.extend_from_slice(&self.data[(y * w + x) * 4..][..tw * 4]);
            }
            tile
        });
        mipmapped(tiles.collect(), tw, th)
    }
}

impl Mipmapped {
    /// A part of a picture that is divided into squares: x, y, width and height
    pub fn cut(&self, part: [u8; 4], squares: [usize; 2]) -> Self {
        let [x, y, w, h] = part.map(usize::from);
        let across = |v: usize| v * self.width / squares[0];
        let down = |v: usize| v * self.height / squares[1];
        let (left, right) = (across(x), across(x + w));
        let rows = (down(y)..down(y + h)).map(|y| y * self.width);
        let rows = rows.map(|row| &self.data[(row + left) * 4..(row + right) * 4]);
        let data = rows.collect::<Vec<_>>().concat();
        mipmapped(vec![data], right - left, down(y + h) - down(y))
    }

    /// Gives it to egui, which has no smaller versions of its own pictures.
    pub fn show_in_egui(&self, state: &RenderState) -> eframe::egui::TextureId {
        let texture = upload(&state.device, &state.queue, self);
        let sampler = wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        };
        let view = texture.create_view(&Default::default());
        let mut renderer = state.renderer.write();
        renderer.register_native_texture_with_sampler_options(&state.device, &view, sampler)
    }
}

fn create_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    [tileset_layout, image_layout]: [&wgpu::BindGroupLayout; 2],
    prepared: &PreparedImage,
) -> Texture {
    let array = wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    };
    let tileset = upload(device, queue, &prepared.tileset);
    let image = upload(device, queue, &prepared.image);
    Texture {
        tileset: bind_texture(device, tileset_layout, &tileset, array),
        image: bind_texture(device, image_layout, &image, Default::default()),
        source: None,
    }
}

/// Draws a range of the queued calls at its place in egui's drawing order.
pub struct Paint {
    pub renderer: Arc<Mutex<Renderer>>,
    pub calls: Range<usize>,
}

impl CallbackTrait for Paint {
    fn paint(
        &self,
        info: eframe::egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        _: &eframe::egui_wgpu::CallbackResources,
    ) {
        let renderer = self.renderer.lock().unwrap();
        let Some(frame) = &renderer.frame_bind else {
            return;
        };
        // World coordinates refer to the whole window, also for areas that show only a part of it.
        let [width, height] = info.screen_size_px.map(|v| v as f32);
        pass.set_viewport(0.0, 0.0, width, height, 0.0, 1.0);
        let area = info.clip_rect_in_pixels();
        let area = [
            area.left_px,
            area.top_px,
            area.left_px + area.width_px,
            area.top_px + area.height_px,
        ];
        for index in self.calls.clone() {
            let Some(call) = renderer.calls.get(index) else {
                return;
            };
            let [mut x0, mut y0, mut x1, mut y1] = area;
            if let Some([x, y, w, h]) = call.clip {
                x0 = x0.max(x.round() as i32);
                y0 = y0.max(y.round() as i32);
                x1 = x1.min((x + w).round() as i32);
                y1 = y1.min((y + h).round() as i32);
            }
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            pass.set_scissor_rect(x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32);
            let offset = [index as u32 * UNIFORM_STRIDE as u32];
            match &call.item {
                Item::Checker => {
                    pass.set_pipeline(&renderer.checker_pipeline);
                    pass.set_bind_group(0, frame, &offset);
                    pass.draw(0..4, 0..1);
                }
                Item::Tiles { texture, cells } => {
                    pass.set_pipeline(&renderer.tile_pipeline);
                    pass.set_bind_group(0, frame, &offset);
                    pass.set_bind_group(1, cells, &[]);
                    pass.set_bind_group(2, texture, &[]);
                    pass.draw(0..4, 0..1);
                }
                Item::Quads {
                    texture,
                    buffer,
                    count,
                } => {
                    pass.set_pipeline(&renderer.quad_pipeline);
                    pass.set_bind_group(0, frame, &offset);
                    pass.set_bind_group(1, texture, &[]);
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    pass.draw(0..6, 0..*count);
                }
                Item::Handles { buffer, count } => {
                    pass.set_pipeline(&renderer.handle_pipeline);
                    pass.set_bind_group(0, frame, &offset);
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    pass.draw(0..30, 0..*count);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_of_pictures_have_nothing_of_what_is_next_to_them() {
        // Four squares with 2 x 2 pixels, each in another color
        let square = |x: usize, y: usize| (x / 2 + y / 2 * 2) as u8;
        let pixels = (0..16).flat_map(|i| [square(i % 4, i / 4), 0, 0, 255]);
        let data: Vec<u8> = pixels.collect();
        let sheet = Premultiplied::new(4, 4, &data).picture();
        let cut = sheet.cut([1, 0, 1, 1], [2, 2]);
        assert_eq!((cut.width, cut.height), (2, 2));
        // With the smaller version
        assert_eq!(cut.data, [1, 0, 0, 255].repeat(5));
        let cut = sheet.cut([0, 1, 2, 1], [2, 2]);
        assert_eq!(
            cut.data[..16],
            [
                [2, 0, 0, 255],
                [2, 0, 0, 255],
                [3, 0, 0, 255],
                [3, 0, 0, 255]
            ]
            .concat()
        );
    }

    #[test]
    fn all_tiles_in_the_view_are_drawn() {
        let mut tiles = Tiles::new(TilesKind::Tiles, 150, 100);
        let places = [[3u32, 5], [60, 5], [70, 90], [149, 99], [100, 40]];
        let cell = Cell {
            index: 1,
            ..Cell::default()
        };
        for [x, y] in places {
            tiles.set(x as i32, y as i32, cell);
        }
        let [columns, rows] = tiles.block_counts();
        let (mut order, mut parts) = (vec![], vec![]);
        for block in (0..rows).flat_map(|y| (0..columns).map(move |x| [x, y])) {
            if tiles.is_block_empty(block) {
                order.push(0);
            } else {
                parts.push(filled_parts(&tiles.read_block(block)));
                order.push(parts.len() as u32);
            }
        }
        let filled = Filled {
            size: [150, 100],
            places: &order,
            parts: &parts,
        };
        for (x, y) in (-40..160).flat_map(|x| (-30..110).map(move |y| (x, y))) {
            let view = [[x as f32, x as f32 + 33.5], [y as f32, y as f32 + 20.5]];
            let area = filled.visible_part(view);
            for tile in places {
                let sees = (0..2).all(|i| {
                    let start = tile[i] as f32;
                    start < view[i][1] && start + 1.0 > view[i][0]
                });
                let drawn = area
                    .is_some_and(|[min, max]| (0..2).all(|i| (min[i]..max[i]).contains(&tile[i])));
                assert!(drawn || !sees, "{tile:?} in {view:?}");
            }
            assert!(area.is_none_or(|[_, max]| max[0] <= 150 && max[1] <= 100));
        }
        assert_eq!(filled.visible_part([[10.0, 40.0], [10.0, 40.0]]), None);

        // The game shows the tile at [149, 99] again and again behind its corner.
        let parts = filled.extended_parts([[140.0, 160.5], [90.0, 110.0]]);
        let shows = |x, y| {
            let is_in = |[min, max]: &&[[i32; 2]; 2]| {
                (min[0]..max[0]).contains(&x) && (min[1]..max[1]).contains(&y)
            };
            parts.iter().filter(is_in).count()
        };
        assert_eq!(
            [(149, 99), (149, 105), (160, 99), (160, 109)].map(|(x, y)| shows(x, y)),
            [1; 4]
        );
        assert!(
            filled
                .extended_parts([[-20.0, -10.0], [10.0, 40.0]])
                .is_empty()
        );
    }

    #[test]
    fn death_begins_far_outside() {
        let parts = |x: f32, y: f32| deadly_parts([[x, x + 20.0], [y, y + 10.0]], [50, 40]);
        assert!(parts(-201.0, -201.0).is_empty());
        assert!(parts(231.0, 231.0).is_empty());
        assert_eq!(parts(-203.0, 0.0), [[[-203, 0], [-201, 10]]]);
        assert_eq!(parts(0.0, 240.0), [[[0, 241], [20, 250]]]);
        let corner = parts(240.0, 240.0);
        assert_eq!(corner, [[[251, 240], [260, 250]], [[240, 241], [251, 250]]]);
    }
}
