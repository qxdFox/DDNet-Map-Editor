//! What has to be done to turn one map into another.

use crate::Op;
use ddmap::*;

/// From this many tiles on, a layer is sent as a whole.
const MAX_CELLS: usize = 200_000;

struct Diff {
    map: Map,
    ops: Vec<Op>,
}

/// The edits that turn `from` into `to`, two states of the same map. Only what is different is
/// touched, so others can go on with the rest meanwhile.
pub fn diff(from: &Map, to: &Map) -> Vec<Op> {
    let mut diff = Diff {
        map: from.clone(),
        ops: vec![],
    };
    diff.files(to);
    diff.envelopes(to);
    diff.settings(to);
    diff.groups(to);
    diff.ops
}

impl Diff {
    fn add(&mut self, op: Op) {
        if op.apply(&mut self.map).is_some() {
            self.ops.push(op);
        }
    }

    fn files(&mut self, to: &Map) {
        let images: Vec<Id> = self.map.images.iter().map(|i| i.id).collect();
        for (i, id) in images.iter().enumerate() {
            // They cannot be moved.
            let gone = to.images.iter().all(|t| t.id != *id);
            let moved = to.images.get(i).is_none_or(|t| t.id != *id);
            if gone || moved {
                self.add(Op::RemoveImage(*id));
            }
        }
        for (i, image) in to.images.iter().enumerate() {
            let new = Box::new(image.clone());
            match self.map.images.iter().find(|c| c.id == image.id) {
                Some(current) if current == image => {}
                Some(_) => self.add(Op::SetImage(new)),
                None => self.add(Op::InsertImage {
                    index: i as u32,
                    image: new,
                }),
            }
        }
        let sounds: Vec<Id> = self.map.sounds.iter().map(|s| s.id).collect();
        for (i, id) in sounds.iter().enumerate() {
            if to.sounds.get(i).is_none_or(|t| t.id != *id) {
                self.add(Op::RemoveSound(*id));
            }
        }
        for (i, sound) in to.sounds.iter().enumerate() {
            let new = Box::new(sound.clone());
            match self.map.sounds.iter().find(|c| c.id == sound.id) {
                Some(current) if current == sound => {}
                Some(_) => self.add(Op::SetSound(new)),
                None => self.add(Op::InsertSound {
                    index: i as u32,
                    sound: new,
                }),
            }
        }
    }

    fn envelopes(&mut self, to: &Map) {
        for envelope in self.map.envelopes.clone() {
            let target = to.envelope(envelope.id);
            // The number of channels cannot change.
            if target.is_none_or(|t| t.channels != envelope.channels) {
                self.add(Op::RemoveEnvelope(envelope.id));
            }
        }
        for (i, envelope) in to.envelopes.iter().enumerate() {
            let (index, new) = (i as u32, Box::new(envelope.clone()));
            let position = |map: &Map| map.envelopes.iter().position(|e| e.id == envelope.id);
            let Some(current) = position(&self.map) else {
                self.add(Op::InsertEnvelope {
                    index,
                    envelope: new,
                });
                continue;
            };
            if self.map.envelopes[current] != *envelope {
                self.add(Op::SetEnvelope(new));
            }
            if current != i {
                self.add(Op::MoveEnvelope {
                    envelope: envelope.id,
                    index,
                });
            }
        }
    }

    fn settings(&mut self, to: &Map) {
        if self.map.info != to.info {
            self.add(Op::SetInfo(Box::new(to.info.clone())));
        }
        for setting in self.map.settings.clone() {
            if to.settings.iter().all(|t| t.id != setting.id) {
                self.add(Op::RemoveSetting(setting.id));
            }
        }
        for (i, setting) in to.settings.iter().enumerate() {
            let (index, new) = (i as u32, setting.clone());
            let position = self.map.settings.iter().position(|s| s.id == setting.id);
            let Some(current) = position else {
                self.add(Op::InsertSetting {
                    index,
                    setting: new,
                });
                continue;
            };
            if self.map.settings[current] != *setting {
                self.add(Op::SetSetting(new));
            }
            if current != i {
                self.add(Op::MoveSetting {
                    setting: setting.id,
                    index,
                });
            }
        }
    }

