//! `cargo xtask host`: a local game server to join, on Linux and Windows.
//!
//! Starts SpacetimeDB unless it is running, publishes the server module and
//! ends; the server stays until `cargo xtask host --stop`. Its port is not
//! SpacetimeDB's own 3000, where the user may run a server with their login.
//! `scripts/host_local.ps1` and the editor (Listen Server, and MP Server in
//! the build dialog) host with it too.

use std::fs;
use std::path::Path;

use crate::at;
use crate::spacetime::{Server, check_cli};

const USAGE: &str = "usage: cargo xtask host [--module <name>] [--port <port>] [--wipe | --stop]";

#[derive(Debug, PartialEq)]
struct Args {
    module: String,
    port: u16,
    wipe: bool,
    stop: bool,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut parsed = Args {
        module: "rust-engine-dev".into(),
        port: 3100,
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
    if parsed.wipe && parsed.stop {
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
    let module = &args.module;
    let spoken = client_protocol(root)?;
    let protocol = || server.rows(module, "SELECT protocol_version FROM config");
    let check = |rows: Vec<serde_json::Value>| {
        let found = rows.first().map(|row| row[0].to_string());
        let found = found.unwrap_or_else(|| "unknown".into());
        if found == spoken.to_string() {
            return Ok(());
        }
        Err(format!(
            "the database '{module}' is of protocol {found} and clients of this checkout \
             speak {spoken}.\n  To keep its players, publish under another --module name; \
             to delete them, add --wipe"
        ))
    };
    // Before the publish: `init` runs on the first one only, so an older
    // database would run this module and still name its old protocol. No
    // answer means that there is no database yet.
    if !args.wipe
        && let Ok(rows) = protocol()
    {
        check(rows)?;
    }
    server.publish_to_terminal(&root.join("server/game_module"), module, args.wipe)?;
    // The build id has a reducer of its own, because `init` does not run again.
    server.call(module, "set_build_id", &[])?;
    check(protocol()?)?;
    println!("'{module}' is published, protocol {spoken}.");
    // As somebody else than the editor, which may be playing here too: the
    // later one of two clients with one login puts the other out.
    println!("  join:  cargo run -p game_client -- --connect {url} {module} --net-id player2");
    println!("  stop:  cargo xtask host --stop --port {}", args.port);
    println!(
        "  logs:  spacetime --config-path \"{}\" logs --server {url} {module}",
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
            ("scripts/export_windows.ps1", format!("127.0.0.1:{port}\"")),
            ("scripts/export_windows.sh", format!("127.0.0.1:{port}\"")),
            ("scripts/host_local.ps1", format!("$Port = {port}\n")),
            (
                "tools/net_bots/run_scenarios.ps1",
                format!("127.0.0.1:{port}\""),
            ),
            ("tools/net_bots/tick_stats.ps1", format!("$Port = {port}\n")),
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
        assert!(!default.wipe && !default.stop);
        let all = args("--module test --port 3200 --wipe").expect("valid");
        assert_eq!(
            (all.module.as_str(), all.port, all.wipe),
            ("test", 3200, true)
        );
        for wrong in [
            "--port",
            "--port x",
            "--port 0",
            "--wipe --stop",
            "extra",
            "--module --delete-data=always",
            "--module Name",
            "--module a--b",
        ] {
            assert!(args(wrong).is_err(), "{wrong}");
        }
    }
}
