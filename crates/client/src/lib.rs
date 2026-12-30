//! What DDNet's client does between the keyboard and the server, to test maps like in the game: its
//! settings, commands and binds, and the input of the player and the dummy
//!
//! It knows nothing about windows or files. Whatever has to happen elsewhere is an [`Action`].

mod binds;
mod color;
mod commands;
mod complete;
mod controls;
mod parse;
mod variables;

pub use binds::{KEYS, Slot};
pub use color::{color_codes, unpack};
pub use commands::COMMANDS;
pub use complete::Completions;
pub use controls::Controls;
pub use variables::{Value, Variable, Variables};

use binds::Binds;
use physics::Input;
use std::collections::HashMap;

/// The player and the dummy
pub const TEES: usize = 2;
/// Files can run other files up to this depth.
const DEPTH: usize = 16;
const MAX_LINES: usize = 1000;
/// DDNet's own settings, and those of Entity Client, which has fast input
/// with its bind wheel and places of the HUD.
pub const SETTINGS: [&str; 4] = [
    "settings_ddnet.cfg",
    "settings_entity.cfg",
    "entity_bindwheel.cfg",
    "entity_hud_layout.cfg",
];
/// How many binds the wheel can have
pub const WHEEL_SIZE: usize = 64;

/// A command that can be chosen in the bind wheel
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WheelBind {
    pub name: String,
    pub command: String,
}

impl WheelBind {
    pub fn new(name: &str, command: &str) -> Self {
        let [name, command] = [name, command].map(str::to_owned);
        Self { name, command }
    }
}

/// How a part of the HUD is changed by the player, seen from its corner of the screen
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudPlace {
    pub scale: f32,
    pub offset: [f32; 2],
}

impl Default for HudPlace {
    fn default() -> Self {
        let offset = [0.0; 2];
        Self { scale: 1.0, offset }
    }
}

/// What a command wants from the game or the editor
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Kill,
    ConnectDummy,
    DisconnectDummy,
    /// Steps of the zoom, where more is closer
    Zoom(f32),
    /// The level that is 10 at the start
    SetZoom(f32),
    /// A message, or a command of the server with a slash
    Say(String),
    /// What an admin could tell the server
    Rcon(String),
    OpenChat(String),
    /// Shown over the game, with the color that echo has at this moment
    Echo(String, [u8; 3]),
    Emoticon(u8),
    /// The tee with this number, or the free view below zero
    Spectate(i32),
    SpectateNext {
        back: bool,
    },
    SpectateClosest,
    /// The bind that the mouse chooses in the bind wheel
    RunHovered,
    ToggleConsole,
    /// Of the active tee or of the other one
    TeleportToCursor {
        other: bool,
    },
    Leave,
}

/// Something that was printed
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub text: String,
    /// Only for what a bind or the player wanted to say. It can have color codes.
    pub color: Option<[u8; 3]>,
}

impl<T: Into<String>> From<T> for Line {
    fn from(text: T) -> Self {
        let text = text.into();
        Self { text, color: None }
    }
}

impl PartialEq<&str> for Line {
    fn eq(&self, text: &&str) -> bool {
        self.text == *text
    }
}

/// Reads a file of the player by the name that a command gives
pub type Files = Box<dyn Fn(&str) -> Option<String>>;

pub struct Client {
    pub variables: Variables,
    /// Without a dummy, there is nothing to switch to.
    pub has_dummy: bool,
    binds: Binds,
    controls: Controls,
    /// What was printed
    pub lines: Vec<Line>,
    actions: Vec<Action>,
    files: Files,
    /// The files that are running at the moment
    running: Vec<String>,
    shows_emotes: bool,
    shows_wheel: bool,
    shows_spectator: bool,
    pub wheel: Vec<WheelBind>,
    hud: HashMap<String, HudPlace>,
}