    fn groups(&mut self, to: &Map) {
        let groups: Vec<Id> = self.map.groups.iter().map(|g| g.id).collect();
        for id in groups {
            if to.groups.iter().all(|t| t.id != id) {
                self.add(Op::RemoveGroup(id));
            }
        }
        let layers: Vec<Id> = self.map.layers().map(|l| l.id).collect();
        for id in layers {
            if to.layer(id).is_none() {
                self.add(Op::RemoveLayer(id));
            }
        }
        for (g, group) in to.groups.iter().enumerate() {
            let index = g as u32;
            match self.map.groups.iter().position(|c| c.id == group.id) {
                None => self.add(Op::InsertGroup {
                    index,
                    group: Box::new(Group {
                        id: group.id,
                        props: group.props.clone(),
                        layers: vec![],
                    }),
                }),
                Some(current) => {
                    if self.map.groups[current].props != group.props {
                        self.add(Op::SetGroupProps {
                            group: group.id,
                            props: group.props.clone(),
                        });
                    }
                    if current != g {
                        self.add(Op::MoveGroup {
                            group: group.id,
                            index,
                        });
                    }
                }
            }
        }
        // New physics layers need the size of the others.
        for layer in to.layers() {
            let size = |l: &Layer| l.tiles().map(|t| (t.width, t.height));
            let current = self.map.layer(layer.id).and_then(size);
            if let (Some(current), Some((width, height))) = (current, size(layer)) {
                if current != (width, height) {
                    self.add(Op::Resize {
                        layer: layer.id,
                        width,
                        height,
                    });
                }
            }
        }
        for (g, group) in to.groups.iter().enumerate() {
            for (l, layer) in group.layers.iter().enumerate() {
                let index = l as u32;
                let Some(place) = self.map.locate(layer.id) else {
                    self.add(Op::InsertLayer {
                        group: group.id,
                        index,
                        layer: Box::new(layer.clone()),
                    });
                    continue;
                };
                if place != (g, l) {
                    self.add(Op::MoveLayer {
                        layer: layer.id,
                        group: group.id,
                        index,
                    });
                }
                self.layer(layer);
            }
        }
    }

    fn layer(&mut self, to: &Layer) {
        let layer = to.id;
        let Some(current) = self.map.layer(layer).cloned() else {
            return;
        };
        if current.props != to.props {
            let props = to.props.clone();
            self.add(Op::SetLayerProps { layer, props });
        }
        match (&current.content, &to.content) {
            (LayerContent::Tiles(old), LayerContent::Tiles(new)) => {
                let cells = old.changes(new).unwrap_or_default();
                if cells.len() > MAX_CELLS {
                    self.add(Op::SetTiles(vec![(layer, new.clone())]));
                } else if !cells.is_empty() {
                    self.add(Op::SetCells { layer, cells });
                }
            }
            (LayerContent::Quads(old), LayerContent::Quads(new)) => {
                if old.iter().map(|q| q.id).eq(new.iter().map(|q| q.id)) {
                    let changed = old.iter().zip(new).filter(|(a, b)| a != b);
                    let quads: Vec<Quad> = changed.map(|(_, b)| *b).collect();
                    return self.add(Op::SetQuads { layer, quads });
                }
                let quads = old.iter().map(|q| q.id).collect();
                self.add(Op::RemoveQuads { layer, quads });
                let quads = (0..).zip(new.iter().copied()).collect();
                self.add(Op::InsertQuads { layer, quads });
            }
            (
                LayerContent::Sounds {
                    sound: old_sound,
                    sources: old,
                },
                LayerContent::Sounds {
                    sound,
                    sources: new,
                },
            ) => {
                if old_sound != sound {
                    let sound = *sound;
                    self.add(Op::SetLayerSound { layer, sound });
                }
                if old != new {
                    let sources = old.iter().map(|s| s.id).collect();
                    self.add(Op::RemoveSources { layer, sources });
                    let sources = (0..).zip(new.iter().copied()).collect();
                    self.add(Op::InsertSources { layer, sources });
                }
            }
            _ => {}
        }
    }
}
