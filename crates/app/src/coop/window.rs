//! The Coop window. Like the rest of the editor, it explains things in the status bar.

use super::{Coop, peer_color};
use crate::app::Editor;
use crate::settings::ADDRESS_LENGTH;
use crate::widgets::{Button, Corners, Cut, Look, button_row, checkbox, icon, set_tooltip};
use eframe::egui::*;
use session::net::Server;
use session::net::{NAME_BYTES, Tool, cut, shown_name};
use session::relay::{is_code, pretty_code};

const WIDTH: f32 = 190.0;
const ROW: f32 = 15.0;

fn row(ui: &mut Ui) -> Rect {
    ui.allocate_space(vec2(ui.available_width(), ROW)).1
}

/// Text at the left or right of a row
fn text(ui: &Ui, rect: Rect, align: Align2, text: &str, color: Color32) {
    let font = FontId::proportional(10.0);
    let position = align.pos_in_rect(&rect);
    let painter = ui.painter().with_clip_rect(rect);
    painter.text(position, align, text, font, color);
}

/// A row with a name and something to enter
/// The width of the labels in front of fields
const LABEL: f32 = 65.0;

fn field(ui: &mut Ui, name: &str, tooltip: &str, edit: impl Widget) -> Response {
    let mut rect = row(ui);
    let label = rect.cut_left(LABEL);
    text(ui, label, Align2::LEFT_CENTER, name, Color32::WHITE);
    let response = ui.put(rect, edit);
    if response.hovered() {
        set_tooltip(ui.ctx(), tooltip);
    }
    response
}

fn line(content: &mut String, limit: usize) -> TextEdit<'_> {
    TextEdit::singleline(content)
        .char_limit(limit)
        .margin(vec2(4.0, 1.0))
        .vertical_align(Align::Center)
}

fn problem(ui: &mut Ui, text: &str) {
    ui.colored_label(ui.visuals().warn_fg_color, text);
}

/// What the host allows those who join. Returns whether it was changed.
fn access(ui: &mut Ui, guests_can_edit: &mut bool, locked: &mut bool) -> bool {
    ui.horizontal(|ui| {
        let edit = checkbox(ui, guests_can_edit, "Guests can edit");
        if edit.hovered() {
            let tooltip = "Whether new guests can edit. Otherwise they only watch.";
            set_tooltip(ui.ctx(), tooltip);
        }
        ui.add_space(6.0);
        let lock = checkbox(ui, locked, "Locked");
        if lock.hovered() {
            let tooltip = "New people have to wait until you let them in.";
            set_tooltip(ui.ctx(), tooltip);
        }
        edit.changed() || lock.changed()
    })
    .inner
}

/// Both sides have to want it.
fn udp(ui: &mut Ui, is_used: &mut bool, tooltip: &str) {
    if checkbox(ui, is_used, "Test over UDP").hovered() {
        set_tooltip(ui.ctx(), tooltip);
    }
}

impl Editor {
    pub fn coop_window(&mut self) {
        self.load_relay_key();
        if !self.coop_form.open {
            return;
        }
        let mut open = true;
        let ctx = self.ctx.clone();
        Window::new("Coop")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .default_pos([110.0, 80.0])
            .show(&ctx, |ui| {
                ui.set_width(WIDTH);
                match &self.coop {
                    Some(_) => self.coop_status(ui),
                    None => self.coop_login(ui),
                }
            });
        self.coop_form.open &= open;
    }

