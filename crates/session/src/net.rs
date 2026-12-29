//! Coop editing over TCP.
//!
//! [`Server`] owns its own copy of the map and defines the order of all operations. Everyone,
//! including the person hosting, is a [`Client`] of it. The connection is not encrypted.

use crate::Op;
use crate::session::{CLIENT_SHIFT, highest_id};
use ddmap::{Id, Map};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{
    Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError, channel, sync_channel,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const DEFAULT_PORT: u16 = 8404;
/// Has to change whenever messages or the behaviour of operations change.
const PROTOCOL: u32 = 1;
const MAX_CLIENTS: usize = 32;
/// Also counts connections that have not logged in yet.
const MAX_CONNECTIONS: usize = 48;
const MAX_HELLO: usize = 4 * 1024;
const MAX_MESSAGE: usize = 1 << 30;
const COMPRESS_FROM: usize = 512;
const QUEUE: usize = 4096;
const PING_INTERVAL: Duration = Duration::from_secs(5);
const TIMEOUT: Duration = Duration::from_secs(30);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Login {
    pub name: String,
    pub password: String,
    /// Set by the hosting editor, which already has the map.
    pub host_token: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Cursor {
    /// World position in the coordinates of the game group
    pub position: [f32; 2],
    pub layer: Option<Id>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ToServer {
    Hello { protocol: u32, login: Login },
    Op { seq: u64, op: Op },
    Cursor(Cursor),
    Ping,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ToClient {
    Welcome {
        client: u32,
        map: Option<Box<Map>>,
        peers: Vec<(u32, String)>,
    },
    Rejected(String),
    Op {
        client: u32,
        seq: u64,
        op: Op,
    },
    Cursor {
        client: u32,
        cursor: Cursor,
    },
    Joined {
        client: u32,
        name: String,
    },
    Left {
        client: u32,
    },
    Ping,
}

/// Frame: length (u32), whether the content is compressed (u8), content.
fn encode<T: Serialize>(message: &T) -> io::Result<Vec<u8>> {
    let mut content = postcard::to_stdvec(message).map_err(io::Error::other)?;
    let compress = content.len() >= COMPRESS_FROM;
    if compress {
        let mut encoder = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::fast());
        encoder.write_all(&content)?;
        content = encoder.finish()?;
    }
    let mut frame = (content.len() as u32).to_le_bytes().to_vec();
    frame.push(compress as u8);
    frame.extend(content);
    Ok(frame)
}

fn read_message<T: DeserializeOwned>(stream: &mut impl Read, limit: usize) -> io::Result<T> {
    let invalid = |text: &str| io::Error::new(io::ErrorKind::InvalidData, text);
    let mut header = [0; 5];
    stream.read_exact(&mut header)?;
    let len = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
    if len > limit {
        return Err(invalid("message is too large"));
    }
    // Grows with the data that really arrives instead of trusting the announced length.
    let mut content = vec![];
    stream.take(len as u64).read_to_end(&mut content)?;
    if content.len() != len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    if header[4] != 0 {
        let mut plain = vec![];
        flate2::read::ZlibDecoder::new(&content[..])
            .take(limit as u64 + 1)
            .read_to_end(&mut plain)?;
        if plain.len() > limit {
            return Err(invalid("message is too large"));
        }
        content = plain;
    }
    postcard::from_bytes(&content).map_err(|_| invalid("message is malformed"))
}

fn configure(stream: &TcpStream) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(TIMEOUT))
}

enum Event {
    Joined {
        client: u32,
        login: Login,
        stream: TcpStream,
    },
    Message {
        client: u32,
        message: ToServer,
    },
    Left {
        client: u32,
    },
    Stop,
}

pub struct Server {
    address: SocketAddr,
    host_token: u64,
    events: Sender<Event>,
    stopping: Arc<AtomicBool>,
}

impl Server {
    /// Starts hosting the map on the network interface with this address, which can also be
    /// `Ipv4Addr::UNSPECIFIED` for all of them. Port 0 picks a free one.
    pub fn start(map: Map, interface: Ipv4Addr, port: u16, password: String) -> io::Result<Self> {
        let listener = TcpListener::bind((interface, port))?;
        let address = listener.local_addr()?;
        let (events, receiver) = channel();
        let stopping = Arc::new(AtomicBool::new(false));
        // The standard library seeds this from the operating system's random numbers.
        let host_token = std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), address);
        let first_client = (highest_id(&map) >> CLIENT_SHIFT) as u32 + 1;
        std::thread::spawn(move || {
            Room {
                map,
                clients: HashMap::new(),
                host_token,
            }
            .run(receiver)
        });
        let accept = Accept {
            events: events.clone(),
            stopping: stopping.clone(),
            password,
            host_token,
        };
        std::thread::spawn(move || accept.run(listener, first_client));
        Ok(Self {
            address,
            host_token,
            events,
            stopping,
        })
    }

    pub fn port(&self) -> u16 {
        self.address.port()
    }

    pub fn host_token(&self) -> u64 {
        self.host_token
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Relaxed);
        let _ = self.events.send(Event::Stop);
        // Wakes up the thread that waits for connections, so it notices and frees the port.
        let _ = TcpStream::connect_timeout(
            &([127, 0, 0, 1], self.port()).into(),
            Duration::from_secs(1),
        );
    }
}

