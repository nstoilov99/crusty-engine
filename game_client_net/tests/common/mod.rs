//! What the live tests share that an xtask command runs against a server of its own.

// Each test program uses a part of it.
#![allow(dead_code)]

use std::time::{Duration, Instant};

use game_client_net::fill_world::Publisher;
use game_client_net::SpacetimeNetClient;
use game_shared::net::protocol::{ModuleAddr, WorldSnapshot};
use game_shared::net::traits::{DisconnectReason, NeighbourEvent, NetClient, NetEvent};

const TIMEOUT: Duration = Duration::from_secs(15);
/// A player's position is the middle of the body.
const MIDDLE: f32 = 0.92;

pub fn env(name: &str) -> String {
    std::env::var(name)
        .unwrap_or_else(|_| panic!("run it with cargo xtask, see the top of the file"))
}

/// Where the logins of the players go.
pub fn own_home() {
    for name in ["HOME", "USERPROFILE"] {
        std::env::set_var(name, env("CHECK_HOME"));
    }
}

/// Where the client stores the login of a player. `name` is empty, or that of a
/// `--net-id` after a `-`.
pub fn login_file(world: &str, name: &str) -> String {
    let server = env("CHECK_SERVER");
    let port = server.rsplit(':').next().expect("a port");
    format!("rust-engine-{world}@{port}{name}")
}

pub fn login(world: &str, name: &str) -> String {
    let login = spacetimedb_sdk::credentials::File::new(login_file(world, name)).load();
    login.expect("readable").expect("the player's login")
}

pub fn publisher(database: &str, login: &str) -> Publisher {
    Publisher::connect(&env("CHECK_SERVER"), database, login).expect("connected")
}

pub struct Player {
    pub client: SpacetimeNetClient,
    pub in_world: bool,
    pub left: Option<DisconnectReason>,
    /// The epoch and number of the last input that was used.
    pub ack: (u32, u32),
    pub grounded: bool,
    pub pos: Option<[f32; 3]>,
    /// The newest snapshot.
    pub world: Option<WorldSnapshot>,
    /// All that was told of the zones next to the player's own.
    pub neighbours: Vec<(u32, NeighbourEvent)>,
}

impl Player {
    pub fn connect(client: SpacetimeNetClient, database: &str) -> Self {
        Self::connect_to(client, env("CHECK_SERVER"), database)
    }

    pub fn connect_to(mut client: SpacetimeNetClient, host: String, database: &str) -> Self {
        client.connect(&ModuleAddr {
            host,
            module: database.to_string(),
        });
        Self {
            client,
            in_world: false,
            left: None,
            ack: (0, 0),
            grounded: false,
            pos: None,
            world: None,
            neighbours: Vec::new(),
        }
    }

    pub fn entered(mut self) -> Self {
        self.wait("in the world", |p| p.in_world && p.pos.is_some());
        self
    }

    /// Why the server or the client itself refuses to play.
    pub fn refused(mut self) -> DisconnectReason {
        self.wait("refused", |p| p.left.is_some());
        assert!(!self.in_world);
        self.left.take().expect("just seen")
    }

    pub fn pump(&mut self) {
        let mut events = Vec::new();
        self.client.poll(&mut events);
        // As the HUD does, from the first moment on.
        self.client.abilities();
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
                    self.pos = world.own_state().map(|own| own.pos).or(self.pos);
                    self.world = Some(world);
                }
                NetEvent::Neighbour { zone_id, what } => self.neighbours.push((zone_id, what)),
                _ => {}
            }
        }
    }

    pub fn wait(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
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

    pub fn on_ground(&mut self, height: f32) {
        // A body that falls past this height is not on the ground.
        let about = |p: &Self| {
            let near = |pos: [f32; 3]| (pos[2] - MIDDLE - height).abs() < 0.05;
            p.grounded && p.pos.is_some_and(near)
        };
        self.wait(&format!("on the ground at {height}"), about);
        assert_eq!(self.left, None);
    }

    pub fn rest(&mut self, seconds: f32) {
        let started = Instant::now();
        while started.elapsed().as_secs_f32() < seconds {
            self.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// One step of 50 ms.
    pub fn step(&mut self, direction: f32) {
        let (epoch, seq) = self.ack;
        self.client
            .dev_submit_inputs_raw(epoch, &[seq + 1], [direction, 0.0]);
        self.rest(0.05);
    }
}
