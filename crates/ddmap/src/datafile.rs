//! The datafile container: typed integer items plus zlib-compressed data blobs.

use crate::{Error, err};
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::io::{Read, Write};

/// Item type that maps UUIDs to the item types used for them in this file.
const ITEMTYPE_EX: u16 = 0xffff;
const HEADER_SIZE: usize = 36;
/// Header fields before this offset are not counted in the header's size fields.
const SIZE_OFFSET: usize = 16;
/// Upper bound for one decompressed blob, so a crafted file cannot exhaust memory.
const MAX_DATA_SIZE: usize = 1 << 30;

pub type Uuid = [u8; 16];

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: u16,
    pub data: Vec<i32>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Datafile {
    items: BTreeMap<u16, Vec<Item>>,
    pub data: Vec<Vec<u8>>,
    /// The compressed size of all data, if only that is of interest
    measured: Option<usize>,
}

fn uuid_to_ints(uuid: &Uuid) -> Vec<i32> {
    uuid.chunks_exact(4)
        .map(|c| i32::from_be_bytes(c.try_into().unwrap()))
        .collect()
}

/// As small as possible, like DDNet's `map_optimize`. With the default level, which DDNet's editor
/// uses, big maps get about a tenth bigger.
fn compress<W: Write>(data: &[u8], out: W) -> std::io::Result<W> {
    let mut encoder = flate2::write::ZlibEncoder::new(out, flate2::Compression::best());
    encoder.write_all(data)?;
    encoder.finish()
}

