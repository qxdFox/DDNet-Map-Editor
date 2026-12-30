use ddmap::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const MAX_QUADS: usize = 1 << 20;
const MAX_ENV_POINTS: usize = 1 << 16;
const MAX_SOURCES: usize = 1 << 16;
const MAX_SOUNDS: usize = 1 << 10;
const MAX_SETTINGS: usize = 1 << 16;
const MAX_TEXT: usize = 1 << 16;

/// A single edit of the map. Objects are addressed by id, tiles by position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Op {
    SetCells {
        layer: Id,
        cells: Vec<(u16, u16, Cell)>,
    },
    /// Physics layers always share one size, so resizing one of them resizes all.
    Resize {
        layer: Id,
        width: u32,
        height: u32,
    },
    /// Replaces the whole content of tile layers; this is what undoes a resize.
    SetTiles(Vec<(Id, Tiles)>),
    SetLayerProps {
        layer: Id,
        props: LayerProps,
    },
    SetGroupProps {
        group: Id,
        props: GroupProps,
    },
    InsertLayer {
        group: Id,
        index: u32,
        layer: Box<Layer>,
    },
    RemoveLayer(Id),
    MoveLayer {
        layer: Id,
        group: Id,
        index: u32,
    },
    InsertGroup {
        index: u32,
        group: Box<Group>,
    },
    RemoveGroup(Id),
    MoveGroup {
        group: Id,
        index: u32,
    },
    InsertImage {
        index: u32,
        image: Box<Image>,
    },
    RemoveImage(Id),
    /// Replaces the image with the same id.
    SetImage(Box<Image>),
    /// Changes an image without sending its pixels.
    SetImageProps {
        image: Id,
        name: String,
        external: bool,
    },
    /// Replaces quads by those with the same id. Quads that are gone are skipped.
    SetQuads {
        layer: Id,
        quads: Vec<Quad>,
    },
    /// Adds quads with the index that each has afterwards, in ascending order.
    InsertQuads {
        layer: Id,
        quads: Vec<(u32, Quad)>,
    },
    RemoveQuads {
        layer: Id,
        quads: Vec<Id>,
    },
    /// Changes when a quad is drawn.
    MoveQuad {
        layer: Id,
        quad: Id,
        index: u32,
    },
    /// Which sound the sources of a layer play
    SetLayerSound {
        layer: Id,
        sound: Option<Id>,
    },
    /// Replaces the source with the same id.
    SetSource {
        layer: Id,
        source: SoundSource,
    },
    /// Adds sources with the index that each has afterwards, in ascending order.
    InsertSources {
        layer: Id,
        sources: Vec<(u32, SoundSource)>,
    },
    RemoveSources {
        layer: Id,
        sources: Vec<Id>,
    },
    InsertSound {
        index: u32,
        sound: Box<Sound>,
    },
    RemoveSound(Id),
    /// Replaces the sound with the same id.
    SetSound(Box<Sound>),
    /// Changes the name without sending the sound.
    RenameSound {
        sound: Id,
        name: String,
    },
    InsertEnvelope {
        index: u32,
        envelope: Box<Envelope>,
    },
    RemoveEnvelope(Id),
    MoveEnvelope {
        envelope: Id,
        index: u32,
    },
    /// Replaces the envelope with the same id. The number of channels cannot change.
    SetEnvelope(Box<Envelope>),
    SetInfo(Box<Info>),
    InsertSetting {
        index: u32,
        setting: Setting,
    },
    RemoveSetting(Id),
    MoveSetting {
        setting: Id,
        index: u32,
    },
    /// Replaces the command of the setting with the same id.
    SetSetting(Setting),
}

fn valid_size(width: u32, height: u32) -> bool {
    (1..=MAX_LAYER_DIMENSION).contains(&width)
        && (1..=MAX_LAYER_DIMENSION).contains(&height)
        && width as u64 * height as u64 <= MAX_LAYER_TILES
}

fn valid_tiles(t: &Tiles) -> bool {
    valid_size(t.width, t.height)
}

