//! State of the editor, files, shortcuts and the overall layout.

use crate::camera::Camera;
use crate::render::Renderer;
use crate::settings::Settings;
use crate::widgets::*;
use crate::{assets, canvas, coop};
use ddmap::{Id, Layer, Map, Quad, TilesKind};
use eframe::egui::*;
use session::Session;
use session::brush::{Brush, Numbers};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const APP_ID: &str = "DDNet Map Editor";
const AUTOSAVE_INTERVAL: Duration = Duration::from_secs(5 * 60);
const AUTOSAVES_PER_MAP: usize = 10;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Layers,
    Images,
    Sounds,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Panel {
    None,
    History,
    Log,
}

/// Things that would lose unsaved changes.
#[derive(Clone, PartialEq)]
pub enum Action {
    New,
    Open,
    OpenPath(PathBuf),
    Join,
    Quit,
}

/// A map and warnings about it
type Loaded = Result<(Map, Vec<String>), String>;

struct Saved {
    path: PathBuf,
    revision: u64,
    /// Which map this was, as another one may have been opened in the meantime
    document: u64,
    result: Result<(), String>,
}

pub struct Editor {
    pub ctx: Context,
    pace: crate::pace::Pace,
    pub session: Session,
    path: Option<PathBuf>,
    document: u64,
    saved_revision: u64,
    saves: (Sender<Saved>, Receiver<Saved>),
    saving: usize,
    loading: Option<(PathBuf, Receiver<Loaded>)>,
    autosaved: (Instant, u64),

    pub renderer: Arc<Mutex<Renderer>>,
    pub camera: Camera,
    pub selected: Option<Id>,
    /// Hidden groups and layers, only on this computer
    pub hidden: HashSet<Id>,
    pub collapsed: HashSet<Id>,

    pub brush: Option<Brush>,
    /// Quads to be placed, relative to the mouse
    pub quad_brush: Vec<Quad>,
    pub brush_slots: [Option<Brush>; 10],
    pub numbers: Numbers,
    pub destructive: bool,
    pub canvas: canvas::State,
    pub picker_pinned: bool,

    pub mode: Mode,
    pub panel: Panel,
    pub selected_image: Option<Id>,
    pub toolbox_width: f32,
    pub show_detail: bool,
    pub show_grid: bool,
    pub show_info: bool,
    pub show_interface: bool,
    pub settings: Settings,
    pub animate: bool,
    pub millis: f64,
    pub animation_speed: f64,
    /// Tiles between two lines of the grid
    pub grid_factor: i32,
    /// How far the brush is rotated at once
    pub quarter_turns: usize,
    pub proof: crate::proof::State,

    pub coop: Option<coop::Coop>,
    pub coop_form: coop::Form,
    confirm: Option<Action>,
    may_quit: bool,
    pub message: Option<(String, Instant)>,
    pub log: Vec<String>,
    pub background: TextureHandle,
    #[cfg(feature = "script")]
    script: Option<crate::script::Script>,
}

fn load_texture(ctx: &Context, name: &str) -> TextureHandle {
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
    let bytes = map.write().map_err(|e| e.to_string())?;
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let temporary = path.with_file_name(name);
    let result = std::fs::write(&temporary, bytes).and_then(|_| std::fs::rename(&temporary, path));
    result.map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        e.to_string()
    })
}

fn write_autosave(map: &Map, folder: &Path, name: &str) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    write_map(map, &folder.join(format!("{name}_{}.map", time.as_secs())))?;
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
    for path in old.iter().rev().skip(AUTOSAVES_PER_MAP) {
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}

impl Editor {
    pub fn new(cc: &eframe::CreationContext, path: Option<PathBuf>) -> Self {
        setup(&cc.egui_ctx);
        let state = cc
            .wgpu_render_state
            .as_ref()
            .expect("the wgpu renderer is always used");
        let session = Session::new(Map::default_map());
        let mut editor = Self {
            ctx: cc.egui_ctx.clone(),
            pace: crate::pace::Pace::start(cc.egui_ctx.clone()),
            path: None,
            document: 0,
            saved_revision: session.revision(),
            session,
            saves: channel(),
            saving: 0,
            loading: None,
            autosaved: (Instant::now(), 0),
            renderer: Arc::new(Mutex::new(Renderer::new(state))),
            camera: Camera::default(),
            selected: None,
            hidden: HashSet::new(),
            collapsed: HashSet::new(),
            brush: None,
            quad_brush: vec![],
            brush_slots: Default::default(),
            numbers: Numbers::default(),
            destructive: true,
            canvas: Default::default(),
            picker_pinned: false,
            mode: Mode::Layers,
            panel: Panel::None,
            selected_image: None,
            toolbox_width: 100.0,
            show_detail: true,
            show_grid: false,
            show_info: false,
            show_interface: true,
            settings: Settings::load(assets::data_folder().as_deref()),
            animate: false,
            millis: 0.0,
            animation_speed: 1.0,
            grid_factor: 1,
            proof: Default::default(),
            quarter_turns: 1,
            coop: None,
            coop_form: Default::default(),
            confirm: None,
            may_quit: false,
            message: None,
            log: vec![],
            background: load_texture(&cc.egui_ctx, "background_noise"),
            #[cfg(feature = "script")]
            script: crate::script::Script::from_env(),
        };
        set_dark_mode(&editor.ctx, editor.settings.dark_mode);
        editor.select_game_layer();
        if let Some(path) = path {
            editor.load(&path);
        }
        editor
    }

