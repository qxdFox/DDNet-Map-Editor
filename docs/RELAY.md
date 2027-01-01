# Running a relay

With a relay, people can map together without forwarding a port and without seeing each other's IP
address. It is a small program for a server that everybody can reach. The host and the guests all
connect to it, and it passes the data between them.

- It only copies data. Maps are never stored on it, and it cannot read them: everything is encrypted
  with the password of the session, which the relay does not know.
- Creating a session needs the password of the relay. Joining needs the code of a session and that
  session's own password.
- Whoever runs the relay can find out the IP addresses of everybody who connects. The program does not
  write them down.

## Setting it up on Linux

Build it with [Rust](https://rustup.rs) 1.87 or newer. This needs neither a screen nor a graphics card:

    cargo build --release -p ddnet-map-relay

Give it a user of its own, and start it once to create the settings:

    sudo useradd --system --create-home --home-dir /var/lib/ddnet-map-relay ddnet-map-relay
    sudo install target/release/ddnet-map-relay /usr/local/bin/
    cd /var/lib/ddnet-map-relay
    sudo -u ddnet-map-relay ddnet-map-relay

It says where it runs, and Ctrl+C stops it. `relay.cfg` now contains a random password:

    sudo cat /var/lib/ddnet-map-relay/relay.cfg

To keep it running, also after a restart of the server, save this as
`/etc/systemd/system/ddnet-map-relay.service`:

    [Unit]
    Description=DDNet Map Editor relay
    After=network-online.target
    Wants=network-online.target

    [Service]
    User=ddnet-map-relay
    WorkingDirectory=/var/lib/ddnet-map-relay
    ExecStart=/usr/local/bin/ddnet-map-relay
    Restart=on-failure
    NoNewPrivileges=true
    ProtectSystem=strict
    ProtectHome=true
    ReadWritePaths=/var/lib/ddnet-map-relay
    # Game servers on the same computer go first.
    Nice=10

    [Install]
    WantedBy=multi-user.target

Then start it, and open its port in the firewall, for example with `ufw`:

    sudo systemctl enable --now ddnet-map-relay
    sudo ufw allow 8405/tcp
    sudo ufw allow 8405/udp

UDP only makes testing maps together smoother. Without it, everything still works over TCP.

## Settings

Changes to `relay.cfg` count after `sudo systemctl restart ddnet-map-relay`. The sessions come back by
themselves after that, unless the password has changed.

| Name | Default | Meaning |
|---|---|---|
| `address` | 0.0.0.0 | Which address of the server it listens on, by default all of them (IPv4) |
| `port` | 8405 | The port, for TCP and UDP |
| `password` | random | Needed for creating sessions, at least 8 characters |
| `max_sessions` | 10 | How many maps can be shared at the same time |
| `max_guests` | 16 | How many guests each of them can have |
| `max_megabits` | 50 | Limit for all sessions together in Mbit/s, so that sending a big map does not slow down game servers. 0 is no limit. |

Everything that is passed on arrives and leaves again, so it counts twice for the traffic of the server.
After a wrong password, the same address has to wait three seconds. A session without its host ends after
a minute.

## Updating

The editors in a session need the same version, but the relay rarely has to be updated. If it does, the
editor says so.

Relays from before 30 December 2026 do not tell the editor how many guests they allow. Everything works with
them, but the Coop window shows `2` instead of `2/8`. Those from before 2 January 2027 only pass on TCP.
