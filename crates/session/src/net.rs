//! Coop editing over TCP.
//!
//! [`Server`] owns its own copy of the map and defines the order of all operations. Everyone,
//! including the person hosting, is a [`Client`] of it. Connections are encrypted, see `secure.rs`.
//! They can also go through a relay, see `relay.rs`. Tests of the map use UDP as well, see `udp.rs`.

use crate::Op;
pub use crate::arena::Players;
use crate::arena::{Arena, TICK};
use crate::history::History;
use crate::relay::{self, split_invite};
use crate::relay_host::{RelayHost, RelayLogin, RelayStatus};
use crate::secure::{DatagramKeys, Exchange, Opener, Sealer, read_exactly};
use crate::session::{CLIENT_SHIFT, highest_id};
use crate::shapes::Shape;
use crate::udp::{self, Counted, FromGuest, Inputs, Lane, Merge, Post, Recent, Route};
use ddmap::{Id, Map, Tiles};
use physics::{Act, Input, SEEN_INTERVAL, Seen, Step};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{
    Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError, channel, sync_channel,
};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DEFAULT_PORT: u16 = 8404;
/// The most bytes of a name, as in DDNet, where 16 include a zero at the end
pub const NAME_BYTES: usize = 15;
/// The most bytes of a chat message, also as in DDNet
pub const CHAT_BYTES: usize = 255;
/// Has to change whenever messages or the behaviour of operations change.
const PROTOCOL: u32 = 23;
/// Has to become the same as `PROTOCOL` whenever maps or operations change, as files with the
/// history contain both.
pub(crate) const HISTORY_FORMAT: u32 = 13;
const MAX_CLIENTS: usize = 32;
/// How many can wait at the same time until the host lets them in
const MAX_WAITING: usize = 12;
/// Also counts connections that have not logged in yet.
const MAX_CONNECTIONS: usize = 48;
/// Limits of what the server accepts, before and after logging in
pub(crate) const HELLO: Limit = Limit {
    bytes: 4 * 1024,
    tiles: 0,
};
const FROM_CLIENT: Limit = Limit {
    bytes: 1 << 30,
    tiles: 1 << 28,
};
/// The same for clients, which receive the whole map
pub(crate) const FROM_SERVER: Limit = Limit {
    bytes: 1 << 30,
    tiles: 1 << 30,
};
const COMPRESS_FROM: usize = 512;
const QUEUE: usize = 4096;
/// Bigger brushes are only shown as a rectangle to the others.
const MAX_SHOWN_BRUSH: u32 = 4096;
/// How often clients measure their ping
const PING_INTERVAL: Duration = Duration::from_secs(1);
/// After how much silence the server shows that it is still there
const KEEPALIVE: Duration = Duration::from_secs(5);
const TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const LOGIN_TIMEOUT: Duration = Duration::from_secs(10);
/// After how much silence a client that has the map gives up a connection, to make a new one
pub(crate) const SILENCE: Duration = Duration::from_secs(15);
/// How long the others have to hear that the session is over, or that they were removed
const GOODBYE: Duration = Duration::from_secs(1);

const REMOVED: &str = "The host has removed you from the session.";
const DECLINED: &str = "The host did not let you in.";
const FULL: &str = "The session is full.";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Login {
    pub name: String,
    /// Only used to encrypt the connection, but never sent
    #[serde(skip)]
    pub password: String,
    /// Set by the hosting editor, which already has the map.
    pub host_token: Option<u64>,
    /// Whether to try UDP for testing the map. The host has to do the same.
    #[serde(skip)]
    pub udp: bool,
}

/// Who somebody was before the connection was lost
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Resume {
    pub client: u32,
    /// Only known to this client, so that nobody can pretend to be it
    pub token: u64,
}

/// Why a connection has ended
#[derive(Debug, Clone, PartialEq)]
pub enum Ended {
    /// Connecting again may help.
    Lost(String),
    /// The server does not want this client, or was stopped.
    Refused(String),
}

impl Ended {
    pub fn reason(&self) -> &str {
        let (Self::Lost(reason) | Self::Refused(reason)) = self;
        reason
    }
}

/// What somebody is doing with the mouse. Positions are in the coordinates of the layer's group.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Tool {
    /// The mouse is not on the map.
    Away,
    /// Choosing tiles from the tileset
    Pick,
    /// The brush follows the mouse.
    Brush,
    /// Selecting tiles for the brush, from this position to the mouse
    Grab([f32; 2], Shape),
    /// Filling an area, from this position to the mouse
    Fill([f32; 2], Shape),
    /// Editing quads
    Quads,
    /// Testing the map, where the position is that of the tee
    Play,
    /// The same, while looking around with the free camera
    Spectate,
}

impl Tool {
    /// Whether somebody tests the map
    pub fn is_test(self) -> bool {
        matches!(self, Self::Play | Self::Spectate)
    }
}

/// Which part of the map somebody sees
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub position: [f32; 2],
    /// Moves everything without affecting parallax
    pub shift: [f32; 2],
    pub zoom: f32,
    /// Whose view this one follows
    pub following: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Cursor {
    /// World position in the coordinates of the game group
    pub position: [f32; 2],
    /// The same in the coordinates of the group of the selected layer, which can move differently
    pub target: [f32; 2],
    pub layer: Option<Id>,
    pub tool: Tool,
    /// Whether the chat is open to write something
    pub is_typing: bool,
    /// Whether the dummy is the one that is played, while testing
    pub on_dummy: bool,
    pub view: View,
}

impl Cursor {
    fn is_valid(&self) -> bool {
        let from = match self.tool {
            Tool::Grab(from, _) | Tool::Fill(from, _) => from,
            _ => [0.0; 2],
        };
        let View {
            position, shift, ..
        } = &self.view;
        let numbers = self.position.iter().chain(&self.target).chain(&from);
        let mut numbers = numbers.chain(position).chain(shift);
        numbers.all(|v| v.is_finite() && v.abs() < 1e8) && (0.01..1e4).contains(&self.view.zoom)
    }
}

/// The brush somebody holds
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Held {
    /// In tiles
    pub size: [u32; 2],
    /// Missing if there are too many
    pub tiles: Option<Tiles>,
}

impl Held {
    pub fn new(tiles: &Tiles) -> Self {
        let small = tiles.count() <= MAX_SHOWN_BRUSH as usize;
        Self {
            size: [tiles.width, tiles.height],
            tiles: small.then(|| tiles.clone()),
        }
    }

