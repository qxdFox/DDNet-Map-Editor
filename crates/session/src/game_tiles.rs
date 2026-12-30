//! Making game tiles out of the tiles of a normal layer.

use crate::brush::{Rules, add_physics_layer, place};
use crate::{Op, Session};
use ddmap::*;

/// What can be made of tiles, with the index in the game or teleporter layer
pub const CHOICES: [(&str, u8); 13] = [
    ("Air", 0),
    ("Hookable", 1),
    ("Death", 2),
    ("Unhookable", 3),
    ("Hookthrough", 5),
    ("Freeze", 9),
    ("Unfreeze", 11),
    ("Deep freeze", 12),
    ("Deep unfreeze", 13),
    ("Blue check-tele", 31),
    ("Red check-tele", 63),
    ("Live freeze", 144),
    ("Live unfreeze", 145),
];

/// Where the tiles of a layer are in the game layer. This only exists if its group moves together
/// with the game and is not between two tiles.
pub fn offset(map: &Map, layer: Id) -> Option<[i32; 2]> {
    let (g, l) = map.locate(layer)?;
    let group = &map.groups[g];
    let props = &group.props;
    let design = group.layers[l].tiles()?.kind == TilesKind::Tiles;
    let aligned = props.offset.iter().all(|o| o % 32 == 0) && props.parallax == [100, 100];
    (design && aligned).then(|| props.offset.map(|o| (o / 32).saturating_neg()))
}

/// Sets a game tile wherever the layer has a tile. The game layer grows if it is too small.
pub fn construct(session: &mut Session, layer: Id, index: u8) {
    let Some((tiles, offset)) = source(session, layer) else {
        return;
    };
    session.begin_group("Construct game tiles");
    if let Some(target) = target(session, index) {
        let old = session.map().layer(target).and_then(Layer::tiles);
        let size = old.map_or([0; 2], |t| [t.width, t.height]);
        let end = |old: u32, new: u32, by: i32| old.max(new.saturating_add_signed(by));
        let width = end(size[0], tiles.width, offset[0]);
        let height = end(size[1], tiles.height, offset[1]);
        if size != [width, height] {
            let op = Op::Resize {
                layer: target,
                width,
                height,
            };
            session.edit("Construct game tiles", op);
        }
        let area = [0, 0, tiles.width as i32, tiles.height as i32];
        set(session, target, &tiles, offset, index, area, false);
    }
    session.end_group();
}

/// Keeps the game tiles the same as an area of the layer that was changed.
pub fn follow(session: &mut Session, layer: Id, index: u8, area: [i32; 4]) {
    let Some((tiles, offset)) = source(session, layer) else {
        return;
    };
    if let Some(target) = target(session, index) {
        set(session, target, &tiles, offset, index, area, true);
    }
}

/// Removes the simple game tiles that players could not see in the design, as none of the other
/// layers that move together with the game has a tile there. Returns how many there were.
pub fn clean_up(session: &mut Session) -> usize {
    let map = session.map();
    let Some(game) = map.physics_layer(TilesKind::Game) else {
        return 0;
    };
    let others = map.layers().filter(|l| l.id != game.id);
    let others: Vec<_> = others
        .filter_map(|l| {
            let tiles = l.tiles()?;
            let offset = match tiles.kind.is_physics() {
                true => [0, 0],
                false => offset(map, l.id)?,
            };
            Some((tiles, offset))
        })
        .collect();
    let Some(tiles) = game.tiles() else {
        return 0;
    };
    let mut cells = vec![];
    for (x, y, _) in tiles.used().filter(|(.., c)| matches!(c.index, 1..=3)) {
        let is_visible = others.iter().any(|(tiles, offset)| {
            let x = (x as i32).saturating_sub(offset[0]);
            let y = (y as i32).saturating_sub(offset[1]);
            tiles.get(x, y).is_some_and(|c| c.index != 0)
        });
        if !is_visible {
            cells.push((x as u16, y as u16, Cell::default()));
        }
    }
    let (layer, count) = (game.id, cells.len());
    if count > 0 {
        session.edit("Clean up game tiles", Op::SetCells { layer, cells });
    }
    count
}

fn source(session: &Session, layer: Id) -> Option<(Tiles, [i32; 2])> {
    let map = session.map();
    // Only the reference to the tiles is copied.
    Some((map.layer(layer)?.tiles()?.clone(), offset(map, layer)?))
}

/// The layer for a kind of tile, which is added if it does not exist yet
fn target(session: &mut Session, index: u8) -> Option<Id> {
    let kind = match index {
        31 | 63 => TilesKind::Tele,
        _ => TilesKind::Game,
    };
    match session.map().physics_layer(kind) {
        Some(layer) => Some(layer.id),
        None => add_physics_layer(session, kind),
    }
}

