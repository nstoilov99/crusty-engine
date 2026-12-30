//! `fill_collision <server> <world> <content>`: makes the published database `<world>`
//! a world of one zone, with the cooked collision of its scene from the `content`
//! folder. With `--zones` it is a zone for each one in the world manifest, and
//! all their databases have to be published. The login that published them comes on
//! stdin, because other users of the computer can read a command line.
//!
//! `--databases <world> <content>` prints a line for each of those databases, its name
//! and the ids of its cells, once the zones and the collision are sound. The start zone
//! comes first.
//!
//! `cargo xtask host`, `cargo xtask server-gate` and `server/publish.ps1` run it.

use std::path::Path;
use std::process::ExitCode;

use game_client_net::collision::{zone_rows, Publisher};
use game_shared::collision::cooked::CookedWorld;
use game_shared::collision::store::ChunkStore;
use game_shared::net::schema::{WORLD_COLLISION, WORLD_MANIFEST};
use game_shared::world_grid::cell_key;
use game_shared::world_manifest::WorldManifest;
use game_shared::zones::{self, from_manifest, Zone};
use glam::Vec3;

const USAGE: &str = "\
usage: fill_collision [--zones] <server> <world> <content>  (the login on stdin)
       fill_collision [--zones] --databases <world> <content>";

/// A spawn point is on the ground or up to this far above it.
const DROP_M: f32 = 1.5;

/// The zones and the collision, once they fit each other.
fn read(world: &str, content: &str, many: bool) -> Result<(Vec<Zone>, CookedWorld), String> {
    let content = Path::new(content);
    let folder = content.join(WORLD_COLLISION);
    let cooked = CookedWorld::read(&folder)?;
    // What cannot be built is not worth sending.
    let store = cooked.store()?;
    let path = content.join(WORLD_MANIFEST);
    let at = |e: String| format!("{}: {e}", path.display());
    let manifest = std::fs::read(&path).map_err(|e| at(e.to_string()))?;
    let manifest: WorldManifest = ron::de::from_bytes(&manifest).map_err(|e| at(e.to_string()))?;
    let zones = from_manifest(&manifest, world, many).map_err(at)?;
    let places = cooked.cells.iter().map(|cell| cell.chunk.coord.into());
    zones::check(&zones, &places.collect::<Vec<_>>())
        .map_err(|e| format!("{} with {}: {e}", path.display(), folder.display()))?;
    match zones.iter().find(|zone| !on_ground(&store, zone)) {
        Some(Zone { id, .. }) => Err(at(format!("the spawn point of zone {id} is not on ground"))),
        None => Ok((zones, cooked)),
    }
}

fn on_ground(store: &ChunkStore, zone: &Zone) -> bool {
    // From a little above, so that it finds ground at the very height.
    const ABOVE: f32 = 0.1;
    let from = zone.spawn_point + Vec3::Z * ABOVE;
    store.raycast(from, -Vec3::Z, ABOVE + DROP_M).is_some()
}

fn run() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let given = args.len();
    args.retain(|arg| arg != "--zones");
    let many = args.len() < given;
    let (server, world, content) = match args.as_slice() {
        [names, world, content] if names == "--databases" => {
            for zone in read(world, content, many)?.0 {
                let cells = zone
                    .cells
                    .iter()
                    .map(|cell| format!(" {}", cell_key(*cell)));
                println!("{}{}", zone.database, cells.collect::<String>());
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
    let mut connected = Vec::new();
    for zone in zones {
        let publisher = Publisher::connect(server, &zone.database, token);
        let publisher = publisher.map_err(|e| format!("'{}': {e}", zone.database))?;
        connected.push((zone, publisher));
    }
    let rows = zone_rows(&connected);
    // The start zone first: it alone can have been a world of one zone before, and
    // then it refuses.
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
