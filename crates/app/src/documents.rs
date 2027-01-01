//! The open maps. One of them is shown, the others keep their state until their tab is selected.

use crate::app::Editor;
use crate::camera::Camera;
use crate::picks::Picks;
use crate::render::Buffers;
use ddmap::{Id, Layer, LayerContent, Map, TilesKind};
use eframe::egui::Popup;
use session::{Change, Session};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How long a map that is not shown stays on the graphics card, for looking at another one shortly
const KEPT: Duration = Duration::from_secs(5);

/// Which layers are shown at once, without changing what is hidden with the eyes
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Shown {
    #[default]
    All,
    Design,
    /// Only the physics layers
    Game,
}

/// An open map and how it is shown
pub struct Document {
    /// Stays the same, while the position of the tab can change
    pub id: u64,
    pub session: Session,
    pub path: Option<PathBuf>,
    /// Shown in the tab as long as there is no file
    pub title: Option<String>,
    pub saved_revision: u64,
    pub autosaved_revision: u64,
    /// Number of times it is being saved right now
    pub saving: usize,
    pub close_after_save: bool,
    /// A new map, which makes room for the next one that is opened if it was never edited
    blank: bool,

    pub camera: Camera,
    pub selected: Option<Id>,
    /// All selected layers, if several are and the first one is `selected`
    selection: Vec<Id>,
    pub images: Picks,
    pub sounds: Picks,
    /// Hidden groups and layers, only on this computer
    pub hidden: HashSet<Id>,
    pub shown: Shown,
    /// Sound layers cover much of the map.
    pub show_sounds: bool,
    pub collapsed: HashSet<Id>,
    /// What is searched for in the lists of layers, images and sounds
    pub filters: [String; 3],
    /// What the automapper of a layer looks at. DDNet does not save this either.
    pub automap_references: HashMap<Id, usize>,
    /// Which game tiles were made of a layer, and whether they follow its changes
    pub game_tiles: HashMap<Id, (u8, bool)>,
    /// Layers that were written on in text mode
    pub text_layers: HashSet<Id>,
    pub show_detail: bool,
    pub grid: crate::grid::Grid,
    pub animate: bool,
    pub millis: f64,
    pub animation_speed: f64,
    pub proof: crate::proof::State,
    pub envelopes: crate::envelope_panel::State,
    pub server_settings: crate::server_settings::State,
    pub rest: crate::play::rest::Rest,
    /// What the renderer needs for this map, while it is not shown
    buffers: Buffers,
    /// Since when it is not shown
    hidden_since: Instant,
}

