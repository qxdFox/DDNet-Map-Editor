//! The coop side of the editor: hosting, joining and showing the others.

use crate::app::Editor;
use crate::documents::Document;
use crate::key_store::{Answer, KeyStore};
use crate::smooth::{INTERVAL, Track};
use ddmap::Id;
use eframe::egui::*;
use session::net::*;
use session::relay_host::RelayLogin;
use session::{Op, Session};
use std::collections::{BTreeMap, VecDeque};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

mod chat;
pub use chat::{Chat, append_colored};
mod window;

/// How long tiles light up after somebody else has changed them
const HIGHLIGHT: Duration = Duration::from_millis(250);
const MAX_HIGHLIGHTS: usize = 1000;

pub struct Peer {
    pub name: String,
    /// What they are doing right now, moved smoothly
    pub cursor: Option<Cursor>,
    pub held: Option<Held>,
    can_edit: bool,
    /// Their ping in milliseconds
    pub latency: Option<u32>,
    track: Track,
}

impl Peer {
    fn new(name: String, can_edit: bool, cursor: Option<Cursor>, held: Option<Held>) -> Self {
        Self {
            name,
            cursor,
            held,
            can_edit,
            latency: None,
            track: Track::new(cursor),
        }
    }
}

/// Tiles that somebody else has just changed
pub struct Highlight {
    pub layer: Id,
    /// x, y, width, height
    pub area: [i32; 4],
    pub color: Color32,
    since: Instant,
}

impl Highlight {
    /// From 1 to 0
    pub fn strength(&self) -> f32 {
        1.0 - self.since.elapsed().div_duration_f32(HIGHLIGHT).min(1.0)
    }
}

/// Combines tiles into rectangles as far as possible without searching for the best way.
fn areas<T>(cells: &[(u16, u16, T)]) -> Vec<[i32; 4]> {
    let mut rows: Vec<[i32; 4]> = vec![];
    for (x, y, _) in cells {
        let (x, y) = (*x as i32, *y as i32);
        match rows.last_mut() {
            Some(row) if row[1] == y && x == row[0] + row[2] => row[2] += 1,
            // Undoing goes through the tiles backwards.
            Some(row) if row[1] == y && x == row[0] - 1 => (row[0], row[2]) = (x, row[2] + 1),
            _ => rows.push([x, y, 1, 1]),
        }
    }
    let mut areas: Vec<[i32; 4]> = vec![];
    for row in rows {
        match areas.last_mut() {
            Some(a) if [a[0], a[2]] == [row[0], row[2]] && row[1] == a[1] + a[3] => a[3] += 1,
            Some(a) if [a[0], a[2]] == [row[0], row[2]] && row[1] == a[1] - 1 => {
                (a[1], a[3]) = (row[1], a[3] + 1);
            }
            _ => areas.push(row),
        }
    }
    areas
}

pub struct Coop {
    /// The map that is shared. When joining, it is known once it has arrived.
    document: Option<u64>,
    /// The number of that map
    number: u32,
    /// This host shares another map, and what arrives until then belongs to the one before.
    is_changing: bool,
    pub client: Client,
    address: String,
    login: Login,
    /// For coming back after the connection was lost
    resume: Option<Resume>,
    /// When to connect again, and how often that has failed
    retry: Option<Instant>,
    failed: u32,
    server: Option<Server>,
    /// The address of the relay, if this one hosts through it
    relay: Option<String>,
    /// Own client number, while connected
    id: Option<u32>,
    /// Whose view is shown, and where it was last
    following: Option<(u32, Option<View>)>,
    /// Otherwise the host only lets this one watch.
    can_edit: bool,
    /// The session is locked, and the host has not let this one in yet.
    waiting: bool,
    /// Who waits for this host to be let in
    pub requests: Vec<(u32, String)>,
    /// How many people were removed by this host
    removed: usize,
    /// How many can be in the session, or 0 if that is not known
    places: u32,
    pub peers: BTreeMap<u32, Peer>,
    pub highlights: Vec<Highlight>,
    /// Edits that wait until the cursors are where they were made, with the time for each. They
    /// keep their order, so that the map stays the same for everybody.
    delayed: VecDeque<(f64, ToClient)>,
    last_cursor: Option<Cursor>,
    last_held: Option<Held>,
    last_sent: Instant,
    start: Instant,
}

