//! A relay for coop: a server that passes data between a host and guests who all connect to it, so
//! that nobody has to forward a port or show their address to the others.
//!
//! Three kinds of connections arrive at the relay. The *control* connection of a host is encrypted
//! with the relay's password and creates a session with a code. A *guest* connects with that code.
//! The relay tells the host, which then *accepts* the guest with another connection. From there on
//! the relay only copies bytes between these two. They are encrypted with the password of the
//! session, which the relay does not know.

use crate::net::*;
use crate::secure::{Exchange, Opener, Sealer};
use crate::udp;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const DEFAULT_RELAY_PORT: u16 = 8405;
/// Tells connections to a relay apart from those to a host, which start with a 0.
const MAGIC: u32 = u32::from_le_bytes(*b"RLAY");
/// Has to change with the messages in this file. Those of coop itself do not matter to the relay.
const VERSION: u32 = 1;
/// Goes into the keys, so that they never fit to those of a coop connection.
pub(crate) const KEYS: u32 = MAGIC ^ VERSION;

const HANDSHAKE: Duration = Duration::from_secs(10);
/// How often the relay and the host show that they are still there
pub(crate) const PING: Duration = Duration::from_secs(5);
const HOST_SILENCE: Duration = Duration::from_secs(20);
/// Both sides of a coop connection send something every few seconds.
const GUEST_SILENCE: Duration = Duration::from_secs(60);
/// How long a session waits for its host to come back
const GRACE: Duration = Duration::from_secs(60);
/// How long somebody with a wrong password has to wait
const WRONG_PASSWORD: Duration = Duration::from_secs(3);
/// Connections that are neither a host nor accepting a guest
const MAX_PER_ADDRESS: usize = 48;
/// More than all places in the sessions
const MAX_EXTRA: usize = 256;
/// No vowels, 0, 1, I or O: nothing to mix up, and no words
const LETTERS: &[u8] = b"23456789BCDFGHJKLMNPQRSTVWXZ";
const CODE_LENGTH: usize = 6;
/// Datagrams that would have to wait longer are left out, as they also come over TCP.
const MAX_WAIT: Duration = Duration::from_millis(40);

#[derive(Serialize, Deserialize)]
pub(crate) enum Request {
    /// Starts a control connection.
    Host {
        key: Vec<u8>,
    },
    Join {
        code: String,
    },
    /// Only the host was told the number of the guest.
    Accept {
        code: String,
        guest: u64,
    },
}

/// The first two are the same as in the answer of a host, so an editor that takes the relay for
/// one shows the reason.
#[derive(Serialize, Deserialize)]
pub(crate) enum Reply {
    Key(Vec<u8>),
    Rejected(String),
    /// Trying again may help.
    Unavailable(String),
    /// From now on, everything goes to the other side. The number is for doing the same over UDP.
    Ready(Added<u64>),
}

#[derive(Serialize, Deserialize)]
pub(crate) enum FromHost {
    /// With the code and token of a session that lost its connection
    Create {
        previous: Option<(String, u64)>,
    },
    Ping,
    Close,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum ToHost {
    Created {
        code: String,
        token: u64,
        max_guests: Added<u32>,
    },
    Unavailable(String),
    /// `origin` is the same for everybody with the same address, without giving it away.
    Guest {
        guest: u64,
        origin: u64,
    },
    Ping,
}

/// A number at the end of a message, or 0 for none, that older versions do not send, and ignore when they get it.
/// This way, it does not need another [`VERSION`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Added<T>(pub Option<T>);

impl<T: Serialize + Copy + Default> Serialize for Added<T> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        self.0.unwrap_or_default().serialize(to)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Added<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        Ok(Self(T::deserialize(from).ok()))
    }
}

pub(crate) fn send_request(stream: &mut TcpStream, request: Request) -> io::Result<()> {
    send_plain(stream, &(MAGIC, VERSION, request))
}

pub(crate) fn read_reply(stream: &mut TcpStream) -> Result<Reply, Ended> {
    let answer = read_plain(stream).map_err(|e| Ended::Lost(format!("Connection lost: {e}")))?;
    match postcard::from_bytes(&answer) {
        Ok(Reply::Rejected(reason)) => Err(Ended::Refused(reason)),
        Ok(Reply::Unavailable(reason)) => Err(Ended::Lost(reason)),
        Ok(reply) => Ok(reply),
        Err(_) => Err(Ended::Refused("This is not a relay.".into())),
    }
}

