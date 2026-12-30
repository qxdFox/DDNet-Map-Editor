//! The list of images, their options, and preparing images for a map.

use crate::app::{Editor, Mode};
use crate::assets::{self, Pixels};
use crate::canvas::checker_colors;
use crate::envelope_panel::checker;
use crate::list_search::matches;
use crate::map_sizes::format_size;
use crate::panels::popup;
use crate::picks;
use crate::tools::Dialog;
use crate::widgets::*;
use ddmap::*;
use eframe::egui::{
    Align2, Color32, ColorImage, FontId, Id as UiId, Rect, TextEdit, TextureHandle, Ui, pos2, vec2,
};
use session::Op;
use session::net::cut;
use std::path::{Path, PathBuf};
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
    SelectAll,
}

/// What was chosen for several images
enum BatchAction {
    External(bool),
    Import,
    Remove,
    Export,
    SelectAll,
}

/// How many there are of something
pub fn count(number: usize, what: &str) -> String {
    match number {
        1 => format!("1 {what}"),
        _ => format!("{number} {what}s"),
    }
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
    item("Select all", SELECT_ALL, Action::SelectAll);
    action
}

pub const SELECT_ALL: &str =
    "Select everything in this list. Ctrl + click selects single ones, shift + click a range.";

fn batch_options(ui: &mut Ui, images: &[&Image]) -> Option<BatchAction> {
    ui.label(format!("{} selected", count(images.len(), "image")));
    let number = |wanted: fn(&Image) -> bool| images.iter().filter(|i| wanted(i)).count();
    let mut action = None;
    let mut item = |number: usize, text: &str, tooltip, then| {
        // Tells when it is not for all of them.
        let text = match number == images.len() {
            true => text.to_owned(),
            false => format!("{text} ({number})"),
        };
        if number > 0 && menu_item(ui, &text, tooltip) {
            action = Some(then);
        }
    };
    let tooltip = "Embed the images into the map file.";
    let external = number(can_embed);
    item(external, "Embed", tooltip, BatchAction::External(false));
    let tooltip = "Remove the images that every client has from the map file.";
    let standard = number(can_be_external);
    item(
        standard,
        "Make external",
        tooltip,
        BatchAction::External(true),
    );
    let tooltip = "Re-import the images from the mapres folder.";
    item(images.len(), "Re-import", tooltip, BatchAction::Import);
    let tooltip = "Remove the images from the map.";
    item(images.len(), "Remove", tooltip, BatchAction::Remove);
    let tooltip = "Export the images to separate files in a folder.";
    let embedded = number(|i| !i.external && i.pixels.is_some());
    item(embedded, "Export", tooltip, BatchAction::Export);
    item(
        images.len(),
        "Select all",
        SELECT_ALL,
        BatchAction::SelectAll,
    );
    action
}

fn can_embed(image: &Image) -> bool {
    image.external && image.pixels.is_some()
}

fn can_be_external(image: &Image) -> bool {
    !image.external && is_standard(&image.name)
}

fn encode((width, height, pixels): (u32, u32, Arc<Vec<u8>>)) -> Result<Vec<u8>, String> {
    let mut file = std::io::Cursor::new(vec![]);
    let color = image::ColorType::Rgba8;
    let format = image::ImageFormat::Png;
    image::write_buffer_with_format(&mut file, &pixels, width, height, color, format)
        .map_err(|e| e.to_string())?;
    Ok(file.into_inner())
}

impl Editor {
    fn image(&self, id: Id) -> Option<&Image> {
        self.doc.session.map().images.iter().find(|i| i.id == id)
    }

    pub fn is_image_used(&self, id: Id) -> bool {
        let mut layers = self.doc.session.map().layers();
        layers.any(|l| l.props.image == Some(id))
    }

    /// The images in the order of the list: embedded ones first, then by name. All of them, or
    /// only those that the search finds.
    pub fn sorted_images(&self, found: bool) -> Vec<&Image> {
        let filter = &self.doc.filters[Mode::Images as usize];
        let mut images: Vec<_> = self.doc.session.map().images.iter().collect();
        images.retain(|i| !found || matches(&i.name, filter));
        images.sort_by(|a, b| (a.external, &a.name).cmp(&(b.external, &b.name)));
        images
    }

