//! Writing text with the tiles of a font. These have the letters from tile 1 and the digits 1 to 9
//! and 0 from tile 54.

use crate::{Op, Session};
use ddmap::*;

const LETTERS: u8 = 1;
const DIGITS: u8 = 54;

/// The tile for a character. Spaces are empty, and characters that no font has are left out.
fn tile(c: char) -> Option<u8> {
    match c.to_ascii_uppercase() {
        ' ' | '\t' => Some(0),
        '0' => Some(DIGITS + 9),
        c @ '1'..='9' => Some(DIGITS + (c as u8 - b'1')),
        c @ 'A'..='Z' => Some(LETTERS + (c as u8 - b'A')),
        _ => None,
    }
}

pub struct Typing {
    pub layer: Id,
    /// Where the next tile goes. This can be right after the last column.
    pub at: [i32; 2],
    /// The column in which new lines start
    line_start: Option<i32>,
}

impl Typing {
    pub fn new(layer: Id, at: [i32; 2]) -> Self {
        Self {
            layer,
            at,
            line_start: None,
        }
    }

    fn size(&self, session: &Session) -> Option<[i32; 2]> {
        let tiles = session.map().layer(self.layer)?.tiles()?;
        Some([tiles.width as i32, tiles.height as i32])
    }

    fn is_empty(&self, session: &Session, x: i32) -> bool {
        let tiles = session.map().layer(self.layer).and_then(Layer::tiles);
        tiles.is_none_or(|t| t.get(x, self.at[1]).is_none_or(|c| c.index == 0))
    }

    fn set(&self, session: &mut Session, index: u8) {
        let cell = Cell {
            index,
            ..Default::default()
        };
        if let [Ok(x), Ok(y)] = self.at.map(u16::try_from) {
            let cells = vec![(x, y, cell)];
            let layer = self.layer;
            session.edit("Text", Op::SetCells { layer, cells });
        }
    }

    /// Keeps the position inside, as the layer can change at any time.
    fn clamp(&mut self, session: &Session) -> Option<[i32; 2]> {
        let [width, height] = self.size(session)?;
        self.at = [self.at[0].clamp(0, width), self.at[1].clamp(0, height - 1)];
        self.line_start = self.line_start.map(|x| x.clamp(0, width - 1));
        Some([width, height])
    }

    pub fn write(&mut self, session: &mut Session, text: &str) {
        for c in text.chars() {
            let Some([width, height]) = self.clamp(session) else {
                return;
            };
            if c == '\n' {
                self.at[1] = (self.at[1] + 1).min(height - 1);
                self.at[0] = self.line_start.unwrap_or(self.at[0]);
                continue;
            }
            let Some(index) = tile(c) else {
                continue;
            };
            if self.at[0] == width {
                if index == 0 || self.at[1] + 1 == height {
                    continue;
                }
                self.at = [self.line_start.unwrap_or(0), self.at[1] + 1];
            }
            if index != 0 {
                let start = self.line_start.unwrap_or(self.at[0]);
                self.line_start = Some(start.min(self.at[0]));
            }
            self.set(session, index);
            self.at[0] += 1;
        }
    }

    /// Removes the tile before the position, or the one at it.
    pub fn delete(&mut self, session: &mut Session, before: bool) {
        self.clamp(session);
        if before && self.at[0] == 0 {
            return;
        }
        self.at[0] -= before as i32;
        self.set(session, 0);
    }

    /// Goes one tile further or, sideways, to the end of the word.
    pub fn step(&mut self, session: &Session, [x, y]: [i32; 2], word: bool) {
        self.at = [self.at[0] + x, self.at[1] + y];
        let Some([width, _]) = self.clamp(session) else {
            return;
        };
        while word && x != 0 && (1..width).contains(&self.at[0]) {
            if self.is_empty(session, self.at[0]) {
                break;
            }
            self.at[0] += x;
        }
    }

    /// Goes to the first tile of the line, or after the last one.
    pub fn go_to_edge(&mut self, session: &Session, end: bool) {
        let Some([width, _]) = self.clamp(session) else {
            return;
        };
        let start = self.line_start.unwrap_or(0);
        let mut filled = (start..width).filter(|x| !self.is_empty(session, *x));
        let found = match end {
            true => filled.next_back().map(|x| x + 1),
            false => filled.next(),
        };
        self.at[0] = found.unwrap_or(start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(width: u32, height: u32) -> (Session, Id) {
        let mut session = Session::new(Map::default_map());
        let id = session.new_id();
        let layer = Box::new(Layer {
            id,
            props: LayerProps::default(),
            content: LayerContent::Tiles(Tiles::new(TilesKind::Tiles, width, height)),
        });
        let group = session.map().groups[0].id;
        let index = 0;
        let op = Op::InsertLayer {
            group,
            index,
            layer,
        };
        assert!(session.edit("", op));
        (session, id)
    }

    fn row(session: &Session, layer: Id, y: i32) -> Vec<u8> {
        let tiles = session.map().layer(layer).unwrap().tiles().unwrap();
        let cells = (0..tiles.width as i32).map(|x| tiles.get(x, y).unwrap());
        cells.map(|c| c.index).collect()
    }

    #[test]
    fn lines_start_below_each_other() {
        let (mut s, layer) = session(6, 3);
        let mut typing = Typing::new(layer, [2, 0]);
        typing.write(&mut s, "a Z\r\n10!");
        assert_eq!(row(&s, layer, 0), [0, 0, 1, 0, 26, 0]);
        assert_eq!(row(&s, layer, 1), [0, 0, 54, 63, 0, 0]);
        assert_eq!(typing.at, [4, 1]);
    }

    #[test]
    fn long_lines_continue_until_the_layer_ends() {
        let (mut s, layer) = session(4, 2);
        let mut typing = Typing::new(layer, [1, 0]);
        typing.write(&mut s, "abcdefghi");
        assert_eq!(row(&s, layer, 0), [0, 1, 2, 3]);
        assert_eq!(row(&s, layer, 1), [0, 4, 5, 6]);
        assert_eq!(typing.at, [4, 1]);
    }

    #[test]
    fn moving_and_deleting() {
        let (mut s, layer) = session(10, 2);
        let mut typing = Typing::new(layer, [1, 0]);
        typing.write(&mut s, "ab cd");
        typing.step(&s, [-1, 0], true);
        assert_eq!(typing.at, [3, 0]);
        typing.go_to_edge(&s, true);
        assert_eq!(typing.at, [6, 0]);
        typing.go_to_edge(&s, false);
        assert_eq!(typing.at, [1, 0]);
        typing.delete(&mut s, false);
        typing.delete(&mut s, true);
        typing.delete(&mut s, true);
        assert_eq!(typing.at, [0, 0]);
        assert_eq!(row(&s, layer, 0), [0, 0, 2, 0, 3, 4, 0, 0, 0, 0]);
        typing.step(&s, [-5, 9], false);
        assert_eq!(typing.at, [0, 1]);
    }
}