impl Client {
    /// Starts with DDNet's defaults and then runs the files with the settings of the player.
    pub fn new(files: Files) -> Self {
        let mut new = Self {
            variables: Variables::default(),
            has_dummy: false,
            binds: Binds::default(),
            controls: Controls::default(),
            lines: vec![],
            actions: vec![],
            files,
            running: vec![],
            shows_emotes: false,
            shows_wheel: false,
            shows_spectator: false,
            wheel: vec![],
            hud: HashMap::new(),
        };
        for file in SETTINGS {
            new.run_file(file);
        }
        if !new.run_file("autoexec_client.cfg") {
            new.run_file("autoexec.cfg");
        }
        new.lines.clear();
        new.actions.clear();
        new.controls = Controls::default();
        new.reset_dummy_settings();
        new
    }

    pub fn print(&mut self, line: impl Into<Line>) {
        if self.lines.len() >= MAX_LINES {
            self.lines.drain(..MAX_LINES / 10);
        }
        self.lines.push(line.into());
    }

    /// Runs what was typed into the console, or a line of a file.
    pub fn run(&mut self, line: &str) {
        self.run_stroke(line, true);
        self.run_stroke(line, false);
    }

    fn run_file(&mut self, name: &str) -> bool {
        if self.running.iter().any(|r| r == name) || self.running.len() > DEPTH {
            return false;
        }
        let Some(text) = (self.files)(name) else {
            return false;
        };
        self.print(format!("executing '{name}'"));
        self.running.push(name.to_owned());
        for line in text.trim_start_matches('\u{feff}').lines() {
            self.run(line);
        }
        self.running.pop();
        true
    }

    /// A key or mouse button went down or up. Holding a key repeats the first. Returns whether a
    /// bind used it.
    pub fn key(&mut self, name: &str, down: bool) -> bool {
        let Some((lines, used)) = self.binds.key(name, down) else {
            return false;
        };
        for line in lines {
            self.run_stroke(&line, down);
        }
        used
    }

    /// A key went up while something was written or a menu was open. Its command is not run, so that
    /// the tee goes on as if it was still held.
    pub fn forget_key(&mut self, name: &str) {
        self.binds.key(name, false);
        self.close_wheels();
    }

    /// The same for all keys, as the window is in the background
    pub fn forget_all(&mut self) {
        self.binds.release_all();
        self.close_wheels();
    }

    /// Whether the active tee goes on with what it does now, as its player looks around
    pub fn hold(&mut self, holds: bool) {
        let active = self.active();
        self.controls.held[active] = holds;
    }

    /// The command of a key, for the ones that also have to work in a menu
    pub fn bind(&self, name: &str) -> Option<&str> {
        self.binds.get(Slot::parse(name)?)
    }

    /// Lets go of all keys, as nobody tells when they go up while the window is in the background.
    pub fn release_all(&mut self) {
        for line in self.binds.release_all() {
            self.run_stroke(&line, false);
        }
    }

    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    /// Whether the dummy is the one that is played
    pub fn plays_dummy(&self) -> bool {
        self.has_dummy && self.variables.is_on("cl_dummy")
    }

    /// Which tee is played: 0 for the player, 1 for the dummy
    pub fn active(&self) -> usize {
        self.plays_dummy() as usize
    }

    fn reset_dummy_settings(&mut self) {
        for name in ["", "_hammer", "_copy_moves", "_control"] {
            self.variables.set_number(&format!("cl_dummy{name}"), 0);
        }
    }

    /// The input of a new game
    pub fn start(&mut self) {
        self.controls = Controls::default();
        self.close_wheels();
        self.reset_dummy_settings();
        self.actions.clear();
        self.release_all();
    }

    /// Stops the game for now, and returns what is needed to go on later. The numbers of shots
    /// in there have to stay the same, as the game shoots when they change.
    pub fn pause(&mut self) -> Controls {
        self.release_all();
        self.controls.pause();
        self.close_wheels();
        self.actions.clear();
        std::mem::take(&mut self.controls)
    }

