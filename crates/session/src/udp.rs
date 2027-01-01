//! What is urgent while testing together also goes over UDP.
//!
//! Everything is still sent over TCP. There, one lost packet holds up all others until it was sent
//! again. So each datagram has the last few steps or inputs once more, and whatever arrives first
//! counts. Without UDP, for example because of a firewall, nothing is different from before.
//!
//! A [`Lane`] belongs to one TCP connection and is encrypted with keys from the same exchange.
//! Datagram: id (u64), count (u64), encrypted content, tag. Through a relay, each side has an id of
//! its own, which the relay exchanges.

use crate::net::ToClient;
use crate::secure::{DatagramKeys, OVERHEAD};
use physics::{Input, Step};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Size of a datagram that fits through every usual connection in one piece
pub(crate) const MAX_SIZE: usize = 1200;
pub(crate) const ID: usize = 8;
/// How many datagrams in a row have the same step or input. If all are lost, TCP has to help.
pub(crate) const REPEATED: usize = 4;
/// How often a lane is used at least, so that routers keep it open
const INTERVAL: Duration = Duration::from_secs(1);
/// After how much silence it does not count as working
pub(crate) const SILENT: Duration = Duration::from_millis(3500);
const POLL: Duration = Duration::from_millis(200);
/// How often to try to get a port that somebody else may still use for a moment
const ATTEMPTS: u32 = 25;

#[derive(Serialize, Deserialize)]
pub(crate) enum FromGuest {
    /// With the time on the own clock in milliseconds
    Ping(u32),
    Inputs {
        /// How often the guest has asked to take part in the test
        joins: u32,
        /// Counts the inputs of the whole connection.
        first: u32,
        inputs: Vec<(i32, [Input; 2])>,
    },
}

#[derive(Serialize, Deserialize)]
pub(crate) enum FromHost {
    /// Only keeps it open.
    Hello,
    Pong(u32),
    Steps {
        /// How many of the messages from [`changes_game`] come before the last step
        after: u32,
        steps: Vec<Step>,
    },
    /// See [`ToClient::Early`]
    Early {
        place: u8,
        tick: i32,
        inputs: [Input; 2],
    },
}

/// Whether the steps after this message do not make sense without it
pub(crate) fn changes_game(message: &ToClient) -> bool {
    matches!(
        message,
        ToClient::Game { .. } | ToClient::GameMap { .. } | ToClient::NewMap { .. }
    )
}

type Greeting = Box<dyn Fn() -> Vec<u8> + Send + Sync>;
type Receive = Box<dyn Fn(&Lane, &[u8]) + Send + Sync>;

/// The connection of one guest
pub(crate) struct Lane {
    id: u64,
    keys: Mutex<DatagramKeys>,
    /// Where the other side is. The host learns that from the first datagram.
    peer: Mutex<Option<SocketAddr>>,
    /// Nobody else can be the other side.
    from: IpAddr,
    heard: Mutex<Option<Instant>>,
    /// What to send every now and then to keep it open
    greeting: Option<Greeting>,
    receive: Receive,
    socket: Arc<OnceLock<UdpSocket>>,
}

impl Lane {
    pub fn send<T: Serialize>(&self, message: &T) {
        if let Ok(content) = postcard::to_stdvec(message) {
            self.send_encoded(&content);
        }
    }

    /// Whether something has arrived lately
    pub fn works(&self) -> bool {
        let heard = *self.heard.lock().unwrap();
        heard.is_some_and(|h| h.elapsed() < SILENT)
    }

    fn send_encoded(&self, content: &[u8]) {
        let peer = *self.peer.lock().unwrap();
        let (Some(peer), Some(socket)) = (peer, self.socket.get()) else {
            return;
        };
        if content.len() + ID + OVERHEAD > MAX_SIZE {
            return;
        }
        let mut datagram = self.id.to_le_bytes().to_vec();
        datagram.extend(self.keys.lock().unwrap().seal(content));
        // If it gets lost, TCP still has it.
        let _ = socket.send_to(&datagram, peer);
    }
}

/// A socket and everybody who is reached through it
pub(crate) struct Post {
    socket: Arc<OnceLock<UdpSocket>>,
    lanes: Mutex<HashMap<u64, Arc<Lane>>>,
    stopping: AtomicBool,
}

/// What a new lane needs besides its keys
pub(crate) struct Route {
    pub id: u64,
    pub from: IpAddr,
    /// If it is known from the start
    pub peer: Option<SocketAddr>,
}