struct Accept {
    events: Sender<Event>,
    stopping: Arc<AtomicBool>,
    password: String,
    host_token: u64,
}

impl Accept {
    fn run(self, listener: TcpListener, first_client: u32) {
        let shared = Arc::new(self);
        let connections = Arc::new(AtomicUsize::new(0));
        let mut client = first_client;
        for stream in listener.incoming() {
            if shared.stopping.load(Ordering::Relaxed) {
                return;
            }
            let Ok(stream) = stream else {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            if connections.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                continue;
            }
            connections.fetch_add(1, Ordering::Relaxed);
            let (shared, connections) = (shared.clone(), connections.clone());
            std::thread::spawn(move || {
                let _ = shared.serve(client, stream);
                connections.fetch_sub(1, Ordering::Relaxed);
            });
            client += 1;
        }
    }

    fn serve(&self, client: u32, mut stream: TcpStream) -> io::Result<()> {
        configure(&stream)?;
        stream.set_read_timeout(Some(LOGIN_TIMEOUT))?;
        let ToServer::Hello { protocol, login } = read_message(&mut stream, MAX_HELLO)? else {
            return Ok(());
        };
        let is_host = login.host_token == Some(self.host_token);
        let problem = if protocol != PROTOCOL {
            Some("The host uses a different version of the editor.")
        } else if !is_host && login.password != self.password {
            // Slows down guessing.
            std::thread::sleep(Duration::from_secs(1));
            Some("Wrong password.")
        } else {
            None
        };
        if let Some(problem) = problem {
            return stream.write_all(&encode(&ToClient::Rejected(problem.into()))?);
        }
        stream.set_read_timeout(Some(TIMEOUT))?;
        let _ = self.events.send(Event::Joined {
            client,
            login,
            stream: stream.try_clone()?,
        });
        while let Ok(message) = read_message(&mut stream, MAX_MESSAGE) {
            if self
                .events
                .send(Event::Message { client, message })
                .is_err()
            {
                break;
            }
        }
        let _ = self.events.send(Event::Left { client });
        Ok(())
    }
}

struct Member {
    name: String,
    queue: SyncSender<Arc<Vec<u8>>>,
    stream: TcpStream,
}

/// The thread that owns the map. Handling one event after the other is what orders the edits.
struct Room {
    map: Map,
    clients: HashMap<u32, Member>,
    host_token: u64,
}

