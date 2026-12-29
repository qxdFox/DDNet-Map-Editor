//! The open maps. One of them is shown, the others keep their state until their tab is selected.

use crate::app::Editor;
use crate::camera::Camera;
use crate::render::Buffers;
use ddmap::{Id, Map, TilesKind};
use eframe::egui::Popup;
use session::{Change, Session};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// An open map and how it is shown
pub struct Document {
    /// Stays the same, while the position of the tab can change
    pub id: u64,
    pub session: Session,
    pub path: Option<PathBuf>,
    pub saved_revision: u64,
    pub autosaved_revision: u64,
    /// Number of times it is being saved right now
    pub saving: usize,
    pub close_after_save: bool,
    /// A new map, which makes room for the next one that is opened if it was never edited
    blank: bool,

    pub camera: Camera,
    pub selected: Option<Id>,
    pub selected_image: Option<Id>,
    pub selected_sound: Option<Id>,
    /// Hidden groups and layers, only on this computer
    pub hidden: HashSet<Id>,
    pub collapsed: HashSet<Id>,
    /// What the automapper of a layer looks at. DDNet does not save this either.
    pub automap_references: HashMap<Id, usize>,
    pub show_detail: bool,
    pub animate: bool,
    pub millis: f64,
    pub animation_speed: f64,
    pub proof: crate::proof::State,
    pub envelopes: crate::envelope_panel::State,
    pub server_settings: crate::server_settings::State,
    /// What the renderer needs for this map, while it is not shown
    buffers: Buffers,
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
            saving: 0,
            close_after_save: false,
            blank: false,
            camera: Camera::default(),
            selected: None,
            selected_image: None,
            selected_sound: None,
            hidden: HashSet::new(),
            collapsed: HashSet::new(),
            automap_references: HashMap::new(),
            show_detail: true,
            animate: false,
            millis: 0.0,
            animation_speed: 1.0,
            proof: Default::default(),
            envelopes: Default::default(),
            server_settings: Default::default(),
            buffers: Default::default(),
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

    pub fn select_game_layer(&mut self) {
        let game = self.session.map().physics_layer(TilesKind::Game);
        self.selected = game.map(|l| l.id);
    }

    pub fn is_modified(&self) -> bool {
        self.session.revision() != self.saved_revision
    }

    /// Name of the file without its extension
    pub fn file_name(&self) -> String {
        let name = self.path.as_ref().and_then(|p| p.file_stem());
        name.map_or("unnamed".into(), |n| n.to_string_lossy().into_owned())
    }

    fn name(&self) -> String {
        match &self.path {
            Some(_) => self.file_name(),
            None => "Unnamed".into(),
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
        self.doc.session.end_group();
        self.doc.envelopes.stop();
        let mut old = std::mem::replace(&mut self.doc, new);
        let mut renderer = self.renderer.lock().unwrap();
        old.buffers = std::mem::replace(&mut renderer.map, std::mem::take(&mut self.doc.buffers));
        drop(renderer);
        old.buffers.forget_tools();
        // The brush stays, to copy from one map to another. Envelopes are not the same there.
        for quad in &mut self.quad_brush {
            (quad.pos_env, quad.color_env) = (None, None);
        }
        for source in &mut self.source_brush {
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
            if !changes.is_empty() {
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
    fn only_equal_names_are_numbered() {
        let names = ["Unnamed", "a", "Unnamed", "b"].map(String::from).to_vec();
        assert_eq!(distinct(names), ["Unnamed (1)", "a", "Unnamed (2)", "b"]);
    }
}
