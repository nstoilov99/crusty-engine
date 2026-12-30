//! `cargo xtask zones-check`: a world of four zones is hosted as `cargo xtask host
//! --zones` does it, people play in each zone, the server is killed, and the world is
//! hosted again. The checks of what players see are the live tests in
//! `game_client_net/tests/zones.rs`.

use std::fs;
use std::time::Duration;

use crate::at;
use crate::collision::live_test;
use crate::host::publish;
use crate::project::root;
use crate::spacetime::{Throwaway, check_cli};

/// How long the zones are left alone after a kill, and the fewest ticks of 100 ms
/// that each has to do by itself in it.
const ALONE: Duration = Duration::from_secs(3);
const TICKS: u64 = 20;

pub fn run(args: &[String]) -> Result<bool, String> {
    if let Some(unknown) = args.first() {
        return Err(format!("zones-check takes no argument, got '{unknown}'"));
    }
    const WORLD: &str = "zones-check";
    check_cli(root())?;
    let run = Throwaway::new(WORLD)?;
    let server = &run.server;
    // On disk, for the kill.
    server.start(false)?;
    let zones = publish(server, WORLD, true, false)?;

    // The table is private, so the owner looks for the test.
    let write_cells = || -> Result<(), String> {
        for zone in &zones {
            let rows = server.rows(zone, "SELECT cells FROM collision_set")?;
            let path = run.dir.join(format!("{zone}.cells"));
            let text = serde_json::to_string(&rows).map_err(|e| e.to_string())?;
            fs::write(&path, text).map_err(at(&path))?;
        }
        Ok(())
    };
    let test = |name: &str| -> Result<bool, String> {
        write_cells()?;
        live_test(&run, WORLD, "zones", name)
    };
    if !test("four_zones")? {
        return Ok(false);
    }

    // Another division keeps out, before anything is published.
    let refused = publish(server, WORLD, false, false);
    if !refused.as_ref().is_err_and(|e| e.contains("4 zones")) {
        return Err(format!("published as one zone: {refused:?}"));
    }

    server.end_by_pid_file(false)?;
    server.start(false)?;
    publish(server, WORLD, true, false)?;
    let ticks = || -> Result<Vec<u64>, String> {
        let tick = |zone: &String| {
            let rows = server.rows(zone, "SELECT tick FROM clock")?;
            let tick = rows.first().and_then(|row| row[0].as_u64());
            tick.ok_or(format!("'{zone}' has no clock"))
        };
        zones.iter().map(tick).collect()
    };
    let before = ticks()?;
    std::thread::sleep(ALONE);
    // A zone that slept would wake up from this question and answer the old number.
    let after = ticks()?;
    println!(
        "ticks after the kill: {before:?}, {} s later {after:?}",
        ALONE.as_secs()
    );
    if before
        .iter()
        .zip(&after)
        .any(|(before, after)| after - before < TICKS)
    {
        return Err("a zone does not tick by itself after a kill".into());
    }
    test("after_a_kill")
}
