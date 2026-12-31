//! The commands that maps can contain for the server: which ones there are and what they accept,
//! with the same rules as DDNet's editor.

use std::ops::Range;

/// The longest command that DDNet can read
pub const MAX_LENGTH: usize = 255;

/// A command, or a variable of the server that takes a number
pub struct Command {
    pub name: &'static str,
    pub help: &'static str,
    pub arguments: &'static [Argument],
    /// How many arguments say what the command is about. It makes no sense to have two that only
    /// differ in the others.
    key: usize,
    pub default: Option<i32>,
}

pub struct Argument {
    pub name: &'static str,
    kind: Kind,
}

#[derive(Clone, Copy)]
enum Kind {
    Int,
    Range([i32; 2]),
    Float,
    /// One of these words, which come with a description
    Word(&'static [(&'static str, &'static str)]),
    /// Everything up to the end
    Rest,
}

const fn argument(name: &'static str, kind: Kind) -> Argument {
    Argument { name, kind }
}

const VALUE: Argument = argument("value", Kind::Float);
const ZONE: Argument = argument("zone", Kind::Int);
const TUNING: Argument = argument("tuning", Kind::Word(TUNINGS));
const MESSAGE: Argument = argument("message", Kind::Rest);

macro_rules! int {
    ($name:literal, $default:literal, $range:expr, $help:literal) => {
        Command {
            name: $name,
            help: $help,
            arguments: &[argument("value", Kind::Range($range))],
            key: 0,
            default: Some($default),
        }
    };
}

const fn command(
    name: &'static str,
    key: usize,
    arguments: &'static [Argument],
    help: &'static str,
) -> Command {
    Command {
        name,
        help,
        arguments,
        key,
        default: None,
    }
}

/// From `config_variables.h` (those with `CFGFLAG_GAME`) and `editor_server_settings.cpp`, and those
/// of FoxNet for its moving tiles
pub static COMMANDS: &[Command] = &[
    int!(
        "sv_old_teleport_weapons",
        0,
        [0, 1],
        "Teleporting of all weapons (deprecated, use special entities instead)"
    ),
    int!(
        "sv_old_teleport_hook",
        0,
        [0, 1],
        "Hook through teleporter (deprecated, use special entities instead)"
    ),
    int!(
        "sv_teleport_hold_hook",
        0,
        [0, 1],
        "Hold hook when teleported"
    ),
    int!(
        "sv_teleport_lose_weapons",
        0,
        [0, 1],
        "Lose weapons when teleported (useful for some race maps)"
    ),
    int!(
        "sv_deepfly",
        1,
        [0, 1],
        "Allow fire non auto weapons when deep"
    ),
    int!(
        "sv_destroy_bullets_on_death",
        1,
        [0, 1],
        "Destroy bullets when their owner dies"
    ),
    int!(
        "sv_destroy_lasers_on_death",
        0,
        [0, 1],
        "Destroy lasers when their owner dies"
    ),
    int!(
        "sv_hit",
        1,
        [0, 1],
        "Whether players can hammer/grenade/laser each other or not"
    ),
    int!("sv_endless_drag", 0, [0, 1], "Turns endless hooking on/off"),
    int!(
        "sv_freeze_delay",
        3,
        [1, 30],
        "How many seconds the players will remain frozen (applies to all except delayed freeze in switch layer & deepfreeze)"
    ),
    int!(
        "sv_save_worse_scores",
        1,
        [0, 1],
        "Whether to save worse scores when you already have a better one"
    ),
    int!(
        "sv_pauseable",
        0,
        [0, 1],
        "Whether players can pause their char or not"
    ),
    int!(
        "sv_team",
        1,
        [0, 3],
        "Teams configuration (0 = off, 1 = on but optional, 2 = must play only with teams, 3 = forced random team only for you)"
    ),
    int!(
        "sv_min_team_size",
        2,
        [1, 128],
        "Minimum team size (finishing in a team smaller than this size gives you no teamrank)"
    ),
    int!("sv_max_team_size", 128, [1, 128], "Maximum team size"),
    int!(
        "sv_old_laser",
        0,
        [0, 1],
        "Whether lasers can hit you if you shot them and that they pull you towards the bounce origin (0 for all new maps) or lasers can't hit you if you shot them, and they pull others towards the shooter"
    ),
    int!(
        "sv_no_weak_hook",
        0,
        [0, 1],
        "Whether to use an alternative calculation for world ticks, that makes the hook behave like all players have strong."
    ),
    int!(
        "sv_reset_pickups",
        0,
        [0, 1],
        "Whether the weapons are reset on passing the start tile or not"
    ),
    int!(
        "sv_show_others_default",
        0,
        [0, 2],
        "Whether players see others by default (2 for own team)"
    ),
    int!(
        "sv_plasma_range",
        700,
        [1, 99999],
        "How far will the plasma gun track tees"
    ),
    int!(
        "sv_plasma_per_sec",
        3,
        [0, 50],
        "How many shots does the plasma gun fire per seconds"
    ),
    int!(
        "sv_dragger_range",
        700,
        [1, 99999],
        "How far will the dragger track tees"
    ),
    int!(
        "sv_solo_server",
        0,
        [0, 1],
        "Set server to solo mode (no player interactions, has to be set before loading the map)"
    ),
    int!(
        "sv_moving_tiles",
        0,
        [0, 1],
        "FoxNet: quads act like tiles, in layers called QFr, QUnFr, QDeath, QHook, QUnHook, QStopa or QCfrm"
    ),
    int!(
        "sv_kog_qquads_enable",
        0,
        [0, 1],
        "The same as sv_moving_tiles, for KoG"
    ),
    int!(
        "sv_moving_tiles_stop_time",
        0,
        [0, 1],
        "FoxNet: stops every quad"
    ),
    int!(
        "sv_qstopa_gives_dj",
        0,
        [0, 1],
        "FoxNet: whether standing on a QStopa quad gives back double jump"
    ),
    int!(
        "sv_quad_freeze_path",
        1,
        [0, 1],
        "FoxNet: whether QFr and QUnFr act on the whole path of a tick (1) or only where it ended (0)"
    ),
    int!(
        "sv_quad_solid_box",
        0,
        [0, 1],
        "FoxNet: whether QHook and QUnHook are tested against the whole tee (1) or only its corners (0)"
    ),
    int!(
        "sv_quad_solid_smooth",
        0,
        [0, 1],
        "FoxNet: better physics for QHook and QUnHook, with slopes to walk on (1), or as in older maps (0)"
    ),
    command(
        "tune",
        1,
        &[TUNING, VALUE],
        "Tune variable to value or show current value",
    ),
    command(
        "tune_zone",
        2,
        &[ZONE, TUNING, VALUE],
        "Tune in zone a variable to value",
    ),
    command(
        "tune_zone_enter",
        1,
        &[ZONE, MESSAGE],
        "Which message to display on zone enter; use 0 for normal area",
    ),
    command(
        "tune_zone_leave",
        1,
        &[ZONE, MESSAGE],
        "Which message to display on zone leave; use 0 for normal area",
    ),
    command(
        "mapbug",
        1,
        &[argument("mapbug", Kind::Word(MAP_BUGS))],
        "Enable map compatibility mode using the specified bug (example: grenade-doubleexplosion@ddnet.tw)",
    ),
    command(
        "switch_open",
        1,
        &[argument("switch", Kind::Int)],
        "Whether a switch is deactivated by default (otherwise activated)",
    ),
];

const MAP_BUGS: &[(&str, &str)] = &[("grenade-doubleexplosion@ddnet.tw", "")];

/// From `tuning.h`
const TUNINGS: &[(&str, &str)] = &[
    (
        "ground_control_speed",
        "Max speed the tee can get on ground",
    ),
    ("ground_control_accel", "Acceleration speed on the ground"),
    ("ground_friction", "Friction on the ground"),
    ("ground_jump_impulse", "Impulse when jumping on ground"),
    ("air_jump_impulse", "Impulse when jumping in air"),
    ("air_control_speed", "Max speed the tee can get in the air"),
    ("air_control_accel", "Acceleration speed in air"),
    ("air_friction", "Friction in the air"),
    ("hook_length", "Length of the hook"),
    ("hook_fire_speed", "How fast the hook is fired"),
    ("hook_drag_accel", "Acceleration when hook is stuck"),
    ("hook_drag_speed", "Drag speed of the hook"),
    ("gravity", "Gravity of the teeworld"),
    ("velramp_start", "Velocity ramp start"),
    ("velramp_range", "Velocity ramp range"),
    ("velramp_curvature", "Velocity ramp curvature"),
    ("gun_curvature", "Gun curvature"),
    ("gun_speed", "Gun speed"),
    ("gun_lifetime", "Gun lifetime"),
    ("shotgun_curvature", "Shotgun curvature"),
    ("shotgun_speed", "Shotgun speed"),
    (
        "shotgun_speeddiff",
        "(UNUSED) Speed difference between shotgun bullets",
    ),
    ("shotgun_lifetime", "(UNUSED) Shotgun lifetime"),
    ("grenade_curvature", "Grenade curvature"),
    ("grenade_speed", "Grenade speed"),
    ("grenade_lifetime", "Grenade lifetime"),
    ("laser_reach", "How long the laser can reach"),
    (
        "laser_bounce_delay",
        "When bouncing, stop the laser this long",
    ),
    ("laser_bounce_num", "How many times the laser can bounce"),
    (
        "laser_bounce_cost",
        "Remove this much from reach when laser is bouncing",
    ),
    ("laser_damage", "(UNUSED) Laser damage"),
    ("player_collision", "Enable player collisions"),
    ("player_hooking", "Enable player vs player hooking"),
    ("jetpack_strength", "Jetpack pistol strength"),
    ("shotgun_strength", "Shotgun pull strength"),
    (
        "explosion_strength",
        "Explosion strength (grenade for example)",
    ),
    ("hammer_strength", "Hammer strength"),
    ("hook_duration", "Hook duration"),
    (
        "hammer_fire_delay",
        "Delay of hammering (when hitting nothing)",
    ),
    ("gun_fire_delay", "Delay of firing gun"),
    ("shotgun_fire_delay", "Delay of firing shotgun"),
    ("grenade_fire_delay", "Delay of firing grenade"),
    ("laser_fire_delay", "Delay of firing laser laser"),
    ("ninja_fire_delay", "Delay of firing ninja"),
    (
        "hammer_hit_fire_delay",
        "Delay of hammering (when hitting another tee)",
    ),
    ("ground_elasticity_x", "Wall elasticity"),
    ("ground_elasticity_y", "Ground/ceiling elasticity"),
    ("moving_tiles", "FoxNet: the same as sv_moving_tiles"),
];

/// The parts of a line that somebody types
pub struct Line<'a> {
    text: &'a str,
    /// `None` if the server does not know it
    pub command: Option<&'static Command>,
    name: Range<usize>,
    arguments: Vec<Range<usize>>,
    is_comment: bool,
    /// Why the line would not work
    pub error: Option<String>,
}

