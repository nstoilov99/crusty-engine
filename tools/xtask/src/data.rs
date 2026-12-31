//! `cargo xtask publish-data`: gives a server the abilities of `content/data/abilities.table`
//! while people play, and never the module. The server of `cargo xtask host` with the same
//! arguments, or with `--server` one elsewhere, with your login. `--content` is for the editor,
//! whose project can be another folder.

use std::path::PathBuf;
use std::process::Command;

use crate::host;
use crate::project::root;
use crate::spacetime::{address, rows_at};
use crate::world::{Division, Filler, publish_data};

const USAGE: &str = "usage: cargo xtask publish-data [--zones] [--module <name>] \
                     [--port <port> | --server <address or name>] [--content <folder>]";

#[derive(Debug, PartialEq)]
struct Args {
    /// The server, when it is not that of `host`.
    elsewhere: Option<String>,
    content: PathBuf,
    host: host::Args,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut rest = args.to_vec();
    let mut take = |name: &str| match rest.iter().position(|arg| arg == name) {
        Some(at) => {
            let named = rest.drain(at..(at + 2).min(rest.len())).nth(1);
            named.ok_or(USAGE).map(Some)
        }
        None => Ok(None),
    };
    let elsewhere = take("--server")?;
    let content = take("--content")?;
    let wrong = |arg: &String| {
        matches!(arg.as_str(), "--wipe" | "--stop") || (arg == "--port" && elsewhere.is_some())
    };
    if rest.iter().any(wrong) {
        return Err(USAGE.into());
    }
    Ok(Args {
        elsewhere,
        content: content.map_or_else(|| root().join("content"), PathBuf::from),
        host: host::parse(&rest).map_err(|_| USAGE)?,
    })
}

pub fn run(args: &[String]) -> Result<bool, String> {
    let Args {
        elsewhere,
        content,
        host: args,
    } = parse(args)?;
    let world = || Filler::for_data(Division::by_flag(args.zones), &args.module, &content);
    if let Some(server) = elsewhere {
        let url = address(&server)?;
        let ask = |database: &str, query: &str| rows_at(&url, database, query);
        publish_data(&ask, Command::new("spacetime"), &url, &world()?)?;
        return Ok(true);
    }
    let (server, _lock) = host::server(args.port)?;
    server.check_runs()?;
    let ask = |database: &str, query: &str| server.rows(database, query);
    publish_data(&ask, server.cli(), &server.url(), &world()?)?;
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
        let local = parse("").expect("the server of `host`");
        assert_eq!((local.elsewhere, Ok(local.host)), (None, host::parse(&[])));
        assert_eq!(local.content, root().join("content"));
        let args = parse("--zones --server maincloud --content c --module w").expect("valid");
        assert_eq!(args.elsewhere.as_deref(), Some("maincloud"));
        assert_eq!(args.content, PathBuf::from("c"));
        assert!(args.host.zones && args.host.module == "w");
        for wrong in [
            "--server",
            "--content",
            "--wipe",
            "--stop",
            "--server a --port 1",
            "x",
        ] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
    }
}
