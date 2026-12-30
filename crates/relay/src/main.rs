//! Runs the relay of `session::relay` with settings from a file.

use session::relay::{Relay, RelayConfig, random_password};
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

const SHORTEST_PASSWORD: usize = 8;

fn main() -> ExitCode {
    let file = std::env::args().nth(1).unwrap_or("relay.cfg".into());
    if file.starts_with('-') {
        println!("Usage: ddnet-map-relay [settings file, relay.cfg by default]");
        return ExitCode::SUCCESS;
    }
    match run(Path::new(&file)) {
        Ok(never) => match never {},
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

fn run(file: &Path) -> Result<std::convert::Infallible, String> {
    let name = file.display();
    if !file.exists() {
        let text = write(&RelayConfig {
            password: random_password(),
            ..Default::default()
        });
        create(file, &text).map_err(|e| format!("Could not create '{name}': {e}"))?;
        println!("Created '{name}'. The password for hosting is in there.");
    }
    let text =
        std::fs::read_to_string(file).map_err(|e| format!("Could not read '{name}': {e}"))?;
    let config = parse(&text).map_err(|e| format!("'{name}': {e}"))?;
    let port = config.port;
    let _relay = Relay::start(config, |line| println!("{line}"))
        .map_err(|e| format!("Could not use port {port}: {e}"))?;
    println!("The relay runs on TCP port {port}.");
    loop {
        std::thread::park();
    }
}

/// Only the own user may read it, as it contains a password.
fn create(file: &Path, text: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file)?.write_all(text.as_bytes())
}

fn write(config: &RelayConfig) -> String {
    format!(
        "# Where to listen, 0.0.0.0 for all addresses of this computer\n\
         address {}\n\
         # TCP port that has to be open\n\
         port {}\n\
         # Needed for hosting through this relay, but not for joining\n\
         password {}\n\
         # How many maps can be shared at the same time, and with how many guests each\n\
         max_sessions {}\n\
         max_guests {}\n\
         # Limit for everything together in Mbit/s, or 0 for none\n\
         max_megabits {}\n",
        config.address,
        config.port,
        config.password,
        config.max_sessions,
        config.max_guests,
        config.max_megabits
    )
}

/// Reads lines with a name and a value. In contrast to the editor, mistakes are errors: a limit
/// that is silently ignored would be a bad surprise.
fn parse(text: &str) -> Result<RelayConfig, String> {
    fn number<T: std::str::FromStr>(value: &str) -> Option<T> {
        value.parse().ok()
    }
    let mut config = RelayConfig::default();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, value) = line.split_once(' ').unwrap_or((line, ""));
        let value = value.trim();
        let known = match name {
            "address" => number(value).map(|v| config.address = v),
            "port" => number(value).map(|v| config.port = v),
            "password" => {
                config.password = value.into();
                Some(())
            }
            "max_sessions" => number(value).map(|v: u16| config.max_sessions = v.into()),
            "max_guests" => number(value).map(|v: u16| config.max_guests = v.into()),
            "max_megabits" => number(value).map(|v| config.max_megabits = v),
            _ => return Err(format!("unknown setting '{name}'")),
        };
        // Not the value, as it could be a password.
        known.ok_or_else(|| format!("'{name}' has a wrong value"))?;
    }
    if config.password.chars().count() < SHORTEST_PASSWORD {
        return Err(format!(
            "the password needs at least {SHORTEST_PASSWORD} characters"
        ));
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn settings_are_read_back() {
        let config = RelayConfig {
            address: Ipv4Addr::LOCALHOST,
            port: 1234,
            password: "with a space #1".into(),
            max_sessions: 2,
            max_guests: 3,
            max_megabits: 0,
        };
        assert_eq!(parse(&write(&config)), Ok(config));
    }

    #[test]
    fn mistakes_are_reported() {
        assert!(parse("").is_err() && parse("password short").is_err());
        let password = "password long enough\n";
        assert!(parse(password).is_ok());
        for line in ["port x", "max_guests -1", "max_guest 5", "port"] {
            assert!(parse(&format!("{password}{line}")).is_err(), "{line}");
        }
    }
}