/// Whether following `next` leads back to `own`, so that nobody would decide where to look.
fn leads_back(own: u32, mut next: u32, following: impl Fn(u32) -> Option<u32>) -> bool {
    // There can also be such a circle among the others.
    for _ in 0..64 {
        match following(next) {
            Some(id) if id == own => return true,
            Some(id) => next = id,
            None => return false,
        }
    }
    false
}

impl Coop {
    /// Whom somebody else follows
    fn followed_by(&self, id: u32) -> Option<u32> {
        self.peers.get(&id)?.track.latest()?.view.following
    }

    fn leads_back(&self, id: u32) -> bool {
        self.id
            .is_some_and(|own| leads_back(own, id, |id| self.followed_by(id)))
    }

    pub fn own_id(&self) -> Option<u32> {
        self.id
    }

    pub fn is_connected(&self) -> bool {
        self.id.is_some()
    }

    /// Forgets the others and tries again a little later.
    fn connection_lost(&mut self) {
        self.id = None;
        self.peers.clear();
        self.requests.clear();
        self.highlights.clear();
        self.retry = Some(Instant::now() + Duration::from_secs(1 << self.failed.min(3)));
        self.failed += 1;
    }

    /// Connects again when it is time to.
    fn reconnect(&mut self, ctx: &Context) {
        let Some(at) = self.retry else { return };
        let wait = at.saturating_duration_since(Instant::now());
        if wait > Duration::ZERO {
            return ctx.request_repaint_after(wait);
        }
        self.retry = None;
        let wake = ctx.clone();
        self.client = Client::connect(
            self.address.clone(),
            self.login.clone(),
            self.resume,
            move || wake.request_repaint(),
        );
    }
}

pub struct Form {
    pub open: bool,
    /// Which part of the window is shown
    joining: bool,
    address: String,
    password: String,
    /// Never in the settings, as they are not a safe place for it
    relay_password: String,
    key_store: KeyStore,
    /// Whether the relay has not said yet if the key is right
    tries_key: bool,
    /// Why the last session did not start or has ended
    problem: Option<String>,
    /// Whether new guests can edit when hosting
    guests_can_edit: bool,
    /// Whether new guests have to wait until the host lets them in
    locked: bool,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            open: false,
            joining: false,
            address: String::new(),
            password: String::new(),
            relay_password: String::new(),
            key_store: KeyStore::default(),
            tries_key: false,
            problem: None,
            guests_can_edit: true,
            locked: false,
        }
    }
}

pub fn peer_color(id: u32) -> Color32 {
    ecolor::Hsva::new((id as f32 * 0.618).fract(), 0.75, 1.0, 1.0).into()
}

impl Editor {
    fn connect(&mut self, address: String, host: Option<Server>) {
        let relayed = host.as_ref().is_some_and(|h| h.relay_status().is_some());
        let relay = relayed.then(|| self.settings.relay_address.trim().to_owned());
        let document = host.is_some().then_some(self.doc.id);
        let login = Login {
            name: self.settings.coop_name.clone(),
            password: self.coop_form.password.clone(),
            host_token: host.as_ref().map(Server::host_token),
            udp: self.settings.use_udp,
        };
        let ctx = self.ctx.clone();
        self.coop = Some(Coop {
            document,
            number: 0,
            is_changing: false,
            client: Client::connect(address.clone(), login.clone(), None, move || {
                ctx.request_repaint()
            }),
            address,
            login,
            resume: None,
            retry: None,
            failed: 0,
            server: host,
            relay,
            id: None,
            following: None,
            can_edit: true,
            waiting: false,
            requests: vec![],
            removed: 0,
            places: 0,
            peers: BTreeMap::new(),
            highlights: vec![],
            delayed: VecDeque::new(),
            last_cursor: None,
            last_held: None,
            last_sent: Instant::now(),
            start: Instant::now(),
        });
    }