    /// Applies and remembers settings that were changed.
    pub fn change_settings(&mut self, settings: Settings) {
        self.settings = settings;
        set_dark_mode(&self.ctx, settings.dark_mode);
        if let Err(e) = settings.save(assets::data_folder().as_deref()) {
            self.notify(format!("Could not save the settings: {e}"));
        }
    }

    pub fn notify(&mut self, text: String) {
        self.log.push(text.clone());
        self.message = Some((text, Instant::now()));
    }

    fn select_game_layer(&mut self) {
        self.selected = self
            .session
            .map()
            .physics_layer(TilesKind::Game)
            .map(|l| l.id);
    }

    pub fn is_modified(&self) -> bool {
        self.session.revision() != self.saved_revision
    }

    pub fn open_session(&mut self, session: Session, path: Option<PathBuf>) {
        self.saved_revision = session.revision();
        self.autosaved.1 = session.revision();
        self.session = session;
        self.path = path;
        self.document += 1;
        self.camera = Camera::default();
        self.proof = Default::default();
        self.hidden.clear();
        self.collapsed.clear();
        self.brush = None;
        self.quad_brush.clear();
        self.canvas = Default::default();
        self.selected_image = None;
        self.renderer.lock().unwrap().clear();
        self.select_game_layer();
    }

