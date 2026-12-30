//! Chooses tiles by rules, with the same rule files and results as DDNet's automapper.

use crate::{Op, Session};
use ddmap::{Cell, Id, Layer, Map, Tiles, TilesKind};

const XFLIP: u8 = 1;
const YFLIP: u8 = 2;
const ROTATE: u8 = 8;
/// Set in the flags of a layer whose automapper runs after every edit
pub const AUTOMATIC: i32 = 1;
/// Tiles below which threads would not make it faster
const PARALLEL_FROM: usize = 1 << 15;
/// Bigger edits are split, as they would be too much for a single network message.
const CELLS_PER_EDIT: usize = 1 << 19;

/// What the first run can look at instead of the layer itself: the whole game layer, or only
/// one of its tiles
pub const REFERENCES: [(&str, Option<u8>); 10] = [
    ("Game Layer", None),
    ("Hookable", Some(1)),
    ("Death", Some(2)),
    ("Unhookable", Some(3)),
    ("Freeze", Some(9)),
    ("Unfreeze", Some(11)),
    ("Deep Freeze", Some(12)),
    ("Deep Unfreeze", Some(13)),
    ("Live Freeze", Some(144)),
    ("Live Unfreeze", Some(145)),
];

/// The content of a rule file
#[derive(Debug, Default)]
pub struct Rules {
    pub configs: Vec<Config>,
}

#[derive(Debug)]
pub struct Config {
    pub name: String,
    runs: Vec<Run>,
    /// How far the rules look to the left, top, right and bottom
    reach: [i32; 4],
}

#[derive(Debug)]
struct Run {
    rules: Vec<Rule>,
    /// Whether all tiles are chosen by what the layer was before the run
    copy: bool,
}

#[derive(Debug)]
struct Rule {
    tile: Tile,
    conditions: Vec<Condition>,
    probability: f32,
    modulos: Vec<[i32; 4]>,
    default_condition: bool,
    skip_empty: bool,
    skip_full: bool,
}

#[derive(Debug)]
struct Condition {
    x: i32,
    y: i32,
    /// Whether one of the tiles has to be there, or none of them
    wanted: bool,
    /// Index (-1 is outside of the layer) and flags, if they matter
    tiles: Vec<(i32, Option<u8>)>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Tile {
    index: u8,
    flags: u8,
}

/// The number at the start of a word, which can be followed by anything, like with `scanf`.
fn number<T: std::str::FromStr>(word: Option<&str>) -> Option<T> {
    let word = word?;
    let end = word
        .char_indices()
        .find(|(i, c)| !(c.is_ascii_digit() || *c == '.' || (*i == 0 && matches!(c, '-' | '+'))))
        .map_or(word.len(), |(i, _)| i);
    word[..end].parse().ok()
}

fn flag(word: &str) -> u8 {
    match word {
        "XFLIP" => XFLIP,
        "YFLIP" => YFLIP,
        "ROTATE" => ROTATE,
        _ => 0,
    }
}

/// Reads `1 XFLIP OR 2 NONE OR 3`.
fn parse_tiles<'a>(mut words: impl Iterator<Item = &'a str>) -> Vec<(i32, Option<u8>)> {
    let mut tiles = vec![];
    while let Some(index) = number(words.next()) {
        let (mut flags, mut test) = (0, false);
        let mut more = false;
        for i in 0..4 {
            match words.next() {
                Some("OR") => {
                    more = true;
                    break;
                }
                Some(word) if i == 0 => {
                    flags = flag(word);
                    test = flags != 0 || word == "NONE";
                }
                Some(word) if i < 3 && flags != 0 => flags |= flag(word),
                _ => break,
            }
        }
        tiles.push((index, test.then_some(flags)));
        if !more {
            break;
        }
    }
    tiles
}

impl Rules {
    /// Reads a rule file. Like in DDNet, lines that make no sense are skipped.
    pub fn parse(text: &str) -> Self {
        let mut rules = Self::default();
        for line in text.lines() {
            if let Some(name) = line.strip_prefix('[') {
                let mut name = name.trim_end().to_owned();
                name.pop();
                rules.configs.push(Config {
                    name,
                    runs: vec![Run::new()],
                    reach: [0; 4],
                });
            } else if let Some(config) = rules.configs.last_mut() {
                config.parse_line(line);
            }
        }
        let runs = rules.configs.iter_mut().flat_map(|c| &mut c.runs);
        runs.flat_map(|r| &mut r.rules).for_each(Rule::finish);
        rules
    }
}