fn valid_content(content: &LayerContent) -> bool {
    match content {
        LayerContent::Tiles(tiles) => valid_tiles(tiles),
        LayerContent::Quads(quads) => {
            let ids: HashSet<Id> = quads.iter().map(|q| q.id).collect();
            quads.len() <= MAX_QUADS && ids.len() == quads.len()
        }
        LayerContent::Sounds { sources, .. } => {
            let ids: HashSet<Id> = sources.iter().map(|s| s.id).collect();
            sources.len() <= MAX_SOURCES && ids.len() == sources.len()
        }
    }
}

fn valid_envelope(envelope: &Envelope) -> bool {
    let points = &envelope.points;
    matches!(envelope.channels, 1 | 3 | 4)
        && points.len() <= MAX_ENV_POINTS
        && points.windows(2).all(|p| p[0].time <= p[1].time)
}

/// Texts end with a zero in the file.
fn valid_text(text: &[u8]) -> bool {
    text.len() <= MAX_TEXT && !text.contains(&0)
}

fn valid_image(image: &Image) -> bool {
    let size = image.width as u64 * image.height as u64 * 4;
    let pixels = image.pixels.as_ref();
    pixels.is_none_or(|p| p.len() as u64 == size) && valid_text(image.name.as_bytes())
}

fn quads_mut(map: &mut Map, layer: Id) -> Option<&mut Vec<Quad>> {
    match &mut map.layer_mut(layer)?.content {
        LayerContent::Quads(quads) => Some(quads),
        _ => None,
    }
}

fn sources_mut(map: &mut Map, layer: Id) -> Option<&mut Vec<SoundSource>> {
    match &mut map.layer_mut(layer)?.content {
        LayerContent::Sounds { sources, .. } => Some(sources),
        _ => None,
    }
}

fn valid_sound(sound: &Sound) -> bool {
    valid_text(sound.name.as_bytes())
}

/// Inserts items at the indices that they have afterwards, if that is possible.
fn insert_items<T: Copy>(
    current: &mut Vec<T>,
    items: &[(u32, T)],
    max: usize,
    id: impl Fn(&T) -> Id,
) -> bool {
    let mut ids: HashSet<Id> = current.iter().map(&id).collect();
    let count = current.len() + items.len();
    if items.is_empty() || count > max || !items.iter().all(|(_, item)| ids.insert(id(item))) {
        return false;
    }
    let mut rest = std::mem::take(current).into_iter();
    current.reserve(count);
    for (index, item) in items {
        let before = (*index as usize).saturating_sub(current.len());
        current.extend(rest.by_ref().take(before));
        current.push(*item);
    }
    current.extend(rest);
    true
}

/// The ids of those inserted items that are still the same
fn unchanged<T: PartialEq>(current: &[T], items: &[(u32, T)], id: impl Fn(&T) -> Id) -> Vec<Id> {
    let inserted: HashMap<Id, &T> = items.iter().map(|(_, item)| (id(item), item)).collect();
    let same = current.iter().filter(|c| inserted.get(&id(c)) == Some(c));
    same.map(&id).collect()
}

/// Removes items and returns them with their indices.
fn remove_items<T: Copy>(
    current: &mut Vec<T>,
    items: &[Id],
    id: impl Fn(&T) -> Id,
) -> Vec<(u32, T)> {
    let ids: HashSet<Id> = items.iter().copied().collect();
    let mut old = vec![];
    let mut index = 0;
    current.retain(|item| {
        let remove = ids.contains(&id(item));
        if remove {
            old.push((index, *item));
        }
        index += 1;
        !remove
    });
    old
}

fn physics(layer: &Layer) -> Option<&Tiles> {
    layer.tiles().filter(|t| t.kind.is_physics())
}

fn is_game(layer: &Layer) -> bool {
    layer.tiles().is_some_and(|t| t.kind == TilesKind::Game)
}

fn id_taken(map: &Map, id: Id) -> bool {
    map.layer(id).is_some()
        || map.groups.iter().any(|g| g.id == id)
        || map.images.iter().any(|i| i.id == id)
        || map.sounds.iter().any(|s| s.id == id)
        || map.envelope(id).is_some()
        || map.sounds.iter().any(|s| s.id == id)
        || map.settings.iter().any(|s| s.id == id)
}