/// Something that fits where the cursor is
pub struct Suggestion {
    pub text: &'static str,
    pub help: &'static str,
}

/// What entering a line would do
#[derive(Debug, PartialEq)]
pub enum Entry {
    Impossible,
    Add,
    /// Takes the place of this one, as there cannot be both
    Replace(usize),
}

/// Where the comment starts, or the length if there is none
fn comment(text: &str) -> usize {
    let (mut quoted, mut escaped) = (false, false);
    for (i, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '"' => quoted = !quoted,
            '\\' if quoted => escaped = true,
            '#' if !quoted => return i,
            _ => {}
        }
    }
    text.len()
}

/// Where a word that starts here ends, and whether its quotes are fine
fn word(text: &str, start: usize) -> (usize, bool) {
    let end = |from: usize| text[from..].find(' ').map_or(text.len(), |i| from + i);
    if !text[start..].starts_with('"') {
        return (end(start), !has_quotes(&text[start..end(start)]));
    }
    let mut escaped = false;
    for (i, c) in text[start + 1..].char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => {
                let close = start + 1 + i + 1;
                return (end(close), end(close) == close);
            }
            _ => {}
        }
    }
    (text.len(), false)
}

fn has_quotes(word: &str) -> bool {
    let mut escaped = false;
    word.chars().any(|c| {
        let quote = c == '"' && !escaped;
        escaped = c == '\\' && !escaped;
        quote
    })
}

