//! The window with everything that was changed in a coop session. Earlier states are shown in a tab
//! of their own, and the host can bring them back.

use crate::app::Editor;
use crate::assets;
use crate::coop::peer_color;
use crate::documents::Document;
use crate::widgets::{Look, button_row};
use ddmap::Map;
use eframe::egui::*;
use session::diff::diff;
use session::history::History;
use session::{Op, Session};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

const EXTENSION: &str = "history";
/// How many files are kept
const KEEP: usize = 20;
const ROW: f32 = 15.0;

#[derive(Default)]
pub struct State {
    pub open: bool,
    shown: Option<Shown>,
    loading: Option<Receiver<Result<Shown, String>>>,
}

struct Shown {
    history: Arc<Mutex<History>>,
    /// Name of the map
    name: String,
    /// The open map that it belongs to, if it is not from a file
    document: Option<u64>,
    /// After how many edits the chosen state is
    selected: Option<usize>,
    /// The tab with an earlier state, and which one it is
    preview: Option<(u64, usize)>,
    /// The line was clicked, which also shows the tab if it is there already
    clicked: bool,
    task: Option<Receiver<Done>>,
}

/// What was calculated in the background
enum Done {
    Preview(usize, Box<Map>),
    /// The edits that lead there, and what to say about it
    Restore(Vec<Op>, String),
}

impl Shown {
    fn new(history: Arc<Mutex<History>>, name: String, document: Option<u64>) -> Self {
        Self {
            history,
            name,
            document,
            selected: None,
            preview: None,
            clicked: false,
            task: None,
        }
    }

    fn start(&mut self, ctx: &Context, work: impl FnOnce() -> Done + Send + 'static) {
        let (sender, receiver) = channel();
        let ctx = ctx.clone();
        self.task = Some(receiver);
        std::thread::spawn(move || {
            let _ = sender.send(work());
            ctx.request_repaint();
        });
    }
}

fn clock(millis: u64) -> String {
    let time = UNIX_EPOCH + Duration::from_millis(millis);
    let time = chrono::DateTime::<chrono::Local>::from(time);
    time.format("%H:%M:%S").to_string()
}

fn folder() -> Option<PathBuf> {
    Some(assets::data_folder()?.join("history"))
}

/// Whether a file has the form "name_seconds.history", as only those are ever removed. Returns the
/// seconds.
fn file_time(path: &Path) -> Option<u64> {
    let name = path.file_name()?.to_str()?;
    let name = name.strip_suffix(EXTENSION)?.strip_suffix('.')?;
    let (_, time) = name.rsplit_once('_')?;
    let valid = time.len() == 10 && time.bytes().all(|b| b.is_ascii_digit());
    valid.then(|| time.parse().ok())?
}

/// Removes the oldest files until there is room for a new one.
fn remove_old(folder: &Path, keep: usize) {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = files.map(|f| f.path());
    let mut files: Vec<_> = files.filter_map(|f| Some((file_time(&f)?, f))).collect();
    files.sort();
    let excess = files.len().saturating_sub(keep);
    for (_, file) in &files[..excess] {
        let _ = std::fs::remove_file(file);
    }
}

fn load(path: &Path) -> Result<Shown, String> {
    let history = History::read(path)
        .map_err(|e| format!("Could not open the history '{}': {e}", path.display()))?;
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let name = match name.rsplit_once('_') {
        Some((name, _)) if file_time(path).is_some() => name.to_owned(),
        _ => name.into_owned(),
    };
    Ok(Shown::new(Arc::new(Mutex::new(history)), name, None))
}