impl Room {
    fn run(mut self, events: Receiver<Event>) {
        for event in events {
            match event {
                Event::Joined {
                    client,
                    login,
                    stream,
                } => self.join(client, login, stream),
                Event::Message { client, message } if self.clients.contains_key(&client) => {
                    match message {
                        ToServer::Op { seq, op } => {
                            // Impossible operations are passed on as well. They have no effect
                            // anywhere, but the sender has to learn that they are done.
                            op.apply(&mut self.map);
                            self.broadcast(None, &ToClient::Op { client, seq, op });
                        }
                        ToServer::Cursor(cursor) => {
                            self.broadcast(Some(client), &ToClient::Cursor { client, cursor });
                        }
                        ToServer::Hello { .. } | ToServer::Ping => {}
                    }
                }
                Event::Message { .. } => {}
                Event::Left { client } => self.leave(client),
                Event::Stop => break,
            }
        }
        for member in self.clients.values() {
            let _ = member.stream.shutdown(Shutdown::Both);
        }
    }

    fn join(&mut self, client: u32, login: Login, mut stream: TcpStream) {
        if self.clients.len() >= MAX_CLIENTS {
            if let Ok(frame) = encode(&ToClient::Rejected("The session is full.".into())) {
                let _ = stream.write_all(&frame);
            }
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
        let name: String = login
            .name
            .chars()
            .filter(|c| !c.is_control())
            .take(24)
            .collect();
        let name = if name.trim().is_empty() {
            format!("mapper {client}")
        } else {
            name
        };
        let is_host = login.host_token == Some(self.host_token);
        let welcome = ToClient::Welcome {
            client,
            map: (!is_host).then(|| Box::new(self.map.clone())),
            peers: self
                .clients
                .iter()
                .map(|(id, m)| (*id, m.name.clone()))
                .collect(),
        };
        let (queue, frames) = sync_channel::<Arc<Vec<u8>>>(QUEUE);
        let Ok(mut writer) = stream.try_clone() else {
            return;
        };
        std::thread::spawn(move || {
            // Encoding the whole map takes a while, so it does not happen on the room's thread.
            let Ok(welcome) = encode(&welcome) else {
                return;
            };
            if writer.write_all(&welcome).is_ok() {
                write_frames(&mut writer, &frames, &ToClient::Ping, Ok);
            }
            let _ = writer.shutdown(Shutdown::Both);
        });
        self.broadcast(
            None,
            &ToClient::Joined {
                client,
                name: name.clone(),
            },
        );
        self.clients.insert(
            client,
            Member {
                name,
                queue,
                stream,
            },
        );
    }

    fn leave(&mut self, client: u32) {
        if let Some(member) = self.clients.remove(&client) {
            let _ = member.stream.shutdown(Shutdown::Both);
            self.broadcast(None, &ToClient::Left { client });
        }
    }

    fn broadcast(&mut self, except: Option<u32>, message: &ToClient) {
        let Ok(frame) = encode(message).map(Arc::new) else {
            return;
        };
        let mut lost = vec![];
        for (client, member) in &self.clients {
            if Some(*client) == except {
                continue;
            }
            match member.queue.try_send(frame.clone()) {
                Ok(()) => {}
                // Cursors are outdated soon anyway, but nobody may miss an edit.
                Err(TrySendError::Full(_)) if matches!(message, ToClient::Cursor { .. }) => {}
                Err(_) => lost.push(*client),
            }
        }
        lost.into_iter().for_each(|client| self.leave(client));
    }
}

/// Sends everything from the channel until it closes, and a ping whenever there is nothing to do.
fn write_frames<T, F: AsRef<Vec<u8>>, P: Serialize>(
    stream: &mut TcpStream,
    messages: &Receiver<T>,
    ping: &P,
    frame: impl Fn(T) -> io::Result<F>,
) {
    loop {
        let result = match messages.recv_timeout(PING_INTERVAL) {
            Ok(message) => frame(message).and_then(|f| stream.write_all(f.as_ref())),
            Err(RecvTimeoutError::Timeout) => encode(ping).and_then(|f| stream.write_all(&f)),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if result.is_err() {
            return;
        }
    }
}

/// A connection to a server. Dropping it disconnects.
pub struct Client {
    sender: Option<Sender<ToServer>>,
    receiver: Receiver<Result<ToClient, String>>,
    stream: Arc<Mutex<Option<TcpStream>>>,
}

impl Client {
    /// Connects in the background. `wake` is called whenever [`Self::poll`] has something new.
    pub fn connect(address: String, login: Login, wake: impl Fn() + Send + 'static) -> Self {
        let (sender, outgoing) = channel::<ToServer>();
        let (events, receiver) = channel();
        let shared = Arc::new(Mutex::new(None));
        let stream = shared.clone();
        std::thread::spawn(move || {
            let result = run_client(&address, login, outgoing, &shared, |message| {
                let sent = events.send(Ok(message)).is_ok();
                wake();
                sent
            });
            if let Err(e) = result {
                let _ = events.send(Err(e));
                wake();
            }
        });
        Self {
            sender: Some(sender),
            receiver,
            stream,
        }
    }

    pub fn send(&self, message: ToServer) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(message);
        }
    }