    /// Goes on with a game after [`Self::pause`].
    pub fn resume(&mut self, controls: Controls) {
        let plays_dummy = controls.active == 1;
        self.controls = controls;
        self.variables.set_number("cl_dummy", plays_dummy as i32);
    }

    pub fn aim(&self) -> [f32; 2] {
        self.controls.aim[self.active()]
    }

    /// Moves where the active tee looks, like the mouse.
    pub fn set_aim(&mut self, aim: [f32; 2]) {
        let active = self.active();
        self.controls.aim[active] = aim;
    }

    /// Where the keys of a tee tell it to go, and whether to jump
    pub fn keys(&self, tee: usize) -> (i32, bool) {
        let input = &self.controls.input[tee];
        (input.direction, input.jump)
    }

    /// Whether the line of the hook is wanted for a tee
    pub fn shows_hook_line(&self, tee: usize) -> bool {
        self.controls.shows_hook_line[tee]
    }

    /// The input for the next tick. `positions` has the tees that are alive, and `has_dummy` is
    /// whether there is a second one at all.
    pub fn tick(
        &mut self,
        positions: [Option<physics::Vec2>; TEES],
        has_dummy: bool,
    ) -> [Input; TEES] {
        self.has_dummy = has_dummy;
        if !has_dummy {
            self.variables.set_number("cl_dummy", 0);
        }
        self.controls.tick(&self.variables, positions, has_dummy)
    }

    /// What the next inputs would be if no key changes, without using them yet
    pub fn predict(
        &self,
        ticks: usize,
        positions: [Option<physics::Vec2>; TEES],
        has_dummy: bool,
    ) -> Vec<[Input; TEES]> {
        let mut controls = self.controls.clone();
        let mut next = || controls.tick(&self.variables, positions, has_dummy);
        (0..ticks).map(|_| next()).collect()
    }

    /// How many ticks the own tees and all others are shown ahead of the game. This is fast input
    /// as in Entity Client: classic counts in milliseconds and moves others by the same amount, flux
    /// counts in hundredths of a tick and moves others by one tick at most.
    pub fn fast_input(&self) -> [f32; 2] {
        let v = &self.variables;
        if !v.is_on("ec_fast_input") {
            return [0.0; 2];
        }
        let is_flux = v.is_on("ec_fast_input_mode");
        let own = match is_flux {
            true => v.number("ec_flux_input_amount") as f32 / 100.0,
            false => v.number("ec_fast_input_amount") as f32 / 20.0,
        };
        let others = if !v.is_on("ec_fast_input_others") {
            0.0
        } else if is_flux && !v.is_on("ec_flux_input_others_uncapped") {
            own.min(1.0)
        } else {
            own
        };
        [own, others]
    }

    /// Whether the wheel with the emotes is open
    pub fn shows_emotes(&self) -> bool {
        self.shows_emotes
    }

    /// Although the keys for them are still held
    pub fn close_wheels(&mut self) {
        (self.shows_emotes, self.shows_wheel) = (false, false);
        self.shows_spectator = false;
    }

    pub fn shows_wheel(&self) -> bool {
        self.shows_wheel
    }

    /// Whether the key for the menu to choose whom to spectate is held
    pub fn shows_spectator(&self) -> bool {
        self.shows_spectator
    }

    /// Where a part of the HUD is, by its name in Entity Client
    pub fn hud(&self, element: &str) -> HudPlace {
        self.hud.get(element).copied().unwrap_or_default()
    }

    /// Changes with every key that matters for the tees.
    pub fn buttons(&self) -> impl PartialEq + use<> {
        self.controls.buttons(self.active())
    }

    /// A tee got a weapon, which can be chosen on its own.
    pub fn picked_up(&mut self, tee: usize, weapon: physics::Weapon) {
        if self.variables.is_on("cl_autoswitch_weapons") && tee == self.active() {
            self.controls.input[tee].wanted_weapon = weapon as u8 + 1;
        }
    }

    /// The dummy left or arrived.
    pub fn new_dummy(&mut self) {
        self.controls.new_dummy();
    }
}
