//! The list of images, their options, and preparing images for a map.

use crate::app::{Editor, Mode};
use crate::assets::{self, Pixels};
use crate::envelope_panel::checker;
use crate::list_search::matches;
use crate::panels::popup;
use crate::tools::{Dialog, cut};
use crate::widgets::*;
use ddmap::*;
use eframe::egui::{
    Align2, Color32, ColorImage, Id as UiId, Rect, TextEdit, TextureHandle, Ui, pos2, vec2,
};
use session::Op;
use std::path::PathBuf;
use std::sync::Arc;

/// Images that every client has, also very old ones, so maps only contain their names
const STANDARD: [&str; 28] = [
    "bg_cloud1",
    "bg_cloud2",
    "bg_cloud3",
    "desert_doodads",
    "desert_main",
    "desert_mountains",
    "desert_mountains2",
    "desert_sun",
    "generic_deathtiles",
    "generic_unhookable",
    "grass_doodads",
    "grass_main",
    "jungle_background",
    "jungle_deathtiles",
    "jungle_doodads",
    "jungle_main",
    "jungle_midground",
    "jungle_unhookables",
    "moon",
    "mountains",
    "snow",
    "stars",
    "sun",
    "winter_doodads",
    "winter_main",
    "winter_mountains",
    "winter_mountains2",
    "winter_mountains3",
];

/// The longest name of an image or a sound
pub const MAX_NAME: usize = 127;
/// The size of images for tiles has to be a multiple of this.
const TILES: u32 = 16;
/// Pixels with less alpha are not visible.
const VISIBLE: u8 = 10;

pub fn is_standard(name: &str) -> bool {
    STANDARD.contains(&name)
}

pub fn fits_tiles(image: &Image) -> bool {
    image.width % TILES == 0 && image.height % TILES == 0
}

/// How something in the list looks, with the colors of DDNet
pub fn list_look(selected: bool, used: bool, should_be_embedded: bool) -> Look {
    match (selected, used) {
        (true, true) => Look::Selected,
        (false, true) if should_be_embedded => Look::Color(Color32::from_rgb(220, 0, 0)),
        (false, true) => Look::Normal,
        (true, false) => Look::Color(Color32::from_rgb(170, 0, 170)),
        (false, false) => Look::Color(Color32::from_rgb(30, 30, 170)),
    }
}

/// Gives invisible pixels next to visible ones the same color, as they are blended with each
/// other when an image is scaled. The same as in DDNet, so that images get the same content.
fn dilate(image: &mut Pixels) {
    let (w, h) = (image.width as usize, image.height as usize);
    let mut colors = image.data.clone();
    let mut open: Vec<usize> = (0..w * h)
        .filter(|i| colors[i * 4 + 3] <= VISIBLE)
        .collect();
    for _ in 0..11 {
        let color = |i: usize| {
            let (x, y) = (i % w, i / w);
            let around = [
                (y > 0).then(|| i - w),
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y + 1 < h).then(|| i + w),
            ];
            let mut visible = around.into_iter().flatten();
            let from = visible.find(|n| colors[n * 4 + 3] > VISIBLE)? * 4;
            Some((i, [colors[from], colors[from + 1], colors[from + 2]]))
        };
        let found: Vec<_> = open.iter().filter_map(|i| color(*i)).collect();
        if found.is_empty() {
            break;
        }
        for (i, color) in found {
            colors[i * 4..i * 4 + 3].copy_from_slice(&color);
            colors[i * 4 + 3] = 255;
        }
        open.retain(|i| colors[i * 4 + 3] <= VISIBLE);
    }
    for (pixel, color) in image.data.chunks_exact_mut(4).zip(colors.chunks_exact(4)) {
        // Only colors that were found are different.
        if pixel[3] == 0 {
            pixel[..3].copy_from_slice(&color[..3]);
        }
    }
}

/// An image as it is stored in maps
fn create(id: Id, name: String, mut pixels: Pixels) -> Image {
    dilate(&mut pixels);
    Image {
        id,
        external: is_standard(&name),
        name: cut(&name, MAX_NAME),
        width: pixels.width,
        height: pixels.height,
        pixels: Some(Arc::new(pixels.data)),
    }
}

/// What was chosen in the options of an image
enum Action {
    Name(String),
    External(bool),
    Import,
    Replace,
    Remove,
    Export,
}

/// A button over the whole width that closes the popup
pub fn menu_item(ui: &mut Ui, text: &str, tooltip: &str) -> bool {
    let button = eframe::egui::Button::new(text);
    let response = ui.add_sized([ui.available_width(), 12.0], button);
    if response.hovered() {
        set_tooltip(ui.ctx(), tooltip);
    }
    if response.clicked() {
        ui.close();
    }
    response.clicked()
}

