//! State of the editor, files, shortcuts and the overall layout.

use crate::documents::Document;
use crate::documents::Shown;
use crate::draw_tools::TOOLS;
use crate::held_button::HeldButton;
use crate::held_mouse::HeldMouse;
use crate::keybinds::{BINDS, Bind};
use crate::keys::Queue;
use crate::map_sizes::MapSizes;
use crate::mouse_cursor::MouseCursor;
use crate::render::Renderer;
use crate::settings::{self, Settings};
use crate::widgets::*;
use crate::{assets, canvas, coop};
use ddmap::{Layer, Map, Quad, SoundSource};
use eframe::egui::*;
use session::Session;
use session::brush::{Brush, Numbers};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const APP_ID: &str = "DDNet Map Editor";
/// Settings can change many times in a row, for example while typing.
const SAVE_SETTINGS_AFTER: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Layers,
    Images,
    Sounds,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Panel {
    None,
    Envelopes,
    ServerSettings,
    History,
    Log,
}

/// Things that would lose unsaved changes.
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Close(u64),
    Quit,
}

/// Where a map is saved
#[derive(Clone, Copy, PartialEq)]
pub enum SaveTo {
    SameFile,
    NewFile,
    Copy,
}

/// How the numbers of tiles are shown
#[derive(Clone, Copy, PartialEq)]
pub enum TileInfo {
    Off,
    Decimal,
    Hex,
}

/// A map and warnings about it
type Loaded = Result<(Map, Vec<String>), String>;

struct Saved {
    path: PathBuf,
    /// The map still belongs to its old file.
    is_copy: bool,
    revision: u64,
    document: u64,
    result: Result<(), String>,
}

pub struct Editor {
    pub ctx: Context,
    pub pace: crate::pace::Pace,
    pub debug_info: crate::debug_info::State,
    /// Its name, and how it is used
    pub graphics_card: String,
    /// The map that is shown
    pub doc: Document,
    /// The other open maps in the order of their tabs
    pub other_docs: Vec<Document>,
    /// Which tab `doc` has
    pub tab: usize,
    /// Scrolls to the selected tab.
    pub reveal_tab: bool,
    saves: (Sender<Saved>, Receiver<Saved>),
    /// The file, and the map that it is added to instead of opening it
    loading: Option<(PathBuf, Option<u64>, Receiver<Loaded>)>,
    /// Maps to open after that one
    pub load_next: VecDeque<(PathBuf, Option<u64>)>,
    autosaved: Instant,

    pub renderer: Arc<Mutex<Renderer>>,

    /// What is painted: one for each of the layers it was taken from
    pub brush: Vec<Brush>,
    pub draw_tools: crate::draw_tools::State,
    /// Quads to be placed, relative to the mouse, for each layer. Nothing if all would be empty.
    pub quad_brush: Vec<Vec<Quad>>,
    pub source_brush: Vec<Vec<SoundSource>>,
    pub player: crate::audio::Player,
    pub sound_symbol: TextureHandle,
    pub brush_slots: [Vec<Brush>; 10],
    /// They can be inserted into the envelopes of all open maps.
    pub copied_points: crate::envelopes::Copied,
    pub entities: crate::entities::Entities,
    /// The number to look for in teleporters, switches and tune zones, and where it was found last
    pub search: crate::numbers::Search,
    pub layer_drag: Option<crate::layer_list::Drag>,
    /// How far the button for it moves the tiles of a layer
    pub shift_by: i32,
    pub numbers: Numbers,
    pub destructive: bool,
    pub text_mode: Option<crate::text_mode::TextMode>,
    pub canvas: canvas::State,
    pub picker_pinned: bool,
    /// The animation waits while its time is being edited.
    pub hold_time: bool,
    /// Whether moving quads changes their envelopes, see quads/record.rs
    pub recording: bool,
    /// When the animation went on for the last time, in seconds
    animated: f64,
    pub held_mouse: HeldMouse,
    pub mouse_cursor: MouseCursor,
    held_button: HeldButton,
    pub map_sizes: MapSizes,
    /// What is still being saved in the background, and tells when it is done
    pub exports: Vec<Receiver<String>>,

    pub mode: Mode,
    /// The list has to scroll to what is selected.
    pub reveal_selected: bool,
    /// The next frame continues in the search bar.
    pub focus_search: bool,
    pub panel: Panel,
    pub toolbox_width: f32,
    pub panel_height: f32,
    pub tile_info: TileInfo,
    /// Opens the values of new tiles.
    pub open_numbers: bool,
    pub show_interface: bool,
    pub settings: Settings,
    /// When they were changed, until they are saved
    settings_changed: Option<Instant>,
    pub more_settings: crate::more_settings::State,
    /// The maps that the next start would open
    last_maps: Vec<PathBuf>,
    pub rule_files: crate::automap::RuleFiles,
    /// How far the brush is rotated at once
    pub quarter_turns: usize,

