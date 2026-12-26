//! Headless players for `cargo xtask server-gate`: the real client path
//! (connection, base and interest subscriptions, 20 Hz inputs with prediction,
//! casts) without an engine around it.
//!
//! One process hosts about 50 bots: an SDK panic on a dead socket ends the
//! whole process. Its threads share them, and each writes one line to stdout,
//! a JSON [`Report`] about the time window the process was given. When
//! stdin closes they end early and report what there is. The window is in wall-clock time, so that several
//! processes and the server's log are cut at the same moments.
//!
//! Scenarios:
//! - `uniform`: every bot wanders around a place of its own.
//! - `hotspot`: all in one interest cell; when the window ends they run to
//!   places of their own, and a second window measures how the server recovers.
//! - `churn`: uniform, and each bot leaves and comes back every 10 to 20 s.
//! - `thrash`: every bot paces across a cell border, for the hysteresis of the
//!   interest anchor.

mod report;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use game_client_net::prediction::Prediction;
use game_client_net::SpacetimeNetClient;
use game_shared::collision::{manifest_hash, ChunkStore};
use game_shared::motion::MOVE_DT;
use game_shared::net::protocol::{ClientInput, ModuleAddr};
use game_shared::net::traits::{DisconnectReason, NetClient, NetEvent};

use report::{input_slots, Report, Window, INPUT_INTERVAL};

/// What one thread serves at 20 Hz when all bots see each other.
const BOTS_PER_THREAD: usize = 5;

const STRIKE: u16 = 1;
const NOVA: u16 = 3;

/// Bots live in the square of ±this around the origin, inside the greybox.
const EXTENT: f32 = 200.0;
/// How far a wandering bot strays from its place.
const STRAY: f32 = 20.0;
/// In the middle of an interest cell. Bots start this close to it, so that
/// with [`STRAY`] they stay in the cell and each one is near all others.
const HOTSPOT: [f32; 2] = [32.0, 32.0];
const HOTSPOT_SPREAD: f32 = 10.0;
/// An interest cell ends here; `thrash` paces this far to each side.
const BORDER: f32 = 64.0;
const PACE: f32 = 6.0;
/// A bot that is this close to where it was put has arrived there.
const ARRIVED: f32 = 2.0;

const COLLISION: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/collision/greybox"
);

/// An answer to a ping counts until the client sends the next one.
const LAST_ANSWERS: Duration = Duration::from_secs(3);
const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scenario {
    Uniform,
    Hotspot,
    Churn,
    Thrash,
}

struct Args {
    scenario: Scenario,
    bots: u64,
    /// The number of the first bot. No two processes of a run share numbers:
    /// a bot's login, place and habits come from it.
    first: u64,
    addr: ModuleAddr,
    /// The measured window.
    from: Instant,
    to: Instant,
    /// A second one, after the hotspot was told to disperse at `to`.
    recovery: Option<(Instant, Instant)>,
    /// What the bots predict on, and the hash that the server's must have.
    collision: Arc<ChunkStore>,
    collision_hash: u64,
}

/// The cooked greybox, and the hash of its manifest.
fn load_collision() -> Result<(Arc<ChunkStore>, u64), String> {
    let fail = |e: std::io::Error| format!("{COLLISION}: {e}");
    let manifest = std::fs::read(format!("{COLLISION}/manifest.ron")).map_err(fail)?;
    let mut store = ChunkStore::new();
    for entry in std::fs::read_dir(COLLISION).map_err(fail)? {
        let path = entry.map_err(fail)?.path();
        if path.extension().is_some_and(|e| e == "ccol") {
            let bytes = std::fs::read(&path).map_err(fail)?;
            let inserted = store.insert_chunk(&bytes);
            inserted.map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok((Arc::new(store), manifest_hash(&manifest)))
}

fn parse_args() -> Result<Args, String> {
    let mut values = std::collections::HashMap::new();
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(format!("{flag} needs a value"))?;
        values.insert(flag, value);
    }
    let mut take = |flag: &str| values.remove(flag).ok_or(format!("{flag} is missing"));
    let number = |text: String| {
        text.parse::<u64>()
            .map_err(|_| format!("'{text}' is no number"))
    };
    let scenario = match take("--scenario")?.as_str() {
        "uniform" => Scenario::Uniform,
        "hotspot" => Scenario::Hotspot,
        "churn" => Scenario::Churn,
        "thrash" => Scenario::Thrash,
        other => return Err(format!("no scenario is called '{other}'")),
    };
    // From wall-clock time once; everything after is on a clock that no time
    // server can turn.
    let (now, unix) = (Instant::now(), Duration::from_micros(unix_micros()));
    let mut moment = |flag: &str| {
        let at = Duration::from_millis(number(take(flag)?)?);
        let ahead = at.checked_sub(unix).ok_or(format!("{flag} is over"))?;
        Ok::<_, String>(now + ahead)
    };
    let (from, to) = (moment("--from")?, moment("--to")?);
    let recovery = match scenario {
        Scenario::Hotspot => Some((moment("--recovery-from")?, moment("--recovery-to")?)),
        _ => None,
    };
    let (collision, collision_hash) = load_collision()?;
    let args = Args {
        scenario,
        bots: number(take("--bots")?)?,
        first: number(take("--first")?)?,
        addr: ModuleAddr {
            host: take("--host")?,
            module: take("--module")?,
        },
        from,
        to,
        recovery,
        collision,
        collision_hash,
    };
    match values.keys().next() {
        Some(unknown) => Err(format!("unknown argument '{unknown}'")),
        None => Ok(args),
    }
}

/// The server stamps its rows with the same clock: both are on one machine.
fn unix_micros() -> u64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.unwrap_or_default().as_micros() as u64
}

