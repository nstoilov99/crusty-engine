//! `cargo xtask server-gate`: how many players one server database holds.
//!
//! Every scenario is a crowd of bots (`tools/net_bots`) against a fresh server
//! with players who are offline in it. The bars it has to hold are defined here;
//! docs/roadmap/COMPLETED.md, M13.4, records the run that decided on 250
//! players. Server and bots share the machine, and so one clock: the command
//! picks a time window, and the bots' counts, the ticks in the module's log and
//! the CPU times are all cut to it.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::at;
use crate::handoffs::{HANDOFF_MS, Zones, percentile, settled, times};
use crate::process::{stop, wait};
use crate::project::{build_tool, nearest_rank, root, target_dir, write_json};
use crate::spacetime::{Asker, Server, check_cli};
use crate::world::{Database, Division, Filler};

const USAGE: &str = "usage: cargo xtask server-gate [--runs <n>] [--minutes <n>] \
                     [--offline <players>] [--soak] [uniform-<bots> | hotspot-<bots> | \
                     churn-<bots> | thrash-<bots> | seam-<bots> | seams-<bots> | fight-<bots> …]";

/// What the gate asks for. Anything less is a look and no gate.
const SCENARIOS: [&str; 4] = ["uniform-250", "hotspot-250", "churn-100", "thrash-50"];
const RUNS: u32 = 3;
const MINUTES: u64 = 10;
const OFFLINE: u32 = 2000;
const SOAK_MINUTES: u64 = 30;

const WARM_UP: Duration = Duration::from_secs(60);
/// A hotspot has a second window: one minute, from 20 s after the bots were
/// told to disperse.
const RECOVERY_AFTER: Duration = Duration::from_secs(20);
const RECOVERY: Duration = Duration::from_secs(60);
/// A server that cannot send as fast as it has to keeps the rest in memory, and
/// has taken 13 GiB a minute. The run ends here, before the machine does.
const MEMORY_LIMIT: u64 = 16 << 30;
/// A dead socket ends a process of bots; this many go with it.
const BOTS_PER_PROCESS: u32 = 50;
/// Bots and offline players are spread over the square of ±this around the
/// origin, inside the greybox.
const EXTENT: f32 = 200.0;
/// `seams`: how often a bot has to open the link to a zone that it comes near to and leaves
/// again, in a minute. On its way it does so about 0.6 times; without it the run would say
/// nothing about that.
const OPENED_PER_MINUTE: f64 = 0.3;
/// `seams`: no player's prediction may be further off around a handoff.
const HANDOFF_OFF_M: f64 = 0.5;
/// Not `cargo xtask host`'s, and always the same one: a run that was killed
/// leaves its server behind, and the next run ends it.
const PORT: u16 = 3190;
const DATABASE: &str = "server-gate";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Uniform,
    Hotspot,
    Churn,
    Thrash,
    /// Around the border of two zones.
    Seam,
    /// Along the borders of four.
    Seams,
    /// Over the border of two zones.
    Fight,
}

impl Kind {
    /// The bots play in this many of the zones, from the first on. 0: the world is one.
    fn zones(self) -> usize {
        match self {
            Self::Seam | Self::Fight => 2,
            Self::Seams => 4,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Scenario {
    kind: Kind,
    bots: u32,
    /// Measured, after the warm-up.
    minutes: u64,
    /// Also has a bar on the memory.
    soak: bool,
}

#[derive(Debug, PartialEq)]
struct Args {
    runs: u32,
    minutes: u64,
    offline: u32,
    soak: bool,
    scenarios: Vec<String>,
}

impl Args {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut parsed = Self {
            runs: 1,
            minutes: MINUTES,
            offline: OFFLINE,
            soak: false,
            scenarios: Vec::new(),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut number = |least: u32| {
                let value = args.next().and_then(|value| value.parse::<u32>().ok());
                value
                    .filter(|value| *value >= least)
                    .ok_or(format!("{arg} needs a number from {least}\n{USAGE}"))
            };
            match arg.as_str() {
                "--runs" => parsed.runs = number(1)?,
                "--minutes" => parsed.minutes = number(1)?.into(),
                "--offline" => parsed.offline = number(0)?,
                "--soak" => parsed.soak = true,
                name => {
                    scenario(name, 1)?;
                    parsed.scenarios.push(name.to_string());
                }
            }
        }
        // `--soak` alone is the soak alone.
        if parsed.scenarios.is_empty() && !(parsed.soak && parsed.runs == 1) {
            parsed.scenarios = SCENARIOS.map(String::from).to_vec();
        }
        Ok(parsed)
    }

    /// Whether this is what M13.4 decides on, and not a shorter look.
    fn is_the_gate(&self) -> bool {
        self.runs >= RUNS
            && self.minutes >= MINUTES
            && self.offline >= OFFLINE
            && self.soak
            && SCENARIOS
                .iter()
                .all(|name| self.scenarios.iter().any(|s| s == name))
    }
}

/// `hotspot-150`.
fn scenario(name: &str, minutes: u64) -> Result<Scenario, String> {
    let wrong = || format!("'{name}' is no scenario\n{USAGE}");
    let (kind, bots) = name.split_once('-').ok_or_else(wrong)?;
    let kind = match kind {
        "uniform" => Kind::Uniform,
        "hotspot" => Kind::Hotspot,
        "churn" => Kind::Churn,
        "thrash" => Kind::Thrash,
        "seam" => Kind::Seam,
        "seams" => Kind::Seams,
        "fight" => Kind::Fight,
        _ => return Err(wrong()),
    };
    let bots = bots.parse().ok().filter(|bots| *bots > 0);
    Ok(Scenario {
        kind,
        bots: bots.ok_or_else(wrong)?,
        minutes,
        soak: false,
    })
}

/// How often each value was seen.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
struct Counts(BTreeMap<u64, u64>);

impl Counts {
    fn len(&self) -> u64 {
        self.0.values().sum()
    }

    fn add(&mut self, other: &Self) {
        for (value, count) in &other.0 {
            *self.0.entry(*value).or_default() += count;
        }
    }

    /// The smallest value that this part of all values does not exceed. `None`
    /// without values: nothing measured is not a zero.
    fn percentile(&self, part: f64) -> Option<u64> {
        let rank = (self.len() as f64 * part).ceil().max(1.0) as u64;
        let mut seen = 0;
        self.0.iter().find_map(|(value, count)| {
            seen += count;
            (seen >= rank).then_some(*value)
        })
    }
}

/// By the zone of the bots and the one that they look into.
type Borders<T> = BTreeMap<u32, BTreeMap<u32, T>>;

fn add_borders<T: Default>(to: &mut Borders<T>, from: &Borders<T>, add: impl Fn(&mut T, &T)) {
    for (own, zones) in from {
        for (zone, value) in zones {
            let of = to.entry(*own).or_default();
            add(of.entry(*zone).or_default(), value);
        }
    }
}

/// `tools/net_bots/src/report.rs` explains the fields.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Window {
    /// In tenths of a millisecond.
    round_trips: Counts,
    pings_lost: u64,
    inputs_due: u64,
    inputs_missed: u64,
    players: Counts,
    staleness: Counts,
    most_swaps: u32,
    acks: u64,
    corrections: Counts,
    acks_off_record: u64,
    crossings: Counts,
    zone_trips: BTreeMap<u32, Counts>,
    beyond: Borders<Counts>,
    longest_gap: u64,
    twice: u64,
    opened: Borders<Counts>,
    closed: Borders<u64>,
}

impl Window {
    fn add(&mut self, other: &Self) {
        self.round_trips.add(&other.round_trips);
        self.pings_lost += other.pings_lost;
        self.inputs_due += other.inputs_due;
        self.inputs_missed += other.inputs_missed;
        self.players.add(&other.players);
        self.staleness.add(&other.staleness);
        self.most_swaps = self.most_swaps.max(other.most_swaps);
        self.acks += other.acks;
        self.corrections.add(&other.corrections);
        self.acks_off_record += other.acks_off_record;
        self.crossings.add(&other.crossings);
        for (zone, trips) in &other.zone_trips {
            self.zone_trips.entry(*zone).or_default().add(trips);
        }
        add_borders(&mut self.beyond, &other.beyond, Counts::add);
        self.longest_gap = self.longest_gap.max(other.longest_gap);
        self.twice += other.twice;
        add_borders(&mut self.opened, &other.opened, Counts::add);
        add_borders(&mut self.closed, &other.closed, |sum, n| *sum += n);
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Report {
    main: Window,
    recovery: Option<Window>,
    unexpected_disconnects: u64,
    neighbours_lost: u64,
    /// Of the process that knew the fewest players when the window began.
    known: Option<u64>,
}

impl Report {
    fn add(&mut self, other: &Self) {
        self.main.add(&other.main);
        if let Some(other) = &other.recovery {
            self.recovery.get_or_insert_default().add(other);
        }
        self.unexpected_disconnects += other.unexpected_disconnects;
        self.neighbours_lost += other.neighbours_lost;
        self.known = self.known.into_iter().chain(other.known).min();
    }
}

/// One run of `move_tick`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tick {
    /// When it ended, in Unix microseconds.
    at: u64,
    ms: f64,
}

/// The ticks of a window.
struct Ticks {
    /// In each minute, per second.
    rates: Vec<f64>,
    /// Sorted.
    ms: Vec<f64>,
}

impl Ticks {
    fn of(ticks: &[Tick], from: Duration, length: Duration) -> Self {
        // A run that was stopped in its first minute has a shorter one.
        let minute = length.min(Duration::from_secs(60));
        let minutes = (length.as_secs() / 60).max(1);
        let from = from.as_micros() as u64;
        let mut counts = vec![0u32; minutes as usize];
        let mut ms = Vec::new();
        for tick in ticks.iter().filter(|tick| tick.at >= from) {
            let number = (tick.at - from) / (minute.as_micros() as u64).max(1);
            if let Some(count) = counts.get_mut(number as usize) {
                *count += 1;
                ms.push(tick.ms);
            }
        }
        ms.sort_by(f64::total_cmp);
        let seconds = minute.as_secs_f64().max(1.0);
        Self {
            rates: counts.iter().map(|n| f64::from(*n) / seconds).collect(),
            ms,
        }
    }

