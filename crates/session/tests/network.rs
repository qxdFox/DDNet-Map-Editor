use ddmap::*;
use session::net::*;
use session::{Op, Session};
use std::time::{Duration, Instant};

const GAME: Id = Id(4);

fn login(name: &str, password: &str) -> Login {
    Login {
        name: name.into(),
        password: password.into(),
        host_token: None,
    }
}

fn next(client: &Client) -> Result<ToClient, String> {
    let start = Instant::now();
    loop {
        if let Some(message) = client.poll() {
            return message;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "no message arrived"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn join(server: &Server, name: &str) -> (Client, u32, Session) {
    let client = Client::connect(
        format!("127.0.0.1:{}", server.port()),
        login(name, "secret"),
        || {},
    );
    let Ok(ToClient::Welcome {
        client: id,
        map: Some(map),
        ..
    }) = next(&client)
    else {
        panic!("not welcome")
    };
    let mut session = Session::new(*map);
    session.go_online();
    session.set_client(id);
    (client, id, session)
}

fn paint(session: &mut Session, client: &Client, x: u16, index: u8) {
    session.edit(
        "",
        Op::SetCells {
            layer: GAME,
            cells: vec![(
                x,
                0,
                Cell {
                    index,
                    ..Default::default()
                },
            )],
        },
    );
    for (seq, op) in session.take_outbox() {
        client.send(ToServer::Op { seq, op });
    }
}

/// Handles messages until the given number of operations has arrived.
fn sync(client: &Client, id: u32, session: &mut Session, mut ops: usize) {
    while ops > 0 {
        if let ToClient::Op {
            client: from,
            seq,
            op,
        } = next(client).unwrap()
        {
            if from == id {
                session.acknowledge(seq)
            } else {
                session.receive(&op)
            }
            ops -= 1;
        }
    }
}

#[test]
fn clients_edit_together_and_late_joiners_get_the_result() {
    let server = Server::start(
        Map::default_map(),
        std::net::Ipv4Addr::LOCALHOST,
        0,
        "secret".into(),
    )
    .unwrap();
    let (a, a_id, mut a_session) = join(&server, "a");
    let (b, b_id, mut b_session) = join(&server, "b");
    for i in 0..200 {
        paint(&mut a_session, &a, i % 50, 1);
        paint(&mut b_session, &b, i * 7 % 50, 2);
    }
    sync(&a, a_id, &mut a_session, 400);
    sync(&b, b_id, &mut b_session, 400);
    let (_c, _, c_session) = join(&server, "c");
    assert!(a_session.map() == b_session.map());
    assert!(a_session.map() == c_session.map());
    assert!(a_session.map() != &Map::default_map());
}

#[test]
fn the_host_keeps_its_own_map() {
    let server = Server::start(
        Map::default_map(),
        std::net::Ipv4Addr::LOCALHOST,
        0,
        "secret".into(),
    )
    .unwrap();
    let host = Login {
        host_token: Some(server.host_token()),
        ..login("host", "")
    };
    let client = Client::connect(format!("127.0.0.1:{}", server.port()), host, || {});
    assert!(matches!(
        next(&client),
        Ok(ToClient::Welcome { map: None, .. })
    ));
}

#[test]
fn wrong_password_is_rejected() {
    let server = Server::start(
        Map::default_map(),
        std::net::Ipv4Addr::LOCALHOST,
        0,
        "secret".into(),
    )
    .unwrap();
    let client = Client::connect(
        format!("127.0.0.1:{}", server.port()),
        login("x", "wrong"),
        || {},
    );
    assert_eq!(next(&client).unwrap_err(), "Wrong password.");
}

#[test]
fn garbage_does_not_disturb_others() {
    use std::io::Write;
    let server = Server::start(
        Map::default_map(),
        std::net::Ipv4Addr::LOCALHOST,
        0,
        "secret".into(),
    )
    .unwrap();
    let (a, a_id, mut a_session) = join(&server, "a");
    let mut raw = std::net::TcpStream::connect(("127.0.0.1", server.port())).unwrap();
    raw.write_all(&[0xff; 64]).unwrap();
    // A client that sends invalid operations after logging in
    let (evil, ..) = join(&server, "evil");
    let tiles = Tiles {
        kind: TilesKind::Game,
        width: 60000,
        height: 60000,
        cells: Default::default(),
    };
    evil.send(ToServer::Op {
        seq: 1,
        op: Op::SetTiles(vec![(GAME, tiles)]),
    });
    evil.send(ToServer::Op {
        seq: 2,
        op: Op::RemoveLayer(GAME),
    });
    sync(&a, a_id, &mut a_session, 2);
    paint(&mut a_session, &a, 3, 1);
    sync(&a, a_id, &mut a_session, 1);
    let (_b, _, b_session) = join(&server, "b");
    assert!(a_session.map() == b_session.map());
}

#[test]
fn stopping_ends_the_session_and_frees_the_port() {
    let server = Server::start(
        Map::default_map(),
        std::net::Ipv4Addr::LOCALHOST,
        0,
        "secret".into(),
    )
    .unwrap();
    let (a, ..) = join(&server, "a");
    let port = server.port();
    drop(server);
    assert!(next(&a).is_err());
    std::thread::sleep(Duration::from_millis(200));
    Server::start(
        Map::default_map(),
        std::net::Ipv4Addr::LOCALHOST,
        port,
        String::new(),
    )
    .unwrap();
}

fn cursor(x: f32) -> Cursor {
    Cursor {
        position: [x, 0.0],
        target: [x, 0.0],
        layer: Some(GAME),
        tool: Tool::Brush,
    }
}

/// Like the biggest existing maps, which have about 260 million tiles
#[test]
fn huge_maps_can_be_joined() {
    let mut map = Map::default_map();
    let (width, height) = (5000, 5000);
    let mut tiles = Tiles::new(TilesKind::Tiles, width, height);
    for (i, cell) in tiles.cells_mut().iter_mut().enumerate().step_by(997) {
        cell.index = i as u8;
    }
    for i in 0..12 {
        map.groups[0].layers.push(Layer {
            id: Id(1000 + i),
            props: LayerProps::default(),
            content: LayerContent::Tiles(tiles.clone()),
        });
    }
    let server = Server::start(
        map.clone(),
        std::net::Ipv4Addr::LOCALHOST,
        0,
        "secret".into(),
    )
    .unwrap();
    let (_a, _, session) = join(&server, "a");
    assert!(session.map() == &map);
}

#[test]
fn others_see_cursor_and_brush() {
    let server = Server::start(
        Map::default_map(),
        std::net::Ipv4Addr::LOCALHOST,
        0,
        "secret".into(),
    )
    .unwrap();
    let (a, a_id, _) = join(&server, "a");
    let (b, ..) = join(&server, "b");
    let held = Held::new(&Tiles::new(TilesKind::Game, 3, 2));
    // Broken ones must not reach anybody.
    let mut broken = held.clone();
    broken.size = [70, 70];
    a.send(ToServer::Held(Some(broken)));
    a.send(ToServer::Cursor {
        time: 1,
        cursor: cursor(f32::NAN),
    });
    a.send(ToServer::Held(Some(held.clone())));
    a.send(ToServer::Cursor {
        time: 2,
        cursor: cursor(5.0),
    });
    let mut seen = vec![];
    while seen.len() < 2 {
        match next(&b).unwrap() {
            ToClient::Held { client, held: h } => {
                assert_eq!((client, h.as_ref()), (a_id, Some(&held)));
                seen.push("held");
            }
            ToClient::Cursor {
                client,
                time,
                cursor: c,
            } => {
                assert_eq!((client, time, c), (a_id, 2, cursor(5.0)));
                seen.push("cursor");
            }
            _ => {}
        }
    }
    assert_eq!(seen, ["held", "cursor"]);
    // Somebody who joins later sees them as well.
    let c = Client::connect(
        format!("127.0.0.1:{}", server.port()),
        login("c", "secret"),
        || {},
    );
    let Ok(ToClient::Welcome { peers, .. }) = next(&c) else {
        panic!("not welcome")
    };
    let info = peers.iter().find(|p| p.client == a_id).unwrap();
    assert_eq!(
        (info.cursor, info.held.as_ref()),
        (Some(cursor(5.0)), Some(&held))
    );
}

#[test]
fn edits_stay_in_order_with_fake_ping() {
    let server = Server::start(
        Map::default_map(),
        std::net::Ipv4Addr::LOCALHOST,
        0,
        "secret".into(),
    )
    .unwrap();
    let (a, a_id, mut a_session) = join(&server, "a");
    let (b, b_id, mut b_session) = join(&server, "b");
    a.set_fake_ping(200);
    b.set_fake_ping(80);
    for i in 0..100 {
        paint(&mut a_session, &a, i % 20, 1);
        paint(&mut b_session, &b, i * 7 % 20, 2);
        std::thread::sleep(Duration::from_millis(5));
    }
    sync(&a, a_id, &mut a_session, 200);
    sync(&b, b_id, &mut b_session, 200);
    let (_c, _, c_session) = join(&server, "c");
    assert!(a_session.map() == b_session.map());
    assert!(a_session.map() == c_session.map());
    // Measured with the next ping, which can take a second.
    let start = Instant::now();
    while a.latency().is_none_or(|l| l < 200) {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "ping not measured"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