/// Asks the relay for the host. Afterwards, the stream is connected to it. Returns the number for
/// UDP, if the relay can do that.
pub(crate) fn join(stream: &mut TcpStream, code: &str) -> Result<Option<u64>, Ended> {
    let code = code.to_owned();
    send_request(stream, Request::Join { code })
        .map_err(|e| Ended::Lost(format!("Connection lost: {e}")))?;
    match read_reply(stream)? {
        Reply::Ready(number) => Ok(number.0.filter(|n| *n != 0)),
        _ => Err(Ended::Refused("This is not a relay.".into())),
    }
}

/// Splits "address/code", which is how others join through a relay.
pub fn split_invite(address: &str) -> (&str, Option<String>) {
    match address.rsplit_once('/') {
        Some((address, code)) => (address, Some(tidy(code))),
        None => (address, None),
    }
}

/// Whether the text is just a code, without the address of the relay
pub fn is_code(text: &str) -> bool {
    let code = tidy(text);
    code.len() == CODE_LENGTH && code.bytes().all(|c| LETTERS.contains(&c))
}

fn tidy(code: &str) -> String {
    let letters = code.chars().filter(|c| c.is_ascii_alphanumeric());
    letters.map(|c| c.to_ascii_uppercase()).collect()
}

/// How a code is shown
pub fn pretty_code(code: &str) -> String {
    match code.split_at_checked(CODE_LENGTH / 2) {
        Some((a, b)) => format!("{a}-{b}"),
        None => code.into(),
    }
}

fn random_text(length: usize) -> String {
    let letter = |_| LETTERS[(random_token() % LETTERS.len() as u64) as usize] as char;
    (0..length).map(letter).collect()
}

/// A password that nobody can guess
pub fn random_password() -> String {
    random_text(20)
}

#[derive(Clone, Debug, PartialEq)]
pub struct RelayConfig {
    /// Of the network interface
    pub address: Ipv4Addr,
    pub port: u16,
    /// Needed for creating sessions, but not for joining
    pub password: String,
    pub max_sessions: usize,
    /// In each session
    pub max_guests: usize,
    /// How much is passed on per second in total, or 0 for no limit
    pub max_megabits: u32,
}

impl Default for RelayConfig {
    fn default() -> Self {
        Self {
            address: Ipv4Addr::UNSPECIFIED,
            port: DEFAULT_RELAY_PORT,
            password: String::new(),
            max_sessions: 10,
            max_guests: 16,
            max_megabits: 50,
        }
    }
}

/// Runs until it is dropped.
pub struct Relay {
    address: SocketAddr,
    shared: Arc<Shared>,
    listening: Option<JoinHandle<()>>,
    passing: Option<JoinHandle<()>>,
}

struct Shared {
    config: RelayConfig,
    sessions: Mutex<HashMap<String, Hosted>>,
    /// Connections of each address
    visitors: Mutex<HashMap<IpAddr, usize>>,
    /// Addresses that are entering the relay's password right now, so that nobody can try out many
    /// at once
    logins: Mutex<HashSet<IpAddr>>,
    /// Makes it impossible to find out addresses by trying all of them.
    secret: [u64; 4],
    pace: Pace,
    /// Missing if the port is not free for UDP
    udp: Option<UdpSocket>,
    /// By their own number
    lanes: Mutex<HashMap<u64, RelayLane>>,
    stopping: AtomicBool,
    log: Box<dyn Fn(String) + Send + Sync>,
}

/// One side of a UDP connection. The content is encrypted between the guest and the host.
struct RelayLane {
    /// Where its TCP connection comes from, so that nobody else can use it
    from: IpAddr,
    /// Known once something has arrived
    address: Option<SocketAddr>,
    /// The number of the other side
    other: u64,
}

/// A session of a host
struct Hosted {
    token: u64,
    /// Which control connection is the current one
    number: u64,
    /// Missing while the host is gone
    control: Option<(Sender<ToHost>, TcpStream)>,
    guests: HashMap<u64, Guest>,
}

struct Guest {
    /// Where the connection of the host is expected
    waiting: Option<Sender<TcpStream>>,
    /// Both sides, once it is there
    streams: Vec<TcpStream>,
}

