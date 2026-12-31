use ddmap::*;
use session::brush::{
    Brush, Numbers, Rules, add_physics_layer, brushes_for, grab_layers, paint, paint_inside,
};
use session::diff::diff;
use session::history::{History, Recorder};
use session::shapes::Region;
use session::{Op, Session};
use std::collections::VecDeque;
use std::sync::Arc;

const GAME: Id = Id(4);

/// Does not replace tiles.
const KEEP: Rules = Rules {
    destructive: false,
    any_tile: false,
    hookthrough: true,
};

fn tile(session: &Session, layer: Id, x: i32, y: i32) -> u8 {
    session
        .map()
        .layer(layer)
        .unwrap()
        .tiles()
        .unwrap()
        .get(x, y)
        .unwrap()
        .index
}

fn brush(index: u8) -> Brush {
    let (x, y) = (index as i32 % 16, index as i32 / 16);
    Brush::pick(TilesKind::Game, &Numbers::default(), x, y, 1, 1).unwrap()
}

/// Small xorshift generator, so failures are reproducible.
struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

const SKY: Id = Id(2);

fn quads(map: &Map) -> &[Quad] {
    match map.layer(SKY).map(|l| &l.content) {
        Some(LayerContent::Quads(quads)) => quads,
        _ => &[],
    }
}

fn moved(quad: &Quad, x: i32) -> Quad {
    let mut quad = *quad;
    quad.points.iter_mut().for_each(|p| p[0] = x);
    quad
}

fn random_quad_edit(session: &mut Session, random: &mut Random) {
    let current = quads(session.map()).to_vec();
    let some: Vec<Quad> = current
        .iter()
        .filter(|_| random.below(3) == 0)
        .copied()
        .collect();
    let index = random.below(8) as u32;
    let op = match random.below(6) {
        0 | 1 => {
            let base = Map::default_map();
            let mut new = |index| {
                let id = session.new_id();
                (
                    index,
                    Quad {
                        id,
                        ..quads(&base)[0]
                    },
                )
            };
            let quads = vec![new(index), new(index + 1), new(index + 4)];
            Op::InsertQuads { layer: SKY, quads }
        }
        2 => Op::RemoveQuads {
            layer: SKY,
            quads: some.iter().map(|q| q.id).collect(),
        },
        3 if !current.is_empty() => Op::MoveQuad {
            layer: SKY,
            quad: current[random.below(current.len() as u64) as usize].id,
            index,
        },
        _ => {
            let x = random.below(1000) as i32;
            let quads = some.iter().map(|q| moved(q, x)).collect();
            Op::SetQuads { layer: SKY, quads }
        }
    };
    session.edit("", op);
}

fn envelope(id: Id, channels: i32, random: &mut Random) -> Envelope {
    let point = |time| EnvPoint {
        time,
        values: [random.below(1025) as i32; 4],
        ..Default::default()
    };
    Envelope {
        id,
        name: String::new(),
        channels,
        synchronized: true,
        points: (0..3).map(point).collect(),
    }
}

fn random_envelope_edit(session: &mut Session, random: &mut Random) {
    let envelopes = &session.map().envelopes;
    let index = random.below(5) as u32;
    let some = envelopes.get(index as usize).map(|e| (e.id, e.channels));
    let op = match (random.below(6), some) {
        (0 | 1, _) | (_, None) => {
            let envelope = Box::new(envelope(session.new_id(), 3, random));
            Op::InsertEnvelope { index, envelope }
        }
        (2, Some((id, _))) => Op::RemoveEnvelope(id),
        (3, Some((envelope, _))) => Op::MoveEnvelope {
            envelope,
            index: random.below(5) as u32,
        },
        (_, Some((id, channels))) => Op::SetEnvelope(Box::new(envelope(id, channels, random))),
    };
    session.edit("envelope", op);
}

fn random_image_edit(session: &mut Session, random: &mut Random) {
    let index = random.below(4) as u32;
    let some = session.map().images.get(index as usize).map(|i| i.id);
    let name = random.below(9).to_string();
    let size = 1 + random.below(3) as u32;
    let image = |id, name| {
        Box::new(Image {
            id,
            name,
            width: size,
            height: 1,
            external: false,
            pixels: Some(vec![size as u8; size as usize * 4].into()),
        })
    };
    let op = match (random.below(5), some) {
        (0 | 1, _) | (_, None) => {
            let image = image(session.new_id(), name);
            Op::InsertImage { index, image }
        }
        (2, Some(id)) => Op::RemoveImage(id),
        (3, Some(id)) => Op::SetImage(image(id, name)),
        (_, Some(image)) => Op::SetImageProps {
            image,
            name,
            external: random.below(2) == 0,
        },
    };
    session.edit("image", op);
}