impl Editor {
    /// Shows what happens in a session that starts now, and writes it to a file.
    pub fn start_history(&mut self, history: Arc<Mutex<History>>) {
        let name = self.doc.file_name();
        // An earlier state can be hosted as well.
        self.doc.session.set_read_only(false);
        if let Some(folder) = folder() {
            remove_old(&folder, KEEP - 1);
            let time = UNIX_EPOCH.elapsed().unwrap_or_default().as_secs();
            let files = (time..).map(|t| folder.join(format!("{name}_{t}.{EXTENSION}")));
            let file = files.into_iter().find(|f| !f.exists()).unwrap();
            history.lock().unwrap().write_to(file);
        }
        self.history.shown = Some(Shown::new(history, name, Some(self.doc.id)));
    }

    fn choose_history(&mut self) {
        let path = match cfg!(feature = "script") {
            true => assets::choose_file("Histories", &[EXTENSION], "maps"),
            false => {
                let dialog = rfd::FileDialog::new().add_filter("Histories", &[EXTENSION]);
                match folder().filter(|f| f.is_dir()) {
                    Some(folder) => dialog.set_directory(folder),
                    None => dialog,
                }
                .pick_file()
            }
        };
        let Some(path) = path else { return };
        let (sender, receiver) = channel();
        let ctx = self.ctx.clone();
        self.history.loading = Some(receiver);
        std::thread::spawn(move || {
            let _ = sender.send(load(&path));
            ctx.request_repaint();
        });
    }

