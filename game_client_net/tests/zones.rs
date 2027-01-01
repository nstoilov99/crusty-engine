//! Four zones of the greybox, each a database of its own (identity contract § 9). Run
//! by `cargo xtask zones-check`, which hosts them on a server of its own, kills it
//! and hosts them again between the two tests.

mod common;

use std::collections::BTreeSet;
use std::path::Path;

use common::{env, login, login_file, own_home, publisher, Player};
use game_client_net::module_bindings::{
    dev_new_character, enter_world, report_to_neighbour, Account, AccountTableAccess,
    BorderTableAccess, Config, ConfigTableAccess, DbConnection, Zone, ZoneTableAccess,
};
use game_client_net::SpacetimeNetClient;
use game_shared::collision::cooked::CookedWorld;
use game_shared::net::protocol::{ActorId, EntityKind};
use game_shared::net::schema::{test_character_id, WORLD_COLLISION};
use game_shared::net::traits::DisconnectReason;
use game_shared::world_grid::{cell_coord, cell_key};
use game_shared::zones::area;
use glam::{IVec2, Vec3};
use spacetimedb_sdk::{DbContext, Table};
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn world() -> String {
    env("CHECK_DATABASE")
}

fn cooked() -> CookedWorld {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../content");
    CookedWorld::read(&content.join(WORLD_COLLISION)).expect("cooked")
}

/// The player of this computer, who checks the world's collision, as the game does.
fn client() -> SpacetimeNetClient {
    let mut client = SpacetimeNetClient::new();
    client.set_world(world());
    client.set_expected_collision_hash(cooked().hash);
    client
}

/// Comes into a zone, with a character made for it where nobody starts.
fn enter(zone: &Zone, name: &str) -> Player {
    let mut client = client();
    client.set_test_player(name);
    Player::connect(client, &zone.database_name).entered()
}

/// A connection that only looks, or calls what the client would not.
struct Raw(DbConnection);

impl Raw {
    fn connect(database: &str, login: Option<String>) -> Self {
        let (ready, answer) = mpsc::channel();
        let conn = DbConnection::builder()
            .with_uri(env("CHECK_SERVER"))
            .with_database_name(database)
            .with_token(login)
            .on_connect(move |conn, _, _| {
                conn.subscription_builder()
                    .on_applied(move |_| ready.send(()).expect("somebody waits"))
                    .subscribe([
                        "SELECT * FROM zone",
                        "SELECT * FROM config",
                        "SELECT * FROM border",
                        "SELECT * FROM account",
                    ]);
            })
            .build()
            .expect("connected");
        let raw = Self(conn);
        raw.wait(&answer);
        raw
    }