    pub fn show_images(&mut self, ui: &mut Ui) {
        const ROW: f32 = 12.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = ui.available_width();
        // Without copying any pixels
        let images: Vec<Image> = self.sorted_images(true).into_iter().cloned().collect();
        let ids: Vec<Id> = images.iter().map(|i| i.id).collect();
        let (mut action, mut batch) = (None, None);
        let searching = !self.list_filter().is_empty();
        if searching && images.is_empty() {
            list_title(ui, "Nothing found");
        }
        for external in [false, true] {
            if searching && !images.iter().any(|i| i.external == external) {
                continue;
            }
            list_title(ui, if external { "External" } else { "Embedded" });
            for image in images.iter().filter(|i| i.external == external) {
                let mut rect = ui.allocate_space(vec2(width, ROW + 2.0)).1;
                rect.set_height(ROW);
                if !self.reveal_selected && !is_row_needed(ui, rect) {
                    continue;
                }
                let used = self.is_image_used(image.id);
                let missing = external && !is_standard(&image.name);
                let selected = self.doc.images.contains(image.id);
                if self.reveal_selected && self.doc.images.current() == Some(image.id) {
                    ui.scroll_to_rect(rect, None);
                }
                let look = picks::look(selected, used, missing);
                let button = Button::new(&image.name, look, "").margin(1.0);
                let response = button.show(ui, rect, ("image", image.id));
                if response.hovered() {
                    let problem = match (used, missing) {
                        (false, _) => " No layer uses it.",
                        (_, true) => " It should be embedded, as not everybody has it.",
                        _ => "",
                    };
                    let size = self.size_in_file(&[image]);
                    let text = format!("Select image. {} ({size}).{problem}", image.name);
                    set_tooltip(ui.ctx(), &text);
                }
                self.doc.images.click(ui, &response, image.id, &ids);
                popup(&response, true, 130.0, |ui| {
                    let picked = images.iter().filter(|i| self.doc.images.contains(i.id));
                    let picked: Vec<&Image> = picked.collect();
                    if picked.len() > 1 {
                        batch = batch_options(ui, &picked);
                    } else if let Some(chosen) = options(ui, image) {
                        action = Some((image, chosen));
                    }
                });
            }
            list_separator(ui);
        }
        ui.add_space(5.0);
        let rect = ui.allocate_space(vec2(width, ROW)).1;
        let button = Button::new("Add image", Look::Normal, "Load a PNG image into the map.");
        if button.show(ui, rect, "add").clicked() {
            self.clear_search(Mode::Images);
            self.add_image();
        }
        if let Some((image, action)) = action {
            self.change_image(image, action);
        }
        if let Some(action) = batch {
            let picked: Vec<Image> = images
                .into_iter()
                .filter(|i| self.doc.images.contains(i.id))
                .collect();
            self.change_images(&picked, action);
        }
    }

    /// The size of an image and how much of the map file it takes up, in the toolbar
    pub fn show_image_size(&self, ui: &Ui, bar: Rect) {
        let images = self.sorted_images(true);
        let mut images: Vec<_> = images
            .into_iter()
            .filter(|i| self.doc.images.contains(i.id))
            .collect();
        if images.len() < 2 {
            let current = self.doc.images.current().and_then(|id| self.image(id));
            images = current.into_iter().collect();
        }
        let size = match images[..] {
            [] => return,
            [image] => format!("Size: {} × {}", image.width, image.height),
            _ => count(images.len(), "image"),
        };
        let text = format!("{size},  {}", self.size_in_file(&images));
        let font = FontId::proportional(12.0);
        let left = Align2::LEFT_CENTER;
        ui.painter()
            .text(bar.left_center(), left, text, font, Color32::WHITE);
    }

    fn size_in_file(&self, images: &[&Image]) -> String {
        let embedded = images.iter().filter(|i| !i.external);
        let embedded: Vec<_> = embedded.filter_map(|i| i.pixels.as_ref()).collect();
        if embedded.is_empty() {
            return "not in the map file".into();
        }
        let sizes: Option<usize> = embedded.iter().map(|p| self.map_sizes.get(p)).sum();
        match sizes {
            Some(size) => format!("{} in the map file", format_size(size)),
            None => "measuring...".into(),
        }
    }