fn set(
    session: &mut Session,
    target: Id,
    tiles: &Tiles,
    offset: [i32; 2],
    index: u8,
    [x, y, w, h]: [i32; 4],
    clear: bool,
) {
    let target_area = [
        x.saturating_add(offset[0]),
        y.saturating_add(offset[1]),
        w,
        h,
    ];
    place(session, target, target_area, Rules::default(), |x, y| {
        let [x, y] = [x.saturating_sub(offset[0]), y.saturating_sub(offset[1])];
        let tile = tiles.get(x, y)?;
        let index = if tile.index != 0 { index } else { 0 };
        (tile.index != 0 || clear).then(|| Cell {
            index,
            number: matches!(index, 31 | 63) as u8,
            ..Default::default()
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A map with a layer of the given size, whose first and last tiles are set
    fn session(size: [u32; 2], offset: [i32; 2]) -> (Session, Id, Id) {
        let mut session = Session::new(Map::default_map());
        let mut tiles = Tiles::new(TilesKind::Tiles, size[0], size[1]);
        for (x, y, index) in [(0, 0, 7), (size[0] - 1, size[1] - 1, 8)] {
            let cell = Cell {
                index,
                ..Default::default()
            };
            tiles.set(x as i32, y as i32, cell);
        }
        let (group, layer) = (session.new_id(), session.new_id());
        let layers = vec![Layer {
            id: layer,
            props: LayerProps::default(),
            content: LayerContent::Tiles(tiles),
        }];
        let props = GroupProps {
            offset,
            ..Default::default()
        };
        let group = Box::new(Group {
            id: group,
            props,
            layers,
        });
        let index = 0;
        assert!(session.edit("", Op::InsertGroup { index, group }));
        let game = session.map().physics_layer(TilesKind::Game).unwrap().id;
        (session, layer, game)
    }

    fn at(session: &Session, layer: Id, x: i32, y: i32) -> u8 {
        let tiles = session.map().layer(layer).unwrap().tiles().unwrap();
        tiles.get(x, y).unwrap().index
    }

    #[test]
    fn the_game_layer_grows_and_undo_restores_it() {
        let (mut s, layer, game) = session([80, 4], [-64, 0]);
        let before = s.map().clone();
        construct(&mut s, layer, 9);
        let tiles = s.map().layer(game).unwrap().tiles().unwrap();
        assert_eq!(tiles.width, 82);
        assert_eq!((at(&s, game, 2, 0), at(&s, game, 81, 3)), (9, 9));
        s.undo();
        assert_eq!(*s.map(), before);
    }

    #[test]
    fn hookthrough_needs_both_layers() {
        let (mut s, layer, game) = session([4, 4], [0, 0]);
        construct(&mut s, layer, 5);
        let front = s.map().physics_layer(TilesKind::Front).unwrap().id;
        assert_eq!((at(&s, game, 0, 0), at(&s, front, 0, 0)), (3, 5));
    }

    #[test]
    fn checkpoints_go_to_the_teleporter_layer() {
        let (mut s, layer, _) = session([4, 4], [0, 0]);
        construct(&mut s, layer, 31);
        let tele = s.map().physics_layer(TilesKind::Tele).unwrap().id;
        assert_eq!((at(&s, tele, 0, 0), at(&s, tele, 3, 3)), (31, 31));
    }

    #[test]
    fn following_also_clears() {
        let (mut s, layer, game) = session([4, 4], [0, 0]);
        construct(&mut s, layer, 1);
        let cells = vec![(0, 0, Cell::default())];
        s.edit("", Op::SetCells { layer, cells });
        follow(&mut s, layer, 1, [0, 0, 1, 1]);
        assert_eq!((at(&s, game, 0, 0), at(&s, game, 3, 3)), (0, 1));
    }

    #[test]
    fn cleaning_up_keeps_tiles_with_a_design() {
        let (mut s, layer, game) = session([4, 4], [-32, 0]);
        construct(&mut s, layer, 1);
        let tile = |index| Cell {
            index,
            ..Default::default()
        };
        // Freeze is also useful where it cannot be seen.
        let cells = vec![(0, 0, tile(1)), (2, 0, tile(3)), (3, 0, tile(9))];
        s.edit("", Op::SetCells { layer: game, cells });
        assert_eq!(clean_up(&mut s), 2);
        let row = [0, 1, 2, 3].map(|x| at(&s, game, x, 0));
        assert_eq!((row, at(&s, game, 4, 3)), ([0, 1, 0, 9], 1));
        assert_eq!(clean_up(&mut s), 0);
    }

    #[test]
    fn other_groups_are_refused() {
        let (mut s, layer, game) = session([4, 4], [16, 0]);
        assert_eq!(offset(s.map(), layer), None);
        assert_eq!(offset(s.map(), game), None);
        let before = s.map().clone();
        construct(&mut s, layer, 1);
        assert_eq!(*s.map(), before);
    }
}