    /// Reads a map in the background, as big ones take a moment.
    fn load(&mut self, path: &Path) {
        let (sender, receiver) = channel();
        self.loading = Some((path.into(), receiver));
        let (path, ctx) = (path.to_owned(), self.ctx.clone());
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
        let Some((path, receiver)) = &self.loading else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("the map could not be read".into()),
        };
        let path = path.clone();
        self.loading = None;
        match result {
            Ok((map, warnings)) => {
                self.leave_coop();
                self.open_session(Session::new(map), Some(path));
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

    fn file_name(&self) -> String {
        let name = self.path.as_ref().and_then(|p| p.file_stem());
        name.map_or("unnamed".into(), |n| n.to_string_lossy().into_owned())
    }

    pub fn tab_name(&self) -> String {
        match &self.path {
            Some(_) => self.file_name(),
            None => "Unnamed".into(),
        }
    }

    fn file_dialog(&self) -> rfd::FileDialog {
        let current = self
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

    pub fn save(&mut self, choose_path: bool) {
        let path = match (&self.path, choose_path) {
            (Some(path), false) => path.clone(),
            _ => {
                let name = format!("{}.map", self.file_name());
                match self.file_dialog().set_file_name(name).save_file() {
                    Some(path) => path,
                    None => return,
                }
            }
        };
        // Compressing takes a while, so it happens in the background on a copy.
        let map = self.session.map().clone();
        let (revision, document) = (self.session.revision(), self.document);
        let (sender, ctx) = (self.saves.0.clone(), self.ctx.clone());
        self.saving += 1;
        std::thread::spawn(move || {
            let result = write_map(&map, &path);
            let _ = sender.send(Saved {
                path,
                revision,
                document,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn update_saves(&mut self) {
        while let Ok(saved) = self.saves.1.try_recv() {
            self.saving -= 1;
            let path = saved.path.display();
            match saved.result {
                Ok(()) => {
                    self.notify(format!("Saved '{path}'"));
                    if saved.document == self.document {
                        self.saved_revision = saved.revision;
                        self.path = Some(saved.path);
                    }
                }
                Err(e) => self.notify(format!("Could not save '{path}': {e}")),
            }
        }
        let revision = self.session.revision();
        if self.autosaved.0.elapsed() > AUTOSAVE_INTERVAL && self.canvas.is_idle() {
            if self.is_modified() && revision != self.autosaved.1 {
                let (map, name) = (self.session.map().clone(), self.file_name());
                std::thread::spawn(move || {
                    let folder = assets::data_folder().ok_or("no data folder".to_owned());
                    let saved = folder.and_then(|f| write_autosave(&map, &f.join("auto"), &name));
                    if let Err(e) = saved {
                        eprintln!("Autosave failed: {e}");
                    }
                });
            }
            self.autosaved = (Instant::now(), revision);
        }
    }

    /// Runs an action, after asking if it would lose changes.
    pub fn unless_unsaved(&mut self, action: Action) {
        if self.is_modified() || self.coop.is_some() {
            self.confirm = Some(action);
        } else {
            self.run(action);
        }
    }

    fn run(&mut self, action: Action) {
        match action {
            Action::New => {
                self.leave_coop();
                self.open_session(Session::new(Map::default_map()), None);
            }
            Action::Open => {
                if let Some(path) = self.file_dialog().pick_file() {
                    self.load(&path);
                }
            }
            Action::OpenPath(path) => self.load(&path),
            Action::Join => self.join(),
            Action::Quit => {
                self.may_quit = true;
                self.ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    fn confirm_window(&mut self) {
        let Some(action) = self.confirm.clone() else {
            return;
        };
        let (mut proceed, mut cancel) = (false, false);
        Modal::new("confirm".into()).show(&self.ctx.clone(), |ui| {
            if self.is_modified() {
                ui.label("The map has unsaved changes, which will be lost.");
            }
            if self.coop.is_some() {
                ui.label("This also ends the coop session on your side.");
            }
            ui.horizontal(|ui| {
                proceed = ui.button("Continue without saving").clicked();
                cancel = ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape));
            });
        });
        if proceed || cancel {
            self.confirm = None;
        }
        if proceed {
            self.run(action);
        }
    }

    pub fn undo(&mut self) {
        if self.canvas.is_idle() {
            self.session.undo();
        }
    }

    pub fn redo(&mut self) {
        if self.canvas.is_idle() {
            self.session.redo();
        }
    }

    pub fn selected_layer(&self) -> Option<&Layer> {
        self.session.map().layer(self.selected?)
    }

    fn shortcuts(&mut self) {
        let typing = self.ctx.wants_keyboard_input() || self.confirm.is_some() || self.is_loading();
        let dropped = self
            .ctx
            .input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()));
        if let Some(path) = dropped {
            self.unless_unsaved(Action::OpenPath(path));
        }
        if typing {
            return;
        }
        let pressed = |modifiers: Modifiers, key: Key| {
            self.ctx
                .input(|i| i.key_pressed(key) && i.modifiers.matches_exact(modifiers))
        };
        let (ctrl, shift, none) = (Modifiers::COMMAND, Modifiers::SHIFT, Modifiers::NONE);
        let keys = [
            pressed(ctrl, Key::N),
            pressed(ctrl, Key::O) || pressed(ctrl, Key::L),
            pressed(ctrl, Key::S),
            pressed(ctrl | shift, Key::S),
            pressed(ctrl, Key::Z),
            pressed(ctrl, Key::Y) || pressed(ctrl | shift, Key::Z),
            pressed(ctrl, Key::H),
            pressed(ctrl, Key::M),
            pressed(ctrl, Key::G),
            pressed(ctrl, Key::I),
            pressed(ctrl, Key::D),
            pressed(none, Key::Tab),
            pressed(none, Key::Home),
            pressed(shift, Key::G),
        ];
        let step = |down, up| pressed(none, down) as i32 - pressed(none, up) as i32;
        let (layer_step, mode_step) = (
            step(Key::ArrowDown, Key::ArrowUp),
            step(Key::ArrowRight, Key::ArrowLeft),
        );
        let brush_keys = [Key::N, Key::M, Key::R, Key::T].map(|k| pressed(none, k));
        let digits = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
            Key::Num0,
        ];
        let stored = digits.iter().position(|k| pressed(ctrl, *k));
        let recalled = digits.iter().position(|k| pressed(none, *k));

        for (key, _) in keys.iter().enumerate().filter(|(_, pressed)| **pressed) {
            match key {
                0 => self.unless_unsaved(Action::New),
                1 => self.unless_unsaved(Action::Open),
                2 => self.save(false),
                3 => self.save(true),
                4 => self.undo(),
                5 => self.redo(),
                6 => self.show_detail ^= true,
                7 => self.animate ^= true,
                8 => self.show_grid ^= true,
                9 => self.show_info ^= true,
                10 => self.destructive ^= true,
                11 => self.show_interface ^= true,
                12 => self.camera.refocus(self.proof.focus()),
                _ => self.toggle_physics_layers(),
            }
        }
        if layer_step != 0 {
            let layers: Vec<Id> = self.session.map().layers().map(|l| l.id).collect();
            let current = layers
                .iter()
                .position(|l| Some(*l) == self.selected)
                .unwrap_or(0) as i32;
            self.selected = layers
                .get((current + layer_step).clamp(0, layers.len() as i32 - 1) as usize)
                .copied();
        }
        if mode_step != 0 {
            let modes = [Mode::Layers, Mode::Images, Mode::Sounds];
            self.mode = modes[(self.mode as i32 + mode_step).rem_euclid(3) as usize];
        }
        for (key, _) in brush_keys
            .iter()
            .enumerate()
            .filter(|(_, pressed)| **pressed)
        {
            self.transform_brush(key);
        }
        if let (Some(slot), Some(brush)) = (stored, &self.brush) {
            self.brush_slots[slot] = Some(brush.clone());
        }
        if let Some(brush) = recalled.and_then(|slot| self.brush_slots[slot].clone()) {
            self.brush = Some(brush);
        }
    }

    pub fn transform_brush(&mut self, how: usize) {
        if self.quads().is_some() {
            crate::quads::transform(&mut self.quad_brush, how, self.quarter_turns);
            return;
        }
        let Some(brush) = &mut self.brush else { return };
        match how {
            0 => brush.flip_x(),
            1 => brush.flip_y(),
            2 => (0..self.quarter_turns).for_each(|_| brush.rotate_ccw()),
            _ => (0..self.quarter_turns).for_each(|_| brush.rotate_cw()),
        }
    }

    fn toggle_physics_layers(&mut self) {
        let physics = self
            .session
            .map()
            .layers()
            .filter(|l| l.tiles().is_some_and(|t| t.kind.is_physics()));
        let ids: Vec<Id> = physics.map(|l| l.id).collect();
        if ids.iter().any(|id| self.hidden.contains(id)) {
            self.hidden.retain(|id| !ids.contains(id));
        } else {
            self.hidden.extend(ids);
        }
    }

    /// Scales the interface with the window, so that it always has the same proportions.
    fn update_scale(&self) {
        let (height, scale) = self.ctx.input(|i| {
            (
                i.screen_rect.height() * i.pixels_per_point,
                i.pixels_per_point,
            )
        });
        let wanted = (height / DESIGN_HEIGHT * 20.0).round() / 20.0;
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
        let modified = if self.is_modified() { "*" } else { "" };
        let title = format!("{modified}{} - DDNet Map Editor", self.file_name());
        let id = eframe::egui::Id::new("title");
        if self.ctx.data(|d| d.get_temp::<String>(id)).as_ref() != Some(&title) {
            self.ctx
                .send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.ctx.data_mut(|d| d.insert_temp(id, title));
        }
    }

    pub fn is_saving(&self) -> bool {
        self.saving > 0
    }
}

impl eframe::App for Editor {
    #[cfg(feature = "script")]
    fn raw_input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        if let Some(script) = &mut self.script {
            script.step(ctx, input);
        }
    }

    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.pace.update(ctx);
        self.update_scale();
        self.update_saves();
        self.update_loading();
        self.update_coop();
        let closing = ctx.input(|i| i.viewport().close_requested()) && !self.may_quit;
        if closing && (self.is_modified() || self.is_saving() || self.coop.is_some()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.confirm = Some(Action::Quit);
        }
        self.shortcuts();
        // Others may have removed what was selected.
        if self.selected_layer().is_none() {
            self.select_game_layer();
        }
        if self.animate {
            self.millis +=
                ctx.input(|i| i.stable_dt).min(0.1) as f64 * 1000.0 * self.animation_speed;
            ctx.request_repaint();
        }

        if self.is_loading() {
            Modal::new("loading".into()).show(ctx, |ui| ui.label("Opening the map..."));
        }
        let mut background = (LayerId::background(), 0);
        CentralPanel::default()
            .frame(Frame::NONE.fill(Color32::BLACK))
            .show(ctx, |ui| {
                let mut area = ui.max_rect();
                let mut bars = None;
                if self.show_interface {
                    let menu = area.cut_top(20.0);
                    let toolbar = area.cut_top(78.0);
                    let toolbox = area.cut_left(self.toolbox_width);
                    let status = area.cut_bottom(16.0);
                    let panel = (self.panel != Panel::None).then(|| area.cut_bottom(130.0));
                    bars = Some((menu, toolbar, toolbox, status, panel));
                }
                let mouse = self.show_canvas(ui, area);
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
                self.send_coop(self.canvas.cursor);
            });
        self.quad_menu();
        self.coop_window();
        self.confirm_window();
        outline_text(ctx, background.0, background.1);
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
        write_autosave(&Map::default_map(), &folder, "a").unwrap();
        let exists = |name: &str| folder.join(name).exists();
        assert!(others.iter().all(|name| exists(name)));
        assert!(!exists("a_1000000005.map") && exists("a_1000000006.map"));
        let count = std::fs::read_dir(&folder).unwrap().count();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(count, others.len() + AUTOSAVES_PER_MAP);
    }
}