    /// The next message, or the reason why the connection has ended.
    pub fn poll(&self) -> Option<Result<ToClient, String>> {
        self.receiver.try_recv().ok()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // Closing the channel lets the writer finish what is queued and then disconnect.
        self.sender = None;
        if let Some(stream) = self.stream.lock().unwrap().take() {
            let _ = stream.shutdown(Shutdown::Read);
        }
    }
}

/// Accepts "host", "host:port", IPv4 and IPv6 addresses.
fn resolve(address: &str) -> io::Result<Vec<SocketAddr>> {
    let address = address.trim();
    if let Ok(ip) = address.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        return Ok(vec![(ip, DEFAULT_PORT).into()]);
    }
    let addresses = match address.contains(':') {
        true => address.to_socket_addrs()?.collect(),
        false => (address, DEFAULT_PORT).to_socket_addrs()?.collect(),
    };
    Ok(addresses)
}

fn run_client(
    address: &str,
    login: Login,
    outgoing: Receiver<ToServer>,
    shared: &Mutex<Option<TcpStream>>,
    deliver: impl Fn(ToClient) -> bool,
) -> Result<(), String> {
    let mut last_error = "unknown address".to_string();
    let addresses = resolve(address).map_err(|e| format!("Could not find '{address}': {e}"))?;
    let stream = addresses.iter().find_map(|a| {
        TcpStream::connect_timeout(a, LOGIN_TIMEOUT)
            .map_err(|e| last_error = e.to_string())
            .ok()
    });
    let mut stream =
        stream.ok_or_else(|| format!("Could not connect to '{address}': {last_error}"))?;

    let lost = |e: io::Error| format!("Connection lost: {e}");
    configure(&stream)
        .and_then(|_| stream.set_read_timeout(Some(TIMEOUT)))
        .map_err(lost)?;
    let hello = encode(&ToServer::Hello {
        protocol: PROTOCOL,
        login,
    })
    .map_err(lost)?;
    stream.write_all(&hello).map_err(lost)?;
    *shared.lock().unwrap() = Some(stream.try_clone().map_err(lost)?);

    let mut writer = stream.try_clone().map_err(lost)?;
    std::thread::spawn(move || {
        write_frames(&mut writer, &outgoing, &ToServer::Ping, |m| {
            encode(&m).map(Arc::new)
        });
        let _ = writer.shutdown(Shutdown::Both);
    });
    loop {
        match read_message(&mut stream, MAX_MESSAGE) {
            Ok(ToClient::Rejected(reason)) => return Err(reason),
            Ok(ToClient::Ping) => {}
            Ok(message) => {
                if !deliver(message) {
                    return Ok(());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                return Err("The session was closed.".into());
            }
            Err(e) => return Err(lost(e)),
        }
    }
}
