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
//! - `seam`: all in two interest cells on both sides of the border of two zones, so that
//!   each one is near all others all the time.
//! - `seams`: each bot walks along a border of its zone, away from the corner where four
//!   meet and back, so that it opens and closes its looks into the two far ones. Each time
//!   it turns it goes on to the other side of the border, and is handed over on the way.
//!
//! The databases of several zones are given in the order of their bots: the first bot
//! plays in the first one. It logs in where every player starts, and is handed over. In those two nobody casts, so nobody dies and comes back
//! somewhere else.

mod report;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use game_client_net::prediction::Prediction;
use game_client_net::SpacetimeNetClient;
use game_shared::collision::cooked::CookedWorld;
use game_shared::collision::ChunkStore;
use game_shared::motion::MOVE_DT;
use game_shared::net::protocol::{ActorId, ClientInput, EntityState, ModuleAddr, Target};
use game_shared::net::schema::WORLD_COLLISION;
use game_shared::net::traits::{DisconnectReason, NeighbourEvent, NetClient, NetEvent};

use report::{input_slots, Crossings, Presence, Report, Window, INPUT_INTERVAL};

/// What one thread serves at 20 Hz when all bots see each other.
const BOTS_PER_THREAD: usize = 5;

const STRIKE: u16 = 1;
const FIREBOLT: u16 = 2;
const NOVA: u16 = 3;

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

/// Of `seam`: the middle of the cell beside the border of the first two zones that is
/// farthest from the other two, and how far from it a bot has its place. With [`STRAY`] it
/// stays where everybody else is near, and no zone but those two.
const SEAM: [f32; 2] = [32.0, 224.0];
const SEAM_SPREAD: f32 = 8.0;
/// Of `seams`: how far from the corner a bot walks. The two far zones open and close
/// between these.
const ARM: (f32, f32) = (16.0, 210.0);

/// Of `fight`: the two sides stand in two rows along that border, so far from it and up to so
/// far from the middle. They come from the second distance: nearer to it somebody on the wrong
/// side would stay in the other zone.
const ROW: (f32, f32) = (0.8, 24.0);
const BEHIND: f32 = 8.0;
/// Nobody stands still in a fight, and a client that does sends nothing: so far to either side.
const SIDESTEP: f32 = 1.0;
/// But for a Firebolt, which a step would end: from so long before its cast, until after it.
const STOPS: Duration = Duration::from_millis(300);
const CASTS: Duration = Duration::from_millis(1800);
/// What a bot of `fight` casts, in turn. The mana comes back as fast as these cost it.
const ROUND: [u16; 3] = [STRIKE, FIREBOLT, NOVA];

/// On which side of the origin the zones of the greybox lie.
fn side(zone: usize) -> [f32; 2] {
    [[1.0, 1.0], [-1.0, 1.0], [1.0, -1.0], [-1.0, -1.0]][zone % 4]
}

/// That far from the corner and from the border. Every second bot of a zone walks along
/// its border in x.
fn on_arm(zone: usize, number: u64, [along, beside]: [f32; 2]) -> [f32; 2] {
    let [x, y] = side(zone);
    match number / 4 % 2 {
        0 => [along * x, beside * y],
        _ => [beside * x, along * y],
    }
}

const CONTENT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content");

/// An answer to a ping counts until the client sends the next one.
const LAST_ANSWERS: Duration = Duration::from_secs(3);
const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
/// How often a bot of `seam` looks who is there.
const LOOK_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scenario {
    Uniform,
    Hotspot,
    Churn,
    Thrash,
    Seam,
    Seams,
    Fight,
}

struct Args {
    scenario: Scenario,
    bots: u64,
    /// The number of the first bot. No two processes of a run share numbers:
    /// a bot's login, place and habits come from it.
    first: u64,
    /// Of the zones, by their numbers. One without zones.
    addrs: Vec<ModuleAddr>,
    /// Bots live in the square of ±this around the origin.
    extent: f32,
    /// The measured window.
    from: Instant,
    to: Instant,
    /// A second one, after the hotspot was told to disperse at `to`.
    recovery: Option<(Instant, Instant)>,
    /// What the bots predict on, and the hash that the server's must have.
    collision: Arc<ChunkStore>,
    collision_hash: u64,
}

/// The cooked greybox, and its hash.
fn load_collision() -> Result<(Arc<ChunkStore>, u64), String> {
    let world = CookedWorld::read(&Path::new(CONTENT).join(WORLD_COLLISION))?;
    Ok((Arc::new(world.store()?), world.hash))
}