    pub play: Option<crate::play::Play>,
    /// The test of others, as seen from the editor
    pub watched: Option<crate::watched::Watched>,
    /// Of the game, see [`Self::pictures`]
    pub player_assets: crate::player_assets::PlayerAssets,
    pub render_state: eframe::egui_wgpu::RenderState,
    /// The game of the others is on its way or already played.
    pub joining: crate::play::Joining,
    /// Who tests the map in coop, by their place in the game
    pub testers: session::net::Players,
    /// The commands and settings of DDNet's client, once they are needed
    pub ddnet: Option<client::Client>,
    pub console: crate::console::Console,
    pub chat: coop::Chat,
    /// Keys as DDNet knows them
    pub keys: Queue,
    pub coop: Option<coop::Coop>,
    pub coop_form: coop::Form,
    pub history: crate::history::State,
    pub autosaves: crate::autosaves::State,
    pub map_check: crate::map_check::State,
    confirm: Option<Action>,
    pub dialog: Option<crate::tools::Dialog>,
    pub prompt: Option<crate::prompt::Prompt>,
    pub pipette: Option<crate::pipette::Pipette>,
    /// Picked with the pipette, the last one first
    pub saved_colors: [[u8; 4]; 8],
    /// What the prompt did last
    pub last_action: String,
    /// Kept away from the buttons
    tab_events: Vec<Event>,
    may_quit: bool,
    pub message: Option<(String, Instant)>,
    pub log: Vec<String>,
    pub background: TextureHandle,
    #[cfg(feature = "script")]
    script: Option<crate::script::Script>,
}

pub fn load_texture(ctx: &Context, name: &str) -> TextureHandle {
    let pixels = assets::editor_image(name);
    let size = [pixels.width as usize, pixels.height as usize];
    let options = TextureOptions {
        wrap_mode: TextureWrapMode::Repeat,
        ..TextureOptions::LINEAR
    };
    ctx.load_texture(
        name,
        ColorImage::from_rgba_unmultiplied(size, &pixels.data),
        options,
    )
}

/// Writes to a temporary file first, so that a crash never leaves a broken map behind.
fn write_map(map: &Map, path: &Path) -> Result<(), String> {
    // Packing keeps all threads busy, and drawing must not wait for the shared ones.
    static THREADS: OnceLock<rayon::ThreadPool> = OnceLock::new();
    let threads = THREADS.get_or_init(|| rayon::ThreadPoolBuilder::new().build().expect("threads"));
    let bytes = threads.install(|| map.write()).map_err(|e| e.to_string())?;
    let mut name = path.file_name().unwrap_or_default().to_owned();
    // The same file can be saved twice at once.
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    name.push(format!(".{}-{number}.tmp", std::process::id()));
    let temporary = path.with_file_name(name);
    let result = std::fs::write(&temporary, bytes).and_then(|_| std::fs::rename(&temporary, path));
    result.map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        e.to_string()
    })
}