/// The entry of a list that is some steps after the selected one
pub fn step(ids: &[Id], selected: Option<Id>, step: i32) -> Option<Id> {
    let current = ids.iter().position(|i| Some(*i) == selected);
    let next = current.map_or(0, |c| c as i32 + step);
    let next = next.clamp(0, (ids.len() as i32 - 1).max(0)) as usize;
    ids.get(next).copied()
}

fn options(ui: &mut Ui, image: &Image) -> Option<Action> {
    let mut action = None;
    if !image.external {
        ui.horizontal(|ui| {
            ui.label("Name:");
            let mut name = image.name.clone();
            let edit = TextEdit::singleline(&mut name).char_limit(MAX_NAME);
            if ui.add(edit).changed() {
                action = Some(Action::Name(cut(&name, MAX_NAME)));
            }
        });
    }
    let mut item = |text, tooltip, then| {
        if menu_item(ui, text, tooltip) {
            action = Some(then);
        }
    };
    if image.external {
        let tooltip = "Embed the image into the map file.";
        item("Embed", tooltip, Action::External(false));
    } else if is_standard(&image.name) {
        let tooltip = "Remove the image from the map file.";
        item("Make external", tooltip, Action::External(true));
    }
    let tooltip = "Re-import the image from the mapres folder.";
    item("Re-import", tooltip, Action::Import);
    let tooltip = "Replace the image with a new one.";
    item("Replace", tooltip, Action::Replace);
    let tooltip = "Remove the image from the map.";
    item("Remove", tooltip, Action::Remove);
    if !image.external {
        let tooltip = "Export the image to a separate file.";
        item("Export", tooltip, Action::Export);
    }
    action
}

impl Editor {
    fn image(&self, id: Id) -> Option<&Image> {
        self.doc.session.map().images.iter().find(|i| i.id == id)
    }

    pub fn is_image_used(&self, id: Id) -> bool {
        let mut layers = self.doc.session.map().layers();
        layers.any(|l| l.props.image == Some(id))
    }

    /// The images in the order of the list: embedded ones first, then by name. Only those that
    /// the search finds.
    fn sorted_images(&self) -> Vec<&Image> {
        let filter = &self.doc.filters[Mode::Images as usize];
        let mut images: Vec<_> = self.doc.session.map().images.iter().collect();
        images.retain(|i| matches(&i.name, filter));
        images.sort_by(|a, b| (a.external, &a.name).cmp(&(b.external, &b.name)));
        images
    }

    /// Selects another image of the list.
    pub fn step_image(&mut self, step: i32) {
        let ids: Vec<Id> = self.sorted_images().iter().map(|i| i.id).collect();
        if let Some(next) = crate::images::step(&ids, self.doc.selected_image, step) {
            self.doc.selected_image = Some(next);
        }
    }

    pub fn show_images(&mut self, ui: &mut Ui) {
        const ROW: f32 = 12.0;
        ui.spacing_mut().item_spacing.y = 2.0;
        let width = ui.available_width();
        // Without copying any pixels
        let images: Vec<Image> = self.sorted_images().into_iter().cloned().collect();
        let mut action = None;
        let searching = !self.list_filter().is_empty();
        if searching && images.is_empty() {
            ui.vertical_centered(|ui| ui.label("Nothing found"));
        }
        for external in [false, true] {
            if searching && !images.iter().any(|i| i.external == external) {
                continue;
            }
            ui.vertical_centered(|ui| ui.label(if external { "External" } else { "Embedded" }));
            for image in images.iter().filter(|i| i.external == external) {
                let rect = ui.allocate_space(vec2(width, ROW)).1;
                if !self.reveal_selected && !is_row_needed(ui, rect) {
                    continue;
                }
                let used = self.is_image_used(image.id);
                let missing = external && !is_standard(&image.name);
                let selected = self.doc.selected_image == Some(image.id);
                let look = list_look(selected, used, missing);
                let tooltip = match (used, missing) {
                    (false, _) => "Select image. No layer uses it.",
                    (_, true) => "Select image. It should be embedded, as not everybody has it.",
                    _ => "Select image.",
                };
                if selected && self.reveal_selected {
                    ui.scroll_to_rect(rect, None);
                }
                let button = Button::new(&image.name, look, tooltip).margin(5.0);
                let response = button.show(ui, rect, ("image", image.id));
                if response.clicked() || response.secondary_clicked() {
                    self.doc.selected_image = Some(image.id);
                }
                popup(&response, true, 130.0, |ui| {
                    if let Some(chosen) = options(ui, image) {
                        action = Some((image, chosen));
                    }
                });
                response.on_hover_ui(|ui| preview(ui, image));
            }
            ui.add_space(4.0);
        }
        let rect = ui.allocate_space(vec2(width, ROW)).1;
        let button = Button::new("Add image", Look::Normal, "Load a PNG image into the map.");
        if button.show(ui, rect, "add").clicked() {
            self.clear_search(Mode::Images);
            self.add_image();
        }
        if let Some((image, action)) = action {
            self.change_image(image, action);
        }
    }

