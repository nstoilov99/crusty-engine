//! `fill_collision <server> <world> <content>`: makes the published database `<world>`
//! a world of one zone, with the cooked collision of its scene from the `content`
//! folder. With `--zones` it is a zone for each one in the world manifest, and
//! all their databases have to be published.
//!
//! `--databases <world> <content>` prints a line for each of those databases, once the
//! zones and the collision are sound: the number of the zone, the name and the ids of
//! the cells. The start zone comes first.
//!
//! To fill them, the login that published them comes on the first line of stdin, because
//! other users of the computer can read a command line. After it comes what `--databases`
//! printed, so that what was published is what gets filled.
//!
//! `cargo xtask host`, `cargo xtask server-gate` and `server/publish.ps1` run it.

use std::path::Path;
use std::process::ExitCode;

use game_client_net::collision::{zone_rows, Publisher};
use game_shared::collision::cooked::CookedWorld;
use game_shared::net::schema::{WORLD_COLLISION, WORLD_MANIFEST, WORLD_SCENE};
use game_shared::world_grid::cell_key;
use game_shared::world_manifest::WorldManifest;
use game_shared::zones::{self, from_manifest, Division, Zone};

const USAGE: &str = "\
usage: fill_collision [--zones] <server> <world> <content>  (stdin: the login, and what --databases prints)
       fill_collision [--zones] --databases <world> <content>";

/// The zones and the collision, once they fit each other.
fn read(
    world: &str,
    content: &str,
    division: Division,
) -> Result<(Vec<Zone>, CookedWorld), String> {
    let content = Path::new(content);
    let folder = content.join(WORLD_COLLISION);
    let cooked = CookedWorld::read(&folder)?;
    // What cannot be built is not worth sending.
    let store = cooked.store()?;
    let path = content.join(WORLD_MANIFEST);
    let at = |e: String| format!("{}: {e}", path.display());
    let manifest = std::fs::read(&path).map_err(|e| at(e.to_string()))?;
    let manifest: WorldManifest = content_format::read(&manifest).map_err(at)?;
    manifest.check(WORLD_SCENE).map_err(at)?;
    let zones = from_manifest(&manifest, world, division).map_err(at)?;
    let places = cooked.cells.iter().map(|cell| cell.chunk.coord.into());
    zones::check(&zones, &places.collect::<Vec<_>>())
        .map_err(|e| format!("{} with {}: {e}", path.display(), folder.display()))?;
    for zone in &zones {
        zones::check_ground(&store, zone).map_err(at)?;
    }
    Ok((zones, cooked))
}

/// A line for each database: the number of its zone, its name and the ids of its cells.
fn listed(zones: &[Zone]) -> String {
    let mut text = String::new();
    for zone in zones {
        text += &format!("{} {}", zone.id, zone.database);
        for cell in &zone.cells {
            text += &format!(" {}", cell_key(*cell));
        }
        text.push('\n');
    }
    text
}

fn run() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let given = args.len();
    args.retain(|arg| arg != "--zones");
    let division = match args.len() < given {
        true => Division::Many,
        false => Division::One,
    };
    let (server, world, content) = match args.as_slice() {
        [names, world, content] if names == "--databases" => {
            print!("{}", listed(&read(world, content, division)?.0));
            return Ok(());
        }
        [server, world, content] => (server, world, content),
        _ => return Err(USAGE.into()),
    };
    let (zones, cooked) = read(world, content, division)?;
    let input = std::io::read_to_string(std::io::stdin()).map_err(|e| format!("stdin: {e}"))?;
    let (token, expected) = input.split_once('\n').ok_or(USAGE)?;
    if listed(&zones) != expected {
        return Err("the world manifest has changed meanwhile. Do it again".into());
    }
    // All of them before anything changes in one.
    let mut connected = Vec::new();
    for zone in &zones {
        let publisher = Publisher::connect(server, &zone.database, token);
        let publisher = publisher.map_err(|e| format!("'{}': {e}", zone.database))?;
        publisher
            .check_change(&zones)
            .map_err(|e| format!("'{}': {e}", zone.database))?;
        connected.push((zone.clone(), publisher));
    }
    let rows = zone_rows(&connected);
    // The start zone first: from then on it names the others.
    for (Zone { database, .. }, publisher) in &connected {
        let sent = publisher.fill(&rows, &cooked);
        match sent.map_err(|e| format!("'{database}': {e}"))? {
            true => println!("'{database}' has new collision."),
            false => println!("'{database}' has this collision already."),
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
