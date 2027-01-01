use ddmap::*;
use session::Op;
use session::net::*;
use session::relay::{Relay, RelayConfig, split_invite};
use session::relay_host::{RelayLogin, RelayStatus};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

fn relay(port: u16) -> Relay {
    let config = RelayConfig {
        address: Ipv4Addr::LOCALHOST,
        port,
        password: "relay password".into(),
        max_sessions: 1,
        max_guests: 7,
        ..Default::default()
    };
    Relay::start(config, |_| {}).unwrap()
}

fn wait<T>(mut find: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = find() {
            return found;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "nothing happened"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn host(relay: &Relay, password: &str) -> (Server, RelayStatus) {
    let login = RelayLogin {
        address: format!("127.0.0.1:{}", relay.port()),
        password: password.into(),
    };
    let map = Map::default_map();
    let server = Server::start_relayed(map, "secret".into(), login, || {}).unwrap();
    let status = wait(|| {
        let status = server.relay_status()?;
        (status.code.is_some() || status.has_failed).then_some(status)
    });
    (server, status)
}

fn join(relay: &Relay, code: &str, password: &str, resume: Option<Resume>) -> Client {
    let login = Login {
        name: "guest".into(),
        password: password.into(),
        host_token: None,
        udp: false,
    };
    let address = format!("127.0.0.1:{}/{code}", relay.port());
    Client::connect(address, login, resume, || {})
}

fn welcome(client: &Client) -> (Resume, Map) {
    match wait(|| client.poll()) {
        Ok(ToClient::Welcome {
            client, token, map, ..
        }) => (Resume { client, token }, *map.unwrap()),
        Ok(_) => panic!("not welcome"),
        Err(ended) => panic!("{ended:?}"),
    }
}

fn end(client: &Client) -> Ended {
    wait(|| client.poll()?.err())
}

#[test]
fn guests_edit_together_through_the_relay() {
    let relay = relay(0);
    let (server, status) = host(&relay, "relay password");
    let code = status.code.unwrap();
    // Together with the host
    assert_eq!(server.places(), 8);
    let a = join(&relay, &code, "secret", None);
    let (_, map) = welcome(&a);
    assert!(map == Map::default_map());
    // However it is typed
    let b = join(
        &relay,
        &format!(" {} ", code.to_lowercase()),
        "secret",
        None,
    );
    welcome(&b);
    let op = Op::RemoveLayer(Id(u64::MAX));
    b.send(ToServer::Op { map: 0, seq: 1, op });
    wait(|| matches!(a.poll()?, Ok(ToClient::Op { seq: 1, .. })).then_some(()));

    let wrong = join(&relay, &code, "wrong", None);
    assert_eq!(end(&wrong), Ended::Refused("Wrong password.".into()));
    let unknown = join(&relay, "222222", "secret", None);
    assert!(end(&unknown).reason().contains("no session"));

    drop(server);
    let over = Ended::Refused("The host has ended the session.".into());
    assert_eq!([end(&a), end(&b)], [over.clone(), over]);
    // Its place is free again.
    let (_server, status) =
        wait(|| Some(host(&relay, "relay password")).filter(|h| h.1.code.is_some()));
    assert_ne!(status.code, Some(code));
}

#[test]
fn hosting_needs_the_password_and_a_free_place() {
    let relay = relay(0);
    let (_wrong, status) = host(&relay, "secret");
    assert_eq!(status.problem.as_deref(), Some("Wrong relay key."));
    // Waiting for the answer is over before the relay allows the next try.
    let (_first, _) = wait(|| Some(host(&relay, "relay password")).filter(|h| h.1.code.is_some()));
    let (_second, status) = host(&relay, "relay password");
    assert!(status.problem.unwrap().contains("no room"));
}

#[test]
fn removed_guests_cannot_come_back_through_the_relay() {
    let relay = relay(0);
    let (server, status) = host(&relay, "relay password");
    let code = status.code.unwrap();
    let client = join(&relay, &code, "secret", None);
    server.remove(welcome(&client).0.client);
    assert!(end(&client).reason().contains("removed"));
    let again = join(&relay, &code, "secret", None);
    assert!(end(&again).reason().contains("removed"));
    server.forget_removed();
    welcome(&join(&relay, &code, "secret", None));
}

#[test]
fn everybody_comes_back_after_the_relay_was_restarted() {
    let first = relay(0);
    let port = first.port();
    let (server, status) = host(&first, "relay password");
    let code = status.code.clone().unwrap();
    let client = join(&first, &code, "secret", None);
    let (resume, _) = welcome(&client);
    drop(first);
    assert!(matches!(end(&client), Ended::Lost(_)));
    wait(|| server.relay_status()?.problem);
    let second = relay(port);
    wait(|| (server.relay_status()? == status).then_some(()));
    let client = join(&second, &code, "secret", Some(resume));
    assert!(welcome(&client).0.token != resume.token);
}

#[test]
fn joining_without_a_code_explains_what_is_missing() {
    let relay = relay(0);
    let login = Login {
        name: "guest".into(),
        password: String::new(),
        host_token: None,
        udp: false,
    };
    let address = format!("127.0.0.1:{}", relay.port());
    assert_eq!(split_invite(&address).1, None);
    let client = Client::connect(address, login, None, || {});
    assert!(end(&client).reason().contains("This is a relay"));
}
