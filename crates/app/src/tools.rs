//! The Tools menu: things that work on the whole map or create a lot at once.

use crate::app::Editor;
use crate::assets::{self, Pixels};
use crate::quad_tools::QuadArt;
use crate::widgets::checkbox;
use ddmap::*;
use eframe::egui::{DragValue, Grid, Key, Modal, TextEdit, Ui};
use session::Op;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

/// From how many quads or tiles on it asks whether that is really wanted
const MANY_QUADS: u64 = 100_000;
const MANY_TILES: u64 = 10_000;
/// Tiles of the tileset in one direction, and their size in pixels
const TILESET: usize = 16;
const TILE_PIXELS: usize = 64;

/// A window of a tool that waits for an answer.
pub enum Dialog {
    Goto([f32; 2]),
    QuadArt(QuadArt, Pixels, String),
    TileArt(TileArt, String),
    RemoveEnvelopes(Vec<Id>),
    Details([String; 4]),
    /// Images, of which one may still be used
    RemoveImages(Vec<Id>),
    /// Which of these files to load for an image
    ImportImage(Id, Vec<PathBuf>),
    /// Sounds, of which some are still used
    RemoveSounds(Vec<Id>),
    /// Whether to start writing on a layer, and at which tile
    TextMode(Id, [i32; 2]),
    ImportSound(Id, Vec<PathBuf>),
}

/// The texts of the map details, with the bytes that DDNet has room for
const DETAILS: [(&str, usize); 4] = [
    ("Author", 31),
    ("Version", 15),
    ("Credits", 127),
    ("License", 31),
];

fn details(info: &mut Info) -> [&mut Vec<u8>; 4] {
    [
        &mut info.author,
        &mut info.version,
        &mut info.credits,
        &mut info.license,
    ]
}

/// An image as tile layers, whose tilesets consist of tiles with one color each.
pub struct TileArt {
    size: [u32; 2],
    layers: Vec<(Vec<u8>, Vec<Cell>)>,
}

impl TileArt {
    fn new(image: &Pixels) -> Self {
        let pixels = || image.data.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]);
        let mut colors: BTreeMap<[u8; 4], usize> = BTreeMap::new();
        colors.extend(pixels().filter(|p| p[3] > 0).map(|p| (p, 0)));
        // The first tile of a tileset is always empty.
        const PER_SET: usize = TILESET * TILESET - 1;
        colors.values_mut().enumerate().for_each(|(i, v)| *v = i);
        let all: Vec<[u8; 4]> = colors.keys().copied().collect();
        let sets = all.chunks(PER_SET).enumerate().map(|(set, colors_of_set)| {
            let width = TILESET * TILE_PIXELS;
            let mut tileset = vec![0; width * width * 4];
            for (i, color) in colors_of_set.iter().enumerate() {
                let (x, y) = ((i + 1) % TILESET, (i + 1) / TILESET);
                for row in y * TILE_PIXELS..(y + 1) * TILE_PIXELS {
                    let start = (row * width + x * TILE_PIXELS) * 4;
                    let row = &mut tileset[start..start + TILE_PIXELS * 4];
                    row.chunks_exact_mut(4)
                        .for_each(|p| p.copy_from_slice(color));
                }
            }
            let cell = |pixel| {
                let index = colors.get(&pixel).copied();
                let here = index.filter(|i| i / PER_SET == set);
                Cell {
                    index: here.map_or(0, |i| (i % PER_SET + 1) as u8),
                    ..Default::default()
                }
            };
            (tileset, pixels().map(cell).collect())
        });
        Self {
            size: [image.width, image.height],
            layers: sets.collect(),
        }
    }
}

/// The part of a name that fits into a map file
fn short(name: &str) -> String {
    cut(name, 11)
}

/// The part of a text that has at most this many bytes
pub fn cut(text: &str, bytes: usize) -> String {
    let fits = text
        .char_indices()
        .take_while(|(i, c)| i + c.len_utf8() <= bytes);
    fits.map(|(_, c)| c).collect()
}

fn ask_to_remove(what: &str, number: usize, used: usize) -> String {
    match (number, used) {
        (1, 1) => format!("This {what} is still used by a layer. Remove it anyway?"),
        (_, 0) => format!("Remove {number} unused {what}s from this map?"),
        _ => format!("Layers still use {used} of these {number} {what}s. Remove them anyway?"),
    }
}

fn border([width, height]: [u32; 2]) -> impl Iterator<Item = [u32; 2]> {
    let edge = |v: u32, size: u32| v < 2 || v + 2 >= size;
    (0..height).flat_map(move |y| {
        (0..width).filter_map(move |x| (edge(x, width) || edge(y, height)).then_some([x, y]))
    })
}

