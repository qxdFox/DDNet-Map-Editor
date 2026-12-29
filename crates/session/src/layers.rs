//! Edits that affect whole layers.

use crate::{Op, Session};
use ddmap::*;

/// Moves layers in front of another layer of a group or, without one, to its end. They keep the
/// given order. Everything is undone in one step.
pub fn move_layers(session: &mut Session, layers: &[Id], group: Id, before: Option<Id>) {
    if before.is_some_and(|b| layers.contains(&b)) {
        return;
    }
    // Moving one after the other would change something in between, even if all are in place.
    if let Some(target) = session.map().groups.iter().find(|g| g.id == group) {
        let old: Vec<Id> = target.layers.iter().map(|l| l.id).collect();
        let mut new = old.clone();
        new.retain(|id| !layers.contains(id));
        let at = before.and_then(|b| new.iter().position(|id| *id == b));
        let at = at.unwrap_or(new.len());
        new.splice(at..at, layers.iter().copied());
        if new == old {
            return;
        }
    }
    session.begin_group("Move layers");
    for layer in layers {
        let map = session.map();
        let Some((g, from)) = map.locate(*layer) else {
            continue;
        };
        let Some(target) = map.groups.iter().find(|g| g.id == group) else {
            break;
        };
        let same = map.groups[g].id == group;
        let position = |id| target.layers.iter().position(|l| l.id == id);
        let end = target.layers.len();
        let mut index = before.and_then(position).unwrap_or(end);
        // The layer itself is taken out first.
        if same && from < index {
            index -= 1;
        }
        if !(same && from == index) {
            let (layer, index) = (*layer, index as u32);
            let op = Op::MoveLayer {
                layer,
                group,
                index,
            };
            session.edit("Move layers", op);
        }
    }
    session.end_group();
}

/// Moves a group in front of another one, or to the end.
pub fn move_group(session: &mut Session, group: Id, before: Option<Id>) {
    let groups = &session.map().groups;
    let position = |id| groups.iter().position(|g| g.id == id);
    let Some(from) = position(group) else {
        return;
    };
    let mut index = before.and_then(position).unwrap_or(groups.len());
    if from < index {
        index -= 1;
    }
    if from != index {
        let index = index as u32;
        session.edit("Move group", Op::MoveGroup { group, index });
    }
}

/// Moves the content of a tile layer. What leaves the layer is lost, and the other side is empty.
pub fn shift(session: &mut Session, layer: Id, by: [i32; 2]) {
    let Some(tiles) = session.map().layer(layer).and_then(Layer::tiles) else {
        return;
    };
    let mut cells = vec![];
    for y in 0..tiles.height as i32 {
        for x in 0..tiles.width as i32 {
            let from = (x.saturating_sub(by[0]), y.saturating_sub(by[1]));
            let new = tiles.get(from.0, from.1).unwrap_or_default();
            if tiles.get(x, y) != Some(new) {
                cells.push((x as u16, y as u16, new));
            }
        }
    }
    if !cells.is_empty() {
        session.edit("Shift layer", Op::SetCells { layer, cells });
    }
}