    /// Gets the key of the relay out of the password store, if it should be there.
    fn load_relay_key(&mut self) {
        let form = &mut self.coop_form;
        let is_wanted = form.open && !form.joining && self.settings.use_relay;
        if is_wanted && self.settings.remember_relay_key {
            let ctx = self.ctx.clone();
            form.key_store.load(move || ctx.request_repaint());
        }
        match form.key_store.answer() {
            // What was typed in the meantime is newer.
            Some(Answer::Key(key)) if form.relay_password.is_empty() => form.relay_password = key,
            Some(Answer::Problem(problem)) => self.notify(problem),
            _ => {}
        }
    }

    /// The relay has accepted the key.
    fn save_relay_key(&mut self) {
        let form = &mut self.coop_form;
        if std::mem::take(&mut form.tries_key) && self.settings.remember_relay_key {
            let ctx = self.ctx.clone();
            let wake = move || ctx.request_repaint();
            form.key_store.save(&form.relay_password, wake);
        }
    }

    fn host(&mut self) {
        self.doc.session.end_group();
        let form = &self.coop_form;
        let port = self.settings.coop_port as u16;
        // Scripted test runs must not be reachable from outside.
        let interface = if cfg!(feature = "script") {
            Ipv4Addr::LOCALHOST
        } else {
            Ipv4Addr::UNSPECIFIED
        };
        let (map, password) = (self.doc.session.map().clone(), form.password.clone());
        let server = if self.settings.use_relay {
            let login = RelayLogin {
                address: self.settings.relay_address.trim().to_owned(),
                password: form.relay_password.trim().to_owned(),
            };
            let ctx = self.ctx.clone();
            Server::start_relayed(map, password, login, move || ctx.request_repaint())
                .map_err(|e| format!("Could not host: {e}"))
        } else {
            Server::start(map, interface, port, password)
                .map_err(|e| format!("Could not host on port {port}: {e}"))
        };
        match server {
            Ok(server) => {
                self.coop_form.tries_key = self.settings.use_relay;
                server.set_guest_access(self.coop_form.guests_can_edit);
                server.set_locked(self.coop_form.locked);
                if self.settings.use_udp {
                    server.use_udp();
                }
                let address = format!("127.0.0.1:{}", server.port());
                self.start_history(server.history());
                // From here on, edits are collected for the server.
                self.doc.session.go_online();
                self.connect(address, Some(server));
            }
            Err(problem) => self.coop_failed(problem),
        }
    }

    /// The window shows it as well, as the hint of the button below the mouse covers messages.
    fn coop_failed(&mut self, problem: String) {
        self.coop_form.problem = Some(problem.clone());
        self.notify(problem);
    }

    /// Applies the edits of others that are due.
    fn apply_edits(&mut self, now: f64) {
        while let Some(coop) = &mut self.coop {
            let Some((due, _)) = coop.delayed.front() else {
                return;
            };
            if *due > now {
                let wait = Duration::from_secs_f64(due - now);
                return self.ctx.request_repaint_after(wait);
            }
            match coop.delayed.pop_front() {
                Some((_, ToClient::Op { client, seq, op })) => self.apply_edit(client, seq, &op),
                Some((_, ToClient::Denied { seq })) => {
                    if let Some(session) = self.shared_session() {
                        session.deny(seq);
                    }
                }
                _ => {}
            }
        }
    }

    fn apply_edit(&mut self, client: u32, seq: u64, op: &Op) {
        let Some(coop) = &mut self.coop else { return };
        if coop.id == Some(client) {
            if let Some(session) = self.shared_session() {
                session.acknowledge(seq);
            }
            return;
        }
        if let Op::SetCells { layer, cells } = op {
            let highlight = |area| Highlight {
                layer: *layer,
                area,
                color: peer_color(client),
                since: Instant::now(),
            };
            let new = areas(cells).into_iter().map(highlight);
            coop.highlights.extend(new);
            let excess = coop.highlights.len().saturating_sub(MAX_HIGHLIGHTS);
            coop.highlights.drain(..excess);
        }
        if let Some(session) = self.shared_session() {
            session.receive(op);
        }
    }

