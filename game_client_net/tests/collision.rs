//! A server gets its collision, and gets another one, while people play. Run by
//! `cargo xtask collision-check`, which starts a server of its own with an
//! empty database and restarts it between the two tests.

use std::path::Path;
use std::time::{Duration, Instant};

use game_client_net::collision::Publisher;
use game_client_net::SpacetimeNetClient;
use game_shared::collision::cooked::CookedWorld;
use game_shared::collision::format::{write_chunk, ChunkData, TriMeshSection};
use game_shared::collision::{CELL_MISSING, FLAG_WALKABLE};
use game_shared::hash::fnv1a_64;
use game_shared::net::protocol::ModuleAddr;
use game_shared::net::schema::WORLD_COLLISION;
use game_shared::net::traits::{ConnectionState, DisconnectReason, NetClient, NetEvent};
use glam::IVec2;

const TIMEOUT: Duration = Duration::from_secs(15);

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("run it with `cargo xtask collision-check`"))
}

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
        write_chunk(&chunk, 1).unwrap()
    };
    let cells = vec![cell(-1, -1), cell(-1, 0), cell(0, -1), cell(0, 0)];
    let hash = fnv1a_64(&cells.concat());
    CookedWorld { hash, cells }
}

const HIGH: f32 = 0.0;
/// The server pushes who comes in up out of the ground, but not further than
/// 0.8 m.
const LOW: f32 = -0.5;
/// A player's position is the middle of the body.
const MIDDLE: f32 = 0.92;

struct Player {
    client: SpacetimeNetClient,
    in_world: bool,
    left: Option<DisconnectReason>,
    /// The epoch and number of the last input that was used.
    ack: (u32, u32),
    grounded: bool,
    pos: Option<[f32; 3]>,
}

impl Player {
    /// `expects`: the hash of the collision this client has, if it says so.
    fn connect(name: &str, expects: Option<u64>) -> Self {
        let mut client = SpacetimeNetClient::new();
        client.set_net_id(name.to_string());
        if let Some(hash) = expects {
            client.set_expected_collision_hash(hash);
        }
        client.connect(&ModuleAddr {
            host: env("COLLISION_CHECK_SERVER"),
            module: env("COLLISION_CHECK_DATABASE"),
        });
        Self {
            client,
            in_world: false,
            left: None,
            ack: (0, 0),
            grounded: false,
            pos: None,
        }
    }

    fn enter(name: &str, expects: Option<u64>) -> Self {
        let mut player = Self::connect(name, expects);
        player.wait("in the world", |p| p.in_world && p.pos.is_some());
        player
    }

    /// Why the server or the client itself refuses to play.
    fn refused(name: &str, expects: Option<u64>) -> DisconnectReason {
        let mut player = Self::connect(name, expects);
        player.wait("refused", |p| p.left.is_some());
        assert!(!player.in_world);
        player.left.take().expect("just seen")
    }

    fn pump(&mut self) {
        let mut events = Vec::new();
        self.client.poll(&mut events);
        for event in events {
            match event {
                NetEvent::Connected => self.in_world = true,
                NetEvent::Disconnected(reason) => self.left = Some(reason),
                NetEvent::OwnStateAck {
                    epoch,
                    seq,
                    grounded,
                    ..
                } => {
                    (self.ack, self.grounded) = ((epoch, seq), grounded);
                }
                NetEvent::Snapshot(world) => {
                    let own = world.own_entity_id;
                    let own = world.entities.iter().find(|e| Some(e.entity_id) == own);
                    self.pos = own.map(|own| own.pos).or(self.pos);
                }
                _ => {}
            }
        }
    }