impl Op {
    /// Applies the operation and returns its inverse. Returns `None`, leaving the map untouched,
    /// if it is not possible, for example because someone else has removed the target.
    ///
    /// The outcome must depend on nothing but the map and the operation: in coop, everyone
    /// applies the same operations on their own. Operations can come from the network, so
    /// nothing in them may be trusted.
    pub fn apply(&self, map: &mut Map) -> Option<Op> {
        match self {
            Op::SetCells { layer, cells } => {
                let LayerContent::Tiles(tiles) = &mut map.layer_mut(*layer)?.content else {
                    return None;
                };
                let mut old = tiles.set_many(cells);
                // Reversed, so that a tile that was set twice gets back its first value.
                old.reverse();
                Some(Op::SetCells {
                    layer: *layer,
                    cells: old,
                })
            }
            Op::Resize {
                layer,
                width,
                height,
            } => {
                if !valid_size(*width, *height) {
                    return None;
                }
                let all_physics = map.layer(*layer)?.tiles()?.kind.is_physics();
                let mut old = vec![];
                for l in map.groups.iter_mut().flat_map(|g| &mut g.layers) {
                    let LayerContent::Tiles(tiles) = &mut l.content else {
                        continue;
                    };
                    if l.id == *layer || (all_physics && tiles.kind.is_physics()) {
                        let resized = tiles.resized(*width, *height);
                        old.push((l.id, std::mem::replace(tiles, resized)));
                    }
                }
                Some(Op::SetTiles(old))
            }
            Op::SetTiles(new) => {
                for (i, (id, tiles)) in new.iter().enumerate() {
                    let same_kind = map.layer(*id)?.tiles()?.kind == tiles.kind;
                    if !same_kind
                        || !valid_tiles(tiles)
                        || new[..i].iter().any(|(other, _)| other == id)
                    {
                        return None;
                    }
                }
                // The shared size of the physics layers has to survive this.
                let mut sizes = map.layers().filter_map(|l| {
                    let current = physics(l)?;
                    let tiles = new
                        .iter()
                        .find(|(id, _)| *id == l.id)
                        .map_or(current, |(_, t)| t);
                    Some((tiles.width, tiles.height))
                });
                let first = sizes.next();
                let mismatch = sizes.any(|s| Some(s) != first);
                drop(sizes);
                if mismatch {
                    return None;
                }
                let old = new
                    .iter()
                    .filter_map(|(id, tiles)| match &mut map.layer_mut(*id)?.content {
                        LayerContent::Tiles(current) => {
                            Some((*id, std::mem::replace(current, tiles.clone())))
                        }
                        _ => None,
                    })
                    .collect();
                Some(Op::SetTiles(old))
            }
            Op::SetLayerProps { layer, props } => {
                let old = std::mem::replace(&mut map.layer_mut(*layer)?.props, props.clone());
                Some(Op::SetLayerProps {
                    layer: *layer,
                    props: old,
                })
            }
            Op::SetGroupProps { group, props } => {
                let target = map.groups.iter_mut().find(|g| g.id == *group)?;
                let old = std::mem::replace(&mut target.props, props.clone());
                Some(Op::SetGroupProps {
                    group: *group,
                    props: old,
                })
            }
            Op::InsertLayer {
                group,
                index,
                layer,
            } => {
                let g = map.groups.iter().position(|g| g.id == *group)?;
                if id_taken(map, layer.id) || !valid_content(&layer.content) {
                    return None;
                }
                if let Some(new) = physics(layer) {
                    let game = map.physics_layer(TilesKind::Game)?.tiles()?;
                    let fits = (new.width, new.height) == (game.width, game.height);
                    let in_game_group = map.game_group()?.id == *group;
                    if !fits || !in_game_group || map.physics_layer(new.kind).is_some() {
                        return None;
                    }
                }
                let layers = &mut map.groups[g].layers;
                layers.insert((*index as usize).min(layers.len()), (**layer).clone());
                Some(Op::RemoveLayer(layer.id))
            }
            Op::RemoveLayer(id) => {
                let (g, l) = map.locate(*id)?;
                if is_game(&map.groups[g].layers[l]) {
                    return None;
                }
                let layer = Box::new(map.groups[g].layers.remove(l));
                Some(Op::InsertLayer {
                    group: map.groups[g].id,
                    index: l as u32,
                    layer,
                })
            }
            Op::MoveLayer {
                layer,
                group,
                index,
            } => {
                let (g, l) = map.locate(*layer)?;
                let target = map.groups.iter().position(|g| g.id == *group)?;
                if g != target && physics(&map.groups[g].layers[l]).is_some() {
                    return None;
                }
                let moved = map.groups[g].layers.remove(l);
                let layers = &mut map.groups[target].layers;
                layers.insert((*index as usize).min(layers.len()), moved);
                Some(Op::MoveLayer {
                    layer: *layer,
                    group: map.groups[g].id,
                    index: l as u32,
                })
            }
            Op::InsertGroup { index, group } => {
                let mut ids = vec![group.id];
                for layer in &group.layers {
                    let valid = physics(layer).is_none() && valid_content(&layer.content);
                    if !valid || ids.contains(&layer.id) {
                        return None;
                    }
                    ids.push(layer.id);
                }
                if ids.iter().any(|id| id_taken(map, *id)) {
                    return None;
                }
                map.groups
                    .insert((*index as usize).min(map.groups.len()), (**group).clone());
                Some(Op::RemoveGroup(group.id))
            }
            Op::RemoveGroup(id) => {
                let index = map.groups.iter().position(|g| g.id == *id)?;
                if map.groups[index].layers.iter().any(is_game) {
                    return None;
                }
                let group = Box::new(map.groups.remove(index));
                Some(Op::InsertGroup {
                    index: index as u32,
                    group,
                })
            }
            Op::MoveGroup { group, index } => {
                let from = map.groups.iter().position(|g| g.id == *group)?;
                let moved = map.groups.remove(from);
                map.groups
                    .insert((*index as usize).min(map.groups.len()), moved);
                Some(Op::MoveGroup {
                    group: *group,
                    index: from as u32,
                })
            }
            Op::InsertImage { index, image } => {
                if !valid_image(image) || map.images.len() >= MAX_IMAGES || id_taken(map, image.id)
                {
                    return None;
                }
                map.images
                    .insert((*index as usize).min(map.images.len()), (**image).clone());
                Some(Op::RemoveImage(image.id))
            }
            Op::SetImage(image) => {
                let current = map.images.iter_mut().find(|i| i.id == image.id)?;
                if !valid_image(image) {
                    return None;
                }
                let old = std::mem::replace(current, (**image).clone());
                Some(Op::SetImage(Box::new(old)))
            }
            Op::SetImageProps {
                image: id,
                name,
                external,
            } => {
                let image = map.images.iter_mut().find(|i| i.id == *id)?;
                if !valid_text(name.as_bytes()) {
                    return None;
                }
                Some(Op::SetImageProps {
                    image: *id,
                    name: std::mem::replace(&mut image.name, name.clone()),
                    external: std::mem::replace(&mut image.external, *external),
                })
            }
            Op::RemoveImage(id) => {
                let index = map.images.iter().position(|i| i.id == *id)?;
                let image = Box::new(map.images.remove(index));
                Some(Op::InsertImage {
                    index: index as u32,
                    image,
                })
            }
            Op::SetQuads { layer, quads } => {
                let current = quads_mut(map, *layer)?;
                let new: HashMap<Id, &Quad> = quads.iter().map(|q| (q.id, q)).collect();
                let mut old = vec![];
                for quad in current {
                    if let Some(new) = new.get(&quad.id) {
                        old.push(std::mem::replace(quad, **new));
                    }
                }
                (!old.is_empty()).then_some(Op::SetQuads {
                    layer: *layer,
                    quads: old,
                })
            }
            Op::InsertQuads { layer, quads } => {
                let current = quads_mut(map, *layer)?;
                insert_items(current, quads, MAX_QUADS, |q| q.id).then(|| Op::RemoveQuads {
                    layer: *layer,
                    quads: quads.iter().map(|(_, q)| q.id).collect(),
                })
            }
            Op::RemoveQuads { layer, quads } => {
                let old = remove_items(quads_mut(map, *layer)?, quads, |q| q.id);
                (!old.is_empty()).then_some(Op::InsertQuads {
                    layer: *layer,
                    quads: old,
                })
            }
            Op::SetLayerSound { layer, sound } => match &mut map.layer_mut(*layer)?.content {
                LayerContent::Sounds { sound: current, .. } => Some(Op::SetLayerSound {
                    layer: *layer,
                    sound: std::mem::replace(current, *sound),
                }),
                _ => None,
            },
            Op::SetSource { layer, source } => {
                let mut sources = sources_mut(map, *layer)?.iter_mut();
                let current = sources.find(|s| s.id == source.id)?;
                Some(Op::SetSource {
                    layer: *layer,
                    source: std::mem::replace(current, *source),
                })
            }
            Op::InsertSources { layer, sources } => {
                let current = sources_mut(map, *layer)?;
                insert_items(current, sources, MAX_SOURCES, |s| s.id).then(|| Op::RemoveSources {
                    layer: *layer,
                    sources: sources.iter().map(|(_, s)| s.id).collect(),
                })
            }
            Op::RemoveSources { layer, sources } => {
                let old = remove_items(sources_mut(map, *layer)?, sources, |s| s.id);
                (!old.is_empty()).then_some(Op::InsertSources {
                    layer: *layer,
                    sources: old,
                })
            }
            Op::InsertSound { index, sound } => {
                let full = map.sounds.len() >= MAX_SOUNDS;
                if full || !valid_sound(sound) || id_taken(map, sound.id) {
                    return None;
                }
                let index = (*index as usize).min(map.sounds.len());
                map.sounds.insert(index, (**sound).clone());
                Some(Op::RemoveSound(sound.id))
            }
            Op::RemoveSound(id) => {
                let index = map.sounds.iter().position(|s| s.id == *id)?;
                Some(Op::InsertSound {
                    index: index as u32,
                    sound: Box::new(map.sounds.remove(index)),
                })
            }
            Op::SetSound(sound) => {
                let current = map.sounds.iter_mut().find(|s| s.id == sound.id)?;
                if !valid_sound(sound) {
                    return None;
                }
                let old = std::mem::replace(current, (**sound).clone());
                Some(Op::SetSound(Box::new(old)))
            }
            Op::RenameSound { sound: id, name } => {
                let sound = map.sounds.iter_mut().find(|s| s.id == *id)?;
                valid_text(name.as_bytes()).then(|| Op::RenameSound {
                    sound: *id,
                    name: std::mem::replace(&mut sound.name, name.clone()),
                })
            }
            Op::MoveQuad { layer, quad, index } => {
                let current = quads_mut(map, *layer)?;
                let from = current.iter().position(|q| q.id == *quad)?;
                let moved = current.remove(from);
                current.insert((*index as usize).min(current.len()), moved);
                Some(Op::MoveQuad {
                    layer: *layer,
                    quad: *quad,
                    index: from as u32,
                })
            }
            Op::InsertEnvelope { index, envelope } => {
                if !valid_envelope(envelope) || id_taken(map, envelope.id) {
                    return None;
                }
                let index = (*index as usize).min(map.envelopes.len());
                map.envelopes.insert(index, (**envelope).clone());
                Some(Op::RemoveEnvelope(envelope.id))
            }
            Op::RemoveEnvelope(id) => {
                let index = map.envelopes.iter().position(|e| e.id == *id)?;
                let envelope = Box::new(map.envelopes.remove(index));
                Some(Op::InsertEnvelope {
                    index: index as u32,
                    envelope,
                })
            }
            Op::MoveEnvelope { envelope, index } => {
                let from = map.envelopes.iter().position(|e| e.id == *envelope)?;
                let moved = map.envelopes.remove(from);
                let index = (*index as usize).min(map.envelopes.len());
                map.envelopes.insert(index, moved);
                Some(Op::MoveEnvelope {
                    envelope: *envelope,
                    index: from as u32,
                })
            }
            Op::SetEnvelope(envelope) => {
                let current = map.envelopes.iter_mut().find(|e| e.id == envelope.id)?;
                if !valid_envelope(envelope) || envelope.channels != current.channels {
                    return None;
                }
                let old = std::mem::replace(current, (**envelope).clone());
                Some(Op::SetEnvelope(Box::new(old)))
            }
            Op::SetInfo(info) => {
                let texts = [&info.author, &info.version, &info.credits, &info.license];
                if !texts.iter().all(|t| valid_text(t)) {
                    return None;
                }
                let old = std::mem::replace(&mut map.info, (**info).clone());
                Some(Op::SetInfo(Box::new(old)))
            }
            Op::InsertSetting { index, setting } => {
                let full = map.settings.len() >= MAX_SETTINGS;
                if full || !valid_text(&setting.command) || id_taken(map, setting.id) {
                    return None;
                }
                let index = (*index as usize).min(map.settings.len());
                map.settings.insert(index, setting.clone());
                Some(Op::RemoveSetting(setting.id))
            }
            Op::RemoveSetting(id) => {
                let index = map.settings.iter().position(|s| s.id == *id)?;
                Some(Op::InsertSetting {
                    index: index as u32,
                    setting: map.settings.remove(index),
                })
            }
            Op::MoveSetting { setting, index } => {
                let from = map.settings.iter().position(|s| s.id == *setting)?;
                let moved = map.settings.remove(from);
                let index = (*index as usize).min(map.settings.len());
                map.settings.insert(index, moved);
                Some(Op::MoveSetting {
                    setting: *setting,
                    index: from as u32,
                })
            }
            Op::SetSetting(setting) => {
                let current = map.settings.iter_mut().find(|s| s.id == setting.id)?;
                if !valid_text(&setting.command) {
                    return None;
                }
                let old = std::mem::replace(current, setting.clone());
                Some(Op::SetSetting(old))
            }
        }
    }