    pub fn leave_coop(&mut self) {
        self.end_together();
        self.apply_edits(f64::INFINITY);
        let document = self.coop.take().and_then(|c| c.document);
        if let Some(document) = document.and_then(|id| self.document_mut(id)) {
            document.session.go_offline();
        }
    }

    /// Lets go of the shared map, which stays open.
    fn leave_map(&mut self) {
        self.apply_edits(f64::INFINITY);
        self.end_together();
        if let Some(session) = self.shared_session() {
            session.go_offline();
        }
        if let Some(coop) = &mut self.coop {
            coop.document = None;
            coop.highlights.clear();
            // They have not done anything in the new one yet.
            for peer in coop.peers.values_mut() {
                (peer.cursor, peer.held, peer.track) = (None, None, Track::new(None));
            }
            (coop.last_cursor, coop.last_held) = (None, None);
        }
    }

    /// The map of the host has arrived, which can be another one than before.
    fn open_shared(&mut self, map: ddmap::Map) {
        if let Some(session) = self.shared_session() {
            session.go_offline();
        }
        self.stop_playing();
        let mut session = Session::new(map);
        session.go_online();
        let document = Document::new(session, None);
        if let Some(coop) = &mut self.coop {
            coop.document = Some(document.id);
        }
        self.open(document);
    }

    /// Whether this is the host, and whether another map can be shared right now
    pub fn can_share(&self) -> Option<bool> {
        let coop = self.coop.as_ref()?;
        coop.server.as_ref()?;
        Some(coop.document.is_some() && coop.is_connected() && !coop.is_changing)
    }

    /// Shares the map of this tab instead of the one before.
    pub fn share_this_map(&mut self) {
        self.leave_map();
        self.doc.session.end_group();
        let map = self.doc.session.map().clone();
        let Some(coop) = &mut self.coop else { return };
        let Some(server) = &mut coop.server else {
            return;
        };
        server.change_map(map);
        let history = server.history();
        coop.document = Some(self.doc.id);
        coop.number += 1;
        coop.is_changing = true;
        self.start_history(history);
        self.doc.session.go_online();
    }

    pub fn shared_document(&self) -> Option<u64> {
        self.coop.as_ref()?.document
    }

    /// Whether a map is the one that is edited together with others
    pub fn is_shared(&self, document: u64) -> bool {
        let coop = self.coop.as_ref();
        coop.is_some_and(|c| c.document == Some(document))
    }

    /// The coop session, if its map is the one that is shown
    pub fn shown_coop(&self) -> Option<&Coop> {
        self.coop
            .as_ref()
            .filter(|c| c.document == Some(self.doc.id))
    }

    fn shared_session(&mut self) -> Option<&mut Session> {
        let document = self.coop.as_ref()?.document?;
        Some(&mut self.document_mut(document)?.session)
    }

    /// Stops hosting if the relay did not even let it start.
    fn check_relay(&mut self) {
        let server = self.coop.as_ref().and_then(|c| c.server.as_ref());
        let status = server.and_then(Server::relay_status);
        if status.as_ref().is_some_and(|s| s.code.is_some()) {
            self.save_relay_key();
        }
        let failed = status.filter(|s| s.has_failed && s.code.is_none());
        if let Some(problem) = failed.and_then(|s| s.problem) {
            self.leave_coop();
            self.coop_failed(format!("Could not host through the relay: {problem}"));
        }
    }