    fn worst_rate(&self) -> f64 {
        self.rates.iter().copied().fold(f64::INFINITY, f64::min)
    }

    fn percentile(&self, part: f64) -> Option<f64> {
        nearest_rank(&self.ms, part)
    }
}

/// CPU seconds since the processes started, and their memory now.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Usage {
    cpu: f64,
    bytes: u64,
}

/// At one moment of a run.
#[derive(Clone, Copy)]
struct Sample {
    /// Since 1970.
    at: Duration,
    server: Usage,
    bots: Usage,
    /// CPU seconds of the whole computer, see [`computer_cpu`].
    computer: f64,
}

struct Machine {
    /// Around the measured window.
    window: (Sample, Sample),
    /// Cores that other programs used, in their worst minute.
    others: f64,
    /// By [`MEMORY_LIMIT`]: how long after the bots started, and at how much.
    stopped: Option<(Duration, u64)>,
}

impl Machine {
    fn seconds(&self) -> f64 {
        let (before, after) = &self.window;
        after.at.saturating_sub(before.at).as_secs_f64().max(1.0)
    }
}

/// The cores that neither server nor bots used, in the worst minute. Over a
/// whole window a short burst would vanish, but it does lower a minute's ticks.
fn others(samples: &[Sample]) -> f64 {
    let cores = |from: &Sample, to: &Sample| {
        let used = |s: &Sample| s.computer - s.server.cpu - s.bots.cpu;
        (used(to) - used(from)) / to.at.saturating_sub(from.at).as_secs_f64().max(1.0)
    };
    let minute = Duration::from_secs(60);
    let minutes = samples.iter().enumerate().filter_map(|(i, from)| {
        let to = samples[i..]
            .iter()
            .find(|to| to.at.saturating_sub(from.at) >= minute)?;
        Some(cores(from, to))
    });
    // A run that was stopped may have no whole minute.
    let all = samples.first().zip(samples.last());
    let all = all.map_or(0.0, |(from, to)| cores(from, to));
    minutes.fold(all, f64::max)
}

/// One line of the table.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Line {
    what: String,
    value: String,
    /// The bar; empty for a number that has none.
    bar: String,
    /// `None` without a bar.
    passed: Option<bool>,
}

fn shown(what: &str, value: impl Display) -> Line {
    Line {
        what: what.into(),
        value: value.to_string(),
        bar: String::new(),
        passed: None,
    }
}

#[derive(Clone, Copy)]
enum Bar {
    AtLeast(f64),
    AtMost(f64),
}

/// A value against its bar. No value fails: what was not measured did not pass.
fn held(what: &str, value: Option<f64>, unit: &str, bar: Bar) -> Line {
    let (sign, limit, passed) = match bar {
        Bar::AtLeast(limit) => ("≥", limit, value.is_some_and(|v| v >= limit)),
        Bar::AtMost(limit) => ("≤", limit, value.is_some_and(|v| v <= limit)),
    };
    // Rounded away from the bar, or 19.499 would fail and read "19.5".
    let round = |v: f64| match bar {
        Bar::AtLeast(_) => (v * 100.0).floor() / 100.0,
        Bar::AtMost(_) => (v * 100.0).ceil() / 100.0,
    };
    Line {
        what: what.into(),
        value: value.map_or("nothing measured".into(), |v| {
            format!("{} {unit}", round(v)).trim_end().to_string()
        }),
        bar: format!("{sign} {limit} {unit}").trim_end().to_string(),
        passed: Some(passed),
    }
}

/// For the ticks per second, `move_tick` and the round trip, both in ms. What
/// has none is only shown.
struct Bars {
    rate: Option<f64>,
    tick_p95: Option<f64>,
    tick_max: Option<f64>,
    trip_p50: Option<f64>,
    trip_p95: Option<f64>,
}

const NO_BARS: Bars = Bars {
    rate: None,
    tick_p95: None,
    tick_max: None,
    trip_p50: None,
    trip_p95: None,
};
const UNIFORM: Bars = Bars {
    rate: Some(19.5),
    tick_p95: Some(35.0),
    tick_max: Some(50.0),
    trip_p50: Some(40.0),
    trip_p95: Some(80.0),
};
const HOTSPOT: Bars = Bars {
    rate: Some(19.5),
    tick_p95: Some(40.0),
    tick_max: None,
    trip_p50: Some(60.0),
    trip_p95: Some(150.0),
};
const CHURN: Bars = Bars {
    trip_p50: Some(43.0),
    ..NO_BARS
};

fn timing(ticks: &Ticks, window: &Window, bars: Bars) -> Vec<Line> {
    let trip = |part| {
        let tenths = window.round_trips.percentile(part);
        tenths.map(|tenths| tenths as f64 / 10.0)
    };
    let ms = |what, value, bar: Option<f64>| line(what, value, "ms", bar.map(Bar::AtMost));
    let rate = Some(ticks.worst_rate());
    vec![
        line(
            "ticks, worst minute",
            rate,
            "/s",
            bars.rate.map(Bar::AtLeast),
        ),
        ms("move_tick p95", ticks.percentile(0.95), bars.tick_p95),
        ms("move_tick maximum", ticks.percentile(1.0), bars.tick_max),
        ms("round trip p50", trip(0.5), bars.trip_p50),
        ms("round trip p95", trip(0.95), bars.trip_p95),
        pings(window),
    ]
}

fn line(what: &str, value: Option<f64>, unit: &str, bar: Option<Bar>) -> Line {
    match bar {
        Some(bar) => held(what, value, unit, bar),
        None => measured(what, value, unit),
    }
}

fn measured(what: &str, value: Option<f64>, unit: &str) -> Line {
    let value = value.map_or("nothing measured".into(), |v| format!("{v:.1} {unit}"));
    shown(what, value)
}

fn pings(window: &Window) -> Line {
    let returned = window.round_trips.len();
    let sent = returned + window.pings_lost;
    let part = (sent > 0).then(|| 100.0 * returned as f64 / sent as f64);
    held("pings returned", part, "%", Bar::AtLeast(99.0))
}

/// How well the clients foretold where the server would put their players.
fn prediction(window: &Window) -> [Line; 3] {
    let part = |of: u64, all: u64| (all > 0).then(|| 100.0 * of as f64 / all as f64);
    let corrected = part(window.corrections.len(), window.acks);
    let jump = window.corrections.percentile(0.95);
    [
        measured("predictions corrected", corrected, "%"),
        shown(
            "corrected by, p95",
            jump.map_or("nothing".into(), |mm| format!("{mm} mm")),
        ),
        measured(
            "moves without an input",
            part(window.acks_off_record, window.acks),
            "%",
        ),
    ]
}

/// What `seams` has of the players who were handed over, in the window.
struct Handoffs {
    /// To the first input in the new zone, in microseconds.
    times: Vec<i64>,
    rolled_back: usize,
    /// What does not fit in the logs and rows of all zones.
    wrong: Vec<String>,
}

impl Handoffs {
    fn read(
        server: &Server,
        databases: &[&str],
        from: Duration,
        to: Duration,
    ) -> Result<Self, String> {
        let ask = server.asker()?;
        settled(&ask, databases)?;
        let zones = Zones::read(&ask, databases)?;
        let (mut transfers, _) = zones.transfers();
        let window = from.as_micros() as i64..to.as_micros() as i64;
        transfers.retain(|_, transfer| window.contains(&transfer.let_go));
        let ended = transfers.values().filter_map(|transfer| transfer.ended);
        Ok(Self {
            times: times(&transfers, |transfer| {
                transfer.first_input.filter(|_| transfer.admitted.is_some())
            }),
            rolled_back: ended.filter(|(_, gone)| !gone).count(),
            wrong: zones.audit(&zones.who_played()),
        })
    }