/// Adds a copy behind the layer and returns its id.
pub fn duplicate(session: &mut Session, layer: Id) -> Option<Id> {
    let (g, index) = session.map().locate(layer)?;
    let group = session.map().groups[g].id;
    let mut copy = session.map().groups[g].layers[index].clone();
    copy.id = session.new_id();
    match &mut copy.content {
        LayerContent::Tiles(_) => {}
        LayerContent::Quads(quads) => quads.iter_mut().for_each(|q| q.id = session.new_id()),
        LayerContent::Sounds { sources, .. } => {
            sources.iter_mut().for_each(|s| s.id = session.new_id());
        }
    }
    let op = Op::InsertLayer {
        group,
        index: index as u32 + 1,
        layer: Box::new(copy.clone()),
    };
    session.edit("Duplicate layer", op).then_some(copy.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two groups in front of the one with the game layer, with three layers each
    fn session() -> (Session, [Id; 2], [[Id; 3]; 2]) {
        let mut session = Session::new(Map::default_map());
        let mut layers = [[Id(0); 3]; 2];
        let groups = [0, 1].map(|g| {
            let group = Group {
                id: session.new_id(),
                props: GroupProps::default(),
                layers: [0, 1, 2]
                    .map(|l| {
                        layers[g][l] = session.new_id();
                        Layer {
                            id: layers[g][l],
                            props: LayerProps::default(),
                            content: LayerContent::Tiles(Tiles::new(TilesKind::Tiles, 3, 2)),
                        }
                    })
                    .into(),
            };
            let (id, group) = (group.id, Box::new(group));
            let index = g as u32;
            assert!(session.edit("", Op::InsertGroup { index, group }));
            id
        });
        (session, groups, layers)
    }

    fn order(session: &Session, group: usize) -> Vec<Id> {
        let layers = &session.map().groups[group].layers;
        layers.iter().map(|l| l.id).collect()
    }

    #[test]
    fn layers_move_together_and_back_in_one_step() {
        let (mut s, groups, [[a, b, c], [d, e, f]]) = session();
        move_layers(&mut s, &[a, c], groups[1], Some(e));
        assert_eq!(order(&s, 0), [b]);
        assert_eq!(order(&s, 1), [d, a, c, e, f]);
        s.undo();
        assert_eq!(order(&s, 0), [a, b, c]);
        assert_eq!(order(&s, 1), [d, e, f]);
        move_layers(&mut s, &[a, c], groups[0], None);
        assert_eq!(order(&s, 0), [b, a, c]);
        s.undo();
        move_layers(&mut s, &[a, b], groups[0], Some(c));
        assert_eq!(order(&s, 0), [a, b, c]);
        assert_eq!(s.history().0.last(), Some(""), "nothing was moved");
        move_layers(&mut s, &[b, c], groups[0], Some(a));
        assert_eq!(order(&s, 0), [b, c, a]);
    }

    #[test]
    fn groups_move_in_front_of_others() {
        let (mut s, [a, b], _) = session();
        let game = s.map().groups[2].id;
        let order = |s: &Session| -> Vec<Id> { s.map().groups.iter().map(|g| g.id).collect() };
        move_group(&mut s, a, Some(game));
        assert_eq!(order(&s)[..3], [b, a, game]);
        move_group(&mut s, a, Some(b));
        assert_eq!(order(&s)[..3], [a, b, game]);
        move_group(&mut s, a, None);
        assert_eq!(order(&s).last(), Some(&a));
    }

    #[test]
    fn shifting_moves_tiles_and_leaves_nothing_behind() {
        let (mut s, _, [[a, ..], _]) = session();
        let cell = |index| Cell {
            index,
            ..Default::default()
        };
        let cells = vec![(0, 0, cell(1)), (2, 1, cell(2))];
        s.edit("", Op::SetCells { layer: a, cells });
        let content = |s: &Session| -> Vec<u8> {
            let tiles = s.map().layer(a).unwrap().tiles().unwrap();
            tiles.cells.iter().map(|c| c.index).collect()
        };
        shift(&mut s, a, [1, 0]);
        assert_eq!(content(&s), [0, 1, 0, 0, 0, 0]);
        s.undo();
        shift(&mut s, a, [-1, -1]);
        assert_eq!(content(&s), [0, 2, 0, 0, 0, 0]);
        shift(&mut s, a, [i32::MIN, 0]);
        assert_eq!(content(&s), [0; 6]);
    }

    #[test]
    fn copies_are_independent() {
        let (mut s, _, [[a, b, _], _]) = session();
        let copy = duplicate(&mut s, a).unwrap();
        assert_eq!(order(&s, 0)[..3], [a, copy, b]);
        // The game layer exists only once.
        let game = s.map().physics_layer(TilesKind::Game).unwrap().id;
        assert_eq!(duplicate(&mut s, game), None);
    }
}