    pub fn update_coop(&mut self) {
        self.check_relay();
        while let Some(message) = self.coop.as_ref().and_then(|c| c.client.poll()) {
            // These end or replace the map, which must not miss anything then.
            if matches!(
                message,
                Err(_) | Ok(ToClient::Welcome { .. } | ToClient::NewMap { .. })
            ) {
                self.apply_edits(f64::INFINITY);
            }
            let coop = self.coop.as_mut().unwrap();
            let is_outdated = coop.is_changing
                && matches!(
                    message,
                    Ok(ToClient::Op { .. }
                        | ToClient::Denied { .. }
                        | ToClient::Cursor { .. }
                        | ToClient::Held { .. }
                        | ToClient::Game { .. }
                        | ToClient::GameMap { .. }
                        | ToClient::Step(_)
                        | ToClient::Early { .. }
                        | ToClient::Seen(_)
                        | ToClient::Testers(_))
                );
            if is_outdated {
                continue;
            }
            match message {
                Err(Ended::Lost(reason)) if coop.resume.is_some() => {
                    let first = coop.is_connected();
                    coop.connection_lost();
                    self.end_together();
                    if first {
                        self.notify(format!("Coop: {reason} Reconnecting..."));
                    }
                }
                Err(ended) => {
                    self.leave_coop();
                    self.coop_failed(format!("Coop: {}", ended.reason()));
                }
                Ok(ToClient::Welcome {
                    client,
                    token,
                    applied,
                    can_edit,
                    map,
                    number,
                    ids,
                    places,
                    peers,
                }) => {
                    coop.places = places;
                    coop.id = Some(client);
                    coop.waiting = false;
                    let returned = coop.resume.replace(Resume { client, token }).is_some();
                    coop.failed = 0;
                    coop.can_edit = can_edit;
                    // The others have to hear about them again.
                    (coop.last_cursor, coop.last_held) = (None, None);
                    let peer = |p: PeerInfo| {
                        let peer = Peer::new(p.name, p.can_edit, p.cursor, p.held);
                        (p.client, peer)
                    };
                    coop.peers = peers.into_iter().map(peer).collect();
                    coop.is_changing = false;
                    let is_same = std::mem::replace(&mut coop.number, number) == number;
                    if let Some(map) = map {
                        if returned && is_same {
                            if let Some(session) = self.shared_session() {
                                session.rejoin(*map, ids, applied);
                                session.set_read_only(!can_edit);
                            }
                            self.notify("Coop: connected again".into());
                            continue;
                        }
                        self.open_shared(*map);
                    }
                    if let Some(session) = self.shared_session() {
                        session.set_client(ids);
                        session.set_read_only(!can_edit);
                    }
                    self.notify(match can_edit {
                        true => "Coop: connected".into(),
                        false => "Coop: connected. You can only watch.".into(),
                    });
                }
                Ok(ToClient::NewMap { number, ids, map }) => {
                    (coop.number, coop.is_changing) = (number, false);
                    let can_edit = coop.can_edit;
                    if let Some(map) = map {
                        self.stop_playing();
                        self.leave_map();
                        self.open_shared(*map);
                        self.notify("Coop: The host shares another map now.".into());
                    }
                    if let Some(session) = self.shared_session() {
                        session.set_client(ids);
                        session.set_read_only(!can_edit);
                    }
                }
                Ok(ToClient::Cursor {
                    client,
                    time,
                    cursor,
                }) => {
                    if let Some(peer) = coop.peers.get_mut(&client) {
                        let now = coop.start.elapsed().as_secs_f64();
                        peer.track.push(now, time as f64 / 1000.0, cursor);
                    }
                }
                Ok(ToClient::Held { client, held }) => {
                    if let Some(peer) = coop.peers.get_mut(&client) {
                        peer.held = held;
                    }
                }
                Ok(ToClient::Latency { client, millis }) => {
                    if let Some(peer) = coop.peers.get_mut(&client) {
                        peer.latency = Some(millis);
                    }
                }
                Ok(ToClient::Joined {
                    client,
                    name,
                    can_edit,
                }) => {
                    self.chat.note(format!("{name} joined"));
                    self.log.push(format!("Coop: {name} joined"));
                    self.message = Some((format!("{name} joined"), Instant::now()));
                    coop.peers
                        .insert(client, Peer::new(name, can_edit, None, None));
                }
                Ok(ToClient::Access { client, can_edit }) => {
                    if let Some(peer) = coop.peers.get_mut(&client) {
                        peer.can_edit = can_edit;
                    }
                    if coop.id == Some(client) && coop.can_edit != can_edit {
                        coop.can_edit = can_edit;
                        if let Some(session) = self.shared_session() {
                            session.set_read_only(!can_edit);
                        }
                        self.notify(match can_edit {
                            true => "Coop: The host lets you edit now.".into(),
                            false => "Coop: The host only lets you watch now.".into(),
                        });
                    }
                }
                Ok(ToClient::Waiting) => coop.waiting = true,
                Ok(ToClient::Requests(requests)) => {
                    let is_new = |r: &&(u32, String)| !coop.requests.contains(r);
                    let new = requests.iter().find(is_new).map(|r| r.1.clone());
                    coop.requests = requests;
                    if let Some(name) = new {
                        self.notify(format!("Coop: {name} wants to join"));
                    }
                }
                Ok(ToClient::Game { place, state }) => {
                    self.apply_edits(f64::INFINITY);
                    self.receive_game(place, &state);
                }
                Ok(ToClient::GameMap { tick }) => {
                    // The edits before it belong to the map of this tick.
                    self.apply_edits(f64::INFINITY);
                    self.receive_game_map(tick);
                }
                Ok(ToClient::Step(step)) => self.receive_step(&step),
                Ok(ToClient::Early {
                    place,
                    tick,
                    inputs,
                }) => self.receive_early(place, tick, inputs),
                Ok(ToClient::Seen(seen)) => self.receive_seen(seen),
                Ok(ToClient::Testers(testers)) => self.receive_testers(testers),
                Ok(ToClient::Chat { client, text }) => {
                    let author = coop.author(client);
                    self.chat.message(author, &text);
                }
                Ok(message @ (ToClient::Op { .. } | ToClient::Denied { .. })) => {
                    let delay = match &message {
                        ToClient::Op { client, .. } => coop.peers.get(client),
                        _ => None,
                    };
                    let delay = delay.map_or(0.0, |p| p.track.delay());
                    let due = coop.start.elapsed().as_secs_f64() + delay;
                    let last = coop.delayed.back().map_or(0.0, |(last, _)| *last);
                    coop.delayed.push_back((due.max(last), message));
                }
                Ok(ToClient::Left { client }) => {
                    if let Some(peer) = coop.peers.remove(&client) {
                        self.chat.note(format!("{} left", peer.name));
                        self.notify(format!("Coop: {} left", peer.name));
                    }
                }
                Ok(
                    ToClient::Rejected(_) | ToClient::Closed | ToClient::Ping | ToClient::Pong(_),
                ) => {}
            }
        }
        if let Some(coop) = &self.coop {
            self.apply_edits(coop.start.elapsed().as_secs_f64());
        }
        if self.shared_session().is_some_and(Session::take_refused) {
            let text = "Coop: You can only watch. The host can let you edit.";
            let again = |(old, time): &(String, Instant)| {
                old == text && time.elapsed() < Duration::from_secs(3)
            };
            if !self.message.as_ref().is_some_and(again) {
                self.notify(text.into());
            }
        }
        if self.shared_session().is_some_and(Session::take_overtaken) {
            self.notify("Coop: Nothing was reverted, as others have changed it since.".into());
        }
        if let Some(coop) = &mut self.coop {
            coop.reconnect(&self.ctx);
            let now = coop.start.elapsed().as_secs_f64();
            for peer in coop.peers.values_mut() {
                peer.cursor = peer.track.advance(now);
            }
            coop.highlights.retain(|h| h.strength() > 0.0);
        }
        self.upload_hidden_changes();
    }

