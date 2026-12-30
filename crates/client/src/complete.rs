//! What the console suggests while something is typed

use crate::{COMMANDS, Client, parse};

pub struct Completions {
    /// Where the word starts that is completed
    pub start: usize,
    pub names: Vec<&'static str>,
}

impl Client {
    fn names(&self) -> impl Iterator<Item = &'static str> {
        let settings = self.variables.all().iter().map(|v| v.name);
        COMMANDS.iter().map(|c| c.name).chain(settings)
    }

    /// All names for the command at the end of a line, or the setting that it needs. Those that
    /// start with what was typed are the first.
    pub fn complete(&self, line: &str) -> Completions {
        let mut start = 0;
        while let (_, Some(rest)) = parse::split(&line[start..]) {
            start = line.len() - rest.len();
        }
        let command = &line[start..];
        start += command.len() - command.trim_start().len();
        let (name, rest) = parse::name(command);
        let has_argument = command.trim_start().len() > name.len();
        let mut wants_setting = false;
        if has_argument {
            let takes_setting = ["toggle", "+toggle", "reset"].contains(&name);
            if !takes_setting || rest.trim_start().contains(' ') {
                return Completions {
                    start,
                    names: vec![],
                };
            }
            start = line.len() - rest.trim_start().len();
            wants_setting = true;
        }
        let typed = line[start..].to_ascii_lowercase();
        let known = self.names().filter(|n| n.contains(&typed));
        let fits = known.filter(|n| !wants_setting || self.variables.get(n).is_some());
        let mut names: Vec<_> = fits.collect();
        names.sort_by_key(|n| (!n.starts_with(&typed), *n));
        Completions { start, names }
    }

    /// How to use the command at the start of a line, and what it does
    pub fn help(&self, line: &str) -> Option<String> {
        let name = parse::name(line).0.to_ascii_lowercase();
        if let Some(variable) = self.variables.get(&name) {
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