fn parse_args() -> Result<Args, String> {
    let mut values = HashMap::new();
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
        "seam" => Scenario::Seam,
        "seams" => Scenario::Seams,
        "fight" => Scenario::Fight,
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
        addrs: {
            let (host, modules) = (take("--host")?, take("--module")?);
            let addr = |module: &str| ModuleAddr {
                host: host.clone(),
                module: module.to_string(),
            };
            modules.split(',').map(addr).collect()
        },
        extent: take("--extent")?
            .parse()
            .map_err(|e| format!("--extent: {e}"))?,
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

/// Everybody whom some bot of this process has seen before the window began, and those
/// bots, with the zone that each is in.
type Known = Mutex<HashMap<ActorId, u32>>;

/// How old the state of a player is.
fn age(unix: u64, p: &EntityState) -> Duration {
    Duration::from_micros(unix.saturating_sub(p.server_time_us))
}

struct Bot {
    number: u64,
    /// The place in the list of the zone that it lives in. Where it is now: `playing_in`.
    zone: usize,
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
    crossings: Crossings,
    /// How many of them have begun.
    handoffs: u32,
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
    casts: usize,
    stands_until: Instant,
    next_sample: Instant,
    /// Another player who is alive.
    target: Option<Target>,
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
    neighbours_lost: u64,
    /// `seam`: who is there.
    presence: Presence<ActorId>,
    next_look: Instant,
    /// `seams`: away from the corner, on the other side of the border than it began on, and
    /// where it last was when it came on.
    outward: bool,
    across: bool,
    progress: ([f32; 2], Instant),
}

impl Bot {
    fn new(number: u64, args: &Args, now: Instant) -> Self {
        let mut rng = Rng(0x5eed ^ (number << 8));
        let mut scatter = |center: f32, spread: f32| rng.range(center - spread, center + spread);
        let home = [scatter(0.0, args.extent), scatter(0.0, args.extent)];
        let spot = HOTSPOT.map(|center| scatter(center, HOTSPOT_SPREAD));
        let zone = number as usize % args.addrs.len();
        let home = match args.scenario {
            Scenario::Seam => {
                let place = SEAM.map(|center| scatter(center, SEAM_SPREAD));
                [place[0] * side(zone)[0], place[1]]
            }
            Scenario::Fight => [ROW.0 * side(zone)[0], scatter(SEAM[1], ROW.1)],
            // How far it is on its way, and how far beside the border.
            Scenario::Seams => {
                let (near, far) = ARM;
                [
                    scatter((near + far) / 2.0, (far - near) / 2.0),
                    scatter(8.0, 4.0),
                ]
            }
            _ => home,
        };
        let mut client = SpacetimeNetClient::new().without_world_events();
        let name = format!("bot-{number}");
        if args.addrs.len() > 1 {
            // The first is the start zone, which has the name.
            client.set_world(args.addrs[0].module.clone());
        }
        client.set_net_id(name);
        client.set_expected_collision_hash(args.collision_hash);
        client.connect(&args.addrs[0]);
        // Drawn only there: the bots of the other scenarios stay the same ones.
        let outward = args.scenario == Scenario::Seams && rng.next().is_multiple_of(2);
        // Bots must not all act in the same moment.
        let stagger = |interval: Duration| now + interval.mul_f32(number as f32 * 0.618 % 1.0);
        Self {
            number,
            zone,
            client,
            heading: rng.range(0.0, std::f32::consts::TAU),
            next_flip: now + rng.seconds(10.0, 20.0),
            rng,
            events: Vec::new(),
            prediction: Prediction::new(args.collision.clone()),
            outgoing: Vec::new(),
            seq: 0,
            compare_after: None,
            crossings: Crossings::default(),
            handoffs: 0,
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
            casts: number as usize,
            stands_until: now,
            next_sample: stagger(SAMPLE_INTERVAL),
            target: None,
            connected: true,
            open_ping: None,
            pings_sent: 0,
            swaps: (0, 0, 0),
            unexpected_disconnects: 0,
            neighbours_lost: 0,
            presence: Presence::default(),
            next_look: stagger(LOOK_INTERVAL),
            outward,
            across: false,
            progress: ([0.0; 2], now),
        }
    }

    /// The number of the zone that has it now.
    fn playing_in(&self) -> u32 {
        self.client.zone_id().unwrap_or(self.zone as u32)
    }

    fn step(&mut self, args: &Args, windows: &mut Windows, known: &Known) {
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
        if args.scenario == Scenario::Seam && now >= self.next_look {
            self.next_look = now + LOOK_INTERVAL;
            self.look(now, args, windows, known);
        }
        if !self.in_world {
            return;
        }
        if self.placed.is_none() {
            // Dropped from above the terrain.
            let place = self.place(now, args);
            self.client.dev_go([place[0], place[1], 30.0]);
            self.placed = Some(place);
        }
        let ready = match args.scenario {
            Scenario::Seam | Scenario::Seams => false,
            Scenario::Fight => self.target.is_some() && self.to(self.home) < 2.0 * SIDESTEP,
            _ => true,
        };
        if now >= self.next_cast && self.alive && ready {
            let ability = match (args.scenario, self.target) {
                (Scenario::Fight, _) => ROUND[self.casts % 3],
                (_, Some(_)) => STRIKE,
                (_, None) => NOVA,
            };
            self.casts += 1;
            if ability == FIREBOLT {
                self.stands_until = now + CASTS;
            }
            self.next_cast = match args.scenario {
                Scenario::Fight => now + self.rng.seconds(4.5, 5.5),
                _ => now + self.rng.seconds(3.0, 6.0),
            };
            self.client.cast_ability(ability, self.target);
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
        let (dir, sprint) = match self.client.dev_goes() {
            true => ([0.0, 0.0], false),
            false => self.steer(now, args),
        };
        let yaw = dir[1].atan2(dir[0]);
        self.prediction
            .update(MOVE_DT, dir, yaw, sprint, false, &mut self.outgoing);
        // Who stands still has nothing to say.
        let due = (!self.outgoing.is_empty()).then_some(due);
        for input in self.outgoing.drain(..) {
            self.seq = input.seq;
            self.client.send_input(&input);
        }
        self.client.set_interest_hint([self.pos[0], self.pos[1]]);
        due
    }

    fn poll(&mut self, windows: &mut Windows) {
        let mut events = std::mem::take(&mut self.events);
        self.client.poll(&mut events);
        self.prediction.set_walls(self.client.walls());
        let (now, own) = (Instant::now(), self.playing_in());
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
                        if let Some(check) = check {
                            self.crossings.check(now, check);
                            if let Some(window) = windows.at(now) {
                                window.ack(check);
                            }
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
                NetEvent::ClockSample(sample) if Some(sample.zone_id) == self.client.zone_id() => {
                    let window = self.open_ping.take().and_then(|sent| windows.at(sent));
                    if let Some(window) = window {
                        window.round_trip(sample.zone_id, sample.rtt_us);
                    }
                }
                NetEvent::Neighbour { zone_id, what } => match what {
                    NeighbourEvent::Opened(after) => {
                        if let Some(window) = windows.at(now) {
                            window.opened((own, zone_id), after);
                        }
                    }
                    NeighbourEvent::Closed => {
                        if let Some(window) = windows.at(now) {
                            window.closed((own, zone_id));
                        }
                    }
                    NeighbourEvent::Lost(why) => {
                        self.neighbours_lost += 1;
                        eprintln!("no sight of zone {zone_id}: {why}");
                    }
                },
                // The answer to an open ping counts for nobody: that zone is no longer its own.
                NetEvent::ZoneChanged(_) => self.open_ping = None,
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
        // Also after one that was rolled back.
        let handoffs = self.client.take_over_count();
        if handoffs != self.handoffs {
            self.handoffs = handoffs;
            self.crossings.handed_over(now);
        }
        while let Some((at, off)) = self.crossings.measured(now) {
            if let Some(window) = windows.at(at) {
                window.crossing(off);
            }
        }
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
            self.client.connect(&args.addrs[0]);
            self.next_flip = now + self.rng.seconds(10.0, 20.0);
        }
        self.connected = !self.connected;
    }

    /// What the client knows of the other players, and how often its interest
    /// moved.
    fn sample(&mut self, now: Instant, args: &Args, windows: &mut Windows) {
        let players = self.client.online_players();
        let mut alive = players.iter().filter(|p| p.alive);
        let alive = match args.scenario {
            Scenario::Fight => {
                let own = self.playing_in();
                let beyond = alive.filter(|p| p.row.zone_id != own);
                beyond.min_by(|a, b| {
                    let [a, b] = [a, b].map(|p| self.to([p.pos[0], p.pos[1]]));
                    a.total_cmp(&b)
                })
            }
            _ => alive.next(),
        };
        self.target = alive.map(|p| Target::of_row(p.actor, p.row));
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
        // `seam` counts them in each look.
        if args.scenario == Scenario::Seams {
            let own = self.playing_in();
            for p in players.iter().filter(|p| p.row.zone_id != own) {
                window.beyond((own, p.row.zone_id), age(unix, p));
            }
        }
    }

    /// Who is there, of all whom this process knows.
    fn look(&mut self, now: Instant, args: &Args, windows: &mut Windows, known: &Known) {
        let players = self.client.online_players();
        let there: Vec<_> = players.iter().map(|p| p.actor).collect();
        let (me, own) = (self.client.actor(), self.playing_in());
        let known = {
            let mut known = known.lock().expect("no thread panics and goes on");
            // Whom nobody has seen by then is missing in the report.
            if now < args.from {
                known.extend(players.iter().map(|p| (p.actor, p.row.zone_id)));
                known.extend(me.map(|me| (me, own)));
            }
            known.clone()
        };
        let Some(window) = windows.at(now) else {
            return;
        };
        let others = known.keys().copied().filter(|who| Some(*who) != me);
        let look = self.presence.look(others, &there, args.from, now);
        window.longest_gap = window.longest_gap.max(look.longest.as_millis() as u64);
        window.twice += look.twice;
        let unix = unix_micros();
        let ages = players.iter().map(|p| (p.row.zone_id, age(unix, p)));
        let missing = look.missing.iter().map(|(who, gap)| (known[who], *gap));
        for (zone, age) in ages.chain(missing).filter(|(zone, _)| *zone != own) {
            window.beyond((own, zone), age);
        }
    }

    /// How far it is to there.
    fn to(&self, [x, y]: [f32; 2]) -> f32 {
        (x - self.pos[0]).hypot(y - self.pos[1])
    }

    /// Where it belongs now.
    fn place(&self, now: Instant, args: &Args) -> [f32; 2] {
        match args.scenario {
            Scenario::Uniform | Scenario::Churn | Scenario::Seam => self.home,
            Scenario::Seams if self.placed.is_none() => on_arm(self.zone, self.number, self.home),
            Scenario::Seams => {
                let end = if self.outward { ARM.1 } else { ARM.0 };
                let side = if self.across { -1.0 } else { 1.0 };
                on_arm(self.zone, self.number, [end, side * self.home[1]])
            }
            Scenario::Fight if self.placed.is_none() => [BEHIND * side(self.zone)[0], self.home[1]],
            Scenario::Fight => self.home,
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
        if args.scenario == Scenario::Seams {
            if self.to(self.progress.0) > 2.0 {
                self.progress = ([self.pos[0], self.pos[1]], now);
            }
            // At the end, or something is in the way.
            let stuck = now.duration_since(self.progress.1) > Duration::from_secs(3);
            if self.to(place) < ARRIVED || stuck {
                self.outward = !self.outward;
                self.across = !self.across;
                self.progress.1 = now;
            }
            self.heading = to_place[1].atan2(to_place[0]);
        } else if args.scenario == Scenario::Fight {
            let stops = ROUND[self.casts % 3] == FIREBOLT && now + STOPS >= self.next_cast;
            if self.to(place) < 2.0 * SIDESTEP && (stops || now < self.stands_until) {
                return ([0.0, 0.0], false);
            }
            let side = if self.outward { SIDESTEP } else { -SIDESTEP };
            if self.to([place[0], place[1] + side]) < SIDESTEP / 2.0 {
                self.outward = !self.outward;
            }
            self.heading = (to_place[1] + side).atan2(to_place[0]);
        } else if args.scenario == Scenario::Thrash {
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

fn play(args: &Args, numbers: std::ops::Range<u64>, stop: &AtomicBool, known: &Known) -> Report {
    let mut windows = Windows::new(args);
    let now = Instant::now();
    let mut bots: Vec<Bot> = numbers.map(|n| Bot::new(n, args, now)).collect();
    let end = windows.end() + LAST_ANSWERS;
    while Instant::now() < end && !stop.load(Ordering::Relaxed) {
        for bot in &mut bots {
            bot.step(args, &mut windows, known);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    for bot in &mut bots {
        bot.client.disconnect();
        let gap = bot.presence.at_the_end(args.to).as_millis() as u64;
        let longest = &mut windows.main.2.longest_gap;
        *longest = gap.max(*longest);
    }
    Report {
        main: windows.main.2,
        recovery: windows.recovery.map(|(_, _, window)| window),
        unexpected_disconnects: bots.iter().map(|bot| bot.unexpected_disconnects).sum(),
        neighbours_lost: bots.iter().map(|bot| bot.neighbours_lost).sum(),
        known: known.lock().map_or(0, |known| known.len()) as u64,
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
    let known = Known::default();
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
                let (args, stop, known) = (&args, &stop, &known);
                scope.spawn(move || play(args, numbers, stop, known))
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