    fn wait(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let started = Instant::now();
        while !done(self) {
            let (left, pos) = (&self.left, self.pos);
            assert!(
                started.elapsed() < TIMEOUT,
                "not {what}: {left:?}, at {pos:?}"
            );
            self.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn on_ground(&mut self, height: f32) {
        // A body that falls past this height is not on the ground.
        let about = |p: &Self| {
            let near = |pos: [f32; 3]| (pos[2] - MIDDLE - height).abs() < 0.05;
            p.grounded && p.pos.is_some_and(near)
        };
        self.wait(&format!("on the ground at {height}"), about);
        assert_eq!(self.left, None);
    }

    fn rest(&mut self, seconds: f32) {
        let started = Instant::now();
        while started.elapsed().as_secs_f32() < seconds {
            self.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// One step of 50 ms.
    fn step(&mut self, direction: f32) {
        let (epoch, seq) = self.ack;
        self.client
            .dev_submit_inputs_raw(epoch, &[seq + 1], [direction, 0.0]);
        self.rest(0.05);
    }
}

fn owner() -> Publisher {
    publisher(&env("COLLISION_CHECK_LOGIN"))
}

fn publisher(login: &str) -> Publisher {
    let server = env("COLLISION_CHECK_SERVER");
    let database = env("COLLISION_CHECK_DATABASE");
    Publisher::connect(&server, &database, login).expect("connected")
}

/// Where the logins of the players go.
fn own_home() {
    for name in ["HOME", "USERPROFILE"] {
        std::env::set_var(name, env("COLLISION_CHECK_HOME"));
    }
}

#[test]
#[ignore = "cargo xtask collision-check"]
fn from_no_collision_to_another_one() {
    own_home();
    let (high, low) = (flat(HIGH), flat(LOW));
    let owner = owner();
    let fails = |world: u64, cells: Vec<u64>, why: &str| {
        let error = owner.use_cells(world, cells).expect_err(why);
        assert!(error.contains(why), "{error}");
    };
    let nobody_comes_in = || {
        let reason = Player::refused("early", Some(high.hash));
        let DisconnectReason::EntryRefused(why) = &reason else {
            panic!("{reason:?}");
        };
        assert!(why.contains("no collision yet"), "{why}");
    };

    // A fill that stops halfway, and is done again.
    nobody_comes_in();
    fails(high.hash, Vec::new(), "at least one cell");
    owner.put(high.cells[0].clone()).expect("stored");
    owner.put(high.cells[1].clone()).expect("stored");
    fails(high.hash, high.cell_hashes(), CELL_MISSING);
    nobody_comes_in();
    assert_eq!(owner.fill(&high), Ok(true));
    assert_eq!(owner.fill(&high), Ok(false), "the same again sends nothing");

    // The same cells with another hash, as a server has that was filled when the
    // hash was made in another way: it is given the new one without the cells.
    let old = high.hash ^ 1;
    owner.use_cells(old, high.cell_hashes()).expect("used");
    let mismatch = DisconnectReason::CollisionMismatch {
        server: old,
        client: high.hash,
    };
    assert_eq!(Player::refused("checking", Some(high.hash)), mismatch);
    assert_eq!(owner.fill(&high), Ok(false));

    // One client without a hash, which stays when the collision changes, and
    // one that checks, as the game does.
    let mut walking = Player::enter("walking", None);
    let mut checking = Player::enter("checking", Some(high.hash));
    for player in [&mut checking, &mut walking] {
        player.client.dev_teleport([20.0, 24.0, 2.0]);
        player.on_ground(HIGH);
    }

    // What cannot be used changes nothing.
    let mut cells = high.cell_hashes();
    let broken = b"no cell".to_vec();
    owner.put(broken.clone()).expect("stored");
    fails(1, vec![fnv1a_64(&broken)], "BadMagic");
    owner.put(low.cells[0].clone()).expect("stored");
    cells.push(low.cell_hashes()[0]);
    fails(1, cells, "same place");
    fails(0, high.cell_hashes(), "no collision");

    // Only the owner may.
    let port = env("COLLISION_CHECK_SERVER");
    let port = port.rsplit(':').next().expect("a port");
    let database = env("COLLISION_CHECK_DATABASE");
    let login = format!("rust-engine-{database}@{port}-checking");
    let login = spacetimedb_sdk::credentials::File::new(login).load();
    let other = publisher(&login.expect("readable").expect("the player's login"));
    other.put(low.cells[1].clone()).expect_err("not the owner");
    let taken = other.use_cells(high.hash, high.cell_hashes());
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
                owner.put(cell.clone()).expect("stored");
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
    let mut entering = Player::connect("entering", Some(high.hash));
    let state = |p: &Player| p.client.connection_state();
    entering.wait("checked", |p| state(p) == ConnectionState::EnteringWorld);

    // Who walks gets there by the new ground. A client that has another one
    // leaves, and settles on the new one when it comes back with it.
    owner.use_cells(low.hash, low.cell_hashes()).expect("used");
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
    assert_eq!(Player::refused("checking", Some(high.hash)), mismatch);
    let mut checking = Player::enter("checking", Some(low.hash));
    checking.on_ground(LOW);

    // The old cells are gone. Half of them come back, somebody publishes the
    // collision in use, and then all of them come.
    fails(high.hash, high.cell_hashes(), CELL_MISSING);
    owner.put(high.cells[0].clone()).expect("stored");
    assert_eq!(owner.fill(&low), Ok(false));
    assert_eq!(owner.fill(&high), Ok(true));
    checking.wait("told of the change", |p| p.left.is_some());
    Player::enter("checking", Some(high.hash)).on_ground(HIGH);
}

#[test]
#[ignore = "cargo xtask collision-check"]
fn after_a_restart() {
    own_home();
    let high = flat(HIGH);
    let mut player = Player::enter("checking", Some(high.hash));
    player.on_ground(HIGH);
    assert_eq!(owner().fill(&high), Ok(false));
}