    fn lines(&self, scenario: &Scenario, off: &Counts) -> Vec<Line> {
        let count = self.times.len() as f64;
        // A bot walks for about 40 s from one turn to the next.
        let least = f64::from(scenario.bots) * scenario.minutes as f64 / 2.0;
        let of = |part| percentile(self.times.clone(), part);
        let off_by = |part| off.percentile(part).map(|mm| mm as f64 / 1000.0);
        vec![
            held("players handed over", Some(count), "", Bar::AtLeast(least)),
            measured("handoff to the first input, p50", of(0.5), "ms"),
            held(
                "handoff to the first input, p95",
                of(0.95),
                "ms",
                Bar::AtMost(HANDOFF_MS),
            ),
            measured("handoff to the first input, longest", of(1.0), "ms"),
            held(
                "handoffs with a known position error",
                Some(off.len() as f64),
                "",
                Bar::AtLeast(least),
            ),
            measured("position error around a handoff, p95", off_by(0.95), "m"),
            held(
                "position error around a handoff, worst",
                off_by(1.0),
                "m",
                Bar::AtMost(HANDOFF_OFF_M),
            ),
            shown("handoffs rolled back", self.rolled_back),
            missing_or_twice(Some(&self.wrong)),
        ]
    }
}

/// What a zone has counted, in the order of [`Attacks::COLUMNS`]. `AttackCounts` of
/// `server/game_module/src/across.rs` explains it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Attacks {
    calls: u64,
    sent: u64,
    strikes: u64,
    bolts: u64,
    novas: u64,
    refused: u64,
    late: u64,
    lost: u64,
    twice: u64,
}

impl Attacks {
    const COLUMNS: &str = "calls, sent, strikes, bolts, novas, refused, late, lost, twice";

    fn of(
        [
            calls,
            sent,
            strikes,
            bolts,
            novas,
            refused,
            late,
            lost,
            twice,
        ]: [u64; 9],
    ) -> Self {
        Self {
            calls,
            sent,
            strikes,
            bolts,
            novas,
            refused,
            late,
            lost,
            twice,
        }
    }

    fn numbers(&self) -> [u64; 9] {
        [
            self.calls,
            self.sent,
            self.strikes,
            self.bolts,
            self.novas,
            self.refused,
            self.late,
            self.lost,
            self.twice,
        ]
    }

    fn since(&self, before: &Self) -> Self {
        let (now, before) = (self.numbers(), before.numbers());
        Self::of(std::array::from_fn(|i| now[i] - before[i]))
    }

    /// Of these zones, now.
    fn read(ask: &Asker, databases: &[&str]) -> Result<Vec<Self>, String> {
        let query = format!("SELECT {} FROM attack_counts", Self::COLUMNS);
        let of = |database: &&str| {
            let rows = ask.rows(database, &query)?;
            // There is none before the first attack.
            let Some(row) = rows.first() else {
                return Ok(Self::default());
            };
            let numbers: Option<Vec<u64>> = (0..9).map(|i| row[i].as_u64()).collect();
            let numbers = numbers.and_then(|numbers| numbers.try_into().ok());
            Ok(Self::of(
                numbers.ok_or_else(|| format!("'{query}' answered {row}"))?,
            ))
        };
        databases.iter().map(of).collect()
    }
}

/// Everything about one run of one scenario.
struct Measured {
    report: Report,
    /// Of `seams` and `fight`.
    handoffs: Option<Handoffs>,
    /// Of `fight`: of each zone, when the window began and after every minute.
    attacks: Vec<Vec<Attacks>>,
    /// Of the first zone, or the only one.
    ticks: Ticks,
    /// Of each zone that had any, by its number.
    zones: BTreeMap<u32, Ticks>,
    /// After the hotspot dispersed.
    recovery_ticks: Option<Ticks>,
    machine: Machine,
}

/// The bots kept their own schedule. Otherwise the server was asked for less
/// than the scenario says, and the run is void.
fn on_schedule(window: &Window) -> Line {
    let (due, missed) = (window.inputs_due as f64, window.inputs_missed as f64);
    let part = (due > 0.0).then(|| 100.0 * missed / due);
    held("bots' own late inputs", part, "%", Bar::AtMost(1.0))
}

/// Nothing else took the processors: a compiler beside a run makes every tick
/// several times slower.
fn alone(machine: &Machine) -> Line {
    let cores = Some(machine.others.max(0.0));
    held(
        "CPU of other programs, worst minute",
        cores,
        "cores",
        Bar::AtMost(0.5),
    )
}

/// The inputs that all bots had due, of 20 a second each. A bot has none until
/// the server let it in, or while it is dead: a server that is slow to admit
/// players has less to do, and would pass for that.
fn load(scenario: &Scenario, run: &Measured) -> Line {
    let full = 20.0 * f64::from(scenario.bots) * run.machine.seconds();
    let part = 100.0 * run.report.main.inputs_due as f64 / full;
    // Churn is away for 1 to 3 s after every 10 to 20 s, and the dead for 5 s.
    let least = match scenario.kind {
        Kind::Churn | Kind::Fight => 75.0,
        _ => 90.0,
    };
    let what = "inputs of all bots";
    held(what, Some(part), "%", Bar::AtLeast(least))
}

/// Says nothing about the server, good or bad.
fn void(run: &Measured) -> bool {
    // With no input due the server has let nobody in, or dropped everybody.
    let late = |window: &Window| window.inputs_due > 0 && failed(&on_schedule(window));
    // A server that had to be stopped has failed, late bots or not.
    let bots = late(&run.report.main) || run.report.recovery.iter().any(late);
    failed(&alone(&run.machine)) || bots && run.machine.stopped.is_none()
}

fn failed(line: &Line) -> bool {
    line.passed == Some(false)
}

fn lines(scenario: &Scenario, run: &Measured) -> Vec<Line> {
    let main = &run.report.main;
    let near = |part| main.players.percentile(part).map(|n| n as f64);
    let stale = main.staleness.percentile(0.95).map(|ms| ms as f64);
    let bars = match scenario.kind {
        Kind::Uniform => UNIFORM,
        Kind::Hotspot => HOTSPOT,
        Kind::Churn => CHURN,
        Kind::Thrash | Kind::Seam | Kind::Seams | Kind::Fight => NO_BARS,
    };
    let mut lines = match scenario.kind.zones() {
        0 => timing(&run.ticks, main, bars),
        _ => over_borders(scenario, run),
    };
    if scenario.kind == Kind::Hotspot {
        let others = f64::from(scenario.bots - 1).min(200.0);
        let what = "others each client has, least";
        lines.push(held(what, near(0.0), "", Bar::AtLeast(others)));
        lines.push(held("their age p95", stale, "ms", Bar::AtMost(250.0)));
    } else {
        lines.push(measured("others each client has, median", near(0.5), ""));
        lines.push(measured("their age p95", stale, "ms"));
    }
    let swaps = Some(f64::from(main.most_swaps));
    let what = "interest swaps of a bot in 2 min";
    lines.push(match scenario.kind {
        Kind::Thrash => held(what, swaps, "", Bar::AtMost(3.0)),
        _ => measured(what, swaps, ""),
    });
    let lost = Some(run.report.unexpected_disconnects as f64);
    lines.push(held("unexpected disconnects", lost, "", Bar::AtMost(0.0)));

    lines.extend(prediction(main));

    lines.push(load(scenario, run));

    let (before, after) = &run.machine.window;
    let cores = |used: f64| format!("{:.1} cores", used / run.machine.seconds());
    let cpu = after.server.cpu - before.server.cpu;
    lines.push(shown("server CPU", cores(cpu)));
    lines.push(shown("bot CPU", cores(after.bots.cpu - before.bots.cpu)));
    let mib = |usage: &Usage| usage.bytes >> 20;
    let memory = |before, after| format!("{} to {} MiB", mib(before), mib(after));
    lines.push(shown(
        "server memory",
        memory(&before.server, &after.server),
    ));
    lines.push(shown("bot memory", memory(&before.bots, &after.bots)));
    if let Some((after, bytes)) = &run.machine.stopped {
        lines.push(Line {
            bar: format!("≤ {} GiB", MEMORY_LIMIT >> 30),
            passed: Some(false),
            ..shown(
                &format!("stopped after {} s, server memory", after.as_secs()),
                format!("{} MiB", bytes >> 20),
            )
        });
    }
    if scenario.soak {
        let (before, after) = (before.server.bytes as f64, after.server.bytes as f64);
        let growth = 100.0 * (after - before) / before;
        let what = "server memory growth";
        lines.push(held(what, Some(growth), "%", Bar::AtMost(10.0)));
    }
    lines.push(on_schedule(main));
    lines.push(alone(&run.machine));

    if let (Some(window), Some(ticks)) = (&run.report.recovery, &run.recovery_ticks) {
        let mut after = timing(ticks, window, UNIFORM);
        let players = window.players.percentile(0.5).map(|n| n as f64);
        after.push(measured("others each client has, median", players, ""));
        after.push(on_schedule(window));
        for line in &mut after {
            line.what = format!("dispersed: {}", line.what);
        }
        lines.extend(after);
    }
    lines
}