    fn coop_login(&mut self, ui: &mut Ui) {
        let mut settings = self.settings.clone();
        let form = &mut self.coop_form;
        let tabs = [
            (
                "Host",
                Look::selected(!form.joining),
                "Let others edit the map of this tab with you.",
            ),
            (
                "Join",
                Look::selected(form.joining),
                "Edit the map of somebody else.",
            ),
        ];
        if let Some(tab) = button_row(ui, ROW, "tabs", &tabs) {
            form.joining = tab == 1;
        }
        ui.add_space(3.0);
        let name = line(&mut settings.coop_name, NAME_BYTES);
        field(ui, "Name", "What the others see.", name);
        // Some characters have several bytes.
        settings.coop_name = cut(&settings.coop_name, NAME_BYTES);
        let tooltip = match form.joining {
            true => "The password of the session. It is never sent.",
            false => "Without one, everybody who can connect gets in.",
        };
        let password = line(&mut form.password, 128).password(true);
        field(ui, "Password", tooltip, password);

        let (mut host, mut join) = (false, false);
        if form.joining {
            let address = line(&mut form.address, usize::MAX).hint_text("address:port or invite");
            let tooltip = "The address of the host, or the invite for a session on a relay.";
            let response = field(ui, "Address", tooltip, address);
            let enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let ready = !form.address.trim().is_empty();
            ui.add_space(3.0);
            let tooltip =
                "Makes testing smoother on bad connections, if the host has it on as well.";
            udp(ui, &mut settings.use_udp, tooltip);
            ui.add_space(3.0);
            let button = ("Join", Look::enabled(ready), "Opens the map in a new tab.");
            let clicked = button_row(ui, ROW, "start", &[button]).is_some();
            join = ready && (clicked || enter);
        } else {
            let relayed = settings.use_relay;
            let ways = [
                (
                    "Direct",
                    Look::selected(!relayed),
                    "Others connect to your IP address. Needs a forwarded TCP port.",
                ),
                (
                    "Relay",
                    Look::selected(relayed),
                    "Others connect to a server in between. Hides your IP address and needs no port.",
                ),
            ];
            ui.add_space(3.0);
            if let Some(way) = button_row(ui, ROW, "way", &ways) {
                settings.use_relay = way == 1;
            }
            if relayed {
                let address = line(&mut settings.relay_address, ADDRESS_LENGTH);
                let address = address.hint_text("address:port");
                field(ui, "Relay", "The address of the relay.", address);
                let password = line(&mut form.relay_password, 128).password(true);
                let tooltip = "Only needed to host. Do not give it to your guests.";
                field(ui, "Relay key", tooltip, password);
                ui.horizontal(|ui| {
                    ui.add_space(LABEL);
                    let remember = checkbox(ui, &mut settings.remember_relay_key, "Remember");
                    if remember.hovered() {
                        let tooltip = "Keeps the relay key in the password store of your system.";
                        set_tooltip(ui.ctx(), tooltip);
                    }
                    if remember.changed() && !settings.remember_relay_key {
                        let ctx = ui.ctx().clone();
                        form.key_store.forget(move || ctx.request_repaint());
                    }
                });
            } else {
                let port = DragValue::new(&mut settings.coop_port).range(1024..=65535);
                let tooltip = "The TCP port to forward to this computer.";
                field(ui, "Port", tooltip, port);
            }
            ui.add_space(3.0);
            access(ui, &mut form.guests_can_edit, &mut form.locked);
            let tooltip = match relayed {
                true => "Makes testing smoother on bad connections. TCP is still used as well.",
                false => {
                    "Makes testing smoother on bad connections. Forward the port for UDP as well."
                }
            };
            udp(ui, &mut settings.use_udp, tooltip);
            let needed = [
                &settings.relay_address,
                &form.relay_password,
                &form.password,
            ];
            let ready = !relayed || needed.iter().all(|t| !t.trim().is_empty());
            let tooltip = match ready {
                true => "Only this map is shared, not the ones in other tabs.",
                false => "A relay needs its address, its key and a password for your session.",
            };
            let button = ("Host this map", Look::enabled(ready), tooltip);
            host = button_row(ui, ROW, "start", &[button]).is_some() && ready;
        }
        if let Some(text) = &form.problem {
            ui.add_space(3.0);
            problem(ui, text);
        }
        ui.add_space(3.0);
        let history = (
            "Session history",
            Look::selected(self.history.open),
            "What was changed in the sessions you have hosted.",
        );
        self.history.open ^= button_row(ui, ROW, "history", &[history]).is_some();

        if settings != self.settings {
            self.change_settings(settings);
        }
        if host || join {
            self.coop_form.problem = None;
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
        let shared = self.shared_document();
        let shown = shared == Some(self.doc.id);
        let Some(coop) = &mut self.coop else { return };
        coop.show_state(ui);
        let mut show = false;
        let go = (
            "Show the map",
            Look::Normal,
            "Go to the tab that is shared.",
        );
        if shared.is_some() && !shown {
            show = button_row(ui, ROW, "show", &[go]).is_some();
        }
        ui.add_space(3.0);
        if let Some(server) = &coop.server {
            let form = &mut self.coop_form;
            if access(ui, &mut form.guests_can_edit, &mut form.locked) {
                server.set_guest_access(form.guests_can_edit);
                server.set_locked(form.locked);
            }
        }
        let is_host = coop.server.is_some();
        let leave = match is_host {
            true => {
                let tooltip = "Ends the session for everybody. The map stays open.";
                ("Stop hosting", Look::Normal, tooltip)
            }
            false => ("Leave", Look::Normal, "The map stays open."),
        };
        let history = (
            "History",
            Look::selected(self.history.open),
            "See what was changed, and restore earlier states.",
        );
        let tooltip = self.settings.keys.fill("[{chat}] Write to the others.");
        let chat = ("Chat", Look::enabled(shared.is_some()), tooltip.as_str());
        let buttons = [chat, history];
        let buttons = if is_host { &buttons[..] } else { &buttons[..1] };
        let clicked = button_row(ui, ROW, "chat", buttons);
        // What changes by itself is below, so that these do not move away from the mouse.
        ui.add_space(3.0);
        coop.show_self(ui);
        let jump = coop.show_people(ui, &mut show);
        coop.show_requests(ui);
        if let Some(server) = coop.server.as_ref().filter(|_| coop.removed > 0) {
            let tooltip = "Lets those join again who were removed or declined.";
            let button = ("Unblock everybody", Look::Normal, tooltip);
            if button_row(ui, ROW, "unblock", &[button]).is_some() {
                server.forget_removed();
                coop.removed = 0;
            }
        }
        ui.add_space(3.0);
        let leave = button_row(ui, ROW, "end", &[leave]).is_some();
        match clicked {
            Some(0) => self.open_chat(""),
            Some(_) => self.history.open ^= true,
            None => {}
        }
        if leave {
            self.leave_coop();
        }
        if let Some(document) = shared.filter(|_| show || jump.is_some()) {
            self.select_document(document);
        }
        if let Some(position) = jump {
            self.doc.camera.position = position;
        }
    }
}

impl Coop {
    fn show_state(&self, ui: &mut Ui) {
        let white = Color32::WHITE;
        if self.id.is_none() {
            let state = match (self.resume, self.waiting) {
                (Some(_), _) => "Reconnecting...",
                (None, true) => "Waiting for the host to let you in...",
                (None, false) => "Connecting...",
            };
            let rect = row(ui);
            text(ui, rect, Align2::LEFT_CENTER, state, white);
            return;
        }
        let weak = ui.visuals().weak_text_color();
        let mut rect = row(ui);
        let relayed = self.server.as_ref().and_then(Server::relay_status);
        if let (Some(status), Some(relay)) = (&relayed, &self.relay) {
            let Some(code) = status.code.as_deref().map(pretty_code) else {
                return text(
                    ui,
                    rect,
                    Align2::LEFT_CENTER,
                    "Connecting to the relay...",
                    white,
                );
            };
            let tooltip = "Others enter it to join. They also need the password of the session.";
            let copy = Button::new("Copy invite", Look::Normal, tooltip);
            if copy.show(ui, rect.cut_right(65.0), "copy").clicked() {
                ui.ctx().copy_text(format!("{relay}/{code}"));
            }
            rect.cut_right(6.0);
            text(ui, rect, Align2::RIGHT_CENTER, &self.count(), weak);
            text(ui, rect, Align2::LEFT_CENTER, &code, white);
            if let Some(reason) = &status.problem {
                problem(ui, reason);
            }
            return;
        }
        let state = match &self.server {
            Some(server) => format!("Hosting on port {}", server.port()),
            None if self.can_edit => "Connected".into(),
            None => "Only watching".into(),
        };
        text(ui, rect, Align2::LEFT_CENTER, &state, white);
        if let Some(latency) = self.client.latency().filter(|_| self.server.is_none()) {
            let way = if self.client.uses_udp() { "UDP " } else { "" };
            let ping = rect.cut_right(if way.is_empty() { 40.0 } else { 62.0 });
            text(
                ui,
                ping,
                Align2::RIGHT_CENTER,
                &format!("{way}{latency} ms"),
                weak,
            );
        }
        text(ui, rect, Align2::RIGHT_CENTER, &self.count(), weak);
    }

