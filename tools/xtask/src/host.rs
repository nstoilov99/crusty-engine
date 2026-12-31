//! `cargo xtask host`: a local game server to join, on Linux and Windows. With
//! `--zones` its world has a database for each zone of the world manifest.
//!
//! Starts SpacetimeDB unless it is running, publishes the server module and
//! ends; the server stays until `cargo xtask host --stop`. Its port is not
//! SpacetimeDB's own 3000, where the user may run a server with their login.
//! `scripts/host_local.ps1` and the editor (Listen Server, and MP Server in
//! the build dialog) host with it too.

use std::fs;
use std::path::PathBuf;

use crate::at;
use crate::project::root;
use crate::spacetime::{Server, check_cli};
use crate::world::{Division, Filler, publish};

const USAGE: &str = "usage: cargo xtask host [--module <name>] [--port <port>] \
                     [--zones] [--wipe | --stop]";

#[derive(Debug, PartialEq)]
pub struct Args {
    pub module: String,
    pub port: u16,
    pub zones: bool,
    wipe: bool,
    stop: bool,
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut parsed = Args {
        module: "rust-engine-dev".into(),
        port: 3100,
        zones: false,
        wipe: false,
        stop: false,
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value\n{USAGE}"));
        match arg.as_str() {
            "--module" => parsed.module = value()?.clone(),
            "--port" => {
                let port = value()?;
                let number = port.parse().ok().filter(|port| *port != 0);
                parsed.port = number.ok_or(format!("'{port}' is no port"))?;
            }
            "--zones" => parsed.zones = true,
            "--wipe" => parsed.wipe = true,
            "--stop" => parsed.stop = true,
            _ => return Err(format!("unknown argument '{arg}'\n{USAGE}")),
        }
    }
    // SpacetimeDB's own rule, checked here so that a wrong name fails before
    // the build and not after it.
    let words = |name: &str| {
        name.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
    };
    if !words(&parsed.module) {
        return Err(format!(
            "'{}' is no database name: lowercase letters, digits and single dashes",
            parsed.module
        ));
    }
    if parsed.stop && (parsed.wipe || parsed.zones) {
        return Err(USAGE.into());
    }
    Ok(parsed)
}

/// Not under the target directory: `cargo clean` must not delete players.
pub fn folder(port: u16) -> PathBuf {
    root().join(".spacetime").join(port.to_string())
}

/// The local server at a port, and its lock, held until it is dropped: the editor can ask
/// for a publish while another one runs.
pub fn server(port: u16) -> Result<(Server, fs::File), String> {
    let dir = folder(port);
    fs::create_dir_all(&dir).map_err(at(&dir))?;
    let lock = dir.join("lock");
    // Not `File::create`: Windows may refuse to truncate a file that is locked.
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&lock)
        .map_err(at(&lock))?;
    lock.lock().map_err(|e| format!("cannot lock: {e}"))?;
    Ok((Server::new(dir, port), lock))
}

pub fn run(args: &[String]) -> Result<bool, String> {
    let args = parse(args)?;
    let (server, _lock) = server(args.port)?;
    if args.stop {
        println!(
            "{}",
            match server.stop()? {
                true => "stopped",
                false => "it was not running",
            }
        );
        return Ok(true);
    }

    let version = check_cli(root())?;
    let url = server.url();
    let state = match server.start(false)? {
        true => "started",
        false => "already running",
    };
    println!("SpacetimeDB {version} at {url} ({state}); publishing…");
    let world = &args.module;
    let filler = Filler::build(false, Division::by_flag(args.zones), world)?;
    publish(&server, &filler, args.wipe)?;
    let names = filler.databases().iter().map(|d| d.name.as_str());
    println!("published: {}", names.collect::<Vec<_>>().join(", "));
    // As somebody else than the editor, which may be playing here too: the
    // later one of two clients with one login puts the other out.
    println!(
        "  join:  cargo run -p game_client --features asset-disk -- --connect {url} {world} --net-id player2"
    );
    if let Some(zone) = filler.databases().get(1) {
        println!(
            "  in another zone:  --connect {url} {} --world {world} --net-id player2",
            zone.name
        );
    }
    println!("  stop:  cargo xtask host --stop --port {}", args.port);
    println!(
        "  logs:  spacetime --config-path \"{}\" logs --server {url} {world}",
        server.config().display()
    );
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Result<Args, String> {
        parse(
            &line
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>(),
        )
    }

    /// Everything that names the local server without asking for it here. Not
    /// project.ron and the layout: the editor saves other choices to them.
    #[test]
    fn every_default_is_this_server() {
        let Args { port, module, .. } = args("").expect("valid");
        for (file, port) in [
            (
                "game_shared/src/net/local.rs",
                format!("127.0.0.1:{port}\""),
            ),
            ("scripts/host_local.ps1", format!("$Port = {port}\n")),
        ] {
            let text = fs::read_to_string(crate::project::root().join(file)).expect(file);
            let text = text.replace('\r', "");
            assert!(text.contains(&port), "{file}: another port");
            let module = format!("\"{module}\"");
            assert!(text.contains(&module), "{file}: another database");
        }
    }

    #[test]
    fn arguments() {
        let default = args("").expect("valid");
        assert!(!default.wipe && !default.stop && !default.zones);
        let all = args("--module test --port 3200 --wipe --zones").expect("valid");
        assert_eq!(
            (all.module.as_str(), all.port, all.wipe, all.zones),
            ("test", 3200, true, true)
        );
        for wrong in [
            "--port",
            "--port x",
            "--port 0",
            "--wipe --stop",
            "--zones --stop",
            "extra",
            "--module --delete-data=always",
            "--module Name",
            "--module a--b",
        ] {
            assert!(args(wrong).is_err(), "{wrong}");
        }
    }
}