/// The worst of all directions over a border. `None` if one of them is not there: what
/// nobody saw is not good.
fn worst<T>(
    scenario: &Scenario,
    borders: &Borders<T>,
    value: impl Fn(&T) -> Option<f64>,
    worse: impl Fn(f64, f64) -> f64,
) -> Option<f64> {
    let zones = 0..scenario.kind.zones() as u32;
    let pairs = zones
        .clone()
        .flat_map(|own| zones.clone().map(move |zone| (own, zone)));
    let mut worst = None;
    for (own, zone) in pairs.filter(|(own, zone)| own != zone) {
        let value = value(borders.get(&own)?.get(&zone)?)?;
        worst = Some(worst.map_or(value, |worst| worse(worst, value)));
    }
    worst
}

/// What bots saw over the borders of zones, and how each zone did.
fn over_borders(scenario: &Scenario, run: &Measured) -> Vec<Line> {
    let main = &run.report.main;
    let bars = match scenario.kind {
        Kind::Fight => UNIFORM,
        _ => NO_BARS,
    };
    let mut lines = Vec::new();
    for zone in 0..scenario.kind.zones() as u32 {
        let ticks = run.zones.get(&zone);
        let trips = main.zone_trips.get(&zone);
        let trip = |part| Some(trips?.percentile(part)? as f64 / 10.0);
        let of = |what: &str| format!("zone {zone}: {what}");
        let rate = ticks.map(Ticks::worst_rate);
        let least = bars.rate.map(Bar::AtLeast);
        lines.push(line(&of("ticks, worst minute"), rate, "/s", least));
        let tick = |part| ticks.and_then(|ticks| ticks.percentile(part));
        for (what, ms, bar) in [
            ("move_tick p95", tick(0.95), bars.tick_p95),
            ("move_tick maximum", tick(1.0), bars.tick_max),
            ("round trip p50", trip(0.5), bars.trip_p50),
            ("round trip p95", trip(0.95), bars.trip_p95),
        ] {
            lines.push(line(&of(what), ms, "ms", bar.map(Bar::AtMost)));
        }
    }
    lines.push(pings(main));
    let lost = Some(run.report.neighbours_lost as f64);
    lines.push(held("links lost", lost, "", Bar::AtMost(0.0)));
    if scenario.kind == Kind::Fight {
        lines.extend(fights(scenario, run));
        return lines;
    }

    // Of the bots of a zone half walk along each of its borders. So the link to a zone
    // beside it is opened and closed again by one half, and the one across the corner by all.
    let half = f64::from(scenario.bots) / 8.0;
    let least = match scenario.kind {
        Kind::Seams => half * scenario.minutes as f64 * OPENED_PER_MINUTE,
        _ => 1.0,
    };
    let percentile = |part| move |counts: &Counts| counts.percentile(part).map(|ms| ms as f64);
    let age = |ages: &Counts| percentile(0.95)(ages).filter(|_| ages.len() as f64 >= least);
    let what = "age beyond the worst border, p95";
    let age = worst(scenario, &main.beyond, age, f64::max);
    lines.push(held(what, age, "ms", Bar::AtMost(250.0)));
    if scenario.kind == Kind::Seam {
        // Without any the process has not looked.
        let gap = Some(main.longest_gap as f64).filter(|gap| *gap > 0.0);
        let what = "longest between two sights of somebody";
        lines.push(held(what, gap, "ms", Bar::AtMost(1000.0)));
        let twice = gap.map(|_| main.twice as f64);
        let what = "somebody was there twice";
        lines.push(held(what, twice, "", Bar::AtMost(0.0)));
        let known = run.report.known.map(|known| known as f64);
        let all = Bar::AtLeast(f64::from(scenario.bots));
        lines.push(held("players that each process knows", known, "", all));
    } else {
        let count = |links: &Counts| Some(links.len() as f64);
        let opened = worst(scenario, &main.opened, count, f64::min);
        let what = "links opened, over the rarest border";
        lines.push(held(what, opened, "", Bar::AtLeast(least)));
        let closed = worst(scenario, &main.closed, |n| Some(*n as f64), f64::min);
        let what = "links closed, over the rarest border";
        lines.push(held(what, closed, "", Bar::AtLeast(least)));
        for (what, part) in [("p95", 0.95), ("longest", 1.0)] {
            let what = format!("from wanted to a usable link, {what}");
            let ms = worst(scenario, &main.opened, percentile(part), f64::max);
            lines.push(measured(&what, ms, "ms"));
        }
    }
    if scenario.kind == Kind::Seams {
        // Without them nothing was measured, which fails.
        let none = Handoffs {
            times: Vec::new(),
            rolled_back: 0,
            wrong: vec!["the logs were not read".into()],
        };
        lines.extend(
            run.handoffs
                .as_ref()
                .unwrap_or(&none)
                .lines(scenario, &main.crossings),
        );
    }
    lines
}

/// `fight`: what got over the border.
fn fights(scenario: &Scenario, run: &Measured) -> Vec<Line> {
    let mut lines = Vec::new();
    // Each minute of each zone.
    let minutes = |zone: usize| {
        let pairs = run.attacks.windows(2);
        pairs.map(move |pair| pair[1][zone].since(&pair[0][zone]))
    };
    for zone in 0..scenario.kind.zones() {
        let of = |what: &str| format!("zone {zone}: {what}");
        let all: Vec<Attacks> = minutes(zone).collect();
        // A run that was stopped has fewer.
        let whole = all.len() as u64 == scenario.minutes;
        let least = |n: fn(&Attacks) -> u64| {
            let least = all.iter().map(n).min().filter(|_| whole);
            least.map(|least| least as f64)
        };
        let hits: [(_, fn(&Attacks) -> u64); 3] = [
            ("strikes", |n| n.strikes),
            ("bolts", |n| n.bolts),
            ("Novas", |n| n.novas),
        ];
        for (what, n) in hits {
            let what = format!("{what} from beyond, worst minute");
            lines.push(held(&of(&what), least(n), "", Bar::AtLeast(1.0)));
        }
        let sum = |n: fn(&Attacks) -> u64| all.iter().map(n).sum::<u64>();
        let ticks = run.zones.get(&(zone as u32)).map(|ticks| ticks.ms.len());
        let calls = ticks.filter(|ticks| *ticks > 0 && whole);
        let calls = calls.map(|ticks| sum(|n| n.calls) as f64 / ticks as f64);
        lines.push(held(&of("calls for a tick"), calls, "", Bar::AtMost(1.0)));
        for (what, n) in [
            ("attacks sent", sum(|n| n.sent)),
            ("attacks refused", sum(|n| n.refused)),
            ("attacks too late", sum(|n| n.late)),
            ("attacks at somebody who is gone", sum(|n| n.lost)),
            ("hits of somebody who was hit", sum(|n| n.twice)),
        ] {
            lines.push(shown(&of(what), n));
        }
    }
    let wrong = run.handoffs.as_ref().map(|handoffs| &handoffs.wrong[..]);
    lines.push(missing_or_twice(wrong));
    lines
}

/// Who is not in exactly one zone. `None` if nobody has looked.
fn missing_or_twice(wrong: Option<&[String]>) -> Line {
    let count = wrong.map(|wrong| wrong.len() as f64);
    let mut line = held("players missing or twice", count, "", Bar::AtMost(0.0));
    if let Some(first) = wrong.and_then(|wrong| wrong.first()) {
        line.value = format!("{} {first}", line.value);
    }
    line
}

/// The verdict of one run.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Table {
    scenario: String,
    run: u32,
    minutes: u64,
    /// See [`void`].
    void: bool,
    lines: Vec<Line>,
}

impl Table {
    fn passed(&self) -> bool {
        !self.void && !self.lines.iter().any(failed)
    }

