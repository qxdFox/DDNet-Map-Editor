use crate::datafile::{Datafile, Uuid};
use crate::*;
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;

pub(crate) const ITEM_VERSION: u16 = 0;
pub(crate) const ITEM_INFO: u16 = 1;
pub(crate) const ITEM_IMAGE: u16 = 2;
pub(crate) const ITEM_ENVELOPE: u16 = 3;
pub(crate) const ITEM_GROUP: u16 = 4;
pub(crate) const ITEM_LAYER: u16 = 5;
pub(crate) const ITEM_ENVPOINTS: u16 = 6;
pub(crate) const ITEM_SOUND: u16 = 7;

pub(crate) const LAYER_TILES: i32 = 2;
pub(crate) const LAYER_QUADS: i32 = 3;
pub(crate) const LAYER_SOUNDS_DEPRECATED: i32 = 9;
pub(crate) const LAYER_SOUNDS: i32 = 10;

pub(crate) const QUAD_INTS: usize = 38;
pub(crate) const SOUND_SOURCE_INTS: usize = 13;

// MD5 name-based UUIDs of "mapitemtype-automapper-config@ddnet.tw" and
// "mapitemtype-envpoints-bezier@ddnet.tw" in the Teeworlds namespace.
pub(crate) const UUID_AUTOMAPPER: Uuid = [
    0x3e, 0x1b, 0x27, 0x16, 0x17, 0x8c, 0x39, 0x78, 0x9b, 0xd9, 0xb1, 0x1a, 0xe0, 0x41, 0x0d, 0xd8,
];
pub(crate) const UUID_BEZIER: Uuid = [
    0x3a, 0xb4, 0xf8, 0x4d, 0xd9, 0xcc, 0x3c, 0x78, 0xb5, 0x85, 0x0d, 0x6c, 0xcd, 0xb2, 0xe2, 0x5c,
];

pub(crate) struct Kind {
    pub kind: TilesKind,
    pub flag: i32,
    /// Offset of the data index from the first physics field; `None` for the normal tile data.
    pub data_field: Option<usize>,
}

const fn kind(kind: TilesKind, flag: i32, data_field: Option<usize>) -> Kind {
    Kind {
        kind,
        flag,
        data_field,
    }
}

pub(crate) const KINDS: [Kind; 6] = [
    kind(TilesKind::Game, 1, None),
    kind(TilesKind::Tele, 2, Some(0)),
    kind(TilesKind::Speedup, 4, Some(1)),
    kind(TilesKind::Front, 8, Some(2)),
    kind(TilesKind::Switch, 16, Some(3)),
    kind(TilesKind::Tune, 32, Some(4)),
];

pub(crate) fn cell_size(kind: TilesKind) -> usize {
    match kind {
        TilesKind::Tele | TilesKind::Tune => 2,
        TilesKind::Speedup => 6,
        _ => 4,
    }
}

/// Packs a name into `count` integers, cutting it at a character boundary if necessary.
fn pack_name(name: &str, count: usize) -> Vec<i32> {
    let mut end = name.len().min(count * 4 - 1);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    let mut bytes = name.as_bytes()[..end].to_vec();
    bytes.resize(count * 4, 0);
    let mut ints: Vec<i32> = bytes
        .chunks_exact(4)
        .map(|c| i32::from_be_bytes(std::array::from_fn(|i| c[i].wrapping_add(128))))
        .collect();
    ints[count - 1] &= !0xff;
    ints
}

fn int_blob(ints: impl IntoIterator<Item = i32>) -> Vec<u8> {
    ints.into_iter().flat_map(i32::to_le_bytes).collect()
}

fn c_string(text: &[u8]) -> Vec<u8> {
    [text, &[0]].concat()
}

/// Adds the item of a layer, which is at `[group, layer in the group, layer in the map]`.
pub(crate) fn add_layer(
    layer: &Layer,
    [group, index, number]: [usize; 3],
    item: Vec<i32>,
    file: &mut Datafile,
) {
    file.add_item(ITEM_LAYER, number, item);
    if let Some(a) = layer.props.automapper {
        let known = file.items_by_uuid(&UUID_AUTOMAPPER).len();
        let place = [1, group as i32, index as i32];
        let item = [&place[..], &[a.config, a.seed, a.flags]].concat();
        file.add_item_by_uuid(&UUID_AUTOMAPPER, known, item);
    }
}

impl Group {
    pub(crate) fn add_to(&self, index: usize, first_layer: usize, file: &mut Datafile) {
        let p = &self.props;
        let mut item = vec![3, p.offset[0], p.offset[1], p.parallax[0], p.parallax[1]];
        item.extend([
            first_layer as i32,
            self.layers.len() as i32,
            p.clipping as i32,
        ]);
        item.extend(p.clip);
        item.extend(pack_name(&p.name, 3));
        file.add_item(ITEM_GROUP, index, item);
    }
}

/// Adds data to a file and returns its index.
type AddData<'a> = &'a dyn Fn(&mut Datafile, &Arc<Vec<u8>>) -> i32;

