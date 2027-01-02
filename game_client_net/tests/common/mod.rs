//! What the live tests share that an xtask command runs against a server of its own.

// Each test program uses a part of it.
#![allow(dead_code)]

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{mpsc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use game_client_net::fill_world::Publisher;
use game_client_net::module_bindings::{
    dev_fail_results, set_player_limit, Account, AccountTableAccess, Config, ConfigTableAccess,
    DbConnection, Zone, ZoneTableAccess,
};
use game_client_net::SpacetimeNetClient;
use game_shared::net::protocol::{ActorId, ClientInput, ModuleAddr, WorldSnapshot};
use game_shared::net::traits::{DisconnectReason, NeighbourEvent, NetClient, NetEvent};
use spacetimedb_sdk::{DbContext, Table};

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

/// The rows that a query of the owner returns, who also sees the private tables.
pub fn rows(database: &str, query: &str) -> Vec<Vec<serde_json::Value>> {
    let server = env("CHECK_SERVER");
    let server = server.trim_start_matches("http://");
    let mut stream = TcpStream::connect(server).expect("the server");
    let (login, length) = (env("CHECK_LOGIN"), query.len());
    // In this version of HTTP the answer comes in one piece and ends the connection.
    let asked = write!(
        stream,
        "POST /v1/database/{database}/sql HTTP/1.0\r\nHost: {server}\r\n\
         Authorization: Bearer {login}\r\nContent-Length: {length}\r\n\r\n{query}"
    );
    asked.expect("sent");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).expect("an answer");
    let (_, body) = answer.split_once("\r\n\r\n").expect("a body");
    let results: serde_json::Value = serde_json::from_str(body).expect(body);
    let rows = results[0]["rows"].as_array().expect(body).iter();
    rows.map(|row| row.as_array().expect("a row").clone())
        .collect()
}

pub fn publisher(database: &str, login: &str) -> Publisher {
    Publisher::connect(&env("CHECK_SERVER"), database, login).expect("connected")
}

/// A connection that only looks, or calls what the client would not.
pub struct Raw(pub DbConnection);