    fn print(&self) {
        let verdict = match (self.void, self.passed()) {
            (true, _) => "VOID, see the failed lines",
            (_, true) => "passed",
            _ => "FAILED",
        };
        println!(
            "\n{}, run {}, {} min: {verdict}",
            self.scenario, self.run, self.minutes
        );
        for line in &self.lines {
            let mark = match line.passed {
                Some(true) => "ok",
                Some(false) => "FAILED",
                None => "",
            };
            let text = format!(
                "{:44} {:>18}  {:12} {mark}",
                line.what, line.value, line.bar
            );
            println!("  {}", text.trim_end());
        }
    }
}

pub fn run(args: &[String]) -> Result<bool, String> {
    let args = Args::parse(args)?;
    let root = root();
    let version = check_cli(root)?;
    let target = target_dir(root)?;
    let dir = target.join("server-gate");
    fs::create_dir_all(&dir).map_err(at(&dir))?;
    // Two gates at once would measure each other. Held until this one ends.
    let lock = dir.join("lock");
    // Not `File::create`: Windows may refuse to truncate a file that is locked.
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&lock)
        .map_err(at(&lock))?;
    lock.try_lock()
        .map_err(|_| "another server-gate is running on this machine")?;
    // Before what takes hours. Somebody who names a scenario looks at that one.
    let is_whole = SCENARIOS
        .iter()
        .all(|name| args.scenarios.iter().any(|it| it == name));
    if is_whole && !crate::verify::run(&["--server".into()])? {
        return Ok(false);
    }
    let programs = Programs {
        bots: build_tool("net_bots", "net_bots", true)?,
        filler: Filler::build(true, Division::One, DATABASE)?,
        zones: Filler::build(true, Division::Many, DATABASE)?,
    };

    let mut plan = Vec::new();
    for run in 1..=args.runs {
        for name in &args.scenarios {
            plan.push((name.clone(), run, scenario(name, args.minutes)?));
        }
    }
    if args.soak {
        let soak = Scenario {
            soak: true,
            ..scenario(SCENARIOS[0], SOAK_MINUTES)?
        };
        plan.push(("soak".to_string(), 1, soak));
    }
    let minutes: u64 = plan.iter().map(|(_, _, s)| s.minutes + 2).sum();
    println!("SpacetimeDB {version}, about {minutes} min");

    let report = dir.join("report.json");
    let mut tables = Vec::new();
    write_json(&report, &tables)?;
    for (name, run, scenario) in plan {
        println!("… {name}, run {run}");
        let folder = dir.join("run");
        let measured = measure(root, &folder, &programs, &scenario, args.offline);
        let (void, lines) = match &measured {
            Ok(measured) => (void(measured), lines(&scenario, measured)),
            // The others are still worth their time, and must not delete why.
            Err(e) => {
                let kept = dir.join(format!("broken-{name}-{run}"));
                let _ = fs::remove_dir_all(&kept);
                let files = match fs::rename(&folder, &kept) {
                    Ok(()) => kept,
                    Err(_) => folder,
                };
                let text = format!("{} (its files: {})", e.trim(), files.display());
                let mut line = shown("it broke off", text);
                line.passed = Some(false);
                (false, vec![line])
            }
        };
        let table = Table {
            scenario: name,
            run,
            minutes: scenario.minutes,
            void,
            lines,
        };
        table.print();
        tables.push(table);
        // Written as it goes: the whole gate takes hours.
        write_json(&report, &tables)?;
    }
    println!("\nThe tables are in {}", report.display());
    let passed = tables.iter().all(Table::passed);
    match (passed, args.is_the_gate()) {
        (true, true) => println!("THE GATE HOLDS"),
        (true, false) => println!("Every bar held, but this was a shorter look and not the gate"),
        (false, _) => println!("FAILED"),
    }
    Ok(passed)
}

struct Programs {
    bots: PathBuf,
    /// The world as one zone, and as all of its zones.
    filler: Filler,
    zones: Filler,
}

/// The server and the bots of one run. Whatever happens, none stays.
struct Processes {
    server: Server,
    bots: Vec<Child>,
    samples: Vec<Sample>,
}

impl Drop for Processes {
    fn drop(&mut self) {
        for bot in &mut self.bots {
            // The number of one that has ended may be another program's.
            if let Ok(None) = bot.try_wait() {
                stop(bot);
            }
        }
        if let Err(e) = self.server.end_by_pid_file(false) {
            eprintln!("{e}");
        }
    }
}

impl Processes {
    fn sample(&mut self, server: &[u32]) -> Result<Sample, String> {
        let bots: Vec<u32> = self.bots.iter().map(Child::id).collect();
        let all = usage(&[server, &bots].concat())?;
        let sum = |ids: &[u32]| {
            let zero = Usage { cpu: 0.0, bytes: 0 };
            let ours = all.iter().filter(|(id, _)| ids.contains(id));
            ours.fold(zero, |sum, (_, usage)| Usage {
                cpu: sum.cpu + usage.cpu,
                bytes: sum.bytes + usage.bytes,
            })
        };
        let sample = Sample {
            at: unix_time(),
            server: sum(server),
            bots: sum(&bots),
            computer: computer_cpu()?,
        };
        self.samples.push(sample);
        Ok(sample)
    }

    /// Takes samples until a moment while all bots run. `None` when the server
    /// reached [`MEMORY_LIMIT`] before.
    fn sample_until(&mut self, moment: Duration, server: &[u32]) -> Result<Option<Sample>, String> {
        loop {
            for (number, bot) in self.bots.iter_mut().enumerate() {
                if let Some(status) = bot.try_wait().map_err(|e| e.to_string())? {
                    return Err(format!("bots {number} ended early ({status})"));
                }
            }
            let sample = self.sample(server)?;
            if sample.server.bytes > MEMORY_LIMIT {
                return Ok(None);
            }
            if sample.at >= moment {
                return Ok(Some(sample));
            }
            let left = moment.saturating_sub(unix_time());
            std::thread::sleep(left.min(Duration::from_secs(5)));
        }
    }
}

fn unix_time() -> Duration {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.unwrap_or_default()
}

/// The abilities of the file with a tenth of their damage, for a Nova that hits dozens:
/// most of the players should be alive most of the time.
fn weak_abilities() -> Result<String, String> {
    let file = root().join("content/data/abilities.table");
    let text = fs::read_to_string(&file).map_err(at(&file))?;
    let line = |line: &str| match line.split_once("amount: ") {
        Some((before, amount)) => {
            let amount = amount.trim_end_matches(',').parse::<f32>();
            let amount = amount.map_err(|e| format!("{}: {line}: {e}", file.display()))?;
            Ok(format!("{before}amount: {:?},\n", amount / 10.0))
        }
        None => Ok(format!("{line}\n")),
    };
    text.lines().map(line).collect()
}

