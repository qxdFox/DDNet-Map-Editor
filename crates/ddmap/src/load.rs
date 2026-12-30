use crate::datafile::Datafile;
use crate::save::*;
use crate::*;
use std::sync::Arc;

/// Reads item fields; missing ones (older item versions) become the given default.
fn field(data: &[i32], index: usize, default: i32) -> i32 {
    data.get(index).copied().unwrap_or(default)
}

fn ints<const N: usize>(data: &[i32], at: usize) -> [i32; N] {
    std::array::from_fn(|i| field(data, at + i, 0))
}

fn unpack_name(ints: Option<&[i32]>) -> String {
    let bytes: Vec<u8> = ints
        .unwrap_or(&[])
        .iter()
        .flat_map(|i| i.to_be_bytes())
        .map(|b| b.wrapping_sub(128))
        .take_while(|b| *b != 0)
        .collect();
    match String::from_utf8(bytes) {
        Ok(name) if !name.chars().any(char::is_control) => name,
        _ => String::new(),
    }
}

fn blob(file: &Datafile, index: i32) -> Option<&Vec<u8>> {
    file.data.get(usize::try_from(index).ok()?)
}

fn string(file: &Datafile, index: i32) -> Vec<u8> {
    let bytes = blob(file, index).map_or(&[][..], Vec::as_slice);
    bytes.split(|b| *b == 0).next().unwrap_or_default().to_vec()
}

fn name_string(file: &Datafile, index: i32) -> String {
    String::from_utf8_lossy(&string(file, index)).into_owned()
}

