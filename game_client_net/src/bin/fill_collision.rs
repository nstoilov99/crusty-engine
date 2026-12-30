//! `fill_collision <server> <world> <content>`: makes the published database `<world>`
//! a world of one zone, with the cooked collision of its scene from the `content`
//! folder. With `--zones` it is a zone for each one in the world manifest, and
//! all their databases have to be published. The login that published them comes on
//! stdin, because other users of the computer can read a command line.
//! `--databases <world> <content>` prints the names of those databases, and
//! `--check <content>` only looks whether it could fill them.
//!
//! `cargo xtask host`, `cargo xtask server-gate` and `server/publish.ps1` run it.

use std::path::Path;
use std::process::ExitCode;

use game_client_net::collision::{rows, Publisher};
use game_shared::collision::cooked::CookedWorld;
use game_shared::net::schema::{WORLD_COLLISION, WORLD_MANIFEST};
use game_shared::world_manifest::WorldManifest;
use game_shared::zones::{self, zones, Zone};

const USAGE: &str = "\
usage: fill_collision [--zones] <server> <world> <content>  (the login on stdin)
       fill_collision [--zones] --databases <world> <content>
       fill_collision [--zones] --check <content>";

/// The zones and the collision, once they fit each other.
fn read(world: &str, content: &str, many: bool) -> Result<(Vec<Zone>, CookedWorld), String> {
    let content = Path::new(content);
    let cooked = CookedWorld::read(&content.join(WORLD_COLLISION))?;
    // What cannot be built is not worth sending.
    cooked.store()?;
    let path = content.join(WORLD_MANIFEST);
    let at = |e: String| format!("{}: {e}", path.display());
    let manifest = std::fs::read(&path).map_err(|e| at(e.to_string()))?;
    let manifest: WorldManifest = ron::de::from_bytes(&manifest).map_err(|e| at(e.to_string()))?;
    let zones = zones(&manifest, world, many).map_err(at)?;
    let places = cooked.cells.iter().map(|cell| cell.chunk.coord.into());
    zones::check(&zones, &places.collect::<Vec<_>>())?;
    Ok((zones, cooked))
}

fn run() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let given = args.len();
    args.retain(|arg| arg != "--zones");
    let many = args.len() < given;
    let (server, world, content) = match args.as_slice() {
        [check, content] if check == "--check" => return read("world", content, many).map(drop),
        [names, world, content] if names == "--databases" => {
            for zone in read(world, content, many)?.0 {
                println!("{}", zone.database);
            }
            return Ok(());
        }
        [server, world, content] => (server, world, content),
        _ => return Err(USAGE.into()),
    };
    let (zones, cooked) = read(world, content, many)?;
    let token = std::io::read_to_string(std::io::stdin()).map_err(|e| format!("stdin: {e}"))?;
    let token = token.trim();
    if token.is_empty() {
        return Err("no login on stdin".into());
    }
    // All of them before anything changes in one.
    let mut databases = Vec::new();
    for Zone { database, .. } in &zones {
        let connected = Publisher::connect(server, database, token);
        databases.push(connected.map_err(|e| format!("'{database}': {e}"))?);
    }
    let rows = rows(&zones, &databases);
    // The start zone first: it alone can have been a world of one zone before, and
    // then it refuses.
    for (zone, publisher) in zones.iter().zip(&databases) {
        let name = &zone.database;
        let sent = publisher.fill(&rows, &cooked);
        match sent.map_err(|e| format!("'{name}': {e}"))? {
            true => println!("'{name}' has new collision."),
            false => println!("'{name}' has this collision already."),
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: collision: {e}");
            ExitCode::FAILURE
        }
    }
}
