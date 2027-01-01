//! Hosting through a relay, see `relay.rs`.

use crate::net::*;
use crate::relay::*;
use crate::secure::{Exchange, Sealer};
use std::io::Write;
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone)]
pub struct RelayLogin {
    pub address: String,
    /// The one of the relay, not of the session
    pub password: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RelayStatus {
    /// What others need to join, once it is known
    pub code: Option<String>,
    /// Why nobody can join at the moment
    pub problem: Option<String>,
    /// Whether it was given up because of this
    pub has_failed: bool,
}

/// Dropping it ends the session on the relay.
pub(crate) struct RelayHost(Arc<Shared>);

struct Shared {
    login: RelayLogin,
    accept: Arc<Accept>,
    status: Mutex<RelayStatus>,
    control: Mutex<Option<(TcpStream, Sealer)>>,
    stopping: AtomicBool,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl RelayHost {
    pub fn start(
        login: RelayLogin,
        accept: Arc<Accept>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            login,
            accept,
            status: Mutex::default(),
            control: Mutex::default(),
            stopping: AtomicBool::new(false),
            wake: Box::new(wake),
        });
        let (running, pinging) = (shared.clone(), shared.clone());
        std::thread::spawn(move || running.run());
        std::thread::spawn(move || {
            while !pinging.is_stopping() {
                pinging.send(&FromHost::Ping);
                std::thread::sleep(PING);
            }
        });
        Self(shared)
    }

    pub fn status(&self) -> RelayStatus {
        self.0.status.lock().unwrap().clone()
    }
}

impl Drop for RelayHost {
    fn drop(&mut self) {
        self.0.stopping.store(true, Ordering::Relaxed);
        self.0.send(&FromHost::Close);
        if let Some((stream, _)) = self.0.control.lock().unwrap().take() {
            // The relay closes the connection as soon as it has read the message.
            let _ = stream.shutdown(Shutdown::Write);
        }
    }
}

impl Shared {
    fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::Relaxed)
    }

    fn send(&self, message: &FromHost) {
        // If this fails, reading does so too.
        if let Some((stream, sealer)) = &mut *self.control.lock().unwrap() {
            let _ = encode(message).and_then(|m| stream.write_all(&sealer.seal(&m)));
        }
    }

    fn set_status(&self, change: impl FnOnce(&mut RelayStatus)) {
        change(&mut self.status.lock().unwrap());
        (self.wake)();
    }

    /// Stays connected to the relay, and comes back with the same code.
    fn run(self: Arc<Self>) {
        let mut session = None;
        let mut failed = 0;
        loop {
            let (Ended::Lost(reason) | Ended::Refused(reason)) =
                &self.connect(&mut session, &mut failed);
            if self.is_stopping() {
                return;
            }
            *self.control.lock().unwrap() = None;
            let has_failed = session.is_none() || failed == u32::MAX;
            self.set_status(|s| {
                s.problem = Some(reason.clone());
                s.has_failed = has_failed;
            });
            if has_failed {
                return;
            }
            std::thread::sleep(Duration::from_secs(1 << failed.min(3)));
            failed += 1;
            if self.is_stopping() {
                return;
            }
        }
    }

    /// Returns when the connection has ended.
    fn connect(self: &Arc<Self>, session: &mut Option<(String, u64)>, failed: &mut u32) -> Ended {
        match self.try_connect(session, failed) {
            Ok(never) => match never {},
            Err(ended) => {
                if matches!(ended, Ended::Refused(_)) {
                    *failed = u32::MAX;
                }
                ended
            }
        }
    }

    fn try_connect(
        self: &Arc<Self>,
        session: &mut Option<(String, u64)>,
        failed: &mut u32,
    ) -> Result<std::convert::Infallible, Ended> {
        let mut stream = open_stream(&self.login.address, DEFAULT_RELAY_PORT)?;
        let (exchange, key) = Exchange::start(&self.login.password, false);
        send_request(&mut stream, Request::Host { key }).map_err(lost)?;
        let Reply::Key(theirs) = read_reply(&mut stream)? else {
            return Err(Ended::Refused("This is not a relay.".into()));
        };
        let (mut sealer, mut opener) = exchange.finish(&theirs, KEYS).map_err(lost)?;
        let previous = session.clone();
        let create = encode(&FromHost::Create { previous }).map_err(lost)?;
        stream.write_all(&sealer.seal(&create)).map_err(lost)?;
        match read_message(&mut stream, &mut opener, HELLO) {
            Ok(ToHost::Created {
                code,
                token,
                max_guests,
            }) => {
                *session = Some((code, token));
                self.accept.set_max_guests(max_guests.0);
            }
            Ok(ToHost::Unavailable(reason)) => return Err(Ended::Lost(reason)),
            Ok(_) => return Err(Ended::Lost("The relay does not make sense.".into())),
            Err(e) if opener.is_unproven() && e.kind() == std::io::ErrorKind::Other => {
                return Err(Ended::Refused("Wrong relay key.".into()));
            }
            Err(e) => return Err(lost(e)),
        }
        *failed = 0;
        let code = session.as_ref().unwrap().0.clone();
        {
            let mut control = self.control.lock().unwrap();
            let writer = stream.try_clone().map_err(lost)?;
            // Dropping this must not wait for a connection that hangs.
            let short = Duration::from_secs(2);
            writer.set_write_timeout(Some(short)).map_err(lost)?;
            *control = Some((writer, sealer));
        }
        if self.is_stopping() {
            self.send(&FromHost::Close);
            return Err(Ended::Refused(String::new()));
        }
        self.set_status(|s| {
            *s = RelayStatus {
                code: Some(code.clone()),
                ..Default::default()
            }
        });
        stream.set_read_timeout(Some(SILENCE)).map_err(lost)?;
        let relay = stream.peer_addr().map_err(lost)?;
        loop {
            let message = read_message(&mut stream, &mut opener, HELLO).map_err(lost)?;
            if let ToHost::Guest { guest, origin } = message {
                let (shared, code) = (self.clone(), code.clone());
                std::thread::spawn(move || {
                    let connect = || {
                        let mut stream = TcpStream::connect_timeout(&relay, LOGIN_TIMEOUT)?;
                        configure(&stream)?;
                        stream.set_read_timeout(Some(LOGIN_TIMEOUT))?;
                        send_request(&mut stream, Request::Accept { code, guest })?;
                        std::io::Result::Ok(stream)
                    };
                    let Ok(mut stream) = connect() else { return };
                    if let Ok(Reply::Ready(number)) = read_reply(&mut stream) {
                        // An old relay does not pass on datagrams.
                        let way = match number.0 {
                            None | Some(0) => Way::None,
                            Some(number) => Way::Relay(number, relay),
                        };
                        shared.accept.admit(stream, Origin::Relayed(origin), way);
                    }
                });
            }
        }
    }
}