    fn is_valid(&self) -> bool {
        let [width, height] = self.size;
        let limit = 1..=ddmap::MAX_LAYER_DIMENSION;
        let tiles_fit = self.tiles.as_ref().is_none_or(|t| {
            [t.width, t.height] == self.size
                && width
                    .checked_mul(height)
                    .is_some_and(|n| n <= MAX_SHOWN_BRUSH && n as usize == t.count())
        });
        limit.contains(&width) && limit.contains(&height) && tiles_fit
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerInfo {
    pub client: u32,
    pub name: String,
    pub cursor: Option<Cursor>,
    pub held: Option<Held>,
    pub can_edit: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ToServer {
    Hello {
        login: Login,
    },
    Op {
        /// The number of the shared map, as the host can share another one meanwhile
        map: u32,
        seq: u64,
        op: Op,
    },
    /// With the time on the sender's clock in milliseconds
    Cursor {
        time: u32,
        cursor: Cursor,
    },
    Held(Option<Held>),
    /// `latency` is the result of the previous ping in milliseconds.
    Ping {
        time: u32,
        latency: Option<u32>,
    },
    /// Instead of `Hello` after the connection was lost
    Resume {
        login: Login,
        resume: Resume,
    },
    Chat(String),
    /// Takes part in the test of the map. The first place is for maps without a spawn point, and
    /// the other one is where the tee starts instead of a spawn point.
    PlayJoin {
        at: [f32; 2],
        start: Option<[f32; 2]>,
    },
    PlayLeave,
    /// What the player and the dummy do from this tick on
    PlayInput {
        tick: i32,
        inputs: [Input; 2],
    },
    PlayAct {
        is_dummy: bool,
        act: Act,
    },
    /// The game has become different here.
    PlayLost,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ToClient {
    Welcome {
        client: u32,
        /// For [`Resume`]
        token: u64,
        /// The last edit from before the connection was lost that is part of the map
        applied: u64,
        /// Otherwise this client can only watch.
        can_edit: bool,
        /// Missing for the host, who already has it
        map: Option<Box<Map>>,
        /// Counts how often the host has shared another map
        number: u32,
        /// For [`Session::set_client`](crate::Session::set_client)
        ids: u32,
        /// How many can be in the session, or 0 if that is not known
        places: u32,
        peers: Vec<PeerInfo>,
    },
    /// The host shares another map from here on. The fields are those of the welcome.
    NewMap {
        number: u32,
        ids: u32,
        map: Option<Box<Map>>,
    },
    Rejected(String),
    Op {
        client: u32,
        seq: u64,
        op: Op,
    },
    Cursor {
        client: u32,
        time: u32,
        cursor: Cursor,
    },
    Held {
        client: u32,
        held: Option<Held>,
    },
    /// Time in milliseconds a message of this client needs to the server and back
    Latency {
        client: u32,
        millis: u32,
    },
    Joined {
        client: u32,
        name: String,
        can_edit: bool,
    },
    Left {
        client: u32,
    },
    /// Only shows that the server is still there
    Ping,
    /// The answer to a ping, with the time it was sent
    Pong(u32),
    /// The session is over.
    Closed,
    /// The host has decided whether somebody can edit, which can also be the receiver.
    Access {
        client: u32,
        can_edit: bool,
    },
    /// An edit was not accepted, as this client can only watch.
    Denied {
        seq: u64,
    },
    /// The session is locked. The welcome follows once the host lets this client in.
    Waiting,
    /// For the host: everybody who waits to be let in, with their names
    Requests(Vec<(u32, String)>),
    /// Also sent back to who wrote it
    Chat {
        client: u32,
        text: String,
    },
    /// The game of those who test the map, see [`physics::Game::save`]
    Game {
        place: u8,
        state: Vec<u8>,
    },
    /// What happens in the next tick of that game
    Step(Step),
    /// What somebody in the game will do from this tick on, so that the others can predict it
    Early {
        place: u8,
        tick: i32,
        inputs: [Input; 2],
    },
    /// The map as it is after all edits before this message gets into the game in this tick.
    GameMap {
        tick: i32,
    },
    /// Who tests the map, for everybody
    Testers(Players),
    /// What those see of the test who do not take part
    Seen(Seen),
}

impl ToClient {
    /// Whether this is replaced by a newer message soon anyway
    fn is_optional(&self) -> bool {
        matches!(
            self,
            Self::Cursor { .. } | Self::Latency { .. } | Self::Seen(_) | Self::Early { .. }
        )
    }

    fn is_valid(&self) -> bool {
        match self {
            Self::Cursor { cursor, .. } => cursor.is_valid(),
            Self::Seen(seen) => seen.is_valid(),
            Self::Early { place, .. } => *place < 64,
            Self::Testers(testers) => testers.iter().all(|(p, _)| *p < 64),
            Self::Held { held, .. } => held.as_ref().is_none_or(Held::is_valid),
            Self::Welcome { peers, .. } => peers.iter().all(|p| {
                p.cursor.as_ref().is_none_or(Cursor::is_valid)
                    && p.held.as_ref().is_none_or(Held::is_valid)
            }),
            _ => true,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Limit {
    pub bytes: usize,
    /// They are stored in a compact way, so few bytes can be many tiles.
    tiles: usize,
}

/// Whether the content is compressed (u8), content.
pub(crate) fn encode<T: Serialize>(message: &T) -> io::Result<Vec<u8>> {
    let content = postcard::to_stdvec(message).map_err(io::Error::other)?;
    let compress = content.len() >= COMPRESS_FROM;
    let mut encoded = vec![compress as u8];
    if compress {
        let level = flate2::Compression::fast();
        let mut encoder = flate2::write::ZlibEncoder::new(encoded, level);
        encoder.write_all(&content)?;
        encoded = encoder.finish()?;
    } else {
        encoded.extend(content);
    }
    Ok(encoded)
}

fn invalid(text: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, text)
}

pub(crate) fn read_message<T: DeserializeOwned>(
    stream: &mut impl Read,
    opener: &mut Opener,
    limit: Limit,
) -> io::Result<T> {
    decode(opener.open(stream, limit.bytes)?, limit)
}

/// The opposite of [`encode`]
pub(crate) fn decode<T: DeserializeOwned>(mut content: Vec<u8>, limit: Limit) -> io::Result<T> {
    let compressed = *content.first().ok_or_else(|| invalid("message is empty"))? != 0;
    let mut content = &content.split_off(1)[..];
    let mut plain = vec![];
    if compressed {
        flate2::read::ZlibDecoder::new(content)
            .take(limit.bytes as u64 + 1)
            .read_to_end(&mut plain)?;
        if plain.len() > limit.bytes {
            return Err(invalid("message is too large"));
        }
        content = &plain;
    }
    ddmap::runs::with_limit(limit.tiles, || postcard::from_bytes(content))
        .map_err(|_| invalid("message is malformed"))
}

/// The first message of each side is not encrypted. It has the same form as in the versions before
/// there was encryption, so that both sides understand that they do not fit together:
/// length (u32), 0 (u8), content.
pub(crate) fn send_plain<T: Serialize>(stream: &mut TcpStream, message: &T) -> io::Result<()> {
    let content = postcard::to_stdvec(message).map_err(io::Error::other)?;
    let mut frame = (content.len() as u32).to_le_bytes().to_vec();
    frame.push(0);
    frame.extend(content);
    stream.write_all(&frame)
}

pub(crate) fn read_plain(stream: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut header = [0; 5];
    stream.read_exact(&mut header)?;
    let size = u32::from_le_bytes(header[..4].try_into().unwrap()) as usize;
    read_exactly(stream, size, HELLO.bytes)
}

/// What starts a connection. Everything up to the key looks like the login of old versions.
type Opening = (u32, u32, String, String, Option<u64>, Vec<u8>);

/// The answer to it, in which `Rejected` is the same as in [`ToClient`]
#[derive(Serialize, Deserialize)]
enum Answer {
    Key(Vec<u8>),
    Rejected(String),
}

pub(crate) fn configure(stream: &TcpStream) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(TIMEOUT))
}

/// Where a connection comes from, for recognizing somebody who joins again
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Origin {
    Address(IpAddr),
    /// A number from the relay, which does not tell the address
    Relayed(u64),
}

enum Event {
    Joined {
        client: u32,
        origin: Origin,
        login: Login,
        resume: Option<Resume>,
        stream: TcpStream,
        sealer: Sealer,
        lane: Option<Arc<Lane>>,
    },
    /// Over UDP
    Inputs {
        client: u32,
        joins: u32,
        first: u32,
        inputs: Vec<(i32, [Input; 2])>,
    },
    Message {
        client: u32,
        message: ToServer,
    },
    Left {
        client: u32,
    },
    /// The next tick of the test is due.
    Tick,
    /// From the host, like all of the following
    SetAccess {
        client: u32,
        can_edit: bool,
    },
    SetGuestAccess(bool),
    Remove {
        client: u32,
    },
    ForgetRemoved,
    NewMap {
        map: Map,
        history: Arc<Mutex<History>>,
    },
    Lock(bool),
    /// Lets somebody in who waits, or not
    Answer {
        client: u32,
        accept: bool,
    },
    Stop,
}

/// The lowest number of a client that has not made anything in the map yet
fn first_client(map: &Map) -> u32 {
    (highest_id(map) >> CLIENT_SHIFT) as u32 + 1
}

/// The standard library seeds this from the operating system's random numbers.
pub(crate) fn random_token() -> u64 {
    std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), 0)
}

pub struct Server {
    address: SocketAddr,
    host_token: u64,
    events: Sender<Event>,
    stopping: Arc<AtomicBool>,
    room: Option<JoinHandle<()>>,
    history: Arc<Mutex<History>>,
    next_client: Arc<AtomicU32>,
    /// Goes last, as the others hear about the end of the session through it.
    places: Arc<AtomicU32>,
    relay: Option<RelayHost>,
    udp: Arc<OnceLock<Arc<Post>>>,
}

impl Server {
    /// Starts hosting the map on the network interface with this address, which can also be
    /// `Ipv4Addr::UNSPECIFIED` for all of them. Port 0 picks a free one.
    pub fn start(map: Map, interface: Ipv4Addr, port: u16, password: String) -> io::Result<Self> {
        Ok(Self::open(map, TcpListener::bind((interface, port))?, password)?.0)
    }

    /// Hosts the map through a relay. Only this computer can connect directly. `wake` is called
    /// whenever [`Self::relay_status`] changes.
    pub fn start_relayed(
        map: Map,
        password: String,
        login: RelayLogin,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<Self> {
        // Otherwise the relay could pretend to be the host.
        if password.is_empty() {
            return Err(invalid("a password is needed"));
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let (mut server, accept) = Self::open(map, listener, password)?;
        // The relay has a limit as well.
        server.places.store(0, Ordering::Relaxed);
        server.relay = Some(RelayHost::start(login, accept, wake));
        Ok(server)
    }

    fn open(map: Map, listener: TcpListener, password: String) -> io::Result<(Self, Arc<Accept>)> {
        let address = listener.local_addr()?;
        let (events, receiver) = channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let host_token = random_token();
        let next_client = Arc::new(AtomicU32::new(first_client(&map)));
        let ids = next_client.clone();
        let places = Arc::new(AtomicU32::new(MAX_CLIENTS as u32));
        let room_places = places.clone();
        let history = Arc::new(Mutex::new(History::new(map.clone())));
        let recorded = history.clone();
        let ticks = events.clone();
        let room = std::thread::spawn(move || {
            Room {
                map,
                number: 0,
                ids,
                places: room_places,
                history: recorded,
                clients: HashMap::new(),
                departed: HashMap::new(),
                guests_can_edit: true,
                watching: HashSet::new(),
                removed: HashSet::new(),
                locked: false,
                waiting: BTreeMap::new(),
                host_token,
                arena: None,
                recent: Recent::default(),
                ticks,
            }
            .run(receiver)
        });
        let accept = Arc::new(Accept {
            events: events.clone(),
            stopping: stopping.clone(),
            password,
            connections: AtomicUsize::new(0),
            next_client: next_client.clone(),
            places: places.clone(),
            udp: Arc::default(),
        });
        let udp = accept.udp.clone();
        let accepting = accept.clone();
        std::thread::spawn(move || accepting.run(listener));
        let server = Self {
            address,
            host_token,
            events,
            stopping,
            room: Some(room),
            history,
            next_client,
            places,
            relay: None,
            udp,
        };
        Ok((server, accept))
    }

    /// Also uses UDP for testing the map from now on, on the port with the same number. Who cannot
    /// be reached that way does not notice it.
    pub fn use_udp(&self) {
        let address = match self.relay {
            Some(_) => (Ipv4Addr::UNSPECIFIED, 0).into(),
            None => self.address,
        };
        self.udp.get_or_init(|| Post::open(address));
    }

    /// Everything that has happened, which stays when the server is gone
    pub fn history(&self) -> Arc<Mutex<History>> {
        self.history.clone()
    }

    /// Shares another map from now on. Everybody stays in the session and gets it, except for the
    /// host. It starts a new history.
    pub fn change_map(&mut self, map: Map) {
        let first = first_client(&map);
        self.next_client.fetch_max(first, Ordering::Relaxed);
        self.history = Arc::new(Mutex::new(History::new(map.clone())));
        let history = self.history.clone();
        let _ = self.events.send(Event::NewMap { map, history });
    }

    /// If the map is hosted through a relay
    pub fn relay_status(&self) -> Option<RelayStatus> {
        self.relay.as_ref().map(RelayHost::status)
    }

    /// How many can be in the session together with the host, or 0 if that is not known
    pub fn places(&self) -> u32 {
        self.places.load(Ordering::Relaxed)
    }

    pub fn port(&self) -> u16 {
        self.address.port()
    }

    pub fn host_token(&self) -> u64 {
        self.host_token
    }

    /// Lets somebody edit, or only watch. The latter also applies when they join again.
    pub fn set_access(&self, client: u32, can_edit: bool) {
        let _ = self.events.send(Event::SetAccess { client, can_edit });
    }

    /// Whether those who join from now on can edit, which they can by default
    pub fn set_guest_access(&self, can_edit: bool) {
        let _ = self.events.send(Event::SetGuestAccess(can_edit));
    }

    /// Ends somebody's connection and lets nobody join from their address any more.
    pub fn remove(&self, client: u32) {
        let _ = self.events.send(Event::Remove { client });
    }

    /// Lets those who were removed join again.
    pub fn forget_removed(&self) {
        let _ = self.events.send(Event::ForgetRemoved);
    }

    /// While it is locked, those who are new have to wait for [`Self::answer`]. Unlocking lets in
    /// everybody who waits.
    pub fn set_locked(&self, locked: bool) {
        let _ = self.events.send(Event::Lock(locked));
    }

    /// Lets somebody in who waits, or declines. The latter is like [`Self::remove`].
    pub fn answer(&self, client: u32, accept: bool) {
        let _ = self.events.send(Event::Answer { client, accept });
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Relaxed);
        let _ = self.events.send(Event::Stop);
        if let Some(post) = self.udp.get() {
            post.stop();
        }
        // Wakes up the thread that waits for connections, so it notices and frees the port.
        let _ = TcpStream::connect_timeout(
            &([127, 0, 0, 1], self.port()).into(),
            Duration::from_secs(1),
        );
        // The program may end right after this.
        if let Some(room) = self.room.take() {
            let _ = room.join();
        }
    }
}

pub(crate) struct Accept {
    events: Sender<Event>,
    stopping: Arc<AtomicBool>,
    password: String,
    connections: AtomicUsize,
    next_client: Arc<AtomicU32>,
    places: Arc<AtomicU32>,
    udp: Arc<OnceLock<Arc<Post>>>,
}

/// How a guest is reached over UDP
#[derive(Clone, Copy)]
pub(crate) enum Way {
    None,
    Direct(IpAddr),
    /// With the number that the relay knows this guest by
    Relay(u64, SocketAddr),
}

impl Accept {
    /// The UDP connection of a guest who has logged in
    fn open_lane(&self, client: u32, way: Way, keys: DatagramKeys) -> Option<Arc<Lane>> {
        let post = self.udp.get()?;
        let route = match way {
            Way::None => return None,
            Way::Direct(from) => Route {
                id: keys.id,
                from,
                peer: None,
            },
            Way::Relay(id, relay) => Route {
                id,
                from: relay.ip(),
                peer: Some(relay),
            },
        };
        // The relay has to know where the host is.
        let hello = postcard::to_stdvec(&udp::FromHost::Hello).ok()?;
        let greets = route.peer.is_some();
        let greeting = greets.then(|| Box::new(move || hello.clone()) as Box<_>);
        let events = self.events.clone();
        let receive = move |lane: &Lane, content: &[u8]| match postcard::from_bytes(content) {
            Ok(FromGuest::Ping(time)) => lane.send(&udp::FromHost::Pong(time)),
            Ok(FromGuest::Inputs {
                joins,
                first,
                inputs,
            }) => {
                let _ = events.send(Event::Inputs {
                    client,
                    joins,
                    first,
                    inputs,
                });
            }
            Err(_) => {}
        };
        Some(post.add(route, keys, greeting, receive))
    }

    /// Tells how many guests the relay lets in, if it says so. The host is not one of them.
    pub fn set_max_guests(&self, guests: Option<u32>) {
        let places = guests.map_or(0, |n| n.saturating_add(1).min(MAX_CLIENTS as u32));
        self.places.store(places, Ordering::Relaxed);
    }

    fn run(self: Arc<Self>, listener: TcpListener) {
        for stream in listener.incoming() {
            if self.stopping.load(Ordering::Relaxed) {
                return;
            }
            let Ok(stream) = stream else {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            let address = stream.peer_addr().map(|a| a.ip());
            let address = address.unwrap_or(Ipv4Addr::UNSPECIFIED.into());
            let origin = Origin::Address(address);
            let way = Way::Direct(address);
            let shared = self.clone();
            std::thread::spawn(move || shared.admit(stream, origin, way));
        }
    }

    /// Lets somebody log in and receives their messages until they leave.
    pub(crate) fn admit(&self, stream: TcpStream, origin: Origin, way: Way) {
        if self.connections.fetch_add(1, Ordering::Relaxed) < MAX_CONNECTIONS {
            let client = self.next_client.fetch_add(1, Ordering::Relaxed);
            let _ = self.serve(client, stream, origin, way);
        }
        self.connections.fetch_sub(1, Ordering::Relaxed);
    }

    fn serve(
        &self,
        client: u32,
        mut stream: TcpStream,
        origin: Origin,
        way: Way,
    ) -> io::Result<()> {
        configure(&stream)?;
        stream.set_read_timeout(Some(LOGIN_TIMEOUT))?;
        let opening = read_plain(&mut stream)?;
        let version = postcard::take_from_bytes::<(u32, u32)>(&opening);
        if version.is_ok_and(|((_, protocol), _)| protocol != PROTOCOL) {
            let problem = "The host uses a different version of the editor.";
            send_plain(&mut stream, &Answer::Rejected(problem.into()))?;
            return wait_for_end(stream);
        }
        let opening = postcard::from_bytes::<Opening>(&opening);
        let theirs = opening.map_err(|_| invalid("message is malformed"))?.5;
        let (exchange, own) = Exchange::start(&self.password, true);
        send_plain(&mut stream, &Answer::Key(own))?;
        let (mut sealer, mut opener, keys) = exchange.finish_with_datagrams(&theirs, PROTOCOL)?;
        let (login, resume) = match read_message(&mut stream, &mut opener, HELLO) {
            Ok(ToServer::Hello { login }) => (login, None),
            Ok(ToServer::Resume { login, resume }) => (login, Some(resume)),
            Err(e) if opener.is_unproven() && e.kind() == io::ErrorKind::Other => {
                // Slows down guessing. They cannot decrypt the answer either, which tells them.
                std::thread::sleep(Duration::from_secs(1));
                return reject(stream, &mut sealer, "Wrong password.");
            }
            _ => return Ok(()),
        };
        stream.set_read_timeout(Some(TIMEOUT))?;
        let copy = stream.try_clone()?;
        // The host itself is on the same computer.
        let way = if login.host_token.is_some() {
            Way::None
        } else {
            way
        };
        let lane = self.open_lane(client, way, keys);
        let _ = self.events.send(Event::Joined {
            client,
            origin,
            login,
            resume,
            stream: copy,
            sealer,
            lane: lane.clone(),
        });
        while let Ok(message) = read_message(&mut stream, &mut opener, FROM_CLIENT) {
            if self
                .events
                .send(Event::Message { client, message })
                .is_err()
            {
                break;
            }
        }
        let _ = self.events.send(Event::Left { client });
        if let (Some(post), Some(lane)) = (self.udp.get(), lane) {
            post.remove(&lane);
        }
        Ok(())
    }
}

/// Tells somebody why they cannot join.
fn reject(mut stream: TcpStream, sealer: &mut Sealer, problem: &str) -> io::Result<()> {
    let message = encode(&ToClient::Rejected(problem.into()))?;
    stream.write_all(&sealer.seal(&message))?;
    wait_for_end(stream)
}

/// Closes a connection after the last message was sent.
pub(crate) fn wait_for_end(mut stream: TcpStream) -> io::Result<()> {
    stream.shutdown(Shutdown::Write)?;
    // Closing the connection while something is unread would discard the message on its way, so
    // this waits a moment for the other side to close it.
    let end = Instant::now() + Duration::from_secs(3);
    let mut unread = [0; 1024];
    while Instant::now() < end {
        stream.set_read_timeout(Some(Duration::from_secs(1)))?;
        if stream.read(&mut unread)? == 0 {
            break;
        }
    }
    Ok(())
}

/// What is sent to a client
enum Frame {
    Encoded(Arc<Vec<u8>>),
    /// A message with the map, which takes a while to encode, so that this does not happen on the
    /// room's thread.
    Welcome(Box<ToClient>),
}

/// Somebody who has logged in, but is not part of the session yet
struct Guest {
    name: String,
    origin: Origin,
    ready: Arc<AtomicBool>,
    queue: SyncSender<Frame>,
    stream: TcpStream,
    lane: Option<Arc<Lane>>,
}

impl Guest {
    fn send(&self, message: &ToClient) {
        if let Ok(frame) = encode(message) {
            let _ = self.queue.try_send(Frame::Encoded(Arc::new(frame)));
        }
    }

    /// Ends the connection with a last message.
    fn refuse(self, reason: &str) {
        self.send(&ToClient::Rejected(reason.into()));
        close_later(self.queue, self.stream);
    }
}

/// Closes a connection when everything is sent. They normally do it themselves when they get
/// the last message.
fn close_later(queue: SyncSender<Frame>, stream: TcpStream) {
    drop(queue);
    std::thread::spawn(move || {
        std::thread::sleep(GOODBYE);
        let _ = stream.shutdown(Shutdown::Both);
    });
}

struct Member {
    name: String,
    cursor: Option<Cursor>,
    held: Option<Held>,
    /// Has received the map. Before that, optional messages would only pile up.
    ready: Arc<AtomicBool>,
    queue: SyncSender<Frame>,
    stream: TcpStream,
    token: u64,
    /// Number of the last edit that has arrived
    applied: u64,
    can_edit: bool,
    is_host: bool,
    origin: Origin,
    /// Milliseconds a message needs there and back
    latency: u32,
    lane: Option<Arc<Lane>>,
    inputs: Counted,
    /// How many messages were sent for which [`udp::changes_game`] is true
    changes: u32,
}

impl Member {
    /// The UDP connection, if it works at the moment
    fn lane(&self) -> Option<&Lane> {
        self.lane.as_deref().filter(|l| l.works())
    }
}

/// Somebody who has left, but may come back
struct Departed {
    token: u64,
    applied: u64,
    can_edit: bool,
}

/// The thread that owns the map. Handling one event after the other is what orders the edits.
struct Room {
    map: Map,
    number: u32,
    /// The next number of a client, which are also used for the ids of what they make
    ids: Arc<AtomicU32>,
    /// See [`ToClient::Welcome`]
    places: Arc<AtomicU32>,
    history: Arc<Mutex<History>>,
    clients: HashMap<u32, Member>,
    departed: HashMap<u32, Departed>,
    guests_can_edit: bool,
    /// Where those come from who can only watch, even if they join as somebody new
    watching: HashSet<Origin>,
    /// Where those come from who may not join any more
    removed: HashSet<Origin>,
    /// Those who are new have to wait until the host lets them in.
    locked: bool,
    waiting: BTreeMap<u32, Guest>,
    host_token: u64,
    /// The game, while somebody tests the map
    arena: Option<Arena>,
    /// Its last steps
    recent: Recent,
    ticks: Sender<Event>,
}

/// Sends a tick again and again until nobody plays any more.
fn keep_time(running: Weak<()>, events: Sender<Event>) {
    let mut next = Instant::now();
    while running.strong_count() > 0 {
        next = (next + TICK).max(Instant::now());
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
        if events.send(Event::Tick).is_err() {
            return;
        }
    }
}

impl Room {
    fn run(mut self, events: Receiver<Event>) {
        for event in &events {
            match event {
                Event::Joined {
                    client,
                    origin,
                    login,
                    resume,
                    stream,
                    sealer,
                    lane,
                } => self.join((client, origin), login, resume, (stream, sealer, lane)),
                Event::Inputs {
                    client,
                    joins,
                    first,
                    inputs,
                } => {
                    let member = self.clients.get_mut(&client);
                    let new = member.map(|m| m.inputs.new_ones(joins, first, inputs));
                    for (tick, inputs) in new.into_iter().flatten() {
                        self.play_input(client, tick, inputs);
                    }
                }
                Event::Message { client, message } if self.clients.contains_key(&client) => {
                    match message {
                        // Edits of the map from before have nothing to do with this one.
                        ToServer::Op { map, .. } if map != self.number => {}
                        ToServer::Op { seq, op, .. } => {
                            let Some(member) = self.clients.get_mut(&client) else {
                                continue;
                            };
                            member.applied = seq;
                            if !member.can_edit {
                                self.send(client, &ToClient::Denied { seq });
                                continue;
                            }
                            // Impossible operations are passed on as well. They have no effect
                            // anywhere, but the sender has to learn that they are done.
                            let time = SystemTime::now().duration_since(UNIX_EPOCH);
                            let time = time.unwrap_or_default().as_millis() as u64;
                            let mut history = self.history.lock().unwrap();
                            history.record(&mut self.map, client, time, &op);
                            drop(history);
                            self.broadcast(None, &ToClient::Op { client, seq, op });
                            if let Some(arena) = &mut self.arena {
                                arena.map_changed();
                            }
                        }
                        ToServer::Cursor { time, cursor } if cursor.is_valid() => {
                            if let Some(member) = self.clients.get_mut(&client) {
                                member.cursor = Some(cursor);
                            }
                            let message = ToClient::Cursor {
                                client,
                                time,
                                cursor,
                            };
                            self.broadcast(Some(client), &message);
                        }
                        ToServer::Held(held) if held.as_ref().is_none_or(Held::is_valid) => {
                            if let Some(member) = self.clients.get_mut(&client) {
                                member.held.clone_from(&held);
                            }
                            self.broadcast(Some(client), &ToClient::Held { client, held });
                        }
                        ToServer::Ping { time, latency } => {
                            self.send(client, &ToClient::Pong(time));
                            if let Some(millis) = latency {
                                if let Some(member) = self.clients.get_mut(&client) {
                                    member.latency = millis;
                                }
                                self.broadcast(Some(client), &ToClient::Latency { client, millis });
                            }
                        }
                        ToServer::Chat(text) => {
                            if let Some(text) = clean_chat(&text) {
                                self.broadcast(None, &ToClient::Chat { client, text });
                            }
                        }
                        ToServer::PlayJoin { at, start } => {
                            if let Some(member) = self.clients.get_mut(&client) {
                                member.inputs.join();
                            }
                            self.join_test(client, at, start);
                        }
                        ToServer::PlayLeave => self.leave_test(client),
                        ToServer::PlayInput { tick, inputs } => {
                            let member = self.clients.get_mut(&client);
                            if member.is_some_and(|m| m.inputs.is_new()) {
                                self.play_input(client, tick, inputs);
                            }
                        }
                        ToServer::PlayAct { is_dummy, act } => {
                            if let Some(arena) = &mut self.arena {
                                arena.act(client, is_dummy, act);
                            }
                        }
                        ToServer::PlayLost => self.send_game(client),
                        ToServer::Hello { .. }
                        | ToServer::Resume { .. }
                        | ToServer::Cursor { .. }
                        | ToServer::Held(_) => {}
                    }
                }
                Event::Message { .. } => {}
                Event::Left { client } => self.leave(client),
                Event::Tick => self.play(),
                Event::SetAccess { client, can_edit } => self.set_access(client, can_edit),
                Event::SetGuestAccess(can_edit) => self.guests_can_edit = can_edit,
                Event::Remove { client } => self.remove(client),
                Event::ForgetRemoved => self.removed.clear(),
                Event::NewMap { map, history } => self.change_map(map, history),
                Event::Lock(locked) => {
                    self.locked = locked;
                    if !locked {
                        for (client, guest) in std::mem::take(&mut self.waiting) {
                            self.admit(client, guest, false, None);
                        }
                        self.send_requests();
                    }
                }
                Event::Answer { client, accept } => {
                    if let Some(guest) = self.waiting.remove(&client) {
                        if accept {
                            self.admit(client, guest, false, None);
                        } else {
                            self.removed.insert(guest.origin);
                            guest.refuse(DECLINED);
                        }
                        self.send_requests();
                    }
                }
                Event::Stop => break,
            }
        }
        self.say_goodbye(&events);
    }

    /// Tells everybody that the session is over, so that they do not try to come back. They
    /// close the connection then, which shows that it has arrived.
    fn say_goodbye(mut self, events: &Receiver<Event>) {
        self.broadcast(None, &ToClient::Closed);
        let end = Instant::now() + GOODBYE;
        let mut streams = HashMap::new();
        // Without the queues, the writers stop when everything is sent.
        for (client, member) in self.clients {
            streams.insert(client, member.stream);
        }
        for (client, guest) in self.waiting {
            guest.send(&ToClient::Closed);
            streams.insert(client, guest.stream);
        }
        while !streams.is_empty() {
            match events.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Event::Left { client }) => drop(streams.remove(&client)),
                Ok(_) if Instant::now() < end => {}
                _ => break,
            }
        }
        for stream in streams.values() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn join(
        &mut self,
        (client, origin): (u32, Origin),
        login: Login,
        resume: Option<Resume>,
        (stream, mut sealer, lane): (TcpStream, Sealer, Option<Arc<Lane>>),
    ) {
        let is_host = login.host_token == Some(self.host_token);
        // The client number from before the connection was lost
        let mut previous = None;
        if let Some(old) = resume {
            // The end of the old connection may not have been noticed yet. Nothing that still
            // arrives through it counts from now on.
            let is_same = |m: &Member| m.token == old.token;
            if self.clients.get(&old.client).is_some_and(is_same) {
                self.leave(old.client);
            }
            let departed = self.departed.get(&old.client);
            let known = departed.filter(|d| d.token == old.token);
            previous = known.map(|_| old.client);
        }
        let waits = self.locked && !is_host && previous.is_none();
        let problem = if self.clients.len() >= MAX_CLIENTS {
            Some(FULL)
        } else if previous.is_none() && !is_host && self.removed.contains(&origin) {
            Some(REMOVED)
        } else if previous.is_none() && resume.is_some() {
            Some("The host has started a new session.")
        } else if waits && self.waiting.len() >= MAX_WAITING {
            Some("Too many people wait to be let in.")
        } else {
            None
        };
        if let Some(problem) = problem {
            std::thread::spawn(move || reject(stream, &mut sealer, problem));
            return;
        }
        let name = shown_name(&login.name, client);
        let (queue, frames) = sync_channel::<Frame>(QUEUE);
        let Ok(mut writer) = stream.try_clone() else {
            return;
        };
        let ready = Arc::new(AtomicBool::new(false));
        let is_ready = ready.clone();
        std::thread::spawn(move || {
            let result = write_frames(&mut writer, &mut sealer, &frames, &is_ready);
            // Closing it for both directions could discard what is still on its way.
            let _ = writer.shutdown(match result {
                Ok(()) => Shutdown::Write,
                Err(_) => Shutdown::Both,
            });
        });
        let guest = Guest {
            name,
            origin,
            ready,
            queue,
            stream,
            lane,
        };
        if waits {
            guest.send(&ToClient::Waiting);
            self.waiting.insert(client, guest);
        } else {
            self.admit(client, guest, is_host, previous);
        }
        if waits || is_host {
            self.send_requests();
        }
    }

    /// Makes somebody part of the session. `previous` is their number from before the connection
    /// was lost.
    fn admit(&mut self, client: u32, guest: Guest, is_host: bool, previous: Option<u32>) {
        if self.clients.len() >= MAX_CLIENTS {
            return guest.refuse(FULL);
        }
        let Guest {
            name,
            origin,
            ready,
            queue,
            stream,
            lane,
        } = guest;
        let known = previous.and_then(|p| self.departed.get(&p));
        let applied = known.map_or(0, |d| d.applied);
        let by_default = self.guests_can_edit && !self.watching.contains(&origin);
        let can_edit = is_host || known.map_or(by_default, |d| d.can_edit);
        let token = random_token();
        let mut history = self.history.lock().unwrap();
        history.join(client, previous, name.clone());
        drop(history);
        let welcome = ToClient::Welcome {
            client,
            token,
            applied,
            can_edit,
            map: (!is_host || previous.is_some()).then(|| Box::new(self.map.clone())),
            number: self.number,
            ids: self.ids.fetch_add(1, Ordering::Relaxed),
            places: self.places.load(Ordering::Relaxed),
            peers: self
                .clients
                .iter()
                .map(|(id, m)| PeerInfo {
                    client: *id,
                    name: m.name.clone(),
                    cursor: m.cursor,
                    held: m.held.clone(),
                    can_edit: m.can_edit,
                })
                .collect(),
        };
        let _ = queue.try_send(Frame::Welcome(Box::new(welcome)));
        self.broadcast(
            None,
            &ToClient::Joined {
                client,
                name: name.clone(),
                can_edit,
            },
        );
        self.clients.insert(
            client,
            Member {
                name,
                cursor: None,
                held: None,
                ready,
                queue,
                stream,
                token,
                applied,
                can_edit,
                is_host,
                origin,
                latency: 0,
                lane,
                inputs: Counted::default(),
                changes: 0,
            },
        );
        if let Some(testers) = self.arena.as_ref().map(Arena::players) {
            self.send(client, &ToClient::Testers(testers));
        }
    }

    fn change_map(&mut self, map: Map, history: Arc<Mutex<History>>) {
        (self.map, self.history, self.arena) = (map, history, None);
        self.number += 1;
        // Those who come back get the whole map.
        self.departed.values_mut().for_each(|d| d.applied = 0);
        let mut history = self.history.lock().unwrap();
        let mut lost = vec![];
        for (client, member) in &mut self.clients {
            history.join(*client, None, member.name.clone());
            (member.applied, member.cursor, member.held) = (0, None, None);
            let map = (!member.is_host).then(|| Box::new(self.map.clone()));
            let message = ToClient::NewMap {
                number: self.number,
                ids: self.ids.fetch_add(1, Ordering::Relaxed),
                map,
            };
            member.ready.store(false, Ordering::Relaxed);
            let frame = Frame::Welcome(Box::new(message));
            member.changes += 1;
            if member.queue.try_send(frame).is_err() {
                lost.push(*client);
            }
        }
        drop(history);
        lost.into_iter().for_each(|client| self.leave(client));
        self.send_testers();
    }

    /// Tells the host who waits to be let in.
    fn send_requests(&mut self) {
        let requests = self.waiting.iter().map(|(id, g)| (*id, g.name.clone()));
        let message = ToClient::Requests(requests.collect());
        let host = self.clients.iter().find(|(_, m)| m.is_host);
        if let Some(host) = host.map(|(id, _)| *id) {
            self.send(host, &message);
        }
    }

    fn leave(&mut self, client: u32) {
        if let Some(guest) = self.waiting.remove(&client) {
            let _ = guest.stream.shutdown(Shutdown::Both);
            self.send_requests();
        }
        if let Some(member) = self.clients.remove(&client) {
            let _ = member.stream.shutdown(Shutdown::Both);
            let departed = Departed {
                token: member.token,
                applied: member.applied,
                can_edit: member.can_edit,
            };
            self.departed.insert(client, departed);
            self.leave_test(client);
            self.broadcast(None, &ToClient::Left { client });
        }
    }

    fn join_test(&mut self, client: u32, at: [f32; 2], start: Option<[f32; 2]>) {
        if self.arena.is_none() {
            self.recent = Recent::default();
            self.arena = Arena::new(&self.map, random_token(), at);
            if let Some(arena) = &self.arena {
                let (running, events) = (Arc::downgrade(&arena.running), self.ticks.clone());
                std::thread::spawn(move || keep_time(running, events));
            }
        }
        if let Some(arena) = &mut self.arena {
            arena.join(client, start);
        }
        self.send_game(client);
        self.send_testers();
    }

    fn leave_test(&mut self, client: u32) {
        let left = self.arena.as_mut().is_some_and(|a| a.leave(client));
        if self.arena.as_ref().is_some_and(Arena::is_empty) {
            self.arena = None;
        }
        if left {
            self.send_testers();
        }
    }

    fn send_game(&mut self, client: u32) {
        let state = self.arena.as_mut().and_then(|a| a.state(client));
        if let Some(state) = state {
            self.send(client, &state);
        }
    }

    fn send_testers(&mut self) {
        let testers = self.arena.as_ref().map(Arena::players);
        self.broadcast(None, &ToClient::Testers(testers.unwrap_or_default()));
    }

    fn play_input(&mut self, client: u32, tick: i32, inputs: [Input; 2]) {
        let arena = self.arena.as_mut();
        if let Some(early) = arena.and_then(|a| a.input(client, tick, inputs)) {
            self.send_early(client, &early);
        }
    }

    /// Tells the others in the game what somebody will do.
    fn send_early(&self, from: u32, message: &ToClient) {
        let Some((arena, Ok(frame))) = self.arena.as_ref().map(|a| (a, encode(message))) else {
            return;
        };
        let frame = Arc::new(frame);
        for member in arena.clients().filter_map(|id| {
            let member = self.clients.get(&id);
            member.filter(|_| id != from)
        }) {
            // Without it, they only predict a bit worse.
            if let (
                Some(lane),
                ToClient::Early {
                    place,
                    tick,
                    inputs,
                },
            ) = (member.lane(), message)
            {
                let (place, tick, inputs) = (*place, *tick, *inputs);
                lane.send(&udp::FromHost::Early {
                    place,
                    tick,
                    inputs,
                });
                continue;
            }
            let _ = member.queue.try_send(Frame::Encoded(frame.clone()));
        }
    }

    /// Runs the ticks that are due and sends them to those who play.
    fn play(&mut self) {
        let Some(arena) = &mut self.arena else { return };
        let clients: Vec<_> = arena.clients().collect();
        let latency = clients
            .iter()
            .filter_map(|id| Some(self.clients.get(id)?.latency));
        let lag = Duration::from_millis(latency.max().unwrap_or(0) as u64);
        // Everybody has the edits already, as messages keep their order.
        let change = arena.plan_map(&self.map, lag);
        let change = change.map(|tick| ToClient::GameMap { tick });
        let Ok(steps) = arena.advance() else {
            self.arena = None;
            return self.send_testers();
        };
        let is_shown = |s: &Step| s.tick % SEEN_INTERVAL == 0;
        let watches =
            |(id, m): (&u32, &Member)| !clients.contains(id) && m.ready.load(Ordering::Relaxed);
        let has_watchers = self.clients.iter().any(watches);
        if !has_watchers {
            // Who starts to watch later must not see all of it at once.
            arena.forget_events();
        }
        let seen = (has_watchers && steps.iter().any(is_shown)).then(|| arena.seen());
        if let Some(Ok(frame)) = seen.map(|seen| encode(&ToClient::Seen(seen))) {
            let frame = Arc::new(frame);
            for (_, member) in self.clients.iter().filter(|(id, m)| watches((id, m))) {
                // When it does not fit, there soon is a newer one.
                let _ = member.queue.try_send(Frame::Encoded(frame.clone()));
            }
        }
        let mut lost = vec![];
        steps.iter().for_each(|s| self.recent.push(s.clone()));
        let steps = steps.into_iter().map(ToClient::Step);
        for message in change.into_iter().chain(steps) {
            let Ok(frame) = encode(&message).map(Arc::new) else {
                continue;
            };
            for client in &clients {
                let member = self.clients.get_mut(client);
                let sent = member.map(|m| {
                    m.changes += udp::changes_game(&message) as u32;
                    m.queue.try_send(Frame::Encoded(frame.clone()))
                });
                if sent.is_none_or(|s| s.is_err()) {
                    lost.push(*client);
                }
            }
        }
        for member in clients.iter().filter_map(|id| self.clients.get(id)) {
            if let Some(lane) = member.lane() {
                if let Some(steps) = self.recent.message(member.changes) {
                    lane.send(&steps);
                }
            }
        }
        // They can come back with the whole game.
        lost.into_iter().for_each(|client| self.leave(client));
    }

    fn set_access(&mut self, client: u32, can_edit: bool) {
        let Some(member) = self.clients.get_mut(&client).filter(|m| !m.is_host) else {
            return;
        };
        member.can_edit = can_edit;
        match can_edit {
            true => self.watching.remove(&member.origin),
            false => self.watching.insert(member.origin),
        };
        self.broadcast(None, &ToClient::Access { client, can_edit });
    }

    /// In contrast to those who leave, they cannot come back.
    fn remove(&mut self, client: u32) {
        if self.clients.get(&client).is_none_or(|m| m.is_host) {
            return;
        }
        self.send(client, &ToClient::Rejected(REMOVED.into()));
        if let Some(member) = self.clients.remove(&client) {
            self.removed.insert(member.origin);
            close_later(member.queue, member.stream);
            self.leave_test(client);
            self.broadcast(None, &ToClient::Left { client });
        }
    }

    /// Sends something to a single client.
    fn send(&mut self, client: u32, message: &ToClient) {
        let Some(member) = self.clients.get_mut(&client) else {
            return;
        };
        let Ok(frame) = encode(message) else { return };
        let frame = Frame::Encoded(Arc::new(frame));
        let sent = member.queue.try_send(frame).is_ok();
        member.changes += (sent && udp::changes_game(message)) as u32;
        // Without the answer to an edit, their map would stay different.
        if !sent && matches!(message, ToClient::Denied { .. }) {
            self.leave(client);
        }
    }

    fn broadcast(&mut self, except: Option<u32>, message: &ToClient) {
        let Ok(frame) = encode(message).map(Arc::new) else {
            return;
        };
        let mut lost = vec![];
        for (client, member) in &self.clients {
            let waits = message.is_optional() && !member.ready.load(Ordering::Relaxed);
            if Some(*client) == except || waits {
                continue;
            }
            match member.queue.try_send(Frame::Encoded(frame.clone())) {
                Ok(()) => {}
                // Nobody may miss an edit, but the rest is outdated soon.
                Err(TrySendError::Full(_)) if message.is_optional() => {}
                Err(_) => lost.push(*client),
            }
        }
        lost.into_iter().for_each(|client| self.leave(client));
    }
}

/// Sends everything from the channel until it closes, and a sign of life when there is nothing.
fn write_frames(
    stream: &mut TcpStream,
    sealer: &mut Sealer,
    frames: &Receiver<Frame>,
    ready: &AtomicBool,
) -> io::Result<()> {
    loop {
        let frame = match frames.recv_timeout(KEEPALIVE) {
            Ok(Frame::Encoded(frame)) => sealer.seal(&frame),
            Ok(Frame::Welcome(welcome)) => {
                let frame = encode(&*welcome)?;
                // Otherwise it would share the layers, and the first edit of each had to copy it.
                drop(welcome);
                stream.write_all(&sealer.seal(&frame))?;
                ready.store(true, Ordering::Relaxed);
                continue;
            }
            Err(RecvTimeoutError::Timeout) => sealer.seal(&encode(&ToClient::Ping)?),
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        stream.write_all(&frame)?;
    }
}

/// What the client's threads share with the editor
struct Link {
    start: Instant,
    /// `u32::MAX` until it is known
    latency: AtomicU32,
    /// It ends together with the connection.
    lane: OnceLock<Weak<Lane>>,
    inputs: Mutex<Inputs>,
    #[cfg(feature = "fake-ping")]
    fake_ping: AtomicU32,
}

impl Link {
    fn millis(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }

    fn latency(&self) -> Option<u32> {
        Some(self.latency.load(Ordering::Relaxed)).filter(|l| *l != u32::MAX)
    }

    fn lane(&self) -> Option<Arc<Lane>> {
        self.lane.get()?.upgrade()
    }

    fn uses_udp(&self) -> bool {
        self.lane().is_some_and(|l| l.works())
    }

    /// What is urgent goes over UDP as well.
    fn hurry(&self, message: &ToServer) {
        let mut inputs = self.inputs.lock().unwrap();
        match message {
            ToServer::PlayJoin { .. } => inputs.join(),
            ToServer::PlayInput { tick, inputs: new } => {
                let message = inputs.push(*tick, *new);
                if let Some(lane) = self.lane() {
                    lane.send(&message);
                }
            }
            _ => {}
        }
    }

    /// How long to hold back a message: half of the fake ping, as this happens in both
    /// directions. Like on a bad connection, it varies by up to 40%, and one of a hundred
    /// messages takes a whole ping longer, as if it had been lost and sent again.
    #[cfg(feature = "fake-ping")]
    fn delay(&self) -> Duration {
        let ping = self.fake_ping.load(Ordering::Relaxed) as f32;
        if ping == 0.0 {
            return Duration::ZERO;
        }
        let random = std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), 0);
        let uneven = (random >> 32) as f32 / u32::MAX as f32;
        let lost = if random % 100 == 0 { ping } else { 0.0 };
        Duration::from_secs_f32((ping * (0.5 + 0.2 * uneven) + lost) / 1000.0)
    }

    #[cfg(not(feature = "fake-ping"))]
    fn delay(&self) -> Duration {
        Duration::ZERO
    }
}

/// Sends the messages of the editor and pings until the channel closes.
fn write_messages(
    stream: &mut TcpStream,
    sealer: &mut Sealer,
    messages: &Receiver<ToServer>,
    link: &Link,
) {
    let mut queue = VecDeque::<(Instant, ToServer)>::new();
    let mut next_ping = Instant::now();
    // Like TCP, the fake delay never changes the order.
    let push = |queue: &mut VecDeque<(Instant, ToServer)>, message| {
        let due = Instant::now() + link.delay();
        let due = queue.back().map_or(due, |(last, _)| due.max(*last));
        queue.push_back((due, message));
    };
    let mut send = |message: &ToServer| {
        let sent = encode(message).and_then(|m| stream.write_all(&sealer.seal(&m)));
        sent.is_ok()
    };
    loop {
        if Instant::now() >= next_ping {
            let ping = ToServer::Ping {
                time: link.millis(),
                latency: link.latency(),
            };
            push(&mut queue, ping);
            next_ping = Instant::now() + PING_INTERVAL;
        }
        while queue.front().is_some_and(|(due, _)| *due <= Instant::now()) {
            if !queue.pop_front().is_some_and(|(_, message)| send(&message)) {
                return;
            }
        }
        let until = queue
            .front()
            .map_or(next_ping, |(due, _)| next_ping.min(*due));
        match messages.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(message) => push(&mut queue, message),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                queue.iter().all(|(_, message)| send(message));
                return;
            }
        }
    }
}