    pub fn update_history(&mut self) {
        match self.history.loading.as_ref().map(Receiver::try_recv) {
            Some(Ok(loaded)) => {
                self.history.loading = None;
                match loaded {
                    Ok(shown) => self.history.shown = Some(shown),
                    Err(problem) => self.notify(problem),
                }
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.history.loading = None;
                self.notify("Could not open the history.".into());
            }
            _ => {}
        }
        self.update_preview_tabs();
        let Some(shown) = &mut self.history.shown else {
            return;
        };
        match shown.task.as_ref().map(Receiver::try_recv) {
            Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(Done::Preview(edits, map))) => {
                shown.task = None;
                self.show_preview(edits, *map);
            }
            Some(Ok(Done::Restore(ops, text))) => {
                shown.task = None;
                self.restore(ops, text);
            }
            Some(Err(TryRecvError::Disconnected)) => {
                (shown.task, shown.selected) = (None, None);
                self.notify("The earlier state could not be calculated.".into());
            }
            None => {}
        }
        let Some(shown) = &mut self.history.shown else {
            return;
        };
        let Some(edits) = shown.selected.filter(|_| shown.task.is_none()) else {
            return;
        };
        let clicked = std::mem::take(&mut shown.clicked);
        match shown.preview {
            Some((id, shown)) if shown == edits => {
                if clicked {
                    self.select_document(id);
                }
            }
            _ => {
                let replay = shown.history.lock().unwrap().state(edits);
                shown.start(&self.ctx, move || {
                    Done::Preview(edits, Box::new(replay.run()))
                });
            }
        }
    }

    /// Tabs with an earlier state can only be edited once they are saved as a map of their own.
    fn update_preview_tabs(&mut self) {
        let shared = self.shared_document();
        let mut refused = false;
        for document in std::iter::once(&mut self.doc).chain(&mut self.other_docs) {
            if document.title.is_none() || Some(document.id) == shared {
                continue;
            }
            refused |= document.session.take_refused();
            if document.path.is_some() {
                document.title = None;
                document.session.set_read_only(false);
            }
        }
        if refused {
            self.notify("This is an earlier state. You can copy from it with the brush, or save it as a map to edit it.".into());
        }
        let preview = self.history.shown.as_ref().and_then(|s| s.preview);
        let Some((id, _)) = preview else { return };
        let is_preview = |d: &Document| d.id == id && d.title.is_some();
        let stays = Some(id) != shared && self.documents().any(is_preview);
        if let Some(shown) = self.history.shown.as_mut().filter(|_| !stays) {
            (shown.preview, shown.selected) = (None, None);
        }
    }

    fn show_preview(&mut self, edits: usize, map: Map) {
        let Some(shown) = &mut self.history.shown else {
            return;
        };
        let old = shown.preview.map(|p| p.0);
        let (name, live) = (format!("{} history", shown.name), shown.document);
        if let Some(document) = old.and_then(|id| self.document_mut(id)) {
            // Only what is different is sent to the graphics card.
            document.session.rejoin(map, 0, 0);
            document.session.go_offline();
            document.session.set_read_only(true);
            document.saved_revision = document.session.revision();
            let id = document.id;
            self.set_preview(id, edits);
            return self.select_document(id);
        }
        let mut document = Document::new(Session::new(map), None);
        document.session.set_read_only(true);
        document.title = Some(name);
        if let Some(live) = live.and_then(|id| self.document_mut(id)) {
            document.camera = live.camera.clone();
            document.selected = live.selected;
            document.hidden = live.hidden.clone();
        }
        self.set_preview(document.id, edits);
        self.open(document);
    }

    fn set_preview(&mut self, document: u64, edits: usize) {
        if let Some(shown) = &mut self.history.shown {
            shown.preview = Some((document, edits));
        }
    }

    /// Does this like any other edit, so everybody gets it and it can be undone.
    fn restore(&mut self, ops: Vec<Op>, text: String) {
        let live = self.history.shown.as_ref().and_then(|s| s.document);
        let Some(document) = live.and_then(|id| self.document_mut(id)) else {
            return;
        };
        if ops.is_empty() {
            return self.notify("The map is already like that.".into());
        }
        let id = document.id;
        document.session.end_group();
        document.session.begin_group(&text);
        let mut done = ops;
        done.retain(|op| document.session.edit(&text, op.clone()));
        document.session.end_group();
        if let (Some(first), Some(shown)) = (done.first(), &self.history.shown) {
            let mut history = shown.history.lock().unwrap();
            history.announce(first.clone(), done.len(), text.clone());
        }
        self.select_document(id);
        self.notify(format!("{text}. Undo works as usual."));
    }

    pub fn history_window(&mut self) {
        if !self.history.open {
            return;
        }
        let mut open = true;
        let ctx = self.ctx.clone();
        Window::new("Session history")
            .open(&mut open)
            .collapsible(false)
            .default_size([330.0, 320.0])
            .default_pos([340.0, 80.0])
            .show(&ctx, |ui| self.history_content(ui));
        self.history.open &= open;
    }

    fn history_content(&mut self, ui: &mut Ui) {
        let mut choose = false;
        ui.horizontal(|ui| {
            match &self.history.shown {
                Some(shown) => ui.strong(&shown.name),
                None => ui.label("No session yet"),
            };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                choose = ui.small_button("Open older").clicked();
            });
        });
        if let Some(mut shown) = self.history.shown.take() {
            let current = self.documents().find(|d| Some(d.id) == shown.document);
            shown.show(ui, current.map(|d| d.session.map()));
            self.history.shown = Some(shown);
        } else {
            ui.weak("Changes are recorded while you host.");
        }
        if self.history.loading.is_some() {
            ui.label("Opening...");
        }
        if choose {
            self.choose_history();
        }
    }
}