impl Drop for Hosted {
    fn drop(&mut self) {
        let control = self.control.iter().map(|c| &c.1);
        for stream in control.chain(self.guests.values().flat_map(|g| &g.streams)) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Counts a connection for as long as it exists.
struct Visit<'a>(&'a Shared, IpAddr);

impl Drop for Visit<'_> {
    fn drop(&mut self) {
        let mut visitors = lock(&self.0.visitors);
        if let Some(count) = visitors.get_mut(&self.1) {
            *count -= 1;
            if *count == 0 {
                visitors.remove(&self.1);
            }
        }
    }
}

/// The UDP connections of a guest and the host, if that is possible
struct Lanes<'a>(&'a Shared, Option<[u64; 2]>);

impl Lanes<'_> {
    fn numbers(&self) -> Option<[u64; 2]> {
        self.1
    }
}

impl Drop for Lanes<'_> {
    fn drop(&mut self) {
        let mut lanes = lock(&self.0.lanes);
        for number in self.1.iter().flatten() {
            lanes.remove(number);
        }
    }
}

struct Login<'a>(&'a Shared, IpAddr);

impl Drop for Login<'_> {
    fn drop(&mut self) {
        lock(&self.0.logins).remove(&self.1);
    }
}

/// Limits how much is sent per second. All connections take turns.
struct Pace {
    bytes_per_second: f64,
    next: Mutex<Instant>,
}

impl Pace {
    /// Whether there is room for something that is not worth waiting for
    fn try_take(&self, bytes: usize) -> bool {
        if self.bytes_per_second == 0.0 {
            return true;
        }
        let now = Instant::now();
        let mut next = lock(&self.next);
        if *next > now + MAX_WAIT {
            return false;
        }
        *next = (*next).max(now) + Duration::from_secs_f64(bytes as f64 / self.bytes_per_second);
        true
    }

    fn wait(&self, bytes: usize) {
        if self.bytes_per_second == 0.0 {
            return;
        }
        let now = Instant::now();
        let mut next = lock(&self.next);
        let start = (*next).max(now);
        *next = start + Duration::from_secs_f64(bytes as f64 / self.bytes_per_second);
        drop(next);
        std::thread::sleep(start - now);
    }
}

/// Reads from a stream until a certain time, however slowly the data arrives.
struct Until<'a>(&'a TcpStream, Instant);

impl Read for Until<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.1.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.0.set_read_timeout(Some(left))?;
        self.0.read(buffer)
    }
}

impl Relay {
    /// `log` is called with what happens, but never with addresses.
    pub fn start(
        config: RelayConfig,
        log: impl Fn(String) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        if config.password.is_empty() {
            let text = "the relay needs a password";
            return Err(io::Error::new(io::ErrorKind::InvalidInput, text));
        }
        let listener = TcpListener::bind((config.address, config.port))?;
        let address = listener.local_addr()?;
        let udp = UdpSocket::bind(address).and_then(|socket| {
            socket.set_read_timeout(Some(Duration::from_millis(200)))?;
            Ok(socket)
        });
        if let Err(e) = &udp {
            log(format!("UDP is not possible, so only TCP is used: {e}"));
        }
        let shared = Arc::new(Shared {
            udp: udp.ok(),
            lanes: Mutex::default(),
            pace: Pace {
                bytes_per_second: config.max_megabits as f64 * 1e6 / 8.0,
                next: Mutex::new(Instant::now()),
            },
            config,
            sessions: Mutex::default(),
            visitors: Mutex::default(),
            logins: Mutex::default(),
            secret: std::array::from_fn(|_| random_token()),
            stopping: AtomicBool::new(false),
            log: Box::new(log),
        });
        let passing = shared.clone();
        let passing = std::thread::spawn(move || passing.pass_datagrams());
        let accepting = shared.clone();
        let listening = std::thread::spawn(move || accepting.run(listener));
        Ok(Self {
            address,
            shared,
            listening: Some(listening),
            passing: Some(passing),
        })
    }

    pub fn port(&self) -> u16 {
        self.address.port()
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.shared.stopping.store(true, Ordering::Relaxed);
        lock(&self.shared.sessions).clear();
        // Wakes up the thread that waits for connections.
        let ip = match self.address.ip() {
            ip if ip.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
            ip => ip,
        };
        let local = (ip, self.port()).into();
        let woken = TcpStream::connect_timeout(&local, Duration::from_secs(1)).is_ok();
        // After that, the port is free again.
        if let Some(listening) = self.listening.take().filter(|_| woken) {
            let _ = listening.join();
        }
        if let Some(passing) = self.passing.take() {
            let _ = passing.join();
        }
    }
}

