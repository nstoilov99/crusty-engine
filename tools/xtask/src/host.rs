//! `cargo xtask host`: a local game server to join, on Linux and Windows. With
//! `--zones` its world has a database for each zone of the world manifest.
//!
//! Starts SpacetimeDB unless it is running, publishes the server module and
//! ends; the server stays until `cargo xtask host --stop`. Its port is not
//! SpacetimeDB's own 3000, where the user may run a server with their login.
//! `scripts/host_local.ps1` and the editor (Listen Server, and MP Server in
//! the build dialog) host with it too.

use std::fs;
use std::path::Path;

use crate::at;
use crate::collision::Filler;
use crate::spacetime::{Server, check_cli};

const USAGE: &str = "usage: cargo xtask host [--module <name>] [--port <port>] \
                     [--zones] [--wipe | --stop]";

const KEEP_OR_WIPE: &str = "To keep its players, publish under another --module name; to delete \
                            them, add --wipe";

#[derive(Debug, PartialEq)]
struct Args {
    module: String,
    port: u16,
    zones: bool,
    wipe: bool,
    stop: bool,
}

fn parse(args: &[String]) -> Result<Args, String> {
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

/// The protocol that clients of this checkout speak. Read from the source:
/// depending on `game_shared` would make xtask build the physics library.
fn client_protocol(root: &Path) -> Result<u32, String> {
    let schema = root.join("game_shared/src/net/schema.rs");
    let text = fs::read_to_string(&schema).map_err(at(&schema))?;
    text.split_once("pub const PROTOCOL_VERSION: u32 = ")
        .and_then(|(_, rest)| rest.split(';').next()?.parse().ok())
        .ok_or_else(|| format!("{}: no PROTOCOL_VERSION", schema.display()))
}

/// Publishes a world, with a database for each of its `zones` or with one, and gives
/// it its collision. Returns the databases' names, that of the start zone first.
pub fn publish(
    server: &Server,
    world: &str,
    zones: bool,
    wipe: bool,
) -> Result<Vec<String>, String> {
    let root = crate::project::root();
    let filler = Filler::build(false, zones)?;
    let databases = filler.databases(world)?;
    let spoken = client_protocol(root)?;
    let protocol = |database: &str| server.rows(database, "SELECT protocol_version FROM config");
    let check = |database: &str, rows: Vec<serde_json::Value>| {
        let found = rows.first().map(|row| row[0].to_string());
        let found = found.unwrap_or_else(|| "unknown".into());
        if found == spoken.to_string() {
            return Ok(());
        }
        Err(format!(
            "the database '{database}' is of protocol {found} and clients of this checkout \
             speak {spoken}.\n  {KEEP_OR_WIPE}"
        ))
    };
    // Before the first publish: `init` runs on the first one only, so an older
    // database would run this module and still name its old protocol. No
    // answer means that there is no database yet.
    for database in &databases {
        if !wipe && let Ok(rows) = protocol(database) {
            check(database, rows)?;
            let found = server.rows(database, "SELECT zone_id FROM zone")?.len();
            // None: its publisher did not finish.
            if found != 0 && found != databases.len() {
                return Err(format!(
                    "the database '{database}' is of a world with {found} zones and not {}.\n  \
                     {KEEP_OR_WIPE}",
                    databases.len()
                ));
            }
        }
    }
    for database in &databases {
        server.publish_to_terminal(&root.join("server/game_module"), database, wipe)?;
        // The build id has a reducer of its own, because `init` does not run again.
        server.call(database, "set_build_id", &[])?;
        check(database, protocol(database)?)?;
    }
    // A zone sleeps until somebody talks to it; this talks to each.
    filler.fill(server.cli(), &server.url(), world)?;
    Ok(databases)
}

pub fn run(args: &[String]) -> Result<bool, String> {
    let args = parse(args)?;
    let root = crate::project::root();
    // Not under the target directory: `cargo clean` must not delete players.
    let dir = root.join(".spacetime").join(args.port.to_string());
    fs::create_dir_all(&dir).map_err(at(&dir))?;
    // The editor can ask for a publish while another one runs. Held until this
    // program ends.
    let lock = dir.join("lock");
    // Not `File::create`: Windows may refuse to truncate a file that is locked.
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&lock)
        .map_err(at(&lock))?;
    lock.lock().map_err(|e| format!("cannot lock: {e}"))?;
    let server = Server::new(dir, args.port);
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

    let version = check_cli(root)?;
    let url = server.url();
    let state = match server.start(false)? {
        true => "started",
        false => "already running",
    };
    println!("SpacetimeDB {version} at {url} ({state}); publishing…");
    let world = &args.module;
    let databases = publish(&server, world, args.zones, args.wipe)?;
    println!("published: {}", databases.join(", "));
    // As somebody else than the editor, which may be playing here too: the
    // later one of two clients with one login puts the other out.
    println!(
        "  join:  cargo run -p game_client --features asset-disk -- --connect {url} {world} --net-id player2"
    );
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

    #[test]
    fn the_protocol_is_found_in_the_source() {
        assert!(client_protocol(crate::project::root()).expect("found") >= 7);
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
