//! The commands that make sense for testing a map

use crate::binds::Slot;
use crate::parse::{self, Error};
use crate::{Action, Client, Line, unpack};

pub struct Command {
    pub name: &'static str,
    pub format: &'static str,
    pub help: &'static str,
}

const fn command(name: &'static str, format: &'static str, help: &'static str) -> Command {
    Command { name, format, help }
}

pub const COMMANDS: &[Command] = &[
    command("+left", "", "Move left"),
    command("+right", "", "Move right"),
    command("+jump", "", "Jump"),
    command("+hook", "", "Hook"),
    command("+fire", "", "Fire"),
    command("+showhookcoll", "", "Show Hook Collision"),
    command("+weapon1", "", "Switch to hammer"),
    command("+weapon2", "", "Switch to gun"),
    command("+weapon3", "", "Switch to shotgun"),
    command("+weapon4", "", "Switch to grenade"),
    command("+weapon5", "", "Switch to laser"),
    command("+nextweapon", "", "Switch to next weapon"),
    command("+prevweapon", "", "Switch to previous weapon"),
    command("toggle", TOGGLE, "Toggle config value"),
    command("+toggle", TOGGLE, "Toggle config value via keypress"),
    command("reset", "s[config]", "Reset a config to its default value"),
    command(
        "bind",
        "s[key] ?r[command]",
        "Bind key to execute a command or view keybindings",
    ),
    command(
        "binds",
        "?s[key]",
        "Print command executed by this keybinding or all binds",
    ),
    command("unbind", "s[key]", "Unbind key"),
    command("unbindall", "", "Unbind all keys"),
    command("exec", "r[file]", "Execute the specified file"),
    command(
        "echo",
        "r[message]",
        "Echo the text, where &35 is a color and &x ends it",
    ),
    command("message", "r[message]", "Same as echo"),
    command("cmdlist", "", "List all commands and settings"),
    command("+emote", "", "Open emote selector"),
    command("emote", "i[emote-id]", "Use emote"),
    command("kill", "", "Kill yourself to restart"),
    command("dummy_connect", "", "Connect dummy"),
    command("dummy_disconnect", "", "Disconnect dummy"),
    command("dummy_reset", "", "Reset dummy"),
    command("zoom", "?f", "Change zoom"),
    command("zoom+", "?f[amount]", "Zoom increase"),
    command("zoom-", "?f[amount]", "Zoom decrease"),
    command(
        "say",
        "r[message]",
        "Say in chat, or run a command of the server like /r",
    ),
    command("say_team", "r[message]", "Say in chat"),
    command(
        "chat",
        "s['team'|'all'] ?r[message]",
        "Enable chat with all/team mode",
    ),
    command("rcon", "r[rcon-command]", "Send specified command to rcon"),
    command("tp_to_cursor", "", "Teleport yourself to your cursor"),
    command(
        "tp_dummy_to_cursor",
        "",
        "Teleport the other tee to your cursor",
    ),
    command("toggle_local_console", "", "Toggle local console"),
    command("toggle_remote_console", "", "Same as toggle_local_console"),
    command("clear_local_console", "", "Clear local console"),
    command("disconnect", "", "Back to the editor"),
];

const TOGGLE: &str = "s[config] s[value 1] s[value 2]";

/// Commands of DDNet that have no use here. They do nothing instead of being an error.
pub(crate) const WITHOUT_EFFECT: &[&str] = &[
    "+autohook",
    "+scoreboard",
    "+show_chat",
    "+spectate",
    "+statboard",
    "add_demomarker",
    "add_favorite",
    "add_foe",
    "add_friend",
    "add_path",
    "add_excluded_url",
    "begin_favorite_group",
    "bindwheel",
    "chai",
    "clear_chat",
    "clear_remote_console",
    "connect",
    "cl_show",
    "demo_play",
    "end_favorite_group",
    "exit",
    "menu_screenshot",
    "minimize",
    "ping",
    "play",
    "quit",
    "rcon_auth",
    "rcon_login",
    "ready_change",
    "record",
    "restart",
    "save_replay",
    "screenshot",
    "set_view",
    "set_view_relative",
    "spectate",
    "spectate_closest",
    "spectate_multiview",
    "spectate_next",
    "spectate_previous",
    "stoprecord",
    "team",
    "toggle_scoreboard_cursor",
    "vote",
];

impl Client {
    /// Runs all commands of a line. Those that start with a plus do something when a key goes down
    /// and when it goes up, all others only when it goes down.
    pub(crate) fn run_stroke(&mut self, line: &str, down: bool) {
        let line = line.strip_prefix("mc;").unwrap_or(line);
        let mut rest = Some(line);
        while let Some(line) = rest.filter(|l| !l.is_empty()) {
            let (command, next) = parse::split(line);
            rest = next;
            let (name, arguments) = parse::name(command);
            if name.is_empty() || !down && !name.starts_with('+') {
                continue;
            }
            self.run_command(name, arguments, down);
        }
    }

