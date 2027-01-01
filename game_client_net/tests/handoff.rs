//! Players who go from one zone to the next (M17.4, ADR 0006). Run by `cargo xtask
//! zones-check`, one after the other: some of them close a zone or break its results. The
//! zones are those of `seams.rs`.

mod common;

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use common::{env, login, own_home, rows, Player, Raw};
use game_client_net::module_bindings::{
    dev_fail_results, dev_teleport, enter_world, set_player_limit, take_over,
};
use game_client_net::SpacetimeNetClient;
use game_shared::border::CLOSED_AT_M;
use game_shared::combat::NOVA;
use game_shared::net::protocol::ActorId;
use game_shared::net::schema::PLAYER_SPEED_MPS;
use game_shared::net::traits::{DisconnectReason, NetEvent};
use serde_json::Value;

/// One test after the other, whatever became of the one before.
fn alone() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    own_home();
    turn
}

fn database(zone: u32) -> String {
    let world = env("CHECK_DATABASE");
    match zone {
        0 => world,
        _ => format!("{world}-{zone}"),
    }
}

fn client(name: &str) -> SpacetimeNetClient {
    let mut client = SpacetimeNetClient::new();
    client.set_world(env("CHECK_DATABASE"));
    client.set_net_id(name.to_string());
    client
}

fn log_in(zone: u32, name: &str) -> Player {
    Player::connect(client(name), &database(zone)).entered()
}

fn owner(zone: u32) -> Raw {
    Raw::connect(&database(zone), Some(env("CHECK_LOGIN")))
}

/// The results of handoffs from that zone get lost, or not any more.
fn lose_results(zone: u32, lose: bool) {
    assert_eq!(call!(owner(zone), dev_fail_results_then, lose), Ok(()));
}

fn limit(zone: u32, players: u32) {
    assert_eq!(call!(owner(zone), set_player_limit_then, players), Ok(()));
}

fn actor(player: &Player) -> ActorId {
    player.client.actor().expect("in the world")
}

fn character(player: &Player) -> u64 {
    match actor(player) {
        ActorId::Player(character_id) => character_id,
        other => panic!("{other} is no player"),
    }
}

fn is_in(player: &Player, zone: u32) -> bool {
    player.client.zone_id() == Some(zone)
}

fn at(player: &Player) -> [f32; 2] {
    let [x, y, _] = player.pos.expect("a position");
    [x, y]
}

/// To a place on the ground, in any zone.
fn go(player: &mut Player, [x, y]: [f32; 2]) {
    let zone = u32::from(x < 0.0) + 2 * u32::from(y < 0.0);
    player.client.dev_go([x, y, 30.0]);
    player.wait(&format!("at {x} {y}"), |p| {
        let near = p.pos.is_some_and(|at| (at[0] - x).hypot(at[1] - y) < 0.5);
        near && p.grounded && is_in(p, zone)
    });
    plays(player);
}

/// An input that is sent now is used.
fn plays(player: &mut Player) {
    let ack = player.ack;
    player.walk([0.0, 0.0], 1);
    player.wait("an input is used", |p| p.ack.1 > ack.1 && p.all_used());
    assert_eq!(player.left, None);
}

/// Walks until that is so.
fn walk_until(player: &mut Player, dir: [f32; 2], what: &str, done: impl Fn(&Player) -> bool) {
    for _ in 0..200 {
        if done(player) {
            return;
        }
        player.walk(dir, 1);
    }
    panic!(
        "not {what}, at {:?} in {:?}",
        at(player),
        player.client.zone_id()
    );
}

fn border_is(player: &mut Player, zone: u32, open: bool) {
    player.wait(&format!("the border to {zone}: {open}"), |p| {
        p.client.crosses_to(zone) == open
    });
}