impl Document {
    pub fn new(session: Session, path: Option<PathBuf>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut document = Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            saved_revision: session.revision(),
            autosaved_revision: session.revision(),
            session,
            path,
            title: None,
            saving: 0,
            close_after_save: false,
            blank: false,
            camera: Camera::default(),
            selected: None,
            selection: vec![],
            images: Picks::default(),
            sounds: Picks::default(),
            hidden: HashSet::new(),
            shown: Shown::All,
            show_sounds: true,
            collapsed: HashSet::new(),
            filters: Default::default(),
            automap_references: HashMap::new(),
            game_tiles: HashMap::new(),
            text_layers: HashSet::new(),
            show_detail: true,
            grid: Default::default(),
            animate: false,
            millis: 0.0,
            animation_speed: 1.0,
            proof: Default::default(),
            envelopes: Default::default(),
            server_settings: Default::default(),
            rest: Default::default(),
            buffers: Default::default(),
            hidden_since: Instant::now(),
        };
        document.select_game_layer();
        document
    }

    pub fn blank() -> Self {
        Self {
            blank: true,
            ..Self::new(Session::new(Map::default_map()), None)
        }
    }

    /// Whether the buttons for whole kinds of layers hide this one
    pub fn is_filtered(&self, layer: &Layer) -> bool {
        let is_physics = layer.tiles().is_some_and(|t| t.kind.is_physics());
        let is_sound = matches!(layer.content, LayerContent::Sounds { .. });
        let is_other = match self.shown {
            Shown::All => false,
            Shown::Design => is_physics,
            Shown::Game => !is_physics,
        };
        is_other || is_sound && !self.show_sounds
    }

    /// All groups and layers that are not shown, for whatever reason, with the layers of hidden groups
    pub fn unseen(&self) -> Cow<'_, HashSet<Id>> {
        if self.hidden.is_empty() && self.shown == Shown::All && self.show_sounds {
            return Cow::Borrowed(&self.hidden);
        }
        let groups = self.session.map().groups.iter();
        let layers = groups.flat_map(|group| {
            let is_hidden = self.hidden.contains(&group.id);
            let layers = group.layers.iter();
            layers.filter(move |l| is_hidden || self.is_filtered(l))
        });
        let unseen = self.hidden.iter().copied().chain(layers.map(|l| l.id));
        Cow::Owned(unseen.collect())
    }

    pub fn select_game_layer(&mut self) {
        let game = self.session.map().physics_layer(TilesKind::Game);
        self.selected = game.map(|l| l.id);
    }

    /// The selected layers in the order of their selection
    fn selection(&self) -> Vec<Id> {
        match self.selection.first() == self.selected.as_ref() {
            true => self.selection.clone(),
            false => self.selected.into_iter().collect(),
        }
    }

    /// The selected layers in the order of the map. Only those that move together with the first
    /// one, as the parallax of a group can change after they were selected.
    pub fn selected_layers(&self) -> Vec<Id> {
        let selection: HashSet<Id> = self.selection().into_iter().collect();
        let mut layers = self.moving_together();
        layers.retain(|id| selection.contains(id));
        layers
    }

    /// The layers that can be edited together with the selected one. Others would only be at the
    /// same place until the view moves.
    fn moving_together(&self) -> Vec<Id> {
        let map = self.session.map();
        let Some((group, _)) = self.selected.and_then(|id| map.locate(id)) else {
            return vec![];
        };
        let parallax = map.groups[group].props.parallax;
        let groups = map.groups.iter().filter(|g| g.props.parallax == parallax);
        groups.flat_map(|g| &g.layers).map(|l| l.id).collect()
    }

    /// What to add to a position in a layer to get the position in the selected layer that is at
    /// the same place, for layers that can be edited together
    pub fn layer_offset(&self, layer: Id) -> [i32; 2] {
        let map = self.session.map();
        let offset = |id| Some(map.groups[map.locate(id)?.0].props.offset);
        match (self.selected.and_then(offset), offset(layer)) {
            (Some(a), Some(b)) => [0, 1].map(|i| a[i].saturating_sub(b[i])),
            _ => [0; 2],
        }
    }

    /// The same in whole tiles, as near as possible
    pub fn tile_offset(&self, layer: Id) -> [i32; 2] {
        let offset = self.layer_offset(layer);
        offset.map(|v| v.saturating_add(16).div_euclid(32))
    }

    pub fn select_layers(&mut self, layers: Vec<Id>) {
        self.selected = layers.first().copied().or(self.selected);
        self.selection = layers;
    }

    /// Adds a layer to the selection, or removes it. Returns whether that is possible.
    pub fn toggle_layer(&mut self, id: Id) -> bool {
        if !self.moving_together().contains(&id) {
            return false;
        }
        let mut selection = self.selection();
        match selection.iter().position(|s| *s == id) {
            Some(_) if selection.len() == 1 => {}
            Some(index) => drop(selection.remove(index)),
            None => selection.push(id),
        }
        self.select_layers(selection);
        true
    }

    /// Adds the layers of a group to the selection, or removes them if all of them are in it.
    /// Returns whether that is possible.
    pub fn toggle_layers(&mut self, layers: &[Id]) -> bool {
        let together = self.moving_together();
        if !together.is_empty() && !layers.iter().all(|l| together.contains(l)) {
            return false;
        }
        let mut selection = self.selection();
        let missing = layers.iter().filter(|l| !selection.contains(l));
        let missing: Vec<Id> = missing.copied().collect();
        if missing.is_empty() {
            selection.retain(|l| !layers.contains(l));
        }
        selection.extend(missing);
        // Something always stays selected.
        if !selection.is_empty() {
            self.select_layers(selection);
        }
        true
    }

    /// Adds the layer next to the one that was selected last, out of those that are listed.
    pub fn extend_selection(&mut self, step: i32, listed: &[Id]) {
        let mut selection = self.selection();
        let mut layers = self.moving_together();
        layers.retain(|id| listed.contains(id));
        let last = selection.last();
        let last = last.and_then(|last| layers.iter().position(|id| id == last));
        let next = last.and_then(|index| index.checked_add_signed(step as isize));
        if let Some(next) = next.and_then(|index| layers.get(index)).copied() {
            selection.retain(|id| *id != next || Some(next) == self.selected);
            if !selection.contains(&next) {
                selection.push(next);
            }
            self.select_layers(selection);
        }
    }

    pub fn is_modified(&self) -> bool {
        self.session.revision() != self.saved_revision
    }

    /// Name of the file without its extension
    pub fn file_name(&self) -> String {
        let name = self.path.as_ref().and_then(|p| p.file_stem());
        let name = name.map(|n| n.to_string_lossy().into_owned());
        name.or(self.title.clone()).unwrap_or("unnamed".into())
    }

    fn name(&self) -> String {
        match &self.path {
            Some(_) => self.file_name(),
            None => self.title.clone().unwrap_or("Unnamed".into()),
        }
    }
}