fn write_autosave(map: &Map, folder: &Path, name: &str, keep: usize) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    // Several open maps can have the same name.
    let paths = (time.as_secs()..).map(|time| folder.join(format!("{name}_{time}.map")));
    let path = paths.into_iter().find(|p| !p.exists()).unwrap();
    write_map(map, &path)?;
    // Only files that match our own naming scheme are ever removed.
    let mut old: Vec<PathBuf> = std::fs::read_dir(folder)
        .map_err(|e| e.to_string())?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            let time = file
                .strip_prefix(name)
                .and_then(|f| f.strip_prefix('_')?.strip_suffix(".map"));
            time.is_some_and(|t| t.len() == 10 && t.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    old.sort();
    for path in old.iter().rev().skip(keep) {
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}

impl Editor {
    pub fn new(cc: &eframe::CreationContext, mut paths: Vec<PathBuf>, keys: Queue) -> Self {
        setup(&cc.egui_ctx);
        let state = cc
            .wgpu_render_state
            .as_ref()
            .expect("the wgpu renderer is always used");
        let card = state.adapter.get_info();
        let folder = assets::data_folder();
        let settings = Settings::load(folder.as_deref(), assets::ddnet_folder().as_deref());
        if paths.is_empty() && settings.reopen_maps {
            paths = settings::load_last_maps(folder.as_deref());
        }
        let editor = Self {
            ctx: cc.egui_ctx.clone(),
            debug_info: Default::default(),
            graphics_card: format!("{} ({})", card.name, card.backend),
            pace: crate::pace::Pace::start(cc.egui_ctx.clone()),
            doc: Document::blank(),
            other_docs: vec![],
            tab: 0,
            reveal_tab: false,
            saves: channel(),
            loading: None,
            load_next: paths.into_iter().map(|p| (p, None)).collect(),
            autosaved: Instant::now(),
            renderer: Arc::new(Mutex::new(Renderer::new(state))),
            brush: vec![],
            draw_tools: Default::default(),
            quad_brush: vec![],
            source_brush: vec![],
            player: Default::default(),
            sound_symbol: load_texture(&cc.egui_ctx, "audio_source"),
            brush_slots: Default::default(),
            copied_points: Default::default(),
            entities: Default::default(),
            search: Default::default(),
            layer_drag: None,
            shift_by: 1,
            numbers: Numbers::default(),
            destructive: true,
            text_mode: None,
            canvas: Default::default(),
            picker_pinned: false,
            hold_time: false,
            recording: false,
            animated: 0.0,
            held_mouse: HeldMouse::default(),
            mouse_cursor: MouseCursor::new(&cc.egui_ctx),
            held_button: HeldButton::default(),
            map_sizes: MapSizes::default(),
            exports: vec![],
            mode: Mode::Layers,
            reveal_selected: false,
            focus_search: false,
            panel: Panel::None,
            toolbox_width: 100.0,
            panel_height: 250.0,
            tile_info: TileInfo::Off,
            open_numbers: false,
            show_interface: true,
            settings,
            settings_changed: None,
            more_settings: Default::default(),
            last_maps: vec![],
            rule_files: Default::default(),
            quarter_turns: 1,
            play: None,
            watched: None,
            player_assets: Default::default(),
            render_state: state.clone(),
            joining: Default::default(),
            testers: vec![],
            ddnet: None,
            console: Default::default(),
            chat: Default::default(),
            keys,
            coop: None,
            coop_form: Default::default(),
            history: Default::default(),
            autosaves: Default::default(),
            map_check: Default::default(),
            confirm: None,
            dialog: None,
            prompt: None,
            pipette: None,
            saved_colors: crate::pipette::default_colors(),
            last_action: String::new(),
            tab_events: vec![],
            may_quit: false,
            message: None,
            log: vec![],
            background: load_texture(&cc.egui_ctx, "background_noise"),
            #[cfg(feature = "script")]
            script: crate::script::Script::from_env(),
        };
        set_dark_mode(&editor.ctx, editor.settings.dark_mode);
        editor
    }

    /// Applies and remembers settings that were changed.
    pub fn change_settings(&mut self, settings: Settings) {
        self.settings = settings;
        set_dark_mode(&self.ctx, self.settings.dark_mode);
        self.settings_changed = Some(Instant::now());
    }

    pub fn toggle_debug_info(&mut self) {
        let mut settings = self.settings.clone();
        settings.show_fps ^= true;
        self.change_settings(settings);
    }

    fn save_settings(&mut self) {
        self.settings_changed = None;
        if let Err(e) = self.settings.save(assets::data_folder().as_deref()) {
            self.notify(format!("Could not save the settings: {e}"));
        }
    }

    fn update_settings(&mut self) {
        let changed = self.settings_changed;
        if changed.is_some_and(|time| time.elapsed() > SAVE_SETTINGS_AFTER) {
            self.save_settings();
        }
        // Remembered at once, so that they are also there after a crash.
        let opening = self.is_loading() || !self.load_next.is_empty();
        let open = || self.documents().filter_map(|d| d.path.as_ref());
        if self.settings.reopen_maps && !opening && !open().eq(&self.last_maps) {
            self.last_maps = open().cloned().collect();
            let folder = assets::data_folder();
            if let Err(e) = settings::save_last_maps(folder.as_deref(), &self.last_maps) {
                self.notify(format!("Could not remember the open maps: {e}"));
            }
        }
    }

    pub fn notify(&mut self, text: String) {
        self.log.push(text.clone());
        self.message = Some((text, Instant::now()));
    }

    /// Reads a map in the background, as big ones take a moment.
    fn load(&mut self, path: PathBuf, append_to: Option<u64>) {
        // Two tabs with the same file would overwrite each other's changes.
        let file = path.canonicalize().ok();
        let same = |d: &&Document| {
            let other = d.path.as_ref().and_then(|p| p.canonicalize().ok());
            other.is_some() && other == file
        };
        let open = self.documents().find(same).map(|d| d.id);
        if let (Some(id), None) = (open, append_to) {
            self.select_document(id);
            return self.notify(format!("'{}' is already open", path.display()));
        }
        let (sender, receiver) = channel();
        self.loading = Some((path.clone(), append_to, receiver));
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = std::fs::read(path)
                .map_err(|e| e.to_string())
                .and_then(|bytes| Map::parse(&bytes).map_err(|e| e.to_string()))
                .map(|(mut map, mut warnings)| {
                    warnings.extend(assets::resolve_external_images(&mut map));
                    (map, warnings)
                });
            let _ = sender.send(result);
            ctx.request_repaint();
        });
    }

    fn update_loading(&mut self) {
        let Some((path, append_to, receiver)) = &self.loading else {
            if let Some((path, append_to)) = self.load_next.pop_front() {
                self.load(path, append_to);
            }
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("the map could not be read".into()),
        };
        let (path, append_to) = (path.clone(), *append_to);
        self.loading = None;
        match result {
            Ok((map, warnings)) => {
                match append_to {
                    Some(document) => self.append(document, map, &path),
                    None => {
                        let mut document = Document::new(Session::new(map), None);
                        match crate::autosaves::title(&path) {
                            // It has to be saved somewhere else to be kept.
                            Some(title) => {
                                document.title = Some(title);
                                document.saved_revision = u64::MAX;
                            }
                            None => document.path = Some(path),
                        }
                        self.open(document);
                    }
                }
                if !warnings.is_empty() {
                    let text = format!(
                        "Opened with {} warnings, see the log. {}",
                        warnings.len(),
                        warnings[0]
                    );
                    self.log.extend(warnings);
                    self.message = Some((text, Instant::now()));
                }
            }
            Err(e) => self.notify(format!("Could not open '{}': {e}", path.display())),
        }
    }

    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }

    fn file_dialog(&self) -> rfd::FileDialog {
        let current = self
            .doc
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(Path::to_owned);
        let maps = || {
            assets::ddnet_folder()
                .map(|f| f.join("maps"))
                .filter(|f| f.is_dir())
        };
        let dialog = rfd::FileDialog::new().add_filter("Maps", &["map"]);
        match current.or_else(maps) {
            Some(folder) => dialog.set_directory(folder),
            None => dialog,
        }
    }

    /// Saves the map that is shown. Returns whether this was started.
    pub fn save(&mut self, to: SaveTo) -> bool {
        let path = match (&self.doc.path, to) {
            (Some(path), SaveTo::SameFile) => path.clone(),
            _ => {
                let name = format!("{}.map", self.doc.file_name());
                let path = match cfg!(feature = "script") {
                    true => assets::choose_target("Maps", "map", &name),
                    false => self.file_dialog().set_file_name(name).save_file(),
                };
                match path {
                    Some(path) => path,
                    None => return false,
                }
            }
        };
        // Compressing takes a while, so it happens in the background on a copy.
        let map = self.doc.session.map().clone();
        let (revision, document) = (self.doc.session.revision(), self.doc.id);
        let (sender, ctx) = (self.saves.0.clone(), self.ctx.clone());
        self.doc.saving += 1;
        std::thread::spawn(move || {
            let result = write_map(&map, &path);
            let _ = sender.send(Saved {
                path,
                is_copy: to == SaveTo::Copy,
                revision,
                document,
                result,
            });
            ctx.request_repaint();
        });
        true
    }

    fn update_saves(&mut self) {
        while let Ok(saved) = self.saves.1.try_recv() {
            let path = saved.path.display();
            let text = match &saved.result {
                Ok(()) => format!("Saved '{path}'"),
                Err(e) => format!("Could not save '{path}': {e}"),
            };
            self.notify(text);
            if saved.result.is_ok() && !saved.is_copy {
                self.map_sizes.file_saved(saved.document, &saved.path);
            }
            let Some(document) = self.document_mut(saved.document) else {
                continue;
            };
            document.saving -= 1;
            let close = std::mem::take(&mut document.close_after_save);
            if saved.result.is_ok() && !saved.is_copy {
                document.saved_revision = saved.revision;
                document.path = Some(saved.path);
                if close && !document.is_modified() {
                    self.close_document(saved.document);
                }
            }
        }
        let interval = Duration::from_secs(self.settings.autosave_minutes as u64 * 60);
        if !interval.is_zero() && self.autosaved.elapsed() > interval && self.is_idle() {
            self.autosaved = Instant::now();
            self.autosave();
        }
    }

    fn autosave(&mut self) {
        let mut maps = vec![];
        for document in std::iter::once(&mut self.doc).chain(&mut self.other_docs) {
            let revision = document.session.revision();
            if document.is_modified() && revision != document.autosaved_revision {
                maps.push((document.session.map().clone(), document.file_name()));
            }
            document.autosaved_revision = revision;
        }
        if maps.is_empty() {
            return;
        }
        let keep = self.settings.autosave_count as usize;
        std::thread::spawn(move || {
            for (map, name) in maps {
                let folder = assets::data_folder().ok_or("no data folder".to_owned());
                let saved = folder.and_then(|f| write_autosave(&map, &f.join("auto"), &name, keep));
                if let Err(e) = saved {
                    eprintln!("Autosave failed: {e}");
                }
            }
        });
    }

    pub fn new_map(&mut self) {
        self.open(Document::blank());
    }

    pub fn choose_maps(&mut self) {
        if let Some(paths) = self.file_dialog().pick_files() {
            self.load_next.extend(paths.into_iter().map(|p| (p, None)));
        }
    }

    pub fn choose_map_to_append(&mut self) {
        let path = match cfg!(feature = "script") {
            true => assets::choose_file("Maps", &["map"], "maps"),
            false => self.file_dialog().pick_file(),
        };
        self.load_next.extend(path.map(|p| (p, Some(self.doc.id))));
    }

    fn append(&mut self, document: u64, map: Map, path: &Path) {
        let Some(document) = self.document_mut(document) else {
            return;
        };
        let name = path.display();
        let text = match session::append::append(&mut document.session, map) {
            Ok(()) => format!("Added '{name}'"),
            Err(e) => format!("Could not add '{name}'. {e}"),
        };
        self.notify(text);
    }

    /// Closes a map, after asking if that would lose changes.
    pub fn close_map(&mut self, id: u64) {
        let Some(document) = self.documents().find(|d| d.id == id) else {
            return;
        };
        if document.saving > 0 {
            self.notify("This map is still being saved.".into());
        } else if document.is_modified() || self.is_shared(id) {
            self.select_document(id);
            self.confirm = Some(Action::Close(id));
        } else {
            self.close_document(id);
        }
    }

    pub fn quit(&mut self) {
        let unsaved = |d: &Document| d.is_modified() || d.saving > 0;
        if self.documents().any(unsaved) || self.coop.is_some() {
            self.confirm = Some(Action::Quit);
        } else {
            self.quit_now();
        }
    }

    fn quit_now(&mut self) {
        self.may_quit = true;
        if self.settings_changed.is_some() {
            self.save_settings();
        }
        // The others are told, so that they do not wait for this one to come back.
        self.leave_coop();
        self.ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn confirm_window(&mut self) {
        let Some(action) = self.confirm else {
            return;
        };
        let names = self.tab_names();
        let affected = |d: &Document| action == Action::Quit || action == Action::Close(d.id);
        let unsaved: Vec<_> = self
            .documents()
            .zip(&names)
            .filter(|(d, _)| affected(d) && d.is_modified())
            .map(|(_, name)| format!("'{name}'"))
            .collect();
        let saving = self.is_saving();
        let ends_coop = match action {
            Action::Close(id) => self.is_shared(id),
            Action::Quit => self.coop.is_some(),
        };
        let (mut save, mut proceed, mut cancel) = (false, false, false);
        Modal::new("confirm".into()).show(&self.ctx.clone(), |ui| {
            match &unsaved[..] {
                [] => {}
                [name] => drop(ui.label(format!("{name} has unsaved changes."))),
                names => drop(ui.label(format!(
                    "These maps have unsaved changes: {}.",
                    names.join(", ")
                ))),
            }
            if saving {
                ui.label("A map is still being saved.");
            }
            if ends_coop {
                ui.label("This also ends the coop session on your side.");
            }
            let discard = match (action, unsaved.is_empty()) {
                (Action::Close(_), false) => "Discard changes",
                (Action::Close(_), true) => "Close",
                (Action::Quit, false) => "Exit without saving",
                (Action::Quit, true) => "Exit",
            };
            ui.horizontal(|ui| {
                if action != Action::Quit && !unsaved.is_empty() {
                    save = ui.button("Save changes").clicked();
                }
                proceed = ui.button(discard).clicked();
                cancel = ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
            });
        });
        if !(save || proceed || cancel) {
            return;
        }
        self.confirm = None;
        match action {
            // Asking has selected the tab of this map.
            Action::Close(_) if save => {
                self.doc.close_after_save = self.save(SaveTo::SameFile);
            }
            Action::Close(id) if proceed => self.close_document(id),
            Action::Quit if proceed => self.quit_now(),
            _ => {}
        }
    }

    /// Whether nothing is being dragged that would become something else by undoing
    fn is_idle(&self) -> bool {
        self.canvas.is_idle() && self.text_mode.is_none() && self.doc.envelopes.is_idle()
    }

    pub fn undo(&mut self) {
        self.stop_text_mode();
        if self.is_idle() {
            self.doc.session.undo();
        }
    }

    pub fn redo(&mut self) {
        self.stop_text_mode();
        if self.is_idle() {
            self.doc.session.redo();
        }
    }

    pub fn selected_layer(&self) -> Option<&Layer> {
        self.doc.session.map().layer(self.doc.selected?)
    }

    fn shortcuts(&mut self) {
        let asking = self.confirm.is_some()
            || self.dialog.is_some()
            || self.prompt.is_some()
            || self.pipette.is_some();
        let typing = self.ctx.wants_keyboard_input() || asking || self.is_loading();
        let dropped = self.ctx.input(|i| i.raw.dropped_files.clone());
        self.load_next
            .extend(dropped.into_iter().filter_map(|f| Some((f.path?, None))));
        if typing || self.use_text_mode() {
            return;
        }
        let keys = &self.settings.keys;
        let binds = BINDS.iter().map(|b| b.bind);
        let pressed: Vec<_> = self
            .ctx
            .input(|i| binds.filter(|b| keys.pressed(i, *b)).collect());
        // With the same key as in DDNet, this needs a brush or the popup, and it searches otherwise.
        let free_numbers = pressed.contains(&Bind::FreeNumbers)
            && (self.has_numbered_brush() || Popup::is_any_open(&self.ctx));
        for bind in pressed {
            match bind {
                Bind::FreeNumbers if free_numbers => self.use_free_numbers(),
                Bind::Search if free_numbers => {}
                _ => self.run(bind),
            }
        }
    }

    pub fn pressed(&self, bind: Bind) -> bool {
        self.ctx.input(|i| self.settings.keys.pressed(i, bind))
    }

    /// What a key does. Those that need the mouse are handled where they are used.
    fn run(&mut self, bind: Bind) {
        let toggle_info = |e: &mut Self, info| {
            e.tile_info = match e.tile_info == info {
                true => TileInfo::Off,
                false => info,
            };
        };
        match bind {
            Bind::NewMap => self.new_map(),
            Bind::Open => self.choose_maps(),
            Bind::Append => self.choose_map_to_append(),
            Bind::Save => drop(self.save(SaveTo::SameFile)),
            Bind::SaveAs => drop(self.save(SaveTo::NewFile)),
            Bind::SaveCopy => drop(self.save(SaveTo::Copy)),
            Bind::CloseMap => self.close_map(self.doc.id),
            Bind::NextMap => self.select_tab((self.tab + 1) % (self.other_docs.len() + 1)),
            Bind::PreviousMap => {
                let count = self.other_docs.len() + 1;
                self.select_tab((self.tab + count - 1) % count);
            }
            Bind::Undo => self.undo(),
            Bind::Redo => self.redo(),
            Bind::Prompt => self.open_prompt(),
            Bind::Search => self.start_search(),
            Bind::Chat => self.open_chat(""),
            Bind::Console => self.toggle_console(),
            Bind::LayerUp => self.step_in_list(-1),
            Bind::LayerDown => self.step_in_list(1),
            Bind::ExtendUp | Bind::ExtendDown if self.mode == Mode::Layers => {
                let step = if bind == Bind::ExtendUp { -1 } else { 1 };
                let listed = self.found_layers();
                self.doc.extend_selection(step, &listed);
            }
            Bind::ExtendUp | Bind::ExtendDown => {
                self.extend_in_list(if bind == Bind::ExtendUp { -1 } else { 1 });
            }
            Bind::ModeLeft | Bind::ModeRight => {
                let step = if bind == Bind::ModeLeft { 2 } else { 1 };
                let modes = [Mode::Layers, Mode::Images, Mode::Sounds];
                self.mode = modes[(self.mode as usize + step) % 3];
            }
            Bind::Pipette => self.toggle_pipette(),
            Bind::Help => self.show_help(),
            Bind::Refocus => self.doc.camera.refocus(self.doc.proof.focus()),
            Bind::Grid => self.doc.grid.is_on ^= true,
            Bind::HighDetail => self.doc.show_detail ^= true,
            Bind::Animate => self.doc.animate ^= true,
            Bind::Record => self.toggle_recording(),
            Bind::TileInfo => toggle_info(self, TileInfo::Decimal),
            Bind::TileInfoHex => toggle_info(self, TileInfo::Hex),
            Bind::PhysicsLayers => self.toggle_physics_layers(),
            Bind::OnlyPhysics => self.toggle_only_physics(),
            Bind::SoundLayers => self.doc.show_sounds ^= true,
            Bind::Interface => self.show_interface ^= true,
            Bind::Play => self.toggle_play(),
            // Only while playing, see play.rs
            Bind::Entities => {}
            Bind::Fullscreen => self.toggle_fullscreen(),
            Bind::DebugInfo => self.toggle_debug_info(),
            Bind::PinPicker => {
                if self.selected_layer().is_some_and(|l| l.tiles().is_some()) {
                    self.picker_pinned ^= true;
                }
            }
            Bind::FlipX => self.transform_brush(0),
            Bind::FlipY => self.transform_brush(1),
            Bind::RotateLeft => self.transform_brush(2),
            Bind::RotateRight => self.transform_brush(3),
            Bind::Destructive => self.destructive ^= true,
            Bind::ToolBrush
            | Bind::ToolLine
            | Bind::ToolRectangle
            | Bind::ToolEllipse
            | Bind::ToolFreehand
            | Bind::ToolBucket => {
                let info = TOOLS.iter().find(|t| t.bind == bind);
                info.into_iter().for_each(|t| self.choose_tool(t.tool));
            }
            Bind::Unused => self.toggle_unused(),
            Bind::Values => {
                let tiles = self.selected_layer().and_then(Layer::tiles);
                match tiles.is_some_and(|t| t.kind.is_physics()) {
                    true => self.open_numbers = true,
                    false => self.start_text_mode(),
                }
            }
            _ => self.use_brush_slot(bind as usize),
        }
    }

    fn use_brush_slot(&mut self, bind: usize) {
        let slot = |first: Bind| bind.checked_sub(first as usize).filter(|slot| *slot < 10);
        if let Some(slot) = slot(Bind::Store1).filter(|_| !self.brush.is_empty()) {
            self.brush_slots[slot].clone_from(&self.brush);
        }
        if let Some(slot) = slot(Bind::Recall1).filter(|s| !self.brush_slots[*s].is_empty()) {
            self.brush.clone_from(&self.brush_slots[slot]);
            self.draw_tools.is_placing = self.brush.iter().any(|b| b.mask.is_some());
        }
    }

    pub fn transform_brush(&mut self, how: usize) {
        if self.quads().is_some() {
            crate::quads::transform(&mut self.quad_brush, how, self.quarter_turns);
            return;
        }
        if self.sources().is_some() {
            return;
        }
        for brush in &mut self.brush {
            match how {
                0 => brush.flip_x(),
                1 => brush.flip_y(),
                2 => (0..self.quarter_turns).for_each(|_| brush.rotate_ccw()),
                _ => (0..self.quarter_turns).for_each(|_| brush.rotate_cw()),
            }
        }
    }

    pub fn toggle_fullscreen(&self) {
        let is_fullscreen = self.ctx.input(|i| i.viewport().fullscreen == Some(true));
        self.ctx
            .send_viewport_cmd(ViewportCommand::Fullscreen(!is_fullscreen));
    }

    fn toggle_physics_layers(&mut self) {
        self.doc.shown = match self.doc.shown {
            Shown::Design => Shown::All,
            _ => Shown::Design,
        };
    }

    fn toggle_only_physics(&mut self) {
        self.doc.shown = match self.doc.shown {
            Shown::Game => Shown::All,
            _ => Shown::Game,
        };
    }

    /// Scales the interface with the window, so that it always has the same proportions.
    fn update_scale(&self) {
        let (height, scale) = self.ctx.input(|i| {
            (
                i.screen_rect.height() * i.pixels_per_point,
                i.pixels_per_point,
            )
        });
        let size = self.settings.scale as f32 / 100.0;
        let wanted = (height / DESIGN_HEIGHT * size * 20.0).round() / 20.0;
        if height > 0.0 && (wanted - scale).abs() > 0.01 {
            self.ctx.set_pixels_per_point(wanted);
        }
        // With outlines of whole pixels there are no gaps between them and what they surround.
        let outline = line_width(scale);
        if self.ctx.style().visuals.window_stroke.width != outline {
            self.ctx
                .all_styles_mut(|style| style.visuals.window_stroke.width = outline);
        }
    }

    pub fn panel_background(&self, ui: &Ui, rect: Rect) {
        let uv = Rect::from_min_max(rect.min / 80.0, rect.max / 80.0);
        ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
        ui.painter()
            .image(self.background.id(), rect, uv, panel_tint(ui));
    }

    fn update_title(&self) {
        let modified = if self.doc.is_modified() { "*" } else { "" };
        let title = format!("{modified}{} - DDNet Map Editor", self.doc.file_name());
        let id = eframe::egui::Id::new("title");
        if self.ctx.data(|d| d.get_temp::<String>(id)).as_ref() != Some(&title) {
            self.ctx
                .send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.ctx.data_mut(|d| d.insert_temp(id, title));
        }
    }

    pub fn is_saving(&self) -> bool {
        self.documents().any(|d| d.saving > 0)
    }
}