/// How much space data takes up in a file
pub fn compressed_size(data: &[u8]) -> usize {
    struct Count(usize);
    impl Write for Count {
        fn write(&mut self, part: &[u8]) -> std::io::Result<usize> {
            self.0 += part.len();
            Ok(part.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    compress(data, Count(0)).map_or(0, |count| count.0)
}

impl Datafile {
    pub fn items(&self, item_type: u16) -> &[Item] {
        self.items.get(&item_type).map_or(&[], Vec::as_slice)
    }

    pub fn items_by_uuid(&self, uuid: &Uuid) -> &[Item] {
        let wanted = uuid_to_ints(uuid);
        self.items(ITEMTYPE_EX)
            .iter()
            .find(|item| item.data.get(..4) == Some(&wanted[..]))
            .map_or(&[], |item| self.items(item.id))
    }

    pub fn add_item(&mut self, item_type: u16, id: usize, data: Vec<i32>) {
        self.items.entry(item_type).or_default().push(Item {
            id: id as u16,
            data,
        });
    }

    pub fn add_item_by_uuid(&mut self, uuid: &Uuid, id: usize, data: Vec<i32>) {
        let wanted = uuid_to_ints(uuid);
        let known = self.items(ITEMTYPE_EX);
        let item_type = match known.iter().find(|item| item.data == wanted) {
            Some(item) => item.id,
            None => {
                let item_type = ITEMTYPE_EX - 1 - known.len() as u16;
                self.add_item(ITEMTYPE_EX, item_type as usize, wanted);
                item_type
            }
        };
        self.add_item(item_type, id, data);
    }

    /// Only for its size: keeps nothing of the data but how much space it takes up.
    pub fn measuring() -> Self {
        Self {
            measured: Some(0),
            ..Self::default()
        }
    }

    pub fn add_data(&mut self, data: Vec<u8>) -> i32 {
        if self.measured.is_some() {
            return self.add_measured(compressed_size(&data));
        }
        self.data.push(data);
        self.data.len() as i32 - 1
    }

    pub fn add_measured(&mut self, size: usize) -> i32 {
        *self.measured.get_or_insert(0) += size;
        self.data.push(vec![]);
        self.data.len() as i32 - 1
    }

    /// Adds the data of another file that is measured.
    pub fn append_measured(&mut self, other: Self) {
        *self.measured.get_or_insert(0) += other.measured.unwrap_or(0);
        self.data.extend(other.data);
    }

    fn num_items(&self) -> usize {
        self.items.values().map(Vec::len).sum()
    }

    fn item_size(&self) -> usize {
        let items = self.items.values().flatten();
        items.map(|i| 8 + i.data.len() * 4).sum()
    }

    /// The size of everything before the data
    fn head_size(&self) -> usize {
        let tables = self.items.len() * 12 + self.num_items() * 4 + self.data.len() * 8;
        HEADER_SIZE + tables + self.item_size()
    }

    /// The size of the whole file, if it is measured
    pub fn measured_size(&self) -> usize {
        self.head_size() + self.measured.unwrap_or(0)
    }

    pub fn parse(file: &[u8]) -> Result<Self, Error> {
        if file.len() < HEADER_SIZE || !matches!(&file[..4], b"DATA" | b"ATAD") {
            return err("Not a map file (wrong signature)");
        }
        let int = |offset: usize| -> Result<i32, Error> {
            match file.get(offset..offset + 4) {
                Some(bytes) => Ok(i32::from_le_bytes(bytes.try_into().unwrap())),
                None => err("Map file is truncated"),
            }
        };
        let size = |offset: usize| -> Result<usize, Error> {
            usize::try_from(int(offset)?).map_err(|_| Error("Map file has a negative size".into()))
        };
        let version = int(4)?;
        if version != 3 && version != 4 {
            return err(format!("Unsupported map container version {version}"));
        }
        let (num_types, num_items, num_data) = (size(16)?, size(20)?, size(24)?);
        let (item_size, data_size) = (size(28)?, size(32)?);

        // The header's own size fields were written incorrectly by old versions, so derive
        // everything from the counts and check that against the real file size instead.
        let types_at = HEADER_SIZE;
        let item_offsets_at = types_at + num_types * 12;
        let data_offsets_at = item_offsets_at + num_items * 4;
        let data_sizes_at = data_offsets_at + num_data * 4;
        let items_at = data_sizes_at + if version == 4 { num_data * 4 } else { 0 };
        let data_at = items_at + item_size;
        if data_at + data_size > file.len() {
            return err("Map file is truncated");
        }

        let mut items = BTreeMap::<u16, Vec<Item>>::new();
        for index in 0..num_items {
            let at = items_at + size(item_offsets_at + index * 4)?;
            let type_and_id = int(at)? as u32;
            let len = size(at + 4)?;
            if at + 8 + len > data_at {
                return err("Map item is out of bounds");
            }
            let data = file[at + 8..at + 8 + len]
                .chunks_exact(4)
                .map(|c| i32::from_le_bytes(c.try_into().unwrap()))
                .collect();
            items
                .entry((type_and_id >> 16) as u16)
                .or_default()
                .push(Item {
                    id: type_and_id as u16,
                    data,
                });
        }

        let mut blobs = Vec::with_capacity(num_data);
        for index in 0..num_data {
            let start = size(data_offsets_at + index * 4)?;
            let end = if index + 1 < num_data {
                size(data_offsets_at + index * 4 + 4)?
            } else {
                data_size
            };
            if start > end || end > data_size {
                return err("Map data is out of bounds");
            }
            let uncompressed = if version == 4 {
                Some(size(data_sizes_at + index * 4)?)
            } else {
                None
            };
            blobs.push((&file[data_at + start..data_at + end], uncompressed));
        }
        // Decompression dominates loading time and every blob is independent.
        let data = blobs
            .into_par_iter()
            .map(|(raw, uncompressed)| {
                let Some(expected) = uncompressed else {
                    return Ok(raw.to_vec());
                };
                if expected > MAX_DATA_SIZE {
                    return err("Map data is too large");
                }
                let mut out = Vec::new();
                flate2::read::ZlibDecoder::new(raw)
                    .take(expected as u64)
                    .read_to_end(&mut out)
                    .map_err(|e| Error(format!("Map data is corrupt: {e}")))?;
                if out.len() != expected {
                    return err("Map data is shorter than declared");
                }
                Ok(out)
            })
            .collect::<Result<Vec<_>, Error>>()?;
        Ok(Self {
            items,
            data,
            measured: None,
        })
    }

    pub fn write(&self) -> Result<Vec<u8>, Error> {
        let compressed: Vec<Vec<u8>> = self
            .data
            .par_iter()
            // Some are much bigger than others.
            .with_max_len(1)
            .map(|data| compress(data, Vec::new()))
            .collect::<Result<_, _>>()
            .map_err(|e| Error(format!("Compression failed: {e}")))?;

        let (num_items, item_size) = (self.num_items(), self.item_size());
        let data_size: usize = compressed.iter().map(Vec::len).sum();
        let swap_len = self.head_size();
        let file_size = swap_len + data_size;
        if file_size > i32::MAX as usize {
            return err("Map is too large to be saved");
        }

        let mut out = Vec::with_capacity(file_size);
        out.extend(b"DATA");
        let mut int = |value: usize| out.extend((value as u32).to_le_bytes());
        for value in [
            4,
            file_size - SIZE_OFFSET,
            swap_len - SIZE_OFFSET,
            self.items.len(),
            num_items,
            self.data.len(),
            item_size,
            data_size,
        ] {
            int(value);
        }
        let mut start = 0;
        for (item_type, items) in &self.items {
            int(*item_type as usize);
            int(start);
            int(items.len());
            start += items.len();
        }
        let mut offset = 0;
        for item in self.items.values().flatten() {
            int(offset);
            offset += 8 + item.data.len() * 4;
        }
        let mut offset = 0;
        for data in &compressed {
            int(offset);
            offset += data.len();
        }
        for data in &self.data {
            int(data.len());
        }
        for (item_type, items) in &self.items {
            for item in items {
                int((*item_type as usize) << 16 | item.id as usize);
                int(item.data.len() * 4);
                for value in &item.data {
                    int(*value as u32 as usize);
                }
            }
        }
        for data in &compressed {
            out.extend(data);
        }
        Ok(out)
    }
}