/// A connection to a server. Dropping it disconnects.
pub struct Client {
    sender: Option<Sender<ToServer>>,
    receiver: Receiver<Result<ToClient, Ended>>,
    stream: Arc<Mutex<Option<TcpStream>>>,
    link: Arc<Link>,
}

impl Client {
    /// Connects in the background, to an address or through a relay with "address/code". `wake` is called whenever [`Self::poll`] has something new.
    /// `resume` continues where a lost connection has stopped.
    pub fn connect(
        address: String,
        login: Login,
        resume: Option<Resume>,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let password = login.password.clone();
        let udp = login.udp && login.host_token.is_none();
        let hello = match resume {
            None => ToServer::Hello { login },
            Some(resume) => ToServer::Resume { login, resume },
        };
        let (sender, outgoing) = channel::<ToServer>();
        let (events, receiver) = channel();
        let shared = Arc::new(Mutex::new(None));
        let stream = shared.clone();
        let link = Arc::new(Link {
            start: Instant::now(),
            latency: AtomicU32::new(u32::MAX),
            lane: OnceLock::new(),
            inputs: Mutex::default(),
            #[cfg(feature = "fake-ping")]
            fake_ping: AtomicU32::new(0),
        });
        let (arrivals, arrived) = channel::<(Instant, Result<ToClient, Ended>)>();
        let (reader_link, ended) = (link.clone(), arrivals.clone());
        std::thread::spawn(move || {
            let result = run_client(
                &address,
                (hello, password, udp),
                outgoing,
                &shared,
                reader_link,
                move |message| arrivals.send((Instant::now(), Ok(message))).is_ok(),
            );
            if let Err(e) = result {
                let _ = ended.send((Instant::now(), Err(e)));
            }
        });
        let shared_link = link.clone();
        std::thread::spawn(move || {
            for (time, message) in arrived {
                let due = time + shared_link.delay();
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
                if let Ok(ToClient::Pong(sent)) = message {
                    // The ping over UDP is the one that matters while testing.
                    if !shared_link.uses_udp() {
                        let latency = shared_link.millis().saturating_sub(sent);
                        shared_link.latency.store(latency, Ordering::Relaxed);
                    }
                    continue;
                }
                if events.send(message).is_err() {
                    return;
                }
                wake();
            }
        });
        Self {
            sender: Some(sender),
            receiver,
            stream,
            link,
        }
    }

