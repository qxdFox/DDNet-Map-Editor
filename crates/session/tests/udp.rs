//! Testing a map together over bad connections

use ddmap::{Cell, Id, Map};
use physics::{Game, Input, NextMap, playable};
use session::net::*;
use session::relay::{Relay, RelayConfig};
use session::relay_host::RelayLogin;
use session::{Op, Session};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LOCAL: Ipv4Addr = Ipv4Addr::LOCALHOST;

/// Sits between a guest and the host or relay.
#[derive(Default)]
struct Wire {
    /// Nothing arrives over TCP as long as this is set.
    frozen: AtomicBool,
    /// Nothing ever arrives over UDP.
    blocks_udp: AtomicBool,
    /// Of how many datagrams one is lost, or 0
    loses: AtomicU32,
    passed: AtomicU32,
}

fn wire(target: u16) -> (u16, Arc<Wire>) {
    let (listener, socket) = (0..50)
        .find_map(|_| {
            let listener = TcpListener::bind((LOCAL, 0)).unwrap();
            let address = listener.local_addr().unwrap();
            Some((listener, UdpSocket::bind(address).ok()?))
        })
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let wire = Arc::new(Wire::default());
    let tcp = wire.clone();
    std::thread::spawn(move || {
        for guest in listener.incoming().flatten() {
            let Ok(host) = TcpStream::connect((LOCAL, target)) else {
                continue;
            };
            let both = [&guest, &host].map(|s| {
                s.set_nodelay(true).unwrap();
                s.try_clone().unwrap()
            });
            let [guest_2, host_2] = both;
            for (from, to) in [(guest, host), (host_2, guest_2)] {
                let wire = tcp.clone();
                std::thread::spawn(move || copy(from, to, &wire));
            }
        }
    });
    let udp = wire.clone();
    std::thread::spawn(move || pass(socket, target, &udp));
    (port, wire)
}

fn copy(mut from: TcpStream, mut to: TcpStream, wire: &Wire) {
    let mut buffer = [0; 4096];
    while let Ok(size @ 1..) = from.read(&mut buffer) {
        while wire.frozen.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(2));
        }
        if to.write_all(&buffer[..size]).is_err() {
            break;
        }
    }
    let _ = to.shutdown(std::net::Shutdown::Both);
}

fn pass(socket: UdpSocket, target: u16, wire: &Arc<Wire>) {
    let socket = Arc::new(socket);
    let sides: Mutex<HashMap<SocketAddr, Arc<UdpSocket>>> = Mutex::default();
    let is_lost = |wire: &Wire| {
        let number = wire.passed.fetch_add(1, Ordering::Relaxed);
        let loses = wire.loses.load(Ordering::Relaxed);
        wire.blocks_udp.load(Ordering::Relaxed) || (loses > 0 && number % loses == 0)
    };
    let mut buffer = [0; 2048];
    loop {
        // Windows reports here that somebody is gone.
        let Ok((size, guest)) = socket.recv_from(&mut buffer) else {
            continue;
        };
        let host = sides.lock().unwrap().get(&guest).cloned();
        let host = host.unwrap_or_else(|| {
            let host = Arc::new(UdpSocket::bind((LOCAL, 0)).unwrap());
            host.connect((LOCAL, target)).unwrap();
            sides.lock().unwrap().insert(guest, host.clone());
            let (back, answers, wire) = (socket.clone(), host.clone(), wire.clone());
            std::thread::spawn(move || {
                let mut buffer = [0; 2048];
                loop {
                    match answers.recv(&mut buffer) {
                        Ok(size) if !is_lost(&wire) => {
                            let _ = back.send_to(&buffer[..size], guest);
                        }
                        _ => {}
                    }
                }
            });
            host
        });
        if !is_lost(wire) {
            let _ = host.send(&buffer[..size]);
        }
    }
}

struct Guest {
    client: Client,
    id: u32,
    session: Session,
    game: Game,
}

impl Guest {
    fn join(address: String) -> Self {
        let login = Login {
            name: "guest".into(),
            password: "secret".into(),
            host_token: None,
            udp: true,
        };
        let client = Client::connect(address, login, None, || {});
        let mut session = None;
        while session.is_none() {
            if let ToClient::Welcome {
                client: id,
                ids,
                map,
                ..
            } = next(&client)
            {
                let mut new = Session::new(*map.unwrap());
                new.go_online();
                new.set_client(ids);
                session = Some((id, new));
            }
        }
        let (id, session) = session.unwrap();
        let game = Game::new(session.map(), [0; 2]).unwrap();
        client.send(ToServer::PlayJoin {
            at: [300.0; 2],
            start: None,
        });
        Self {
            client,
            id,
            session,
            game,
        }
    }

    /// Plays everything that arrives until a tick. Every step has to come once and in order.
    fn follow(&mut self, until: i32) -> usize {
        let mut checks = 0;
        while self.game.tick < until {
            match next(&self.client) {
                ToClient::Step(step) => {
                    if step.tick <= self.game.tick {
                        continue;
                    }
                    assert_eq!(step.tick, self.game.tick + 1);
                    self.game.step(&step);
                    if let Some(check) = step.check {
                        assert_eq!(check, self.game.check(), "tick {}", step.tick);
                        checks += 1;
                    }
                }
                ToClient::Game { state, .. } => assert!(self.game.load(&state)),
                ToClient::GameMap { tick } => {
                    let map = playable(&self.session.confirmed());
                    self.game.change_map_at(tick, NextMap::read(map));
                }
                ToClient::Op { client, seq, .. } => {
                    assert_eq!(client, self.id);
                    self.session.acknowledge(seq);
                }
                _ => {}
            }
        }
        checks
    }