/// The measured windows, as they fill.
struct Windows {
    main: (Instant, Instant, Window),
    recovery: Option<(Instant, Instant, Window)>,
}

impl Windows {
    fn new(args: &Args) -> Self {
        let recovery = args.recovery;
        Self {
            main: (args.from, args.to, Window::default()),
            recovery: recovery.map(|(from, to)| (from, to, Window::default())),
        }
    }

    fn end(&self) -> Instant {
        self.recovery.as_ref().unwrap_or(&self.main).1
    }

    /// The window that something which happened then belongs to.
    fn at(&mut self, moment: Instant) -> Option<&mut Window> {
        std::iter::once(&mut self.main)
            .chain(&mut self.recovery)
            .find(|(from, to, _)| (*from..*to).contains(&moment))
            .map(|(_, _, window)| window)
    }
}

/// splitmix64: every run has the same bots.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        let unit = (self.next() >> 40) as f32 / (1u64 << 24) as f32;
        lo + (hi - lo) * unit
    }

    fn seconds(&mut self, lo: f32, hi: f32) -> Duration {
        Duration::from_secs_f32(self.range(lo, hi))
    }
}

struct Bot {
    client: SpacetimeNetClient,
    rng: Rng,
    events: Vec<NetEvent>,
    prediction: Prediction,
    /// Reused for the inputs of one step, of which there is one.
    outgoing: Vec<ClientInput>,
    /// The last input sent.
    seq: u32,
    /// Answers to the inputs after this one show how good the prediction is.
    /// `None` until the bot has arrived where it was put: the client does not
    /// know of the way there.
    compare_after: Option<u32>,
    // The own row, from the server's acks.
    epoch: u32,
    pos: [f32; 3],
    alive: bool,
    in_world: bool,
    /// Where it was put since it last appeared in the world.
    placed: Option<[f32; 2]>,
    /// Where it lives; for `hotspot`, where it goes when all disperse.
    home: [f32; 2],
    /// Its place at the hotspot.
    spot: [f32; 2],
    heading: f32,
    next_heading: Instant,
    /// When the next input is due; `None` while it has nothing to send.
    next_input: Option<Instant>,
    next_cast: Instant,
    next_sample: Instant,
    /// Another player who is alive.
    target: Option<u64>,
    /// `churn`: when it leaves or comes back.
    next_flip: Instant,
    connected: bool,
    /// The ping without an answer.
    open_ping: Option<Instant>,
    pings_sent: u64,
    /// The interest anchor's moves until the last sample, those before the
    /// current stretch of [`report::SWAP_WINDOW`], and which stretch that is.
    swaps: (u32, u32, u64),
    unexpected_disconnects: u64,
}

impl Bot {
    fn new(number: u64, args: &Args, now: Instant) -> Self {
        let mut rng = Rng(0x5eed ^ (number << 8));
        let mut scatter = |center: f32, spread: f32| rng.range(center - spread, center + spread);
        let home = [scatter(0.0, EXTENT), scatter(0.0, EXTENT)];
        let spot = HOTSPOT.map(|center| scatter(center, HOTSPOT_SPREAD));
        let mut client = SpacetimeNetClient::new().without_world_events();
        client.set_net_id(format!("bot-{number}"));
        client.set_expected_collision_hash(args.collision_hash);
        client.connect(&args.addr);
        // Bots must not all act in the same moment.
        let stagger = |interval: Duration| now + interval.mul_f32(number as f32 * 0.618 % 1.0);
        Self {
            client,
            heading: rng.range(0.0, std::f32::consts::TAU),
            next_flip: now + rng.seconds(10.0, 20.0),
            rng,
            events: Vec::new(),
            prediction: Prediction::new(Some(args.collision.clone())),
            outgoing: Vec::new(),
            seq: 0,
            compare_after: None,
            epoch: 0,
            pos: [0.0; 3],
            alive: true,
            in_world: false,
            placed: None,
            home,
            spot,
            next_heading: now,
            next_input: None,
            next_cast: stagger(Duration::from_secs(6)),
            next_sample: stagger(SAMPLE_INTERVAL),
            target: None,
            connected: true,
            open_ping: None,
            pings_sent: 0,
            swaps: (0, 0, 0),
            unexpected_disconnects: 0,
        }
    }