/// In how many zones somebody has a row of each kind, once that has settled.
fn is_once(character: u64) -> u32 {
    let started = Instant::now();
    loop {
        let has = |zone: &u32| {
            let query = |table| {
                let query = format!("SELECT * FROM {table} WHERE character_id = {character}");
                rows(&database(*zone), &query).len()
            };
            let counts = [query("player"), query("account"), query("entity_coarse")];
            assert!(counts.iter().all(|n| *n <= 1), "{counts:?}");
            counts == [1; 3]
        };
        let transit = |zone: &u32| rows(&database(*zone), "SELECT transfer FROM transit").len();
        let zones: Vec<u32> = (0..4).filter(has).collect();
        if let ([zone], 0) = (&zones[..], (0..4).map(|zone| transit(&zone)).sum()) {
            return *zone;
        }
        assert!(
            started.elapsed().as_secs() < 10,
            "{character} is in {zones:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Everything about a player that has to be the same on the other side, and the two things
/// that change on the way.
#[derive(Debug, PartialEq)]
struct Whole {
    same: Vec<Value>,
    cooldowns: Vec<Value>,
    mana: f64,
    handoffs: u64,
}

fn whole(zone: u32, character: u64) -> Whole {
    let of = |query: &str| {
        let mut rows = rows(&database(zone), query);
        assert_eq!(rows.len(), 1, "{query}");
        rows.remove(0)
    };
    let mut player = of(&format!(
        "SELECT entity_id, handoffs, generation, owner_identity, hp, hp_max, alive, epoch \
         FROM player WHERE character_id = {character}"
    ));
    let account = of(&format!(
        "SELECT identity, name, created_at_micros FROM account WHERE character_id = {character}"
    ));
    let (id, handoffs) = (player.remove(0), player.remove(0));
    let mut own = of(&format!(
        "SELECT mana, mana_max, gcd_until_micros, x, y, vx, vy, yaw FROM own_player \
         WHERE entity_id = {id}"
    ));
    let cooldowns = rows(
        &database(zone),
        &format!(
            "SELECT ability_id, started_at_micros, ready_at_micros FROM ability_cooldown \
             WHERE entity_id = {id}"
        ),
    );
    Whole {
        mana: own.remove(0).as_f64().expect("a number"),
        same: [player, account, own].concat(),
        cooldowns: cooldowns.concat(),
        handoffs: handoffs.as_u64().expect("a number"),
    }
}

#[test]
#[ignore = "cargo xtask zones-check"]
fn over_and_back() {
    let _alone = alone();
    let mut player = log_in(0, "over");
    let who = actor(&player);
    let id = character(&player);
    go(&mut player, [3.0, 150.0]);
    border_is(&mut player, 1, true);
    let own = player.world.as_ref().and_then(|w| w.own_state()).copied();
    let row = own.expect("in the world").row;
    let hp = player.client.own_combat().expect("in the world").hp;
    player.client.dev_damage(row.entity_id, 20.0);
    player.client.cast_ability(NOVA.0, None);
    player.wait("hurt, and a cooldown", |p| {
        let own = p.client.own_combat().expect("in the world");
        own.hp < hp && own.cooldowns.len() == 1
    });

    // At rest, so that everything can be compared: a place beyond the line, in one call.
    let before = whole(0, id);
    let [x, y] = at(&player);
    assert!(x > 0.0);
    player.client.dev_teleport([-20.0, y, 30.0]);
    player.wait("zone 1 has them", |p| is_in(p, 1));
    let after = whole(1, id);
    assert_eq!(before.cooldowns.len(), 3);
    assert_eq!(after.cooldowns, before.cooldowns);
    assert_eq!(after.handoffs, before.handoffs + 1);
    assert!(after.mana >= before.mana && after.mana < before.mana + 20.0);
    // All but the place, of which the call changed x.
    let place = before.same.len() - 5;
    assert_eq!(after.same[..place], before.same[..place]);
    assert_eq!(after.same[place + 1..], before.same[place + 1..]);
    assert_eq!(actor(&player), who);
    let combat = player.client.own_combat().expect("in the world");
    assert_eq!(combat.hp, hp - 20.0);
    player.wait("the cooldown is seen", |p| {
        p.client
            .own_combat()
            .is_some_and(|own| own.cooldowns.len() == 1)
    });
    assert_eq!(is_once(id), 1);

    // And back on foot, with no input lost and none used twice.
    go(&mut player, [-3.0, 150.0]);
    border_is(&mut player, 0, true);
    let (ack, from) = (player.ack, at(&player));
    walk_until(&mut player, [1.0, 0.0], "in zone 0", |p| is_in(p, 0));
    player.walk([1.0, 0.0], 10);
    player.walk([0.0, 0.0], 1);
    player.wait("all are used", |p| p.all_used());
    assert_eq!(player.ack.0, ack.0, "the same session");
    let steps = (player.ack.1 - ack.1 - 1) as f32;
    let walked = at(&player)[0] - from[0];
    assert!(
        (walked - steps * PLAYER_SPEED_MPS * 0.05).abs() < 0.5,
        "{walked} in {steps} steps"
    );
    assert!(at(&player)[0] > 4.0);
    assert_eq!(whole(0, id).handoffs, before.handoffs + 2);
    assert_eq!(is_once(id), 0);
}

/// Somebody who walks, as both zones have them while neither may move them: the old one as
/// they were before the step over the line, and the new one as they were after it.
#[test]
#[ignore = "cargo xtask zones-check"]
fn what_travels() {
    let _alone = alone();
    let mut player = log_in(0, "travels");
    let id = character(&player);
    go(&mut player, [3.0, 150.0]);
    border_is(&mut player, 1, true);
    // From rest: whoever walked just now goes on for some ticks without an input.
    player.client.dev_teleport([-3.0, 150.0, 30.0]);
    player.wait("near the line", |p| {
        (at(p)[0] + 3.0).abs() < 0.01 && p.grounded
    });
    plays(&mut player);
    lose_results(0, true);
    player.rush([-1.0, 0.0], 8);
    let there = format!("SELECT entity_id FROM player WHERE character_id = {id}");
    let started = Instant::now();
    while rows(&database(1), &there).is_empty() {
        assert!(started.elapsed().as_secs() < 10, "not in zone 1");
        std::thread::sleep(Duration::from_millis(20));
    }
    let (before, after) = (whole(0, id), whole(1, id));
    let moving = |zone: u32| {
        let player = rows(&database(zone), &there).remove(0).remove(0);
        let own = format!(
            "SELECT x, z, vx, vz, last_applied_seq FROM own_player WHERE entity_id = {player}"
        );
        let own = rows(&database(zone), &own).remove(0);
        [0, 1, 2, 3, 4].map(|n| own[n].as_f64().expect("a number") as f32)
    };
    let ([x, z, vx, vz, seq], [new_x, new_z, new_vx, new_vz, new_seq]) = (moving(0), moving(1));
    let place = before.same.len() - 5;
    assert_eq!(after.same[..place], before.same[..place]);
    assert_eq!(after.same[place + 1..], before.same[place + 1..]);
    assert_eq!(after.handoffs, before.handoffs + 1);
    assert_eq!((vx, vz), (new_vx, new_vz));
    assert!(vx < -3.0 && (new_z - z).abs() < 0.1, "{vx}, {z} {new_z}");
    // Each input that the new zone counts as used has moved them, and no other step.
    assert!(x > -4.01 && new_x < -4.0 && new_seq > seq, "{x} {new_x}");
    let steps = (x - new_x) / (PLAYER_SPEED_MPS * 0.05);
    assert!(
        (steps - (new_seq - seq)).abs() < 0.05,
        "{steps}, {seq} {new_seq}"
    );

    plays(&mut player);
    assert!(is_in(&player, 1));
    lose_results(0, false);
    assert_eq!(is_once(id), 1);
}

/// Where four zones meet.
#[test]
#[ignore = "cargo xtask zones-check"]
fn over_the_corner() {
    let _alone = alone();
    let mut player = log_in(0, "corner");
    go(&mut player, [5.0, 5.0]);
    for zone in 1..4 {
        border_is(&mut player, zone, true);
    }
    walk_until(&mut player, [-0.7, -0.7], "in zone 3", |p| is_in(p, 3));
    plays(&mut player);
    border_is(&mut player, 2, true);
    walk_until(&mut player, [0.7, 0.0], "in zone 2", |p| is_in(p, 2));
    plays(&mut player);
    border_is(&mut player, 1, true);
    border_is(&mut player, 0, true);
    walk_until(&mut player, [0.0, 1.0], "in zone 0", |p| is_in(p, 0));
    plays(&mut player);
    assert_eq!(is_once(character(&player)), 0);
}

/// A goes to B and wants back while A does not know yet that B has them.
#[test]
#[ignore = "cargo xtask zones-check"]
fn back_before_the_result() {
    let _alone = alone();
    let mut player = log_in(0, "back");
    go(&mut player, [3.0, 130.0]);
    border_is(&mut player, 1, true);
    lose_results(0, true);
    walk_until(&mut player, [-1.0, 0.0], "in zone 1", |p| is_in(p, 1));
    plays(&mut player);
    border_is(&mut player, 0, true);
    // Zone 0 refuses them, so they stay in zone 1 and play on there.
    walk_until(&mut player, [1.0, 0.0], "sent", |p| at(p)[0] > 3.5);
    player.walk([1.0, 0.0], 15);
    assert!(is_in(&player, 1), "zone 0 still has the old rows");
    plays(&mut player);
    lose_results(0, false);
    // Now it asks, and is ready for them. If they stand beyond the line, they are there before
    // they take another step.
    assert!(is_once(character(&player)) < 2);
    walk_until(&mut player, [1.0, 0.0], "in zone 0", |p| is_in(p, 0));
    plays(&mut player);
    assert_eq!(is_once(character(&player)), 0);
}

/// Whoever logs out just behind the edge of a cell is in it for those who see them from far,
/// also if the cell before was written less than a second ago.
#[test]
#[ignore = "cargo xtask zones-check"]
fn who_logs_out_is_where_they_stopped() {
    own_home();
    let mut player = log_in(0, "stops-playing");
    go(&mut player, [64.5, 150.0]);
    // The way here wrote the far row, and this is half a second later.
    walk_until(&mut player, [-1.0, 0.0], "over", |p| at(p)[0] < 63.8);
    let who = character(&player);
    drop(player);
    let cell = |table, key: &str| {
        let query = format!("SELECT cell_id FROM {table} WHERE {key}");
        rows(&database(0), &query).remove(0).remove(0)
    };
    let id = rows(
        &database(0),
        &format!("SELECT entity_id FROM player WHERE character_id = {who}"),
    );
    let offline = || {
        let query = format!("SELECT * FROM held_intent WHERE entity_id = {}", id[0][0]);
        rows(&database(0), &query).is_empty()
    };
    let started = Instant::now();
    while !offline() {
        assert!(started.elapsed().as_secs() < 10, "still online");
        std::thread::sleep(Duration::from_millis(50));
    }
    let key = format!("entity_id = {}", id[0][0]);
    assert_eq!(cell("entity_coarse", &key), cell("player_pos", &key));
}

/// Of a refusal: only the answer that nobody knows the transfer rolls back.
#[test]
#[ignore = "cargo xtask zones-check"]
fn the_result_of_a_refusal_is_lost() {
    let _alone = alone();
    let mut player = log_in(0, "refused");
    go(&mut player, [5.0, 110.0]);
    border_is(&mut player, 1, true);
    lose_results(0, true);
    // The border closes a second later.
    limit(1, 0);
    player.client.dev_teleport([-20.0, 110.0, 30.0]);
    player.rest(1.5);
    let transits = || rows(&database(0), "SELECT transfer FROM transit").len();
    assert_eq!(transits(), 1);
    let ack = player.ack;
    player.walk([1.0, 0.0], 15);
    assert_eq!(player.ack, ack, "nobody moves them");
    lose_results(0, false);
    // Those that they bring are far more than the 8 which wait otherwise, and others follow.
    player.walk([1.0, 0.0], 20);
    player.wait("the inputs are used", |p| p.all_used());
    let [x, y] = at(&player);
    // 0.2 m with each of them, from x = 5, and a little more where one came late.
    assert!(x > 11.9 && x < 13.0 && (y - 110.0).abs() < 0.5, "{x} {y}");
    assert!(is_in(&player, 0));
    limit(1, 250);
    assert_eq!(is_once(character(&player)), 0);
}

#[test]
#[ignore = "cargo xtask zones-check"]
fn a_full_zone() {
    let _alone = alone();
    let mut inside = log_in(0, "full-inside");
    go(&mut inside, [-60.0, 100.0]);
    let mut player = log_in(0, "full");
    go(&mut player, [2.0, 100.0]);
    border_is(&mut player, 1, true);
    limit(1, 1);
    border_is(&mut player, 1, false);
    player.walk([-1.0, 0.0], 40);
    player.wait("all are used", |p| p.all_used());
    assert!(is_in(&player, 0));
    assert!(
        (at(&player)[0] + CLOSED_AT_M).abs() < 0.01,
        "{:?}",
        at(&player)
    );
    let raw = Raw::connect(&database(0), Some(login(&env("CHECK_DATABASE"), "-full")));
    let refused = call!(raw, dev_teleport_then, -20.0, 100.0, 30.0);
    assert!(refused.expect_err("closed").contains("closed"));

    // Whoever was in it a moment ago has a place there.
    drop(inside);
    let mut inside = log_in(1, "full-inside");
    plays(&mut inside);

    limit(1, 250);
    walk_until(&mut player, [-1.0, 0.0], "in zone 1", |p| is_in(p, 1));
    plays(&mut player);
    drop(player);
    std::thread::sleep(Duration::from_millis(200));
    limit(1, 0);
    let mut player = log_in(1, "full");
    plays(&mut player);
    go(&mut inside, [-60.0, 120.0]);
    drop(inside);
    limit(1, 250);

    // And nobody else logs in.
    limit(0, 0);
    let refused = Player::connect(client("full-new"), &database(0)).refused();
    limit(0, 250);
    let why = format!("{refused:?}");
    assert!(why.contains("this part of the world is full"), "{why}");
}

/// The client is gone before the zone knows how it ended.
#[test]
#[ignore = "cargo xtask zones-check"]
fn leaving_on_the_way() {
    let _alone = alone();
    for admitted in [true, false] {
        let name = format!("leaves-{admitted}");
        let mut player = log_in(0, &name);
        let id = character(&player);
        go(&mut player, [5.0, 90.0]);
        border_is(&mut player, 1, true);
        lose_results(0, true);
        if !admitted {
            limit(1, 0);
        }
        player.client.dev_teleport([-20.0, 90.0, 30.0]);
        player.wait("nobody has them", |_| {
            !rows(&database(0), "SELECT transfer FROM transit").is_empty()
        });
        drop(player);
        // Longer than a player waits for their client.
        std::thread::sleep(Duration::from_millis(2500));
        lose_results(0, false);
        let zone = u32::from(admitted);
        assert_eq!(is_once(id), zone);
        let online = || rows(&database(zone), "SELECT entity_id FROM held_intent").len();
        assert_eq!(online(), 0, "they are offline");
        limit(1, 250);
        // By the zone that they remember.
        let mut player = log_in(0, &name);
        assert!(is_in(&player, zone) && character(&player) == id);
        let x = if admitted { -20.0 } else { 5.0 };
        assert!((at(&player)[0] - x).abs() < 0.5, "{:?}", at(&player));
        plays(&mut player);
    }
}

#[test]
#[ignore = "cargo xtask zones-check"]
fn several_logins() {
    let _alone = alone();
    let name = "several";
    let mut player = log_in(0, name);
    let id = character(&player);
    go(&mut player, [5.0, 70.0]);
    border_is(&mut player, 1, true);

    // A second one during the handoff waits, follows, and has the player.
    lose_results(0, true);
    player.client.dev_teleport([-20.0, 70.0, 30.0]);
    player.wait("in zone 1", |p| is_in(p, 1));
    let mut second = Player::connect(client(name), &database(0));
    second.rest(1.0);
    assert!(
        !second.in_world && second.left.is_none(),
        "{:?}",
        second.left
    );
    lose_results(0, false);
    let mut second = second.entered();
    assert!(is_in(&second, 1));
    player.wait("replaced", |p| p.left.is_some());
    assert_eq!(player.left, Some(DisconnectReason::SessionReplaced));
    plays(&mut second);

    // Two at once, through the old zone and the new one.
    drop(second);
    let mut both = [0, 1].map(|zone| Player::connect(client(name), &database(zone)));
    for player in &mut both {
        player.wait("it ended", |p| p.in_world || p.left.is_some());
    }
    let started = Instant::now();
    while started.elapsed().as_secs() < 1 {
        both.iter_mut().for_each(Player::pump);
        std::thread::sleep(Duration::from_millis(5));
    }
    let playing: Vec<_> = both.iter_mut().filter(|p| p.left.is_none()).collect();
    assert_eq!(playing.len(), 1);
    playing.into_iter().for_each(plays);
    assert_eq!(is_once(id), 1);
}

/// It works once, and only for the transfer and the session that it is for.
#[test]
#[ignore = "cargo xtask zones-check"]
fn taking_over_without_a_right() {
    let _alone = alone();
    let name = "takes";
    let mut player = log_in(0, name);
    go(&mut player, [5.0, 50.0]);
    border_is(&mut player, 1, true);
    let me = login(&env("CHECK_DATABASE"), "-takes");
    let (here, there) = (
        Raw::connect(&database(0), Some(me.clone())),
        Raw::connect(&database(1), Some(me)),
    );
    let refused = |result: Result<(), String>, what: &str| {
        let refused = result.expect_err(what);
        assert!(refused.contains("no player waits"), "{what}: {refused}");
    };
    let epoch = player.ack.0;
    refused(
        call!(there, take_over_then, 1, epoch, vec![], vec![]),
        "too early",
    );
    refused(
        call!(here, take_over_then, 1, epoch, vec![], vec![]),
        "in play",
    );

    // From here on the client is held, so that only these calls take over.
    player.client.dev_teleport([-20.0, 50.0, 30.0]);
    let mut events: Vec<NetEvent> = Vec::new();
    game_shared::net::traits::NetClient::poll(&mut player.client, &mut events);
    let started = Instant::now();
    let arrived = || rows(&database(1), "SELECT transfer FROM arrival");
    let transfer = loop {
        if let Some(row) = arrived().first() {
            break row[0].as_u64().expect("a number");
        }
        assert!(started.elapsed().as_secs() < 2, "not admitted");
    };
    refused(
        call!(there, take_over_then, transfer + 1, epoch, vec![], vec![]),
        "another",
    );
    refused(
        call!(there, take_over_then, transfer, epoch + 1, vec![], vec![]),
        "another epoch",
    );
    assert_eq!(
        call!(there, take_over_then, transfer, epoch, vec![], vec![]),
        Ok(())
    );
    refused(
        call!(there, take_over_then, transfer, epoch, vec![], vec![]),
        "twice",
    );
    // A login since then keeps the player.
    assert_eq!(call!(there, enter_world_then), Ok(()));
    refused(
        call!(there, take_over_then, transfer, epoch, vec![], vec![]),
        "late",
    );
    player.wait("replaced", |p| p.left.is_some());
    assert_eq!(player.left, Some(DisconnectReason::SessionReplaced));
}

/// A player whose client was too slow is offline, and comes back by a login of its own.
#[test]
#[ignore = "cargo xtask zones-check"]
fn a_client_that_comes_late() {
    let _alone = alone();
    let mut player = log_in(0, "late");
    go(&mut player, [5.0, 30.0]);
    border_is(&mut player, 1, true);
    player.client.dev_teleport([-20.0, 30.0, 30.0]);
    player.pump();
    std::thread::sleep(Duration::from_millis(3000));
    let epoch = player.ack.0;
    player.wait("back in play", |p| is_in(p, 1) && p.ack.0 == epoch + 1);
    plays(&mut player);
    assert_eq!(is_once(character(&player)), 1);
}

/// A cast ends with the handoff, and the dead stay.
#[test]
#[ignore = "cargo xtask zones-check"]
fn casting_and_dying_on_the_way() {
    let _alone = alone();
    let mut player = log_in(0, "casts");
    go(&mut player, [5.0, 20.0]);
    border_is(&mut player, 1, true);
    let own = |p: &Player| p.client.own_combat().expect("in the world");
    player
        .client
        .cast_ability(game_shared::combat::HEAL.0, None);
    player.wait("a cast", |p| own(p).active_cast.is_some());
    let mana = own(&player).mana;
    player.client.dev_teleport([-20.0, 20.0, 30.0]);
    player.wait("in zone 1", |p| is_in(p, 1));
    assert_eq!(own(&player).active_cast, None);
    player.rest(2.0);
    assert!(own(&player).mana >= mana, "it costs nothing");

    go(&mut player, [-5.0, 20.0]);
    border_is(&mut player, 0, true);
    let id = player
        .world
        .as_ref()
        .and_then(|w| w.own_state())
        .expect("one");
    let id = id.row.entity_id;
    player.client.dev_damage(id, 10_000.0);
    player.wait("dead", |p| !own(p).alive);
    player.client.dev_teleport([20.0, 20.0, 30.0]);
    player.rest(0.5);
    assert!(is_in(&player, 1) && !own(&player).alive);
    player.wait("alive", |p| own(p).alive);
    plays(&mut player);
}