fn random_sound_edit(session: &mut Session, random: &mut Random) {
    let index = random.below(4) as u32;
    let some = session.map().sounds.get(index as usize).map(|s| s.id);
    let name = random.below(9).to_string();
    let data: Arc<Vec<u8>> = Arc::new(vec![random.below(9) as u8]);
    let sound = |id, name| {
        let (external, data) = (false, data.clone());
        Box::new(Sound {
            id,
            name,
            external,
            data,
        })
    };
    let mut layers = session.map().layers();
    let on_layer = layers.find_map(|l| match &l.content {
        LayerContent::Sounds { sources, .. } => {
            Some((l.id, sources.get(index as usize).map(|s| s.id)))
        }
        _ => None,
    });
    drop(layers);
    let source = |id| SoundSource {
        id,
        position: [index as i32, 1],
        looped: 1,
        pan: 1,
        delay: 0,
        falloff: 80,
        pos_env: None,
        pos_env_offset: 0,
        sound_env: None,
        sound_env_offset: 0,
        shape: [1, 1500, 0],
    };
    let op = match (random.below(10), some, on_layer) {
        (0, _, _) => {
            let id = session.new_id();
            let sound = sound(id, name);
            Op::InsertSound { index, sound }
        }
        (1, Some(id), _) => Op::RemoveSound(id),
        (2, Some(id), _) => Op::SetSound(sound(id, name)),
        (3, Some(sound), _) => Op::RenameSound { sound, name },
        (4, sound, Some((layer, _))) => Op::SetLayerSound { layer, sound },
        (5, _, Some((layer, Some(id)))) => {
            let source = source(id);
            Op::SetSource { layer, source }
        }
        (6, _, Some((layer, Some(id)))) => {
            let sources = vec![id];
            Op::RemoveSources { layer, sources }
        }
        (_, _, Some((layer, _))) => {
            let sources = vec![(index, source(session.new_id()))];
            Op::InsertSources { layer, sources }
        }
        _ => {
            let layer = Box::new(Layer {
                id: session.new_id(),
                props: LayerProps::default(),
                content: LayerContent::Sounds {
                    sound: some,
                    sources: vec![],
                },
            });
            let group = session.map().groups[0].id;
            Op::InsertLayer {
                group,
                index,
                layer,
            }
        }
    };
    session.edit("sound", op);
}

fn random_setting_edit(session: &mut Session, random: &mut Random) {
    let index = random.below(5) as u32;
    let some = session.map().settings.get(index as usize).map(|s| s.id);
    let command = random.below(9).to_string().into_bytes();
    let op = match (random.below(6), some) {
        (0, _) => Op::SetInfo(Box::new(Info {
            author: command,
            ..Default::default()
        })),
        (1 | 2, _) | (_, None) => {
            let id = session.new_id();
            let setting = Setting { id, command };
            Op::InsertSetting { index, setting }
        }
        (3, Some(id)) => Op::RemoveSetting(id),
        (4, Some(setting)) => Op::MoveSetting {
            setting,
            index: random.below(5) as u32,
        },
        (_, Some(id)) => Op::SetSetting(Setting { id, command }),
    };
    session.edit("setting", op);
}

fn random_edit(session: &mut Session, random: &mut Random, with_undo: bool) {
    let layers: Vec<Id> = session.map().layers().map(|l| l.id).collect();
    let groups: Vec<Id> = session.map().groups.iter().map(|g| g.id).collect();
    let layer = layers[random.below(layers.len() as u64) as usize];
    let group = groups[random.below(groups.len() as u64) as usize];
    let index = random.below(4) as u32;
    match random.below(33) {
        26 | 27 => random_setting_edit(session, random),
        28 | 29 => random_image_edit(session, random),
        30..=32 => random_sound_edit(session, random),
        0 => {
            let kind =
                [TilesKind::Front, TilesKind::Tele, TilesKind::Switch][random.below(3) as usize];
            add_physics_layer(session, kind);
        }
        1 => {
            let id = session.new_id();
            let content = LayerContent::Tiles(Tiles::new(TilesKind::Tiles, 9, 9));
            let layer = Box::new(Layer {
                id,
                props: LayerProps::default(),
                content,
            });
            session.edit(
                "",
                Op::InsertLayer {
                    group,
                    index,
                    layer,
                },
            );
        }
        2 => drop(session.edit("", Op::RemoveLayer(layer))),
        3 => drop(session.edit(
            "",
            Op::MoveLayer {
                layer,
                group,
                index,
            },
        )),
        4 => {
            let group = Box::new(Group {
                id: session.new_id(),
                props: Default::default(),
                layers: vec![],
            });
            session.edit("", Op::InsertGroup { index, group });
        }
        5 => drop(session.edit("", Op::RemoveGroup(group))),
        6 => drop(session.edit("", Op::MoveGroup { group, index })),
        7 => {
            let (width, height) = (5 + random.below(9) as u32, 5 + random.below(9) as u32);
            session.edit(
                "",
                Op::Resize {
                    layer,
                    width,
                    height,
                },
            );
        }
        8 => {
            let mut props = session.map().layer(layer).unwrap().props.clone();
            props.name = format!("{}", random.below(100));
            session.edit("", Op::SetLayerProps { layer, props });
        }
        16..=21 => random_quad_edit(session, random),
        22..=25 => random_envelope_edit(session, random),
        9 | 10 if with_undo => drop(session.undo()),
        11 if with_undo => drop(session.redo()),
        _ => {
            let area = [random.below(8) as i32, random.below(8) as i32, 3, 3];
            let index = random.below(6) as u8;
            paint(session, GAME, Some(&brush(index)), area, Rules::default());
        }
    }
}

#[test]
fn undo_and_redo_restore_the_exact_map() {
    let mut random = Random(77);
    let mut session = Session::new(Map::default_map());
    let mut states = vec![session.map().clone()];
    while states.len() < 300 {
        let before = session.history().0.count();
        session.begin_group("step");
        random_edit(&mut session, &mut random, false);
        session.end_group();
        if session.history().0.count() > before {
            states.push(session.map().clone());
        }
    }
    for state in states.iter().rev().skip(1) {
        assert!(session.undo());
        assert!(session.map() == state);
    }
    assert!(!session.undo());
    for state in states.iter().skip(1) {
        assert!(session.redo());
        assert!(session.map() == state);
    }
}