    fn run_command(&mut self, name: &str, text: &str, down: bool) {
        let name = name.to_ascii_lowercase();
        if let Some(variable) = self.variables.get(&name) {
            let old = variable.text();
            let argument = parse::arguments("?r", text).unwrap_or_default();
            match argument.first() {
                Some(value) => self.set(&name, value),
                None => self.print(format!("Value: {old}")),
            }
            return;
        }
        let Some(command) = COMMANDS.iter().find(|c| c.name == name) else {
            if down && !WITHOUT_EFFECT.contains(&name.as_str()) {
                self.print(format!("No such command: {name}."));
            }
            return;
        };
        match parse::arguments(command.format, text) {
            Ok(arguments) => {
                let arguments: Vec<_> = arguments.iter().map(String::as_str).collect();
                self.run_known(command.name, &arguments, down);
            }
            Err(error) => self.print(match error {
                Error::Missing => format!("Invalid arguments. Usage: {name} {}", command.format),
                Error::NoInt(word) => format!("{word} is not a valid integer."),
                Error::NoFloat(word) => format!("{word} is not a valid decimal number."),
            }),
        }
    }

    fn set(&mut self, name: &str, value: &str) {
        let is_valid = self.variables.get_mut(name).map(|v| v.set(value));
        if is_valid == Some(false) {
            self.print(format!("{value} is not a valid color."));
        }
    }

    fn run_known(&mut self, name: &'static str, arguments: &[&str], down: bool) {
        let first = arguments.first().copied();
        let active = self.active();
        let instant = self.variables.is_on("cl_sub_tick_aiming");
        if self.controls.stroke(active, name, down, instant) {
            return;
        }
        match (name, arguments) {
            ("toggle", [variable, a, b]) => match self.variables.get(variable) {
                Some(found) => {
                    let new = if found.is(a) { b } else { a };
                    self.set(variable, new);
                }
                None => self.print(format!("Invalid config variable: '{variable}'")),
            },
            ("+toggle", [variable, a, b]) => match self.variables.get(variable) {
                Some(_) => self.set(variable, if down { a } else { b }),
                None => self.print(format!("Invalid config variable: '{variable}'")),
            },
            ("reset", [variable]) => match self.variables.get_mut(variable) {
                Some(found) => found.reset(),
                None => self.print(format!("Invalid command for reset: '{variable}'")),
            },
            ("bind" | "binds" | "unbind", [key, rest @ ..]) => {
                let Some(slot) = Slot::parse(key) else {
                    return self.print(format!("key '{key}' not found"));
                };
                let old = self.binds.get(slot);
                let bound = old.map_or(format!("{key} is not bound"), |c| describe(slot, c));
                match rest {
                    [command] => self.binds.set(slot, command),
                    _ if name == "unbind" => self.binds.set(slot, ""),
                    _ => self.print(bound),
                }
            }
            ("binds", _) => {
                let lines: Vec<_> = self.binds.all().map(|(s, c)| describe(s, c)).collect();
                lines.into_iter().for_each(|l| self.print(l));
            }
            ("unbindall", _) => self.binds.clear(),
            ("exec", [file]) => {
                let is_running = self.running.iter().any(|r| r == file);
                if !self.run_file(file) && !is_running {
                    self.print(format!("failed to open '{file}'"));
                }
            }
            ("echo" | "message", [text]) => {
                let color = unpack(self.variables.number("cl_message_client_color") as u32);
                let text = (*text).to_owned();
                self.print(Line {
                    text: text.clone(),
                    color: Some(color),
                });
                self.actions.push(Action::Echo(text, color));
            }
            ("+emote", _) => self.shows_emotes = down,
            ("cmdlist", _) => {
                let settings = self.variables.used().map(|v| v.name);
                let names: Vec<_> = COMMANDS.iter().map(|c| c.name).chain(settings).collect();
                self.print(names.join(", "));
            }
            ("clear_local_console", _) => self.lines.clear(),
            ("dummy_reset", _) => self.controls.reset_dummy(active),
            ("chat", [_, rest @ ..]) => {
                let text = rest.first().copied().unwrap_or_default();
                self.actions.push(Action::OpenChat(text.to_owned()));
            }
            _ => {
                let amount = first.and_then(|a| a.parse().ok());
                let text = first.unwrap_or_default().to_owned();
                let default_zoom = self.variables.number("cl_default_zoom") as f32;
                self.actions.push(match name {
                    "kill" => Action::Kill,
                    "emote" => Action::Emoticon(amount.unwrap_or(0.0) as u8),
                    "dummy_connect" => Action::ConnectDummy,
                    "dummy_disconnect" => Action::DisconnectDummy,
                    "zoom" => Action::SetZoom(amount.unwrap_or(default_zoom)),
                    "zoom+" => Action::Zoom(amount.unwrap_or(1.0)),
                    "zoom-" => Action::Zoom(-amount.unwrap_or(1.0)),
                    "say" | "say_team" => Action::Say(text),
                    "rcon" => Action::Rcon(text),
                    "tp_to_cursor" => Action::TeleportToCursor { other: false },
                    "tp_dummy_to_cursor" => Action::TeleportToCursor { other: true },
                    "toggle_local_console" | "toggle_remote_console" => Action::ToggleConsole,
                    "disconnect" => Action::Leave,
                    _ => return,
                });
            }
        }
    }
}

/// How a bind would be written
fn describe(slot: Slot, command: &str) -> String {
    let command = command.replace('\\', "\\\\").replace('"', "\\\"");
    format!("bind {} \"{command}\"", slot.name())
}