    /// How many are here, and how many can be
    fn count(&self) -> String {
        let count = self.peers.len() + 1;
        match self.server.as_ref().map_or(self.places, Server::places) {
            // Relays that are not up to date do not say it.
            0 => count.to_string(),
            places => format!("{count}/{places}"),
        }
    }

    /// Those who want to join a locked session
    fn show_requests(&mut self, ui: &mut Ui) {
        let Some(server) = &self.server else { return };
        for (id, name) in &self.requests {
            let mut rect = row(ui);
            let no = Button::new("Decline", Look::Normal, "They cannot ask again.");
            let no = no.corners(Corners::Right);
            if no.show(ui, rect.cut_right(42.0), ("no", id)).clicked() {
                server.answer(*id, false);
                self.removed += 1;
            }
            let yes = Button::new("Let in", Look::Good, "They get the map and join.");
            let yes = yes.corners(Corners::None);
            if yes.show(ui, rect.cut_right(36.0), ("yes", id)).clicked() {
                server.answer(*id, true);
            }
            let tooltip = format!("{name} wants to join.");
            let mut name = Button::new(name, Look::Dim, &tooltip).margin(6.0);
            name.left_aligned = true;
            name.corners(Corners::Left).show(ui, rect, ("asks", id));
        }
    }

    /// This one, with the color that the others see
    fn show_self(&self, ui: &mut Ui) {
        let Some(id) = self.id else { return };
        let mut rect = row(ui);
        let color = Look::Color(peer_color(id)).fill(ui, true);
        let bar = rect.cut_left(4.0);
        ui.painter().rect_filled(bar, Corners::Left, color);
        let fill = Look::Normal.fill(ui, false);
        ui.painter().rect_filled(rect, Corners::Right, fill);
        let mut rect = rect.shrink2(vec2(4.0, 0.0));
        let weak = Color32::from_white_alpha(190);
        text(ui, rect.cut_right(20.0), Align2::RIGHT_CENTER, "you", weak);
        text(
            ui,
            rect,
            Align2::LEFT_CENTER,
            &shown_name(&self.login.name, id),
            Color32::WHITE,
        );
    }