    fn step(&mut self, args: &Args, windows: &mut Windows) {
        let now = Instant::now();
        // Queued first, so that the poll sends it.
        let due = self.queue_input(now, args, windows);
        let sent = self.client.inputs_sent();
        self.poll(windows);
        if let Some(due) = due {
            let late = match self.client.inputs_sent() > sent {
                true => due.elapsed(),
                false => Duration::MAX,
            };
            if let Some(window) = windows.at(due) {
                window.input(late);
            }
        }
        if args.scenario == Scenario::Churn && now >= self.next_flip {
            self.flip(now, args);
        }
        if now >= self.next_sample {
            self.next_sample += SAMPLE_INTERVAL;
            self.sample(now, args, windows);
        }
        if !self.in_world {
            return;
        }
        if self.placed.is_none() {
            // Dropped from above the terrain.
            let place = self.place(now, args);
            self.client.dev_teleport([place[0], place[1], 30.0]);
            self.placed = Some(place);
        }
        if now >= self.next_cast && self.alive {
            self.next_cast = now + self.rng.seconds(3.0, 6.0);
            match self.target {
                Some(target) => self.client.cast_ability(STRIKE, target),
                None => self.client.cast_ability(NOVA, 0),
            }
        }
    }

    /// Queues the input that is due and returns when it was. Slots that went
    /// by without one are missed.
    fn queue_input(&mut self, now: Instant, args: &Args, windows: &mut Windows) -> Option<Instant> {
        if !(self.in_world && self.placed.is_some() && self.alive) {
            self.next_input = None;
            return None;
        }
        let first = *self.next_input.get_or_insert(now);
        let (skipped, due, next) = input_slots(first, now)?;
        self.next_input = Some(next);
        for slot in 0..skipped {
            if let Some(window) = windows.at(first + INPUT_INTERVAL * slot) {
                window.input(Duration::MAX);
            }
        }
        let (dir, sprint) = self.steer(now, args);
        let yaw = dir[1].atan2(dir[0]);
        self.prediction
            .update(MOVE_DT, dir, yaw, sprint, false, &mut self.outgoing);
        for input in self.outgoing.drain(..) {
            self.seq = input.seq;
            self.client.send_input(&input);
        }
        self.client.set_interest_hint([self.pos[0], self.pos[1]]);
        Some(due)
    }

