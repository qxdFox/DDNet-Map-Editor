use ddmap::*;
use session::net::*;
use session::{Op, Session};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const GAME: Id = Id(4);

fn login(name: &str, password: &str) -> Login {
    Login {
        name: name.into(),
        password: password.into(),
        host_token: None,
        udp: false,
    }
}

fn next(client: &Client) -> Result<ToClient, Ended> {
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
        None,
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
        client.send(ToServer::Op { map: 0, seq, op });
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
        ..login("host", "secret")
    };
    let client = Client::connect(format!("127.0.0.1:{}", server.port()), host, None, || {});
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
        None,
        || {},
    );
    let refused = Ended::Refused("Wrong password.".into());
    assert_eq!(next(&client).unwrap_err(), refused);
}

#[test]
fn garbage_does_not_disturb_others() {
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
    let tiles = Tiles::new(TilesKind::Game, 12000, 12000);
    evil.send(ToServer::Op {
        map: 0,
        seq: 1,
        op: Op::SetTiles(vec![(GAME, tiles)]),
    });
    evil.send(ToServer::Op {
        map: 0,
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
    // Nobody should try to come back.
    assert!(matches!(next(&a), Err(Ended::Refused(_))));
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
        is_typing: false,
        on_dummy: false,
        view: View {
            position: [x, 1.0],
            shift: [0.0; 2],
            zoom: 2.0,
            following: None,
        },
    }
}

/// Like the biggest existing maps, which have about 260 million tiles
#[test]
fn huge_maps_can_be_joined() {
    let mut map = Map::default_map();
    let (width, height) = (5000, 5000);
    let tiles = Tiles::from_fn(TilesKind::Tiles, width, height, |x, y| {
        let i = y * width + x;
        Cell {
            index: if i.is_multiple_of(997) { i as u8 } else { 0 },
            ..Default::default()
        }
    });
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
    let mut endless = cursor(1.0);
    endless.view.zoom = f32::INFINITY;
    a.send(ToServer::Cursor {
        time: 1,
        cursor: endless,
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
        None,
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

/// Passes everything on to the server until it is cut, and listens.
struct Wire {
    port: u16,
    heard: Arc<Mutex<Vec<u8>>>,
    streams: Arc<Mutex<Vec<TcpStream>>>,
}

impl Wire {
    fn new(server: &Server) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let (port, to) = (listener.local_addr().unwrap().port(), server.port());
        let streams = Arc::new(Mutex::new(vec![]));
        let all = streams.clone();
        let heard = Arc::new(Mutex::new(vec![]));
        let all_heard = heard.clone();
        std::thread::spawn(move || {
            for near in listener.incoming().flatten() {
                let far = TcpStream::connect(("127.0.0.1", to)).unwrap();
                for (from, to) in [(&near, &far), (&far, &near)] {
                    let (mut from, mut to) = (from.try_clone().unwrap(), to.try_clone().unwrap());
                    let heard = all_heard.clone();
                    std::thread::spawn(move || {
                        let mut data = [0; 4096];
                        while let Ok(n @ 1..) = from.read(&mut data) {
                            heard.lock().unwrap().extend(&data[..n]);
                            if to.write_all(&data[..n]).is_err() {
                                break;
                            }
                        }
                        let _ = to.shutdown(Shutdown::Both);
                    });
                }
                all.lock().unwrap().extend([near, far]);
            }
        });
        Self {
            port,
            heard,
            streams,
        }
    }

    fn cut(&self) {
        for stream in self.streams.lock().unwrap().drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn connect(&self, resume: Option<Resume>) -> Client {
        let address = format!("127.0.0.1:{}", self.port);
        Client::connect(address, login("a", "secret"), resume, || {})
    }
}

/// The game layer and the number of quads
fn state(map: &Map) -> (Vec<u8>, usize) {
    let tiles = map.layer(GAME).unwrap().tiles().unwrap();
    let quads = map.layers().map(|l| match &l.content {
        LayerContent::Quads(quads) => quads.len(),
        _ => 0,
    });
    (tiles.iter().map(|c| c.index).collect(), quads.sum())
}

#[test]
fn nothing_is_lost_or_repeated_when_the_connection_breaks() {
    let mut map = Map::default_map();
    let sky = |l: &&Layer| matches!(l.content, LayerContent::Quads(_));
    let sky = map.layers().find(sky).unwrap().id;
    map.images.clear();
    let server = Server::start(
        map.clone(),
        std::net::Ipv4Addr::LOCALHOST,
        0,
        "secret".into(),
    )
    .unwrap();
    let wire = Wire::new(&server);
    let (b, b_id, mut b_session) = join(&server, "b");
    let mut a_session = Session::new(map.clone());
    a_session.go_online();
    let mut resume = None;
    let mut a = wire.connect(None);
    let quads = state(&map).1;
    const ROUNDS: usize = 8;
    for round in 0..ROUNDS {
        let mut id = 0;
        while id == 0 {
            if let ToClient::Welcome {
                client,
                token,
                applied,
                map,
                ..
            } = next(&a).unwrap()
            {
                a_session.rejoin(*map.unwrap(), client, applied);
                resume = Some(Resume { client, token });
                id = client;
            }
        }
        // Some of these arrive before the cut, others do not.
        for i in 0..50 {
            paint(&mut a_session, &a, i, round as u8 + 1);
            let quad = Quad::new(a_session.new_id(), [[0; 2]; 5]);
            let quads = vec![(0, quad)];
            let op = Op::InsertQuads { layer: sky, quads };
            assert!(a_session.edit("", op));
            paint(&mut b_session, &b, i / 2, 100);
            if i == 10 + round as u16 * 5 {
                wire.cut();
            }
        }
        while let Some(message) = a.poll() {
            match message {
                Ok(ToClient::Op { client, seq, .. }) if client == id => a_session.acknowledge(seq),
                Ok(ToClient::Op { op, .. }) => a_session.receive(&op),
                Ok(_) => {}
                Err(ended) => assert!(matches!(ended, Ended::Lost(_)), "{ended:?}"),
            }
        }
        a = wire.connect(resume);
    }
    let mut id = 0;
    let start = Instant::now();
    let done = |a: &Session, b: &Session| {
        let (a, b) = (state(a.map()), state(b.map()));
        a == b && a.1 == quads + ROUNDS * 50
    };
    while !done(&a_session, &b_session) {
        assert!(start.elapsed() < Duration::from_secs(10), "still different");
        while let Some(message) = a.poll() {
            match message.unwrap() {
                ToClient::Welcome {
                    client,
                    applied,
                    map,
                    ..
                } => {
                    a_session.rejoin(*map.unwrap(), client, applied);
                    id = client;
                }
                ToClient::Op { client, seq, .. } if client == id => a_session.acknowledge(seq),
                ToClient::Op { op, .. } => a_session.receive(&op),
                _ => {}
            }
        }
        if id != 0 {
            for (seq, op) in a_session.take_outbox() {
                a.send(ToServer::Op { map: 0, seq, op });
            }
        }
        while let Some(message) = b.poll() {
            match message.unwrap() {
                ToClient::Op { client, seq, .. } if client == b_id => b_session.acknowledge(seq),
                ToClient::Op { op, .. } => b_session.receive(&op),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(a_session.map() == b_session.map());
    let (_c, _, c_session) = join(&server, "c");
    assert!(a_session.map() == c_session.map());
}

#[test]
fn coming_back_needs_the_same_session() {
    let start = || {
        let map = Map::default_map();
        let secret = "secret".into();
        Server::start(map, std::net::Ipv4Addr::LOCALHOST, 0, secret).unwrap()
    };
    let server = start();
    let wire = Wire::new(&server);
    let a = wire.connect(None);
    let Ok(ToClient::Welcome { client, token, .. }) = next(&a) else {
        panic!("not welcome")
    };
    let wrong = Resume {
        client,
        token: token ^ 1,
    };
    let restarted = start();
    let new = Wire::new(&restarted);
    for client in [wire.connect(Some(wrong)), new.connect(Some(wrong))] {
        assert!(matches!(next(&client), Err(Ended::Refused(_))));
    }
    // The first connection was not replaced by somebody with the wrong token.
    let (_b, ..) = join(&server, "b");
    while !matches!(next(&a).unwrap(), ToClient::Joined { name, .. } if name == "b") {}
}

#[test]
fn guests_who_only_watch_cannot_change_anything() {
    let map = Map::default_map();
    let localhost = std::net::Ipv4Addr::LOCALHOST;
    let server = Server::start(map.clone(), localhost, 0, "secret".into()).unwrap();
    let (a, a_id, mut a_session) = join(&server, "a");
    let (b, b_id, mut b_session) = join(&server, "b");
    paint(&mut a_session, &a, 1, 1);
    sync(&a, a_id, &mut a_session, 1);
    sync(&b, b_id, &mut b_session, 1);
    server.set_access(a_id, false);
    // Edits from before the message has arrived are reverted, also if somebody ignores it.
    for x in 1..20 {
        paint(&mut a_session, &a, x, 9);
    }
    let mut denied = 0;
    while denied < 19 {
        match next(&a).unwrap() {
            ToClient::Access { client, can_edit } => {
                assert_eq!((client, can_edit), (a_id, false));
                a_session.set_read_only(true);
            }
            ToClient::Denied { seq } => {
                a_session.deny(seq);
                denied += 1;
            }
            ToClient::Op { .. } => panic!("was accepted"),
            _ => {}
        }
    }
    assert!(a_session.map() == b_session.map());
    // Only the first one is left to be undone, which is not possible either.
    assert_eq!(a_session.history().0.count(), 1);
    assert!(!a_session.undo() && a_session.take_refused());
    assert!(a_session.take_outbox().is_empty());
    // Those who join as somebody new cannot get around it.
    let c = Client::connect(
        format!("127.0.0.1:{}", server.port()),
        login("c", "secret"),
        None,
        || {},
    );
    let welcome = next(&c);
    assert!(matches!(
        welcome,
        Ok(ToClient::Welcome {
            can_edit: false,
            ..
        })
    ));
    // The others can still edit, and it can be allowed again.
    paint(&mut b_session, &b, 2, 5);
    sync(&a, a_id, &mut a_session, 1);
    server.set_access(a_id, true);
    while !matches!(next(&a).unwrap(), ToClient::Access { can_edit: true, .. }) {}
    a_session.set_read_only(false);
    paint(&mut a_session, &a, 3, 6);
    sync(&a, a_id, &mut a_session, 1);
    sync(&b, b_id, &mut b_session, 2);
    assert!(a_session.map() == b_session.map());
    assert!(a_session.undo());
}

#[test]
fn removed_people_stay_out() {
    let map = Map::default_map();
    let localhost = std::net::Ipv4Addr::LOCALHOST;
    let server = Server::start(map, localhost, 0, "secret".into()).unwrap();
    let connect = |host_token, resume| {
        let login = Login {
            host_token,
            ..login("x", "secret")
        };
        let address = format!("127.0.0.1:{}", server.port());
        Client::connect(address, login, resume, || {})
    };
    let host = connect(Some(server.host_token()), None);
    let Ok(ToClient::Welcome {
        client: host_id, ..
    }) = next(&host)
    else {
        panic!("not welcome")
    };
    let a = connect(None, None);
    let Ok(ToClient::Welcome { client, token, .. }) = next(&a) else {
        panic!("not welcome")
    };
    server.remove(host_id);
    server.set_access(host_id, false);
    server.remove(client);
    let ended = |client: &Client| {
        loop {
            match next(client) {
                Ok(message) => assert!(!matches!(message, ToClient::Welcome { .. })),
                Err(ended) => break ended,
            }
        }
    };
    let refused = Ended::Refused("The host has removed you from the session.".into());
    assert_eq!(ended(&a), refused);
    for resume in [None, Some(Resume { client, token })] {
        assert_eq!(ended(&connect(None, resume)), refused);
    }
    // The host cannot be removed.
    while !matches!(next(&host).unwrap(), ToClient::Left { client: left } if left == client) {}
    server.forget_removed();
    server.set_guest_access(false);
    let welcome = next(&connect(None, None));
    assert!(matches!(
        welcome,
        Ok(ToClient::Welcome {
            can_edit: false,
            ..
        })
    ));
}

#[test]
fn a_locked_session_asks_the_host() {
    let map = Map::default_map();
    let localhost = std::net::Ipv4Addr::LOCALHOST;
    let server = Server::start(map, localhost, 0, "secret".into()).unwrap();
    let connect = |name, host_token, resume| {
        let login = Login {
            host_token,
            ..login(name, "secret")
        };
        let address = format!("127.0.0.1:{}", server.port());
        Client::connect(address, login, resume, || {})
    };
    let host = connect("host", Some(server.host_token()), None);
    // The next change of who is waiting. Nobody may join meanwhile without being let in.
    let requests = || {
        loop {
            match next(&host).unwrap() {
                ToClient::Requests(requests) => break requests,
                ToClient::Joined { .. } => panic!("joined without being asked for"),
                _ => {}
            }
        }
    };
    assert_eq!(requests(), []);
    let early = connect("early", None, None);
    let Ok(ToClient::Welcome { client, token, .. }) = next(&early) else {
        panic!("not welcome")
    };
    while !matches!(next(&host).unwrap(), ToClient::Joined { .. }) {}
    server.set_locked(true);

    // Nothing but this arrives until the host decides, whatever happens in the session.
    let a = connect("a", None, None);
    assert!(matches!(next(&a), Ok(ToClient::Waiting)));
    let asking = requests();
    assert_eq!(asking.len(), 1);
    assert_eq!(asking[0].1, "a");
    let edit = Op::RemoveLayer(GAME);
    a.send(ToServer::Op {
        map: 0,
        seq: 1,
        op: edit,
    });
    server.set_access(client, false);
    server.set_access(client, true);
    std::thread::sleep(Duration::from_millis(100));
    assert!(a.poll().is_none());
    server.answer(asking[0].0, true);
    let Ok(ToClient::Welcome { map, .. }) = next(&a) else {
        panic!("not let in")
    };
    assert!(map.unwrap().layer(GAME).is_some());
    while !matches!(next(&host).unwrap(), ToClient::Joined { name, .. } if name == "a") {}
    assert_eq!(requests(), []);

    // Those who were there before the connection broke do not have to wait.
    drop(early);
    while !matches!(next(&host).unwrap(), ToClient::Left { .. }) {}
    let again = connect("early", None, Some(Resume { client, token }));
    assert!(matches!(next(&again), Ok(ToClient::Welcome { .. })));
    while !matches!(next(&host).unwrap(), ToClient::Joined { .. }) {}

    // Somebody can give up.
    let b = connect("b", None, None);
    assert_eq!(requests().len(), 1);
    drop(b);
    assert_eq!(requests(), []);

    // Unlocking lets in who waits.
    let c = connect("c", None, None);
    assert!(matches!(next(&c), Ok(ToClient::Waiting)));
    server.set_locked(false);
    assert!(matches!(next(&c), Ok(ToClient::Welcome { .. })));

    // Declined, which also counts for the next try
    server.set_locked(true);
    let d = connect("d", None, None);
    assert!(matches!(next(&d), Ok(ToClient::Waiting)));
    let id = loop {
        match next(&host).unwrap() {
            ToClient::Requests(requests) if !requests.is_empty() && requests[0].1 == "d" => {
                break requests[0].0;
            }
            _ => {}
        }
    };
    server.answer(id, false);
    let declined = "The host did not let you in.";
    assert!(matches!(next(&d), Err(Ended::Refused(reason)) if reason == declined));
    let again = connect("d", None, None);
    assert!(matches!(next(&again), Err(Ended::Refused(_))));

    // Stopping also reaches those who wait.
    server.forget_removed();
    let e = connect("e", None, None);
    assert!(matches!(next(&e), Ok(ToClient::Waiting)));
    drop(server);
    assert!(matches!(next(&e), Err(Ended::Refused(_))));
}

#[test]
fn nothing_can_be_read_on_the_way() {
    let mut map = Map::default_map();
    map.info.author = "a rather unique author".into();
    let localhost = std::net::Ipv4Addr::LOCALHOST;
    let password = "a secret password";
    let server = Server::start(map, localhost, 0, password.into()).unwrap();
    let wire = Wire::new(&server);
    let address = format!("127.0.0.1:{}", wire.port);
    let name = "a recognizable name";
    let client = Client::connect(address, login(name, password), None, || {});
    let Ok(ToClient::Welcome { map, .. }) = next(&client) else {
        panic!("not welcome")
    };
    assert_eq!(map.unwrap().info.author, b"a rather unique author");
    let op = Op::RemoveLayer(Id(u64::MAX));
    client.send(ToServer::Op { map: 0, seq: 1, op });
    while !matches!(next(&client).unwrap(), ToClient::Op { .. }) {}
    let heard = wire.heard.lock().unwrap();
    let contains = |text: &str| heard.windows(text.len()).any(|w| w == text.as_bytes());
    // The opening of both sides is readable, so listening works.
    assert!(heard.starts_with(&[39, 0, 0, 0, 0, 0]), "{heard:?}");
    assert!(heard.len() > 200, "{}", heard.len());
    assert!(!contains(password) && !contains(name) && !contains("unique author"));
}

#[test]
fn versions_without_encryption_are_told_apart() {
    let localhost = std::net::Ipv4Addr::LOCALHOST;
    let map = Map::default_map();
    let server = Server::start(map, localhost, 0, "secret".into()).unwrap();
    // The login of an old version: Hello, version, name, password, no token
    let mut old = TcpStream::connect(("127.0.0.1", server.port())).unwrap();
    old.write_all(&[7, 0, 0, 0, 0, 0, 8, 1, b'x', 1, b'y', 0])
        .unwrap();
    let mut answer = vec![];
    old.read_to_end(&mut answer).unwrap();
    let text = "The host uses a different version of the editor.";
    // Not compressed, Rejected, length of the text
    assert_eq!(answer[4..7], [0, 1, text.len() as u8]);
    assert_eq!(&answer[7..], text.as_bytes());
}

#[test]
fn everybody_gets_chat_messages_in_the_same_order() {
    let localhost = std::net::Ipv4Addr::LOCALHOST;
    let server = Server::start(Map::default_map(), localhost, 0, "secret".into()).unwrap();
    let (a, a_id, _) = join(&server, "a");
    let (b, b_id, _) = join(&server, "b");
    // Those who can only watch can write as well.
    server.set_access(b_id, false);
    let chat = |client: &Client| {
        loop {
            if let ToClient::Chat { client, text } = next(client).unwrap() {
                break (client, text);
            }
        }
    };
    a.send(ToServer::Chat(" hi\nthere ".into()));
    assert_eq!(chat(&a), (a_id, "hi there".into()));
    // Nothing is sent for those that are empty, and long ones are cut.
    b.send(ToServer::Chat(" \n ".into()));
    b.send(ToServer::Chat("é".repeat(1000)));
    assert_eq!(chat(&b), (a_id, "hi there".into()));
    let long = (b_id, "é".repeat(CHAT_BYTES / 2));
    assert_eq!(chat(&a), long);
    assert_eq!(chat(&b), long);
}

/// Plays everything that arrives until a tick, and returns what is checked in between.
fn follow(client: &Client, game: &mut physics::Game, until: i32) -> usize {
    let mut checks = 0;
    while game.tick < until {
        match next(client).unwrap() {
            ToClient::Step(step) => {
                game.step(&step);
                if let Some(check) = step.check {
                    assert_eq!(check, game.check(), "tick {}", step.tick);
                    checks += 1;
                }
            }
            ToClient::Game { state, .. } => assert!(game.load(&state)),
            _ => {}
        }
    }
    checks
}

fn join_test(client: &Client) -> u8 {
    let at = [300.0; 2];
    client.send(ToServer::PlayJoin { at, start: None });
    loop {
        if let ToClient::Game { place, .. } = next(client).unwrap() {
            return place;
        }
    }
}

#[test]
fn everybody_computes_the_same_test_of_the_map() {
    use physics::{Act, Game, Input};
    let local = std::net::Ipv4Addr::LOCALHOST;
    let server = Server::start(Map::default_map(), local, 0, "secret".into()).unwrap();
    let (a, _, a_session) = join(&server, "a");
    let (b, _, b_session) = join(&server, "b");
    let create = |session: &Session| Game::new(session.map(), [0; 2]).unwrap();
    let mut a_game = create(&a_session);
    let mut b_game = create(&b_session);
    a.send(ToServer::PlayJoin {
        at: [300.0; 2],
        start: None,
    });
    let act = Act::Join;
    let is_dummy = true;
    a.send(ToServer::PlayAct { is_dummy, act });
    let walk = Input {
        direction: 1,
        hook: true,
        target: [100, -100],
        ..Input::default()
    };
    let stand = Input::default();
    let (tick, inputs) = (5, [walk, stand]);
    a.send(ToServer::PlayInput { tick, inputs });
    follow(&a, &mut a_game, 30);
    // Somebody joins later and gets the game as it is.
    b.send(ToServer::PlayJoin {
        at: [0.0; 2],
        start: None,
    });
    let act = Act::Command("emoticon 3".into());
    let is_dummy = false;
    a.send(ToServer::PlayAct { is_dummy, act });
    let (tick, inputs) = (0, [Input { jump: true, ..walk }, walk]);
    b.send(ToServer::PlayInput { tick, inputs });
    assert!(follow(&a, &mut a_game, 160) >= 2);
    assert!(follow(&b, &mut b_game, 160) >= 1);
    assert_eq!(a_game.tick, b_game.tick);
    assert_eq!(a_game.check(), b_game.check());
    assert_eq!(a_game.world.cores.len(), 3);
    assert!(a_game.core(0).unwrap().position.x > 310.0);
    assert_eq!(a_game.emotes(0).picture.unwrap().0, 3);

    // Those who leave the session are not in the game any more.
    drop(b);
    // The server can be ahead of what was read so far, if the computer is busy.
    let last = a_game.tick + 1000;
    while a_game.core(2).is_some() && a_game.tick < last {
        let next = a_game.tick + 1;
        follow(&a, &mut a_game, next);
    }
    assert!(a_game.core(2).is_none() && a_game.core(0).is_some());
}

#[test]
fn others_learn_about_keys_before_they_count() {
    use physics::Input;
    let local = std::net::Ipv4Addr::LOCALHOST;
    let server = Server::start(Map::default_map(), local, 0, "secret".into()).unwrap();
    let (a, _, session) = join(&server, "a");
    let (b, _, _) = join(&server, "b");
    let mut game = physics::Game::new(session.map(), [0; 2]).unwrap();
    let place = join_test(&a);
    join_test(&b);
    let walk = Input {
        direction: 1,
        ..Input::default()
    };
    let aim = Input {
        target: [50, 50],
        ..walk
    };
    // Only the second one presses nothing new.
    let sent = [(100, walk), (101, aim), (102, Input::default())];
    for (tick, input) in sent {
        let inputs = [input, Input::default()];
        a.send(ToServer::PlayInput { tick, inputs });
    }
    let mut early = vec![];
    loop {
        match next(&b).unwrap() {
            ToClient::Early {
                place: p,
                tick,
                inputs,
            } => {
                assert_eq!(p, place);
                early.push((tick, inputs[0]));
            }
            ToClient::Step(step) if step.tick >= 100 => break,
            _ => {}
        }
    }
    assert_eq!(early, [sent[0], sent[2]]);
    // Who has sent them knows them already.
    while game.tick < 105 {
        match next(&a).unwrap() {
            ToClient::Early { .. } => panic!("own keys"),
            ToClient::Step(step) => game.tick = step.tick,
            _ => {}
        }
    }
}

#[test]
fn a_tee_can_start_where_it_was_put() {
    let local = std::net::Ipv4Addr::LOCALHOST;
    let server = Server::start(Map::default_map(), local, 0, "secret".into()).unwrap();
    let (a, _, session) = join(&server, "a");
    let mut game = physics::Game::new(session.map(), [0; 2]).unwrap();
    let (at, start) = ([300.0; 2], Some([900.0, 200.0]));
    a.send(ToServer::PlayJoin { at, start });
    follow(&a, &mut game, 10);
    assert_eq!(game.core(0).unwrap().position.x, 900.0);
}

#[test]
fn the_host_can_share_another_map() {
    let local = std::net::Ipv4Addr::LOCALHOST;
    let mut server = Server::start(Map::default_map(), local, 0, "secret".into()).unwrap();
    let (a, _, mut session) = join(&server, "a");
    let (b, _, _) = join(&server, "b");
    paint(&mut session, &a, 1, 1);
    while !matches!(next(&b).unwrap(), ToClient::Op { .. }) {}
    let old = server.history();

    let mut second = Session::new(Map::default_map());
    second.set_client(40);
    let layer = second.new_id();
    let mut map = second.map().clone();
    map.groups[1].layers[0].id = layer;
    server.change_map(map.clone());
    assert!(!Arc::ptr_eq(&old, &server.history()));
    let new_map = |client: &Client| loop {
        if let ToClient::NewMap { number, ids, map } = next(client).unwrap() {
            return (number, ids, *map.expect("not the host"));
        }
    };
    let (first, second) = (new_map(&a), new_map(&b));
    assert_eq!((first.0, &first.2), (1, &map));
    // Nobody makes ids that are in the map already, or that others make.
    assert!(first.1 > 40 && second.1 > 40 && first.1 != second.1);

    // An edit of the map from before comes too late.
    paint(&mut session, &a, 2, 1);
    let cell = Cell {
        index: 3,
        ..Cell::default()
    };
    let cells = vec![(5, 0, cell)];
    let op = Op::SetCells { layer, cells };
    let (map, seq) = (1, 1);
    a.send(ToServer::Op { map, seq, op });
    loop {
        if let ToClient::Op { op, .. } = next(&b).unwrap() {
            assert!(matches!(op, Op::SetCells { layer: l, .. } if l == layer));
            break;
        }
    }
    // Those who come later get the new map as well.
    let late = join(&server, "late").2;
    let tiles = late.map().layer(layer).unwrap().tiles().unwrap();
    assert_eq!(tiles.get(5, 0).unwrap().index, 3);
}

#[test]
fn a_tee_can_be_carried_and_thrown() {
    use physics::{Act, vec2};
    let local = std::net::Ipv4Addr::LOCALHOST;
    let server = Server::start(Map::default_map(), local, 0, "secret".into()).unwrap();
    let (a, _, session) = join(&server, "a");
    let mut game = physics::Game::new(session.map(), [0; 2]).unwrap();
    a.send(ToServer::PlayJoin {
        at: [300.0; 2],
        start: None,
    });
    follow(&a, &mut game, 10);
    let carry = |at, velocity| {
        let act = Act::Carry { at, velocity };
        let is_dummy = false;
        a.send(ToServer::PlayAct { is_dummy, act });
    };
    // Impossible places are not passed on.
    carry(vec2(f32::NAN, 0.0), vec2(0.0, 0.0));
    carry(vec2(700.0, 200.0), vec2(9.0, 0.0));
    let tick = game.tick;
    follow(&a, &mut game, tick + 15);
    let position = game.core(0).unwrap().position;
    assert!((720.0..900.0).contains(&position.x), "{position:?}");
}

#[test]
fn those_who_do_not_play_see_the_tees() {
    let local = std::net::Ipv4Addr::LOCALHOST;
    let server = Server::start(Map::default_map(), local, 0, "secret".into()).unwrap();
    let (a, _, a_session) = join(&server, "a");
    let (b, _, _) = join(&server, "b");
    a.send(ToServer::PlayJoin {
        at: [300.0; 2],
        start: None,
    });
    let shoot = physics::Input {
        target: [100, 0],
        ..Default::default()
    };
    for (tick, fire) in [(3, 0), (12, 1)] {
        let inputs = [physics::Input { fire, ..shoot }; 2];
        a.send(ToServer::PlayInput { tick, inputs });
    }
    let mut game = physics::Game::new(a_session.map(), [0; 2]).unwrap();
    follow(&a, &mut game, 20);
    let mut last = 0;
    let mut seen_bullet = false;
    while last < 20 {
        match next(&b).unwrap() {
            ToClient::Seen(seen) => {
                assert!(seen.tick > last);
                last = seen.tick;
                seen_bullet |= !seen.bullets.is_empty();
                assert!(seen.tees.iter().all(|t| t.id == 0));
                if last == game.tick {
                    let events = seen.events.clone();
                    assert_eq!(
                        seen,
                        physics::Seen {
                            events,
                            ..game.seen()
                        }
                    );
                }
            }
            ToClient::Step(_) | ToClient::Game { .. } => panic!("not for those who watch"),
            _ => {}
        }
    }
    assert!(seen_bullet);
    // Who plays gets the whole game instead.
    join_test(&b);
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(200) {
        assert!(!matches!(next(&b).unwrap(), ToClient::Seen(_)));
    }
}

#[test]
fn those_who_start_to_watch_do_not_see_what_is_over() {
    let local = std::net::Ipv4Addr::LOCALHOST;
    let server = Server::start(Map::default_map(), local, 0, "secret".into()).unwrap();
    let (a, _, session) = join(&server, "a");
    join_test(&a);
    let mut game = physics::Game::new(session.map(), [0; 2]).unwrap();
    // The tee has appeared, while nobody watched.
    follow(&a, &mut game, 20);
    let (b, ..) = join(&server, "b");
    loop {
        if let ToClient::Seen(seen) = next(&b).unwrap() {
            assert_eq!(seen.events, []);
            break;
        }
    }
}

#[test]
fn a_test_ends_with_the_last_player_and_can_start_again() {
    let local = std::net::Ipv4Addr::LOCALHOST;
    let server = Server::start(Map::default_map(), local, 0, "secret".into()).unwrap();
    let (a, a_id, _) = join(&server, "a");
    let (b, b_id, _) = join(&server, "b");
    assert_eq!((join_test(&a), join_test(&b)), (0, 1));
    a.send(ToServer::PlayLeave);
    let testers = |client: &Client, wanted: Players| loop {
        if let ToClient::Testers(testers) = next(client).unwrap() {
            if testers == wanted {
                return;
            }
        }
    };
    // Everybody can see who plays, also those who do not.
    testers(&a, vec![(0, a_id), (1, b_id)]);
    testers(&a, vec![(1, b_id)]);
    b.send(ToServer::PlayLeave);
    testers(&a, vec![]);
    assert_eq!(join_test(&a), 0);
}

#[test]
fn edits_get_into_a_running_test_for_everybody() {
    let local = std::net::Ipv4Addr::LOCALHOST;
    let server = Server::start(Map::default_map(), local, 0, "secret".into()).unwrap();
    let (a, a_id, mut session) = join(&server, "a");
    let mut game = physics::Game::new(session.map(), [0; 2]).unwrap();
    a.send(ToServer::PlayJoin {
        at: [300.0; 2],
        start: None,
    });
    follow(&a, &mut game, 10);
    // A new pickup is something that has to be the same as well.
    let armor = physics::tile::ENTITY_OFFSET + 6;
    paint(&mut session, &a, 3, armor);
    let (mut checks, mut changed) = (0, None);
    while checks < 3 {
        match next(&a).unwrap() {
            ToClient::Op { client, seq, .. } if client == a_id => session.acknowledge(seq),
            ToClient::GameMap { tick } => {
                assert!(tick > game.tick + 3);
                game.change_map_at(tick, physics::NextMap::read(session.confirmed()));
                changed = Some(tick);
            }
            ToClient::Step(step) => {
                game.step(&step);
                let is_new = changed.is_some_and(|tick| game.tick >= tick);
                assert_eq!(game.entities.pickups.len(), is_new as usize);
                if let Some(check) = step.check {
                    // Nobody ever has another game than the host.
                    assert_eq!(check, game.check());
                    checks += is_new as usize;
                }
            }
            ToClient::Game { state, .. } => assert!(game.load(&state)),
            _ => {}
        }
    }
}