    fn wait<T>(&self, answer: &mpsc::Receiver<T>) -> T {
        let started = Instant::now();
        loop {
            self.0.frame_tick().expect("still connected");
            if let Ok(answer) = answer.try_recv() {
                return answer;
            }
            assert!(started.elapsed() < Duration::from_secs(15), "no answer");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn zones(&self) -> Vec<Zone> {
        let mut zones: Vec<Zone> = self.0.db.zone().iter().collect();
        zones.sort_by_key(|zone| zone.zone_id);
        zones
    }

    fn config(&self) -> Config {
        self.0.db.config().iter().next().expect("a config")
    }

    fn accounts(&self) -> Vec<Account> {
        self.0.db.account().iter().collect()
    }

    fn account(&self) -> Option<Account> {
        let me = self.0.identity();
        self.accounts().into_iter().find(|a| a.identity == me)
    }
}

macro_rules! call {
    ($raw:expr, $reducer:ident $(, $arg:expr)*) => {{
        let (sender, answer) = mpsc::channel();
        let sent = $raw.0.reducers.$reducer($($arg,)* move |_, result| {
            drop(sender.send(result.expect("an answer")));
        });
        sent.expect("sent");
        $raw.wait(&answer)
    }};
}

/// As every zone lists them.
fn zones() -> Vec<Zone> {
    let zones = Raw::connect(&world(), None).zones();
    assert_eq!(zones.len(), 4);
    zones
}

fn places(zone: &Zone) -> Vec<IVec2> {
    zone.cells.iter().map(|cell| cell_coord(*cell)).collect()
}

/// On the ground.
fn spawn(zone: &Zone) -> Vec3 {
    Vec3::new(zone.spawn_x, zone.spawn_y, zone.spawn_z)
}

fn horizontal(a: [f32; 3], b: Vec3) -> f32 {
    Vec3::from(a).truncate().distance(b.truncate())
}

/// In every zone at once.
fn in_each<T: Send>(zones: &[Zone], run: impl Fn(&Zone) -> T + Sync) -> Vec<T> {
    std::thread::scope(|scope| {
        let runs: Vec<_> = zones.iter().map(|zone| scope.spawn(|| run(zone))).collect();
        runs.into_iter()
            .map(|run| run.join().expect("this zone"))
            .collect()
    })
}

fn every_zone_knows_the_world_and_has_its_part(zones: &[Zone]) {
    let cooked = cooked();
    for zone in zones {
        let raw = Raw::connect(&zone.database_name, None);
        assert_eq!(raw.zones(), zones);
        let config = raw.config();
        assert_eq!(config.zone_id, Some(zone.zone_id));
        assert_eq!(config.database, zone.database);
        assert_eq!(config.collision_manifest_hash, cooked.hash);

        // Private tables, which xtask asked for with the owner's login.
        let path = Path::new(&env("CHECK_HOME")).join(format!("{}.cells", zone.database_name));
        let text = std::fs::read_to_string(path).expect("from xtask");
        let numbers: Vec<u64> = text
            .split(|c: char| !c.is_ascii_digit())
            .filter_map(|n| n.parse().ok())
            .collect();
        let in_use: BTreeSet<_> = numbers.chunks(2).map(|n| (n[0], n[1])).collect();
        let area = area(&places(zone));
        let part = cooked.cells.iter().map(|cell| &cell.chunk);
        let part = part.filter(|cell| area.contains(&cell.coord.into()));
        let part: BTreeSet<_> = part
            .map(|cell| (cell_key(cell.coord.into()), cell.content_hash))
            .collect();
        assert_eq!(in_use, part, "zone {}", zone.zone_id);
        assert!(part.len() > zone.cells.len() && part.len() < cooked.cells.len());
    }
}

/// Who is who, by the rules of a world of one zone.
fn a_player_lives_in(zone: &Zone) -> u64 {
    let spawn = spawn(zone);
    let mut player = enter(zone, "lives");
    player.on_ground(spawn.z);
    let at = player.pos.expect("a position");
    assert!(horizontal(at, spawn) < 0.1, "{at:?} is not {spawn}");

    let seen = player.world.clone().expect("a snapshot");
    let npcs: Vec<_> = seen
        .entities
        .iter()
        // The zone next to it has some, too, and may be there already.
        .filter(|e| e.actor.kind() == EntityKind::Npc && e.row.zone_id == zone.zone_id)
        .collect();
    assert_eq!(npcs.len(), 4);
    for npc in npcs {
        assert!(horizontal(npc.pos, spawn) < 9.0, "{npc:?}");
    }

    // Walks, leaves and comes back: the same row at the same place.
    let own = *seen.own_state().expect("in the world");
    assert_eq!(own.row.zone_id, zone.zone_id);
    let epoch = player.ack.0;
    for _ in 0..20 {
        player.step(1.0);
    }
    player.rest(0.3);
    let walked = player.pos.expect("a position");
    assert!(walked[0] - at[0] > 2.0, "{walked:?}");
    drop(player);
    let mut back = enter(zone, "lives");
    let place = back.pos.expect("a position");
    assert!(horizontal(place, walked.into()) < 0.5, "{place:?}");
    let seen = back.world.clone().expect("a snapshot");
    let now = seen.own_state().expect("in the world");
    assert_eq!((now.row, now.actor), (own.row, own.actor));
    back.wait("an epoch", |p| p.ack.0 > epoch);

    // The later of two connections has the player.
    let second = enter(zone, "lives");
    back.wait("replaced", |p| p.left.is_some());
    assert_eq!(back.left, Some(DisconnectReason::SessionReplaced));
    drop(second);

    // Who dies comes back in the zone and not at the world's spawn point.
    let mut dying = enter(zone, "lives");
    dying.client.dev_damage(own.row.entity_id, 10_000.0);
    dying.wait("back at the spawn point", |p| {
        p.pos.is_some_and(|pos| horizontal(pos, spawn) < 0.1)
    });

    let login = login(&world(), "-lives");
    let account = Raw::connect(&zone.database_name, Some(login)).account();
    let character_id = account.expect("an account").character_id;
    assert_eq!(own.actor, ActorId::Player(character_id));
    character_id
}

/// And makes no character with it.
fn a_login_of_another_world_is_not_used(zone: &Zone) {
    let mut other = client();
    other.set_world("another".into());
    other.set_test_player("astray");
    let refused = Player::connect(other, &zone.database_name).refused();
    let expected = DisconnectReason::WorldMismatch {
        server: world(),
        client: "another".into(),
    };
    assert_eq!(refused, expected);
    let login = login("another", "-astray");
    let account = Raw::connect(&zone.database_name, Some(login)).account();
    assert!(account.is_none());
}

fn looking_changes_nothing(zone: &Zone) {
    let raw = Raw::connect(&zone.database_name, None);
    let me = raw.0.identity();
    let refused = call!(raw, report_to_neighbour_then, 3);
    let refused = refused.expect_err("a client is no neighbour");
    assert!(refused.contains("only a neighbour"), "{refused}");
    assert_eq!(raw.0.db.border().count(), 0);
    if zone.zone_id == 0 {
        let refused = call!(raw, dev_new_character_then).expect_err("the start zone");
        assert!(refused.contains("enter_world"), "{refused}");
    } else {
        let refused = call!(raw, enter_world_then).expect_err("nobody starts here");
        let start = format!("start in {}", world());
        assert!(refused.contains(&start), "{refused}");
    }
    drop(raw);
    let again = Raw::connect(&zone.database_name, None);
    assert!(again.accounts().iter().all(|a| a.identity != me));
    assert!(again.account().is_none());
}

/// The game stored a login by the name of the database, before there were zones.
fn a_login_from_before_is_used(zones: &[Zone]) {
    for name in ["", "before"] {
        let mut old = SpacetimeNetClient::new();
        if !name.is_empty() {
            old.set_net_id(name.to_string());
        }
        let old = Player::connect(old, &world()).entered();
        let who = old.client.identity_hex();
        assert!(who.is_some());
        drop(old);
        let written = || {
            let suffix = if name.is_empty() { "" } else { "-before" };
            let file = login_file(&world(), suffix);
            let home = Path::new(&env("CHECK_HOME")).join(".spacetimedb_client_credentials");
            let file = home.join(file).metadata().expect("a stored login");
            file.modified().expect("a time")
        };
        let before = written();
        if name.is_empty() {
            let start = Player::connect(client(), &zones[0].database_name).entered();
            assert_eq!(start.client.identity_hex(), who);
            // The player's own login gets a character from the start zone alone.
            let mut other = Player::connect(client(), &zones[2].database_name);
            other.wait("refused", |p| p.left.is_some());
            let Some(DisconnectReason::EntryRefused(why)) = &other.left else {
                panic!("{:?}", other.left);
            };
            assert!(why.contains("no character in zone 2"), "{why}");
        } else {
            for zone in [&zones[0], &zones[2]] {
                assert_eq!(enter(zone, name).client.identity_hex(), who);
            }
        }
        // Somebody who reads it while it is written would be somebody new.
        assert_eq!(written(), before);
    }
}

#[test]
#[ignore = "cargo xtask zones-check"]
fn four_zones() {
    own_home();
    let zones = zones();
    every_zone_knows_the_world_and_has_its_part(&zones);

    // One login first: at the same time each zone would hand out one of its own.
    drop(enter(&zones[0], "lives"));
    let numbers = in_each(&zones, a_player_lives_in);
    assert_eq!(numbers.iter().collect::<BTreeSet<_>>().len(), 4);
    assert!(numbers[0] < test_character_id(0, 0), "a real character");
    for (zone, number) in zones.iter().zip(&numbers).skip(1) {
        let own = test_character_id(zone.zone_id, 0)..test_character_id(zone.zone_id + 1, 0);
        assert!(own.contains(number), "{number:x}");
    }

    in_each(&zones, looking_changes_nothing);
    a_login_of_another_world_is_not_used(&zones[0]);
    a_login_of_another_world_is_not_used(&zones[2]);
    a_login_from_before_is_used(&zones);
}

#[test]
#[ignore = "cargo xtask zones-check"]
fn after_a_kill() {
    own_home();
    let zones = zones();
    every_zone_knows_the_world_and_has_its_part(&zones);
    in_each(&zones, |zone| {
        // Without asking for a character: they have one.
        let mut client = client();
        client.set_net_id("lives".into());
        let mut player = Player::connect(client, &zone.database_name).entered();
        player.on_ground(zone.spawn_z);
    });
    // The owner may do it again and changes nothing.
    let owner = publisher(&world(), &env("CHECK_LOGIN"));
    assert_eq!(owner.fill(&zones, &cooked()), Ok(false));
}