fn measure(
    root: &Path,
    dir: &Path,
    programs: &Programs,
    scenario: &Scenario,
    offline: u32,
) -> Result<Measured, String> {
    let server = Server::new(dir.join("server"), PORT);
    // Of a run that was killed.
    server.stop()?;
    if !server.port_is_free() {
        // Its files say whose it is, so they stay.
        return Err(format!(
            "port {PORT} is in use, maybe by the server of a run that was killed and is too \
             busy to answer: try again, or end it"
        ));
    }
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(at(dir)(e)),
        _ => {}
    }
    fs::create_dir_all(dir).map_err(at(dir))?;
    // On disk, as a real server is.
    server.start(false)?;
    let mut run = Processes {
        server,
        bots: Vec::new(),
        samples: Vec::new(),
    };
    let filler = match scenario.kind.zones() {
        0 => &programs.filler,
        _ => &programs.zones,
    };
    let databases = filler.databases();
    for Database { name, .. } in databases {
        run.server.publish(&root.join("server/game_module"), name)?;
    }
    let url = run.server.url();
    filler.fill(run.server.cli(), &url)?;
    let extent = EXTENT.to_string();
    let zones = databases.len() as u32;
    for (Database { name, .. }, number) in databases.iter().zip(0..) {
        let players = offline / zones + u32::from(number < offline % zones);
        let seed = [players.to_string(), extent.clone()];
        run.server.call(name, "seed_offline_players", &seed)?;
        // All bots log in at the start zone, and the scenario says how many there are.
        let limit = [scenario.bots.to_string()];
        run.server.call(name, "set_player_limit", &limit)?;
    }
    let names: Vec<&str> = databases.iter().map(|d| d.name.as_str()).collect();
    if scenario.kind == Kind::Fight {
        let weak = serde_json::to_string(&weak_abilities()?).map_err(|e| e.to_string())?;
        for name in &names {
            (run.server).call(name, "publish_abilities", std::slice::from_ref(&weak))?;
        }
    }
    // The bots of one zone after another, by the zones' numbers.
    let modules: Vec<_> = databases.iter().map(|d| d.name.as_str()).collect();
    let modules = modules[..scenario.kind.zones().max(1)].join(",");

    let start = unix_time();
    let from = start + WARM_UP;
    let length = Duration::from_secs(scenario.minutes * 60);
    let to = from + length;
    let recovery = (scenario.kind == Kind::Hotspot).then_some(to + RECOVERY_AFTER);
    for (process, first) in (0..scenario.bots)
        .step_by(BOTS_PER_PROCESS as usize)
        .enumerate()
    {
        let count = BOTS_PER_PROCESS.min(scenario.bots - first);
        let file = |kind: &str| {
            let path = dir.join(format!("bots-{process}.{kind}"));
            fs::File::create(&path).map_err(at(&path))
        };
        let mut command = Command::new(&programs.bots);
        let kind = format!("{:?}", scenario.kind).to_lowercase();
        command.args(["--scenario", &kind]);
        command.args(["--bots", &count.to_string(), "--first", &first.to_string()]);
        command.args(["--host", &run.server.url(), "--module", &modules]);
        command.args(["--extent", &extent]);
        command.args(["--from", &from.as_millis().to_string()]);
        command.args(["--to", &to.as_millis().to_string()]);
        if let Some(from) = recovery {
            let to = from + RECOVERY;
            command.args(["--recovery-from", &from.as_millis().to_string()]);
            command.args(["--recovery-to", &to.as_millis().to_string()]);
        }
        // The SDK keeps each bot's login in the user's home.
        command.env("HOME", dir).env("USERPROFILE", dir);
        // They end when it closes, so also when this program is killed.
        command.stdin(Stdio::piped());
        command.stdout(file("json")?).stderr(file("log")?);
        run.bots
            .push(command.spawn().map_err(|e| format!("net_bots: {e}"))?);
    }

    let server = run.server.processes()?;
    let warm = run.sample_until(from, &server)?;
    // Of the warm-up only the last one counts.
    run.samples.drain(..run.samples.len() - 1);
    let mut attacks = Vec::new();
    let main = match warm {
        Some(_) if scenario.kind == Kind::Fight => {
            let (ask, zones) = (run.server.asker()?, &names[..scenario.kind.zones()]);
            attacks.push(Attacks::read(&ask, zones)?);
            let mut last = warm;
            for minute in 1..=scenario.minutes as u32 {
                last = run.sample_until(from + Duration::from_secs(60) * minute, &server)?;
                if last.is_none() {
                    break;
                }
                attacks.push(Attacks::read(&ask, zones)?);
            }
            last
        }
        Some(_) => run.sample_until(to, &server)?,
        None => None,
    };
    let last = run.samples.len() - 1;
    let window = (run.samples[0], run.samples[last]);
    let whole = match (main, recovery) {
        (Some(_), Some(from)) => run.sample_until(from + RECOVERY, &server)?,
        _ => main,
    };
    let mut stopped = None;
    if whole.is_none() {
        let sample = run.samples[run.samples.len() - 1];
        stopped = Some((sample.at.saturating_sub(start), sample.server.bytes));
        for bot in &mut run.bots {
            drop(bot.stdin.take());
        }
    }

    // They count the last answers.
    let timeout = Duration::from_secs(60);
    let mut report = Report::default();
    for (process, bot) in run.bots.iter_mut().enumerate() {
        match wait(bot, timeout)? {
            Some(status) if status.success() => {}
            Some(status) => return Err(format!("bots {process} ended with {status}")),
            None => return Err(format!("bots {process} did not end")),
        }
        let file = dir.join(format!("bots-{process}.json"));
        let text = fs::read_to_string(&file).map_err(at(&file))?;
        // One line of each thread.
        for line in text.lines() {
            report.add(&serde_json::from_str(line).map_err(at(&file))?);
        }
    }

    let ticks = ticks(&dir.join("server/data"))?;
    if stopped.is_some() {
        // Not a whole one.
        report.recovery = None;
    }
    let recovery = recovery.filter(|_| stopped.is_none());
    let first = ticks.values().next().ok_or("no zone has a tick")?;
    let measured = length.min(window.1.at.saturating_sub(from));
    let whole = |ticks: &Vec<Tick>| Ticks::of(ticks, from, measured);
    let is_audited = matches!(scenario.kind, Kind::Seams | Kind::Fight);
    let handoffs = (is_audited && stopped.is_none())
        .then(|| Handoffs::read(&run.server, &names, from, to))
        .transpose()?;
    Ok(Measured {
        report,
        handoffs,
        attacks,
        ticks: whole(first),
        zones: ticks.iter().map(|(id, of)| (*id, whole(of))).collect(),
        recovery_ticks: recovery.map(|from| Ticks::of(first, from, RECOVERY)),
        machine: Machine {
            window,
            others: others(&run.samples),
            stopped,
        },
    })
}

/// Every timed `move_tick` in the logs of the zones, by their numbers. The files of a log
/// are read, one per day: `spacetime logs` knows only today's, and a run may cross
/// midnight. A zone without players has no ticks.
fn ticks(data: &Path) -> Result<BTreeMap<u32, Vec<Tick>>, String> {
    let mut zones = BTreeMap::new();
    // Each database has one, by a number of the server's.
    let replicas = data.join("replicas");
    for replica in fs::read_dir(&replicas).map_err(at(&replicas))? {
        let logs = replica.map_err(at(&replicas))?.path().join("module_logs");
        let mut text = String::new();
        for entry in fs::read_dir(&logs).map_err(at(&logs))? {
            let path = entry.map_err(at(&logs))?.path();
            text += &fs::read_to_string(&path).map_err(at(&path))?;
        }
        let zone = text.lines().find_map(zone_of);
        let zone = zone.ok_or_else(|| format!("no zone is named in {}", logs.display()))?;
        let ticks: Vec<_> = text.lines().filter_map(tick).collect();
        if !ticks.is_empty() && zones.insert(zone, ticks).is_some() {
            return Err(format!("two databases are zone {zone}"));
        }
    }
    match zones.is_empty() {
        true => Err(format!("no move_tick in {}", replicas.display())),
        false => Ok(zones),
    }
}

/// `{…,"message":"this is zone 2 of the world 0123456789abcdef"}`, which `use_world` logs.
fn zone_of(line: &str) -> Option<u32> {
    let line: serde_json::Value = serde_json::from_str(line).ok()?;
    let rest = line["message"].as_str()?.strip_prefix("this is zone ")?;
    rest.split(' ').next()?.parse().ok()
}

/// `{…,"ts":1798203421571906,…,"message":"Timing span \"move_tick\": 1.2ms"}`
fn tick(line: &str) -> Option<Tick> {
    let line: serde_json::Value = serde_json::from_str(line).ok()?;
    let message = line["message"].as_str()?;
    let time = message.strip_prefix("Timing span \"move_tick\": ")?;
    let number = time.trim_end_matches(|c: char| !c.is_ascii_digit());
    let ms = match &time[number.len()..] {
        "ns" => 1e-6,
        "µs" => 1e-3,
        "ms" => 1.0,
        "s" => 1e3,
        _ => return None,
    };
    Some(Tick {
        at: line["ts"].as_u64()?,
        ms: number.parse::<f64>().ok()? * ms,
    })
}

/// Of each process. One that is gone is an error: its share would be missing.
#[cfg(not(windows))]
fn usage(processes: &[u32]) -> Result<Vec<(u32, Usage)>, String> {
    let mut all = Vec::new();
    for id in processes {
        let read = |file: &str| {
            let path = PathBuf::from(format!("/proc/{id}/{file}"));
            fs::read_to_string(&path).map_err(at(&path))
        };
        let (stat, status) = (read("stat")?, read("status")?);
        // The name comes first, in brackets, and may hold spaces.
        let numbers = stat.rsplit_once(") ").map(|(_, rest)| rest);
        let numbers: Vec<&str> = numbers.unwrap_or_default().split(' ').collect();
        let number = |i: usize| numbers.get(i)?.parse::<f64>().ok();
        let user_and_system = number(11).zip(number(12));
        let kib = status
            .lines()
            .find_map(|line| line.strip_prefix("VmRSS:"))
            .and_then(|rest| rest.split_whitespace().next()?.parse::<u64>().ok());
        let ((user, system), kib) = user_and_system
            .zip(kib)
            .ok_or_else(|| format!("/proc/{id} is not as expected"))?;
        let usage = Usage {
            cpu: (user + system) / TICKS_PER_SECOND,
            bytes: kib * 1024,
        };
        all.push((*id, usage));
    }
    Ok(all)
}

