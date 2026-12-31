//! Finds what is probably forgotten or wrong in a map, before it is released.

use crate::tiles::{TELE_CHECK, TELE_CHECK_OUT, is_valid};
use ddmap::*;
use physics::QuadZone;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Something does not work ingame.
    Problem,
    /// Something has no effect, or may be intended.
    Hint,
}

/// What it is about
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    Map,
    Tile(Id, [i32; 2]),
    Layer(Id),
    Image(Id),
    Sound(Id),
    Envelope(Id),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub severity: Severity,
    pub text: String,
    pub place: Place,
}

const START: u8 = 33;
const FINISH: u8 = 34;
const SPAWNS: [u8; 3] = [192, 193, 194];
const TELE_OUT: u8 = 27;
/// Teleporters for players, weapons and the hook, which all go to the same exits
const TELE_IN: [u8; 4] = [10, 14, 15, 26];
/// Tiles that turn a switch on or off
const TOGGLES: std::ops::RangeInclusive<u8> = 22..=25;
/// Tiles of the switch layer that use the number for something else, or not at all
const NO_SWITCH: [u8; 7] = [7, 19, 20, 79, 95, 98, 99];

pub fn is_envelope_used(map: &Map, id: Id) -> bool {
    let id = Some(id);
    map.layers().any(|layer| match &layer.content {
        LayerContent::Tiles(_) => layer.props.color_env == id,
        LayerContent::Quads(quads) => quads.iter().any(|q| q.pos_env == id || q.color_env == id),
        LayerContent::Sounds { sources, .. } => {
            sources.iter().any(|s| s.pos_env == id || s.sound_env == id)
        }
    })
}

/// Which numbers some tiles of a layer have, and where the first one is
struct Numbers([Option<[i32; 2]>; 256]);

impl Numbers {
    fn of(tiles: &Tiles, matches: impl Fn(u8) -> bool) -> Self {
        let mut first = [None; 256];
        for (x, y, cell) in tiles.used().filter(|(.., c)| matches(c.index)) {
            first[cell.number as usize].get_or_insert([x as i32, y as i32]);
        }
        // Zero means that there is no number.
        first[0] = None;
        Self(first)
    }

    /// Those that the others do not have
    fn without<'a>(&'a self, others: &'a Self) -> impl Iterator<Item = (usize, [i32; 2])> + 'a {
        let numbers = self.0.iter().enumerate();
        numbers.filter_map(|(n, at)| Some((n, (*at)?)).filter(|_| others.0[n].is_none()))
    }
}

struct Check<'a> {
    map: &'a Map,
    found: Vec<Finding>,
}

/// Everything that was found, with the problems first. `is_standard` tells whether everybody has
/// an external image.
pub fn check(map: &Map, is_standard: impl Fn(&str) -> bool) -> Vec<Finding> {
    let mut check = Check { map, found: vec![] };
    check.race();
    check.teleporters();
    check.switches();
    check.layers();
    check.moving_tiles();
    check.files(is_standard);
    check.found.sort_by_key(|f| f.severity);
    check.found
}