#[test]
fn concurrent_editing_converges() {
    for seed in 1..60 {
        let mut random = Random(seed * 7919);
        let mut server = Map::default_map();
        let mut clients: Vec<Session> = (0..3).map(|_| Session::new(server.clone())).collect();
        // Messages in flight, per client
        let mut up: Vec<VecDeque<(u64, Op)>> = vec![VecDeque::new(); 3];
        let mut down: Vec<VecDeque<(usize, u64, Op)>> = vec![VecDeque::new(); 3];
        for (i, client) in clients.iter_mut().enumerate() {
            client.go_online();
            client.set_client(i as u32 + 1);
        }
        for step in 0..600 {
            let i = random.below(3) as usize;
            let editing = step < 400;
            match random.below(if editing { 3 } else { 2 }) {
                0 => {
                    if let Some((seq, op)) = up[i].pop_front() {
                        op.apply(&mut server);
                        down.iter_mut()
                            .for_each(|d| d.push_back((i, seq, op.clone())));
                    }
                }
                1 => {
                    if let Some((from, seq, op)) = down[i].pop_front() {
                        if from == i {
                            clients[i].acknowledge(seq)
                        } else {
                            clients[i].receive(&op)
                        }
                    }
                }
                _ => {
                    random_edit(&mut clients[i], &mut random, true);
                    up[i].extend(clients[i].take_outbox());
                }
            }
        }
        for i in 0..3 {
            while let Some((seq, op)) = up[i].pop_front() {
                op.apply(&mut server);
                down.iter_mut()
                    .for_each(|d| d.push_back((i, seq, op.clone())));
            }
        }
        for (i, client) in clients.iter_mut().enumerate() {
            for (from, seq, op) in down[i].drain(..) {
                if from == i {
                    client.acknowledge(seq)
                } else {
                    client.receive(&op)
                }
            }
            assert!(
                client.map() == &server,
                "client {i} differs with seed {seed}"
            );
        }
        // Whatever has happened, the result has to be a map that can be saved and loaded.
        Map::parse(&server.write().unwrap()).unwrap();
    }
}

#[test]
fn undo_keeps_what_others_painted_over_it() {
    let mut session = Session::new(Map::default_map());
    session.go_online();
    paint(
        &mut session,
        GAME,
        Some(&brush(1)),
        [0, 0, 3, 1],
        Rules::default(),
    );
    let (seq, _) = session.take_outbox().pop().unwrap();
    session.acknowledge(seq);
    let theirs = Cell {
        index: 2,
        ..Default::default()
    };
    session.receive(&Op::SetCells {
        layer: GAME,
        cells: vec![(1, 0, theirs)],
    });
    session.undo();
    assert_eq!([0, 1, 2].map(|x| tile(&session, GAME, x, 0)), [0, 2, 0]);
}

#[test]
fn special_hookthrough_is_selected_and_painted_as_one() {
    let mut s = Session::new(Map::default_map());
    let id = |s: &Session, kind| s.map().physics_layer(kind).unwrap().id;
    let game = id(&s, TilesKind::Game);
    let front = add_physics_layer(&mut s, TilesKind::Front).unwrap();
    let both = |s: &Session, x| {
        [game, front].map(|l| {
            s.map()
                .layer(l)
                .unwrap()
                .tiles()
                .unwrap()
                .get(x, 0)
                .unwrap()
                .index
        })
    };
    let picked = Brush::pick(TilesKind::Front, &Numbers::default(), 5, 0, 1, 1).unwrap();
    // Painting it in the front layer also places what is below.
    paint(&mut s, front, Some(&picked), [2, 0, 1, 1], Rules::default());
    assert_eq!(both(&s, 2), [3, 5]);
    // Selecting it in either layer gets all of it.
    let from_game = grab_layers(s.map(), &[(GAME, [0; 2])], [1, 0, 3, 1], None, true).remove(0);
    assert_eq!(from_game.tiles.get(1, 0).unwrap().index, 5);
    assert_eq!(from_game.tiles.get(0, 0).unwrap().index, 0);
    paint(
        &mut s,
        game,
        Some(&from_game),
        [10, 0, 3, 1],
        Rules::default(),
    );
    assert_eq!(both(&s, 11), [3, 5]);
    let tiles = s.map().layer(front).unwrap().tiles().unwrap();
    let from_front = Brush::grab(tiles, 1, 0, 3, 1).unwrap();
    paint(
        &mut s,
        front,
        Some(&from_front),
        [20, 0, 3, 1],
        Rules::default(),
    );
    assert_eq!(both(&s, 21), [3, 5]);
    // So does clearing it.
    paint(&mut s, front, None, [21, 0, 1, 1], Rules::default());
    paint(&mut s, game, None, [11, 0, 1, 1], Rules::default());
    assert_eq!((both(&s, 21), both(&s, 11)), ([0, 0], [0, 0]));
}

#[test]
fn special_hookthrough_uses_the_front_layer() {
    let mut session = Session::new(Map::default_map());
    session.begin_group("Brush");
    paint(
        &mut session,
        GAME,
        Some(&brush(5)),
        [2, 2, 1, 1],
        Rules::default(),
    );
    session.end_group();
    let front = session.map().physics_layer(TilesKind::Front).unwrap().id;
    assert_eq!(
        (tile(&session, GAME, 2, 2), tile(&session, front, 2, 2)),
        (3, 5)
    );
    paint(
        &mut session,
        GAME,
        Some(&brush(1)),
        [2, 2, 1, 1],
        Rules::default(),
    );
    assert_eq!(
        (tile(&session, GAME, 2, 2), tile(&session, front, 2, 2)),
        (1, 0)
    );
}