    /// Milliseconds a message needs to the server and back, once it is known
    pub fn latency(&self) -> Option<u32> {
        self.link.latency()
    }

    /// Whether UDP works at the moment
    pub fn uses_udp(&self) -> bool {
        self.link.uses_udp()
    }

    /// The time for [`ToServer::Cursor`]
    pub fn millis(&self) -> u32 {
        self.link.millis()
    }

    /// Delays everything as if the ping was higher by this many milliseconds, for tests.
    #[cfg(feature = "fake-ping")]
    pub fn set_fake_ping(&self, millis: u32) {
        self.link.fake_ping.store(millis, Ordering::Relaxed);
    }

    pub fn send(&self, message: ToServer) {
        if let Some(sender) = &self.sender {
            self.link.hurry(&message);
            let _ = sender.send(message);
        }
    }

    /// The next message, or the reason why the connection has ended.
    pub fn poll(&self) -> Option<Result<ToClient, Ended>> {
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

/// Finds "host", "host:port", IPv4 and IPv6 addresses.
fn resolve(address: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    let address = address.trim();
    if let Ok(ip) = address.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        return Ok(vec![(ip, port).into()]);
    }
    let addresses = match address.contains(':') {
        true => address.to_socket_addrs()?.collect(),
        false => (address, port).to_socket_addrs()?.collect(),
    };
    Ok(addresses)
}

pub(crate) fn lost(e: io::Error) -> Ended {
    let reason = format!("Connection lost: {e}");
    match e.kind() {
        // The same would happen again.
        io::ErrorKind::InvalidData => Ended::Refused(reason),
        _ => Ended::Lost(reason),
    }
}

/// Connects to an address, with this port unless it has another one.
pub(crate) fn open_stream(address: &str, port: u16) -> Result<TcpStream, Ended> {
    let mut last_error = "unknown address".to_string();
    let addresses = resolve(address, port)
        .map_err(|e| Ended::Lost(format!("Could not find '{address}': {e}")))?;
    let stream = addresses.iter().find_map(|a| {
        TcpStream::connect_timeout(a, LOGIN_TIMEOUT)
            .map_err(|e| last_error = e.to_string())
            .ok()
    });
    let stream = stream
        .ok_or_else(|| Ended::Lost(format!("Could not connect to '{address}': {last_error}")))?;
    configure(&stream)
        .and_then(|_| stream.set_read_timeout(Some(TIMEOUT)))
        .map_err(lost)?;
    Ok(stream)
}

fn run_client(
    address: &str,
    (hello, password, udp): (ToServer, String, bool),
    outgoing: Receiver<ToServer>,
    shared: &Mutex<Option<TcpStream>>,
    link: Arc<Link>,
    deliver: impl Fn(ToClient) -> bool + Send + Sync + 'static,
) -> Result<(), Ended> {
    let (address, code) = split_invite(address);
    let port = match code {
        Some(_) => relay::DEFAULT_RELAY_PORT,
        None => DEFAULT_PORT,
    };
    let mut stream = open_stream(address, port)?;
    *shared.lock().unwrap() = Some(stream.try_clone().map_err(lost)?);
    let mut number = None;
    if let Some(code) = &code {
        number = relay::join(&mut stream, code)?;
    }
    let (exchange, own) = Exchange::start(&password, false);
    let opening: Opening = (0, PROTOCOL, String::new(), String::new(), None, own);
    send_plain(&mut stream, &opening).map_err(lost)?;
    let answer = read_plain(&mut stream).map_err(lost)?;
    let theirs = match postcard::from_bytes(&answer) {
        Ok(Answer::Key(key)) => key,
        Ok(Answer::Rejected(reason)) => return Err(Ended::Refused(reason)),
        Err(_) => return Err(lost(invalid("message is malformed"))),
    };
    let finished = exchange.finish_with_datagrams(&theirs, PROTOCOL);
    let (mut sealer, mut opener, keys) = finished.map_err(lost)?;
    let hello = encode(&hello).map_err(lost)?;
    stream.write_all(&sealer.seal(&hello)).map_err(lost)?;

    let steps = Arc::new((Mutex::new(Merge::default()), deliver));
    // An old relay does not pass on datagrams.
    let id = if code.is_some() {
        number
    } else {
        Some(keys.id)
    };
    let post = id.filter(|_| udp).zip(stream.peer_addr().ok());
    let post = post.map(|(id, peer)| open_lane(id, peer, keys, &link, steps.clone()));
    let mut writer = stream.try_clone().map_err(lost)?;
    std::thread::spawn(move || {
        write_messages(&mut writer, &mut sealer, &outgoing, &link);
        let _ = writer.shutdown(Shutdown::Both);
    });
    let result = loop {
        match read_message(&mut stream, &mut opener, FROM_SERVER) {
            Ok(ToClient::Rejected(reason)) => break Err(Ended::Refused(reason)),
            Ok(ToClient::Closed) => {
                break Err(Ended::Refused("The host has ended the session.".into()));
            }
            Ok(ToClient::Ping) => {}
            Ok(message) if !message.is_valid() => {}
            Ok(message) => {
                if matches!(message, ToClient::Welcome { .. }) {
                    // Preparing the map can take longer than anything after it.
                    let _ = stream.set_read_timeout(Some(SILENCE));
                }
                let (merge, deliver) = &*steps;
                let mut merge = merge.lock().unwrap();
                if merge.is_new(&message) && !deliver(message) {
                    break Ok(());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                break Err(Ended::Lost("The connection was closed.".into()));
            }
            Err(e) if opener.is_unproven() && e.kind() == io::ErrorKind::Other => {
                break Err(Ended::Refused("Wrong password.".into()));
            }
            Err(e) => break Err(lost(e)),
        }
    };
    let _ = stream.shutdown(Shutdown::Both);
    if let Some(post) = post {
        post.stop();
    }
    result
}

/// Starts to use UDP as a guest.
fn open_lane<D: Fn(ToClient) -> bool + Send + Sync + 'static>(
    id: u64,
    peer: SocketAddr,
    keys: DatagramKeys,
    link: &Arc<Link>,
    steps: Arc<(Mutex<Merge>, D)>,
) -> Arc<Post> {
    let post = Post::towards(peer);
    let route = Route {
        id,
        from: peer.ip(),
        peer: Some(peer),
    };
    let (start, shared) = (link.start, Arc::downgrade(link));
    let ping = move || {
        postcard::to_stdvec(&FromGuest::Ping(start.elapsed().as_millis() as u32))
            .unwrap_or_default()
    };
    let receive = move |lane: &Lane, content: &[u8]| {
        let (Some(link), Ok(message)) = (shared.upgrade(), postcard::from_bytes(content)) else {
            return;
        };
        match message {
            udp::FromHost::Hello => {}
            udp::FromHost::Pong(sent) => {
                let latency = link.millis().saturating_sub(sent);
                link.latency.store(latency, Ordering::Relaxed);
            }
            udp::FromHost::Early {
                place,
                tick,
                inputs,
            } => {
                let early = ToClient::Early {
                    place,
                    tick,
                    inputs,
                };
                if early.is_valid() {
                    (steps.1)(early);
                }
            }
            udp::FromHost::Steps {
                after,
                steps: arrived,
            } => {
                let mut merge = steps.0.lock().unwrap();
                for step in merge.next(after, arrived) {
                    (steps.1)(ToClient::Step(step));
                }
                drop(merge);
                let repeated = link.inputs.lock().unwrap().repeat();
                if let Some(inputs) = repeated {
                    lane.send(&inputs);
                }
            }
        }
    };
    let lane = post.add(route, keys, Some(Box::new(ping)), receive);
    let _ = link.lane.set(Arc::downgrade(&lane));
    post
}

/// A chat message in one line, unless there is nothing in it
pub fn clean_chat(text: &str) -> Option<String> {
    let text = text.replace(char::is_control, " ");
    let text = cut(text.trim(), CHAT_BYTES);
    (!text.is_empty()).then_some(text)
}

/// The name that everybody sees for a client who calls itself `name`
pub fn shown_name(name: &str, client: u32) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name = cut(&name, NAME_BYTES);
    match name.trim().is_empty() {
        true => format!("mapper {client}"),
        false => name,
    }
}

/// The part of a text that has at most this many bytes
pub fn cut(text: &str, bytes: usize) -> String {
    let fits = text
        .char_indices()
        .take_while(|(i, c)| i + c.len_utf8() <= bytes);
    fits.map(|(_, c)| c).collect()
}