impl<'a> Line<'a> {
    pub fn parse(text: &'a str) -> Self {
        let end = comment(text);
        let mut content = &text[..end];
        if end < text.len() {
            content = content.trim_end();
        }
        let name = 0..content.find(' ').unwrap_or(content.len());
        let known = |c: &&Command| c.name.eq_ignore_ascii_case(&content[name.clone()]);
        let mut line = Self {
            text,
            command: COMMANDS.iter().find(known),
            name: name.clone(),
            arguments: vec![],
            is_comment: content.is_empty() && end < text.len(),
            error: None,
        };
        let mut at = name.end;
        while at < content.len() {
            let start = at + 1;
            let argument = line
                .command
                .and_then(|c| c.arguments.get(line.arguments.len()));
            let quoted = content[start..].starts_with('"');
            let (end, intact) = match argument.map(|a| a.kind) {
                Some(Kind::Rest) if !quoted => (content.len(), true),
                _ => word(content, start),
            };
            if let (Some(argument), None) = (argument, &line.error) {
                let value = &content[start..end];
                line.error = match intact {
                    true => argument.check(value).err(),
                    false => Some(format!("The quotes of {value} are not complete")),
                };
            }
            line.arguments.push(start..end);
            at = end;
        }
        let expected = line.command.map(|c| c.arguments.len());
        let count = line.arguments.len();
        if content.is_empty() {
            line.error = (!line.is_comment).then(|| "Enter a command".into());
        } else if let Some(expected) = expected {
            if count > expected {
                line.error.get_or_insert("Too many values".into());
            } else if count < expected {
                line.error.get_or_insert("A value is missing".into());
            }
        } else {
            line.error = Some(format!("Unknown command '{}'", &content[name]));
        }
        line
    }

