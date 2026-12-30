//! The automapper of a layer: finding rule files, the options and running it.

use crate::app::Editor;
use crate::assets;
use crate::panels::open_page;
use crate::widgets::{Choice, set_tooltip};
use ddmap::{Automapper, Id, Image, Layer, LayerContent, Tiles, TilesKind};
use eframe::egui::containers::menu::{MenuState, SubMenuButton};
use eframe::egui::{Button, DragValue, Grid, Response, ScrollArea, Ui};
use session::automap::{AUTOMATIC, REFERENCES, Rules, automap};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// How often files are checked, so that rules can be written while the editor is open
const CHECK_INTERVAL: Duration = Duration::from_secs(1);

/// Another project, which makes rule files
const CREATOR: &str = "https://imilchshake.github.io/ddnet-automap-creator/";

struct RuleFile {
    /// `None` if there are no rules for the image
    rules: Option<Arc<Rules>>,
    changed: Option<SystemTime>,
    checked: Instant,
}

/// The rule files that were needed so far, by the name of their image
#[derive(Default)]
pub struct RuleFiles(HashMap<String, RuleFile>);

impl RuleFiles {
    fn get(&mut self, name: &str) -> Option<Arc<Rules>> {
        let known = self.0.get_mut(name);
        if let Some(file) = &known {
            if file.checked.elapsed() < CHECK_INTERVAL {
                return file.rules.clone();
            }
        }
        // Files of the user replace those that are part of the editor.
        let path = assets::own_rules(name).filter(|p| p.is_file());
        let changed = path
            .as_ref()
            .and_then(|p| p.metadata().ok()?.modified().ok());
        let checked = Instant::now();
        match known {
            Some(file) if file.changed == changed => {
                file.checked = checked;
                return file.rules.clone();
            }
            _ => {}
        }
        let own = path.and_then(|p| std::fs::read(p).ok());
        let text = own.as_deref().or_else(|| assets::included_rules(name));
        let rules = text.map(|text| Arc::new(Rules::parse(&String::from_utf8_lossy(text))));
        let file = RuleFile {
            rules: rules.clone(),
            changed,
            checked,
        };
        self.0.insert(name.to_owned(), file);
        rules
    }
}

/// What was done to the options of a layer
#[derive(Default, PartialEq)]
pub enum Action {
    #[default]
    None,
    /// The result would be a different one now.
    Changed,
    Run,
}

fn config_of(settings: &Automapper) -> Option<usize> {
    usize::try_from(settings.config).ok()
}

fn whole(tiles: &Tiles) -> [i32; 4] {
    [0, 0, tiles.width as i32, tiles.height as i32]
}

/// A button that opens a list, which is closed when `content` returns true.
pub fn choice(ui: &mut Ui, text: &str, content: impl FnOnce(&mut Ui) -> bool) -> Response {
    // Without the arrow of egui, which our font does not have.
    let (button, list) = SubMenuButton::from_button(Button::new(text)).ui(ui, content);
    // `Ui::close` would also close the options. So would the click, if the list was already
    // closed in the same frame.
    let key = button.id.with("chosen");
    if ui.data_mut(|d| d.remove_temp::<()>(key)).is_some() {
        MenuState::from_ui(ui, |state, _| state.open_item = None);
    }
    if list.is_some_and(|l| l.inner) {
        ui.data_mut(|d| d.insert_temp(key, ()));
    }
    button
}

