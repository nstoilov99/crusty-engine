//! A server gets its collision, and gets another one, while people play. Run by
//! `cargo xtask collision-check`, which starts a server of its own with an
//! empty database and restarts it between the two tests.

mod common;

use std::path::Path;
use std::time::Instant;

use common::{env, login, own_home, publisher, Player};
use game_client_net::fill_world::{world_cells, Publisher};
use game_client_net::module_bindings::{WorldCell, Zone};
use game_client_net::SpacetimeNetClient;
use game_shared::collision::cooked::{CookedCell, CookedWorld};
use game_shared::collision::format::{
    collision_hash, write_chunk, ChunkData, ManifestChunk, TriMeshSection,
};
use game_shared::collision::{CELL_MISSING, FLAG_WALKABLE};
use game_shared::hash::fnv1a_64;
use game_shared::net::protocol::{EntityKind, EntityState};
use game_shared::net::schema::WORLD_COLLISION;
use game_shared::net::traits::{ConnectionState, DisconnectReason, NetClient};
use game_shared::world_grid::cell_key;
use glam::IVec2;

/// Four cells of flat ground around the origin.
fn flat(height: f32) -> CookedWorld {
    let cell = |x, y| {
        let corners = [[0.0, 0.0], [64.0, 0.0], [64.0, 64.0], [0.0, 64.0]];
        let chunk = ChunkData {
            coord: IVec2::new(x, y),
            local_aabb: ([0.0, 0.0, height], [64.0, 64.0, height]),
            trimesh: Some(TriMeshSection {
                vertices: corners.map(|[x, y]| [x, y, height]).to_vec(),
                indices: vec![[0, 1, 2], [0, 2, 3]],
                triangle_ids: vec![0, 1],
                triangle_flags: vec![FLAG_WALKABLE; 2],
            }),
            heights: None,
        };
        let bytes = write_chunk(&chunk, 1).unwrap();
        let chunk = ManifestChunk {
            coord: [x, y],
            content_hash: fnv1a_64(&bytes),
        };
        CookedCell { chunk, bytes }
    };
    let cells = vec![cell(-1, -1), cell(-1, 0), cell(0, -1), cell(0, 0)];
    let chunks: Vec<_> = cells.iter().map(|cell| cell.chunk.clone()).collect();
    CookedWorld {
        hash: collision_hash(&chunks),
        cells,
    }
}

/// The only zone of that world, with the origin as its spawn point.
fn zone(owner: &Publisher) -> Vec<Zone> {
    let cells = flat(HIGH).cells;
    vec![Zone {
        zone_id: 0,
        database: owner.database(),
        database_name: env("CHECK_DATABASE"),
        cells: cells
            .iter()
            .map(|c| cell_key(c.chunk.coord.into()))
            .collect(),
        spawn_x: 0.0,
        spawn_y: 0.0,
        spawn_z: HIGH,
    }]
}

const HIGH: f32 = 0.0;
/// The server pushes who comes in up out of the ground, but not further than
/// 0.8 m.
const LOW: f32 = -0.5;

/// `expects`: the hash of the collision this client has, if it says so.
fn connect(name: &str, expects: Option<u64>) -> Player {
    let mut client = SpacetimeNetClient::new();
    client.set_net_id(name.to_string());
    if let Some(hash) = expects {
        client.set_expected_collision_hash(hash);
    }
    Player::connect(client, &env("CHECK_DATABASE"))
}

fn owner() -> Publisher {
    publisher(&env("CHECK_DATABASE"), &env("CHECK_LOGIN"))
}