impl Shared {
    fn run(self: Arc<Self>, listener: TcpListener) {
        loop {
            let accepted = listener.accept();
            if self.stopping.load(Ordering::Relaxed) {
                return;
            }
            let Ok((stream, address)) = accepted else {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            let shared = self.clone();
            // Without a thread, the connection is closed.
            let _ = std::thread::Builder::new().spawn(move || {
                if let Some(visit) = shared.visit(address.ip()) {
                    let _ = shared.serve(stream, visit);
                }
            });
        }
    }

    /// Passes on what arrives over UDP. Only the number in front is exchanged.
    fn pass_datagrams(&self) {
        let Some(socket) = &self.udp else { return };
        let mut buffer = [0; 2048];
        while !self.stopping.load(Ordering::Relaxed) {
            let (size, from) = match socket.recv_from(&mut buffer) {
                Ok(received) => received,
                Err(e) => {
                    let harmless = [
                        io::ErrorKind::WouldBlock,
                        io::ErrorKind::TimedOut,
                        // Windows: nobody has listened to an earlier datagram.
                        io::ErrorKind::ConnectionReset,
                    ];
                    if !harmless.contains(&e.kind()) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    continue;
                }
            };
            let Some(number) = buffer[..size].first_chunk::<{ udp::ID }>() else {
                continue;
            };
            let target = self.find_target(u64::from_le_bytes(*number), from);
            let Some((number, to)) = target.filter(|_| size <= udp::MAX_SIZE) else {
                continue;
            };
            buffer[..udp::ID].copy_from_slice(&number.to_le_bytes());
            if self.pace.try_take(size) {
                let _ = socket.send_to(&buffer[..size], to);
            }
        }
    }

    /// Who gets something from this number, and with which one
    fn find_target(&self, number: u64, from: SocketAddr) -> Option<(u64, SocketAddr)> {
        let mut lanes = lock(&self.lanes);
        let lane = lanes.get_mut(&number).filter(|l| l.from == from.ip())?;
        lane.address = Some(from);
        let other = lane.other;
        Some((other, lanes.get(&other)?.address?))
    }

    fn visit(&self, address: IpAddr) -> Option<Visit<'_>> {
        let mut visitors = lock(&self.visitors);
        let max = self.config.max_sessions * self.config.max_guests + MAX_EXTRA;
        let count = visitors.get(&address).copied().unwrap_or(0);
        if count >= MAX_PER_ADDRESS || visitors.values().sum::<usize>() >= max {
            return None;
        }
        visitors.insert(address, count + 1);
        Some(Visit(self, address))
    }

    fn serve(&self, mut stream: TcpStream, visit: Visit) -> io::Result<()> {
        configure(&stream)?;
        let end = Instant::now() + HANDSHAKE;
        let opening = read_plain(&mut Until(&stream, end))?;
        let start = postcard::take_from_bytes::<(u32, u32)>(&opening);
        let ((magic, version), rest) = start.map_err(io::Error::other)?;
        let problem = match (magic, version) {
            (MAGIC, VERSION) => None,
            (MAGIC, _) => Some("The relay has a different version than the editor."),
            _ => Some("This is a relay. Join with the code that the host has."),
        };
        if let Some(problem) = problem {
            send_plain(&mut stream, &Reply::Rejected(problem.into()))?;
            return wait_for_end(stream);
        }
        match postcard::from_bytes(rest).map_err(io::Error::other)? {
            Request::Host { key } => self.host(stream, &key, visit, end),
            Request::Join { code } => match self.find_host(&code, visit.1) {
                Ok((guest, host)) => {
                    let result = self.connect(&code, guest, stream, host);
                    if let Some(session) = lock(&self.sessions).get_mut(&code) {
                        session.guests.remove(&guest);
                    }
                    result
                }
                Err(problem) => {
                    send_plain(&mut stream, &Reply::Unavailable(problem.into()))?;
                    wait_for_end(stream)
                }
            },
            Request::Accept { code, guest } => {
                let mut sessions = lock(&self.sessions);
                let guest = sessions
                    .get_mut(&code)
                    .and_then(|s| s.guests.get_mut(&guest));
                if let Some(waiting) = guest.and_then(|g| g.waiting.take()) {
                    let _ = waiting.send(stream);
                }
                Ok(())
            }
        }
    }

