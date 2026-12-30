//! Splits lines into commands and commands into arguments, with the same quirks as DDNet

/// The first command of a line, and what comes after its semicolon. A `#` starts a comment.
pub fn split(line: &str) -> (&str, Option<&str>) {
    let (mut quoted, mut escaped) = (false, false);
    for (i, c) in line.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '"' {
            quoted = !quoted;
        } else if quoted && c == '\\' {
            escaped = true;
        }
        match c {
            ';' if !quoted => return (&line[..i], Some(&line[i + 1..])),
            '#' if !quoted => return (&line[..i], None),
            _ => {}
        }
    }
    (line, None)
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// The name of a command and the rest behind it
pub fn name(command: &str) -> (&str, &str) {
    let command = command.trim_start_matches(is_space);
    match command.find(is_space) {
        Some(end) => (&command[..end], &command[end + 1..]),
        None => (command, ""),
    }
}

#[derive(Debug, PartialEq)]
pub enum Error {
    Missing,
    NoInt(String),
    NoFloat(String),
}

/// Reads arguments by a format: `s` is a word, `i` and `f` are numbers, and `r` is the rest. After a
/// `?` they can be left out. Names in brackets are for people.
pub fn arguments(format: &str, mut text: &str) -> Result<Vec<String>, Error> {
    let mut found = vec![];
    let mut optional = false;
    let mut in_name = false;
    for kind in format.chars() {
        match kind {
            '[' => in_name = true,
            ']' => in_name = false,
            _ => {}
        }
        if in_name || matches!(kind, ']' | ' ') {
            continue;
        }
        if kind == '?' {
            optional = true;
            continue;
        }
        text = text.trim_start_matches(is_space);
        if text.is_empty() {
            return if optional {
                Ok(found)
            } else {
                Err(Error::Missing)
            };
        }
        let word = if let Some(quoted) = text.strip_prefix('"') {
            let mut word = String::new();
            let mut chars = quoted.char_indices().peekable();
            loop {
                match chars.next().ok_or(Error::Missing)? {
                    (i, '"') => {
                        text = &quoted[i + 1..];
                        break;
                    }
                    (_, '\\') => {
                        let escaped = chars.next_if(|(_, c)| matches!(c, '"' | '\\'));
                        word.push(escaped.map_or('\\', |(_, c)| c));
                    }
                    (_, c) => word.push(c),
                }
            }
            word
        } else if kind == 'r' {
            found.push(text.to_owned());
            return Ok(found);
        } else {
            let end = text.find(is_space).unwrap_or(text.len());
            let word = &text[..end];
            text = text.get(end + 1..).unwrap_or_default();
            word.to_owned()
        };
        match kind {
            'i' if word.parse::<i32>().is_err() => return Err(Error::NoInt(word)),
            'f' if word.parse::<f32>().is_err() => return Err(Error::NoFloat(word)),
            _ => {}
        }
        found.push(word);
    }
    Ok(found)
}