    fn change_images(&mut self, images: &[Image], action: BatchAction) {
        match action {
            BatchAction::External(external) => {
                let wanted = if external { can_be_external } else { can_embed };
                self.doc.session.begin_group(match external {
                    true => "Make images external",
                    false => "Embed images",
                });
                for image in images.iter().filter(|i| wanted(i)) {
                    let op = Op::SetImageProps {
                        image: image.id,
                        name: image.name.clone(),
                        external,
                    };
                    self.doc.session.edit("Change image", op);
                }
                self.doc.session.end_group();
            }
            BatchAction::Import => {
                self.doc.session.begin_group("Re-import images");
                let mut problems = vec![];
                for image in images {
                    let mut files = assets::find_mapres(&format!("{}.png", image.name));
                    let result = match files.len() {
                        0 => Err("is not in the mapres folder".into()),
                        1 => self.load_image_again(image.id, &files.remove(0)),
                        _ => Err("is there several times, so choose one for it alone".into()),
                    };
                    problems.extend(result.err().map(|e| format!("'{}' {e}", image.name)));
                }
                self.doc.session.end_group();
                self.notify(import_result(images.len(), "image", &problems));
            }
            BatchAction::Remove => {
                let ids: Vec<Id> = images.iter().map(|i| i.id).collect();
                match ids.iter().any(|id| self.is_image_used(*id)) {
                    true => self.dialog = Some(Dialog::RemoveImages(ids)),
                    false => self.remove_images(&ids),
                }
            }
            BatchAction::Export => {
                let Some(folder) = assets::choose_target_folder() else {
                    return;
                };
                let files = images.iter().filter(|i| !i.external).filter_map(|i| {
                    let content = (i.width, i.height, i.pixels.clone()?);
                    Some((i.name.clone(), content))
                });
                let export = assets::export(&self.ctx, folder, "png", files.collect(), encode);
                self.exports.push(export);
            }
            BatchAction::SelectAll => self.select_all_images(),
        }
    }

    fn select_all_images(&mut self) {
        let ids: Vec<Id> = self.sorted_images(true).iter().map(|i| i.id).collect();
        self.doc.images.select_all(&ids);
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
                    if !self.can_replace_image(&new) {
                        return self.notify_unsuitable();
                    }
                    let op = Op::SetImage(Box::new(new));
                    self.doc.session.edit("Replace image", op);
                }
            }
            Action::Remove => {
                let images = vec![image.id];
                match self.is_image_used(image.id) {
                    true => self.dialog = Some(Dialog::RemoveImages(images)),
                    false => self.remove_images(&images),
                }
            }
            Action::SelectAll => self.select_all_images(),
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
        if let Err(e) = self.load_image_again(id, &path) {
            self.notify(format!("The image {e}"));
        }
    }

    fn load_image_again(&mut self, id: Id, path: &Path) -> Result<(), String> {
        let Some(old) = self.image(id) else {
            return Ok(());
        };
        let (name, external) = (old.name.clone(), old.external);
        let pixels = assets::load_pixels(path).map_err(|e| format!("could not be loaded: {e}"))?;
        let new = create(id, name, pixels);
        if !self.can_replace_image(&new) {
            return Err("has a size that does not fit its tile layers".into());
        }
        let op = Op::SetImage(Box::new(Image { external, ..new }));
        self.doc.session.edit("Re-import image", op);
        Ok(())
    }

    fn can_replace_image(&self, image: &Image) -> bool {
        let on_tiles = |l: &Layer| l.props.image == Some(image.id) && l.tiles().is_some();
        fits_tiles(image) || !self.doc.session.map().layers().any(on_tiles)
    }

    pub fn notify_unsuitable(&mut self) {
        let text = "Images for tile layers need a width and height that are divisible by 16.";
        self.notify(text.into());
    }

    pub fn remove_images(&mut self, images: &[Id]) {
        self.doc.session.begin_group(match images.len() {
            1 => "Remove image",
            _ => "Remove images",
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
            true => self.doc.images.select(id),
            false => self.notify(format!("A map can have at most {MAX_IMAGES} images")),
        }
    }

    /// Shows the selected image in the place of the map, or only the background without one.
    pub fn show_selected_image(&mut self, ui: &mut Ui, area: Rect) {
        let shades = checker_colors(self.settings.dark_mode).map(|c| c.r());
        checker(&ui.painter_at(area), area, 16.0, shades);
        if self.mode != Mode::Images {
            return;
        }
        let current = self.doc.images.current();
        let Some(image) = current.and_then(|id| self.image(id)) else {
            return;
        };
        match texture(ui, image, "shown") {
            Ok(texture) => {
                // As big as a square with the shorter side of the area
                let area = area.shrink(10.0);
                let size = texture.size_vec2();
                let size = size * (area.size().min_elem() / size.max_elem());
                let rect = Rect::from_min_size(area.min, size);
                let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter()
                    .image(texture.id(), rect, whole, Color32::WHITE);
            }
            Err(text) => {
                let font = FontId::proportional(10.0);
                let color = Color32::WHITE;
                ui.painter()
                    .text(area.center(), Align2::CENTER_CENTER, text, font, color);
            }
        }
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

/// What to tell after loading several files again
pub fn import_result(number: usize, what: &str, problems: &[String]) -> String {
    let loaded = count(number - problems.len(), what);
    match problems {
        [] => format!("Re-imported {loaded}."),
        [problem] => format!("Re-imported {loaded}. {problem}."),
        [first, ..] => {
            let others = problems.len() - 1;
            format!("Re-imported {loaded}. {first}, and {others} more could not be imported.")
        }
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