/// Numbers names that occur several times.
fn distinct(names: Vec<String>) -> Vec<String> {
    let numbered = |(i, name): (usize, &String)| {
        if names.iter().filter(|n| *n == name).count() < 2 {
            return name.clone();
        }
        let before = names[..i].iter().filter(|n| *n == name).count();
        format!("{name} ({})", before + 1)
    };
    names.iter().enumerate().map(numbered).collect()
}

/// Puts the documents into the order of their tabs.
fn in_order<'a, T>(shown: &'a T, others: &'a [T], tab: usize) -> impl Iterator<Item = &'a T> {
    let (before, after) = others.split_at(tab);
    before.iter().chain([shown]).chain(after)
}

/// Exchanges the shown one for that of another tab. `show` makes the switch and returns the one
/// that was shown before.
fn switch<T>(others: &mut Vec<T>, tab: &mut usize, to: usize, show: impl FnOnce(T) -> T) {
    if to == *tab {
        return;
    }
    let next = others.remove(if to < *tab { to } else { to - 1 });
    let old = show(next);
    others.insert(if to < *tab { *tab - 1 } else { *tab }, old);
    *tab = to;
}

impl Editor {
    /// All open maps in the order of their tabs
    pub fn documents(&self) -> impl Iterator<Item = &Document> {
        in_order(&self.doc, &self.other_docs, self.tab)
    }

    /// The names in the tabs
    pub fn tab_names(&self) -> Vec<String> {
        distinct(self.documents().map(Document::name).collect())
    }

    pub fn document_mut(&mut self, id: u64) -> Option<&mut Document> {
        std::iter::once(&mut self.doc)
            .chain(&mut self.other_docs)
            .find(|d| d.id == id)
    }

    /// Shows a document and returns the one that was shown before.
    fn show_document(&mut self, new: Document) -> Document {
        self.stop_text_mode();
        self.doc.session.end_group();
        self.doc.envelopes.stop();
        let mut old = std::mem::replace(&mut self.doc, new);
        let mut renderer = self.renderer.lock().unwrap();
        old.buffers = std::mem::replace(&mut renderer.map, std::mem::take(&mut self.doc.buffers));
        drop(renderer);
        old.buffers.forget_tools();
        old.hidden_since = Instant::now();
        // The brush stays, to copy from one map to another. Envelopes are not the same there.
        for quad in self.quad_brush.iter_mut().flatten() {
            (quad.pos_env, quad.color_env) = (None, None);
        }
        for source in self.source_brush.iter_mut().flatten() {
            (source.pos_env, source.sound_env) = (None, None);
        }
        self.canvas = Default::default();
        self.reveal_tab = true;
        Popup::close_all(&self.ctx);
        self.update_proof(&[Change::Map]);
        old
    }

    /// Adds a tab and shows it.
    pub fn open(&mut self, new: Document) {
        let replace = self.doc.blank
            && !new.blank
            && self.doc.session.revision() == 0
            && self.doc.saving == 0
            && !self.is_shared(self.doc.id);
        let old = self.show_document(new);
        if !replace {
            self.other_docs.insert(self.tab, old);
            self.tab = self.other_docs.len();
        }
    }

    pub fn select_tab(&mut self, tab: usize) {
        let mut others = std::mem::take(&mut self.other_docs);
        let mut current = self.tab;
        switch(&mut others, &mut current, tab, |new| {
            self.show_document(new)
        });
        (self.other_docs, self.tab) = (others, current);
    }

    pub fn select_document(&mut self, id: u64) {
        let tab = self.documents().position(|d| d.id == id);
        if let Some(tab) = tab {
            self.select_tab(tab);
        }
    }