impl Config {
    fn parse_line(&mut self, line: &str) {
        let run = self.runs.last_mut().expect("configs start with a run");
        let mut words = line.split_ascii_whitespace();
        words.next();
        if line.starts_with("NewRun") {
            self.runs.push(Run::new());
        } else if line.starts_with("NoLayerCopy") {
            run.copy = false;
        } else if line.starts_with("Index") {
            let index: i32 = number(words.next()).unwrap_or(0);
            run.rules.push(Rule {
                tile: Tile {
                    index: index as u8,
                    flags: words.take(3).fold(0, |flags, word| flags | flag(word)),
                },
                conditions: vec![],
                probability: 1.0,
                modulos: vec![],
                default_condition: true,
                skip_empty: false,
                skip_full: false,
            });
        } else if let Some(rule) = run.rules.last_mut() {
            if line.starts_with("Pos") {
                let Some((x, y)) = number(words.next()).zip(number(words.next())) else {
                    return;
                };
                let (wanted, tiles) = match words.next() {
                    Some("EMPTY") => (true, vec![(0, None)]),
                    Some("FULL") => (false, vec![(0, None)]),
                    Some("INDEX") => (true, parse_tiles(words)),
                    Some("NOTINDEX") => (false, parse_tiles(words)),
                    _ => return,
                };
                let [left, top, right, bottom] = self.reach;
                self.reach = [left.min(x), top.min(y), right.max(x), bottom.max(y)];
                rule.add_condition(Condition {
                    x,
                    y,
                    wanted,
                    tiles,
                });
            } else if line.starts_with("Random") {
                let word = words.next();
                if let Some(value) = number::<f32>(word) {
                    let percent = word.is_some_and(|w| {
                        w.find(|c: char| !matches!(c, '0'..='9' | '.' | '-' | '+'))
                            .is_some_and(|i| w[i..].starts_with('%'))
                    });
                    rule.probability = if percent { value / 100.0 } else { 1.0 / value };
                }
            } else if line.starts_with("Modulo") {
                let mut values = [0; 4].map(|_| number(words.next()).unwrap_or(0));
                values[..2]
                    .iter_mut()
                    .filter(|v| **v == 0)
                    .for_each(|v| *v = 1);
                rule.modulos.push(values);
            } else if line.starts_with("NoDefaultRule") {
                rule.default_condition = false;
            }
        }
    }
}

impl Run {
    fn new() -> Self {
        Self {
            rules: vec![],
            copy: true,
        }
    }
}

impl Rule {
    fn add_condition(&mut self, condition: Condition) {
        if (condition.x, condition.y) == (0, 0) {
            for (index, _) in &condition.tiles {
                match (index, condition.wanted) {
                    (0, true) => self.skip_full = true,
                    (1.., true) | (0, false) => self.skip_empty = true,
                    _ => {}
                }
            }
        }
        self.conditions.push(condition);
    }

    /// Without a rule for the tile itself, only tiles that are not empty are changed.
    fn finish(&mut self) {
        let own = |c: &&Condition| (c.x, c.y) == (0, 0) && c.wanted;
        let own = self.conditions.iter().find(own);
        let for_empty = own.is_some_and(|c| c.tiles.iter().any(|t| t.0 == 0));
        if !for_empty && self.default_condition {
            self.conditions.push(Condition {
                x: 0,
                y: 0,
                wanted: false,
                tiles: vec![(0, None)],
            });
            (self.skip_empty, self.skip_full) = (true, false);
        }
        if self.skip_empty && self.skip_full {
            (self.skip_empty, self.skip_full) = (false, false);
        }
    }

    fn allows(&self, read: &Grid, x: i32, y: i32) -> bool {
        self.conditions.iter().all(|c| {
            let tile = read.get(x as i64 + c.x as i64, y as i64 + c.y as i64);
            let (index, flags) = tile.map_or((-1, 0), |t| {
                (t.index as i32, t.flags & (XFLIP | YFLIP | ROTATE))
            });
            let found = c
                .tiles
                .iter()
                .any(|(i, f)| *i == index && f.is_none_or(|f| f == flags));
            found == c.wanted
        })
    }
}

/// The part of a layer that is looked at
#[derive(Clone)]
struct Grid {
    width: usize,
    height: usize,
    tiles: Vec<Tile>,
}

