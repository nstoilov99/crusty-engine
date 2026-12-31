//! `cargo xtask fill-world`, which makes published databases a world and gives them
//! its collision and abilities, for a server elsewhere (`server/publish.ps1`). `cargo xtask
//! collision-check`, which tries that on a server of its own.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::project::{cargo, root};
use crate::spacetime::{Throwaway, address, check_cli, rows_at};
use crate::world::{Division, Filler, Found, check_protocol, find_world, login};

const USAGE: &str = "usage: cargo xtask fill-world [--zones] --server <address or name> --module <name>\n       \
                     cargo xtask fill-world [--zones] --check [--wipe] --server <address or name> --module <name>  (before a publish)";

/// `--check` finds all that can go wrong before the publish, and sends nothing. With
/// `--wipe` the publish is to delete the database, so it may be of an older protocol.
pub fn run(args: &[String]) -> Result<bool, String> {
    let zones = args.iter().any(|arg| arg == "--zones");
    let args = args.iter().map(String::as_str);
    let args: Vec<&str> = args.filter(|arg| *arg != "--zones").collect();
    let (check, wipe, server, module) = match args[..] {
        ["--check", "--wipe", "--server", server, "--module", module] => {
            (true, true, server, module)
        }
        ["--check", "--server", server, "--module", module] => (true, false, server, module),
        ["--server", server, "--module", module] => (false, false, server, module),
        _ => return Err(USAGE.into()),
    };
    let url = address(server)?;
    let filler = Filler::build(false, Division::by_flag(zones), module)?;
    if !check {
        filler.fill(Command::new("spacetime"), &url)?;
        return Ok(true);
    }
    login(Command::new("spacetime"))?;
    let ask = |database: &str, query: &str| rows_at(&url, database, query);
    let found = find_world(&ask, module, filler.databases())?;
    if !wipe {
        for Found { name, .. } in &found {
            check_protocol(&ask, name).map_err(|e| {
                format!(
                    "{e}. To keep its players, publish under another module name; a wipe \
                     deletes them"
                )
            })?;
        }
    }
    let count = |found: &Found| found.zones.iter().flatten().count();
    match found.iter().map(count).max() {
        // Neither a publish nor a wipe of one database is right for those.
        Some(many @ 2..) if !zones => {
            Err(format!("'{module}' is a world of {many} zones, not one"))
        }
        _ => Ok(true),
    }
}

/// `cargo xtask collision-check`: a server without collision gets some, gets
/// another one while people play, gets other abilities while they do, and is restarted.
/// The checks are the live tests in `game_client_net/tests/collision.rs` and
/// `abilities.rs`.
pub fn check(args: &[String]) -> Result<bool, String> {
    if let Some(unknown) = args.first() {
        return Err(format!(
            "collision-check takes no argument, got '{unknown}'"
        ));
    }
    const DATABASE: &str = "collision-check";
    check_cli(root())?;
    let run = Throwaway::new("collision-check")?;
    let server = &run.server;
    // On disk, for the restart.
    server.start(false)?;
    server.publish(&root().join("server/game_module"), DATABASE)?;
    let started = Instant::now();
    while server
        .rows(DATABASE, "SELECT id FROM clock WHERE tick > 3")?
        .is_empty()
    {
        if started.elapsed() > Duration::from_secs(10) {
            return Err("the module does not tick".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let npcs = server.rows(DATABASE, "SELECT entity_id FROM npc")?;
    if !npcs.is_empty() {
        return Err(format!("NPCs without ground to stand on: {npcs:?}"));
    }
    let test = |file: &str, name: &str| live_test(&run, DATABASE, file, name);
    if !test("collision", "from_no_collision_to_another_one")? {
        return Ok(false);
    }
    let module = || server.rows(DATABASE, "SELECT program_hash FROM st_module");
    let before = module()?;
    for name in [
        "only_a_new_table_of_the_owner_is_written",
        "an_answer_that_is_lost",
        "a_cooldown_changes_while_people_play",
        "a_cast_and_a_bolt_end_by_the_newest_numbers",
    ] {
        if !test("abilities", name)? {
            return Ok(false);
        }
    }
    if before.is_empty() || module()? != before {
        return Err("the module changed with the abilities".into());
    }
    server.stop()?;
    server.start(false)?;
    test("collision", "after_a_restart")
}

/// Runs one test of `game_client_net/tests/<file>.rs` against the server of a check.
pub fn live_test(run: &Throwaway, database: &str, file: &str, name: &str) -> Result<bool, String> {
    live_tests(run, database, file, &[name])
}

/// And several of a file at once.
pub fn live_tests(
    run: &Throwaway,
    database: &str,
    file: &str,
    names: &[&str],
) -> Result<bool, String> {
    let output = cargo()
        .current_dir(root())
        .args(["test", "-p", "game_client_net", "--test", file])
        .args(["--", "--ignored", "--exact"])
        .args(names)
        .env("CHECK_SERVER", run.server.url())
        .env("CHECK_DATABASE", database)
        .env("CHECK_LOGIN", login(run.server.cli())?)
        .env("CHECK_HOME", &run.dir)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("cargo: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    print!("{text}");
    // A name that no test has is a success to cargo.
    let all = format!(" {} passed;", names.len());
    Ok(output.status.success() && text.contains(&all))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without it a server elsewhere would let nobody in.
    #[test]
    fn publish_ps1_fills_the_server() {
        let script = std::fs::read_to_string(root().join("server/publish.ps1"));
        let script = script.expect("the script");
        let find = |line: &str| script.find(&format!("\n{line}")).expect(line);
        let check = find("    cargo xtask fill-world --check @checkArgs --server $Server");
        let publish = find("& spacetime @modArgs");
        let fill = find("    cargo xtask fill-world --server $Server --module $Module");
        assert!(check < publish && publish < fill && fill < find("exit 0"));
    }
}