#[test]
fn painting_respects_existing_and_invalid_tiles() {
    let mut session = Session::new(Map::default_map());
    paint(
        &mut session,
        GAME,
        Some(&brush(1)),
        [-1, 0, 2, 1],
        Rules::default(),
    );
    paint(&mut session, GAME, Some(&brush(9)), [0, 0, 2, 1], KEEP);
    assert_eq!([0, 1].map(|x| tile(&session, GAME, x, 0)), [1, 9]);
    paint(
        &mut session,
        GAME,
        Some(&brush(200)),
        [5, 0, 1, 1],
        Rules::default(),
    );
    paint(
        &mut session,
        GAME,
        Some(&brush(7)),
        [6, 0, 1, 1],
        Rules::default(),
    );
    assert_eq!([5, 6].map(|x| tile(&session, GAME, x, 0)), [200, 0]);
}

#[test]
fn brush_transformations_are_consistent() {
    let tiles = Tiles::from_fn(TilesKind::Tiles, 3, 2, |x, y| {
        let i = (y * 3 + x) as usize;
        Cell {
            index: i as u8 + 1,
            flags: [0, 1, 2, 8, 9, 10][i],
            ..Default::default()
        }
    });
    let original = Brush::from(tiles);
    let mut b = original.clone();
    b.rotate_cw();
    assert_eq!((b.tiles.width, b.tiles.height), (2, 3));
    assert_eq!(
        b.tiles.iter().map(|c| c.index).collect::<Vec<_>>(),
        [4, 1, 5, 2, 6, 3]
    );
    b.rotate_ccw();
    assert_eq!(b, original);
    // Two mirrorings are half a turn.
    let mut turned = original.clone();
    turned.rotate_cw();
    turned.rotate_cw();
    b.flip_x();
    b.flip_y();
    assert_eq!(b, turned);
}

/// Drags quads like the mouse does, with hundreds of edits per second.
#[test]
fn dragging_quads_is_one_step_and_sent_rarely() {
    let mut server = Map::default_map();
    let mut a = Session::new(server.clone());
    let mut b = Session::new(server.clone());
    a.go_online();
    b.go_online();
    let original = quads(&server)[0];
    let mut sent = 0;
    a.begin_group("Move quads");
    for x in 0..500 {
        let quad = moved(&quads(a.map())[0], x);
        assert!(a.edit(
            "",
            Op::SetQuads {
                layer: SKY,
                quads: vec![quad]
            }
        ));
        if x == 250 {
            // Someone else changes another part of the map in the middle of it.
            let cells = vec![(
                1,
                1,
                Cell {
                    index: 1,
                    ..Default::default()
                },
            )];
            assert!(b.edit("", Op::SetCells { layer: GAME, cells }));
            for (seq, op) in b.take_outbox() {
                op.apply(&mut server);
                b.acknowledge(seq);
                a.receive(&op);
            }
        }
        for (seq, op) in a.take_outbox() {
            sent += 1;
            op.apply(&mut server);
            a.acknowledge(seq);
            b.receive(&op);
        }
    }
    a.end_group();
    for (seq, op) in a.take_outbox() {
        op.apply(&mut server);
        a.acknowledge(seq);
        b.receive(&op);
    }
    assert!(sent < 100, "sent {sent} times");
    assert!(*a.map() == server && *b.map() == server);
    assert_eq!(quads(&server)[0].points[0][0], 499);
    assert_eq!(a.history().0.count(), 1);
    assert!(a.undo());
    assert_eq!(quads(a.map())[0], original);
    assert_eq!(tile(&a, GAME, 1, 1), 1);
    assert!(a.redo());
    assert_eq!(quads(a.map())[0].points[0][0], 499);
}

/// Adds a second quads layer next to the sky.
fn with_two_quads_layers() -> (Map, [Id; 2]) {
    let mut map = Map::default_map();
    let (group, index) = map.locate(SKY).unwrap();
    let mut layer = map.groups[group].layers[index].clone();
    layer.id = Id(5000);
    let quad = Quad {
        id: Id(5001),
        ..quads(&map)[0]
    };
    layer.content = LayerContent::Quads(vec![quad]);
    map.groups[group].layers.push(layer);
    (map, [SKY, Id(5000)])
}

fn first_quad(map: &Map, layer: Id) -> Quad {
    match &map.layer(layer).unwrap().content {
        LayerContent::Quads(quads) => quads[0],
        _ => panic!(),
    }
}