impl Shown {
    /// `current` is the map as it is now, if it is still open.
    fn show(&mut self, ui: &mut Ui, current: Option<&Map>) {
        let shared = self.history.clone();
        let history = shared.lock().unwrap();
        if let Some(problem) = history.problem() {
            let text = format!("The file with the history could not be written: {problem}");
            ui.colored_label(ui.visuals().warn_fg_color, text);
        }
        let steps = history.steps();
        let height = (ui.available_height() - 75.0).max(80.0);
        // The newest first, and the start at the end
        ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([false; 2])
            .show_rows(ui, ROW, steps.len() + 1, |ui, rows| {
                for row in rows {
                    let step = steps.len().checked_sub(row + 1).map(|i| &steps[i]);
                    let end = step.map_or(0, |s| s.end);
                    let mut text = text::LayoutJob::default();
                    let mut add = |part: &str, color| {
                        let format = TextFormat::simple(FontId::proportional(10.0), color);
                        text.append(part, 0.0, format);
                    };
                    let color = ui.visuals().text_color();
                    match step {
                        Some(step) => {
                            add(&clock(step.time), ui.visuals().weak_text_color());
                            let name = format!("  {}  ", history.name(step.person));
                            add(&name, peer_color(step.person));
                            add(&step.text().replace(['\n', '\r'], " "), color);
                        }
                        None => add("Start of the session", color),
                    }
                    let size = vec2(ui.available_width(), ROW);
                    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                    text.wrap = text::TextWrapping::truncate_at_width(size.x - 6.0);
                    let chosen = self.selected == Some(end);
                    if chosen || response.hovered() {
                        let fill = match chosen {
                            true => crate::widgets::chosen_color(),
                            false => ui.visuals().widgets.hovered.weak_bg_fill,
                        };
                        ui.painter().rect_filled(rect, 3.0, fill);
                    }
                    let text = ui.fonts(|f| f.layout_job(text));
                    let at = rect.left_center() + vec2(3.0, -text.size().y / 2.0);
                    ui.painter().galley(at, text, color);
                    if response.hovered() {
                        let tooltip = "Show the map as it was after that, in a tab of its own.";
                        crate::widgets::set_tooltip(ui.ctx(), tooltip);
                    }
                    if response.clicked() {
                        self.selected = Some(end);
                        self.clicked = true;
                    }
                }
            });
        ui.add_space(3.0);
        let selected = self.selected;
        let step = steps.iter().find(|s| Some(s.end) == selected);
        let moment = step.map_or("the start".into(), |s| clock(s.time));
        let ready = self.task.is_none() && selected.is_some() && current.is_some();
        let tooltip = match (selected, current) {
            (_, None) => "Copy from the tab with the brush, or save it as a map.".into(),
            (None, _) => "Choose a moment first.".into(),
            _ => format!("Makes the map as it was at {moment}, for everybody."),
        };
        let button = ("Restore", Look::enabled(ready), tooltip.as_str());
        let restore = button_row(ui, ROW, "restore", &[button]).is_some();
        let (Some(selected), Some(current), true) = (selected, current, ready) else {
            return;
        };
        if restore {
            let (replay, current) = (history.state(selected), current.clone());
            let text = format!("Restored the map from {moment}");
            self.start(ui.ctx(), move || {
                Done::Restore(diff(&current, &replay.run()), text)
            });
        }
        let people = history.people_since(selected);
        for people in people.chunks(3) {
            let texts = people.iter().map(|(_, name)| {
                let tooltip = format!("Reverts only what {name} has done since {moment}.");
                (format!("Revert {name}"), tooltip)
            });
            let texts: Vec<_> = texts.collect();
            let buttons = texts.iter().map(|(t, tip)| (&**t, Look::Normal, &**tip));
            let buttons: Vec<_> = buttons.collect();
            let id = format!("revert {}", people[0].0);
            if let Some(i) = button_row(ui, ROW, &id, &buttons) {
                let (person, name) = &people[i];
                let person = *person;
                let (replay, current) = (history.since(selected), current.clone());
                let text = format!("Reverted what {name} has done since {moment}");
                self.start(ui.ctx(), move || {
                    let without = replay.without(person, current.clone());
                    Done::Restore(diff(&current, &without), text)
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_oldest_own_files_are_removed() {
        let name = format!("ddmap-histories-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let names = [
            "b_1700000001.history",
            "a_b_1700000003.history",
            "a_1700000002.history",
            "a_17.history",
            "my own.history",
            "a_1700000000.map",
        ];
        for name in names {
            std::fs::write(folder.join(name), "").unwrap();
        }
        remove_old(&folder, 2);
        let left = names.map(|n| folder.join(n).exists());
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(left, [false, true, true, true, true, true]);
    }
}
