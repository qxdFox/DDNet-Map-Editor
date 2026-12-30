//! Small maps for tests

use ddmap::*;

/// A map of 50 x 50 tiles where some have an index
pub fn map(tiles: impl IntoIterator<Item = (i32, i32, u8)>) -> Map {
    let mut map = Map::default_map();
    for layer in map.groups.iter_mut().flat_map(|g| &mut g.layers) {
        if let LayerContent::Tiles(game) = &mut layer.content {
            for (x, y, index) in tiles {
                let cell = Cell {
                    index,
                    ..Cell::default()
                };
                game.set(x, y, cell);
            }
            break;
        }
    }
    map
}