    fn change_image(&mut self, image: &Image, action: Action) {
        let props = |name: &str, external| Op::SetImageProps {
            image: image.id,
            name: name.into(),
            external,
        };
        match action {
            Action::Name(name) => {
                let op = props(&name, false);
                self.doc.session.edit("Rename image", op);
            }
            Action::External(true) => {
                let op = props(&image.name, true);
                self.doc.session.edit("Make image external", op);
            }
            Action::External(false) => {
                if image.pixels.is_none() {
                    let text = "The image cannot be embedded, as its file was not found.";
                    return self.notify(text.into());
                }
                let op = props(&image.name, false);
                self.doc.session.edit("Embed image", op);
            }
            Action::Import => {
                let mut files = assets::find_mapres(&format!("{}.png", image.name));
                match files.len() {
                    0 => {
                        let text = "There is no image '{}' in the mapres folder.";
                        self.notify(text.replace("{}", &image.name));
                    }
                    1 => self.import_image(image.id, files.remove(0)),
                    _ => self.dialog = Some(Dialog::ImportImage(image.id, files)),
                }
            }
            Action::Replace => {
                if let Some((name, pixels)) = self.choose_image(Some(image.id)) {
                    let new = create(image.id, name, pixels);
                    self.set_image("Replace image", new);
                }
            }
            Action::Remove => {
                let images = vec![image.id];
                match self.is_image_used(image.id) {
                    true => self.dialog = Some(Dialog::RemoveImages(images)),
                    false => self.remove_images(&images),
                }
            }
            Action::Export => {
                let Some(pixels) = &image.pixels else {
                    return self.notify("The image has no data that could be saved.".into());
                };
                let name = format!("{}.png", image.name);
                let Some(path) = assets::choose_target("PNG images", "png", &name) else {
                    return;
                };
                let (w, h) = (image.width, image.height);
                let color = image::ColorType::Rgba8;
                let format = image::ImageFormat::Png;
                let saved = image::save_buffer_with_format(&path, pixels, w, h, color, format);
                self.notify(match saved {
                    Ok(()) => format!("Saved '{}'", path.display()),
                    Err(e) => format!("Could not save '{}': {e}", path.display()),
                });
            }
        }
    }

    /// Loads the file of an image again. It stays embedded or external.
    pub fn import_image(&mut self, id: Id, path: PathBuf) {
        let Some(old) = self.image(id) else { return };
        let (name, external) = (old.name.clone(), old.external);
        match assets::load_pixels(&path) {
            Ok(pixels) => {
                let new = create(id, name, pixels);
                self.set_image("Re-import image", Image { external, ..new });
            }
            Err(e) => self.notify(format!("Could not load the image: {e}")),
        }
    }

    fn set_image(&mut self, label: &str, image: Image) {
        let on_tiles = |l: &Layer| l.props.image == Some(image.id) && l.tiles().is_some();
        let on_tiles = self.doc.session.map().layers().any(on_tiles);
        if on_tiles && !fits_tiles(&image) {
            return self.notify_unsuitable();
        }
        self.doc.session.edit(label, Op::SetImage(Box::new(image)));
    }

    pub fn notify_unsuitable(&mut self) {
        let text = "Images for tile layers need a width and height that are divisible by 16.";
        self.notify(text.into());
    }

    pub fn remove_images(&mut self, images: &[Id]) {
        self.doc.session.begin_group(match images.len() {
            1 => "Remove image",
            _ => "Remove unused images",
        });
        for id in images {
            self.doc.session.edit("Remove image", Op::RemoveImage(*id));
        }
        self.doc.session.end_group();
    }

    pub fn unused_images(&self) -> Vec<Id> {
        let ids = self.doc.session.map().images.iter().map(|i| i.id);
        ids.filter(|id| !self.is_image_used(*id)).collect()
    }

    /// Asks for an image whose name no other than `except` has.
    fn choose_image(&mut self, except: Option<Id>) -> Option<(String, Pixels)> {
        let path = assets::choose_file("PNG images", &["png"], "mapres")?;
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let mut images = self.doc.session.map().images.iter();
        if images.any(|i| i.name == name && Some(i.id) != except) {
            self.notify(format!("The map already has an image called '{name}'"));
            return None;
        }
        match assets::load_pixels(&path) {
            Ok(pixels) => Some((name.into_owned(), pixels)),
            Err(e) => {
                self.notify(format!("Could not load the image: {e}"));
                None
            }
        }
    }