    /// The same number for the same address, but only within one session
    fn origin(&self, session: u64, address: IpAddr) -> u64 {
        let mut hash = Sha256::new();
        for number in self.secret.iter().chain([&session]) {
            hash.update(number.to_le_bytes());
        }
        hash.update(address.to_string());
        u64::from_le_bytes(hash.finalize()[..8].try_into().unwrap())
    }

    /// Asks the host for a connection to this guest.
    fn find_host(&self, code: &str, address: IpAddr) -> Result<(u64, TcpStream), &'static str> {
        let guest = random_token();
        let (waiting, arrival) = channel();
        {
            let mut sessions = lock(&self.sessions);
            let session = sessions.get_mut(code);
            let session = session.ok_or("There is no session with this code.")?;
            let Some((control, _)) = &session.control else {
                return Err("The host has lost the connection. Try again in a moment.");
            };
            if session.guests.len() >= self.config.max_guests {
                return Err("The session is full.");
            }
            let origin = self.origin(session.token, address);
            let _ = control.send(ToHost::Guest { guest, origin });
            let waiting = Some(waiting);
            let streams = vec![];
            session.guests.insert(guest, Guest { waiting, streams });
        }
        match arrival.recv_timeout(HANDSHAKE) {
            Ok(host) => Ok((guest, host)),
            Err(_) => {
                if let Some(session) = lock(&self.sessions).get_mut(code) {
                    session.guests.remove(&guest);
                }
                Err("The host does not answer.")
            }
        }
    }

    /// Passes on everything between a guest and the host until one of them leaves.
    fn connect(
        &self,
        code: &str,
        number: u64,
        mut guest: TcpStream,
        mut host: TcpStream,
    ) -> io::Result<()> {
        let streams = vec![guest.try_clone()?, host.try_clone()?];
        match lock(&self.sessions)
            .get_mut(code)
            .and_then(|s| s.guests.get_mut(&number))
        {
            Some(entry) => entry.streams = streams,
            None => return Ok(()),
        }
        let lanes = self.add_lanes([&host, &guest])?;
        for (i, stream) in [&mut host, &mut guest].into_iter().enumerate() {
            stream.set_read_timeout(Some(GUEST_SILENCE))?;
            send_plain(stream, &Reply::Ready(Added(lanes.numbers().map(|n| n[i]))))?;
        }
        std::thread::scope(|scope| {
            scope.spawn(|| self.copy(&host, &guest));
            self.copy(&guest, &host);
        });
        Ok(())
    }

    /// Lets both sides of a connection use UDP as long as the result exists.
    fn add_lanes(&self, streams: [&TcpStream; 2]) -> io::Result<Lanes<'_>> {
        if self.udp.is_none() {
            return Ok(Lanes(self, None));
        }
        let numbers = [(); 2].map(|_| random_token().max(1));
        let mut lanes = lock(&self.lanes);
        for (i, stream) in streams.into_iter().enumerate() {
            let from = stream.peer_addr()?.ip();
            let (address, other) = (None, numbers[1 - i]);
            lanes.insert(
                numbers[i],
                RelayLane {
                    from,
                    address,
                    other,
                },
            );
        }
        Ok(Lanes(self, Some(numbers)))
    }

    fn copy(&self, mut from: &TcpStream, mut to: &TcpStream) {
        let mut buffer = vec![0; 16 * 1024];
        loop {
            match from.read(&mut buffer) {
                // The other direction may still have something to say.
                Ok(0) => {
                    let _ = to.shutdown(Shutdown::Write);
                    return;
                }
                Ok(size) => {
                    self.pace.wait(size);
                    if to.write_all(&buffer[..size]).is_ok() {
                        continue;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {}
            }
            let _ = from.shutdown(Shutdown::Both);
            let _ = to.shutdown(Shutdown::Both);
            return;
        }
    }

    /// Checks the password of a host and keeps its session open.
    fn host(
        &self,
        mut stream: TcpStream,
        theirs: &[u8],
        visit: Visit,
        end: Instant,
    ) -> io::Result<()> {
        if !lock(&self.logins).insert(visit.1) {
            let problem = "The relay is busy. Try again in a few seconds.";
            send_plain(&mut stream, &Reply::Unavailable(problem.into()))?;
            return wait_for_end(stream);
        }
        let login = Login(self, visit.1);
        let (exchange, own) = Exchange::start(&self.config.password, true);
        send_plain(&mut stream, &Reply::Key(own))?;
        let (mut sealer, mut opener) = exchange.finish(theirs, KEYS)?;
        let previous = match read_message(&mut Until(&stream, end), &mut opener, HELLO) {
            Ok(FromHost::Create { previous }) => previous,
            Err(e) if opener.is_unproven() && e.kind() == io::ErrorKind::Other => {
                (self.log)("Somebody tried to host with a wrong password.".into());
                std::thread::sleep(WRONG_PASSWORD);
                // They cannot decrypt it, which tells them.
                let answer = encode(&ToHost::Ping)?;
                stream.write_all(&sealer.seal(&answer))?;
                return wait_for_end(stream);
            }
            _ => return Ok(()),
        };
        drop(login);
        let (messages, outgoing) = channel();
        let number = random_token();
        let control = (messages, stream.try_clone()?);
        // Nothing may fail between creating the session and waiting for its end, or it would stay.
        stream.set_read_timeout(Some(HOST_SILENCE))?;
        let writer = stream.try_clone()?;
        let code = match self.create(previous, number, control) {
            Ok(code) => code,
            Err(problem) => {
                (self.log)(format!("Somebody could not host: {problem}"));
                let answer = encode(&ToHost::Unavailable(problem.into()))?;
                stream.write_all(&sealer.seal(&answer))?;
                return wait_for_end(stream);
            }
        };
        drop(visit);
        std::thread::scope(|scope| {
            scope.spawn(|| write_control(writer, sealer, outgoing));
            let closed = wait_for_close(&mut stream, &mut opener);
            let mut sessions = lock(&self.sessions);
            let current = sessions.get_mut(&code).filter(|s| s.number == number);
            match current {
                Some(_) if closed => drop(sessions.remove(&code)),
                Some(session) => session.control = None,
                None => {}
            }
        });
        let _ = stream.shutdown(Shutdown::Both);
        let is_gone = |s: &Hosted| s.number == number && s.control.is_none();
        if lock(&self.sessions).get(&code).is_some_and(is_gone) {
            std::thread::sleep(GRACE);
            let mut sessions = lock(&self.sessions);
            if !sessions.get(&code).is_some_and(is_gone) {
                return Ok(());
            }
            sessions.remove(&code);
        } else if lock(&self.sessions).contains_key(&code) {
            // It goes on with another connection.
            return Ok(());
        }
        let open = lock(&self.sessions).len();
        (self.log)(format!("A session has ended, {open} open."));
        Ok(())
    }

    /// Creates a session, or finds the one that the host had before. Returns its code.
    fn create(
        &self,
        previous: Option<(String, u64)>,
        number: u64,
        control: (Sender<ToHost>, TcpStream),
    ) -> Result<String, &'static str> {
        let max_guests = Added(Some(self.config.max_guests as u32));
        let mut sessions = lock(&self.sessions);
        if self.stopping.load(Ordering::Relaxed) {
            return Err("The relay is stopping.");
        }
        let previous = previous.filter(|(code, _)| is_code(code) && *code == tidy(code));
        if let Some((code, token)) = &previous {
            if let Some(session) = sessions.get_mut(code).filter(|s| s.token == *token) {
                let created = ToHost::Created {
                    code: code.clone(),
                    token: *token,
                    max_guests,
                };
                let _ = control.0.send(created);
                session.number = number;
                if let Some((_, old)) = session.control.replace(control) {
                    let _ = old.shutdown(Shutdown::Both);
                }
                return Ok(code.clone());
            }
        }
        if sessions.len() >= self.config.max_sessions {
            return Err("The relay has no room for another session.");
        }
        // After a restart of the relay, the old code still works.
        let previous = previous.filter(|(code, _)| !sessions.contains_key(code));
        let (code, token) = previous.unwrap_or_else(|| {
            let mut codes = std::iter::repeat_with(|| random_text(CODE_LENGTH));
            let code = codes.find(|c| !sessions.contains_key(c)).unwrap();
            (code, random_token())
        });
        let created = ToHost::Created {
            code: code.clone(),
            token,
            max_guests,
        };
        let _ = control.0.send(created);
        let session = Hosted {
            token,
            number,
            control: Some(control),
            guests: HashMap::new(),
        };
        sessions.insert(code.clone(), session);
        let open = sessions.len();
        (self.log)(format!("A session was created, {open} open."));
        Ok(code)
    }
}