    /// Closes a map without asking.
    pub fn close_document(&mut self, id: u64) {
        if self.is_shared(id) {
            self.leave_coop();
        }
        if self.doc.id == id {
            if self.other_docs.is_empty() {
                self.show_document(Document::blank());
                return;
            }
            self.select_tab(if self.tab > 0 { self.tab - 1 } else { 1 });
        }
        if let Some(index) = self.other_docs.iter().position(|d| d.id == id) {
            self.other_docs.remove(index);
            if index < self.tab {
                self.tab -= 1;
            }
        }
    }

    /// Others can go on editing the shared map while another one is shown.
    pub fn upload_hidden_changes(&mut self) {
        let mut renderer = self.renderer.lock().unwrap();
        for document in &mut self.other_docs {
            let changes = document.session.take_changes();
            // A full graphics card makes everything slower, and big maps need a gigabyte.
            if document.hidden_since.elapsed() > KEPT && !document.buffers.is_empty() {
                document.buffers = Buffers::released();
            }
            if !changes.is_empty() && !document.buffers.is_empty() {
                std::mem::swap(&mut renderer.map, &mut document.buffers);
                renderer.update(document.session.map(), &changes);
                std::mem::swap(&mut renderer.map, &mut document.buffers);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddmap::{Group, GroupProps, LayerProps};
    use session::Op;

    #[test]
    fn switching_keeps_the_order_of_tabs() {
        for from in 0..4 {
            for to in 0..4 {
                let mut others: Vec<usize> = (0..4).filter(|i| *i != from).collect();
                let (mut shown, mut tab) = (from, from);
                switch(&mut others, &mut tab, to, |new| {
                    std::mem::replace(&mut shown, new)
                });
                assert_eq!((shown, tab), (to, to));
                let order: Vec<_> = in_order(&shown, &others, tab).copied().collect();
                assert_eq!(order, [0, 1, 2, 3]);
            }
        }
    }

    #[test]
    fn kinds_of_layers_are_hidden_without_changing_the_eyes() {
        let mut session = Session::new(Map::default_map());
        let layer = |session: &mut Session, content| Layer {
            id: session.new_id(),
            props: LayerProps::default(),
            content,
        };
        let quads = layer(&mut session, LayerContent::Quads(vec![]));
        let content = LayerContent::Sounds {
            sound: None,
            sources: vec![],
        };
        let sounds = layer(&mut session, content);
        let [quads_id, sounds_id] = [quads.id, sounds.id];
        let group = Box::new(Group {
            id: session.new_id(),
            props: GroupProps::default(),
            layers: vec![quads, sounds],
        });
        session.edit("", Op::InsertGroup { index: 0, group });
        let mut document = Document::new(session, None);
        let game = document.selected.unwrap();
        document.hidden.insert(quads_id);
        let seen = |document: &Document| {
            let unseen = document.unseen();
            [game, quads_id, sounds_id].map(|id| !unseen.contains(&id))
        };
        assert_eq!(seen(&document), [true, false, true]);
        document.show_sounds = false;
        assert_eq!(seen(&document), [true, false, false]);
        document.show_sounds = true;
        document.shown = Shown::Design;
        assert_eq!(seen(&document), [false, false, true]);
        document.shown = Shown::Game;
        assert_eq!(seen(&document), [true, false, false]);
        document.shown = Shown::All;
        assert_eq!(seen(&document), [true, false, true]);
    }

    #[test]
    fn layers_of_hidden_groups_are_not_seen() {
        let (mut document, layers) = grouped(&[([0, 0], [100, 100]), ([0, 0], [100, 100])]);
        let map = document.session.map();
        let game = map.physics_layer(TilesKind::Game).unwrap().id;
        let game_group = map.game_group().unwrap().id;
        document.hidden.insert(game_group);
        assert!(document.unseen().contains(&game));
        assert!(!document.unseen().contains(&layers[0][0]));
        // The layers keep their own eyes.
        assert!(!document.hidden.contains(&game));
        document.hidden.remove(&game_group);
        assert!(!document.unseen().contains(&game));
    }

    /// A document with groups of two layers each, in front of the group with the game layer
    fn grouped(groups: &[([i32; 2], [i32; 2])]) -> (Document, Vec<[Id; 2]>) {
        let mut session = Session::new(Map::default_map());
        let mut layers = vec![];
        for (index, (offset, parallax)) in groups.iter().enumerate() {
            let ids = [session.new_id(), session.new_id()];
            let layer = |id| Layer {
                id,
                props: LayerProps::default(),
                content: LayerContent::Quads(vec![]),
            };
            let group = Box::new(Group {
                id: session.new_id(),
                props: GroupProps {
                    offset: *offset,
                    parallax: *parallax,
                    ..Default::default()
                },
                layers: ids.map(layer).into(),
            });
            let index = index as u32;
            assert!(session.edit("", session::Op::InsertGroup { index, group }));
            layers.push(ids);
        }
        (Document::new(session, None), layers)
    }

    #[test]
    fn layers_of_groups_that_move_together_can_be_selected() {
        let groups = [([0; 2], [100; 2]), ([0; 2], [50; 2]), ([40, -17], [100; 2])];
        let (mut doc, layers) = grouped(&groups);
        let [[a, b], [c, _], [d, e]] = layers[..] else {
            panic!()
        };
        doc.select_layers(vec![d]);
        assert!(doc.toggle_layer(b));
        assert!(!doc.toggle_layer(c), "another parallax");
        // In the order of the map, while the first one stays the selected one
        assert_eq!((doc.selected_layers(), doc.selected), (vec![b, d], Some(d)));
        assert!(doc.toggle_layer(d));
        assert_eq!((doc.selected_layers(), doc.selected), (vec![b], Some(b)));
        // The next one is in another group, and the one that does not fit is left out.
        let all: Vec<Id> = doc.session.map().layers().map(|l| l.id).collect();
        doc.extend_selection(1, &[a, b, e]);
        assert_eq!(doc.selected_layers(), [b, e], "only what is listed");
        doc.select_layers(vec![b]);
        doc.extend_selection(1, &all);
        assert_eq!(doc.selected_layers(), [b, d]);
        doc.extend_selection(1, &all);
        assert_eq!(doc.selected_layers(), [b, d, e]);
        doc.select_layers(vec![a]);
        doc.extend_selection(-1, &all);
        assert_eq!(doc.selected_layers(), [a]);
        // From the group at 40, -17 to the one at 0, 0
        assert_eq!(doc.layer_offset(b), [0, 0]);
        assert_eq!(doc.layer_offset(d), [-40, 17]);
        assert_eq!(doc.tile_offset(d), [-1, 1]);
    }

    #[test]
    fn several_groups_can_be_selected() {
        let groups = [([0; 2], [100; 2]), ([0; 2], [50; 2]), ([40, -17], [100; 2])];
        let (mut doc, layers) = grouped(&groups);
        let ([a, b], [d, e]) = (layers[0], layers[2]);
        doc.select_layers(vec![d]);
        assert!(doc.toggle_layers(&[a, b]));
        assert_eq!(
            (doc.selected_layers(), doc.selected),
            (vec![a, b, d], Some(d))
        );
        assert!(!doc.toggle_layers(&layers[1]), "another parallax");
        assert!(doc.toggle_layers(&[d, e]));
        assert_eq!(doc.selected_layers(), [a, b, d, e], "the rest of a group");
        assert!(doc.toggle_layers(&[d, e]));
        assert_eq!((doc.selected_layers(), doc.selected), (vec![a, b], Some(a)));
        assert!(doc.toggle_layers(&[a, b]));
        assert_eq!(doc.selected_layers(), [a, b], "the last group");
    }

    #[test]
    fn a_changed_parallax_separates_layers() {
        let (mut doc, layers) = grouped(&[([0; 2], [100; 2]), ([0; 2], [100; 2])]);
        let (a, b) = (layers[0][0], layers[1][0]);
        doc.select_layers(vec![a, b]);
        assert_eq!(doc.selected_layers(), [a, b]);
        let group = &doc.session.map().groups[1];
        let mut props = group.props.clone();
        props.parallax = [100, 90];
        let op = session::Op::SetGroupProps {
            group: group.id,
            props,
        };
        assert!(doc.session.edit("", op));
        assert_eq!(doc.selected_layers(), [a]);
    }

    #[test]
    fn only_equal_names_are_numbered() {
        let names = ["Unnamed", "a", "Unnamed", "b"].map(String::from).to_vec();
        assert_eq!(distinct(names), ["Unnamed (1)", "a", "Unnamed (2)", "b"]);
    }
}