    /// Sends local edits and, not too often, what the mouse is doing.
    pub fn send_coop(&mut self, cursor: Option<Cursor>) {
        // Without a connection, edits wait in the session until it is back.
        if !self.coop.as_ref().is_some_and(Coop::is_connected) {
            return;
        }
        let shown = self.shown_coop().is_some();
        let is_typing = self.chat.is_open();
        let ops = self.shared_session().map(Session::take_outbox);
        let brush = self.selected_brush().filter(|_| shown);
        let held = brush.map(|b| Held::new(&b.tiles));
        let view = self.doc.camera.shared(self.following());
        let Some(coop) = &mut self.coop else { return };
        for (seq, op) in ops.unwrap_or_default() {
            let map = coop.number;
            coop.client.send(ToServer::Op { map, seq, op });
        }
        let wait = Duration::from_secs_f64(INTERVAL);
        if coop.last_sent.elapsed() < wait {
            return;
        }
        coop.last_sent = Instant::now();
        // The others do not see what happens on maps that are not shared.
        let cursor = match shown {
            // The view can also change while the mouse is somewhere else.
            true => cursor.or(coop.last_cursor).map(|c| Cursor {
                view,
                is_typing,
                ..c
            }),
            false => coop.last_cursor.map(|c| Cursor {
                layer: None,
                tool: Tool::Away,
                is_typing,
                ..c
            }),
        };
        if held != coop.last_held {
            coop.last_held.clone_from(&held);
            coop.client.send(ToServer::Held(held));
        }
        if let Some(cursor) = cursor.filter(|c| Some(c) != coop.last_cursor.as_ref()) {
            let time = coop.client.millis();
            coop.client.send(ToServer::Cursor { time, cursor });
            coop.last_cursor = Some(cursor);
        }
    }

