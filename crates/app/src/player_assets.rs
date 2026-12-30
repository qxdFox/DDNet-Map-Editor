//! The pictures that the player has chosen in DDNet: weapons, particles, HUD, emoticons and
//! entities. They are used for testing, so that maps look like in the game. Files of the player are
//! only read, and those that are missing are replaced by DDNet's own.

use crate::app::Editor;
use crate::assets::{self, Pixels};
use crate::render::{Mipmapped, Premultiplied};
use crate::tee::{Pictures, cut_parts};
use crate::tile_numbers;
use client::Client;
use eframe::egui::{Context, TextureId};
use eframe::egui_wgpu::RenderState;
use rayon::prelude::*;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};

/// The setting of each picture, the folder of the player's own ones, and the one of DDNet
const SHEETS: [[&str; 3]; 5] = [
    ["cl_asset_game", "game", "game"],
    ["cl_asset_particles", "particles", "particles"],
    ["cl_asset_extras", "extras", "extras"],
    ["cl_asset_emoticons", "emoticons", "emoticons"],
    ["cl_asset_hud", "hud", "hud"],
];

/// The names of everything that has to be loaded
#[derive(Clone, PartialEq)]
struct Chosen {
    sheets: [String; 5],
    entities: String,
    /// Which game the tiles are for, like `ddnet`
    game: String,
    /// How big the numbers of tiles are in percent, if they are shown
    numbers: Option<u32>,
}

struct Loaded {
    sheets: [Mipmapped; 5],
    /// See [`cut_parts`]
    cut: Vec<([u8; 4], Mipmapped)>,
    /// For the switch layer, and for all others
    entities: [Mipmapped; 2],
    numbers: Option<[Mipmapped; 3]>,
}

#[derive(Default)]
pub struct PlayerAssets {
    chosen: Option<Chosen>,
    loading: Option<Receiver<Loaded>>,
    shown: Option<Rc<Pictures>>,
}

/// A picture on the graphics card that egui can draw, with smaller versions of itself
pub struct Picture {
    id: TextureId,
    state: RenderState,
}

impl Picture {
    pub fn new(state: &RenderState, image: &Mipmapped) -> Self {
        let id = image.show_in_egui(state);
        let state = state.clone();
        Self { id, state }
    }

    pub fn included(state: &RenderState, name: &str) -> Self {
        Self::new(state, &whole(&assets::editor_image(name)))
    }

    pub fn id(&self) -> TextureId {
        self.id
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        self.state.renderer.write().free_texture(&self.id);
    }
}

fn whole(image: &Pixels) -> Mipmapped {
    Premultiplied::new(image.width, image.height, &image.data).picture()
}

/// The names in the settings must not lead out of the folder.
fn own(folder: &str, names: &[String]) -> Option<Pixels> {
    names.iter().find_map(|name| {
        let is_safe = !name.contains("..") && !name.contains(['\\', ':']);
        let path = format!("assets/{folder}/{name}.png");
        let bytes = assets::read_ddnet(&path).filter(|_| is_safe)?;
        // Graphics cards cannot have much bigger ones.
        let fits = |p: &Pixels| p.width.max(p.height) <= 8192;
        assets::decode_png(&bytes).ok().filter(fits)
    })
}

impl Chosen {
    fn new(client: &Client, entities: &str) -> Self {
        let text = |name: &str| client.variables.get(name).map(|v| v.text());
        let text = |name: &str| text(name).unwrap_or_default();
        // For tiles that the user has loaded, nobody knows the game.
        let game = match assets::is_game(entities) {
            true => entities.to_lowercase(),
            false => "ddnet".to_owned(),
        };
        Self {
            sheets: SHEETS.map(|[setting, ..]| text(setting)),
            entities: text("cl_assets_entities"),
            game,
            numbers: (client.variables.is_on("cl_text_entities"))
                .then(|| client.variables.number("cl_text_entities_size") as u32),
        }
    }

    fn load(&self) -> Loaded {
        let (sheets, entities) = rayon::join(
            || {
                let all = SHEETS.par_iter().zip(&self.sheets);
                let load = |([_, folder, default], name): (&[&str; 3], &String)| {
                    let names = [name.clone(), format!("{name}/{default}")];
                    let own = own(folder, &names).filter(|_| name != "default");
                    whole(&own.unwrap_or_else(|| assets::editor_image(default)))
                };
                all.map(load).collect::<Vec<_>>()
            },
            || self.load_entities(),
        );
        let sheets: [_; 5] = sheets.try_into().ok().expect("one for each");
        Loaded {
            cut: cut_parts(&sheets[0]),
            sheets,
            entities,
            numbers: self.numbers.map(tile_numbers::pictures),
        }
    }