#[test]
fn dragging_quads_of_several_layers_is_one_step_and_sent_rarely() {
    let (mut server, layers) = with_two_quads_layers();
    let original = server.clone();
    let mut a = Session::new(server.clone());
    let mut b = Session::new(server.clone());
    a.go_online();
    let mut sent = 0;
    a.begin_group("Move quads");
    for x in 0..500 {
        let ops = layers.map(|layer| Op::SetQuads {
            layer,
            quads: vec![moved(&first_quad(a.map(), layer), x)],
        });
        a.edit_all("", ops.into());
        if x == 250 {
            // Someone else changes one of the quads in the middle of it.
            let quad = moved(&first_quad(&server, SKY), -7);
            let op = Op::SetQuads {
                layer: SKY,
                quads: vec![quad],
            };
            op.apply(&mut server);
            a.receive(&op);
            b.receive(&op);
        }
        for (seq, op) in a.take_outbox() {
            sent += 1;
            op.apply(&mut server);
            a.acknowledge(seq);
            b.receive(&op);
        }
    }
    a.end_group();
    for (seq, op) in a.take_outbox() {
        op.apply(&mut server);
        a.acknowledge(seq);
        b.receive(&op);
    }
    assert!(sent < 200, "sent {sent} times");
    assert!(*a.map() == server && *b.map() == server);
    for layer in layers {
        assert_eq!(first_quad(&server, layer).points[0][0], 499);
    }
    assert_eq!(a.history().0.count(), 1);
    assert!(a.undo());
    let layer = layers[1];
    assert_eq!(first_quad(a.map(), layer), first_quad(&original, layer));
    assert!(a.redo());
    assert_eq!(first_quad(a.map(), layer).points[0][0], 499);
}

#[test]
fn edits_of_several_layers_are_undone_together() {
    let (map, layers) = with_two_quads_layers();
    let mut session = Session::new(map.clone());
    let place = |session: &mut Session| {
        let ops = layers.map(|layer| {
            let id = session.new_id();
            let quad = Quad {
                id,
                ..first_quad(session.map(), layer)
            };
            let quads = vec![(0, quad)];
            Op::InsertQuads { layer, quads }
        });
        session.edit_all("Place quads", ops.into());
    };
    place(&mut session);
    let once = session.map().clone();
    place(&mut session);
    // Changing the same value again soon after belongs to the first change.
    for x in [5, 6] {
        let ops = layers.map(|layer| Op::SetQuads {
            layer,
            quads: vec![moved(&first_quad(session.map(), layer), x)],
        });
        session.edit_all("Edit quads", ops.into());
    }
    assert_eq!(session.history().0.count(), 3);
    assert!(session.undo() && session.undo());
    assert!(*session.map() == once);
    assert!(session.undo());
    assert!(*session.map() == map);
    session.edit_all("Nothing", vec![]);
    assert_eq!(session.history().0.count(), 0);
}

#[test]
fn a_canceled_drag_leaves_nothing_behind() {
    let mut session = Session::new(Map::default_map());
    let before = session.map().clone();
    session.begin_group("Rotate quads");
    for x in 0..5 {
        let quads = vec![moved(&quads(session.map())[0], x)];
        assert!(session.edit("", Op::SetQuads { layer: SKY, quads }));
    }
    session.cancel_group();
    assert!(*session.map() == before);
    assert!(!session.undo() && !session.redo());
}

#[test]
fn undoing_keeps_quads_that_others_have_changed() {
    let mut session = Session::new(Map::default_map());
    let first = quads(session.map())[0];
    let second = Quad {
        id: session.new_id(),
        ..first
    };
    let inserted = Op::InsertQuads {
        layer: SKY,
        quads: vec![(1, second)],
    };
    assert!(session.edit("Add quad", inserted));
    let quads_moved = vec![moved(&first, 7), moved(&second, 7)];
    assert!(session.edit(
        "Move",
        Op::SetQuads {
            layer: SKY,
            quads: quads_moved
        }
    ));
    let theirs = moved(&second, 9);
    session.receive(&Op::SetQuads {
        layer: SKY,
        quads: vec![theirs],
    });
    assert!(session.undo());
    assert_eq!(quads(session.map()), [first, theirs]);
}

#[test]
fn broken_quads_are_rejected() {
    let mut map = Map::default_map();
    let quad = quads(&map)[0];
    for op in [
        Op::InsertQuads {
            layer: SKY,
            quads: vec![(0, quad)],
        },
        Op::InsertQuads {
            layer: GAME,
            quads: vec![(0, Quad { id: Id(99), ..quad })],
        },
        Op::InsertQuads {
            layer: SKY,
            quads: vec![(0, Quad { id: Id(99), ..quad }); 2],
        },
        Op::RemoveQuads {
            layer: SKY,
            quads: vec![Id(99)],
        },
        Op::MoveQuad {
            layer: SKY,
            quad: Id(99),
            index: 0,
        },
    ] {
        assert!(op.apply(&mut map).is_none());
        assert!(map == Map::default_map());
    }
    let far = Op::InsertQuads {
        layer: SKY,
        quads: vec![(u32::MAX, Quad { id: Id(99), ..quad })],
    };
    assert!(far.apply(&mut map).is_some());
    assert_eq!(quads(&map).len(), 2);
}

#[test]
fn undo_restores_a_removed_envelope_and_its_users() {
    let mut session = Session::new(Map::default_map());
    let id = session.new_id();
    let envelope = Box::new(envelope(id, 4, &mut Random(5)));
    let op = Op::InsertEnvelope { index: 0, envelope };
    assert!(session.edit("", op));
    let mut quad = quads(session.map())[0];
    quad.color_env = Some(id);
    let quads = vec![quad];
    assert!(session.edit("", Op::SetQuads { layer: SKY, quads }));
    let before = session.map().clone();
    assert!(session.edit("", Op::RemoveEnvelope(id)));
    // Files have no way to refer to something that is gone.
    let saved = session.map().write().unwrap();
    let (loaded, _) = Map::parse(&saved).unwrap();
    assert_eq!(quads_of(&loaded)[0].color_env, None);
    session.undo();
    assert_eq!(*session.map(), before);
    let saved = session.map().write().unwrap();
    let (loaded, _) = Map::parse(&saved).unwrap();
    assert_eq!(quads_of(&loaded)[0].color_env, Some(loaded.envelopes[0].id));
}

