//! The settings of DDNet's client with their limits and descriptions. The lists are made from its
//! `config_variables.h`, without those that have to do with passwords.
//!
//! `variables.txt` has those that do something here. The ones in `unused_variables.txt` are only
//! known so that the configs and binds of the player run without errors, and are never suggested.

use std::collections::HashMap;

use crate::color;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int {
        value: i32,
        default: i32,
        min: i32,
        max: i32,
    },
    Color {
        value: u32,
        default: u32,
    },
    Text {
        value: String,
        default: String,
        /// In bytes, with one for the end
        size: usize,
    },
}

#[derive(Debug, Clone)]
pub struct Variable {
    pub name: &'static str,
    pub help: &'static str,
    pub value: Value,
    /// Whether it changes anything here
    pub is_used: bool,
}

pub struct Variables {
    list: Vec<Variable>,
    by_name: HashMap<&'static str, usize>,
}

/// The whole number at the start of a text, as C reads it
pub(crate) fn int(text: &str) -> i32 {
    let text = text.trim_start();
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let count = digits.bytes().take_while(u8::is_ascii_digit).count();
    let end = text.len() - digits.len() + count;
    let value: i64 = text[..end].parse().unwrap_or(0);
    value.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

fn cut(text: &str, size: usize) -> String {
    let mut end = text.len().min(size.saturating_sub(1));
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

impl Variable {
    fn read(line: &'static str, is_used: bool) -> Self {
        let mut parts = line.split('\t');
        let mut next = || parts.next().unwrap_or_default();
        let kind = next();
        let name = next();
        let value = match kind {
            "int" => {
                let [default, min, max] = [next(), next(), next()].map(int);
                Value::Int {
                    value: default,
                    default,
                    min,
                    max,
                }
            }
            "color" => {
                let default = next().parse().unwrap_or(0);
                Value::Color {
                    value: default,
                    default,
                }
            }
            _ => {
                let size = int(next()) as usize;
                let default = next().to_owned();
                Value::Text {
                    value: default.clone(),
                    default,
                    size,
                }
            }
        };
        Self {
            name,
            help: next(),
            value,
            is_used,
        }
    }

    pub fn text(&self) -> String {
        match &self.value {
            Value::Int { value, .. } => value.to_string(),
            Value::Color { value, .. } => value.to_string(),
            Value::Text { value, .. } => value.clone(),
        }
    }

    /// Whether it has this value already
    pub(crate) fn is(&self, text: &str) -> bool {
        match &self.value {
            Value::Int { value, .. } => *value == int(text),
            Value::Color { value, .. } => Some(*value) == color::parse(text),
            Value::Text { value, .. } => value == text,
        }
    }

    /// Colors have to be valid, everything else is made to fit.
    pub(crate) fn set(&mut self, text: &str) -> bool {
        match &mut self.value {
            Value::Int {
                value, min, max, ..
            } => {
                *value = int(text);
                if min != max {
                    *value = (*value).max(*min);
                    if *max != 0 {
                        *value = (*value).min(*max);
                    }
                }
            }
            Value::Color { value, .. } => match color::parse(text) {
                Some(new) => *value = new,
                None => return false,
            },
            Value::Text { value, size, .. } => *value = cut(text, *size),
        }
        true
    }

    pub(crate) fn reset(&mut self) {
        match &mut self.value {
            Value::Int { value, default, .. } => *value = *default,
            Value::Color { value, default } => *value = *default,
            Value::Text { value, default, .. } => value.clone_from(default),
        }
    }
}

impl Default for Variables {
    fn default() -> Self {
        let used = include_str!("variables.txt").lines();
        let unused = include_str!("unused_variables.txt").lines();
        let list = used.map(|l| Variable::read(l, true));
        let list: Vec<_> = list
            .chain(unused.map(|l| Variable::read(l, false)))
            .collect();
        let by_name = list.iter().enumerate().map(|(i, v)| (v.name, i));
        Self {
            by_name: by_name.collect(),
            list,
        }
    }
}

impl Variables {
    /// All that do something here
    pub fn used(&self) -> impl Iterator<Item = &Variable> {
        self.list.iter().filter(|v| v.is_used)
    }

    pub fn get(&self, name: &str) -> Option<&Variable> {
        Some(&self.list[*self.by_name.get(name)?])
    }

    pub(crate) fn get_mut(&mut self, name: &str) -> Option<&mut Variable> {
        Some(&mut self.list[*self.by_name.get(name)?])
    }

    /// The value of a setting that is used here and is a number or color
    pub fn number(&self, name: &str) -> i64 {
        let found = self.get(name);
        debug_assert!(found.is_none_or(|v| v.is_used), "{name} is used");
        match found.map(|v| &v.value) {
            Some(Value::Int { value, .. }) => *value as i64,
            Some(Value::Color { value, .. }) => *value as i64,
            _ => {
                debug_assert!(false, "no setting {name}");
                0
            }
        }
    }

    pub fn is_on(&self, name: &str) -> bool {
        self.number(name) != 0
    }

    pub fn set_number(&mut self, name: &str, new: i32) {
        if let Some(Value::Int {
            value, min, max, ..
        }) = self.get_mut(name).map(|v| &mut v.value)
        {
            *value = new.max(*min).min(*max);
        }
    }
}
