//! How much space the parts of a map take up in its file.

use crate::datafile::{Datafile, compressed_size};
use crate::save::{Indices, add_layer};
use crate::*;
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

/// Sizes in bytes. Together they are exactly the size of the file that saving makes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileSizes {
    pub images: Vec<(Id, usize)>,
    pub sounds: Vec<(Id, usize)>,
    pub layers: Vec<(Id, usize)>,
    pub envelopes: usize,
    /// The map details and the server settings
    pub info: usize,
    /// The groups and what every file has
    pub other: usize,
}

impl FileSizes {
    pub fn total(&self) -> usize {
        let lists = [&self.images, &self.sounds, &self.layers];
        let parts: usize = lists.into_iter().flatten().map(|p| p.1).sum();
        parts + self.envelopes + self.info + self.other
    }
}

/// The sizes of images and sounds. They take long to compress but rarely change.
#[derive(Default)]
pub struct KnownSizes(Mutex<HashMap<usize, Known>>);

/// Some data and its size in a file
type Known = (Weak<Vec<u8>>, usize);

impl KnownSizes {
    /// The size of some data in a file, if it was needed before
    pub fn get(&self, data: &Arc<Vec<u8>>) -> Option<usize> {
        let known = self.0.lock().unwrap_or_else(|e| e.into_inner());
        // The reference keeps others from getting the same address.
        known.get(&(Arc::as_ptr(data) as usize)).map(|k| k.1)
    }

    fn measure(&self, data: &Arc<Vec<u8>>) {
        if self.get(data).is_none() {
            let entry = (Arc::downgrade(data), compressed_size(data));
            let mut known = self.0.lock().unwrap_or_else(|e| e.into_inner());
            known.insert(Arc::as_ptr(data) as usize, entry);
        }
    }

    /// Gets to know all images and sounds of a map, and forgets those that are gone.
    pub fn measure_files(&self, map: &Map) {
        let mut known = self.0.lock().unwrap_or_else(|e| e.into_inner());
        known.retain(|_, k| k.0.strong_count() > 0);
        drop(known);
        let embedded = map.images.iter().filter(|i| !i.external);
        let images = embedded.filter_map(|i| i.pixels.as_ref());
        let mut files: Vec<_> = images.chain(map.sounds.iter().map(|s| &s.data)).collect();
        // The biggest first, so that no thread has to wait for one of them in the end
        files.sort_by_key(|f| std::cmp::Reverse(f.len()));
        files
            .into_par_iter()
            .by_uniform_blocks(1)
            .for_each(|f| self.measure(f));
    }
}

impl Map {
    /// Takes about as long as saving the map.
    pub fn file_sizes(&self, known: &KnownSizes) -> FileSizes {
        known.measure_files(self);
        let indices = Indices::new(self);
        let layers: Vec<&Layer> = self.layers().collect();
        let mut layers = layers
            .into_par_iter()
            .by_uniform_blocks(1)
            .map(|layer| {
                let mut file = Datafile::measuring();
                let item = self.layer_item(layer, &indices, &mut file);
                (item, file)
            })
            .collect::<Vec<_>>()
            .into_iter();

        let mut file = Datafile::measuring();
        let mut before = 0;
        // What was added since the last time
        let mut added = |file: &Datafile| {
            let size = file.measured_size();
            size - std::mem::replace(&mut before, size)
        };
        let add = |file: &mut Datafile, data: &Arc<Vec<u8>>| {
            file.add_measured(known.get(data).unwrap_or_else(|| compressed_size(data)))
        };
        let mut sizes = FileSizes::default();
        file.add_item(crate::save::ITEM_VERSION, 0, vec![1]);
        sizes.other += added(&file);
        self.add_info(&mut file);
        sizes.info = added(&file);
        for (i, image) in self.images.iter().enumerate() {
            image.add_to(i, &mut file, &add);
            sizes.images.push((image.id, added(&file)));
        }
        for (i, sound) in self.sounds.iter().enumerate() {
            sound.add_to(i, &mut file, &add);
            sizes.sounds.push((sound.id, added(&file)));
        }
        for (g, group) in self.groups.iter().enumerate() {
            group.add_to(g, sizes.layers.len(), &mut file);
            sizes.other += added(&file);
            for ((l, layer), (item, data)) in group.layers.iter().enumerate().zip(&mut layers) {
                file.append_measured(data);
                add_layer(layer, [g, l, sizes.layers.len()], item, &mut file);
                sizes.layers.push((layer.id, added(&file)));
            }
        }
        self.add_envelopes(&mut file);
        sizes.envelopes = added(&file);
        sizes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_add_up_to_the_file() {
        let mut map = Map::default_map();
        let pixels = |seed: u32| Some(Arc::new((0..4096).map(|i| (i * seed) as u8).collect()));
        let image = |id, external| Image {
            id: Id(id),
            name: format!("image {id}"),
            width: 32,
            height: 32,
            external,
            pixels: pixels(id as u32),
        };
        map.images = vec![image(100, false), image(101, true), image(102, false)];
        let sound = |id, data| Sound {
            id: Id(id),
            name: "sound".into(),
            external: false,
            data: Arc::new(data),
        };
        map.sounds = vec![sound(110, vec![7; 5000]), sound(111, vec![])];
        map.settings.push(Setting {
            id: Id(120),
            command: b"sv_test 1".to_vec(),
        });
        map.envelopes.push(Envelope {
            id: Id(130),
            name: "fade".into(),
            channels: 4,
            synchronized: true,
            points: vec![EnvPoint {
                curve: CURVE_BEZIER,
                ..Default::default()
            }],
        });
        for layer in map.groups.iter_mut().flat_map(|g| &mut g.layers) {
            layer.props.automapper = Some(Automapper {
                config: 0,
                seed: 1,
                flags: 0,
            });
        }
        let known = KnownSizes::default();
        let sizes = map.file_sizes(&known);
        assert_eq!(sizes.total(), map.write().unwrap().len());
        assert_eq!(sizes.layers.len(), map.layers().count());
        // An external image is only a name.
        assert!(sizes.images[1].1 < 100 && sizes.images[0].1 > 100);
        assert_eq!(map.file_sizes(&known), sizes);

        // Only what is still in the map is remembered.
        assert_eq!(known.0.lock().unwrap().len(), 4);
        map.images.clear();
        known.measure_files(&map);
        assert_eq!(known.0.lock().unwrap().len(), 2);
    }
}