impl Editor {
    pub fn tools_menu(&mut self, ui: &mut Ui) {
        if ui.button("Place border").clicked() {
            self.place_border();
        }
        if ui.button("Go to position").clicked() {
            self.ask_for_position();
        }
        if ui.button("Remove unused envelopes").clicked() {
            self.ask_to_remove_envelopes();
        }
        if ui.button("Remove unused images").clicked() {
            self.ask_to_remove_images();
        }
        if ui.button("Check map").clicked() {
            self.show_map_check();
        }
        ui.separator();
        if ui.button("Add tile art").clicked() {
            self.choose_art(false);
        }
        if ui.button("Add quad art").clicked() {
            self.choose_art(true);
        }
    }

    pub fn ask_for_position(&mut self) {
        let position = self.doc.camera.position;
        self.dialog = Some(Dialog::Goto(position.map(|v| (v / 32.0).floor())));
    }

    pub fn ask_to_remove_envelopes(&mut self) {
        let unused = self.unused_envelopes();
        match unused.is_empty() {
            true => self.notify("All envelopes are used.".into()),
            false => self.dialog = Some(Dialog::RemoveEnvelopes(unused)),
        }
    }

    pub fn ask_to_remove_images(&mut self) {
        let unused = self.unused_images();
        match unused.is_empty() {
            true => self.notify("All images are used.".into()),
            false => self.dialog = Some(Dialog::RemoveImages(unused)),
        }
    }

    pub fn show_map_details(&mut self) {
        let mut info = self.doc.session.map().info.clone();
        let texts = details(&mut info).map(|t| String::from_utf8_lossy(t).into_owned());
        self.dialog = Some(Dialog::Details(texts));
    }

    fn change_details(&mut self, texts: [String; 4]) {
        let mut info = self.doc.session.map().info.clone();
        for ((old, new), (_, limit)) in details(&mut info).into_iter().zip(texts).zip(DETAILS) {
            // Old maps have other encodings, which stay as they are.
            if String::from_utf8_lossy(old) != new {
                *old = cut(&new, limit).into_bytes();
            }
        }
        if info != self.doc.session.map().info {
            let op = Op::SetInfo(Box::new(info));
            self.doc.session.edit("Change map details", op);
        }
    }

    /// Unhookable or solid tiles at the edges of the layer, depending on its type
    pub fn place_border(&mut self) {
        let tiles = self.selected_layer().and_then(|l| Some((l.id, l.tiles()?)));
        let tiles = tiles.filter(|(_, t)| matches!(t.kind, TilesKind::Tiles | TilesKind::Game));
        let Some((layer, tiles)) = tiles else {
            return self.notify("Select a tile layer or the game layer to place a border.".into());
        };
        let cell = Cell {
            index: 1,
            ..Default::default()
        };
        let cells = border([tiles.width, tiles.height]);
        let cells = cells.map(|[x, y]| (x as u16, y as u16, cell)).collect();
        self.doc
            .session
            .edit("Place border", Op::SetCells { layer, cells });
    }

    pub fn choose_art(&mut self, quads: bool) {
        let Some(path) = assets::choose_file("PNG images", &["png"], "mapres") else {
            return;
        };
        let name = path.file_stem().unwrap_or_default();
        let name = name.to_string_lossy().into_owned();
        let image = std::fs::read(&path).map_err(|e| e.to_string());
        let image = match image.and_then(|bytes| assets::decode_png(&bytes)) {
            Ok(image) => image,
            Err(e) => return self.notify(format!("Could not load the image: {e}")),
        };
        if quads {
            self.dialog = Some(Dialog::QuadArt(QuadArt::default(), image, name));
            return;
        }
        let allowed = 2..=MAX_LAYER_DIMENSION;
        let tiles = image.width as u64 * image.height as u64;
        if !allowed.contains(&image.width)
            || !allowed.contains(&image.height)
            || tiles > MAX_LAYER_TILES
        {
            return self.notify(
                "Tile art needs an image of at least 2x2 pixels that fits into a tile layer."
                    .into(),
            );
        }
        let art = TileArt::new(&image);
        if self.doc.session.map().images.len() + art.layers.len() > MAX_IMAGES {
            let text = "The image has too many colors: every 255 of them need an image in the map.";
            return self.notify(format!("{text} A map can have at most {MAX_IMAGES}."));
        }
        if tiles > MANY_TILES || art.layers.len() > 1 {
            self.dialog = Some(Dialog::TileArt(art, name));
        } else {
            self.add_tile_art(art, &name);
        }
    }