    /// Whose view is shown instead of an own one
    pub fn following(&self) -> Option<u32> {
        Some(self.shown_coop()?.following?.0)
    }

    pub fn followed_name(&self) -> Option<&str> {
        let peer = self.shown_coop()?.peers.get(&self.following()?)?;
        Some(&peer.name)
    }

    /// Moves the camera to where the one who is followed looks.
    pub fn follow_view(&mut self) {
        // Otherwise the tiles that are being painted would end up somewhere else.
        if self.following().is_none() || !self.canvas.is_idle() {
            return;
        }
        let Some(coop) = &mut self.coop else { return };
        let Some((id, last)) = coop.following.filter(|_| coop.is_connected()) else {
            return;
        };
        let peer = coop.peers.get(&id).filter(|_| !coop.leads_back(id));
        let view = peer.and_then(|p| p.cursor).map(|c| c.view);
        let to = view.map(|v| View {
            following: Some(id),
            ..v
        });
        let goes_on = to.is_some_and(|to| self.doc.camera.follow(last, to));
        coop.following = goes_on.then_some((id, to));
    }

    /// The others, if the shared map is shown
    pub fn other_peers(&self) -> impl Iterator<Item = (u32, &Peer)> {
        let coop = self.shown_coop();
        coop.into_iter()
            .flat_map(|c| c.peers.iter().map(|(id, p)| (*id, p)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_follows_in_a_circle() {
        let following = |id| [None, Some(2), Some(3), Some(1), None, Some(4)][id as usize];
        assert!(leads_back(1, 2, following));
        assert!(leads_back(3, 1, following));
        assert!(!leads_back(1, 4, following));
        assert!(!leads_back(1, 5, following));
        // Does not end, but never gets back to the start either
        assert!(!leads_back(5, 1, following));
    }

    #[test]
    fn changed_tiles_are_combined_into_rectangles() {
        let mut cells: Vec<_> = (3..6)
            .flat_map(|y| (1..5).map(move |x| (x, y, ())))
            .collect();
        assert_eq!(areas(&cells), [[1, 3, 4, 3]]);
        cells.reverse();
        assert_eq!(areas(&cells), [[1, 3, 4, 3]]);
        cells.push((9, 9, ()));
        assert_eq!(areas(&cells), [[1, 3, 4, 3], [9, 9, 1, 1]]);
    }
}