    pub fn add_image(&mut self) {
        let Some((name, pixels)) = self.choose_image(None) else {
            return;
        };
        let image = Box::new(create(self.doc.session.new_id(), name, pixels));
        let (id, index) = (image.id, self.doc.session.map().images.len() as u32);
        let op = Op::InsertImage { index, image };
        match self.doc.session.edit("Add image", op) {
            true => self.doc.selected_image = Some(id),
            false => self.notify(format!("A map can have at most {MAX_IMAGES} images")),
        }
    }

    /// Shows the selected image in the place of the map. Returns whether there is one.
    pub fn show_selected_image(&mut self, ui: &mut Ui, area: Rect) -> bool {
        let selected = self.doc.selected_image.and_then(|id| self.image(id));
        // Edits that are still going on, such as rotating, need the map.
        if self.doc.session.is_editing() {
            return false;
        }
        let Some(image) = selected else { return false };
        checker(&ui.painter_at(area), area, 16.0, [150, 180]);
        match texture(ui, image, "shown") {
            Ok(texture) => {
                let area = area.shrink(10.0);
                let size = texture.size_vec2();
                let size = size * (area.size() / size).min_elem();
                let rect = Rect::from_min_size(area.min, size);
                let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter()
                    .image(texture.id(), rect, whole, Color32::WHITE);
            }
            Err(text) => {
                let font = eframe::egui::FontId::proportional(10.0);
                let color = Color32::WHITE;
                ui.painter()
                    .text(area.center(), Align2::CENTER_CENTER, text, font, color);
            }
        }
        true
    }
}

/// Uploads an image to show it in the interface. Every `purpose` keeps only its newest one.
fn texture(ui: &Ui, image: &Image, purpose: &str) -> Result<TextureHandle, &'static str> {
    let Some(pixels) = &image.pixels else {
        return Err("The image file was not found.");
    };
    let limit = ui.input(|i| i.max_texture_side) as u32;
    if !(1..=limit).contains(&image.width) || !(1..=limit).contains(&image.height) {
        return Err("The image is too big for the graphics card.");
    }
    type Cached = (Arc<Vec<u8>>, TextureHandle);
    let key = UiId::new(("image", purpose));
    if let Some((source, texture)) = ui.data(|d| d.get_temp::<Cached>(key)) {
        if Arc::ptr_eq(&source, pixels) {
            return Ok(texture);
        }
    }
    let size = [image.width as usize, image.height as usize];
    let colors = ColorImage::from_rgba_unmultiplied(size, pixels);
    let texture = ui.ctx().load_texture(purpose, colors, Default::default());
    ui.data_mut(|d| d.insert_temp::<Cached>(key, (pixels.clone(), texture.clone())));
    Ok(texture)
}

fn preview(ui: &mut Ui, image: &Image) {
    ui.label(format!("{}x{}", image.width, image.height));
    match texture(ui, image, "preview") {
        Ok(texture) => {
            let shown = eframe::egui::Image::new(&texture);
            ui.add(shown.max_size(vec2(256.0, 256.0)));
        }
        Err(text) => drop(ui.label(text)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_spread_into_invisible_pixels() {
        let (red, green) = ([200, 0, 0, 255], [0, 200, 0, 255]);
        let faint = [1, 2, 3, 5];
        let mut data = vec![[9, 9, 9, 0]; 20 * 3];
        data[20] = red;
        data[21] = faint;
        data[39] = green;
        let mut image = Pixels {
            width: 20,
            height: 3,
            data: data.concat(),
        };
        dilate(&mut image);
        let pixel = |x: usize, y: usize| image.data[(y * 20 + x) * 4..][..4].to_vec();
        assert_eq!(pixel(0, 1), red);
        assert_eq!(pixel(1, 1), faint);
        // What was invisible stays invisible.
        assert_eq!(pixel(0, 0), [200, 0, 0, 0]);
        assert_eq!(pixel(2, 1), [200, 0, 0, 0]);
        assert_eq!(pixel(18, 2), [0, 200, 0, 0]);
        let mut empty = Pixels {
            width: 0,
            height: 0,
            data: vec![],
        };
        dilate(&mut empty);
    }

    #[test]
    fn colors_do_not_spread_without_end() {
        let mut data = [[9, 9, 9, 0]; 30];
        data[0] = [7, 7, 7, 255];
        let mut image = Pixels {
            width: 30,
            height: 1,
            data: data.concat(),
        };
        dilate(&mut image);
        assert_eq!(image.data[11 * 4], 7);
        assert_eq!(image.data[12 * 4], 9);
    }

    #[test]
    fn standard_images_are_included() {
        for name in STANDARD {
            let mut image = Image {
                id: Id(1),
                name: name.into(),
                width: 0,
                height: 0,
                external: true,
                pixels: None,
            };
            let mut map = Map::default();
            map.images.push(image.clone());
            assert!(assets::resolve_external_images(&mut map).is_empty());
            image = map.images.remove(0);
            assert!(image.pixels.is_some(), "{name}");
        }
    }
}