    /// Which part the cursor (as a byte offset) is on: 0 is the command, then its arguments.
    pub fn part_at(&self, cursor: usize) -> usize {
        let before = self.arguments.iter().filter(|a| a.start <= cursor);
        before.count()
    }

    /// Everything that starts with what is before the cursor, and what it would replace
    pub fn suggestions(&self, cursor: usize) -> (Range<usize>, Vec<Suggestion>) {
        let part = self.part_at(cursor);
        let range = match part {
            0 => self.name.clone(),
            _ => self.arguments[part - 1].clone(),
        };
        let typed = self.text.get(range.start..cursor.min(range.end));
        let Some(typed) = typed.filter(|_| cursor <= range.end && !self.is_comment) else {
            return (range, vec![]);
        };
        let fits = |text: &str| {
            let start = text.get(..typed.len());
            start.is_some_and(|start| start.eq_ignore_ascii_case(typed))
        };
        let words: Vec<Suggestion> = if part == 0 {
            let all = COMMANDS.iter().map(|c| (c.name, c.help));
            all.map(|(text, help)| Suggestion { text, help }).collect()
        } else {
            let argument = self.command.and_then(|c| c.arguments.get(part - 1));
            match argument.map(|a| a.kind) {
                Some(Kind::Word(words)) => {
                    let all = words.iter();
                    all.map(|(text, help)| Suggestion { text, help }).collect()
                }
                _ => vec![],
            }
        };
        let words = words.into_iter().filter(|s| fits(s.text));
        (range, words.collect())
    }

    /// What entering this line into a list of others would do. `unknown` also allows commands
    /// that the editor does not know, or values that seem wrong.
    pub fn entry<'b>(&self, mut others: impl Iterator<Item = &'b str>, unknown: bool) -> Entry {
        if self.text.trim().is_empty()
            || self.text.len() > MAX_LENGTH
            || (self.error.is_some() && !unknown)
        {
            return Entry::Impossible;
        }
        if self.is_comment {
            return Entry::Add;
        }
        let Some(command) = self.command else {
            let same = others.position(|o| o.eq_ignore_ascii_case(self.text));
            return match (same, self.arguments.first()) {
                (Some(index), _) => Entry::Replace(index),
                (None, Some(argument)) if !argument.is_empty() => Entry::Add,
                _ => Entry::Impossible,
            };
        };
        let key = |line: &str| -> Vec<String> {
            let words = line.split(' ').filter(|w| !w.is_empty());
            let words = words.take(1 + command.key);
            words.map(str::to_ascii_lowercase).collect()
        };
        let own = key(self.text);
        match others.position(|o| key(o) == own) {
            Some(index) => Entry::Replace(index),
            None => Entry::Add,
        }
    }
}

