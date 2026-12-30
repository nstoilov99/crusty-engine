//! `fill_collision <server> <world> <content>`: makes the published database `<world>`
//! a world of one zone, with the cooked collision of its scene and the abilities from the
//! `content` folder. With `--zones` it is a zone for each one in the world manifest, and
//! all their databases have to be published.
//!
//! `--databases <world> <content>` prints a line for each of those databases, once the
//! zones, the collision and the abilities are sound: the number of the zone, the name and the ids of
//! the cells. The start zone comes first. With `--data` after it, it is enough that the world
//! manifest and the abilities are sound.
//!
//! To fill them, the login that published them comes on the first line of stdin, because
//! other users of the computer can read a command line. After it comes what `--databases`
//! printed, so that what was published is what gets filled.
//!
//! `--abilities <server> <content>` gives only the abilities, to databases that are filled
//! already. After the login comes a line for each of them, its name. It goes on after one
//! that fails, says how each ended, and may be run again.
//!
//! `cargo xtask host`, `cargo xtask server-gate` and `server/publish.ps1` run it.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use game_client_net::collision::{zone_rows, AbilityFile, Publisher};
use game_shared::collision::cooked::CookedWorld;
use game_shared::combat::Ability;
use game_shared::net::schema::{WORLD_COLLISION, WORLD_MANIFEST, WORLD_SCENE};
use game_shared::table::TableRow;
use game_shared::world_grid::cell_key;
use game_shared::world_manifest::WorldManifest;
use game_shared::zones::{self, from_manifest, Division, Zone};

const USAGE: &str = "\
usage: fill_collision [--zones] <server> <world> <content>  (stdin: the login, and what --databases prints)
       fill_collision [--zones] --databases <world> [--data] <content>
       fill_collision --abilities <server> <content>  (stdin: the login, and the name of each database)";

fn manifest_at(content: &str) -> PathBuf {
    Path::new(content).join(WORLD_MANIFEST)
}

/// The zones, as the world manifest has them.
fn read_zones(world: &str, content: &str, division: Division) -> Result<Vec<Zone>, String> {
    let path = manifest_at(content);
    let at = |e: String| format!("{}: {e}", path.display());
    let manifest = std::fs::read(&path).map_err(|e| at(e.to_string()))?;
    let manifest: WorldManifest = content_format::read(&manifest).map_err(at)?;
    manifest.check(WORLD_SCENE).map_err(at)?;
    from_manifest(&manifest, world, division).map_err(at)
}

/// The zones and the collision, once they fit each other.
fn read(
    world: &str,
    content: &str,
    division: Division,
) -> Result<(Vec<Zone>, CookedWorld), String> {
    let folder = Path::new(content).join(WORLD_COLLISION);
    let cooked = CookedWorld::read(&folder)?;
    // What cannot be built is not worth sending.
    let store = cooked.store()?;
    let zones = read_zones(world, content, division)?;
    let path = manifest_at(content);
    let places = cooked.cells.iter().map(|cell| cell.chunk.coord.into());
    zones::check(&zones, &places.collect::<Vec<_>>())
        .map_err(|e| format!("{} with {}: {e}", path.display(), folder.display()))?;
    for zone in &zones {
        zones::check_ground(&store, zone).map_err(|e| format!("{}: {e}", path.display()))?;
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

fn abilities(content: &str) -> Result<AbilityFile, String> {
    AbilityFile::read(&Path::new(content).join(Ability::PATH))
}

/// The same, to send them.
fn new_abilities(content: &str) -> Result<AbilityFile, String> {
    let file = abilities(content)?;
    for key in &file.taken_away {
        // With the rest of what this prints, so that the editor can show it.
        println!("warning: '{key}' has no row, so it is taken away from everybody");
    }
    Ok(file)
}

/// The login, and what comes after it.
fn input() -> Result<(String, String), String> {
    let input = std::io::read_to_string(std::io::stdin()).map_err(|e| format!("stdin: {e}"))?;
    let (login, rest) = input.split_once('\n').ok_or(USAGE)?;
    Ok((login.to_string(), rest.to_string()))
}

fn publish_abilities(server: &str, content: &str) -> Result<(), String> {
    let file = new_abilities(content)?;
    let (login, databases) = input()?;
    let mut failed = Vec::new();
    for database in databases.lines() {
        match file.publish(server, database, &login) {
            Ok(true) => println!("'{database}' has the new abilities."),
            Ok(false) => println!("'{database}' has these abilities already."),
            Err(e) => {
                eprintln!("'{database}': {e}");
                failed.push(format!("'{database}'"));
            }
        }
    }
    match failed.is_empty() {
        true => Ok(()),
        false => Err(format!("not published to {}", failed.join(", "))),
    }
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
            abilities(content)?;
            print!("{}", listed(&read(world, content, division)?.0));
            return Ok(());
        }
        [names, world, data, content] if names == "--databases" && data == "--data" => {
            abilities(content)?;
            print!("{}", listed(&read_zones(world, content, division)?));
            return Ok(());
        }
        [only, server, content] if only == "--abilities" => {
            return publish_abilities(server, content);
        }
        [server, world, content] => (server, world, content),
        _ => return Err(USAGE.into()),
    };
    let (zones, cooked) = read(world, content, division)?;
    let abilities = new_abilities(content)?;
    let (token, expected) = input()?;
    if listed(&zones) != expected {
        return Err("the world manifest has changed meanwhile. Do it again".into());
    }
    // All of them before anything changes in one.
    let mut connected = Vec::new();
    for zone in &zones {
        let publisher = Publisher::connect(server, &zone.database, &token);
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
        let new = abilities.publish(server, database, &token);
        if new.map_err(|e| format!("'{database}': {e}"))? {
            println!("'{database}' has new abilities.");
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
