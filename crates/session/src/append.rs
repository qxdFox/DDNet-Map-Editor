//! Adding everything of another map.

use crate::{Op, Session};
use ddmap::*;
use std::collections::HashMap;

/// Adds the images, sounds, envelopes, groups and server settings of another map. Its physics
/// layers are left out, as a map has only one of each. Images and sounds that this map already has
/// are shared. Everything is undone in one step.
pub fn append(session: &mut Session, other: Map) -> Result<(), String> {
    session.begin_group("Append map");
    let result = add_all(session, other);
    match result {
        Ok(()) => session.end_group(),
        Err(_) => session.cancel_group(),
    }
    result
}

/// The ids that objects of the other map have in this one
type Ids = HashMap<Id, Id>;

fn add_all(session: &mut Session, other: Map) -> Result<(), String> {
    let mut ids = Ids::new();
    let add = |session: &mut Session, op| match session.edit("Append map", op) {
        true => Ok(()),
        false => Err("Its content does not fit into this map".to_owned()),
    };

    for mut image in other.images {
        let images = &session.map().images;
        let same = |i: &&Image| {
            let content = |i: &Image| (i.width, i.height, i.pixels.clone());
            i.name == image.name && (i.external && image.external || content(i) == content(&image))
        };
        if let Some(same) = images.iter().find(same) {
            ids.insert(image.id, same.id);
            continue;
        }
        if images.len() >= MAX_IMAGES {
            return Err(format!("A map can have at most {MAX_IMAGES} images"));
        }
        image.name = free_name(&image.name, |n| images.iter().any(|i| i.name == n));
        let index = images.len() as u32;
        renew(session, &mut ids, &mut image.id);
        let image = Box::new(image);
        add(session, Op::InsertImage { index, image })?;
    }
    for mut sound in other.sounds {
        let sounds = &session.map().sounds;
        let same = |s: &&Sound| s.name == sound.name && s.data == sound.data;
        if let Some(same) = sounds.iter().find(same) {
            ids.insert(sound.id, same.id);
            continue;
        }
        sound.name = free_name(&sound.name, |n| sounds.iter().any(|s| s.name == n));
        let index = sounds.len() as u32;
        renew(session, &mut ids, &mut sound.id);
        let sound = Box::new(sound);
        add(session, Op::InsertSound { index, sound })?;
    }
    for mut envelope in other.envelopes {
        let index = session.map().envelopes.len() as u32;
        renew(session, &mut ids, &mut envelope.id);
        let envelope = Box::new(envelope);
        add(session, Op::InsertEnvelope { index, envelope })?;
    }
    for mut group in other.groups {
        let had_layers = !group.layers.is_empty();
        let mut layers = std::mem::take(&mut group.layers);
        layers.retain(|l| l.tiles().is_none_or(|t| !t.kind.is_physics()));
        if had_layers && layers.is_empty() {
            continue;
        }
        group.id = session.new_id();
        let (id, index) = (group.id, session.map().groups.len() as u32);
        let group = Box::new(group);
        add(session, Op::InsertGroup { index, group })?;
        // One after the other, as each can be big.
        for (index, mut layer) in layers.into_iter().enumerate() {
            adopt(session, &ids, &mut layer);
            let (group, index) = (id, index as u32);
            let layer = Box::new(layer);
            let op = Op::InsertLayer {
                group,
                index,
                layer,
            };
            add(session, op)?;
        }
    }
    for mut setting in other.settings {
        let settings = &session.map().settings;
        if settings.iter().any(|s| s.command == setting.command) {
            continue;
        }
        let index = settings.len() as u32;
        setting.id = session.new_id();
        add(session, Op::InsertSetting { index, setting })?;
    }
    Ok(())
}

fn renew(session: &mut Session, ids: &mut Ids, id: &mut Id) {
    let new = session.new_id();
    ids.insert(*id, new);
    *id = new;
}

fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let numbered = (1..).map(|i| format!("{name} ({i})"));
    let mut names = std::iter::once(name.to_owned()).chain(numbered);
    names.find(|n| !taken(n)).unwrap_or_default()
}

/// Gives a layer new ids and lets it use the objects that were added.
fn adopt(session: &mut Session, ids: &Ids, layer: &mut Layer) {
    let adopt = |id: &mut Option<Id>| *id = id.and_then(|id| ids.get(&id).copied());
    layer.id = session.new_id();
    adopt(&mut layer.props.image);
    adopt(&mut layer.props.color_env);
    match &mut layer.content {
        LayerContent::Tiles(_) => {}
        LayerContent::Quads(quads) => {
            for quad in quads {
                quad.id = session.new_id();
                adopt(&mut quad.pos_env);
                adopt(&mut quad.color_env);
            }
        }
        LayerContent::Sounds { sound, sources } => {
            adopt(sound);
            for source in sources {
                source.id = session.new_id();
                adopt(&mut source.pos_env);
                adopt(&mut source.sound_env);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(id: Id, name: &str, color: u8) -> Image {
        Image {
            id,
            name: name.into(),
            width: 1,
            height: 1,
            external: false,
            pixels: Some(vec![color; 4].into()),
        }
    }

    /// A map with two images, an envelope that a quad uses, and a server setting
    fn map(color: u8) -> Map {
        let mut map = Map::default_map();
        map.images = vec![image(Id(900), "same", 1), image(Id(901), "other", color)];
        map.envelopes = vec![Envelope {
            id: Id(902),
            name: "move".into(),
            channels: 3,
            synchronized: false,
            points: vec![],
        }];
        let mut quad = Quad::new(Id(905), [[0; 2]; 5]);
        quad.pos_env = Some(Id(902));
        // Something that does not exist
        quad.color_env = Some(Id(77));
        let layer = Layer {
            id: Id(904),
            props: LayerProps {
                image: Some(Id(901)),
                ..Default::default()
            },
            content: LayerContent::Quads(vec![quad]),
        };
        map.groups.push(Group {
            id: Id(903),
            props: GroupProps::default(),
            layers: vec![layer],
        });
        map.settings = vec![Setting {
            id: Id(906),
            command: b"tune gravity 1".into(),
        }];
        map
    }

    #[test]
    fn everything_is_added_and_connected() {
        let mut session = Session::new(map(2));
        let before = session.map().clone();
        append(&mut session, map(3)).unwrap();
        let map = session.map();
        let names: Vec<_> = map.images.iter().map(|i| &i.name[..]).collect();
        assert_eq!(names, ["same", "other", "other (1)"]);
        assert_eq!(map.settings.len(), 1);
        assert_eq!(map.envelopes.len(), 2);
        let layer = &map.groups.last().unwrap().layers[0];
        assert_eq!(layer.props.image, Some(map.images[2].id));
        let LayerContent::Quads(quads) = &layer.content else {
            panic!("not a quads layer");
        };
        assert_eq!(quads[0].pos_env, Some(map.envelopes[1].id));
        assert_eq!(quads[0].color_env, None);
        let physics = map.layers().filter_map(Layer::tiles);
        assert_eq!(physics.filter(|t| t.kind == TilesKind::Game).count(), 1);
        // The result can be saved and read again.
        Map::parse(&map.write().unwrap()).unwrap();
        session.undo();
        assert_eq!(*session.map(), before);
    }

    #[test]
    fn nothing_changes_if_it_does_not_fit() {
        let mut full = Map::default_map();
        full.images = (0..MAX_IMAGES as u64)
            .map(|i| image(Id(1000 + i), &i.to_string(), 0))
            .collect();
        let mut session = Session::new(full);
        let before = session.map().clone();
        assert!(append(&mut session, map(1)).is_err());
        assert_eq!(*session.map(), before);
    }
}