impl Post {
    /// Uses this address as soon as it is free, until it is stopped.
    pub fn open(address: SocketAddr) -> Arc<Self> {
        let post = Arc::new(Self {
            socket: Arc::default(),
            lanes: Mutex::default(),
            stopping: AtomicBool::new(false),
        });
        let running = post.clone();
        std::thread::spawn(move || running.run(address));
        post
    }

    /// For connecting to this address
    pub fn towards(peer: SocketAddr) -> Arc<Self> {
        let address: IpAddr = match peer.ip() {
            IpAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
            IpAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
        };
        Self::open((address, 0).into())
    }

    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        self.lanes.lock().unwrap().clear();
    }

    pub fn add(
        &self,
        route: Route,
        keys: DatagramKeys,
        greeting: Option<Greeting>,
        receive: impl Fn(&Lane, &[u8]) + Send + Sync + 'static,
    ) -> Arc<Lane> {
        let lane = Arc::new(Lane {
            id: route.id,
            keys: Mutex::new(keys),
            peer: Mutex::new(route.peer),
            from: route.from,
            heard: Mutex::default(),
            greeting,
            receive: Box::new(receive),
            socket: self.socket.clone(),
        });
        self.lanes.lock().unwrap().insert(route.id, lane.clone());
        lane
    }

    pub fn remove(&self, lane: &Lane) {
        self.lanes.lock().unwrap().remove(&lane.id);
    }

    fn run(&self, address: SocketAddr) {
        let socket = (0..ATTEMPTS).find_map(|_| {
            if self.stopping.load(Ordering::Relaxed) {
                return None;
            }
            let wait = |_| std::thread::sleep(POLL);
            UdpSocket::bind(address).map_err(wait).ok()
        });
        let Some(socket) = socket else { return };
        if socket.set_read_timeout(Some(POLL)).is_err() {
            return;
        }
        let socket = self.socket.get_or_init(|| socket);
        let mut buffer = [0; 2048];
        let mut greeted = Instant::now() - INTERVAL.min(POLL);
        let mut due = greeted;
        while !self.stopping.load(Ordering::Relaxed) {
            if due <= Instant::now() {
                greeted = Instant::now();
                let lanes: Vec<_> = self.lanes.lock().unwrap().values().cloned().collect();
                for lane in &lanes {
                    if let Some(greeting) = &lane.greeting {
                        lane.send_encoded(&greeting());
                    }
                }
                // Somebody new does not wait long.
                due = greeted + if lanes.is_empty() { POLL } else { INTERVAL };
            }
            match socket.recv_from(&mut buffer) {
                Ok((size, from)) => self.receive(&buffer[..size], from),
                // Windows tells here that nobody has listened to an earlier datagram.
                Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    }

    fn receive(&self, datagram: &[u8], from: SocketAddr) {
        let Some((id, content)) = datagram.split_first_chunk::<ID>() else {
            return;
        };
        let lane = self
            .lanes
            .lock()
            .unwrap()
            .get(&u64::from_le_bytes(*id))
            .cloned();
        let Some(lane) = lane.filter(|l| l.from == from.ip()) else {
            return;
        };
        let content = lane.keys.lock().unwrap().open(content);
        let Some(content) = content else { return };
        *lane.peer.lock().unwrap() = Some(from);
        *lane.heard.lock().unwrap() = Some(Instant::now());
        (lane.receive)(&lane, &content);
    }
}

/// The last steps of the game, for those who did not get them yet. After a short delay, the host
/// plays several at once, so they are kept the way they were played.
#[derive(Default)]
pub(crate) struct Recent(VecDeque<Vec<Step>>);

impl Recent {
    pub fn push(&mut self, steps: &[Step]) {
        if steps.is_empty() {
            return;
        }
        self.0.push_back(steps.to_vec());
        if self.0.len() > REPEATED {
            self.0.pop_front();
        }
    }

    /// All of the newest, and as many of those before as fit
    pub fn messages(&self, after: u32) -> Vec<FromHost> {
        // The other parts of the message are a few bytes.
        const SPACE: usize = MAX_SIZE - ID - OVERHEAD - 16;
        let mut parts = VecDeque::from([VecDeque::new()]);
        let mut left = SPACE;
        let mut needed = self.0.back().map_or(0, Vec::len);
        for step in self.0.iter().rev().flat_map(|steps| steps.iter().rev()) {
            let size = postcard::to_stdvec(step).map_or(usize::MAX, |s| s.len());
            if size > left {
                // Only TCP can send what is too large for a whole datagram.
                if needed == 0 || size > SPACE {
                    break;
                }
                parts.push_front(VecDeque::new());
                left = SPACE;
            }
            left -= size;
            needed = needed.saturating_sub(1);
            parts[0].push_front(step.clone());
        }
        let parts = parts.into_iter().filter(|steps| !steps.is_empty());
        let message = |steps: VecDeque<Step>| FromHost::Steps {
            after,
            steps: steps.into(),
        };
        parts.map(message).collect()
    }
}

/// Puts the steps of both ways in order.
#[derive(Default)]
pub(crate) struct Merge {
    /// How many messages have come that change the game
    changes: u32,
    /// The last step since the whole game has arrived
    last: Option<i32>,
}

impl Merge {
    /// Whether a message that came over TCP is new
    pub fn is_new(&mut self, message: &ToClient) -> bool {
        if changes_game(message) {
            self.changes += 1;
            if !matches!(message, ToClient::GameMap { .. }) {
                self.last = None;
            }
        }
        let ToClient::Step(step) = message else {
            return true;
        };
        let is_new = self.last.is_none_or(|last| step.tick > last);
        if is_new {
            self.last = Some(step.tick);
        }
        is_new
    }

    /// The steps from a datagram that are next. If some are missing, they come over TCP.
    pub fn next(&mut self, after: u32, steps: Vec<Step>) -> Vec<Step> {
        let Some(last) = self.last.as_mut().filter(|_| after == self.changes) else {
            return vec![];
        };
        let mut new = vec![];
        for step in steps {
            if last.checked_add(1) == Some(step.tick) {
                *last = step.tick;
                new.push(step);
            }
        }
        new
    }
}

/// The inputs a guest has sent, which all go over TCP as well
#[derive(Default)]
pub(crate) struct Inputs {
    joins: u32,
    count: u32,
    last: VecDeque<(i32, [Input; 2])>,
    /// How often the last one can still be repeated
    repeats: usize,
}

impl Inputs {
    pub fn join(&mut self) {
        self.joins += 1;
        self.last.clear();
    }

    pub fn push(&mut self, tick: i32, inputs: [Input; 2]) -> FromGuest {
        self.count += 1;
        self.last.push_back((tick, inputs));
        if self.last.len() > REPEATED {
            self.last.pop_front();
        }
        self.repeats = REPEATED - 1;
        self.message()
    }

    /// Somebody who keeps a key pressed sends nothing new, so this makes sure that it has arrived.
    pub fn repeat(&mut self) -> Option<FromGuest> {
        self.repeats = self.repeats.checked_sub(1)?;
        (!self.last.is_empty()).then(|| self.message())
    }

    fn message(&self) -> FromGuest {
        FromGuest::Inputs {
            joins: self.joins,
            first: self.count - self.last.len() as u32,
            inputs: self.last.iter().copied().collect(),
        }
    }
}

/// Which inputs of a guest the host has seen
#[derive(Default)]
pub(crate) struct Counted {
    joins: u32,
    /// How many have come over TCP
    arrived: u32,
    /// The number of the next one that is new
    next: u32,
}

impl Counted {
    pub fn join(&mut self) {
        self.joins += 1;
    }

    /// Whether the next one that came over TCP is new
    pub fn is_new(&mut self) -> bool {
        self.arrived += 1;
        let is_new = self.arrived > self.next;
        self.next = self.next.max(self.arrived);
        is_new
    }

    /// Those from a datagram that are new. Before the host knows that somebody takes part, they
    /// would have no effect.
    pub fn new_ones<T>(&mut self, joins: u32, first: u32, inputs: Vec<T>) -> Vec<T> {
        if joins != self.joins {
            return vec![];
        }
        let known = self.next.saturating_sub(first) as usize;
        let end = first.saturating_add(inputs.len() as u32);
        self.next = self.next.max(end);
        inputs.into_iter().skip(known).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(tick: i32) -> Step {
        Step {
            tick,
            acts: vec![],
            inputs: vec![],
            check: None,
        }
    }

    fn ticks(steps: Vec<Step>) -> Vec<i32> {
        steps.iter().map(|s| s.tick).collect()
    }

    #[test]
    fn steps_come_once_and_in_order() {
        let mut merge = Merge::default();
        let steps = |ticks: &[i32]| ticks.iter().map(|t| step(*t)).collect::<Vec<_>>();
        let game = ToClient::Game {
            place: 0,
            state: vec![],
        };
        let tcp = |merge: &mut Merge, tick| merge.is_new(&ToClient::Step(step(tick)));
        assert!(merge.is_new(&game));
        // Only TCP tells where it starts.
        assert!(merge.next(1, steps(&[5, 6])).is_empty());
        assert!(tcp(&mut merge, 5));
        assert_eq!(ticks(merge.next(1, steps(&[4, 5, 6, 7]))), [6, 7]);
        assert!(!tcp(&mut merge, 6) && !tcp(&mut merge, 7));
        // 8 is missing.
        assert!(merge.next(1, steps(&[9, 10])).is_empty());
        assert!(tcp(&mut merge, 8));
        assert_eq!(ticks(merge.next(1, steps(&[8, 9, 10]))), [9, 10]);
        // The change of the map has to come first.
        assert!(merge.next(2, steps(&[10, 11])).is_empty());
        assert!(merge.is_new(&ToClient::GameMap { tick: 20 }));
        assert!(merge.next(1, steps(&[10, 11])).is_empty());
        assert_eq!(ticks(merge.next(2, steps(&[10, 11]))), [11]);
        // The whole game again, which is older than the last step
        assert!(merge.is_new(&game));
        assert!(tcp(&mut merge, 10));
    }

    #[test]
    fn inputs_count_once() {
        let mut sent = Inputs::default();
        let mut counted = Counted::default();
        let receive = |counted: &mut Counted, message| {
            let FromGuest::Inputs {
                joins,
                first,
                inputs,
            } = message
            else {
                panic!("not inputs");
            };
            let new = counted.new_ones(joins, first, inputs);
            new.iter().map(|(tick, _)| *tick).collect::<Vec<_>>()
        };
        sent.join();
        let first = sent.push(1, Default::default());
        // The host does not know yet that they take part.
        assert!(receive(&mut counted, first).is_empty());
        counted.join();
        assert!(counted.is_new());
        sent.push(2, Default::default());
        let third = sent.push(3, Default::default());
        assert_eq!(receive(&mut counted, third), [2, 3]);
        assert!(!counted.is_new() && !counted.is_new());
        // TCP is faster.
        let fourth = sent.push(4, Default::default());
        assert!(counted.is_new());
        assert!(receive(&mut counted, fourth).is_empty());
        for _ in 1..REPEATED {
            assert!(receive(&mut counted, sent.repeat().unwrap()).is_empty());
        }
        assert!(sent.repeat().is_none());
    }

    /// The steps in each datagram
    fn sent(recent: &Recent) -> Vec<Vec<i32>> {
        let steps = |message: FromHost| {
            let bytes = postcard::to_stdvec(&message).unwrap().len();
            assert!(bytes + ID + OVERHEAD <= MAX_SIZE);
            match message {
                FromHost::Steps { steps, .. } => ticks(steps),
                _ => panic!("not steps"),
            }
        };
        recent.messages(u32::MAX).into_iter().map(steps).collect()
    }

    fn large(tick: i32) -> Step {
        let input = Input {
            target: [-100_000, 100_000],
            ..Default::default()
        };
        let inputs = (0..40).map(|id| (id, input)).collect();
        Step {
            inputs,
            ..step(tick)
        }
    }

    #[test]
    fn steps_are_repeated_after_a_delay() {
        let mut recent = Recent::default();
        assert!(sent(&recent).is_empty());
        recent.push(&[step(1)]);
        let delayed: Vec<_> = (2..12).map(step).collect();
        recent.push(&delayed);
        // However many came at once, all can get lost until the last time.
        for tick in 12..11 + REPEATED as i32 {
            recent.push(&[step(tick)]);
        }
        let last = 10 + REPEATED as i32;
        assert_eq!(sent(&recent), [(2..=last).collect::<Vec<_>>()]);
        recent.push(&[]);
        recent.push(&[step(last + 1)]);
        assert_eq!(sent(&recent), [(12..=last + 1).collect::<Vec<_>>()]);
    }

    #[test]
    fn messages_fit_into_datagrams() {
        let mut recent = Recent::default();
        for tick in 0..10 {
            recent.push(&[large(tick)]);
        }
        // Older ones are left out, as they were sent before.
        let steps = sent(&recent);
        assert_eq!(steps.len(), 1);
        assert!((1..REPEATED).contains(&steps[0].len()));
        // New ones are not.
        let delayed: Vec<_> = (10..20).map(large).collect();
        recent.push(&delayed);
        let steps = sent(&recent);
        assert!(steps.len() > 1);
        let all = steps.concat();
        assert!(all[0] <= 10 && all.is_sorted() && all.last() == Some(&19));
    }
}