impl Argument {
    fn check(&self, value: &str) -> Result<(), String> {
        let name = self.name;
        let wrong = |what: &str| Err(format!("The {name} has to be {what}"));
        match self.kind {
            _ if value.is_empty() => Err(format!("The {name} is missing")),
            Kind::Int if value.parse::<i32>().is_err() => wrong("a whole number"),
            Kind::Float if !value.parse::<f32>().is_ok_and(f32::is_finite) => wrong("a number"),
            Kind::Range([min, max]) => match value.parse() {
                Ok(value) if (min..=max).contains(&value) => Ok(()),
                _ => wrong(&format!("a whole number from {min} to {max}")),
            },
            Kind::Word(words) if !words.iter().any(|w| w.0.eq_ignore_ascii_case(value)) => {
                Err(format!("There is no {name} '{value}'"))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(text: &str) -> Option<String> {
        Line::parse(text).error
    }

    #[test]
    fn valid_lines_are_accepted() {
        for line in [
            "sv_deepfly 0",
            "SV_Deepfly 1",
            "tune gravity -0.5",
            "tune_zone 1 hook_length 500",
            "tune_zone_enter 3 Slow down, please",
            "tune_zone_enter 3 \"with # and \\\" inside\"",
            "switch_open 5 # the first door",
            "mapbug grenade-doubleexplosion@ddnet.tw",
            "# only a comment",
        ] {
            assert_eq!(error(line), None, "{line}");
        }
    }

    #[test]
    fn invalid_lines_say_why() {
        for (line, part) in [
            ("", "Enter"),
            ("sv_nothing 1", "Unknown"),
            ("sv_deepfly", "missing"),
            ("sv_deepfly ", "missing"),
            ("sv_deepfly 2", "from 0 to 1"),
            ("sv_deepfly 1 1", "many"),
            ("sv_deepfly  1", "missing"),
            ("tune gravity", "missing"),
            ("tune gravity x", "number"),
            ("tune gravityy 1", "no tuning"),
            ("tune_zone 1.5 gravity 1", "whole"),
            ("tune_zone_enter 1 \"open", "quotes"),
            ("tune_zone_enter 1 \"a\"b", "quotes"),
            ("tune_zone_enter 1 \"a\" b", "many"),
        ] {
            let error = error(line).unwrap_or_default();
            assert!(error.contains(part), "{line}: {error}");
        }
    }

    #[test]
    fn one_command_replaces_another_about_the_same_thing() {
        let list = [
            "sv_deepfly 0",
            "tune gravity 1",
            "tune_zone 1 gravity 1",
            "tune_zone 2 gravity 1",
            "tune_zone_enter 1 Hello",
            "other thing",
            "switch_open 1",
        ];
        let entry = |line, unknown| Line::parse(line).entry(list.into_iter(), unknown);
        for (line, expected) in [
            ("sv_deepfly 1", Entry::Replace(0)),
            ("sv_hit 0", Entry::Add),
            ("Tune Gravity 2", Entry::Replace(1)),
            ("tune hook_length 2", Entry::Add),
            ("tune_zone 2 gravity 5", Entry::Replace(3)),
            ("tune_zone 2 hook_length 5", Entry::Add),
            ("tune_zone_enter 1 Bye", Entry::Replace(4)),
            ("tune_zone_leave 1 Bye", Entry::Add),
            ("switch_open 2", Entry::Add),
            ("# text", Entry::Add),
            ("other thing", Entry::Impossible),
            ("tune gravity x", Entry::Impossible),
            ("", Entry::Impossible),
        ] {
            assert_eq!(entry(line, false), expected, "{line}");
        }
        assert_eq!(entry("other thing", true), Entry::Replace(5));
        assert_eq!(entry("other things", true), Entry::Add);
        assert_eq!(entry("other", true), Entry::Impossible);
        let long = format!("tune_zone_enter 9 {}", "x".repeat(300));
        assert_eq!(entry(&long, true), Entry::Impossible);
    }

    #[test]
    fn suggestions_depend_on_the_cursor() {
        let names = |line: &str, cursor| {
            let (range, words) = Line::parse(line).suggestions(cursor);
            let words: Vec<_> = words.iter().map(|s| s.text).collect();
            (range, words)
        };
        let (range, words) = names("tune_zone_ 1", 10);
        assert_eq!(
            (range, words),
            (0..10, vec!["tune_zone_enter", "tune_zone_leave"])
        );
        assert_eq!(names("tune gravi 1", 10), (5..10, vec!["gravity"]));
        assert_eq!(names("tune_zone 1 ", 12).1.len(), TUNINGS.len());
        assert_eq!(names("", 0).1.len(), COMMANDS.len());
        for (line, cursor) in [
            ("# tune", 6),
            ("tune_zone 1", 11),
            ("ä", 1),
            ("sv_hit 1", 99),
        ] {
            assert!(names(line, cursor).1.is_empty(), "{line}");
        }
    }

    #[test]
    fn any_text_can_be_parsed() {
        let parts = [
            "tune",
            " ",
            "\"",
            "\\",
            "#",
            "ä",
            "tune_zone_enter",
            "1",
            "sv_hit",
        ];
        for n in 0..parts.len().pow(5) {
            let digits = (0..5).map(|i| n / parts.len().pow(i) % parts.len());
            let text: String = digits.map(|i| parts[i]).collect();
            let line = Line::parse(&text);
            for cursor in 0..=text.len() + 1 {
                line.suggestions(cursor);
            }
            line.entry([text.as_str()].into_iter(), true);
        }
    }
}
