//! The tiles of the game layer for different games, and which of them can be placed.

use crate::app::Editor;
use crate::assets;
use crate::automap::choice;
use crate::widgets::{checkbox, set_tooltip};
use ddmap::{Id, Layer};
use eframe::egui::Ui;
use session::brush::{Brush, Rules};

const DDNET: &str = "DDNet";

pub struct Entities {
    /// Name of the image
    pub name: String,
    /// Whether tiles that DDNet does not use can be placed. With entities of other games they
    /// always can, as nothing is known about those.
    allow_unused: bool,
    /// Whether it was already explained why a tile was not placed
    warned: bool,
}

impl Default for Entities {
    fn default() -> Self {
        Self {
            name: DDNET.into(),
            allow_unused: false,
            warned: false,
        }
    }
}

impl Entities {
    /// Custom images are usually another look for DDNet.
    pub fn has_ddnet_tiles(&self) -> bool {
        self.name == DDNET || !assets::is_game(&self.name)
    }
}

impl Editor {
    pub fn painting_rules(&self) -> Rules {
        let ddnet = self.entities.name == DDNET;
        Rules {
            destructive: self.destructive,
            any_tile: self.entities.allow_unused || !ddnet,
            hookthrough: ddnet,
        }
    }

    pub fn toggle_unused(&mut self) {
        if self.entities.name == DDNET {
            self.entities.allow_unused ^= true;
            let text = match self.entities.allow_unused {
                true => "Unused tiles can be placed",
                false => "Unused tiles cannot be placed",
            };
            self.notify(text.into());
        }
    }

    pub fn warn_about_unused(&mut self, painted: &[(Id, Option<Brush>)]) {
        if self.entities.warned || self.painting_rules().any_tile {
            return;
        }
        let map = self.doc.session.map();
        let unused = |(id, brush): &(Id, Option<Brush>)| {
            let kind = map.layer(*id).and_then(Layer::tiles).map(|t| t.kind);
            let brush = brush.as_ref().zip(kind);
            brush.is_some_and(|(b, kind)| b.fits(kind) && b.has_unused(kind))
        };
        if painted.iter().any(unused) {
            self.entities.warned = true;
            let text = "Unused tiles are not placed, as they could get a use later and then break the \
                map. Settings > Allow unused changes this.";
            self.notify(text.into());
        }
    }

    pub fn entities_options(&mut self, ui: &mut Ui) {
        let mut chosen = None;
        let name = format!("Entities: {}", self.entities.name);
        let response = choice(ui, &name, |ui| {
            for name in assets::entities() {
                let button = ui.selectable_label(name == self.entities.name, &name);
                if button.clicked() {
                    chosen = Some(name);
                }
            }
            let custom = ui.button("Custom...").clicked();
            if custom {
                self.choose_entities();
            }
            custom || chosen.is_some()
        });
        if response.hovered() {
            set_tooltip(
                ui.ctx(),
                "Choose the tiles of the game layer for different games.",
            );
        }
        if let Some(name) = chosen {
            let image = assets::editor_image(&format!("entities/{name}"));
            self.set_entities(name, &image);
        }
        if self.entities.name == DDNET {
            let response = checkbox(ui, &mut self.entities.allow_unused, "Allow unused");
            if response.hovered() {
                set_tooltip(ui.ctx(), "[{unused}] Allow placing unused tiles.");
            }
        }
    }

    fn choose_entities(&mut self) {
        let Some(path) = assets::choose_file("Images", &["png"], "assets/entities") else {
            return;
        };
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        if assets::entities().iter().any(|n| *n == name) {
            let text = "Custom entities cannot have the same name as those of the editor";
            return self.notify(text.into());
        }
        let bytes = std::fs::read(&path).map_err(|e| e.to_string());
        let image = bytes.and_then(|b| assets::decode_png(&b));
        let sizes = 16..=8192;
        let suitable = |size| sizes.contains(&size) && size % 16 == 0;
        match image {
            Ok(image) if !(suitable(image.width) && suitable(image.height)) => {
                self.notify("Width and height must be divisible by 16 and at most 8192".into());
            }
            Ok(image) => self.set_entities(name.into_owned(), &image),
            Err(e) => self.notify(format!("Could not load '{}': {e}", path.display())),
        }
    }

    fn set_entities(&mut self, name: String, image: &assets::Pixels) {
        self.renderer.lock().unwrap().set_entities(image);
        self.entities = Entities {
            name,
            ..Default::default()
        };
    }
}