    /// Reduces the undoing of `self` to what nobody has changed since. `inverse` is what
    /// applying `self` returned.
    pub(crate) fn guarded_inverse(&self, inverse: &Op, map: &Map) -> Option<Op> {
        match (self, inverse) {
            (Op::SetCells { layer, cells }, Op::SetCells { cells: old, .. }) => {
                let tiles = map.layer(*layer)?.tiles()?;
                let written: HashMap<_, _> = cells.iter().map(|(x, y, c)| ((*x, *y), *c)).collect();
                let cells: Vec<_> = old
                    .iter()
                    .filter(|(x, y, _)| {
                        tiles.get(*x as i32, *y as i32) == written.get(&(*x, *y)).copied()
                    })
                    .copied()
                    .collect();
                (!cells.is_empty()).then_some(Op::SetCells {
                    layer: *layer,
                    cells,
                })
            }
            (Op::Resize { .. } | Op::SetTiles(_), Op::SetTiles(old)) => {
                let mut result = vec![];
                for (id, old) in old {
                    let Some(current) = map.layer(*id).and_then(Layer::tiles) else {
                        continue;
                    };
                    let written = match self {
                        Op::Resize { width, height, .. } => &old.resized(*width, *height),
                        Op::SetTiles(new) => &new.iter().find(|(new, _)| new == id)?.1,
                        _ => return None,
                    };
                    let mut tiles = old.clone();
                    // Somebody else may have resized it again.
                    if !tiles.take_changes(written, current) {
                        return None;
                    }
                    result.push((*id, tiles));
                }
                (!result.is_empty()).then_some(Op::SetTiles(result))
            }
            // What others have worked on stays.
            (Op::InsertLayer { layer, .. }, _) => {
                (map.layer(layer.id)? == &**layer).then(|| inverse.clone())
            }
            (Op::InsertGroup { group, .. }, _) => {
                map.groups.contains(group).then(|| inverse.clone())
            }
            (Op::InsertQuads { layer, quads }, _) => {
                let LayerContent::Quads(current) = &map.layer(*layer)?.content else {
                    return None;
                };
                let quads = unchanged(current, quads, |q| q.id);
                (!quads.is_empty()).then_some(Op::RemoveQuads {
                    layer: *layer,
                    quads,
                })
            }
            (Op::InsertSources { layer, sources }, _) => {
                let LayerContent::Sounds {
                    sources: current, ..
                } = &map.layer(*layer)?.content
                else {
                    return None;
                };
                let sources = unchanged(current, sources, |s| s.id);
                (!sources.is_empty()).then_some(Op::RemoveSources {
                    layer: *layer,
                    sources,
                })
            }
            (Op::InsertEnvelope { envelope, .. }, _) => {
                (map.envelope(envelope.id)? == &**envelope).then(|| inverse.clone())
            }
            (Op::InsertImage { image, .. }, _) => {
                map.images.contains(image).then(|| inverse.clone())
            }
            (Op::InsertSound { sound, .. }, _) => {
                map.sounds.contains(sound).then(|| inverse.clone())
            }
            (Op::InsertSetting { setting, .. }, _) => {
                map.settings.contains(setting).then(|| inverse.clone())
            }
            (Op::SetLayerProps { layer, props }, _) => {
                (map.layer(*layer)?.props == *props).then(|| inverse.clone())
            }
            (Op::SetGroupProps { group, props }, _) => {
                (map.groups.iter().find(|g| g.id == *group)?.props == *props)
                    .then(|| inverse.clone())
            }
            (Op::SetQuads { layer, quads }, Op::SetQuads { quads: old, .. }) => {
                let LayerContent::Quads(current) = &map.layer(*layer)?.content else {
                    return None;
                };
                let written: HashMap<Id, &Quad> = quads.iter().map(|q| (q.id, q)).collect();
                let unchanged = current.iter().filter(|q| written.get(&q.id) == Some(q));
                let unchanged: HashSet<Id> = unchanged.map(|q| q.id).collect();
                let quads = old.iter().filter(|q| unchanged.contains(&q.id));
                let quads: Vec<Quad> = quads.copied().collect();
                (!quads.is_empty()).then_some(Op::SetQuads {
                    layer: *layer,
                    quads,
                })
            }
            (Op::SetEnvelope(envelope), _) => {
                (map.envelope(envelope.id)? == &**envelope).then(|| inverse.clone())
            }
            (Op::SetImage(image), _) => map.images.contains(image).then(|| inverse.clone()),
            (
                Op::SetImageProps {
                    image,
                    name,
                    external,
                },
                _,
            ) => {
                let same = |i: &Image| i.name == *name && i.external == *external;
                let current = map.images.iter().find(|i| i.id == *image)?;
                same(current).then(|| inverse.clone())
            }
            (Op::SetSound(sound), _) => map.sounds.contains(sound).then(|| inverse.clone()),
            (Op::RenameSound { sound, name }, _) => {
                let current = map.sounds.iter().find(|s| s.id == *sound)?;
                (current.name == *name).then(|| inverse.clone())
            }
            (Op::SetSource { layer, source }, _) => match &map.layer(*layer)?.content {
                LayerContent::Sounds { sources, .. } => {
                    sources.contains(source).then(|| inverse.clone())
                }
                _ => None,
            },
            (Op::SetLayerSound { layer, sound }, _) => match &map.layer(*layer)?.content {
                LayerContent::Sounds { sound: current, .. } => {
                    (current == sound).then(|| inverse.clone())
                }
                _ => None,
            },
            (Op::SetInfo(info), _) => (map.info == **info).then(|| inverse.clone()),
            (Op::SetSetting(setting), _) => map.settings.contains(setting).then(|| inverse.clone()),
            _ => Some(inverse.clone()),
        }
    }

    /// Whether `next` replaces everything that this has set, so that only `next` matters.
    pub(crate) fn is_replaced_by(&self, next: &Op) -> bool {
        match (self, next) {
            (Op::SetLayerProps { layer: a, .. }, Op::SetLayerProps { layer: b, .. }) => a == b,
            (Op::SetGroupProps { group: a, .. }, Op::SetGroupProps { group: b, .. }) => a == b,
            (Op::SetEnvelope(a), Op::SetEnvelope(b)) => a.id == b.id,
            (Op::RenameSound { sound: a, .. }, Op::RenameSound { sound: b, .. }) => a == b,
            (
                Op::SetSource { layer: a, source },
                Op::SetSource {
                    layer: b,
                    source: next,
                },
            ) => a == b && source.id == next.id,
            (Op::SetImageProps { image: a, .. }, Op::SetImageProps { image: b, .. }) => a == b,
            (
                Op::SetQuads { layer: a, quads },
                Op::SetQuads {
                    layer: b,
                    quads: next,
                },
            ) => a == b && quads.iter().map(|q| q.id).eq(next.iter().map(|q| q.id)),
            _ => false,
        }
    }
}
