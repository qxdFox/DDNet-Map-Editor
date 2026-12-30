//! What the console suggests while something is typed

use crate::commands::WITHOUT_EFFECT;
use crate::{COMMANDS, Client, KEYS, parse};

pub struct Completions {
    /// Where the word starts that is completed
    pub start: usize,
    pub names: Vec<&'static str>,
}

impl Client {
    /// Everything that fits to the end of a line: names for a command, or the setting or key that a
    /// command needs. As in DDNet, the best ones are first: those that contain what was typed at the
    /// earliest place, then the shortest.
    pub fn complete(&self, line: &str) -> Completions {
        let mut start = 0;
        while let (_, Some(rest)) = parse::split(&line[start..]) {
            start = line.len() - rest.len();
        }
        let command = line[start..].trim_start();
        let (name, rest) = parse::name(command);
        let has_argument = command.len() > name.len();
        let argument = rest.trim_start();
        let settings = self.variables.used().map(|v| v.name);
        let known: Vec<_> = match name.to_ascii_lowercase().as_str() {
            _ if !has_argument => {
                start = line.len() - command.len();
                COMMANDS.iter().map(|c| c.name).chain(settings).collect()
            }
            _ if argument.contains(' ') => vec![],
            "toggle" | "+toggle" | "reset" => {
                start = line.len() - argument.len();
                settings.collect()
            }
            "bind" | "binds" | "unbind" => {
                // Modifiers can be in front of the key.
                let key = argument.rsplit('+').next().unwrap_or_default();
                start = line.len() - key.len();
                KEYS.iter().copied().filter(|k| *k != "escape").collect()
            }
            _ => vec![],
        };
        let typed = line[start..].to_ascii_lowercase();
        let places = known.iter().map(|n| Some((n.find(&typed)?, *n)));
        let mut found: Vec<_> = places.flatten().collect();
        if !typed.is_empty() {
            found.sort_by_key(|(place, name)| (*place, name.len(), *name));
        }
        let names = found.into_iter().map(|f| f.1).collect();
        Completions { start, names }
    }

    /// How to use the command at the start of a line, and what it does
    pub fn help(&self, line: &str) -> Option<String> {
        let name = parse::name(line).0.to_ascii_lowercase();
        let variable = self.variables.get(&name);
        if variable.is_some_and(|v| !v.is_used) || WITHOUT_EFFECT.contains(&name.as_str()) {
            return Some(format!("{name}: Has no effect in the editor"));
        }
        if let Some(variable) = variable {
            let range = match variable.value {
                crate::variables::Value::Int { min, max, .. } if min != max => match max {
                    0 => format!(" (at least {min})"),
                    _ => format!(" ({min} to {max})"),
                },
                _ => String::new(),
            };
            return Some(format!("{name}: {}{range}", variable.help));
        }
        let command = COMMANDS.iter().find(|c| c.name == name)?;
        let space = if command.format.is_empty() { "" } else { " " };
        Some(format!("{name}{space}{}: {}", command.format, command.help))
    }
}