/// Returns whether the host has ended the session, instead of losing the connection.
fn wait_for_close(stream: &mut TcpStream, opener: &mut Opener) -> bool {
    loop {
        match read_message(stream, opener, HELLO) {
            Ok(FromHost::Close) => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
}

/// Sends everything from the channel until it closes.
fn write_control(mut stream: TcpStream, mut sealer: Sealer, messages: Receiver<ToHost>) {
    loop {
        let message = match messages.recv_timeout(PING) {
            Ok(message) => message,
            Err(RecvTimeoutError::Timeout) => ToHost::Ping,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let sent = encode(&message).and_then(|m| stream.write_all(&sealer.seal(&m)));
        if sent.is_err() {
            break;
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_relays_do_not_know_udp() {
        #[derive(Serialize, Deserialize, Debug, PartialEq)]
        enum Old {
            Key(Vec<u8>),
            Rejected(String),
            Unavailable(String),
            Ready,
        }
        let bytes = postcard::to_stdvec(&Old::Ready).unwrap();
        assert!(matches!(
            postcard::from_bytes(&bytes),
            Ok(Reply::Ready(Added(None)))
        ));
        for number in [None, Some(u64::MAX)] {
            let bytes = postcard::to_stdvec(&Reply::Ready(Added(number))).unwrap();
            assert_eq!(postcard::from_bytes(&bytes), Ok(Old::Ready));
        }
    }

    #[test]
    fn hosts_and_relays_of_different_versions_fit_together() {
        #[derive(Serialize, Deserialize)]
        enum Old {
            Created { code: String, token: u64 },
        }
        let (code, token) = ("BCDFGH".to_owned(), 300);
        let old = Old::Created { code, token };
        let read = decode(encode(&old).unwrap(), HELLO).unwrap();
        let ToHost::Created {
            code, max_guests, ..
        } = read
        else {
            panic!("another message");
        };
        assert_eq!((code.as_str(), max_guests), ("BCDFGH", Added(None)));

        let max_guests = Added(Some(7));
        let new = encode(&ToHost::Created {
            code,
            token,
            max_guests,
        });
        let new = new.unwrap();
        let Old::Created { code, token } = decode(new.clone(), HELLO).unwrap();
        assert_eq!((code.as_str(), token), ("BCDFGH", 300));
        let read = decode(new, HELLO).unwrap();
        assert!(matches!(read, ToHost::Created { max_guests: n, .. } if n == max_guests));
    }

    #[test]
    fn invites_are_read_however_they_are_typed() {
        let split = |text| split_invite(text);
        assert_eq!(split("1.2.3.4:5"), ("1.2.3.4:5", None));
        let code = Some("K7QF2M".to_string());
        assert_eq!(split("a.example:5/K7Q-F2M"), ("a.example:5", code.clone()));
        assert_eq!(split("a.example/ k7qf2m "), ("a.example", code));
        assert!(is_code("k7q-f2m") && is_code(&pretty_code("K7QF2M")));
        assert!(!is_code("game-pc") && !is_code("1.2.3.4") && !is_code(""));
        assert_eq!(pretty_code("K7QF2M"), "K7Q-F2M");
        assert!(is_code(&random_text(CODE_LENGTH)));
    }

    #[test]
    fn guests_are_recognized_without_their_address() {
        let config = RelayConfig {
            address: Ipv4Addr::LOCALHOST,
            port: 0,
            password: "password".into(),
            ..Default::default()
        };
        let start = || Relay::start(config.clone(), |_| {}).unwrap();
        let (a, b) = (start(), start());
        let [one, two] = [[1, 2, 3, 4], [1, 2, 3, 5]].map(IpAddr::from);
        assert_eq!(a.shared.origin(7, one), a.shared.origin(7, one));
        assert_ne!(a.shared.origin(7, one), a.shared.origin(7, two));
        assert_ne!(a.shared.origin(7, one), a.shared.origin(8, one));
        assert_ne!(a.shared.origin(7, one), b.shared.origin(7, one));
    }

    #[test]
    fn the_pace_is_kept_by_all_together() {
        let pace = Pace {
            bytes_per_second: 1e6,
            next: Mutex::new(Instant::now()),
        };
        let start = Instant::now();
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| (0..5).for_each(|_| pace.wait(10_000)));
            }
        });
        // The first of them does not wait.
        assert!(start.elapsed() >= Duration::from_millis(189));
    }
}