#[cfg(windows)]
fn usage(processes: &[u32]) -> Result<Vec<(u32, Usage)>, String> {
    let ids: Vec<String> = processes.iter().map(u32::to_string).collect();
    let script = format!(
        "$ErrorActionPreference = 'Stop'; Get-Process -Id {} | ForEach-Object \
         {{ \"$($_.Id) $($_.TotalProcessorTime.Ticks) $($_.WorkingSet64)\" }}",
        ids.join(",")
    );
    let text = crate::process::powershell(&script)?;
    let mut all = Vec::new();
    for line in text.lines() {
        let numbers: Result<Vec<u64>, _> = line.split_whitespace().map(str::parse).collect();
        let Ok(&[id, ticks, bytes]) = numbers.as_deref() else {
            return Err(format!("Get-Process answered '{line}'"));
        };
        // A tick is 100 ns.
        let cpu = ticks as f64 / 1e7;
        all.push((id as u32, Usage { cpu, bytes }));
    }
    Ok(all)
}

/// `USER_HZ`, the same on every Linux that Rust supports.
#[cfg(not(windows))]
const TICKS_PER_SECOND: f64 = 100.0;

/// CPU seconds that the computer has used since it started, with the kernel's
/// work for the network: most kernels charge that to the program it hits.
#[cfg(not(windows))]
fn computer_cpu() -> Result<f64, String> {
    let path = Path::new("/proc/stat");
    let stat = fs::read_to_string(path).map_err(at(path))?;
    // cpu  user nice system idle iowait irq softirq …
    let numbers = stat.split_whitespace().skip(1).take(7);
    let numbers: Result<Vec<f64>, _> = numbers.map(str::parse).collect();
    match numbers.as_deref() {
        Ok(&[user, nice, system, _, _, irq, softirq]) => {
            Ok((user + nice + system + irq + softirq) / TICKS_PER_SECOND)
        }
        _ => Err("/proc/stat is not as expected".into()),
    }
}