fn blob_ints(data: &[u8]) -> Vec<i32> {
    data.chunks_exact(4)
        .map(|c| i32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

struct Loader<'a> {
    file: &'a Datafile,
    images: Vec<Id>,
    sounds: Vec<Id>,
    envelopes: Vec<Id>,
    next_id: u64,
    warnings: Vec<String>,
}

impl Map {
    /// Parses a map. Damaged parts that can be skipped are reported as warnings.
    pub fn parse(bytes: &[u8]) -> Result<(Self, Vec<String>), Error> {
        let file = Datafile::parse(bytes)?;
        let mut loader = Loader {
            file: &file,
            images: vec![],
            sounds: vec![],
            envelopes: vec![],
            next_id: 1,
            warnings: vec![],
        };
        let map = loader.map()?;
        Ok((map, loader.warnings))
    }
}

impl Loader<'_> {
    fn id(&mut self) -> Id {
        self.next_id += 1;
        Id(self.next_id - 1)
    }

    fn map(&mut self) -> Result<Map, Error> {
        let file = self.file;
        let mut map = Map::default();
        if let Some(info) = file.items(ITEM_INFO).first() {
            let text = |i| string(file, field(&info.data, i, -1));
            map.info = Info {
                author: text(1),
                version: text(2),
                credits: text(3),
                license: text(4),
            };
            if let Some(settings) = blob(file, field(&info.data, 5, -1)) {
                let settings = settings.strip_suffix(&[0]).unwrap_or(settings);
                if !settings.is_empty() {
                    let commands = settings.split(|b| *b == 0);
                    let settings = commands.map(|command| Setting {
                        id: self.id(),
                        command: command.to_vec(),
                    });
                    map.settings = settings.collect();
                }
            }
        }
        for (i, item) in file.items(ITEM_IMAGE).iter().enumerate() {
            let [_, width, height, external, name, data] = ints::<6>(&item.data, 0);
            let mut image = Image {
                id: self.id(),
                name: name_string(file, name),
                width: width.max(0) as u32,
                height: height.max(0) as u32,
                external: external != 0,
                pixels: None,
            };
            if !image.external {
                let len = image.width as u64 * image.height as u64 * 4;
                match blob(file, data) {
                    Some(pixels) if len > 0 && pixels.len() as u64 >= len => {
                        image.pixels = Some(Arc::new(pixels[..len as usize].to_vec()));
                    }
                    _ => self
                        .warnings
                        .push(format!("Image {i} '{}' has no valid data", image.name)),
                }
            }
            self.images.push(image.id);
            map.images.push(image);
        }
        for item in file.items(ITEM_SOUND) {
            let [_, external, name, data] = ints::<4>(&item.data, 0);
            map.sounds.push(Sound {
                id: self.id(),
                name: name_string(file, name),
                external: external != 0,
                data: Arc::new(blob(file, data).cloned().unwrap_or_default()),
            });
        }
        self.sounds = map.sounds.iter().map(|s| s.id).collect();
        map.envelopes = self.envelopes();
        self.envelopes = map.envelopes.iter().map(|e| e.id).collect();

        let mut automappers = std::collections::HashMap::new();
        for item in file.items_by_uuid(&UUID_AUTOMAPPER) {
            let [version, group, layer, config, seed, flags] = ints::<6>(&item.data, 0);
            if version == 1 {
                automappers.insert(
                    (group, layer),
                    Automapper {
                        config,
                        seed,
                        flags,
                    },
                );
            }
        }
        let layer_items = file.items(ITEM_LAYER);
        for item in file.items(ITEM_GROUP) {
            let d = &item.data;
            let version = field(d, 0, 0);
            if !(1..=3).contains(&version) {
                continue;
            }
            let mut group = Group {
                id: self.id(),
                props: GroupProps {
                    name: if version >= 3 {
                        unpack_name(d.get(12..15))
                    } else {
                        String::new()
                    },
                    offset: ints(d, 1),
                    parallax: ints(d, 3),
                    clipping: version >= 2 && field(d, 7, 0) != 0,
                    clip: if version >= 2 { ints(d, 8) } else { [0; 4] },
                },
                layers: vec![],
            };
            let (start, count) = (
                field(d, 5, 0).max(0) as usize,
                field(d, 6, 0).max(0) as usize,
            );
            for layer_item in layer_items.iter().skip(start).take(count) {
                let key = (map.groups.len() as i32, group.layers.len() as i32);
                if let Some(mut layer) = self.layer(&layer_item.data)? {
                    if layer.tiles().is_some_and(|t| !t.kind.is_physics()) {
                        layer.props.automapper = automappers.get(&key).copied();
                    }
                    group.layers.push(layer);
                }
            }
            map.groups.push(group);
        }
        if map.game_group().is_none() {
            return err("Map has no game layer");
        }
        Ok(map)
    }

    fn layer(&mut self, d: &[i32]) -> Result<Option<Layer>, Error> {
        let version = field(d, 3, 0);
        let mut props = LayerProps {
            flags: field(d, 2, 0),
            ..Default::default()
        };
        let content = match field(d, 1, 0) {
            LAYER_TILES => {
                let tiles = self.tiles(d, version)?;
                if version >= 3 {
                    props.name = unpack_name(d.get(15..18));
                }
                if tiles.kind.is_physics() {
                    props.name = tiles.kind.name().into();
                } else {
                    props.color = ints(d, 7);
                    props.color_env = at(&self.envelopes, field(d, 11, -1));
                    props.color_env_offset = field(d, 12, 0);
                    props.image = at(&self.images, field(d, 13, -1));
                }
                LayerContent::Tiles(tiles)
            }
            LAYER_QUADS => {
                props.image = at(&self.images, field(d, 6, -1));
                if version >= 2 {
                    props.name = unpack_name(d.get(7..10));
                }
                let raw = self.records(d, QUAD_INTS, "quads");
                let quads = raw.chunks_exact(QUAD_INTS);
                LayerContent::Quads(quads.map(|q| self.quad(q)).collect())
            }
            kind @ (LAYER_SOUNDS | LAYER_SOUNDS_DEPRECATED) => {
                if !(1..=2).contains(&version) {
                    return Ok(None);
                }
                let sound = at(&self.sounds, field(d, 6, -1));
                props.name = unpack_name(d.get(7..10));
                let sources = if kind == LAYER_SOUNDS {
                    let raw = self.records(d, SOUND_SOURCE_INTS, "sound sources");
                    raw.chunks_exact(SOUND_SOURCE_INTS)
                        .map(|s| self.source(s))
                        .collect()
                } else {
                    let raw = self.records(d, 9, "sound sources");
                    raw.chunks_exact(9)
                        .map(|s| SoundSource {
                            id: self.id(),
                            position: [s[0], s[1]],
                            looped: s[2],
                            pan: 1,
                            delay: s[3],
                            falloff: 0,
                            pos_env: at(&self.envelopes, s[5]),
                            pos_env_offset: s[6],
                            sound_env: at(&self.envelopes, s[7]),
                            sound_env_offset: s[8],
                            shape: [1, s[4], 0],
                        })
                        .collect()
                };
                LayerContent::Sounds { sound, sources }
            }
            _ => return Ok(None),
        };
        Ok(Some(Layer {
            id: self.id(),
            props,
            content,
        }))
    }

    /// The array of fixed-size records of a quads or sounds layer.
    fn records(&mut self, d: &[i32], size: usize, what: &str) -> Vec<i32> {
        let count = field(d, 4, 0).max(0) as usize;
        if count == 0 {
            return vec![];
        }
        match blob(self.file, field(d, 5, -1)) {
            Some(data) if data.len() / 4 / size >= count => blob_ints(&data[..count * size * 4]),
            _ => {
                self.warnings
                    .push(format!("Failed to read {what} of a layer"));
                vec![]
            }
        }
    }

    fn tiles(&mut self, d: &[i32], version: i32) -> Result<Tiles, Error> {
        let (width, height) = (field(d, 4, 0), field(d, 5, 0));
        let valid = 1..=MAX_LAYER_DIMENSION as i32;
        if !valid.contains(&width)
            || !valid.contains(&height)
            || width as u64 * height as u64 > MAX_LAYER_TILES
        {
            return err(format!(
                "Tile layer has an unsupported size of {width}x{height}"
            ));
        }
        let count = width as usize * height as usize;
        // Physics data indices follow the layer name, which version 2 does not have.
        let physics_at = if version >= 3 { 18 } else { 15 };
        let flags = field(d, 6, 0);
        let (kind, data) = KINDS
            .iter()
            .find(|k| flags & k.flag != 0)
            .map(|k| (k.kind, k.data_field.map_or(14, |f| physics_at + f)))
            .unwrap_or((TilesKind::Tiles, 14));
        let (width, height) = (width as u32, height as u32);
        let raw = blob(self.file, field(d, data, -1)).map_or(&[][..], Vec::as_slice);
        let mut complete = true;
        let tiles = if version >= 4 && data == 14 && raw.len() < count * 4 {
            // Teeworlds 0.7 stores runs of equal tiles in the skip byte.
            let mut runs = raw.chunks_exact(4);
            let (mut cell, mut left) = (Cell::default(), 0);
            Tiles::from_fn(kind, width, height, |_, _| {
                if left == 0 {
                    let run = runs.next();
                    complete &= run.is_some();
                    left = run.map_or(1, |t| t[2] as usize + 1);
                    cell = run.map_or(Cell::default(), |t| Cell {
                        index: t[0],
                        flags: t[1],
                        ..Default::default()
                    });
                }
                left -= 1;
                cell
            })
        } else {
            let size = cell_size(kind);
            complete = raw.len() / size >= count;
            Tiles::from_rows(kind, width, height, |y, row| {
                let start = y as usize * width as usize * size;
                let mut cells = raw.get(start..).unwrap_or_default().chunks_exact(size);
                for out in row {
                    *out = cells.next().map_or(Cell::default(), |t| read_cell(kind, t));
                }
            })
        };
        if !complete {
            self.warnings
                .push(format!("{} layer data is incomplete", kind.name()));
        }
        Ok(tiles)
    }

    fn quad(&mut self, q: &[i32]) -> Quad {
        Quad {
            id: self.id(),
            points: std::array::from_fn(|i| ints(q, i * 2)),
            colors: std::array::from_fn(|i| ints(q, 10 + i * 4)),
            texcoords: std::array::from_fn(|i| ints(q, 26 + i * 2)),
            pos_env: at(&self.envelopes, q[34]),
            pos_env_offset: q[35],
            color_env: at(&self.envelopes, q[36]),
            color_env_offset: q[37],
        }
    }

    fn source(&mut self, s: &[i32]) -> SoundSource {
        SoundSource {
            id: self.id(),
            position: [s[0], s[1]],
            looped: s[2],
            pan: s[3],
            delay: s[4],
            falloff: s[5],
            pos_env: at(&self.envelopes, s[6]),
            pos_env_offset: s[7],
            sound_env: at(&self.envelopes, s[8]),
            sound_env_offset: s[9],
            shape: [s[10], s[11], s[12]],
        }
    }

    fn envelopes(&mut self) -> Vec<Envelope> {
        let file = self.file;
        let items = file.items(ITEM_ENVELOPE);
        // Teeworlds 0.7 stores the bezier tangents inside of the points.
        let upstream = items.iter().any(|i| field(&i.data, 0, 0) >= 3);
        let size = if upstream { 22 } else { 6 };
        let points = file
            .items(ITEM_ENVPOINTS)
            .first()
            .map_or(&[][..], |i| &i.data);
        let beziers = file
            .items_by_uuid(&UUID_BEZIER)
            .first()
            .map_or(&[][..], |i| &i.data);
        let point = |index: usize| -> Option<EnvPoint> {
            let p = points.get(index * size..(index + 1) * size)?;
            let bezier = if upstream {
                Some(&p[6..])
            } else {
                beziers.get(index * 16..(index + 1) * 16)
            };
            Some(EnvPoint {
                time: p[0],
                curve: p[1],
                values: ints(p, 2),
                bezier: bezier.map_or([[0; 4]; 4], |b| std::array::from_fn(|i| ints(b, i * 4))),
            })
        };
        let mut envelopes = vec![];
        for (i, item) in items.iter().enumerate() {
            let d = &item.data;
            let start = field(d, 2, 0).max(0) as usize;
            let count = field(d, 3, 0).max(0) as usize;
            let points: Vec<_> = (start..start.saturating_add(count))
                .map_while(point)
                .collect();
            if points.len() < count {
                self.warnings
                    .push(format!("Envelope {i} is missing points"));
            }
            let channels = field(d, 1, 0);
            envelopes.push(Envelope {
                id: self.id(),
                name: if field(d, 4, -1) == -1 {
                    String::new()
                } else {
                    unpack_name(d.get(4..12))
                },
                channels: if matches!(channels, 1 | 3 | 4) {
                    channels
                } else {
                    4
                },
                synchronized: field(d, 0, 0) >= 2 && field(d, 12, 0) != 0,
                points,
            });
        }
        // Handles without any bezier curve have no effect and are not saved, as in DDNet.
        if !envelopes
            .iter()
            .flat_map(|e| &e.points)
            .any(|p| p.curve == CURVE_BEZIER)
        {
            envelopes
                .iter_mut()
                .flat_map(|e| &mut e.points)
                .for_each(|p| p.bezier = Default::default());
        }
        envelopes
    }
}

fn read_cell(kind: TilesKind, t: &[u8]) -> Cell {
    match kind {
        TilesKind::Tele | TilesKind::Tune => Cell {
            number: t[0],
            index: t[1],
            ..Default::default()
        },
        TilesKind::Speedup => Cell {
            number: t[0],
            extra: t[1],
            index: t[2],
            flags: t[3],
            angle: i16::from_le_bytes([t[4], t[5]]),
        },
        TilesKind::Switch => Cell {
            number: t[0],
            index: t[1],
            flags: t[2],
            extra: t[3],
            angle: 0,
        },
        _ => Cell {
            index: t[0],
            flags: t[1],
            number: t[2],
            extra: t[3],
            angle: 0,
        },
    }
}

/// Files refer to objects by their index.
fn at(ids: &[Id], index: i32) -> Option<Id> {
    ids.get(usize::try_from(index).ok()?).copied()
}