    fn add_group(&mut self, label: &str, group: Group) {
        self.doc.selected = group.layers.first().map(|l| l.id).or(self.doc.selected);
        let index = self.doc.session.map().groups.len() as u32;
        let group = Box::new(group);
        if !self
            .doc
            .session
            .edit(label, Op::InsertGroup { index, group })
        {
            self.notify(format!("{label}: this is too much for one map"));
        }
    }

    fn add_tile_art(&mut self, art: TileArt, name: &str) {
        self.doc.session.begin_group("Add tile art");
        let mut group = Group {
            id: self.doc.session.new_id(),
            props: GroupProps {
                name: short(name),
                ..Default::default()
            },
            layers: vec![],
        };
        for (i, (pixels, cells)) in art.layers.into_iter().enumerate() {
            let size = (TILESET * TILE_PIXELS) as u32;
            let image = Image {
                id: self.doc.session.new_id(),
                name: format!("{name} {}", i + 1),
                width: size,
                height: size,
                external: false,
                pixels: Some(Arc::new(pixels)),
            };
            group.layers.push(Layer {
                id: self.doc.session.new_id(),
                props: LayerProps {
                    name: short(name),
                    image: Some(image.id),
                    ..Default::default()
                },
                content: LayerContent::Tiles(Tiles::from_fn(
                    TilesKind::Tiles,
                    art.size[0],
                    art.size[1],
                    |x, y| cells[(y * art.size[0] + x) as usize],
                )),
            });
            let index = self.doc.session.map().images.len() as u32;
            let image = Box::new(image);
            self.doc
                .session
                .edit("Add image", Op::InsertImage { index, image });
        }
        self.add_group("Add tile art", group);
        self.doc.session.end_group();
    }

    fn add_quad_art(&mut self, art: QuadArt, image: &Pixels, name: &str) {
        let session = &mut self.doc.session;
        let quads = art.create(image, || session.new_id());
        let [width, height] = art.world_size(image);
        let layer = Layer {
            id: session.new_id(),
            props: LayerProps {
                name: short(name),
                flags: 1,
                ..Default::default()
            },
            content: LayerContent::Quads(quads),
        };
        let group = Group {
            id: session.new_id(),
            props: GroupProps {
                name: short(name),
                clipping: true,
                clip: [-1, -1, width + 2, height + 2],
                ..Default::default()
            },
            layers: vec![layer],
        };
        self.add_group("Add quad art", group);
    }