#[cfg(windows)]
fn computer_cpu() -> Result<f64, String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemTimes(idle: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    }
    let (mut idle, mut kernel, mut user) = (0, 0, 0);
    // SAFETY: a FILETIME is 64 bits, low half first, and all three are ours.
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return Err(format!("CPU times: {}", std::io::Error::last_os_error()));
    }
    // In 100 ns, and the idle time is part of the kernel's.
    Ok((kernel + user - idle) as f64 / 1e7)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Result<Args, String> {
        let args: Vec<_> = line.split_whitespace().map(String::from).collect();
        Args::parse(&args)
    }

    #[test]
    fn arguments() {
        let default = args("").expect("valid");
        assert_eq!(default.scenarios, SCENARIOS);
        assert!(!default.is_the_gate(), "one run without the soak");
        assert!(args("--runs 3 --soak").expect("valid").is_the_gate());
        for less in [
            "--runs 2 --soak",
            "--runs 3",
            "--runs 3 --soak --minutes 9",
            "--runs 3 --soak --offline 0",
            "--runs 3 --soak uniform-250",
        ] {
            assert!(!args(less).expect("valid").is_the_gate(), "{less}");
        }
        assert!(args("--soak").expect("valid").scenarios.is_empty());
        let one = args("hotspot-150 --minutes 2").expect("valid");
        assert_eq!((one.scenarios.len(), one.minutes), (1, 2));
        for wrong in [
            "--runs",
            "--runs 0",
            "--minutes x",
            "crowd-9",
            "uniform",
            "churn-0",
        ] {
            assert!(args(wrong).is_err(), "{wrong}");
        }
    }

    const SEAMS: [&str; 2] = ["seam-250", "seams-250"];

    #[test]
    fn a_log_says_which_zone_it_is_of() {
        let line = |message: &str| serde_json::json!({ "message": message }).to_string();
        let zone = |message| zone_of(&line(message));
        assert_eq!(zone("this is zone 12 of the world 00ff"), Some(12));
        assert_eq!(zone("this is no zone"), None);
    }

    #[test]
    fn a_tick_is_read_from_the_log() {
        let line = |message: &str| {
            serde_json::json!({ "level": "Info", "ts": 7, "message": message }).to_string()
        };
        for (time, ms) in [("1.5ms", 1.5), ("250µs", 0.25), ("1.25s", 1250.0)] {
            let read = tick(&line(&format!("Timing span \"move_tick\": {time}")));
            assert_eq!(read, Some(Tick { at: 7, ms }), "{time}");
        }
        assert_eq!(tick(&line("Timing span \"other\": 1ms")), None);
        assert_eq!(tick("not json"), None);
    }

    /// Ticks at 20 a second, each 10 ms, from `from` on.
    fn steady(from: Duration, count: u64) -> Vec<Tick> {
        let at = |n| from.as_micros() as u64 + n * 50_000;
        (0..count)
            .map(|n| Tick {
                at: at(n),
                ms: 10.0,
            })
            .collect()
    }

    #[test]
    fn a_window_holds_whole_minutes_of_ticks() {
        let from = Duration::from_secs(100);
        let mut all = steady(from, 2400);
        // Outside, on both sides.
        all.push(Tick {
            at: 99_999_999,
            ms: 99.0,
        });
        all.push(Tick {
            at: 220_000_000,
            ms: 99.0,
        });
        // A stall of 3 s in the second minute.
        all.retain(|tick| !(200_000_000..203_000_000).contains(&tick.at));
        let ticks = Ticks::of(&all, from, Duration::from_secs(120));
        assert_eq!(ticks.rates, [20.0, 19.0]);
        assert_eq!(ticks.worst_rate(), 19.0);
        assert_eq!(ticks.percentile(1.0), Some(10.0));
        // Of a run that was stopped after 30 s.
        let part = Ticks::of(&all, from, Duration::from_secs(30));
        assert_eq!((part.rates, part.ms.len()), (vec![20.0], 600));
        assert_eq!(
            Ticks::of(&all, Duration::from_secs(900), RECOVERY).worst_rate(),
            0.0
        );
    }

    #[test]
    fn percentiles_of_all_processes_together() {
        let mut counts = Counts([(1, 90)].into());
        counts.add(&Counts([(1, 4), (7, 6)].into()));
        assert_eq!(counts.percentile(0.0), Some(1));
        assert_eq!(counts.percentile(0.94), Some(1));
        assert_eq!(counts.percentile(0.95), Some(7));
        assert_eq!(Counts::default().percentile(0.5), None);
    }

    /// The same in each direction over the borders of four zones.
    fn everywhere<T: Clone>(value: T) -> Borders<T> {
        let zones = |own| (0..4).filter(move |zone| *zone != own);
        let of = |own| zones(own).map(|zone| (zone, value.clone())).collect();
        (0..4).map(|own| (own, of(own))).collect()
    }

    /// A run in which every bar of every scenario holds, just.
    fn good() -> Measured {
        let from = Duration::from_secs(100);
        let sample = |at, cpu, bytes, computer| Sample {
            at: Duration::from_secs(at),
            server: Usage { cpu, bytes },
            bots: Usage { cpu, bytes },
            computer,
        };
        let window = Window {
            round_trips: Counts([(400, 990)].into()),
            pings_lost: 10,
            inputs_due: 270_000,
            inputs_missed: 2_699,
            players: Counts([(200, 5)].into()),
            staleness: Counts([(250, 5)].into()),
            most_swaps: 3,
            acks: 100,
            corrections: Counts::default(),
            acks_off_record: 0,
            crossings: Counts([(500, 125)].into()),
            zone_trips: BTreeMap::from([0, 1].map(|zone| (zone, Counts([(400, 990)].into())))),
            beyond: everywhere(Counts([(250, 10)].into())),
            longest_gap: 1000,
            twice: 0,
            opened: everywhere(Counts([(300, 10)].into())),
            closed: everywhere(10),
        };
        let report = Report {
            main: window.clone(),
            recovery: Some(window),
            unexpected_disconnects: 0,
            neighbours_lost: 0,
            known: Some(250),
        };
        let ticks = || {
            let mut ticks = steady(from, 1170);
            ticks.iter_mut().for_each(|tick| tick.ms = 35.0);
            ticks[0].ms = 50.0;
            Ticks::of(&ticks, from, RECOVERY)
        };
        Measured {
            report,
            handoffs: Some(Handoffs {
                times: vec![500_000; 125],
                rolled_back: 3,
                wrong: Vec::new(),
            }),
            // As many calls as ticks, and one hit of each kind.
            attacks: [[5; 9], [1175, 90, 6, 6, 6, 5, 5, 5, 5]]
                .map(|counts| vec![Attacks::of(counts); 2])
                .to_vec(),
            ticks: ticks(),
            zones: BTreeMap::from([0, 1].map(|zone| (zone, ticks()))),
            recovery_ticks: Some(ticks()),
            machine: Machine {
                window: (sample(0, 0.0, 100, 0.0), sample(60, 60.0, 110, 150.0)),
                others: 0.5,
                stopped: None,
            },
        }
    }

    fn failures(name: &str, run: &Measured) -> Vec<String> {
        let mut scenario = scenario(name, 1).expect("a scenario");
        scenario.soak = scenario.kind == Kind::Uniform;
        let lines = lines(&scenario, run).into_iter();
        let failed = lines.filter(failed);
        failed.map(|line| line.what).collect()
    }

    #[test]
    fn every_bar_holds_at_its_limit() {
        for name in SCENARIOS.iter().chain(&SEAMS).chain(&["fight-100"]) {
            assert_eq!(failures(name, &good()), [""; 0], "{name}");
        }
    }

    #[test]
    fn every_bar_fails_beyond_its_limit() {
        type Change = fn(&mut Measured);
        let cases: [(&str, &str, Change); 40] = [
            ("uniform-250", "ticks, worst minute", |run| {
                run.ticks.rates[0] = 19.49;
            }),
            ("uniform-250", "move_tick p95", |run| {
                run.ticks.ms.fill(35.1);
            }),
            ("uniform-250", "move_tick maximum", |run| {
                *run.ticks.ms.last_mut().expect("ticks") = 50.1;
            }),
            ("hotspot-250", "move_tick p95", |run| {
                run.ticks.ms.fill(40.1);
            }),
            ("uniform-250", "round trip p50", |run| {
                run.report.main.round_trips = Counts([(1, 499), (401, 501)].into());
            }),
            ("uniform-250", "round trip p95", |run| {
                run.report.main.round_trips = Counts([(1, 940), (801, 60)].into());
            }),
            ("churn-100", "round trip p50", |run| {
                run.report.main.round_trips = Counts([(431, 1000)].into());
            }),
            ("thrash-50", "interest swaps of a bot in 2 min", |run| {
                run.report.main.most_swaps = 4;
            }),
            ("thrash-50", "pings returned", |run| {
                run.report.main.pings_lost = 11;
            }),
            ("churn-100", "unexpected disconnects", |run| {
                run.report.unexpected_disconnects = 1;
            }),
            ("hotspot-250", "others each client has, least", |run| {
                run.report.main.players = Counts([(199, 1), (249, 99)].into());
            }),
            ("hotspot-250", "their age p95", |run| {
                run.report.main.staleness = Counts([(1, 94), (251, 6)].into());
            }),
            ("uniform-250", "server memory growth", |run| {
                run.machine.window.1.server.bytes = 111;
            }),
            ("hotspot-250", "stopped after 70 s, server memory", |run| {
                run.machine.stopped = Some((Duration::from_secs(70), MEMORY_LIMIT + (1 << 28)));
            }),
            ("uniform-250", "bots' own late inputs", |run| {
                run.report.main.inputs_missed = 2_701;
            }),
            (
                "uniform-250",
                "CPU of other programs, worst minute",
                |run| {
                    run.machine.others = 0.51;
                },
            ),
            ("uniform-250", "inputs of all bots", |run| {
                run.report.main.inputs_due = 269_999;
            }),
            ("hotspot-250", "dispersed: move_tick p95", |run| {
                let ticks = run.recovery_ticks.as_mut().expect("measured");
                ticks.ms.fill(35.1);
            }),
            ("seam-250", "age beyond the worst border, p95", |run| {
                let old = Counts([(1, 94), (251, 6)].into());
                run.report.main.beyond.entry(1).or_default().insert(0, old);
            }),
            (
                "seam-250",
                "longest between two sights of somebody",
                |run| {
                    run.report.main.longest_gap = 1001;
                },
            ),
            ("seam-250", "somebody was there twice", |run| {
                run.report.main.twice = 1;
            }),
            ("seam-250", "players that each process knows", |run| {
                run.report.known = Some(249);
            }),
            // One direction in which nobody was seen, or too few to say something.
            ("seams-250", "age beyond the worst border, p95", |run| {
                run.report.main.beyond.entry(0).or_default().remove(&3);
            }),
            ("seams-250", "age beyond the worst border, p95", |run| {
                let few = Counts([(1, 9)].into());
                run.report.main.beyond.entry(0).or_default().insert(3, few);
            }),
            ("seams-250", "links opened, over the rarest border", |run| {
                let few = Counts([(300, 9)].into());
                run.report.main.opened.entry(2).or_default().insert(1, few);
            }),
            ("seams-250", "links closed, over the rarest border", |run| {
                run.report.main.closed.remove(&2);
            }),
            ("seams-250", "players handed over", |run| {
                run.handoffs.as_mut().expect("read").times.truncate(124);
            }),
            ("seams-250", "handoff to the first input, p95", |run| {
                run.handoffs.as_mut().expect("read").times.fill(500_100);
            }),
            ("seams-250", "handoffs with a known position error", |run| {
                run.report.main.crossings = Counts([(500, 124)].into());
            }),
            (
                "seams-250",
                "position error around a handoff, worst",
                |run| {
                    run.report.main.crossings = Counts([(1, 999), (501, 1)].into());
                },
            ),
            ("seams-250", "players missing or twice", |run| {
                let wrong = vec!["a is in 2 zones".into()];
                run.handoffs.as_mut().expect("read").wrong = wrong;
            }),
            ("seams-250", "links lost", |run| {
                run.report.neighbours_lost = 1;
            }),
            ("fight-100", "zone 1: ticks, worst minute", |run| {
                run.zones.get_mut(&1).expect("there").rates[0] = 19.49;
            }),
            ("fight-100", "zone 0: move_tick p95", |run| {
                run.zones.get_mut(&0).expect("there").ms.fill(35.1);
            }),
            ("fight-100", "zone 1: round trip p95", |run| {
                let trips = Counts([(1, 940), (801, 60)].into());
                run.report.main.zone_trips.insert(1, trips);
            }),
            (
                "fight-100",
                "zone 0: strikes from beyond, worst minute",
                |run| run.attacks[1][0].strikes = 5,
            ),
            (
                "fight-100",
                "zone 1: bolts from beyond, worst minute",
                |run| run.attacks[1][1].bolts = 5,
            ),
            (
                "fight-100",
                "zone 1: Novas from beyond, worst minute",
                |run| run.attacks[1][1].novas = 5,
            ),
            ("fight-100", "zone 0: calls for a tick", |run| {
                run.attacks[1][0].calls = 1176;
            }),
            ("fight-100", "players missing or twice", |run| {
                run.handoffs = None;
            }),
        ];
        for (scenario, what, change) in cases {
            let mut run = good();
            change(&mut run);
            assert_eq!(failures(scenario, &run), [what], "{scenario}");
        }
    }

    #[test]
    fn a_busy_computer_makes_a_run_void() {
        assert!(!void(&good()));
        let mut run = good();
        run.report.main.inputs_missed = 2_701;
        assert!(void(&run), "late bots");
        run.machine.stopped = Some((WARM_UP, MEMORY_LIMIT));
        assert!(!void(&run), "late bots of a server that was stopped");
        run.machine.others = 0.51;
        assert!(void(&run), "other programs");
        let mut run = good();
        run.report.recovery = Some(Window::default());
        assert!(!void(&run), "everybody was dropped");
    }

    /// A server that answered nothing must not pass for want of bad numbers.
    #[test]
    fn nothing_measured_fails() {
        let mut run = good();
        run.report.main = Window::default();
        run.ticks = Ticks::of(&[], Duration::ZERO, Duration::ZERO);
        let failed = failures("hotspot-250", &run);
        for what in [
            "ticks, worst minute",
            "move_tick p95",
            "round trip p50",
            "round trip p95",
            "pings returned",
            "others each client has, least",
            "their age p95",
            "bots' own late inputs",
        ] {
            assert!(failed.iter().any(|line| line == what), "{what}: {failed:?}");
        }
    }

    /// Ten minutes, one core each for server and bots, and a compiler on 16
    /// for 5 s.
    #[test]
    fn a_short_burst_of_others_counts() {
        let samples: Vec<Sample> = (0..=120u32)
            .map(|i| {
                let cpu = f64::from(i) * 5.0;
                let usage = Usage { cpu, bytes: 0 };
                Sample {
                    at: Duration::from_secs(u64::from(i) * 5),
                    server: usage,
                    bots: usage,
                    computer: 2.0 * cpu + if i > 50 { 80.0 } else { 0.0 },
                }
            })
            .collect();
        assert_eq!(others(&samples[..50]), 0.0);
        assert!((others(&samples) - 80.0 / 60.0).abs() < 1e-9);
        // Stopped before a minute was over.
        assert!((others(&samples[49..53]) - 80.0 / 15.0).abs() < 1e-9);
    }

    #[test]
    fn the_computer_has_used_more_than_this_process() {
        let ours = usage(&[std::process::id()]).expect("measured");
        assert!(computer_cpu().expect("measured") > ours[0].1.cpu);
    }

    #[test]
    #[cfg(not(windows))]
    fn this_process_has_a_usage() {
        let usage = usage(&[std::process::id()]).expect("measured");
        assert!(usage[0].1.bytes > 1 << 20, "{usage:?}");
        assert!(super::usage(&[u32::MAX]).is_err());
    }
}