    /// Everybody else, like the layers in their list. Returns where to look if somebody was
    /// clicked.
    fn show_people(&mut self, ui: &mut Ui, show: &mut bool) -> Option<[f32; 2]> {
        let server = self.server.as_ref().filter(|_| self.id.is_some());
        let followed = self.following.map(|f| f.0);
        let (mut jump, mut follow, mut remove) = (None, None, None);
        for (id, peer) in &self.peers {
            let mut rect = row(ui);
            let name = &peer.name;
            let cursor = peer.track.latest();
            if let Some(server) = server {
                let tooltip = format!("Remove {name}, who cannot join again then.");
                let button = Button::new(icon::XMARK, Look::Normal, &tooltip).size(8.0);
                let button = button.corners(Corners::Right);
                if button.show(ui, rect.cut_right(17.0), ("x", id)).clicked() {
                    remove = Some(*id);
                }
                let tooltip = format!("Whether {name} can edit, or only watch.");
                let look = Look::selected(peer.can_edit);
                let button = Button::new(icon::PENCIL, look, &tooltip).size(8.0);
                let button = button.corners(Corners::None);
                if button
                    .show(ui, rect.cut_right(17.0), ("edit", id))
                    .clicked()
                {
                    server.set_access(*id, !peer.can_edit);
                }
            }
            // Nobody would decide where to look if both followed each other.
            let can_follow = cursor.is_some() && !self.leads_back(*id);
            let look = match followed == Some(*id) {
                true => Look::Selected,
                false => Look::enabled(can_follow),
            };
            let tooltip = format!("Follow {name} and see the same, until you move the view.");
            let corners = match server {
                Some(_) => Corners::None,
                None => Corners::Right,
            };
            let button = Button::new(icon::EYE, look, &tooltip).size(8.0);
            let button = button.corners(corners);
            if button.show(ui, rect.cut_right(17.0), ("eye", id)).clicked() && can_follow {
                follow = Some(*id);
            }

            let follows = self.id.is_some() && cursor.is_some_and(|c| c.view.following == self.id);
            let tool = cursor.map(|c| c.tool);
            let state = match (follows, peer.can_edit, peer.latency) {
                _ if tool == Some(Tool::Play) => "testing".into(),
                _ if tool == Some(Tool::Spectate) => "spectating".into(),
                (true, ..) => "follows you".into(),
                (_, false, _) if server.is_none() => "watches".into(),
                (_, _, Some(ping)) => format!("{ping} ms"),
                _ => String::new(),
            };
            let color = Look::Color(peer_color(*id)).fill(ui, true);
            let bar = rect.cut_left(4.0);
            ui.painter().rect_filled(bar, Corners::Left, color);
            let tooltip = format!("Go to where {name} is.");
            let button = Button::new("", Look::Normal, &tooltip).corners(Corners::None);
            if button.show(ui, rect, ("name", id)).clicked() {
                jump = cursor.map(|c| c.position);
            }
            let mut rect = rect.shrink2(vec2(4.0, 0.0));
            let font = FontId::proportional(10.0);
            let width = ui.fonts(|f| {
                let galley = f.layout_no_wrap(state.clone(), font, Color32::WHITE);
                galley.size().x
            });
            // Gray would not stand out from the button.
            let weak = Color32::from_white_alpha(190);
            let right = rect.cut_right(width);
            text(ui, right, Align2::RIGHT_CENTER, &state, weak);
            rect.cut_right(4.0);
            text(ui, rect, Align2::LEFT_CENTER, name, Color32::WHITE);
        }
        if let (Some(server), Some(id)) = (&self.server, remove) {
            server.remove(id);
            self.removed += 1;
        }
        if let Some(id) = follow {
            self.following = (followed != Some(id)).then_some((id, None));
            *show |= self.following.is_some();
        }
        jump
    }
}