impl Sound {
    pub(crate) fn add_to(&self, index: usize, file: &mut Datafile, add: AddData) {
        let name = file.add_data(c_string(self.name.as_bytes()));
        let data = match self.data.is_empty() {
            true => -1,
            false => add(file, &self.data),
        };
        let external = self.external as i32;
        let item = vec![1, external, name, data, self.data.len() as i32];
        file.add_item(ITEM_SOUND, index, item);
    }
}

impl Image {
    pub(crate) fn add_to(&self, index: usize, file: &mut Datafile, add: AddData) {
        let name = file.add_data(c_string(self.name.as_bytes()));
        let data = match &self.pixels {
            Some(pixels) if !self.external => add(file, pixels),
            _ => -1,
        };
        let size = [self.width as i32, self.height as i32];
        let item = vec![1, size[0], size[1], self.external as i32, name, data];
        file.add_item(ITEM_IMAGE, index, item);
    }

    /// Which of the 256 tiles have no transparency. The game skips drawing below those.
    fn opaque_tiles(&self) -> [bool; 256] {
        let (tw, th) = (self.width as usize / 16, self.height as usize / 16);
        let Some(pixels) = self.pixels.as_ref().filter(|_| tw == th && tw > 0) else {
            return [false; 256];
        };
        std::array::from_fn(|i| {
            let (x0, y0) = (i % 16 * tw, i / 16 * th);
            (y0..y0 + th).all(|y| {
                let row = (y * self.width as usize + x0) * 4;
                pixels[row..row + tw * 4]
                    .iter()
                    .skip(3)
                    .step_by(4)
                    .all(|a| *a >= 250)
            })
        })
    }
}

impl Map {
    /// Serialises the map in the format the current DDNet editor writes.
    pub fn write(&self) -> Result<Vec<u8>, Error> {
        if let Some(image) = self
            .images
            .iter()
            .find(|i| !i.external && i.pixels.is_none())
        {
            return err(format!(
                "Image '{}' has no data. Remove or replace it before saving.",
                image.name
            ));
        }
        let mut file = Datafile::default();
        file.add_item(ITEM_VERSION, 0, vec![1]);
        self.add_info(&mut file);
        for (i, image) in self.images.iter().enumerate() {
            image.add_to(i, &mut file, &|file, pixels| file.add_data(pixels.to_vec()));
        }
        for (i, sound) in self.sounds.iter().enumerate() {
            sound.add_to(i, &mut file, &|file, data| file.add_data(data.to_vec()));
        }
        let indices = Indices::new(self);
        let mut num_layers = 0;
        for (g, group) in self.groups.iter().enumerate() {
            group.add_to(g, num_layers, &mut file);
            for (l, layer) in group.layers.iter().enumerate() {
                let item = self.layer_item(layer, &indices, &mut file);
                add_layer(layer, [g, l, num_layers], item, &mut file);
                num_layers += 1;
            }
        }
        self.add_envelopes(&mut file);
        file.write()
    }

    pub(crate) fn add_info(&self, file: &mut Datafile) {
        let info = &self.info;
        let mut item = vec![1];
        for text in [&info.author, &info.version, &info.credits, &info.license] {
            item.push(if text.is_empty() {
                -1
            } else {
                file.add_data(c_string(text))
            });
        }
        item.push(if self.settings.is_empty() {
            -1
        } else {
            file.add_data(
                self.settings
                    .iter()
                    .flat_map(|s| c_string(&s.command))
                    .collect(),
            )
        });
        file.add_item(ITEM_INFO, 0, item);
    }

    pub(crate) fn add_envelopes(&self, file: &mut Datafile) {
        let mut points = vec![];
        let mut beziers = vec![];
        for (i, envelope) in self.envelopes.iter().enumerate() {
            let mut item = vec![
                2,
                envelope.channels,
                points.len() as i32 / 6,
                envelope.points.len() as i32,
            ];
            item.extend(pack_name(&envelope.name, 8));
            item.push(envelope.synchronized as i32);
            file.add_item(ITEM_ENVELOPE, i, item);
            for point in &envelope.points {
                points.extend([point.time, point.curve]);
                points.extend(point.values);
                beziers.extend(point.bezier.as_flattened());
            }
        }
        file.add_item(ITEM_ENVPOINTS, 0, points);
        if self
            .envelopes
            .iter()
            .flat_map(|e| &e.points)
            .any(|p| p.curve == CURVE_BEZIER)
        {
            file.add_item_by_uuid(&UUID_BEZIER, 0, beziers);
        }
    }