fn quads_of(map: &Map) -> &[Quad] {
    match &map.groups[0].layers[0].content {
        LayerContent::Quads(quads) => quads,
        _ => &[],
    }
}

#[test]
fn broken_envelopes_are_rejected() {
    let mut session = Session::new(Map::default_map());
    let id = session.new_id();
    let good = envelope(id, 3, &mut Random(5));
    let insert = |envelope: &Envelope| Op::InsertEnvelope {
        index: 9,
        envelope: Box::new(envelope.clone()),
    };
    let mut unsorted = good.clone();
    unsorted.points[2].time = -1;
    let two = Envelope {
        channels: 2,
        ..good.clone()
    };
    let taken = Envelope {
        id: GAME,
        ..good.clone()
    };
    for broken in [&unsorted, &two, &taken] {
        assert!(!session.edit("", insert(broken)));
    }
    assert!(session.edit("", insert(&good)));
    let color = Envelope {
        channels: 4,
        ..good
    };
    for broken in [unsorted, color] {
        assert!(!session.edit("", Op::SetEnvelope(Box::new(broken))));
    }
}

#[test]
fn unused_tiles_need_permission() {
    let mut session = Session::new(Map::default_map());
    let unused = brush(200);
    assert!(unused.has_unused(TilesKind::Tele) && !unused.has_unused(TilesKind::Tiles));
    let any = Rules {
        any_tile: true,
        hookthrough: false,
        ..Rules::default()
    };
    let tile = |session: &Session| {
        let tiles = session.map().layer(GAME).unwrap().tiles().unwrap();
        tiles.get(0, 0).unwrap().index
    };
    paint(
        &mut session,
        GAME,
        Some(&brush(8)),
        [0, 0, 1, 1],
        Rules::default(),
    );
    assert_eq!(tile(&session), 0);
    paint(&mut session, GAME, Some(&brush(8)), [0, 0, 1, 1], any);
    assert_eq!(tile(&session), 8);
    // For other games, this is a tile like all others.
    paint(&mut session, GAME, Some(&brush(5)), [0, 0, 1, 1], any);
    assert_eq!(tile(&session), 5);
    assert!(session.map().physics_layer(TilesKind::Front).is_none());
}

/// Undoes the last edit of `a` after somebody else has done something, and checks that this is
/// still there. Then does the same with redoing.
fn undo_after(a: &mut Session, others: Op, kept: impl Fn(&Map) -> bool) {
    a.receive(&others);
    assert!(kept(a.map()), "the edit of the other did nothing");
    a.undo();
    assert!(kept(a.map()), "undo has removed it");
    a.redo();
    assert!(kept(a.map()), "redo has removed it");
}

fn painted(layer: Id, x: u16) -> Op {
    let index = 7;
    let cell = Cell {
        index,
        ..Default::default()
    };
    let cells = vec![(x, 1, cell)];
    Op::SetCells { layer, cells }
}

#[test]
fn undoing_a_resize_keeps_what_others_have_painted() {
    let mut a = Session::new(Map::default_map());
    let old = a.map().layer(GAME).unwrap().tiles().unwrap().width;
    let resize = |width| Op::Resize {
        layer: GAME,
        width,
        height: 50,
    };
    a.edit("", resize(old + 10));
    let is_painted = |map: &Map| {
        map.layer(GAME)
            .unwrap()
            .tiles()
            .unwrap()
            .get(3, 1)
            .unwrap()
            .index
            == 7
    };
    undo_after(&mut a, painted(GAME, 3), is_painted);
    assert_eq!(
        a.map().layer(GAME).unwrap().tiles().unwrap().width,
        old + 10
    );
    a.undo();
    assert_eq!(a.map().layer(GAME).unwrap().tiles().unwrap().width, old);

    // Somebody else has decided on another size since.
    a.redo();
    let width = |map: &Map| map.layer(GAME).unwrap().tiles().unwrap().width;
    undo_after(&mut a, resize(old + 20), |map| width(map) == old + 20);
}

#[test]
fn undoing_a_new_layer_keeps_what_others_have_painted() {
    let mut a = Session::new(Map::default_map());
    let group = a.map().groups[0].id;
    let mut layer = a.map().layer(GAME).unwrap().clone();
    layer.id = a.new_id();
    let LayerContent::Tiles(tiles) = &mut layer.content else {
        unreachable!()
    };
    tiles.kind = TilesKind::Tiles;
    let id = layer.id;
    let layer = Box::new(layer);
    a.edit(
        "",
        Op::InsertLayer {
            group,
            index: 0,
            layer,
        },
    );
    let is_painted = |map: &Map| {
        map.layer(id)
            .is_some_and(|l| l.tiles().unwrap().get(3, 1).unwrap().index == 7)
    };
    undo_after(&mut a, painted(id, 3), is_painted);
}

#[test]
fn undo_says_when_others_have_changed_everything() {
    let mut a = Session::new(Map::default_map());
    a.edit("", painted(GAME, 3));
    let cells = vec![(3, 1, Cell::default())];
    a.receive(&Op::SetCells { layer: GAME, cells });
    assert!(!a.take_overtaken());
    a.undo();
    assert!(a.take_overtaken() && !a.take_overtaken());
    assert!(!a.redo(), "there is nothing to redo");
}