impl Grid {
    /// Copies an area (left, top, right, bottom), which can be bigger than the layer.
    fn cut(layer: &Tiles, [left, top, right, bottom]: [i32; 4]) -> Self {
        let mut tiles = Vec::with_capacity((right - left) as usize * (bottom - top) as usize);
        for y in top..bottom {
            let row = (left..right).map(|x| {
                layer.get(x, y).map_or(Tile::default(), |c| Tile {
                    index: c.index,
                    flags: c.flags,
                })
            });
            tiles.extend(row);
        }
        Self {
            width: (right - left) as usize,
            height: (bottom - top) as usize,
            tiles,
        }
    }

    fn get(&self, x: i64, y: i64) -> Option<Tile> {
        let inside = x >= 0 && y >= 0 && x < self.width as i64 && y < self.height as i64;
        inside.then(|| self.tiles[y as usize * self.width + x as usize])
    }
}

fn hash(mut n: u32) -> u32 {
    n = n.wrapping_add(1);
    n ^= n >> 17;
    n = n.wrapping_mul(0xed5ad4bb);
    n ^= n >> 11;
    n = n.wrapping_mul(0xac4c1b51);
    n ^= n >> 15;
    n = n.wrapping_mul(0x31848bab);
    n ^ n >> 14
}

/// Always the same for the same place and rule, so that nothing flickers while painting
fn chance(seed: i32, run: usize, rule: usize, x: i32, y: i32) -> f32 {
    let values = [seed as u32, run as u32, rule as u32, x as u32, y as u32];
    let combined = values.iter().fold(1u32, |sum, value| {
        sum.wrapping_mul(31).wrapping_add(hash(*value))
    });
    (hash(combined.wrapping_mul(31)) % 65536) as f32
}

/// Where a run happens
struct Place {
    seed: i32,
    run: usize,
    /// Position of the grid in the layer
    offset: [i32; 2],
    /// Whether the run looks at the game layer
    referenced: bool,
}

impl Place {
    /// What a rule makes of `tile` at a position of the grid
    fn apply(&self, i: usize, rule: &Rule, read: &Grid, tile: Tile, x: i32, y: i32) -> Tile {
        let empty = read.tiles[y as usize * read.width + x as usize].index == 0;
        if empty && tile.index != 0 && self.referenced {
            return Tile {
                index: 0,
                flags: rule.tile.flags,
            };
        }
        if (empty && rule.skip_empty) || (!empty && rule.skip_full) || !rule.allows(read, x, y) {
            return tile;
        }
        let (x, y) = (x + self.offset[0], y + self.offset[1]);
        let on_grid = |[mod_x, mod_y, offset_x, offset_y]: &[i32; 4]| {
            x.wrapping_add(*offset_x).wrapping_rem(*mod_x) == 0
                && y.wrapping_add(*offset_y).wrapping_rem(*mod_y) == 0
        };
        if !rule.modulos.is_empty() && !rule.modulos.iter().any(on_grid) {
            return tile;
        }
        let always = rule.probability >= 1.0;
        if always || chance(self.seed, self.run, i, x, y) < 65536.0 * rule.probability {
            rule.tile
        } else {
            tile
        }
    }

    fn apply_all(&self, run: &Run, read: &Grid, write: &mut [Tile], first_row: usize) {
        let skip_empty = !self.referenced && run.rules.iter().all(|r| r.skip_empty);
        let width = read.width;
        for (at, tile) in write.iter_mut().enumerate() {
            let (x, y) = (at % width, first_row + at / width);
            if skip_empty && read.tiles[y * width + x].index == 0 {
                continue;
            }
            for (i, rule) in run.rules.iter().enumerate() {
                *tile = self.apply(i, rule, read, *tile, x as i32, y as i32);
            }
        }
    }
}

