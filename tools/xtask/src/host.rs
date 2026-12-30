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
use crate::collision::{Database, Filler};
use crate::spacetime::{Server, check_cli};

const USAGE: &str = "usage: cargo xtask host [--module <name>] [--port <port>] \
                     [--zones] [--wipe | --stop]";

const KEEP_OR_WIPE: &str = "To keep its players, publish under another --module name; to delete \
                            them, add --wipe";

const OTHER: &str = "Take another --module name, or give that world's name";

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

/// What there is on the server under the name of a database.
#[derive(Debug)]
struct Found {
    name: String,
    /// Those of its world by their number, `None` if it is from before there were any.
    /// Empty: its publisher did not finish.
    zones: Option<Vec<(u64, Database)>>,
}

/// Which of the names has a database.
fn find(server: &Server, name: &str) -> Result<Option<Found>, String> {
    let zones = "SELECT zone_id, database_name, cells FROM zone";
    let rows = match server.rows(name, zones) {
        Ok(rows) => rows,
        // As the CLI says it. Anything else must not pass for a new database.
        Err(e) if e.contains("failed to find database") => return Ok(None),
        Err(e) if e.contains("no such table: `zone`") => {
            let name = name.to_string();
            return Ok(Some(Found { name, zones: None }));
        }
        Err(e) => return Err(e),
    };
    let zone = |row: &serde_json::Value| {
        let cells = row[2].as_array()?.iter().map(|cell| cell.as_u64());
        let database = Database {
            name: row[1].as_str()?.to_string(),
            cells: cells.collect::<Option<_>>()?,
        };
        Some((row[0].as_u64()?, database))
    };
    let zones: Option<_> = rows.iter().map(zone).collect();
    let zones = Some(zones.ok_or_else(|| format!("the zones of '{name}' are {rows:?}"))?);
    let name = name.to_string();
    Ok(Some(Found { name, zones }))
}

/// Whether the databases that were found are all of one world, and that world is
/// `world`. Not even a wipe may touch another one.
fn check_world(world: &str, found: &[Found]) -> Result<(), String> {
    for Found { name, zones } in found {
        let of = match zones {
            Some(zones) => zones.iter().find(|(id, _)| *id == 0),
            None if name == world => None,
            None => {
                return Err(format!(
                    "the database '{name}' is no zone of '{world}'.\n  {OTHER}"
                ));
            }
        };
        if let Some((_, start)) = of
            && start.name != world
        {
            return Err(format!(
                "the database '{name}' belongs to the world '{}'.\n  {OTHER}",
                start.name
            ));
        }
    }
    Ok(())
}

/// Whether the world that was found can go on with the databases `new`. The server checks
/// the same (`game_shared::zones::check_change`), but only after the publish.
fn check_change(world: &str, found: &[Found], new: &[Database]) -> Result<(), String> {
    let refused = |why: String| Err(format!("{why}.\n  {KEEP_OR_WIPE}"));
    let zones = |found: &Found| found.zones.clone().unwrap_or_default();
    let start = found.iter().find(|found| found.name == world);
    let started = start.is_some_and(|start| !zones(start).is_empty());
    for old in found {
        if !started && !zones(old).is_empty() {
            let name = &old.name;
            return refused(format!(
                "'{name}' is left of a world without its start zone"
            ));
        }
        for (id, was) in zones(old) {
            let goes_on = new.iter().any(|new| {
                new.name == was.name && was.cells.iter().all(|cell| new.cells.contains(cell))
            });
            if !goes_on {
                let name = &was.name;
                return refused(format!("zone {id} ('{name}') would be gone or lose a cell"));
            }
            if !found.iter().any(|found| found.name == was.name) {
                return refused(format!("the database '{}' of zone {id} is gone", was.name));
            }
        }
    }
    Ok(())
}