#[test]
fn undoing_new_quads_only_removes_unchanged_ones() {
    let mut a = Session::new(Map::default_map());
    let first = quads(a.map())[0];
    let [second, third] = [(); 2].map(|_| Quad {
        id: a.new_id(),
        ..first
    });
    let quads_added = vec![(1, second), (2, third)];
    a.edit(
        "",
        Op::InsertQuads {
            layer: SKY,
            quads: quads_added,
        },
    );
    let theirs = moved(&second, 9);
    a.receive(&Op::SetQuads {
        layer: SKY,
        quads: vec![theirs],
    });
    a.undo();
    assert_eq!(quads(a.map()), [first, theirs]);
    a.redo();
    assert_eq!(quads(a.map()), [first, theirs, third]);
}

/// Hosts a map that two people edit at random, and returns all states with the number of edits.
fn random_history(seed: u64, file: Option<&std::path::Path>) -> (History, Vec<Map>, Session) {
    let mut random = Random(seed);
    let mut session = Session::new(Map::default_map());
    session.go_online();
    let mut recorder = Recorder::new(session.map().clone());
    if let Some(file) = file {
        recorder.history.write_to(file.into());
    }
    recorder.join(1, "a");
    recorder.join(2, "b");
    let mut states = vec![session.map().clone()];
    while states.len() < 1500 {
        random_edit(&mut session, &mut random, true);
        let client = 1 + random.below(2) as u32;
        for (_, op) in session.take_outbox() {
            if recorder.edit(client, &op) {
                states.push(recorder.map.clone());
            }
        }
    }
    (recorder.history, states, session)
}

#[test]
fn history_finds_every_state_and_restores_it() {
    let (history, states, mut session) = random_history(4242, None);
    assert_eq!(history.steps().last().unwrap().end, states.len() - 1);
    for (i, state) in states.iter().enumerate().step_by(7) {
        assert!(history.state(i).run() == *state, "state {i}");
        session.begin_group("Restore");
        for op in diff(session.map(), state) {
            assert!(session.edit("Restore", op), "state {i}");
        }
        session.end_group();
        assert!(session.map() == state, "restoring {i}");
    }
    assert!(diff(&states[9], &states[9]).is_empty());
}

#[test]
fn restoring_only_touches_what_is_different() {
    let mut session = Session::new(Map::default_map());
    let before = session.map().clone();
    session.edit("", painted(GAME, 3));
    let ops = diff(session.map(), &before);
    let one_tile = |op: &Op| matches!(op, Op::SetCells { cells, .. } if cells.len() == 1);
    assert!(ops.len() == 1 && one_tile(&ops[0]));
}