impl Config {
    /// Maps an area (x, y, width, height) that was changed, and as much around it as the rules
    /// look at. Returns the tiles that are different afterwards.
    ///
    /// `reference` is an index of [`REFERENCES`].
    pub fn run(
        &self,
        layer: &Tiles,
        game: Option<&Tiles>,
        reference: Option<usize>,
        seed: i32,
        [x, y, w, h]: [i32; 4],
    ) -> Vec<(u16, u16, Cell)> {
        let size = [layer.width as i64, layer.height as i64];
        // The rules of an area depend on tiles that can depend on others again.
        let around = |times: i64| -> [i32; 4] {
            let reach = self.reach.map(|r| r as i64 * times);
            let (x, y, w, h) = (x as i64, y as i64, w as i64, h as i64);
            let area = [
                x + reach[0],
                y + reach[1],
                x + w + reach[2],
                y + h + reach[3],
            ];
            std::array::from_fn(|i| area[i].clamp(0, size[i % 2]) as i32)
        };
        let (changed, area) = (around(1), around(3));
        if area[0] >= area[2] || area[1] >= area[3] {
            return vec![];
        }
        let mut grid = Grid::cut(layer, area);
        let reference = reference.and_then(|r| REFERENCES.get(r)).zip(game);
        for (number, run) in self.runs.iter().enumerate() {
            let referenced = reference.filter(|_| number == 0);
            let place = Place {
                seed,
                run: number,
                offset: [area[0], area[1]],
                referenced: referenced.is_some(),
            };
            let read = match referenced {
                Some(((_, wanted), game)) => {
                    let mut read = Grid::cut(game, area);
                    // DDNet ignores which tile was chosen if the run does not copy.
                    if let Some(wanted) = wanted.filter(|_| run.copy) {
                        let others = read.tiles.iter_mut().filter(|t| t.index != wanted);
                        others.for_each(|t| t.index = 0);
                    }
                    read
                }
                None if run.copy => grid.clone(),
                None => {
                    for y in 0..grid.height as i32 {
                        for x in 0..grid.width as i32 {
                            let at = y as usize * grid.width + x as usize;
                            for (i, rule) in run.rules.iter().enumerate() {
                                let tile = grid.tiles[at];
                                grid.tiles[at] = place.apply(i, rule, &grid, tile, x, y);
                            }
                        }
                    }
                    continue;
                }
            };
            let threads = match grid.tiles.len() >= PARALLEL_FROM {
                true => std::thread::available_parallelism().map_or(1, usize::from),
                false => 1,
            };
            if threads == 1 {
                place.apply_all(run, &read, &mut grid.tiles, 0);
                continue;
            }
            let rows = grid.height.div_ceil(threads);
            std::thread::scope(|scope| {
                let parts = grid.tiles.chunks_mut(rows * grid.width);
                for (part, tiles) in parts.enumerate() {
                    let (place, read) = (&place, &read);
                    scope.spawn(move || place.apply_all(run, read, tiles, part * rows));
                }
            });
        }
        let mut cells = vec![];
        for y in changed[1]..changed[3] {
            for x in changed[0]..changed[2] {
                let new = grid.get((x - area[0]) as i64, (y - area[1]) as i64);
                if let (Some(new), Some(old)) = (new, layer.get(x, y)) {
                    let cell = Cell {
                        index: new.index,
                        flags: new.flags,
                        ..old
                    };
                    if cell != old {
                        cells.push((x as u16, y as u16, cell));
                    }
                }
            }
        }
        cells
    }
}

