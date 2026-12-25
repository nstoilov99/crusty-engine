//! `cargo xtask host`: a local game server to join, on Linux and Windows.
//!
//! Starts SpacetimeDB unless it is running, publishes the server module and
//! ends; the server stays until `cargo xtask host --stop`.

use std::path::Path;

use game_shared::net::schema::PROTOCOL_VERSION;

use crate::project::target_dir;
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
        port: 3000,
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
                parsed.port = port.parse().map_err(|_| format!("'{port}' is no port"))?;
            }
            "--wipe" => parsed.wipe = true,
            "--stop" => parsed.stop = true,
            _ => return Err(format!("unknown argument '{arg}'\n{USAGE}")),
        }
    }
    if parsed.wipe && parsed.stop {
        return Err(USAGE.into());
    }
    Ok(parsed)
}

pub fn run(args: &[String]) -> Result<bool, String> {
    let args = parse(args)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = target_dir(&root)?.join(format!("spacetime-{}", args.port));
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

    let version = check_cli(&root)?;
    let url = server.url();
    let state = match server.start(false)? {
        true => "started",
        false => "already running",
    };
    println!("SpacetimeDB {version} at {url} ({state}); publishing…");
    let module = &args.module;
    server.publish(&root.join("server/game_module"), module, args.wipe)?;
    // `init` runs on the first publish only: the build id has a reducer of
    // its own, and the protocol of an older database stays what it was.
    server.call(module, "set_build_id", &[])?;
    let protocol = server.number(module, "SELECT protocol_version FROM config")?;
    if protocol != PROTOCOL_VERSION {
        return Err(format!(
            "the database '{module}' is of protocol {protocol} and clients of this checkout \
             speak {PROTOCOL_VERSION}.\n  The same command with --wipe makes a new one; its \
             players are lost"
        ));
    }
    println!("'{module}' is published, protocol {protocol}.");
    println!("  join:  cargo run -p game_client -- --connect {url} {module}");
    println!("  stop:  cargo xtask host --stop --port {}", args.port);
    println!("  logs:  {:?} logs --server {url} {module}", server.cli());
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
    fn arguments() {
        let default = args("").expect("valid");
        assert_eq!(
            (default.module.as_str(), default.port),
            ("rust-engine-dev", 3000)
        );
        assert!(!default.wipe && !default.stop);
        let all = args("--module test --port 3100 --wipe").expect("valid");
        assert_eq!(
            (all.module.as_str(), all.port, all.wipe),
            ("test", 3100, true)
        );
        for wrong in ["--port", "--port x", "--wipe --stop", "extra"] {
            assert!(args(wrong).is_err(), "{wrong}");
        }
    }
}