/// Publishes the filler's world, a database for each of its zones, and gives it its
/// collision.
pub fn publish(server: &Server, filler: &Filler, wipe: bool) -> Result<(), String> {
    let root = crate::project::root();
    let (world, databases) = (filler.world(), filler.databases());
    let spoken = client_protocol(root)?;
    let check_protocol = |database: &str| {
        let rows = server.rows(database, "SELECT protocol_version FROM config")?;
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

    // All that is there of this world, also what it will not have any more.
    let mut names: Vec<String> = databases.iter().map(|d| d.name.clone()).collect();
    let mut found = Vec::new();
    let mut next = 0;
    while let Some(name) = names.get(next) {
        if let Some(database) = find(server, name)? {
            for (_, zone) in database.zones.iter().flatten() {
                if !names.contains(&zone.name) {
                    names.push(zone.name.clone());
                }
            }
            found.push(database);
        }
        next += 1;
    }
    check_world(world, &found)?;
    if wipe {
        // The start zone last: until it is gone, it names the others. A wipe that was
        // interrupted is so noticed by the next publish.
        found.sort_by_key(|found| found.name == world);
        for Found { name, .. } in &found {
            server.delete(name)?;
            println!("deleted: {name}");
        }
    } else {
        // Before the first publish: `init` runs on the first one only, so an older
        // database would run this module and still name its old protocol.
        for Found { name, .. } in &found {
            check_protocol(name)?;
        }
        check_change(world, &found, databases)?;
    }

    for Database { name, .. } in databases {
        server.publish_to_terminal(&root.join("server/game_module"), name)?;
        // The build id has a reducer of its own, because `init` does not run again.
        server.call(name, "set_build_id", &[])?;
        check_protocol(name)?;
    }
    // A zone sleeps until somebody talks to it; this talks to each.
    filler.fill(server.cli(), &server.url())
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
    let filler = Filler::build(false, args.zones, world)?;
    publish(&server, &filler, args.wipe)?;
    let names = filler.databases().iter().map(|d| d.name.as_str());
    println!("published: {}", names.collect::<Vec<_>>().join(", "));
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

    fn database(name: &str, cells: &[u64]) -> Database {
        Database {
            name: name.into(),
            cells: cells.to_vec(),
        }
    }

    /// What is found of a world of these zones, whose numbers are 0, 1, …
    fn found(names: &[&str], world: &[Database]) -> Vec<Found> {
        let found = |name: &&str| Found {
            name: name.to_string(),
            zones: Some((0..).zip(world.iter().cloned()).collect()),
        };
        names.iter().map(found).collect()
    }

    #[test]
    fn a_world_goes_on_only_whole() {
        let old = [database("w", &[1, 2]), database("w-1", &[3])];
        let both = found(&["w", "w-1"], &old);
        let change = |found: &[Found], new: &[Database]| check_change("w", found, new);
        assert_eq!(change(&[], &old), Ok(()), "the first time");
        assert_eq!(change(&both, &old), Ok(()));
        let grown = [
            database("w", &[2, 1, 9]),
            database("w-1", &[3]),
            database("w-2", &[4]),
        ];
        assert_eq!(change(&both, &grown), Ok(()));

        let refused = |found: &[Found], new: &[Database], why: &str| {
            let error = change(found, new).expect_err(why);
            assert!(error.contains(why) && error.contains("--wipe"), "{error}");
        };
        refused(&both, &[database("w", &[1, 2, 3])], "zone 1 ('w-1') would");
        let moved = [database("w", &[1]), database("w-1", &[2, 3])];
        refused(&both, &moved, "zone 0 ('w') would");
        // One zone becomes two, and the cells of the new one were in the old one.
        let one = [database("w", &[1, 2, 3])];
        refused(&found(&["w"], &one), &old, "zone 0 ('w') would");

        // Half a wipe, before and after the start zone was published again.
        refused(&found(&["w"], &old), &old, "'w-1' of zone 1 is gone");
        refused(&found(&["w-1"], &old), &old, "'w-1' is left");
        let mut again = found(&["w", "w-1"], &old);
        again[0].zones = Some(Vec::new());
        refused(&again, &old, "'w-1' is left");
        // Half a first publish.
        again[1].zones = Some(Vec::new());
        assert_eq!(change(&again, &old), Ok(()));
    }

    #[test]
    fn another_world_is_left_alone() {
        let old = [database("w", &[1]), database("w-1", &[2])];
        assert_eq!(check_world("w", &found(&["w", "w-1"], &old)), Ok(()));
        let error = check_world("w-1", &found(&["w-1"], &old)).expect_err("a zone of w");
        assert!(error.contains("belongs to the world 'w'"), "{error}");
        let alone = found(&["w-1"], &[database("w-1", &[1])]);
        let error = check_world("w", &alone).expect_err("a world by itself");
        assert!(error.contains("belongs to the world 'w-1'"), "{error}");

        let before_zones = |name: &str| {
            let name = name.to_string();
            [Found { name, zones: None }]
        };
        assert_eq!(check_world("w", &before_zones("w")), Ok(()));
        let error = check_world("w", &before_zones("w-1")).expect_err("some old world");
        assert!(error.contains("is no zone of 'w'"), "{error}");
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
