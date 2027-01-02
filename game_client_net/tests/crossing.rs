//! What a player notices of a border that they cross: nothing (M17.5). They play as in the
//! game, with its prediction at 60 frames a second, also over a slow connection. Run by
//! `cargo xtask zones-check`. The zones are those of `seams.rs`.

mod common;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Once, PoisonError, RwLock, RwLockWriteGuard};
use std::time::{Duration, Instant};

use common::{env, own_home, rows, slow_way, Raw};
use game_client_net::module_bindings::{dev_fail_results, set_player_limit};
use game_client_net::prediction::Prediction;
use game_client_net::{Closed, SpacetimeNetClient};
use game_shared::border::{CLOSED_AT_M, HANDOFF_AT_M};
use game_shared::collision::ChunkStore;
use game_shared::net::protocol::{ActorId, ClientInput, ModuleAddr, WorldSnapshot};
use game_shared::net::traits::{NetClient, NetEvent};

const FRAME: Duration = Duration::from_micros(16_667);
/// The position error that nobody sees. Around a handoff: a second before, and two after.
const UNSEEN_M: f32 = 0.5;
const BEFORE: Duration = Duration::from_secs(1);
const AFTER: Duration = Duration::from_secs(2);
const FAR: Duration = Duration::from_millis(450);

/// Written to by whoever closes a zone or breaks its results.
static BORDERS: RwLock<()> = RwLock::new(());

fn database(zone: u32) -> String {
    let world = env("CHECK_DATABASE");
    match zone {
        0 => world,
        _ => format!("{world}-{zone}"),
    }
}

fn owner(zone: u32) -> Raw {
    Raw::connect(&database(zone), Some(env("CHECK_LOGIN")))
}

fn lose_results(zone: u32, lose: bool) {
    assert_eq!(call!(owner(zone), dev_fail_results_then, lose), Ok(()));
}

fn limit(zone: u32, players: u32) {
    assert_eq!(call!(owner(zone), set_player_limit_then, players), Ok(()));
}