/// Shows the options and changes `settings` accordingly.
fn show_options(
    ui: &mut Ui,
    rules: Option<&Rules>,
    settings: &mut Option<Automapper>,
    reference: &mut Option<usize>,
) -> Action {
    let configs = rules.map_or(&[][..], |r| &r.configs);
    let mut new = settings.unwrap_or(Automapper {
        config: -1,
        seed: 0,
        flags: 0,
    });
    let mut action = Action::None;
    Grid::new("automapper").num_columns(2).show(ui, |ui| {
        ui.label("Auto rule");
        let name = match config_of(&new) {
            Some(i) => configs.get(i).map_or("(unknown)", |c| &c.name),
            None => "None",
        };
        choice(ui, name, |ui| {
            let mut chosen = false;
            if ui.button("Show directory").clicked() {
                if let Some(folder) = assets::own_rules("").and_then(|p| Some(p.parent()?.into())) {
                    show_rules_folder(folder);
                }
                chosen = true;
            }
            let creator = ui.button("Create rules");
            if creator.hovered() {
                let text = "Open the DDNet Automap Creator by iMilchshake in a web browser.";
                set_tooltip(ui.ctx(), text);
            }
            if creator.clicked() {
                open_page(ui.ctx(), CREATOR);
                chosen = true;
            }
            ui.separator();
            ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                let names = configs.iter().map(|c| c.name.as_str());
                for (i, name) in (-1..).zip(std::iter::once("None").chain(names)) {
                    chosen |= ui.choice_value(&mut new.config, i, name).clicked();
                }
            });
            chosen
        });
        ui.end_row();
        ui.label("Reference");
        let name = reference.map_or("None", |i| REFERENCES[i].0);
        choice(ui, name, |ui| {
            let mut chosen = false;
            let names = REFERENCES.iter().enumerate().map(|(i, r)| (Some(i), r.0));
            for (value, name) in std::iter::once((None, "None")).chain(names) {
                chosen |= ui.choice_value(reference, value, name).clicked();
            }
            chosen
        });
        ui.end_row();
        ui.label("Seed");
        let seed = ui.add(DragValue::new(&mut new.seed).range(0..=1_000_000_000));
        if seed.hovered() {
            set_tooltip(ui.ctx(), "With 0, the result is a different one each time.");
        }
        if seed.drag_stopped() || seed.lost_focus() {
            action = Action::Changed;
        }
        ui.end_row();
    });
    if config_of(&new).is_some_and(|i| i < configs.len()) {
        ui.horizontal(|ui| {
            let run = ui.button("Automap");
            if run.hovered() {
                set_tooltip(ui.ctx(), "Run the automapper.");
            }
            if run.clicked() {
                action = Action::Run;
            }
            if new.seed != 0 {
                let automatic = ui.choice(new.flags & AUTOMATIC != 0, "A");
                if automatic.hovered() {
                    let text = "Automatically run the automapper after modifications.";
                    set_tooltip(ui.ctx(), text);
                }
                if automatic.clicked() {
                    new.flags ^= AUTOMATIC;
                    action = Action::Changed;
                }
            }
        });
    }
    let old = *settings;
    if old.is_some_and(|o| o != new) || (old.is_none() && (new.config, new.seed) != (-1, 0)) {
        *settings = Some(new);
    }
    if old.map_or(-1, |o| o.config) != new.config {
        action = Action::Changed;
    }
    action
}

fn show_rules_folder(folder: PathBuf) {
    match std::fs::create_dir_all(&folder) {
        Ok(()) => assets::show_file(&folder),
        Err(e) => eprintln!("Could not create '{}': {e}", folder.display()),
    }
}

impl Editor {
    /// The options for tiles with this image. Changes `settings`, but not the map.
    pub fn automapper_options(
        &mut self,
        ui: &mut Ui,
        layer: Id,
        image: Id,
        settings: &mut Option<Automapper>,
    ) -> Action {
        let rules = self.rules_for(image);
        let references = &mut self.doc.automap_references;
        let mut reference = references.get(&layer).copied();
        let action = show_options(ui, rules.as_deref(), settings, &mut reference);
        match reference {
            Some(reference) => references.insert(layer, reference),
            None => references.remove(&layer),
        };
        action
    }

    fn rules_for(&mut self, image: Id) -> Option<Arc<Rules>> {
        let mut images = self.doc.session.map().images.iter();
        let image: &Image = images.find(|i| i.id == image)?;
        self.rule_files.get(&image.name)
    }

    /// Runs the automapper on a whole layer.
    pub fn automap_layer(&mut self, layer: Id) {
        self.run_automapper(layer, None);
    }

    /// Runs the automapper after tiles were changed, if the layer is set to do so. Without an
    /// area, all of them may be different.
    pub fn automap_changed(&mut self, layer: Id, area: Option<[i32; 4]>) {
        let map = self.doc.session.map();
        let settings = map.layer(layer).and_then(|l| l.props.automapper);
        if settings.is_some_and(|s| s.flags & AUTOMATIC != 0 && s.seed != 0) {
            self.run_automapper(layer, area);
        }
    }

    fn run_automapper(&mut self, id: Id, area: Option<[i32; 4]>) {
        let layer = self.doc.session.map().layer(id);
        let Some(Layer {
            props,
            content: LayerContent::Tiles(tiles),
            ..
        }) = layer
        else {
            return;
        };
        let (Some(image), Some(settings), TilesKind::Tiles) =
            (props.image, props.automapper, tiles.kind)
        else {
            return;
        };
        let area = area.unwrap_or(whole(tiles));
        let Some(rules) = self.rules_for(image) else {
            return;
        };
        let Some(config) = config_of(&settings).and_then(|i| rules.configs.get(i)) else {
            return;
        };
        let seed = match settings.seed {
            0 => {
                let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
                now.unwrap_or_default().subsec_nanos() as i32
            }
            seed => seed,
        };
        let reference = self.doc.automap_references.get(&id).copied();
        automap(&mut self.doc.session, id, config, reference, seed, area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_found_by_the_name_of_the_image() {
        let mut files = RuleFiles::default();
        let rules = files.get("generic_unhookable").unwrap();
        assert!(!rules.configs.is_empty());
        assert!(files.get("no such image").is_none());
        for name in ["../automap/water", "..\\water", "C:water"] {
            assert!(files.get(name).is_none());
        }
    }
}