#[test]
#[ignore = "cargo xtask collision-check"]
fn from_no_collision_to_another_one() {
    own_home();
    let (high, low) = (flat(HIGH), flat(LOW));
    let owner = owner();
    let zone = zone(&owner);
    let refuses = |zones: &[Zone], cells: Vec<WorldCell>, why: &str| {
        let error = owner.use_world(zones.to_vec(), cells).expect_err(why);
        assert!(error.contains(why), "{error}");
    };
    let fails = |cells, why: &str| refuses(&zone, cells, why);
    let nobody_comes_in = |without: &str| {
        let reason = connect("early", Some(high.hash)).refused();
        let DisconnectReason::EntryRefused(why) = &reason else {
            panic!("{reason:?}");
        };
        assert!(why.contains(without), "{why}");
    };

    // A fill that stops halfway, and is done again.
    nobody_comes_in("no collision yet");
    fails(Vec::new(), "has no collision");
    owner.put(high.cells[0].bytes.clone()).expect("stored");
    owner.put(high.cells[1].bytes.clone()).expect("stored");
    fails(world_cells(&high), CELL_MISSING);
    nobody_comes_in("no collision yet");
    assert_eq!(owner.fill(&zone, &high), Ok(true));
    let again = owner.fill(&zone, &high);
    assert_eq!(again, Ok(false), "the same again sends nothing");
    nobody_comes_in("no abilities yet");
    let abilities = include_str!("../../content/data/abilities.table");
    owner.put_abilities(abilities.into()).expect("published");

    // The server makes the hash itself, and it is the one that clients make.
    let mismatch = DisconnectReason::CollisionMismatch {
        server: high.hash,
        client: 1,
    };
    assert_eq!(connect("checking", Some(1)).refused(), mismatch);

    // One client without a hash, which stays when the collision changes, and
    // one that checks, as the game does.
    let mut walking = connect("walking", None).entered();
    let mut checking = connect("checking", Some(high.hash)).entered();
    for player in [&mut checking, &mut walking] {
        player.client.dev_teleport([20.0, 24.0, 2.0]);
        player.on_ground(HIGH);
    }

    // What cannot be used changes nothing.
    let mut cells = world_cells(&high);
    let broken = b"no cell".to_vec();
    owner.put(broken.clone()).expect("stored");
    cells[0].content_hash = fnv1a_64(&broken);
    fails(cells, "BadMagic");
    let mut cells = world_cells(&high);
    cells.push(cells[0].clone());
    fails(cells, "there twice");
    let mut cells = world_cells(&high);
    let other = cells[1].content_hash;
    cells[1].content_hash = std::mem::replace(&mut cells[0].content_hash, other);
    fails(cells, "is made for");

    // Nor does another division of the world: whoever stands in a cell stays in
    // the zone's.
    let changed = |change: fn(&mut Zone), why: &str| {
        let mut zones = zone.clone();
        change(&mut zones[0]);
        refuses(&zones, world_cells(&high), why);
    };
    changed(|zone| _ = zone.cells.remove(0), "lost a cell");
    changed(|zone| zone.zone_id = 1, "there is no zone 0");
    changed(|zone| zone.spawn_x = 64.0, "is not in it");
    changed(|zone| zone.spawn_z = -100.0, "is not on ground");
    changed(
        |zone| zone.database = Default::default(),
        "none of the zones",
    );
    let mut two = [zone.clone(), zone.clone()].concat();
    let given = two[0].cells.remove(0);
    (two[0].spawn_x, two[0].spawn_y) = (32.0, 32.0);
    two[1] = Zone {
        zone_id: 1,
        database: Default::default(),
        database_name: "another".into(),
        cells: vec![given],
        spawn_x: -32.0,
        spawn_y: -32.0,
        spawn_z: HIGH,
    };
    refuses(&two, world_cells(&high), "lost a cell");

    // The NPCs go along with the spawn point, in a cell that stays.
    let npcs_are_around = |player: &mut Player, x: f32| {
        player.wait(&format!("NPCs around {x}"), |p| {
            let world = p.world.as_ref();
            let npcs = world.map(|w| {
                w.entities
                    .iter()
                    .filter(|e| e.actor.kind() == EntityKind::Npc)
            });
            let npcs: Vec<_> = npcs.into_iter().flatten().collect();
            let near = |npc: &&&EntityState| (npc.pos[0] - x).hypot(npc.pos[1]) < 9.0;
            npcs.len() == 4 && npcs.iter().filter(near).count() == 4
        });
    };
    npcs_are_around(&mut walking, 0.0);
    let mut moved = zone.clone();
    moved[0].spawn_x = 32.0;
    for (zones, x) in [(&moved, 32.0), (&zone, 0.0)] {
        assert_eq!(owner.fill(zones, &high), Ok(false));
        npcs_are_around(&mut walking, x);
    }

    // Only the owner may.
    let database = env("CHECK_DATABASE");
    let other = publisher(&database, &login(&database, "-checking"));
    let taken = other.put(low.cells[1].bytes.clone());
    taken.expect_err("not the owner");
    let taken = other.use_world(zone.clone(), world_cells(&high));
    taken.expect_err("not the owner");

    // The next collision arrives while somebody walks, and with it that of the
    // game's world, which is large and never used here.
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("../content");
    let large = CookedWorld::read(&content.join(WORLD_COLLISION)).expect("cooked");
    let from = walking.pos.expect("a position")[0];
    let started = Instant::now();
    let mut slowest = f32::MAX;
    std::thread::scope(|scope| {
        let upload = scope.spawn(|| {
            for cell in large.cells.iter().chain(&low.cells) {
                owner.put(cell.bytes.clone()).expect("stored");
            }
        });
        // Half a second at a time, and one more after the last cell.
        let mut uploading = true;
        while uploading {
            uploading = !upload.is_finished();
            let before = walking.pos.expect("a position")[0];
            for _ in 0..10 {
                walking.step(1.0);
            }
            slowest = slowest.min(walking.pos.expect("a position")[0] - before);
        }
    });
    let walked = walking.pos.expect("a position")[0] - from;
    let seconds = started.elapsed().as_secs_f32();
    println!("{walked} m in {seconds} s, at least {slowest} m in each half second");
    assert!(slowest > 1.0, "only {slowest} m in half a second");
    walking.on_ground(HIGH);
    checking.rest(0.1);
    assert_eq!(checking.left, None);

    // Nobody comes in who has other collision, also if the server switches
    // after the client's first check.
    let mut entering = connect("entering", Some(high.hash));
    let state = |p: &Player| p.client.connection_state();
    entering.wait("checked", |p| state(p) == ConnectionState::EnteringWorld);

    // Who walks gets there by the new ground. A client that has another one
    // leaves, and settles on the new one when it comes back with it.
    owner
        .use_world(zone.clone(), world_cells(&low))
        .expect("used");
    for _ in 0..10 {
        walking.step(-1.0);
    }
    walking.on_ground(LOW);
    let mismatch = DisconnectReason::CollisionMismatch {
        server: low.hash,
        client: high.hash,
    };
    checking.wait("told of the change", |p| p.left.is_some());
    assert_eq!(checking.left, Some(mismatch.clone()));
    entering.wait("told of the change", |p| p.left.is_some());
    assert_eq!(entering.left, Some(mismatch.clone()));
    assert!(!entering.in_world);
    assert_eq!(connect("checking", Some(high.hash)).refused(), mismatch);
    let mut checking = connect("checking", Some(low.hash)).entered();
    checking.on_ground(LOW);

    // The old cells are gone. Half of them come back, somebody publishes the
    // collision in use, and then all of them come.
    fails(world_cells(&high), CELL_MISSING);
    owner.put(high.cells[0].bytes.clone()).expect("stored");
    assert_eq!(owner.fill(&zone, &low), Ok(false));
    assert_eq!(owner.fill(&zone, &high), Ok(true));
    checking.wait("told of the change", |p| p.left.is_some());
    let mut checking = connect("checking", Some(high.hash)).entered();
    checking.on_ground(HIGH);
}

#[test]
#[ignore = "cargo xtask collision-check"]
fn after_a_restart() {
    own_home();
    let high = flat(HIGH);
    let mut player = connect("checking", Some(high.hash)).entered();
    player.on_ground(HIGH);
    let owner = owner();
    assert_eq!(owner.fill(&zone(&owner), &high), Ok(false));
}