impl Raw {
    pub fn connect(database: &str, login: Option<String>) -> Self {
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

    pub fn wait<T>(&self, answer: &mpsc::Receiver<T>) -> T {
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

    pub fn zones(&self) -> Vec<Zone> {
        let mut zones: Vec<Zone> = self.0.db.zone().iter().collect();
        zones.sort_by_key(|zone| zone.zone_id);
        zones
    }

    pub fn config(&self) -> Config {
        self.0.db.config().iter().next().expect("a config")
    }

    pub fn accounts(&self) -> Vec<Account> {
        self.0.db.account().iter().collect()
    }

    pub fn account(&self) -> Option<Account> {
        let me = self.0.identity();
        self.accounts().into_iter().find(|a| a.identity == me)
    }
}

/// A way to the server that takes as long as a far one, and its address. Everything arrives
/// half of `round_trip` after it was sent, however much else is under way. `only` slows down
/// the way to that database alone.
pub fn slow_way(round_trip: Duration, only: Option<&str>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = listener.local_addr().expect("bound").port();
    let only = only.map(|database| format!("/{database}/"));
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let only = only.clone();
            std::thread::spawn(move || {
                // A connection that fails is closed, which the client sees.
                drop(slow_connection(client, round_trip / 2, only));
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

fn slow_connection(client: TcpStream, takes: Duration, only: Option<String>) -> io::Result<()> {
    let server = TcpStream::connect(env("CHECK_SERVER").trim_start_matches("http://"))?;
    // What the client asks for first names the database.
    let mut asked = [0; 512];
    let size = client.peek(&mut asked)?;
    let asked = String::from_utf8_lossy(&asked[..size]);
    let takes = match only {
        Some(only) if !asked.contains(&only) => Duration::ZERO,
        _ => takes,
    };
    carry(client.try_clone()?, server.try_clone()?, takes);
    carry(server, client, takes);
    Ok(())
}

fn carry(mut from: TcpStream, mut to: TcpStream, takes: Duration) {
    drop(to.set_nodelay(true));
    let (under_way, arrives) = mpsc::channel::<(Instant, Vec<u8>)>();
    std::thread::spawn(move || {
        let mut piece = vec![0; 1 << 16];
        while let Ok(size @ 1..) = from.read(&mut piece) {
            let sent = under_way.send((Instant::now() + takes, piece[..size].to_vec()));
            if sent.is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        for (at, piece) in arrives {
            std::thread::sleep(at.saturating_duration_since(Instant::now()));
            if to.write_all(&piece).is_err() {
                break;
            }
        }
        drop(to.shutdown(Shutdown::Both));
    });
}

/// Calls a reducer and waits for its answer.
#[macro_export]
macro_rules! call {
    ($raw:expr, $reducer:ident $(, $arg:expr)*) => {{
        let raw = &$raw;
        let (sender, answer) = std::sync::mpsc::channel();
        let sent = raw.0.reducers.$reducer($($arg,)* move |_, result| {
            drop(sender.send(result.expect("an answer")));
        });
        sent.expect("sent");
        raw.wait(&answer)
    }};
}

pub struct Player {
    pub client: SpacetimeNetClient,
    pub in_world: bool,
    pub left: Option<DisconnectReason>,
    /// The epoch and number of the last input that was used.
    pub ack: (u32, u32),
    /// The same of the last one that `walk` sent.
    sent: (u32, u32),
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
            sent: (0, 0),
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

    /// That many steps of 50 ms, sent as the game does it. The client keeps them, and brings
    /// them along into another zone.
    pub fn walk(&mut self, move_dir: [f32; 2], steps: u32) {
        for _ in 0..steps {
            let (epoch, seq) = self.ack;
            let seq = match self.sent {
                (of, sent) if of == epoch => sent.max(seq) + 1,
                _ => seq + 1,
            };
            self.sent = (epoch, seq);
            self.client.send_input(&ClientInput {
                epoch,
                seq,
                move_dir,
                yaw: 0.0,
                sprint: false,
                jump: false,
            });
            self.rest(0.05);
        }
    }

    /// The same number of steps, sent at once, and nothing after them: the client does not even
    /// look what becomes of them.
    pub fn rush(&mut self, move_dir: [f32; 2], steps: u32) {
        let (epoch, seq) = self.ack;
        assert!(self.all_used());
        let seqs: Vec<u32> = (1..=steps).map(|n| seq + n).collect();
        self.client.dev_submit_inputs_raw(epoch, &seqs, move_dir);
        self.sent = (epoch, seq + steps);
        self.pump();
    }

    /// Whether the server has used every input of `walk`.
    pub fn all_used(&self) -> bool {
        self.ack == self.sent
    }

    /// One step of 50 ms.
    pub fn step(&mut self, direction: f32) {
        let (epoch, seq) = self.ack;
        self.client
            .dev_submit_inputs_raw(epoch, &[seq + 1], [direction, 0.0]);
        self.rest(0.05);
    }
}

// The four zones of the greybox, which `cargo xtask zones-check` hosts: zone 0 has +x +y,
// zone 1 -x +y, zone 2 +x -y and zone 3 -x -y.

/// One test after the other, whatever became of the one before.
pub fn alone() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    own_home();
    turn
}

pub fn database(zone: u32) -> String {
    let world = env("CHECK_DATABASE");
    match zone {
        0 => world,
        _ => format!("{world}-{zone}"),
    }
}

pub fn client(name: &str) -> SpacetimeNetClient {
    let mut client = SpacetimeNetClient::new();
    client.set_world(env("CHECK_DATABASE"));
    client.set_net_id(name.to_string());
    client
}

pub fn log_in(zone: u32, name: &str) -> Player {
    Player::connect(client(name), &database(zone)).entered()
}

pub fn owner(zone: u32) -> Raw {
    Raw::connect(&database(zone), Some(env("CHECK_LOGIN")))
}

/// The results of handoffs from that zone get lost, or not any more.
pub fn lose_results(zone: u32, lose: bool) {
    assert_eq!(call!(owner(zone), dev_fail_results_then, lose), Ok(()));
}

pub fn limit(zone: u32, players: u32) {
    assert_eq!(call!(owner(zone), set_player_limit_then, players), Ok(()));
}

pub fn actor(player: &Player) -> ActorId {
    player.client.actor().expect("in the world")
}

pub fn character(player: &Player) -> u64 {
    match actor(player) {
        ActorId::Player(character_id) => character_id,
        other => panic!("{other} is no player"),
    }
}

pub fn is_in(player: &Player, zone: u32) -> bool {
    player.client.zone_id() == Some(zone)
}

pub fn at(player: &Player) -> [f32; 2] {
    let [x, y, _] = player.pos.expect("a position");
    [x, y]
}

/// To a place on the ground, in any zone.
pub fn go(player: &mut Player, [x, y]: [f32; 2]) {
    let zone = u32::from(x < 0.0) + 2 * u32::from(y < 0.0);
    player.client.dev_go([x, y, 30.0]);
    player.wait(&format!("at {x} {y}"), |p| {
        // It falls from 30 m, and may have been on the ground there before.
        let near = |at: [f32; 3]| (at[0] - x).hypot(at[1] - y) < 0.5 && at[2] < 20.0;
        let near = p.pos.is_some_and(near);
        near && p.grounded && is_in(p, zone)
    });
    plays(player);
}

/// An input that is sent now is used.
pub fn plays(player: &mut Player) {
    let ack = player.ack;
    player.walk([0.0, 0.0], 1);
    player.wait("an input is used", |p| p.ack.1 > ack.1 && p.all_used());
    assert_eq!(player.left, None);
}

/// Walks until that is so.
pub fn walk_until(player: &mut Player, dir: [f32; 2], what: &str, done: impl Fn(&Player) -> bool) {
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

pub fn border_is(player: &mut Player, zone: u32, open: bool) {
    player.wait(&format!("the border to {zone}: {open}"), |p| {
        p.client.crosses_to(zone) == open
    });
}