/// While it is there, no other test is, and zone 1 and the results may be changed.
struct Alone(#[allow(dead_code)] RwLockWriteGuard<'static, ()>);

impl Alone {
    fn now() -> Self {
        Self(BORDERS.write().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Drop for Alone {
    /// Also of a test that failed: the others need the borders open.
    fn drop(&mut self) {
        lose_results(0, false);
        limit(1, 250);
    }
}

/// What somebody does in a frame.
#[derive(Clone, Copy, Default)]
struct Wish {
    dir: [f32; 2],
    sprint: bool,
    jump: bool,
}

const STAND: Wish = Wish {
    dir: [0.0; 2],
    sprint: false,
    jump: false,
};
const WALK: Wish = Wish {
    dir: [-1.0, 0.0],
    ..STAND
};

struct Player {
    client: SpacetimeNetClient,
    prediction: Prediction,
    frame_at: Instant,
    epoch: Option<u32>,
    /// By how much the prediction was off: at the input that the server answered, or as the
    /// newest place was corrected, whichever is more.
    off: Vec<(Instant, f32)>,
    /// The zones that had the player, and since when.
    zones: Vec<(Instant, u32)>,
    /// What this frame told of the others.
    seen: Vec<WorldSnapshot>,
}

impl Player {
    /// In zone 0, on the ground at `x` and `y`, and with a link to all zones around it.
    fn at(name: &str, round_trip: Duration, place: [f32; 2], around: &[u32]) -> Self {
        let host = match round_trip {
            Duration::ZERO => env("CHECK_SERVER"),
            _ => slow_way(round_trip, None),
        };
        let player = Self::by_way_of(host, name, place, around);
        if round_trip > Duration::ZERO {
            let clock = player.client.clock(0).expect("the own zone's");
            let measured = Duration::from_micros(clock.rtt_us());
            assert!(
                measured >= round_trip && measured < round_trip * 3 / 2,
                "{measured:?}"
            );
        }
        player
    }

    fn by_way_of(host: String, name: &str, [x, y]: [f32; 2], around: &[u32]) -> Self {
        static HOME: Once = Once::new();
        HOME.call_once(own_home);
        let content = concat!(env!("CARGO_MANIFEST_DIR"), "/../content/collision/greybox");
        let store = ChunkStore::from_dir(Path::new(content)).expect("the greybox");
        let mut client = SpacetimeNetClient::new();
        client.set_world(env("CHECK_DATABASE"));
        client.set_net_id(name.to_string());
        client.connect(&ModuleAddr {
            host,
            module: database(0),
        });
        let mut player = Self {
            client,
            prediction: Prediction::new(Arc::new(store)),
            frame_at: Instant::now(),
            epoch: None,
            off: Vec::new(),
            zones: Vec::new(),
            seen: Vec::new(),
        };
        player.until("in the world", STAND, |p| p.epoch.is_some());
        player.client.dev_go([x, y, 30.0]);
        player.until("there", STAND, |p| {
            let [at_x, at_y, _] = p.place();
            (at_x - x).hypot(at_y - y) < 0.5 && p.is_grounded()
        });
        player.until("everything open", STAND, |p| {
            around.iter().all(|zone| p.client.crosses_to(*zone))
        });
        // Until the last answers about the way here are in.
        player.goes_on(1.5, STAND);
        player.off.clear();
        player.zones.clear();
        player
    }

    fn place(&self) -> [f32; 3] {
        self.prediction.visual_pose().map_or([0.0; 3], |(at, _)| at)
    }

    fn is_grounded(&self) -> bool {
        self.prediction.anim_motion().is_some_and(|(_, on)| on)
    }

    fn zone(&self) -> u32 {
        self.client.zone_id().expect("in a zone")
    }

    /// One frame of the game, as `game_client/src/net.rs` has it.
    fn frame(&mut self, wish: Wish) {
        self.frame_at += FRAME;
        std::thread::sleep(self.frame_at.saturating_duration_since(Instant::now()));
        let mut events = Vec::new();
        self.seen.clear();
        self.client.poll(&mut events);
        self.prediction.set_walls(self.client.walls());
        let now = Instant::now();
        for event in events {
            match event {
                NetEvent::OwnStateAck {
                    epoch,
                    seq,
                    pos,
                    vel,
                    yaw,
                    grounded,
                    alive,
                } => {
                    self.epoch = Some(epoch);
                    let check = self
                        .prediction
                        .on_ack(epoch, seq, pos, vel, yaw, grounded, alive);
                    if let Some(check) = check {
                        self.off.push((now, check.off()));
                    }
                }
                NetEvent::ZoneChanged(zone) => self.zones.push((now, zone)),
                NetEvent::Snapshot(world) => self.seen.push(world),
                NetEvent::Disconnected(why) => panic!("{why}"),
                _ => {}
            }
        }
        let mut inputs: Vec<ClientInput> = Vec::new();
        let yaw = wish.dir[1].atan2(wish.dir[0]);
        self.prediction.update(
            FRAME.as_secs_f32(),
            wish.dir,
            yaw,
            wish.sprint,
            wish.jump,
            &mut inputs,
        );
        for input in &inputs {
            self.client.send_input(input);
        }
        if let Some(([x, y, _], _)) = self.prediction.visual_pose() {
            self.client.set_interest_hint([x, y]);
        }
    }

    fn goes_on(&mut self, seconds: f32, wish: Wish) {
        for _ in 0..(seconds / FRAME.as_secs_f32()) as u32 {
            self.frame(wish);
        }
    }

    fn until(&mut self, what: &str, wish: Wish, done: impl Fn(&Self) -> bool) {
        let started = Instant::now();
        while !done(self) {
            let (at, zone) = (self.place(), self.client.zone_id());
            assert!(
                started.elapsed().as_secs() < 30,
                "not {what}, at {at:?} in {zone:?}"
            );
            self.frame(wish);
        }
    }

    /// The most that the prediction was off in that time.
    fn worst(&self, from: Instant, to: Instant) -> f32 {
        let of = self.off.iter().filter(|(at, _)| (from..to).contains(at));
        assert!(of.clone().count() > 10, "too few answers");
        of.map(|(_, off)| *off).fold(0.0, f32::max)
    }

    /// Nobody noticed any of these handoffs: see [`UNSEEN_M`].
    fn noticed_nothing(&self, of: &str, handoffs: usize) {
        assert_eq!(self.zones.len(), handoffs, "{of}: {:?}", self.zones);
        for (at, zone) in &self.zones {
            let off = self.worst(*at - BEFORE, *at + AFTER);
            println!("{of}, to zone {zone}: off by {off:.3} m at most");
            assert!(off <= UNSEEN_M, "{of}, to zone {zone}: {off}");
        }
    }

    /// Once they stand, the server has them where they see themselves.
    fn stands_where_they_think(&mut self, of: &str) {
        self.goes_on(2.0, STAND);
        let Some(ActorId::Player(character)) = self.client.actor() else {
            panic!("no player");
        };
        let database = database(self.zone());
        let query = format!("SELECT entity_id FROM player WHERE character_id = {character}");
        let id = rows(&database, &query)[0][0].clone();
        let query = format!("SELECT x, y, z FROM own_player WHERE entity_id = {id}");
        let row = rows(&database, &query).remove(0);
        let there = [0, 1, 2].map(|n| row[n].as_f64().expect("a number") as f32);
        let here = self.place();
        let off = (0..3)
            .map(|n| (there[n] - here[n]).abs())
            .fold(0.0, f32::max);
        assert!(off < 0.02, "{of}: {here:?}, and the server has {there:?}");
    }
}

/// With a server that is near and one that is far, at the same time.
fn near_and_far(name: &str, go: impl Fn(&str, Player) + Sync, from: [f32; 2], around: &[u32]) {
    let _open = BORDERS.read().unwrap_or_else(PoisonError::into_inner);
    std::thread::scope(|scope| {
        for (way, round_trip, y) in [("near", Duration::ZERO, 0.0), ("far", FAR, 3.0)] {
            let (go, of) = (&go, format!("{name}-{way}"));
            scope.spawn(move || {
                let player = Player::at(&of, round_trip, [from[0], from[1] + y], around);
                go(&of, player);
            });
        }
    });
}

/// From zone 0 to zone 1, by what `wish` says in each frame. `is_over` the line says whether
/// the client has its player in zone 1.
fn crosses(name: &str, y: f32, wish: impl Fn(&Player, bool) -> Wish + Sync) {
    let go = |of: &str, mut player: Player| {
        let epoch = player.epoch;
        let started = Instant::now();
        while (player.zones.first()).is_none_or(|(at, _)| at.elapsed() < AFTER) {
            assert!(
                started.elapsed().as_secs() < 20,
                "{of}: at {:?}",
                player.place()
            );
            player.frame(wish(&player, !player.zones.is_empty()));
        }
        player.stands_where_they_think(of);
        player.noticed_nothing(of, 1);
        assert_eq!((player.zone(), player.epoch), (1, epoch), "{of}");
    };
    near_and_far(name, go, [6.0, y], &[1]);
}

#[test]
#[ignore = "cargo xtask zones-check"]
fn at_a_walk() {
    crosses("walks", 150.0, |_, _| WALK);
}

#[test]
#[ignore = "cargo xtask zones-check"]
fn at_a_sprint() {
    let sprint = Wish {
        sprint: true,
        ..WALK
    };
    crosses("sprints", 130.0, |_, _| sprint);
}

/// Jumps follow each other, so the line is somewhere in one of them.
#[test]
#[ignore = "cargo xtask zones-check"]
fn in_a_jump() {
    crosses("jumps", 110.0, |_, _| Wish { jump: true, ..WALK });
}

/// Who stops past the line is handed over as they stand there.
#[test]
#[ignore = "cargo xtask zones-check"]
fn while_stopping() {
    let past = |p: &Player| p.place()[0] < -HANDOFF_AT_M - 0.1;
    crosses("stops", 90.0, |p, _| if past(p) { STAND } else { WALK });
}

/// In the moment in which the client takes over its player.
#[test]
#[ignore = "cargo xtask zones-check"]
fn stopping_or_jumping_on_arrival() {
    std::thread::scope(|scope| {
        scope.spawn(|| {
            crosses(
                "stops-there",
                70.0,
                |_, over| if over { STAND } else { WALK },
            );
        });
        scope.spawn(|| crosses("jumps-there", 50.0, |_, jump| Wish { jump, ..WALK }));
    });
}

/// Where four zones meet, and around the corner back to the first.
#[test]
#[ignore = "cargo xtask zones-check"]
fn around_the_corner() {
    let go = |of: &str, mut player: Player| {
        let towards = |x: f32, y: f32| Wish {
            dir: [x, y],
            ..STAND
        };
        let epoch = player.epoch;
        for (zone, dir, next) in [
            (3, towards(-0.7, -0.7), 2),
            (2, towards(1.0, 0.0), 0),
            (0, towards(0.0, 1.0), 1),
        ] {
            player.until("over", dir, |p| p.zone() == zone);
            player.goes_on(AFTER.as_secs_f32(), dir);
            player.until("open", STAND, |p| p.client.crosses_to(next));
        }
        player.stands_where_they_think(of);
        player.noticed_nothing(of, 3);
        assert_eq!(player.epoch, epoch, "{of}");
    };
    near_and_far("corner", go, [5.0, 5.0], &[1, 2, 3]);
}

/// Over the next border as soon as they are over the first, with what they pressed meanwhile.
/// The zone between has to know at once which others the client is connected to.
#[test]
#[ignore = "cargo xtask zones-check"]
fn through_a_zone_without_a_stop() {
    let go = |of: &str, mut player: Player| {
        let sprint = |x: f32, y: f32| Wish {
            dir: [x, y],
            sprint: true,
            ..STAND
        };
        // The server may make a step without an input: one more must not take them past the
        // corner, nor two fewer leave them before the line.
        let over = -HANDOFF_AT_M - 0.6;
        // Close to the next one, which they reach before an answer is back.
        player.until("at the corner", sprint(0.0, -1.0), |p| p.place()[1] < 0.75);
        player.until("over the first", sprint(-1.0, 0.0), |p| p.place()[0] < over);
        player.until("over both", sprint(0.0, -1.0), |p| p.zone() == 3);
        player.goes_on(AFTER.as_secs_f32(), sprint(0.0, -1.0));
        player.stands_where_they_think(of);
        player.noticed_nothing(of, 2);
    };
    near_and_far("through", go, [5.0, 0.9], &[1, 2, 3]);
}

/// The row of somebody in what an observer has, and whether it is a full one. It is of the
/// same life in every zone: by that the game keeps their figure.
fn row_of(world: &WorldSnapshot, who: ActorId) -> Option<(u32, [f32; 3], bool)> {
    let full = world.entities.iter().filter(|s| s.actor == who);
    let far = world.coarse.iter().filter(|c| c.actor == who);
    let full = full.map(|s| (s.row, s.pos, true));
    let mut rows = full.chain(far.map(|c| (c.row, c.pos, false)));
    let (row, pos, full) = rows.next()?;
    assert_eq!(rows.next(), None, "twice");
    assert_eq!(row.generation, 1);
    Some((row.zone_id, pos, full))
}

/// Somebody goes back and forth over a border, and stops before it and behind it. Whoever
/// looks on has one row of them in every single snapshot, also if all that one of the zones
/// tells is more than half a second late.
#[test]
#[ignore = "cargo xtask zones-check"]
fn others_see_one_player_who_walks_on() {
    const Y: f32 = 170.0;
    let _open = BORDERS.read().unwrap_or_else(PoisonError::into_inner);
    let mut walker = Player::at("is-seen", Duration::ZERO, [6.0, Y], &[1]);
    let who = walker.client.actor().expect("in the world");
    let late = |zone| slow_way(Duration::from_millis(1200), Some(&database(zone)));
    let over = AtomicBool::new(false);
    /// The observers stop, also if the walker fails.
    struct Over<'a>(&'a AtomicBool);
    impl Drop for Over<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let (looks, looking) = mpsc::channel();
    let observers = [
        ("near", env("CHECK_SERVER"), [20.0, Y + 5.0]),
        // Two cells from both.
        ("far", env("CHECK_SERVER"), [20.0, 20.0]),
        ("near-old-zone-late", late(0), [22.0, Y + 5.0]),
        ("near-new-zone-late", late(1), [24.0, Y + 5.0]),
    ];
    let over = &over;
    std::thread::scope(|scope| {
        let ends = Over(over);
        let threads = observers.map(|(name, host, place)| {
            let looks = looks.clone();
            scope.spawn(move || {
                let mut observer = Player::by_way_of(host, name, place, &[1]);
                observer.until("another row", STAND, |p| {
                    p.seen.last().is_some_and(|w| row_of(w, who).is_some())
                });
                looks.send(()).expect("the walker waits");
                let (mut zones, mut last) = (vec![0], [0.0; 3]);
                while !over.load(Ordering::Relaxed) {
                    observer.frame(STAND);
                    for world in &observer.seen {
                        let Some((zone, pos, full)) = row_of(world, who) else {
                            panic!("{name}: gone after {zones:?}, {last:?}");
                        };
                        assert_eq!(full, name != "far", "{name}");
                        if zones.last() != Some(&zone) {
                            zones.push(zone);
                        }
                        last = pos;
                    }
                }
                (name, zones, last)
            })
        });
        for _ in &threads {
            let limit = Duration::from_secs(60);
            looking.recv_timeout(limit).expect("an observer");
        }
        walker.frame_at = Instant::now();
        let back = Wish {
            dir: [1.0, 0.0],
            ..STAND
        };
        for (dir, until, rest) in [
            // In the strip, where the old zone still has them, and then over.
            (WALK, -3.5, 1.5),
            (WALK, -4.5, 1.5),
            (back, 6.0, 0.5),
            // Without a stop on the other side.
            (WALK, -4.3, 0.0),
            (back, 5.0, 0.0),
            (WALK, -4.5, 2.5),
        ] {
            let there = |p: &Player| (p.place()[0] - until) * dir.dir[0] > 0.0;
            walker.until("there", dir, there);
            walker.goes_on(rest, STAND);
        }
        drop(ends);
        let [x, ..] = walker.place();
        for thread in threads {
            let (name, zones, last) = thread.join().expect("an observer");
            println!("{name}: {zones:?}, at {last:?} in the end");
            assert_eq!(zones, [0, 1, 0, 1, 0, 1], "{name}");
            let near = if name == "far" { 2.5 } else { 0.1 };
            assert!((last[0] - x).abs() < near, "{name}: {last:?}, not {x}");
        }
    });
}

/// Ten seconds against the wall, and through it as soon as there is room.
#[test]
#[ignore = "cargo xtask zones-check"]
fn a_full_zone_is_a_wall() {
    let _alone = Alone::now();
    let mut player = Player::at("waits", Duration::ZERO, [3.0, 40.0], &[1]);
    limit(1, 0);
    player.until("closed", STAND, |p| !p.client.crosses_to(1));
    let from = Instant::now();
    player.goes_on(10.0, WALK);
    let [x, ..] = player.place();
    assert!((x + CLOSED_AT_M).abs() < 0.05, "{x}");
    assert_eq!(player.client.held_back(), Some((1, Closed::Full)));
    limit(1, 250);
    player.until("in zone 1", WALK, |p| p.zone() == 1);
    player.goes_on(AFTER.as_secs_f32(), WALK);
    let off = player.worst(from, Instant::now());
    println!("against a wall and through it: off by {off:.3} m at most");
    assert!(off <= UNSEEN_M, "{off}");
    assert_eq!(player.client.held_back(), None);
    player.stands_where_they_think("waits");
}

/// The zone is full just as somebody is under way to it. They are back where they let go,
/// and the wall holds them from then on.
#[test]
#[ignore = "cargo xtask zones-check"]
fn a_border_that_closes_on_the_way() {
    let _alone = Alone::now();
    let mut player = Player::at("returns", Duration::ZERO, [3.0, 30.0], &[1]);
    let epoch = player.epoch;
    // One more if the last run left them in zone 1.
    let before = player.client.take_over_count();
    let under_way = || rows(&database(0), "SELECT transfer FROM transit").len();
    // The zone is full at once, and zone 0 learns of it within a second. Mostly that is long
    // enough for the last step over the line.
    let refused = (0..8).any(|_| {
        limit(1, 250);
        player.until("open", STAND, |p| p.client.crosses_to(1));
        let back = Wish {
            dir: [1.0, 0.0],
            ..STAND
        };
        player.until("before the strip", back, |p| p.place()[0] > -2.0);
        // Whoever stops makes up to one more step.
        player.until("at the line", WALK, |p| p.place()[0] < -HANDOFF_AT_M + 0.5);
        player.goes_on(0.5, STAND);
        lose_results(0, true);
        limit(1, 0);
        player.frame_at = Instant::now();
        player.goes_on(0.4, WALK);
        under_way() == 1
    });
    assert!(refused, "the border was always faster");
    assert!(
        player.place()[0] < -HANDOFF_AT_M - 0.5,
        "nothing stops them"
    );
    // Over an open border they would walk on.
    player.until("closed", STAND, |p| !p.client.crosses_to(1));
    lose_results(0, false);
    player.goes_on(3.0, WALK);
    // Mostly it is over after a second. A call to another zone waits for the disk, which can
    // take seconds while something else writes a lot.
    let started = Instant::now();
    while under_way() != 0 {
        assert!(started.elapsed().as_secs() < 10, "nobody asks how it ended");
        player.goes_on(0.5, WALK);
    }
    player.stands_where_they_think("returns");
    let [x, ..] = player.place();
    assert!(
        (-HANDOFF_AT_M - 0.3..=-CLOSED_AT_M + 0.01).contains(&x),
        "{x}"
    );
    assert_eq!((player.zone(), player.epoch), (0, epoch));
    assert!(player.zones.is_empty(), "{:?}", player.zones);
    assert_eq!(
        player.client.take_over_count() - before,
        1,
        "only zone 0, after that"
    );
    limit(1, 250);
    player.until("in zone 1", WALK, |p| p.zone() == 1);
}