#[test]
fn history_survives_in_its_file_even_if_the_end_is_missing() {
    let name = format!("ddmap-history-{}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    let file = folder.join("new folder").join("test.history");
    let (history, states, _) = random_history(99, Some(&file));
    let (steps, last) = (history.steps().to_vec(), states.len() - 1);
    assert_eq!(history.problem(), None);
    drop(history);
    let read = History::read(&file).unwrap();
    assert!(read.steps() == steps && read.name(2) == "b");
    assert!(read.state(last).run() == states[last]);

    let content = std::fs::read(&file).unwrap();
    std::fs::write(&file, &content[..content.len() - 3]).unwrap();
    let read = History::read(&file).unwrap();
    assert!(read.state(last - 1).run() == states[last - 1]);
    assert_eq!(read.steps().last().unwrap().end, last - 1);
    std::fs::write(&file, b"something else").unwrap();
    assert!(History::read(&file).is_err());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn restoring_is_listed_on_its_own() {
    let mut recorder = Recorder::new(Map::default_map());
    recorder.join(1, "a");
    let start = recorder.map.clone();
    recorder.edit(1, &painted(GAME, 3));
    let settings = Op::SetInfo(Box::new(Info {
        author: b"a".to_vec(),
        ..Default::default()
    }));
    recorder.edit(1, &settings);
    recorder.edit(1, &painted(GAME, 4));
    let ops = diff(&recorder.map, &start);
    assert_eq!(ops.len(), 2);
    let text = "Restored the start";
    recorder
        .history
        .announce(ops[0].clone(), ops.len(), text.into());
    ops.iter().for_each(|op| assert!(recorder.edit(1, op)));
    recorder.edit(1, &painted(GAME, 5));
    let steps = recorder.history.steps();
    let steps: Vec<_> = steps.iter().map(|s| (s.end, s.text())).collect();
    assert_eq!(steps.len(), 5);
    assert_eq!(steps[3], (5, text.into()));
    assert_eq!(steps[4].0, 6);
}

#[test]
fn edits_of_one_person_can_be_reverted() {
    let mut recorder = Recorder::new(Map::default_map());
    recorder.join(1, "a");
    recorder.join(2, "b");
    let paint = |x, index| {
        let cell = Cell {
            index,
            ..Default::default()
        };
        let cells = vec![(x, 0, cell)];
        Op::SetCells { layer: GAME, cells }
    };
    recorder.edit(1, &paint(0, 1));
    let start = recorder.history.steps()[0].end;
    for (client, x, index) in [
        (1, 1, 5),
        (2, 2, 6),
        (1, 3, 7),
        (2, 3, 8),
        (2, 4, 9),
        (1, 4, 10),
    ] {
        recorder.edit(client, &paint(x, index));
    }
    let people = recorder.history.people_since(start);
    assert_eq!(people, [(1, "a".into()), (2, "b".into())]);
    let map = recorder
        .history
        .since(start)
        .without(1, recorder.map.clone());
    let row = |map: &Map| {
        let tiles = map.layer(GAME).unwrap().tiles().unwrap();
        [0, 1, 2, 3, 4].map(|x| tiles.get(x, 0).unwrap().index)
    };
    let before = row(&Map::default_map());
    // What was there before, what b has done, and where b has painted over it
    assert_eq!(row(&map), [1, before[1], 6, 8, 9]);
}

/// Several layers, one of which does not reach to the tiles that are copied
#[test]
fn copies_of_several_layers_stay_complete() {
    let mut s = Session::new(Map::default_map());
    let tele = add_physics_layer(&mut s, TilesKind::Tele).unwrap();
    let front = add_physics_layer(&mut s, TilesKind::Front).unwrap();
    let small = s.new_id();
    let mut tiles = Tiles::new(TilesKind::Tiles, 3, 3);
    let cell = |index| Cell {
        index,
        ..Default::default()
    };
    tiles.set(1, 1, cell(4));
    let layer = Layer {
        id: small,
        props: LayerProps::default(),
        content: LayerContent::Tiles(tiles),
    };
    let group = s.map().groups[0].id;
    let op = Op::InsertLayer {
        group,
        index: 0,
        layer: Box::new(layer),
    };
    assert!(s.edit("", op));
    // Freeze with a teleporter, and hookthrough on the front layer
    for (layer, index) in [(GAME, 9), (tele, 26), (front, 5)] {
        let cells = vec![(8, 8, cell(index))];
        assert!(s.edit("", Op::SetCells { layer, cells }));
    }
    let kind = |s: &Session, id| s.map().layer(id).unwrap().tiles().unwrap().kind;
    let mut copy = |ids: &[Id], x: i32| {
        let layers: Vec<_> = ids.iter().map(|id| (*id, [0; 2])).collect();
        let brushes = grab_layers(s.map(), &layers, [8, 8, 1, 1], None, true);
        let kinds: Vec<_> = ids.iter().map(|id| (*id, kind(&s, *id))).collect();
        let both = ids.contains(&GAME) && ids.contains(&front);
        let rules = Rules {
            hookthrough: !both,
            ..Rules::default()
        };
        for (id, brush) in brushes_for(&brushes, &kinds) {
            paint(
                &mut s,
                id,
                Some(&brushes[brush.unwrap()]),
                [x, 0, 1, 1],
                rules,
            );
        }
        [GAME, tele, front, small].map(|id| {
            let tiles = s.map().layer(id).unwrap().tiles().unwrap();
            tiles.get(x, 0).unwrap_or_default().index
        })
    };
    assert_eq!(copy(&[small, tele, GAME], 1), [9, 26, 0, 0]);
    assert_eq!(copy(&[GAME, tele, small], 2), [9, 26, 0, 0]);
    assert_eq!(copy(&[GAME, front, tele, small], 3), [9, 26, 5, 0]);

    // Another selection gets the first one that fits.
    let brush = |kind, id| Brush {
        source: Some((id, 3)),
        ..Tiles::new(kind, 1, 1).into()
    };
    let brushes = [brush(TilesKind::Tele, tele), brush(TilesKind::Game, GAME)];
    let layers = [(front, TilesKind::Front)];
    assert_eq!(brushes_for(&brushes, &layers), [(front, Some(1))]);
    assert_eq!(brushes_for(&[], &layers), [(front, None)]);
}

#[test]
fn selections_that_are_no_rectangles_only_paint_their_tiles() {
    let mut s = Session::new(Map::default_map());
    paint(
        &mut s,
        GAME,
        Some(&brush(1)),
        [0, 0, 3, 3],
        Rules::default(),
    );
    let index = |s: &Session, x, y| {
        let tiles = s.map().layer(GAME).unwrap().tiles().unwrap();
        tiles.get(x, y).unwrap().index
    };
    // The part of a corner
    let corner = Region::new([(0, [0, 3]), (1, [0, 1])]);
    let layers = [(GAME, [0; 2])];
    let copy = grab_layers(s.map(), &layers, [0, 0, 3, 2], corner.as_ref(), true);
    let mut copy = copy.into_iter().next().unwrap();
    let shape = |brush: &Brush| {
        let mask = brush.mask.as_ref().unwrap();
        let [_, _, w, h] = mask.area;
        let row = |y| (0..w).map(move |x| mask.contains(x, y) as u8);
        (0..h).map(|y| row(y).collect()).collect::<Vec<Vec<u8>>>()
    };
    assert_eq!(shape(&copy), [[1, 1, 1], [1, 0, 0]]);
    copy.rotate_cw();
    assert_eq!(shape(&copy), [[1, 1], [0, 1], [0, 1]]);
    copy.flip_x();
    assert_eq!(shape(&copy), [[1, 1], [1, 0], [1, 0]]);
    assert_eq!(copy.tiles.get(1, 1).unwrap().index, 0);
    paint(
        &mut s,
        GAME,
        Some(&brush(3)),
        [10, 0, 2, 3],
        Rules::default(),
    );
    paint(&mut s, GAME, Some(&copy), [10, 0, 2, 3], Rules::default());
    let placed = |s: &Session| [0, 1, 2].map(|y| [index(s, 10, y), index(s, 11, y)]);
    assert_eq!(placed(&s), [[1, 1], [1, 3], [1, 3]]);
    // Filling a shape keeps what is around it, also when it is cleared.
    paint_inside(
        &mut s,
        GAME,
        None,
        [10, 0, 2, 3],
        Rules::default(),
        |x, y| x - 10 == y,
    );
    assert_eq!(placed(&s), [[0, 1], [1, 0], [1, 3]]);
}