    fn load_entities(&self) -> [Mipmapped; 2] {
        let (name, game) = (&self.entities, &self.game);
        let mut names = vec![format!("{name}/{game}")];
        if game == "ddnet" {
            names.push(name.clone());
        }
        let is_suitable = |p: &Pixels| p.width % 16 == 0 && p.height % 16 == 0;
        let own = own("entities", &names).filter(|p| name != "default" && is_suitable(p));
        let image = own.unwrap_or_else(|| assets::editor_image(&format!("entities_clear/{game}")));
        let masks = game == "ddnet";
        [true, false].map(|for_switches| {
            let image = only_used(&image, for_switches, masks);
            Premultiplied::new(image.width, image.height, &image.data).tileset()
        })
    }
}

/// Without the tiles that do nothing, which DDNet does not show
fn only_used(image: &Pixels, for_switches: bool, masks: bool) -> Pixels {
    use ddmap::TilesKind::*;
    const TIMED_OPEN: usize = 22;
    let (row, height) = (image.width as usize * 4, image.height as usize / 16);
    let width = row / 16;
    let mut data = vec![0; image.data.len()];
    let kinds: &[_] = match for_switches {
        true => &[Switch],
        false => &[Game, Front, Speedup, Tele, Tune],
    };
    for tile in 1..256 {
        let is_used = |kind: &ddmap::TilesKind| session::tiles::is_valid(*kind, tile as u8);
        if masks && !kinds.iter().any(is_used) {
            continue;
        }
        // It looks like the one that opens without a time.
        let from = if for_switches && tile == TIMED_OPEN {
            8
        } else {
            tile
        };
        let start = |tile: usize, y: usize| (tile / 16 * height + y) * row + tile % 16 * width;
        for y in 0..height {
            let source = &image.data[start(from, y)..][..width];
            data[start(tile, y)..][..width].copy_from_slice(source);
        }
    }
    Pixels {
        data,
        width: image.width,
        height: image.height,
    }
}

impl Editor {
    /// Follows DDNet's settings. Without `waits`, new pictures appear when they are ready.
    pub fn update_player_assets(&mut self, waits: bool) {
        self.ddnet();
        let Some(client) = &self.ddnet else { return };
        let chosen = Chosen::new(client, &self.entities.name);
        let state = &mut self.player_assets;
        if state.chosen.as_ref() != Some(&chosen) {
            state.chosen = Some(chosen.clone());
            let (sender, receiver) = channel();
            let ctx: Context = self.ctx.clone();
            std::thread::spawn(move || {
                let _ = sender.send(chosen.load());
                ctx.request_repaint();
            });
            state.loading = Some(receiver);
        }
        let loaded = state.loading.as_ref().and_then(|loading| match waits {
            true => loading.recv().ok(),
            false => loading.try_recv().ok(),
        });
        if let Some(loaded) = loaded {
            state.loading = None;
            state.shown = Some(Rc::new(Pictures::new(
                &self.render_state,
                &loaded.sheets,
                &loaded.cut,
            )));
            let mut renderer = self.renderer.lock().unwrap();
            renderer.set_play_entities(&loaded.entities, loaded.numbers.as_ref());
        }
    }

    /// The pictures of the game
    pub fn pictures(&mut self) -> Rc<Pictures> {
        if self.player_assets.shown.is_none() {
            self.update_player_assets(true);
        }
        let shown = self.player_assets.shown.clone();
        shown.expect("they were loaded")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn included_entities_fit() {
        for name in assets::entities() {
            let chosen = Chosen {
                sheets: Default::default(),
                entities: "default".into(),
                game: name.to_lowercase(),
                numbers: None,
            };
            chosen.load_entities();
        }
    }

    #[test]
    fn unused_tiles_are_hidden() {
        let data = (0..256).flat_map(|i| [i as u8; 4]).collect();
        let image = Pixels {
            width: 16,
            height: 16,
            data,
        };
        let shown = |for_switches, masks, tile: usize| {
            only_used(&image, for_switches, masks).data[tile * 4]
        };
        assert_eq!([0, 1, 9, 31].map(|i| shown(false, true, i)), [0, 1, 9, 31]);
        assert_eq!([22, 23, 9].map(|i| shown(true, true, i)), [8, 23, 9]);
        // Not used by anything
        assert_eq!(shown(false, true, 255), 0);
        assert_eq!(shown(false, false, 255), 255);
    }
}