    pub(crate) fn layer_item(
        &self,
        layer: &Layer,
        indices: &Indices,
        file: &mut Datafile,
    ) -> Vec<i32> {
        let p = &layer.props;
        let image = self.images.iter().position(|i| Some(i.id) == p.image);
        let image_index = image.map_or(-1, |i| i as i32);
        match &layer.content {
            LayerContent::Tiles(tiles) => {
                let opaque = match image {
                    Some(i) if p.color[3] == 255 => self.images[i].opaque_tiles(),
                    _ => [false; 256],
                };
                let size = cell_size(tiles.kind);
                let columns = tiles.width as usize;
                let mut raw = vec![0; tiles.count() * size];
                let rows = raw.par_chunks_exact_mut(columns * size).enumerate();
                let buffer = || vec![Cell::default(); columns];
                rows.for_each_init(buffer, |cells, (y, out)| {
                    tiles.read_row(0, y as u32, cells);
                    for (out, cell) in out.chunks_exact_mut(size).zip(cells) {
                        write_cell(tiles.kind, *cell, &opaque, out);
                    }
                });
                let kind = KINDS.iter().find(|k| k.kind == tiles.kind);
                let flag = kind.map_or(0, |k| k.flag);
                let mut item = vec![
                    0,
                    LAYER_TILES,
                    p.flags,
                    3,
                    tiles.width as i32,
                    tiles.height as i32,
                    flag,
                ];
                item.extend(p.color);
                item.extend([
                    at(&indices.envelopes, p.color_env),
                    p.color_env_offset,
                    image_index,
                ]);
                let mut physics = [-1; 5];
                match kind.and_then(|k| k.data_field) {
                    Some(field) => {
                        // Clients without support for this layer type read the normal tile data.
                        item.push(file.add_data(vec![0; tiles.count() * 4]));
                        physics[field] = file.add_data(raw);
                    }
                    None => item.push(file.add_data(raw)),
                }
                item.extend(pack_name(&p.name, 3));
                item.extend(physics);
                item
            }
            LayerContent::Quads(quads) => {
                // An empty layer still gets a dummy entry, which old clients need.
                let data = match quads.is_empty() {
                    true => vec![0; QUAD_INTS * 4],
                    false => int_blob(quads.iter().flat_map(|q| quad_ints(q, &indices.envelopes))),
                };
                let data = file.add_data(data);
                let mut item = vec![
                    0,
                    LAYER_QUADS,
                    p.flags,
                    2,
                    quads.len() as i32,
                    data,
                    image_index,
                ];
                item.extend(pack_name(&p.name, 3));
                item
            }
            LayerContent::Sounds { sound, sources } => {
                let data = match sources.is_empty() {
                    true => vec![0; SOUND_SOURCE_INTS * 4],
                    false => int_blob(
                        sources
                            .iter()
                            .flat_map(|s| source_ints(s, &indices.envelopes)),
                    ),
                };
                let data = file.add_data(data);
                let mut item = vec![
                    0,
                    LAYER_SOUNDS,
                    p.flags,
                    2,
                    sources.len() as i32,
                    data,
                    at(&indices.sounds, *sound),
                ];
                item.extend(pack_name(&p.name, 3));
                item
            }
        }
    }
}

/// The opposite of `read_cell`
fn write_cell(kind: TilesKind, c: Cell, opaque: &[bool; 256], out: &mut [u8]) {
    match kind {
        TilesKind::Tele | TilesKind::Tune => out.copy_from_slice(&[c.number, c.index]),
        TilesKind::Speedup => {
            let [low, high] = c.angle.to_le_bytes();
            out.copy_from_slice(&[c.number, c.extra, c.index, c.flags, low, high]);
        }
        TilesKind::Switch => out.copy_from_slice(&[c.number, c.index, c.flags, c.extra]),
        _ => {
            let mut flags = c.flags & (TILEFLAG_XFLIP | TILEFLAG_YFLIP | TILEFLAG_ROTATE);
            if opaque[c.index as usize] {
                flags |= TILEFLAG_OPAQUE;
            }
            out.copy_from_slice(&[c.index, flags, c.number, c.extra]);
        }
    }
}

/// Files refer to objects by their index.
pub(crate) struct Indices {
    sounds: HashMap<Id, i32>,
    envelopes: HashMap<Id, i32>,
}

impl Indices {
    pub fn new(map: &Map) -> Self {
        let sounds = map.sounds.iter().map(|s| s.id).zip(0..);
        let envelopes = map.envelopes.iter().map(|e| e.id).zip(0..);
        Self {
            sounds: sounds.collect(),
            envelopes: envelopes.collect(),
        }
    }
}

fn at(indices: &HashMap<Id, i32>, id: Option<Id>) -> i32 {
    id.and_then(|id| indices.get(&id)).copied().unwrap_or(-1)
}

fn quad_ints(q: &Quad, envelopes: &HashMap<Id, i32>) -> Vec<i32> {
    let mut ints = Vec::with_capacity(QUAD_INTS);
    ints.extend(q.points.as_flattened());
    ints.extend(q.colors.as_flattened());
    ints.extend(q.texcoords.as_flattened());
    ints.extend([at(envelopes, q.pos_env), q.pos_env_offset]);
    ints.extend([at(envelopes, q.color_env), q.color_env_offset]);
    ints
}

fn source_ints(s: &SoundSource, envelopes: &HashMap<Id, i32>) -> Vec<i32> {
    let mut ints = Vec::with_capacity(SOUND_SOURCE_INTS);
    ints.extend(s.position);
    ints.extend([s.looped, s.pan, s.delay, s.falloff]);
    ints.extend([at(envelopes, s.pos_env), s.pos_env_offset]);
    ints.extend([at(envelopes, s.sound_env), s.sound_env_offset]);
    ints.extend(s.shape);
    ints
}