impl eframe::App for Editor {
    fn raw_input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        #[cfg(feature = "script")]
        if let Some(script) = &mut self.script {
            script.step(ctx, input);
            // The real keys must not interfere.
            *self.keys.lock().unwrap() = crate::keys::from_script(input);
        }
        self.held_mouse.update_input(ctx, input);
        self.held_button.update_input(ctx, input);
        // Tab would also select a button for the keyboard, which then gets the next keys.
        if ctx.wants_keyboard_input() {
            return;
        }
        let is_tab = |e: &Event| matches!(e, Event::Key { key: Key::Tab, .. });
        self.tab_events
            .extend(input.events.iter().filter(|e| is_tab(e)).cloned());
        input.events.retain(|e| !is_tab(e));
    }

    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.pace.update(ctx);
        self.update_debug_info(frame.info().cpu_usage);
        let tab_events = std::mem::take(&mut self.tab_events);
        ctx.input_mut(|i| i.events.extend(tab_events));
        self.update_scale();
        self.update_saves();
        self.update_loading();
        self.update_settings();
        self.update_coop();
        self.update_history();
        let closing = ctx.input(|i| i.viewport().close_requested()) && !self.may_quit;
        if closing {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.stop_playing();
            self.quit();
        }
        self.update_player_assets(false);
        match self.play.is_some() {
            true => self.update_play(),
            false => {
                self.keys.lock().unwrap().clear();
                self.shortcuts();
            }
        }
        self.run_actions();
        self.update_lists();
        self.update_map_sizes();
        self.update_sound();
        let shows_envelopes = self.show_interface && self.panel == Panel::Envelopes;
        if !shows_envelopes && !self.doc.envelopes.is_idle() {
            self.doc.session.end_group();
            self.doc.envelopes.stop();
        }
        // Others may have removed what was selected.
        if self.selected_layer().is_none() {
            self.doc.select_game_layer();
        }
        let hold_time = std::mem::take(&mut self.hold_time);
        // The real time: egui only guesses how long a frame took if it has not asked for it itself,
        // see pace.rs
        let now = ctx.input(|i| i.time);
        let passed = now - std::mem::replace(&mut self.animated, now);
        if (self.doc.animate || self.play.is_some()) && !hold_time {
            self.doc.millis += passed * 1000.0 * self.doc.animation_speed;
            // Stopped ones are before the start, which has no place on the time line.
            let millis = self.map_millis();
            if millis >= 0.0 {
                self.doc.millis = millis;
            }
        }

        self.update_recording();

        if self.is_loading() {
            Modal::new("loading".into()).show(ctx, |ui| ui.label("Opening the map..."));
        }
        self.show_console(ctx);
        let mut background = (LayerId::background(), 0);
        CentralPanel::default()
            .frame(Frame::NONE.fill(Color32::BLACK))
            .show(ctx, |ui| {
                if self.play.is_some() {
                    self.show_play(ui);
                    self.show_debug_info(ui, ui.max_rect());
                    self.send_coop(self.canvas.cursor);
                    return;
                }
                let mut area = ui.max_rect();
                let mut bars = None;
                if self.show_interface {
                    let menu = area.cut_top(20.0);
                    let toolbar = area.cut_top(78.0);
                    let toolbox = area.cut_left(self.toolbox_width);
                    let status = area.cut_bottom(16.0);
                    let panel =
                        (self.panel != Panel::None).then(|| area.cut_bottom(self.panel_height));
                    bars = Some((menu, toolbar, toolbox, status, panel));
                }
                // Like in DDNet, the map is only there with the list of layers. Edits that are
                // still going on, such as rotating, need it.
                let shows_map = !self.show_interface
                    || self.mode == Mode::Layers
                    || self.doc.session.is_editing();
                let mouse = match shows_map {
                    true => self.show_canvas(ui, area),
                    false => {
                        self.show_selected_image(ui, area);
                        self.hide_canvas()
                    }
                };
                // Maps can show thousands of numbers, which have a cheaper shadow.
                let layer = ui.layer_id();
                background = (layer, ctx.graphics_mut(|g| g.entry(layer).next_idx().0));
                if let Some((menu, toolbar, toolbox, status, panel)) = bars {
                    self.show_menu(ui, menu, mouse);
                    self.show_toolbar(ui, toolbar);
                    self.show_toolbox(ui, toolbox);
                    self.show_status(ui, status);
                    if let Some(panel) = panel {
                        self.show_panel(ui, panel);
                    }
                }
                self.show_debug_info(ui, area);
                self.show_chat(ui, area);
                self.send_coop(self.canvas.cursor);
            });
        if let Some(play) = &self.play {
            // While playing it stays open, but only the menu shows it.
            if play.shows_menu() {
                self.show_more_settings();
            }
            outline_text(ctx, background.0, background.1);
            self.held_mouse.update(ctx);
            self.show_mouse_cursor();
            return self.update_title();
        }
        self.quad_menu();
        self.recording_menu();
        self.source_menu();
        self.coop_window();
        self.history_window();
        self.autosaves_window();
        self.map_check_window();
        self.show_more_settings();
        self.show_prompt();
        self.show_pipette();
        self.show_dialog();
        self.confirm_window();
        outline_text(ctx, background.0, background.1);
        self.held_mouse.update(ctx);
        self.show_mouse_cursor();
        self.update_title();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autosaves_only_replace_old_autosaves_of_the_same_map() {
        let folder = std::env::temp_dir().join(format!("ddmap-autosave-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let others = [
            "a.map",
            "a_copy.map",
            "a_b_1000000000.map",
            "b_1000000000.map",
        ];
        for name in others {
            std::fs::write(folder.join(name), "").unwrap();
        }
        for i in 0..15 {
            std::fs::write(folder.join(format!("a_10000000{i:02}.map")), "").unwrap();
        }
        write_autosave(&Map::default_map(), &folder, "a", 10).unwrap();
        let exists = |name: &str| folder.join(name).exists();
        assert!(others.iter().all(|name| exists(name)));
        assert!(!exists("a_1000000005.map") && exists("a_1000000006.map"));
        let count = std::fs::read_dir(&folder).unwrap().count();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(count, others.len() + 10);
    }
}
