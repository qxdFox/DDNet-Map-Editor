//! The coop side of the editor: hosting, joining and showing the others.

use crate::app::Editor;
use crate::documents::Document;
use crate::settings::{ADDRESS_LENGTH, NAME_LENGTH};
use crate::smooth::{INTERVAL, Track};
use crate::widgets::checkbox;
use ddmap::Id;
use eframe::egui::*;
use session::net::*;
use session::relay::{is_code, pretty_code};
use session::relay_host::RelayLogin;
use session::{Op, Session};
use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

/// How long tiles light up after somebody else has changed them
const HIGHLIGHT: Duration = Duration::from_millis(900);
const MAX_HIGHLIGHTS: usize = 1000;

pub struct Peer {
    pub name: String,
    /// What they are doing right now, moved smoothly
    pub cursor: Option<Cursor>,
    pub held: Option<Held>,
    can_edit: bool,
    latency: Option<u32>,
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
    pub peers: BTreeMap<u32, Peer>,
    pub highlights: Vec<Highlight>,
    last_cursor: Option<Cursor>,
    last_held: Option<Held>,
    last_sent: Instant,
    start: Instant,
    /// Additional ping for testing, in milliseconds
    fake_ping: u32,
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
        self.client.set_fake_ping(self.fake_ping);
    }
}

pub struct Form {
    pub open: bool,
    address: String,
    password: String,
    /// Not remembered, as the settings are not a safe place for it
    relay_password: String,
    /// Whether new guests can edit when hosting
    guests_can_edit: bool,
    /// Whether new guests have to wait until the host lets them in
    locked: bool,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            open: false,
            address: String::new(),
            password: String::new(),
            relay_password: String::new(),
            guests_can_edit: true,
            locked: false,
        }
    }
}