    fn poll(&mut self, windows: &mut Windows) {
        let mut events = std::mem::take(&mut self.events);
        self.client.poll(&mut events);
        let now = Instant::now();
        if self.client.pings_sent() != self.pings_sent {
            self.pings_sent = self.client.pings_sent();
            let unanswered = self.open_ping.replace(now);
            Self::lose(unanswered, windows);
        }
        for event in events.drain(..) {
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
                    let check = self
                        .prediction
                        .on_ack(epoch, seq, pos, vel, yaw, grounded, alive);
                    // It came into the world, or came back to life at the
                    // spawn point.
                    if epoch != self.epoch {
                        self.epoch = epoch;
                        self.seq = 0;
                        self.placed = None;
                        self.compare_after = None;
                    }
                    if let Some(after) = self.compare_after {
                        let check = check.filter(|_| seq > after);
                        if let (Some(check), Some(window)) = (check, windows.at(now)) {
                            window.ack(check);
                        }
                    } else if self
                        .placed
                        .is_some_and(|[x, y]| (pos[0] - x).hypot(pos[1] - y) < ARRIVED)
                    {
                        self.compare_after = Some(self.seq);
                    }
                    self.pos = pos;
                    self.alive = alive;
                    self.in_world = true;
                }
                NetEvent::ClockSample(sample) => {
                    let window = self.open_ping.take().and_then(|sent| windows.at(sent));
                    if let Some(window) = window {
                        window.round_trip(sample.rtt_us);
                    }
                }
                NetEvent::Disconnected(reason) => {
                    self.in_world = false;
                    if !matches!(reason, DisconnectReason::UserRequested) {
                        self.unexpected_disconnects += 1;
                        eprintln!("unexpected disconnect: {reason:?}");
                        Self::lose(self.open_ping.take(), windows);
                    }
                }
                _ => {}
            }
        }
        self.events = events;
    }

    fn lose(ping: Option<Instant>, windows: &mut Windows) {
        if let Some(window) = ping.and_then(|sent| windows.at(sent)) {
            window.pings_lost += 1;
        }
    }

    /// `churn`: leaves, or comes back.
    fn flip(&mut self, now: Instant, args: &Args) {
        if self.connected {
            self.client.disconnect();
            self.in_world = false;
            // It did not wait for the answer.
            self.open_ping = None;
            self.next_flip = now + self.rng.seconds(1.0, 3.0);
        } else {
            self.client.connect(&args.addr);
            self.next_flip = now + self.rng.seconds(10.0, 20.0);
        }
        self.connected = !self.connected;
    }

    /// What the client knows of the other players, and how often its interest
    /// moved.
    fn sample(&mut self, now: Instant, args: &Args, windows: &mut Windows) {
        let players = self.client.online_players();
        self.target = players.iter().find(|p| p.alive).map(|p| p.entity_id);
        let swaps = self.client.interest_swap_count();
        let Some(window) = windows.at(now) else {
            self.swaps = (swaps, swaps, 0);
            return;
        };
        let stretch = (now - args.from).as_secs() / report::SWAP_WINDOW.as_secs();
        let (last, mut before, of) = self.swaps;
        if stretch != of {
            before = last;
        }
        self.swaps = (swaps, before, stretch);
        window.most_swaps = window.most_swaps.max(swaps - before);
        if !self.connected {
            return;
        }
        let unix = unix_micros();
        let alive = players.iter().filter(|p| p.alive);
        window.players(
            players.len(),
            alive.map(|p| unix.saturating_sub(p.server_time_us)),
        );
    }

    /// Where it belongs now.
    fn place(&self, now: Instant, args: &Args) -> [f32; 2] {
        match args.scenario {
            Scenario::Uniform | Scenario::Churn => self.home,
            Scenario::Hotspot if now < args.to => self.spot,
            Scenario::Hotspot => self.home,
            Scenario::Thrash => [BORDER, self.home[1]],
        }
    }

    /// The direction it walks in, and whether it runs.
    fn steer(&mut self, now: Instant, args: &Args) -> ([f32; 2], bool) {
        let place = self.place(now, args);
        let to_place = [place[0] - self.pos[0], place[1] - self.pos[1]];
        let mut sprint = false;
        if args.scenario == Scenario::Thrash {
            if to_place[0].abs() > PACE {
                self.heading = 0f32.atan2(to_place[0]);
            }
        } else if to_place[0].hypot(to_place[1]) > STRAY {
            self.heading = to_place[1].atan2(to_place[0]);
            sprint = args.scenario == Scenario::Hotspot && now >= args.to;
        } else if now >= self.next_heading {
            self.heading += self.rng.range(-1.2, 1.2);
            self.next_heading = now + self.rng.seconds(2.0, 4.0);
        }
        ([self.heading.cos(), self.heading.sin()], sprint)
    }
}

fn play(args: &Args, numbers: std::ops::Range<u64>, stop: &AtomicBool) -> Report {
    let mut windows = Windows::new(args);
    let now = Instant::now();
    let mut bots: Vec<Bot> = numbers.map(|n| Bot::new(n, args, now)).collect();
    let end = windows.end() + LAST_ANSWERS;
    while Instant::now() < end && !stop.load(Ordering::Relaxed) {
        for bot in &mut bots {
            bot.step(args, &mut windows);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    for bot in &mut bots {
        bot.client.disconnect();
    }
    Report {
        main: windows.main.2,
        recovery: windows.recovery.map(|(_, _, window)| window),
        unexpected_disconnects: bots.iter().map(|bot| bot.unexpected_disconnects).sum(),
    }
}

fn main() -> Result<(), String> {
    // By default a panic ends its thread only, and the others would measure
    // a scenario with too few bots to the end.
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        print(panic);
        std::process::exit(101);
    }));
    let args = parse_args()?;
    let end = args.first + args.bots;
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    // Never joined: in most runs it waits to the end.
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        stopping.store(true, Ordering::Relaxed);
    });
    std::thread::scope(|scope| {
        let threads: Vec<_> = (args.first..end)
            .step_by(BOTS_PER_THREAD)
            .map(|first| {
                let numbers = first..end.min(first + BOTS_PER_THREAD as u64);
                let (args, stop) = (&args, &stop);
                scope.spawn(move || play(args, numbers, stop))
            })
            .collect();
        for thread in threads {
            let report = thread.join().map_err(|_| "a thread of bots panicked")?;
            let line = serde_json::to_string(&report).map_err(|e| e.to_string())?;
            println!("{line}");
        }
        Ok(())
    })
}
