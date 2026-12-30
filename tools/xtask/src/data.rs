//! `cargo xtask publish-data`: gives a server the abilities of `content/data/abilities.table`
//! while people play, and never the module. The server of `cargo xtask host` with the same
//! arguments, or with `--server` one elsewhere, with your login.

use std::process::Command;

use crate::host;
use crate::spacetime::{address, rows_at};
use crate::world::{Division, Filler, publish_data};

const USAGE: &str = "usage: cargo xtask publish-data [--zones] [--module <name>] \
                     [--port <port> | --server <address or name>]";

/// The server elsewhere, and the rest of the arguments.
fn parse(args: &[String]) -> Result<(Option<String>, host::Args), String> {
    let mut rest = args.to_vec();
    let mut elsewhere = None;
    if let Some(at) = rest.iter().position(|arg| arg == "--server") {
        let named = rest.drain(at..(at + 2).min(rest.len())).nth(1);
        elsewhere = Some(named.ok_or(USAGE)?);
    }
    let wrong = |arg: &String| {
        matches!(arg.as_str(), "--wipe" | "--stop") || (arg == "--port" && elsewhere.is_some())
    };
    if rest.iter().any(wrong) {
        return Err(USAGE.into());
    }
    let args = host::parse(&rest).map_err(|_| USAGE)?;
    Ok((elsewhere, args))
}

pub fn run(args: &[String]) -> Result<bool, String> {
    let (elsewhere, args) = parse(args)?;
    let filler = || Filler::build(false, Division::by_flag(args.zones), &args.module);
    if let Some(server) = elsewhere {
        let url = address(&server)?;
        let ask = |database: &str, query: &str| rows_at(&url, database, query);
        publish_data(&ask, Command::new("spacetime"), &url, &filler()?)?;
        return Ok(true);
    }
    let (server, _lock) = host::server(args.port)?;
    if server.port_is_free() {
        let port = args.port;
        return Err(format!(
            "no server at port {port}: `cargo xtask host` starts one"
        ));
    }
    let ask = |database: &str, query: &str| server.rows(database, query);
    publish_data(&ask, server.cli(), &server.url(), &filler()?)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let parse = |line: &str| {
            let args: Vec<_> = line.split_whitespace().map(String::from).collect();
            parse(&args)
        };
        let (elsewhere, local) = parse("").expect("the server of `host`");
        assert_eq!((elsewhere, Ok(local)), (None, host::parse(&[])));
        let (elsewhere, args) = parse("--zones --server maincloud --module w").expect("valid");
        assert_eq!(elsewhere.as_deref(), Some("maincloud"));
        assert!(args.zones && args.module == "w");
        for wrong in ["--server", "--wipe", "--stop", "--server a --port 1", "x"] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
    }
}