impl Check<'_> {
    fn problem(&mut self, place: Place, text: impl Into<String>) {
        self.add(Severity::Problem, place, text.into());
    }

    fn hint(&mut self, place: Place, text: impl Into<String>) {
        self.add(Severity::Hint, place, text.into());
    }

    fn add(&mut self, severity: Severity, place: Place, text: String) {
        self.found.push(Finding {
            severity,
            text,
            place,
        });
    }

    fn physics(&self, kind: TilesKind) -> Option<(Id, &Tiles)> {
        let layer = self.map.physics_layer(kind)?;
        Some((layer.id, layer.tiles()?))
    }

    fn race(&mut self) {
        let mut exists = [false; 256];
        for kind in [TilesKind::Game, TilesKind::Front] {
            let tiles = self.physics(kind).into_iter().flat_map(|(_, t)| t.used());
            tiles.for_each(|(.., cell)| exists[cell.index as usize] = true);
        }
        if !SPAWNS.into_iter().any(|i| exists[i as usize]) {
            self.problem(Place::Map, "There is no spawn");
        }
        if !exists[START as usize] {
            self.problem(Place::Map, "There is no start line");
        }
        if !exists[FINISH as usize] {
            self.problem(Place::Map, "There is no finish line");
        }
    }

    fn teleporters(&mut self) {
        let Some((layer, tiles)) = self.physics(TilesKind::Tele) else {
            return;
        };
        let entrances = Numbers::of(tiles, |i| TELE_IN.contains(&i));
        let exits = Numbers::of(tiles, |i| i == TELE_OUT);
        let checkpoints = Numbers::of(tiles, |i| i == TELE_CHECK);
        let checkpoint_exits = Numbers::of(tiles, |i| i == TELE_CHECK_OUT);
        for (n, at) in entrances.without(&exits) {
            let text = format!("Teleporter {n} has no exit");
            self.problem(Place::Tile(layer, at), text);
        }
        for (n, at) in checkpoints.without(&checkpoint_exits) {
            let text = format!("Checkpoint {n} has no exit");
            self.problem(Place::Tile(layer, at), text);
        }
        for (n, at) in exits.without(&entrances) {
            let text = format!("Nothing leads to teleporter exit {n}");
            self.hint(Place::Tile(layer, at), text);
        }
        for (n, at) in checkpoint_exits.without(&checkpoints) {
            let text = format!("Nothing leads to checkpoint exit {n}");
            self.hint(Place::Tile(layer, at), text);
        }
    }

    fn switches(&mut self) {
        let Some((layer, tiles)) = self.physics(TilesKind::Switch) else {
            return;
        };
        let toggles = Numbers::of(tiles, |i| TOGGLES.contains(&i));
        let switched = |i| i != 0 && !TOGGLES.contains(&i) && !NO_SWITCH.contains(&i);
        let switched = Numbers::of(tiles, switched);
        for (n, at) in toggles.without(&switched) {
            let text = format!("Switch {n} does not change anything");
            self.hint(Place::Tile(layer, at), text);
        }
        for (n, at) in switched.without(&toggles) {
            let text = format!("Nothing turns switch {n} on or off");
            self.hint(Place::Tile(layer, at), text);
        }
    }

    fn layers(&mut self) {
        for layer in self.map.layers() {
            let place = Place::Layer(layer.id);
            let name = crate::history::layer_name(layer);
            let is_empty = match &layer.content {
                LayerContent::Tiles(tiles) => {
                    let unused = |(.., c): &(u32, u32, Cell)| !is_valid(tiles.kind, c.index);
                    let mut unused = tiles.used().filter(unused);
                    if let Some((x, y, _)) = unused.next() {
                        let place = Place::Tile(layer.id, [x as i32, y as i32]);
                        let count = unused.count() + 1;
                        let tiles = if count == 1 { "tile" } else { "tiles" };
                        let text = format!("{count} {tiles} without a function in {name}");
                        self.hint(place, text);
                    }
                    let has_tiles = tiles.used().any(|(.., c)| c.index != 0);
                    !has_tiles && tiles.kind != TilesKind::Game
                }
                LayerContent::Quads(quads) => quads.is_empty(),
                LayerContent::Sounds { sound, sources } => {
                    let exists = |id: &Id| self.map.sounds.iter().any(|s| s.id == *id);
                    if !sources.is_empty() && !sound.as_ref().is_some_and(exists) {
                        self.problem(place, format!("Sound layer {name} has no sound"));
                    }
                    sources.is_empty()
                }
            };
            if is_empty {
                self.hint(place, format!("Layer {name} is empty"));
            }
        }
    }

    /// Quads that act like tiles on FoxNet need the exact names, and a setting that turns them on.
    fn moving_tiles(&mut self) {
        let is_on = physics::Settings::new(self.map).has_moving_tiles();
        let mut has_warned = false;
        for group in &self.map.groups {
            for layer in &group.layers {
                let (place, name) = (Place::Layer(layer.id), &layer.props.name);
                if QuadZone::of_layer(group, layer).is_none() {
                    let is_quads = matches!(layer.content, LayerContent::Quads(_));
                    let same = |n: &&str| n.eq_ignore_ascii_case(name);
                    let mut names = QuadZone::NAMES.map(|(name, _)| name).into_iter();
                    if let Some(right) = names.find(same).filter(|n| is_quads && n != name) {
                        let text = format!("Layer {name} does nothing, it has to be {right}");
                        self.problem(place, text);
                    }
                    continue;
                }
                if !is_on {
                    if !std::mem::replace(&mut has_warned, true) {
                        let text = format!("Layer {name} needs the setting sv_moving_tiles 1");
                        self.problem(place, text);
                    }
                    continue;
                }
                let props = &group.props;
                if props.offset != [0; 2] || props.parallax != [100; 2] {
                    let text = format!("Quads of {name} act elsewhere, as their group moves");
                    self.hint(place, text);
                }
            }
        }
    }

    fn files(&mut self, is_standard: impl Fn(&str) -> bool) {
        for image in &self.map.images {
            let (place, name) = (Place::Image(image.id), &image.name);
            let mut users = self.map.layers();
            let mut users = users.by_ref().filter(|l| l.props.image == Some(image.id));
            let Some(first) = users.next() else {
                self.hint(place, format!("Image {name} is not used"));
                continue;
            };
            if image.external && !is_standard(name) {
                let text = format!("Image {name} is not embedded");
                self.problem(place, text);
            }
            let has_tiles = first.tiles().is_some() || users.any(|l| l.tiles().is_some());
            let fits = image.width % 16 == 0 && image.height % 16 == 0;
            if has_tiles && !fits {
                let text = format!("The size of image {name} is not divisible by 16");
                self.problem(place, text);
            }
        }
        for sound in &self.map.sounds {
            let uses = |l: &Layer| matches!(&l.content, LayerContent::Sounds { sound: id, .. } if *id == Some(sound.id));
            if !self.map.layers().any(uses) {
                let text = format!("Sound {} is not used", sound.name);
                self.hint(Place::Sound(sound.id), text);
            }
        }
        for (i, envelope) in self.map.envelopes.iter().enumerate() {
            if !is_envelope_used(self.map, envelope.id) {
                let text = format!("Envelope #{i} {} is not used", envelope.name);
                self.hint(Place::Envelope(envelope.id), text.replace("  ", " "));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(map: &Map, severity: Severity) -> Vec<String> {
        let found = check(map, |name| name == "standard");
        let found = found.into_iter().filter(|f| f.severity == severity);
        found.map(|f| f.text).collect()
    }

    fn physics(map: &mut Map, id: u64, kind: TilesKind, cells: &[(i32, u8, u8)]) {
        let mut tiles = Tiles::new(kind, 50, 50);
        for (x, index, number) in cells {
            let cell = Cell {
                index: *index,
                number: *number,
                ..Default::default()
            };
            tiles.set(*x, 3, cell);
        }
        let game = map.groups.iter_mut().find(|g| {
            let is_game = |l: &Layer| l.tiles().is_some_and(|t| t.kind == TilesKind::Game);
            g.layers.iter().any(is_game)
        });
        game.unwrap().layers.push(Layer {
            id: Id(id),
            props: LayerProps::default(),
            content: LayerContent::Tiles(tiles),
        });
    }

    #[test]
    fn spawn_start_and_finish_can_be_on_both_layers() {
        let mut map = Map::default_map();
        let missing = [
            "There is no spawn",
            "There is no start line",
            "There is no finish line",
        ];
        assert_eq!(texts(&map, Severity::Problem), missing);
        let cells = [(1, 192, 0), (2, START, 0), (3, FINISH, 0)];
        physics(&mut map, 100, TilesKind::Front, &cells);
        assert!(texts(&map, Severity::Problem).is_empty());
        assert!(texts(&map, Severity::Hint).is_empty());
    }

    #[test]
    fn numbers_without_a_counterpart_are_found() {
        let mut map = Map::default_map();
        let cells = [(1, 192, 0), (2, START, 0), (3, FINISH, 0)];
        physics(&mut map, 100, TilesKind::Front, &cells);
        let tele = [
            // Complete, with several kinds of entrances
            (1, 26, 1),
            (2, 14, 2),
            (3, 27, 1),
            (4, 27, 2),
            (5, 29, 1),
            (6, 30, 1),
            // Goes to the last checkpoint
            (7, 31, 0),
            // Incomplete
            (8, 10, 3),
            (9, 27, 4),
            // Checkpoints are counted on their own.
            (10, 29, 4),
            (11, 30, 3),
        ];
        physics(&mut map, 101, TilesKind::Tele, &tele);
        let door = 191 + 49;
        let switch = [
            (1, 22, 1),
            (2, door, 1),
            // Always on, and penalties with seconds
            (3, 9, 0),
            (4, 79, 30),
            (5, 24, 2),
            (6, 12, 3),
        ];
        physics(&mut map, 102, TilesKind::Switch, &switch);
        let problems = ["Teleporter 3 has no exit", "Checkpoint 4 has no exit"];
        assert_eq!(texts(&map, Severity::Problem), problems);
        let hints = [
            "Nothing leads to teleporter exit 4",
            "Nothing leads to checkpoint exit 3",
            "Switch 2 does not change anything",
            "Nothing turns switch 3 on or off",
        ];
        assert_eq!(texts(&map, Severity::Hint), hints);
        let found = check(&map, |_| true);
        assert_eq!(found[0].place, Place::Tile(Id(101), [8, 3]));
    }

    #[test]
    fn moving_tiles_need_the_right_name_and_a_setting() {
        let mut map = Map::default_map();
        let cells = [(1, 192, 0), (2, START, 0), (3, FINISH, 0)];
        physics(&mut map, 100, TilesKind::Front, &cells);
        let mut add = |id: u64, name: &str, offset| {
            let quad = Quad::new(Id(id + 2), [[0; 2]; 5]);
            map.groups.push(Group {
                id: Id(id),
                props: GroupProps {
                    offset: [offset, 0],
                    ..GroupProps::default()
                },
                layers: vec![Layer {
                    id: Id(id + 1),
                    props: LayerProps {
                        name: name.into(),
                        ..LayerProps::default()
                    },
                    content: LayerContent::Quads(vec![quad]),
                }],
            });
        };
        add(200, "QUnfr", 0);
        add(210, "QFr", 0);
        add(220, "QHook", 5);
        let wrong = "Layer QUnfr does nothing, it has to be QUnFr";
        let missing = "Layer QFr needs the setting sv_moving_tiles 1";
        assert_eq!(texts(&map, Severity::Problem), [wrong, missing]);
        map.settings.push(Setting {
            id: Id(300),
            command: b"sv_moving_tiles 1".to_vec(),
        });
        assert_eq!(texts(&map, Severity::Problem), [wrong]);
        let hint = "Quads of QHook act elsewhere, as their group moves";
        assert_eq!(texts(&map, Severity::Hint), [hint]);
    }

    #[test]
    fn images_and_unknown_tiles_are_found() {
        let mut map = Map::default_map();
        let cells = [(1, 192, 0), (2, START, 0), (3, FINISH, 0), (4, 250, 0)];
        physics(&mut map, 100, TilesKind::Front, &cells);
        let image = |id, name: &str, width| Image {
            id: Id(id),
            name: name.into(),
            width,
            height: 64,
            external: true,
            pixels: None,
        };
        map.images = vec![
            image(200, "standard", 64),
            image(201, "own", 60),
            image(202, "spare", 64),
        ];
        for (i, image) in [200, 201].into_iter().enumerate() {
            let props = LayerProps {
                image: Some(Id(image)),
                ..Default::default()
            };
            let content = LayerContent::Tiles(Tiles::new(TilesKind::Tiles, 5, 5));
            let id = Id(300 + i as u64);
            map.groups[0].layers.push(Layer { id, props, content });
        }
        let problems = [
            "Image own is not embedded",
            "The size of image own is not divisible by 16",
        ];
        assert_eq!(texts(&map, Severity::Problem), problems);
        let hints = [
            "Layer Tiles is empty",
            "Layer Tiles is empty",
            "1 tile without a function in Front",
            "Image spare is not used",
        ];
        assert_eq!(texts(&map, Severity::Hint), hints);
    }
}