    pub fn show_dialog(&mut self) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let (mut confirm, mut cancel, mut import) = (false, false, false);
        Modal::new("tool".into()).show(&self.ctx, |ui| {
            let action = match &mut dialog {
                Dialog::Goto(position) => {
                    ui.horizontal(|ui| {
                        for (value, name) in position.iter_mut().zip(["X", "Y"]) {
                            ui.label(name);
                            ui.add(DragValue::new(value).speed(0.2));
                        }
                    });
                    "Go"
                }
                Dialog::QuadArt(art, image, _) => {
                    ui.label("Configure quad art");
                    Grid::new("quad art").num_columns(2).show(ui, |ui| {
                        for (name, value) in [
                            ("Image pixelsize", &mut art.image_pixel),
                            ("Quad pixelsize", &mut art.quad_pixel),
                        ] {
                            ui.label(name);
                            ui.add(DragValue::new(value).range(1..=1024).speed(0.05));
                            ui.end_row();
                        }
                        for (name, value) in [
                            ("Optimize", &mut art.optimize),
                            ("Centralize", &mut art.centralize),
                        ] {
                            ui.label(name);
                            checkbox(ui, value, "");
                            ui.end_row();
                        }
                    });
                    let count = art.max_quads(image);
                    if count > MANY_QUADS {
                        ui.label(format!("This can add up to {count} quads."));
                        ui.label("So many of them are slow in the game.");
                    }
                    "Add"
                }
                Dialog::TileArt(art, _) => {
                    let ([w, h], sets) = (art.size, art.layers.len());
                    ui.label(format!("This adds {w}x{h} tiles in {sets} layers."));
                    ui.label(format!("Its colors need {sets} new images in the map."));
                    "Add"
                }
                Dialog::RemoveEnvelopes(envelopes) => {
                    let count = envelopes.len();
                    ui.label(format!("Remove {count} unused envelopes from this map?"));
                    "Remove"
                }
                Dialog::RemoveImages(images) => {
                    let used = images.iter().filter(|i| self.is_image_used(**i)).count();
                    ui.label(ask_to_remove("image", images.len(), used));
                    "Remove"
                }
                Dialog::TextMode(..) => {
                    ui.label("Enable text mode? Pressing letters and numbers on your keyboard will place tiles.");
                    "Enable"
                }
                Dialog::RemoveSounds(sounds) => {
                    let used = sounds.iter().filter(|s| self.is_sound_used(**s)).count();
                    ui.label(ask_to_remove("sound", sounds.len(), used));
                    "Remove"
                }
                Dialog::ImportImage(_, files) | Dialog::ImportSound(_, files) => {
                    ui.label("Select the wanted file:");
                    let mut chosen = None;
                    for (i, file) in files.iter().enumerate() {
                        if ui.button(file.display().to_string()).clicked() {
                            chosen = Some(i);
                        }
                    }
                    if let Some(chosen) = chosen {
                        files.swap(0, chosen);
                        import = true;
                    }
                    ""
                }
                Dialog::Details(texts) => {
                    ui.label("Map details");
                    Grid::new("details").num_columns(2).show(ui, |ui| {
                        for (text, (name, limit)) in texts.iter_mut().zip(DETAILS) {
                            ui.label(name);
                            let edit = TextEdit::singleline(text).char_limit(limit);
                            ui.add_sized([200.0, 14.0], edit);
                            ui.end_row();
                        }
                    });
                    "Confirm"
                }
            };
            ui.horizontal(|ui| {
                confirm = import
                    || !action.is_empty()
                        && (ui.button(action).clicked() || ui.input(|i| i.key_pressed(Key::Enter)));
                cancel = ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
            });
        });
        match dialog {
            _ if cancel => {}
            Dialog::Goto(position) if confirm => {
                self.doc.camera.shift = [0.0; 2];
                self.doc.camera.position = position.map(|v| (v + 0.5) * 32.0);
            }
            Dialog::QuadArt(art, image, name) if confirm => self.add_quad_art(art, &image, &name),
            Dialog::TileArt(art, name) if confirm => self.add_tile_art(art, &name),
            Dialog::RemoveEnvelopes(envelopes) if confirm => {
                self.doc.session.begin_group("Remove unused envelopes");
                for id in envelopes {
                    let op = Op::RemoveEnvelope(id);
                    self.doc.session.edit("Delete envelope", op);
                }
                self.doc.session.end_group();
            }
            Dialog::RemoveImages(images) if confirm => self.remove_images(&images),
            Dialog::RemoveSounds(sounds) if confirm => self.remove_sounds(&sounds),
            Dialog::TextMode(layer, at) if confirm => self.write_on(layer, at),
            Dialog::ImportSound(sound, mut files) if confirm => {
                self.import_sound(sound, files.swap_remove(0));
            }
            Dialog::ImportImage(image, mut files) if confirm => {
                self.import_image(image, files.swap_remove(0));
            }
            Dialog::Details(texts) if confirm => self.change_details(texts),
            dialog => self.dialog = Some(dialog),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_art_has_the_colors_of_the_image() {
        let (width, height) = (20u32, 15u32);
        let pixel = |i: u32| [i as u8, (i >> 8) as u8, 7, if i == 5 { 0 } else { 255 }];
        let data = (0..width * height).flat_map(pixel).collect();
        let image = Pixels {
            width,
            height,
            data,
        };
        let art = TileArt::new(&image);
        // 299 colors, as one pixel is transparent
        assert_eq!(art.layers.len(), 2);
        for i in 0..(width * height) as usize {
            let cells = art.layers.iter().map(|(set, cells)| (set, cells[i].index));
            let shown: Vec<_> = cells.filter(|(_, index)| *index != 0).collect();
            if i == 5 {
                assert!(shown.is_empty());
                continue;
            }
            let [(set, index)] = shown[..] else {
                panic!("pixel {i} is on several layers");
            };
            let index = index as usize;
            let (x, y) = (index % 16 * 64 + 63, index / 16 * 64 + 63);
            let at = (y * 1024 + x) * 4;
            assert_eq!(set[at..at + 4], pixel(i as u32));
        }
    }

    #[test]
    fn borders_are_two_tiles_wide() {
        assert_eq!(border([10, 8]).count(), 10 * 8 - 6 * 4);
        assert_eq!(border([3, 2]).count(), 6);
        assert!(border([10, 8]).all(|[x, y]| !(2..8).contains(&x) || !(2..6).contains(&y)));
    }

    #[test]
    fn names_are_cut_between_characters() {
        assert_eq!(short("a long image name"), "a long imag");
        assert_eq!(short("ääääää"), "äääää");
    }
}