fn lock_checkbox(ui: &mut Ui, locked: &mut bool) -> Response {
    checkbox(ui, locked, "Lock session")
        .on_hover_text("New people have to wait until you let them in.")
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
        };
        let ctx = self.ctx.clone();
        self.coop = Some(Coop {
            document,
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
            peers: BTreeMap::new(),
            highlights: vec![],
            last_cursor: None,
            last_held: None,
            last_sent: Instant::now(),
            start: Instant::now(),
            fake_ping: 0,
        });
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
                password: form.relay_password.clone(),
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
                server.set_guest_access(self.coop_form.guests_can_edit);
                server.set_locked(self.coop_form.locked);
                let address = format!("127.0.0.1:{}", server.port());
                self.start_history(server.history());
                // From here on, edits are collected for the server.
                self.doc.session.go_online();
                self.connect(address, Some(server));
            }
            Err(problem) => self.notify(problem),
        }
    }

    pub fn leave_coop(&mut self) {
        let document = self.coop.take().and_then(|c| c.document);
        if let Some(document) = document.and_then(|id| self.document_mut(id)) {
            document.session.go_offline();
        }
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
        let failed = status.filter(|s| s.has_failed && s.code.is_none());
        if let Some(problem) = failed.and_then(|s| s.problem) {
            self.leave_coop();
            self.notify(format!("Could not host through the relay: {problem}"));
        }
    }

    pub fn update_coop(&mut self) {
        self.check_relay();
        while let Some(message) = self.coop.as_ref().and_then(|c| c.client.poll()) {
            let coop = self.coop.as_mut().unwrap();
            match message {
                Err(Ended::Lost(reason)) if coop.resume.is_some() => {
                    let first = coop.is_connected();
                    coop.connection_lost();
                    if first {
                        self.notify(format!("Coop: {reason} Reconnecting..."));
                    }
                }
                Err(ended) => {
                    self.leave_coop();
                    self.notify(format!("Coop: {}", ended.reason()));
                }
                Ok(ToClient::Welcome {
                    client,
                    token,
                    applied,
                    can_edit,
                    map,
                    peers,
                }) => {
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
                    if let Some(map) = map {
                        if returned {
                            if let Some(session) = self.shared_session() {
                                session.rejoin(*map, client, applied);
                                session.set_read_only(!can_edit);
                            }
                            self.notify("Coop: connected again".into());
                            continue;
                        }
                        let mut session = Session::new(*map);
                        session.go_online();
                        let document = Document::new(session, None);
                        coop.document = Some(document.id);
                        self.open(document);
                    }
                    if let Some(session) = self.shared_session() {
                        session.set_client(client);
                        session.set_read_only(!can_edit);
                    }
                    self.notify(match can_edit {
                        true => "Coop: connected".into(),
                        false => "Coop: connected. You can only watch.".into(),
                    });
                }
                Ok(ToClient::Op { client, seq, op }) => {
                    if coop.id == Some(client) {
                        if let Some(session) = self.shared_session() {
                            session.acknowledge(seq);
                        }
                    } else {
                        if let Op::SetCells { layer, cells } = &op {
                            let highlight = |area| Highlight {
                                layer: *layer,
                                area,
                                color: peer_color(client),
                                since: Instant::now(),
                            };
                            coop.highlights
                                .extend(areas(cells).into_iter().map(highlight));
                            let excess = coop.highlights.len().saturating_sub(MAX_HIGHLIGHTS);
                            coop.highlights.drain(..excess);
                        }
                        if let Some(session) = self.shared_session() {
                            session.receive(&op);
                        }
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
                Ok(ToClient::Denied { seq }) => {
                    if let Some(session) = self.shared_session() {
                        session.deny(seq);
                    }
                }
                Ok(ToClient::Left { client }) => {
                    if let Some(peer) = coop.peers.remove(&client) {
                        self.notify(format!("Coop: {} left", peer.name));
                    }
                }
                Ok(
                    ToClient::Rejected(_) | ToClient::Closed | ToClient::Ping | ToClient::Pong(_),
                ) => {}
            }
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
        let ops = self.shared_session().map(Session::take_outbox);
        let brush = self.selected_brush().filter(|_| shown);
        let held = brush.map(|b| Held::new(&b.tiles));
        let view = self.doc.camera.shared(self.following());
        let Some(coop) = &mut self.coop else { return };
        for (seq, op) in ops.unwrap_or_default() {
            coop.client.send(ToServer::Op { seq, op });
        }
        let wait = Duration::from_secs_f64(INTERVAL);
        if coop.last_sent.elapsed() < wait {
            return;
        }
        coop.last_sent = Instant::now();
        // The others do not see what happens on maps that are not shared.
        let cursor = match shown {
            // The view can also change while the mouse is somewhere else.
            true => cursor.or(coop.last_cursor).map(|c| Cursor { view, ..c }),
            false => coop.last_cursor.map(|c| Cursor {
                layer: None,
                tool: Tool::Away,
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

    pub fn coop_window(&mut self) {
        if !self.coop_form.open {
            return;
        }
        let mut open = true;
        let ctx = self.ctx.clone();
        Window::new("Coop")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .default_width(210.0)
            .default_pos([110.0, 80.0])
            .show(&ctx, |ui| match &self.coop {
                Some(_) => self.coop_status(ui),
                None => self.coop_login(ui),
            });
        self.coop_form.open &= open;
    }

    fn coop_login(&mut self, ui: &mut Ui) {
        let (mut host, mut join) = (false, false);
        let mut settings = self.settings.clone();
        let form = &mut self.coop_form;
        Grid::new("login").num_columns(2).show(ui, |ui| {
            ui.label("Your name");
            ui.add(TextEdit::singleline(&mut settings.coop_name).char_limit(NAME_LENGTH));
            ui.end_row();
            ui.label("Password");
            ui.add(
                TextEdit::singleline(&mut form.password)
                    .password(true)
                    .char_limit(128),
            );
            ui.end_row();
        });
        ui.separator();
        checkbox(ui, &mut settings.use_relay, "Host through a relay");
        if settings.use_relay {
            Grid::new("relay").num_columns(2).show(ui, |ui| {
                ui.label("Relay address");
                ui.add(
                    TextEdit::singleline(&mut settings.relay_address)
                        .hint_text("address:port")
                        .char_limit(ADDRESS_LENGTH),
                );
                ui.end_row();
                ui.label("Relay password");
                ui.add(
                    TextEdit::singleline(&mut form.relay_password)
                        .password(true)
                        .char_limit(128),
                );
                ui.end_row();
            });
        }
        let ready = !settings.use_relay
            || [
                &settings.relay_address,
                &form.relay_password,
                &form.password,
            ]
            .iter()
            .all(|t| !t.trim().is_empty());
        ui.horizontal(|ui| {
            if !settings.use_relay {
                ui.label("Port");
                ui.add(DragValue::new(&mut settings.coop_port).range(1024..=65535));
            }
            let button = eframe::egui::Button::new("Host this map");
            host = ui.add_enabled(ready, button).clicked();
        });
        checkbox(ui, &mut form.guests_can_edit, "Guests can edit");
        lock_checkbox(ui, &mut form.locked);
        ui.small("Only this map is shared, not the ones in other tabs.");
        ui.small(match settings.use_relay {
            true => "Everybody connects to the relay, so no port has to be forwarded and nobody in the session sees your IP address. Others need the code you get and the password at the top, but not the one of the relay.",
            false => "Others need your public IP address, and this TCP port has to be forwarded to your computer. Set a password: anyone who has it can join, and it protects the connection.",
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut form.address)
                    .hint_text("address:port or invite")
                    .desired_width(140.0),
            );
            let ready = !form.address.trim().is_empty();
            join = ui
                .add_enabled(ready, eframe::egui::Button::new("Join"))
                .clicked();
        });
        ui.small("Connections are encrypted. The password itself is never sent.");
        ui.separator();
        self.history.open ^= ui.button("Session history").clicked();
        if settings != self.settings {
            self.change_settings(settings);
        }
        if host {
            self.host();
        }
        if join {
            let address = self.coop_form.address.trim();
            let relay = self.settings.relay_address.trim();
            let address = match is_code(address) && !relay.is_empty() {
                true => format!("{relay}/{address}"),
                false => address.to_owned(),
            };
            self.connect(address, None);
        }
    }

    fn coop_status(&mut self, ui: &mut Ui) {
        let shared = self.coop.as_ref().and_then(|c| c.document);
        let tab = self.documents().position(|d| Some(d.id) == shared);
        let shown = tab == Some(self.tab);
        let name = tab.map(|tab| self.tab_names().swap_remove(tab));
        let mut show = false;
        let Some(coop) = &mut self.coop else { return };
        let relayed = coop.server.as_ref().and_then(Server::relay_status);
        match (&coop.server, coop.id) {
            (_, None) if coop.resume.is_some() => {
                ui.label("Connection lost. Reconnecting...");
                ui.small("You can go on. The others get your changes once the connection is back.")
            }
            (_, None) if coop.waiting => {
                ui.label("The session is locked. Waiting for the host to let you in...")
            }
            (_, None) => ui.label("Connecting..."),
            (Some(_), _) if relayed.is_some() => ui.label("Hosting through a relay"),
            (Some(server), _) => ui.label(format!("Hosting on port {}", server.port())),
            (None, _) if !coop.can_edit => ui.label("Connected. You can only watch."),
            (None, _) => ui.label("Connected"),
        };
        if let (Some(status), Some(relay)) = (relayed, &coop.relay) {
            match &status.code {
                Some(code) => {
                    let code = pretty_code(code);
                    ui.horizontal(|ui| {
                        ui.label("Code:");
                        ui.strong(&code);
                        if ui.small_button("Copy invite").clicked() {
                            ui.ctx().copy_text(format!("{relay}/{code}"));
                        }
                    });
                    ui.small("The invite is what others enter to join. They also need the password of the session.");
                }
                None => drop(ui.label("Connecting to the relay...")),
            }
            if let Some(problem) = &status.problem {
                let again = if status.has_failed {
                    ""
                } else {
                    " Trying again..."
                };
                ui.colored_label(ui.visuals().warn_fg_color, format!("{problem}{again}"));
            }
        }
        if let Some(name) = name {
            ui.horizontal(|ui| {
                ui.label(format!("Shared map: {name}"));
                show = !shown && ui.small_button("Show").clicked();
            });
        }
        if let Some(latency) = coop.client.latency().filter(|_| coop.is_connected()) {
            ui.weak(format!("Your ping: {latency} ms"));
        }
        if let Some(server) = &coop.server {
            for (id, name) in &coop.requests {
                ui.horizontal(|ui| {
                    ui.strong(name);
                    ui.label("wants to join");
                    if ui.small_button("Let in").clicked() {
                        server.answer(*id, true);
                    }
                    if ui.small_button("Decline").clicked() {
                        server.answer(*id, false);
                        coop.removed += 1;
                    }
                });
            }
        }
        let mut jump = None;
        let mut remove = None;
        let followed = coop.following.map(|f| f.0);
        let mut follow = None;
        for (id, peer) in &coop.peers {
            ui.horizontal(|ui| {
                let server = coop.server.as_ref().filter(|_| coop.id.is_some());
                ui.colored_label(peer_color(*id), &peer.name);
                if let Some(latency) = peer.latency {
                    ui.weak(format!("{latency} ms"));
                }
                if let Some(cursor) = peer.track.latest() {
                    jump = ui
                        .small_button("Go to")
                        .clicked()
                        .then_some(cursor.position)
                        .or(jump);
                    let own = coop.id.is_some() && cursor.view.following == coop.id;
                    let mut look = Button::new("Follow").small();
                    if followed == Some(*id) {
                        look = look.fill(crate::widgets::chosen_color());
                    }
                    // Nobody would decide where to look if both followed each other.
                    if ui.add_enabled(!coop.leads_back(*id), look).clicked() {
                        follow = Some(*id);
                    }
                    if own {
                        ui.weak("follows you");
                    }
                }
                if let Some(server) = server {
                    let mut can_edit = peer.can_edit;
                    if checkbox(ui, &mut can_edit, "Edit").changed() {
                        server.set_access(*id, can_edit);
                    }
                    if ui.small_button("Remove").clicked() {
                        remove = Some(*id);
                    }
                } else if !peer.can_edit {
                    ui.weak("watches");
                }
            });
        }
        if let Some(server) = &coop.server {
            if let Some(id) = remove {
                server.remove(id);
                coop.removed += 1;
            }
            if checkbox(
                ui,
                &mut self.coop_form.guests_can_edit,
                "New guests can edit",
            )
            .changed()
            {
                server.set_guest_access(self.coop_form.guests_can_edit);
            }
            if lock_checkbox(ui, &mut self.coop_form.locked).changed() {
                server.set_locked(self.coop_form.locked);
            }
            if coop.removed > 0 {
                let button = ui.small_button("Let removed people join again");
                if button.clicked() {
                    server.forget_removed();
                    coop.removed = 0;
                }
            }
        }
        if let Some(id) = follow {
            coop.following = match followed == Some(id) {
                true => None,
                false => Some((id, None)),
            };
            show |= coop.following.is_some();
        }
        if coop.peers.is_empty() && coop.is_connected() {
            ui.weak("Nobody else is here yet.");
        }
        ui.collapsing("Testing", |ui| {
            ui.horizontal(|ui| {
                ui.label("Fake ping");
                let value = DragValue::new(&mut coop.fake_ping).range(0..=1000);
                if ui.add(value.speed(2.0).suffix(" ms")).changed() {
                    coop.client.set_fake_ping(coop.fake_ping);
                }
            });
            ui.small("Added to your own connection only.");
        });
        let text = if coop.server.is_some() {
            "Stop hosting"
        } else {
            "Leave"
        };
        if coop.server.is_some() && ui.button("Session history").clicked() {
            self.history.open ^= true;
        }
        if ui.button(text).clicked() {
            self.leave_coop();
        }
        if let Some(tab) = tab.filter(|_| show || jump.is_some()) {
            self.select_tab(tab);
        }
        if let Some(position) = jump {
            self.doc.camera.position = position;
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
