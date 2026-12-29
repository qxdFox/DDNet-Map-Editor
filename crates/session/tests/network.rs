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
