//! `cargo xtask zones-check`: a world of four zones is hosted as `cargo xtask host
//! --zones` does it, people play in each zone, the server is killed, and the world is
//! hosted again. Then they look over the borders, cross them and fight over them. The
//! checks of what players see are the live tests in `zones.rs`, `seams.rs`, `handoff.rs`,
//! `crossing.rs` and `fights.rs` of `game_client_net/tests`.

use std::fs;
use std::time::Duration;

use crate::at;
use crate::project::root;
use crate::spacetime::{Server, Throwaway, check_cli};
use crate::world::{Division, Filler, find, publish, publish_data};

/// How long the zones are left alone after a kill, and the fewest ticks of 100 ms
/// that each has to do by itself until somebody asks.
const ALONE: Duration = Duration::from_secs(3);
const TICKS: u64 = 20;

/// `cargo xtask publish-data` for a world of which one database is not there yet, and then
/// again.
fn abilities_reach_every_zone(server: &Server, zones: &[&str]) -> Result<(), String> {
    let world = Filler::for_data(Division::Many, zones[0], &root().join("content"))?;
    let module = root().join("server/game_module");
    let ask = |database: &str, query: &str| server.rows(database, query);
    let publish_data = || publish_data(&ask, server.cli(), &server.url(), &world);
    let hashes = |zones: &[&str]| -> Result<Vec<Option<u64>>, String> {
        let hash = |zone: &&str| {
            let rows = server.rows(zone, "SELECT abilities_hash FROM config")?;
            Ok(rows.first().and_then(|row| row[0].as_u64()))
        };
        zones.iter().map(hash).collect()
    };
    let (last, others) = zones.split_last().ok_or("a world without zones")?;
    for zone in others {
        server.publish(&module, zone)?;
    }
    match publish_data() {
        Err(e) if e.contains(&format!("'{last}'")) => {}
        other => return Err(format!("without '{last}': {other:?}")),
    }
    let first = hashes(others)?;
    server.publish(&module, last)?;
    publish_data()?;
    let all = hashes(zones)?;
    let hash = all[0].filter(|hash| *hash != 0);
    if hash.is_none() || all.iter().any(|it| *it != hash) || first[..] != all[..others.len()] {
        return Err(format!("the abilities were {first:?} and are {all:?}"));
    }
    Ok(())
}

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
    let four = Filler::build(false, Division::Many, WORLD)?;
    let one = Filler::build(false, Division::One, WORLD)?;
    let zones: Vec<&str> = four.databases().iter().map(|d| d.name.as_str()).collect();
    abilities_reach_every_zone(server, &zones)?;
    publish(server, &four, false)?;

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
        run.live_test(WORLD, "zones", name)
    };
    if !test("four_zones")? {
        return Ok(false);
    }

    // Another division keeps out, and so does a world that would take one of these
    // databases, even with a wipe. Both before anything changes.
    let refused = |result: Result<(), String>, why: &str| match result {
        Err(e) if e.contains(why) => Ok(()),
        other => Err(format!("not refused with '{why}': {other:?}")),
    };
    refused(publish(server, &one, false), "would be gone or lose a cell")?;
    let taker = Filler::build(false, Division::One, zones[2])?;
    refused(publish(server, &taker, true), "belongs to the world")?;

    let read = |what: &str| -> Result<Vec<Vec<serde_json::Value>>, String> {
        zones.iter().map(|zone| server.rows(zone, what)).collect()
    };
    let players = || -> Result<Vec<Vec<serde_json::Value>>, String> {
        let mut all = read("SELECT entity_id, generation, character_id FROM player")?;
        all.extend(read("SELECT entity_id, x, y, z FROM own_player")?);
        all.extend(read("SELECT character_id, identity, name FROM account")?);
        let key = |row: &serde_json::Value| row[0].as_u64();
        all.iter_mut().for_each(|rows| rows.sort_by_key(key));
        Ok(all)
    };
    let ticks = || -> Result<Vec<u64>, String> {
        let tick = |rows: &Vec<serde_json::Value>| rows.first()?[0].as_u64();
        let ticks: Option<_> = read("SELECT tick FROM clock")?.iter().map(tick).collect();
        ticks.ok_or("a zone has no clock".into())
    };
    let before = (players()?, ticks()?);
    if before.0.iter().any(Vec::is_empty) {
        return Err(format!("nobody played in some zone: {:?}", before.0));
    }
    server.end_by_pid_file(false)?;
    if !server.start(false)? {
        return Err("the server was still there after the kill".into());
    }
    publish(server, &four, false)?;
    std::thread::sleep(ALONE);
    // The first question after it. A zone that slept wakes up from it, and answers with
    // a number from before.
    let after = ticks()?;
    println!("ticks before the kill {:?}, after {after:?}", before.1);
    let few = |(before, after): (&u64, &u64)| *after < before + TICKS;
    if before.1.iter().zip(&after).any(few) {
        return Err("a zone does not tick by itself after a kill".into());
    }
    let survived = players()?;
    if survived != before.0 {
        return Err(format!("players {:?} are now {survived:?}", before.0));
    }
    if !test("after_a_kill")? {
        return Ok(false);
    }
    // On a busy machine the disk holds a server up for a second and more, and then its borders
    // close, as they should. So this one keeps nothing.
    let quick = Throwaway::new("zones-check-quick")?;
    quick.server.start(true)?;
    publish(&quick.server, &four, false)?;
    let seams = [
        "two_over_a_border",
        "four_at_the_corner",
        "the_same_number_in_two_zones",
        "somebody_outside_their_zone",
        "a_walk_along_a_border_opens_nothing",
        "a_neighbour_goes_away_and_comes_back",
        "leaving_while_a_neighbour_opens",
        "a_neighbour_that_cannot_be_reached",
    ];
    if !quick.live_tests(WORLD, "seams", &seams)? {
        return Ok(false);
    }
    let handoff = [
        "over_and_back",
        "what_travels",
        "over_the_corner",
        "back_before_the_result",
        "the_result_of_a_refusal_is_lost",
        "a_full_zone",
        "leaving_on_the_way",
        "several_logins",
        "taking_over_without_a_right",
        "a_client_that_comes_late",
        "casting_and_dying_on_the_way",
        "who_logs_out_is_where_they_stopped",
    ];
    if !quick.live_tests(WORLD, "handoff", &handoff)? {
        return Ok(false);
    }
    let crossing = [
        "at_a_walk",
        "at_a_sprint",
        "in_a_jump",
        "while_stopping",
        "stopping_or_jumping_on_arrival",
        "around_the_corner",
        "through_a_zone_without_a_stop",
        "others_see_one_player_who_walks_on",
        "a_full_zone_is_a_wall",
        "a_border_that_closes_on_the_way",
    ];
    if !quick.live_tests(WORLD, "crossing", &crossing)? {
        return Ok(false);
    }
    let fights = [
        "as_if_there_were_no_border",
        "a_wall_between_them",
        "an_npc_over_the_border",
        "a_nova_while_somebody_crosses",
        "a_strike_while_somebody_crosses",
        "a_bolt_while_somebody_crosses",
        "at_the_corner_and_back",
        "who_stands_in_the_way",
        "who_stands_behind",
        "who_stood_far_before",
        "the_attacker_crosses",
        "before_the_client_has_taken_over",
        "a_kill_over_the_border",
        "two_zones_with_other_numbers",
        "the_old_zone_does_not_know_yet",
        "a_handoff_that_is_refused",
        "attacks_that_come_late",
        "only_a_neighbour_tells_of_attacks",
    ];
    if !quick.live_tests(WORLD, "fights", &fights)? {
        return Ok(false);
    }

    // A wipe is one of the whole world, also of zones that it will not have any more.
    publish(server, &one, true)?;
    let ask = |database: &str, query: &str| server.rows(database, query);
    for zone in &zones[1..] {
        if find(&ask, zone)?.is_some() {
            return Err(format!("'{zone}' is still there after a wipe"));
        }
    }
    // What was one zone does not become four.
    refused(
        publish(server, &four, false),
        "would be gone or lose a cell",
    )?;
    let players = server.rows(WORLD, "SELECT entity_id FROM player")?;
    match players.is_empty() {
        true => Ok(true),
        false => Err(format!("players after a wipe: {players:?}")),
    }
}