    /// The first datagrams can get lost. The game goes on until then, so that it is not behind later.
    fn wait_for_udp(&mut self) {
        wait("UDP works", || {
            let now = self.game.tick;
            self.follow(now + 1);
            self.client.uses_udp()
        });
    }

    fn press(&self, direction: i32) {
        let input = Input {
            direction,
            ..Default::default()
        };
        self.client.send(ToServer::PlayInput {
            tick: self.game.tick + 5,
            inputs: [input, Input::default()],
        });
    }

    fn paint_armor(&mut self) {
        let armor = Cell {
            index: physics::tile::ENTITY_OFFSET + 6,
            ..Default::default()
        };
        // The game layer of the default map
        let layer = Id(4);
        let cells = vec![(3, 0, armor)];
        self.session.edit("", Op::SetCells { layer, cells });
        for (seq, op) in self.session.take_outbox() {
            self.client.send(ToServer::Op { map: 0, seq, op });
        }
    }

    fn x(&self) -> f32 {
        self.game.core(0).unwrap().position.x
    }
}

fn next(client: &Client) -> ToClient {
    let start = Instant::now();
    loop {
        if let Some(message) = client.poll() {
            return message.expect("still connected");
        }
        assert!(start.elapsed() < Duration::from_secs(8), "nothing arrives");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn wait(what: &str, mut is_true: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is_true() {
        assert!(start.elapsed() < Duration::from_secs(8), "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Plays while TCP does not work at all and some of the datagrams are lost.
fn play_over(address: String, wire: &Wire) {
    wire.loses.store(3, Ordering::Relaxed);
    let mut guest = Guest::join(address);
    guest.follow(20);
    guest.wait_for_udp();
    let now = guest.game.tick;
    guest.follow(now + 60);
    let before = guest.x();

    wire.frozen.store(true, Ordering::Relaxed);
    let start = Instant::now();
    guest.press(1);
    let now = guest.game.tick;
    let checks = guest.follow(now + 75);
    assert!(checks >= 1);
    assert!(guest.x() > before + 20.0, "the key has arrived");
    assert!(start.elapsed() < Duration::from_secs(5));
    guest.press(0);
    let now = guest.game.tick;
    guest.follow(now + 20);
    wire.frozen.store(false, Ordering::Relaxed);

    // A change of the map comes over TCP, and the steps after it have to wait for that.
    guest.paint_armor();
    wait("the armor is there", || {
        let now = guest.game.tick;
        guest.follow(now + 1);
        !guest.game.entities.pickups.is_empty()
    });
    let now = guest.game.tick;
    assert!(guest.follow(now + 120) >= 2);
}

#[test]
fn a_game_goes_on_while_tcp_is_stuck() {
    let server = Server::start(Map::default_map(), LOCAL, 0, "secret".into()).unwrap();
    server.use_udp();
    let (port, wire) = wire(server.port());
    play_over(format!("127.0.0.1:{port}"), &wire);
}

#[test]
fn a_game_goes_on_through_the_relay_while_tcp_is_stuck() {
    let config = RelayConfig {
        address: LOCAL,
        port: 0,
        password: "relay password".into(),
        ..Default::default()
    };
    let relay = Relay::start(config, |_| {}).unwrap();
    let login = RelayLogin {
        address: format!("127.0.0.1:{}", relay.port()),
        password: "relay password".into(),
    };
    let map = Map::default_map();
    let server = Server::start_relayed(map, "secret".into(), login, || {}).unwrap();
    server.use_udp();
    let mut code = None;
    wait("a code", || {
        code = server.relay_status().and_then(|s| s.code);
        code.is_some()
    });
    let (port, wire) = wire(relay.port());
    play_over(format!("127.0.0.1:{port}/{}", code.unwrap()), &wire);
}

#[test]
fn everything_works_without_udp() {
    // Blocked on the way, and not used by the host
    for is_used in [true, false] {
        let server = Server::start(Map::default_map(), LOCAL, 0, "secret".into()).unwrap();
        if is_used {
            server.use_udp();
        }
        let (port, wire) = wire(server.port());
        wire.blocks_udp.store(true, Ordering::Relaxed);
        let mut guest = Guest::join(format!("127.0.0.1:{port}"));
        guest.follow(20);
        let before = guest.x();
        guest.press(1);
        assert!(guest.follow(110) >= 1);
        assert!(guest.x() > before + 20.0);
        assert!(!guest.client.uses_udp());
    }
}

#[test]
fn the_port_can_be_used_again_right_away() {
    let mut port = 0;
    for _ in 0..3 {
        // TCP needs a moment for that as well.
        let mut server = None;
        wait("TCP works", || {
            let map = Map::default_map();
            server = Server::start(map, LOCAL, port, "secret".into()).ok();
            server.is_some()
        });
        let server = server.unwrap();
        server.use_udp();
        port = server.port();
        let mut guest = Guest::join(format!("127.0.0.1:{port}"));
        guest.wait_for_udp();
    }
}