/// Runs the automapper on an area (x, y, width, height) of a layer. A seed of 0 chooses a new one
/// each time.
pub fn automap(
    session: &mut Session,
    layer: Id,
    config: &Config,
    reference: Option<usize>,
    seed: i32,
    area: [i32; 4],
) {
    let game = |map: &Map| Some(map.physics_layer(TilesKind::Game)?.id);
    let map = session.map();
    let Some(tiles) = map.layer(layer).and_then(Layer::tiles) else {
        return;
    };
    if tiles.kind != TilesKind::Tiles {
        return;
    }
    let game = game(map).and_then(|id| map.layer(id)?.tiles());
    let cells = config.run(tiles, game, reference, seed, area);
    for cells in cells.chunks(CELLS_PER_EDIT) {
        let cells = cells.to_vec();
        session.edit("Automap", Op::SetCells { layer, cells });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiles(width: u32, indices: &[u8]) -> Tiles {
        let height = indices.len() as u32 / width;
        Tiles::from_fn(TilesKind::Tiles, width, height, |x, y| Cell {
            index: indices[(y * width + x) as usize],
            ..Default::default()
        })
    }

    fn run(rules: &str, layer: &Tiles, game: Option<&Tiles>, reference: Option<usize>) -> Tiles {
        let area = [0, 0, layer.width as i32, layer.height as i32];
        apply(
            &Rules::parse(rules).configs[0],
            layer,
            game,
            reference,
            area,
        )
    }

    fn apply(
        config: &Config,
        layer: &Tiles,
        game: Option<&Tiles>,
        reference: Option<usize>,
        area: [i32; 4],
    ) -> Tiles {
        let mut new = layer.clone();
        for (x, y, cell) in config.run(layer, game, reference, 1234, area) {
            new.set(x as i32, y as i32, cell).unwrap();
        }
        new
    }

    fn indices(tiles: &Tiles) -> Vec<u8> {
        tiles.iter().map(|c| c.index).collect()
    }

    #[test]
    fn neighbours_choose_the_tile() {
        let rules = "[Edges]\r\nIndex 1\r\n\r\n#left\r\nIndex 2 XFLIP ROTATE\r\nPos -1 0 EMPTY\r\n\
                     Index 3\r\nPos -1 0 INDEX -1\r\n";
        let new = run(rules, &tiles(4, &[7, 7, 0, 7]), None, None);
        assert_eq!(indices(&new), [3, 1, 0, 2]);
        assert_eq!(new.get(3, 0).unwrap().flags, XFLIP | ROTATE);
        assert_eq!(Rules::parse(rules).configs[0].name, "Edges");
    }

    #[test]
    fn runs_without_a_copy_see_their_own_changes() {
        let rules = |copy| format!("[A]\n{copy}\nIndex 2\nPos -1 0 INDEX 2\n");
        let layer = tiles(4, &[2, 1, 1, 1]);
        assert_eq!(indices(&run(&rules(""), &layer, None, None)), [2, 2, 1, 1]);
        let new = run(&rules("NoLayerCopy"), &layer, None, None);
        assert_eq!(indices(&new), [2; 4]);
    }

    #[test]
    fn the_game_layer_can_be_the_reference() {
        let game = tiles(2, &[1, 9]);
        let layer = tiles(3, &[0, 5, 5]);
        let rules = "[A]\nIndex 8\n";
        let new = run(rules, &layer, Some(&game), Some(0));
        assert_eq!(indices(&new), [8, 8, 0]);
        let new = run(rules, &layer, Some(&game), Some(4));
        assert_eq!(indices(&new), [0, 8, 0]);
        assert_eq!(REFERENCES[4], ("Freeze", Some(9)));
    }

    #[test]
    fn nonsense_does_no_harm() {
        for rules in [
            "",
            "[",
            "Index 1\nPos 0 0 FULL",
            "[A]\nPos 1\nIndex\nPos\nPos a b FULL\nPos 0 0 INDEX\nPos 0 0 INDEX 1 OR\nRandom\nModulo",
            "[A]\nIndex 1\nPos -2147483648 2147483647 FULL\nPos 2147483647 -2147483648 EMPTY\n\
             Modulo -1 -1 2147483647 2147483647\nRandom 0\nRandom x",
            "[ä]\nIndex 1é\nRandom 5é\n[é",
        ] {
            for config in Rules::parse(rules).configs {
                for reference in [None, Some(0), Some(99)] {
                    let layer = tiles(2, &[1, 0, 1, 1]);
                    apply(&config, &layer, None, reference, [0, 0, 2, 2]);
                    apply(&config, &layer, Some(&layer), reference, [-5, 7, 1, 1]);
                }
            }
        }
    }

    /// The expected value comes from this code after its results were compared with those of
    /// DDNet's `auto_map.cpp`, which were the same for all of these rules.
    #[test]
    fn results_are_the_same_as_in_ddnet() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/automap");
        let mut files: Vec<_> = std::fs::read_dir(folder)
            .unwrap()
            .map(|f| f.unwrap().path())
            .collect();
        files.sort();
        let mut state = 1u32;
        let mut random = |n| {
            state = hash(state);
            state % n
        };
        let mut sum = 0u32;
        for file in files {
            let rules = Rules::parse(&std::fs::read_to_string(file).unwrap());
            for config in &rules.configs {
                for (width, height) in [(300, 200), (30, 20)] {
                    let mut layers = [0, 1].map(|_| {
                        let mut last = 0;
                        let cells = (0..width * height).map(|_| {
                            if random(3) == 0 {
                                last = [0, 0, 1, 1, 2, 3, 9, 16][random(8) as usize];
                            }
                            last
                        });
                        tiles(width, &cells.collect::<Vec<u8>>())
                    });
                    let cell = Cell {
                        flags: ROTATE,
                        ..layers[0].get(5, 0).unwrap()
                    };
                    layers[0].set(5, 0, cell);
                    let [layer, game] = &layers;
                    let whole = [0, 0, width as i32, height as i32];
                    for (reference, area) in [
                        (None, whole),
                        (Some(1), whole),
                        (None, [8, 5, 3, 2]),
                        (Some(4), [25, 18, 9, 9]),
                    ] {
                        let new = apply(config, layer, Some(game), reference, area);
                        for cell in new.iter() {
                            sum = hash(sum ^ (cell.index as u32 | (cell.flags as u32) << 8));
                        }
                    }
                }
            }
        }
        assert_eq!(sum, 2858899559);
    }
}
