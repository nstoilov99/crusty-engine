//! `cargo xtask handoff-check`: no crash and no publish loses a player or doubles one.
//!
//! Fifty players (`tools/net_bots`, `crowd`) cross the border of two zones in the same
//! moment: a closed border holds them all at its wall, and then it opens. First in peace, for
//! how long that takes. Then the server is killed a little later each time, so that some calls
//! did not run yet and some results are not back. Then the players go back and forth all the
//! time while one of the zones gets another build of the module, which disconnects its
//! clients or does not. After each round the logs and the rows of all zones must fit, see
//! [`crate::handoffs`].

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;

use crate::at;
use crate::handoffs::{HANDOFF_MS, Transfer, Zones, percentile, settled, times};
use crate::process::stop;
use crate::project::{build_tool, cargo, root, target_dir};
use crate::spacetime::{Asker, Server, Throwaway, check_cli};
use crate::world::{Division, Filler, publish};

const USAGE: &str = "usage: cargo xtask handoff-check [--kills <n>]";

const PLAYERS: usize = 50;
/// For the crowd to come, to get somewhere and to leave, and for a zone to say so.
const TIMEOUT: Duration = Duration::from_secs(40);
/// What the roadmap asks for. Fewer are a look.
const KILLS: u32 = 20;
/// The kills are spread over this, from when the first player is let go. On a calm machine the
/// last of the 50 handoffs is over after some 60 ms.
const KILL_WITHIN: Duration = Duration::from_millis(60);
/// Crossings in peace.
const CALM: u32 = 6;
/// How often both zones may get another build, and the first one again, until every case
/// was hit.
const PUBLISHES: u32 = 6;
const HOPPING: Duration = Duration::from_secs(2);
/// With the time in which the server is down.
const IN_TRANSIT_MS: f64 = 5000.0;
/// The number of `BorderState::Full`.
const FULL: usize = 1;
/// A player who comes back stands where the rows had them, but for a falling centimetre.
const SAME_PLACE_M: f32 = 0.05;

/// As `crowd` tells it.
#[derive(Deserialize)]
struct Came {
    player: String,
    zone: u32,
    pos: [f32; 3],
}

struct Crowd {
    process: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    came: Vec<Came>,
    /// How many connections ended.
    lost: usize,
}

impl Crowd {
    /// They have gathered in the zone `from` when this returns.
    fn gather(check: &Check, from: u32) -> Result<Self, String> {
        let log = check.run.dir.join("crowd.log");
        let log = fs::File::options()
            .create(true)
            .append(true)
            .open(&log)
            .map_err(at(&log))?;
        let mut process = Command::new(&check.crowd)
            .args([&check.run.server.url(), check.zones[0]])
            .args([PLAYERS.to_string(), from.to_string()])
            // Where the SDK keeps their logins.
            .envs([("HOME", &check.run.dir), ("USERPROFILE", &check.run.dir)])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log)
            .spawn()
            .map_err(|e| format!("crowd: {e}"))?;
        let (line, lines) = channel();
        let stdout = process.stdout.take().ok_or("crowd has no output")?;
        std::thread::spawn(move || {
            for text in BufReader::new(stdout).lines().map_while(Result::ok) {
                if line.send(text).is_err() {
                    break;
                }
            }
        });
        let mut crowd = Self {
            stdin: process.stdin.take(),
            process,
            lines,
            came: Vec::new(),
            lost: 0,
        };
        crowd.wait_for("gathered")?;
        Ok(crowd)
    }

    fn wait_for(&mut self, word: &str) -> Result<(), String> {
        let until = Instant::now() + TIMEOUT;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let line = self.lines.recv_timeout(left);
            let line = line.map_err(|e| format!("the players are not {word}: {e}"))?;
            match line.strip_prefix("in ") {
                Some(came) => self.came = serde_json::from_str(came).map_err(|e| e.to_string())?,
                None if line == "lost" => self.lost += 1,
                None if line == word => return Ok(()),
                None => {}
            }
        }
    }

    fn tell(&mut self, word: &str) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("they are leaving")?;
        writeln!(stdin, "{word}").map_err(|e| format!("crowd: {e}"))
    }

    /// How many connections have ended until now.
    fn lost(&mut self) -> usize {
        let lines = self.lines.try_iter();
        self.lost += lines.filter(|line| line == "lost").count();
        self.lost
    }

    fn leave(mut self) -> Result<(), String> {
        drop(self.stdin.take());
        match crate::process::wait(&mut self.process, TIMEOUT)? {
            Some(status) if status.success() => Ok(()),
            other => Err(format!("the crowd ended with {other:?}")),
        }
    }
}

impl Drop for Crowd {
    fn drop(&mut self) {
        // The number of one that has ended may be another program's.
        if let Ok(None) = self.process.try_wait() {
            stop(&mut self.process);
        }
    }
}

/// Transfers that were under way at a fault.
#[derive(Clone, Copy, Debug, Default)]
struct Hit {
    /// Let go, and the new zone had not run the call.
    call: usize,
    /// Run, and the old zone did not know.
    result: usize,
}

impl Hit {
    /// Of those that `is` one of, by a fault that began and ended then.
    fn of(
        transfers: &BTreeMap<u64, Transfer>,
        (from, to): (i64, i64),
        is: impl Fn(&Transfer) -> bool,
    ) -> Self {
        let under_way =
            |t: &&Transfer| is(t) && t.let_go < from && t.ended.is_none_or(|(ended, _)| ended > to);
        let all: Vec<_> = transfers.values().filter(under_way).collect();
        // A refusal leaves no trace in the new zone. It is that of a call that came too late.
        let ran = |t: &&&Transfer| t.admitted.is_some_and(|(_, at)| at < from);
        let result = all.iter().filter(ran).count();
        Self {
            call: all.len() - result,
            result,
        }
    }

    fn add(&mut self, other: Self) {
        self.call += other.call;
        self.result += other.result;
    }

    fn both(self) -> bool {
        self.call > 0 && self.result > 0
    }
}

impl std::fmt::Display for Hit {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let Self { call, result } = self;
        write!(
            f,
            "{call} calls had not run and {result} results were not back"
        )
    }
}

struct Check<'a> {
    run: &'a Throwaway,
    ask: Asker,
    zones: Vec<&'a str>,
    crowd: PathBuf,
}

fn now_micros() -> i64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.unwrap_or_default().as_micros() as i64
}

impl Check<'_> {
    fn server(&self) -> &Server {
        &self.run.server
    }

    /// A zone without room has closed borders.
    fn let_in(&self, zone: u32, players: u32) -> Result<(), String> {
        let limit = [players.to_string()];
        self.server()
            .call(self.zones[zone as usize], "set_player_limit", &limit)
    }

    fn wait_until(
        &self,
        what: &str,
        done: impl Fn() -> Result<bool, String>,
    ) -> Result<(), String> {
        let started = Instant::now();
        while !done()? {
            if started.elapsed() > TIMEOUT {
                return Err(format!("{what} after {} s", TIMEOUT.as_secs()));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }

    /// All walk to the other zone and wait at the wall.
    fn at_the_wall(&self, from: u32) -> Result<Crowd, String> {
        let to = 1 - from;
        let mut crowd = Crowd::gather(self, from)?;
        self.let_in(to, 0)?;
        self.wait_until("the border is open", || {
            let query = format!("SELECT state FROM border WHERE zone_id = {to}");
            let rows = self.ask.rows(self.zones[from as usize], &query)?;
            // The number of the variant, and what is in it.
            Ok(rows.first().is_some_and(|row| row[0][0] == FULL))
        })?;
        crowd.tell("walk")?;
        crowd.wait_for("at the wall")?;
        Ok(crowd)
    }

    /// Opens the border, and returns when the first player is under way.
    fn open(&self, from: u32) -> Result<(), String> {
        self.let_in(1 - from, 250)?;
        self.wait_until("nobody was let go", || {
            let rows = self
                .ask
                .rows(self.zones[from as usize], "SELECT transfer FROM transit")?;
            Ok(!rows.is_empty())
        })
    }

    /// Where the rows have each player.
    fn places(&self) -> Result<BTreeMap<String, (u32, [f32; 3])>, String> {
        let mut places = BTreeMap::new();
        for (zone, number) in self.zones.iter().zip(0..) {
            for row in self
                .ask
                .rows(zone, "SELECT owner_identity, x, y, z FROM own_player")?
            {
                let player = row[0][0].as_str().unwrap_or_default();
                let at = [1, 2, 3].map(|i| row[i].as_f64().unwrap_or(f64::NAN) as f32);
                places.insert(player.trim_start_matches("0x").to_string(), (number, at));
            }
        }
        Ok(places)
    }

    /// The logs and the rows, which must fit.
    fn audit(&self, players: &[String]) -> Result<Zones, String> {
        settled(&self.ask, &self.zones)?;
        let zones = Zones::read(&self.ask, &self.zones)?;
        let wrong = zones.audit(players);
        match wrong.is_empty() {
            true => Ok(zones),
            false => Err(format!("the zones do not fit:\n  {}", wrong.join("\n  "))),
        }
    }

    /// Kills the server that long after the first player was let go, and starts it again.
    /// Returns from when to when it was down.
    fn kill_after(&self, delay: Duration) -> Result<(i64, i64), String> {
        std::thread::sleep(delay);
        self.server().end_by_pid_file(false)?;
        let killed = now_micros();
        if !self.server().start(false)? {
            return Err("the server was still there after the kill".into());
        }
        Ok((killed, now_micros()))
    }

    /// Gives a zone another build. Returns from when to when nothing ran in it.
    fn publish(&self, zone: u32, module: &Path) -> Result<(i64, i64), String> {
        let database = self.zones[zone as usize];
        self.server().publish_file(module, database)?;
        let query = format!("SELECT database FROM zone WHERE zone_id = {zone}");
        let rows = self.ask.rows(database, &query)?;
        let id = rows.first().and_then(|row| row[0][0].as_str());
        let id = id
            .ok_or("a zone without a database")?
            .trim_start_matches("0x");
        let log = self.server().log()?;
        let last = |what: &str| {
            let line = log
                .lines()
                .rev()
                .find(|l| l.contains(what) && l.contains(id));
            let at = line.and_then(|line| today(line, now_micros()));
            at.ok_or_else(|| format!("the server's log has no '{what}' for zone {zone}"))
        };
        Ok((last("publishing `")?, last("Database updated, ")?))
    }
}

/// The time at the start of a line of the server's log, `2027-01-01T10:50:53.527383Z`, which
/// is less than a day ago.
fn today(line: &str, now: i64) -> Option<i64> {
    const DAY: i64 = 86_400_000_000;
    let (time, _) = line.split_once('T')?.1.split_once('Z')?;
    let mut parts = time.split(':');
    let hours: i64 = parts.next()?.parse().ok()?;
    let minutes: i64 = parts.next()?.parse().ok()?;
    let seconds: f64 = parts.next()?.parse().ok()?;
    let at = now - now % DAY + (hours * 60 + minutes) * 60_000_000 + (seconds * 1e6) as i64;
    Some(if at > now { at - DAY } else { at })
}

/// The module as it is, and with a table more.
fn builds(dir: &Path) -> Result<[PathBuf; 2], String> {
    let module = root().join("server/game_module");
    let target = target_dir(&module)?;
    let built = target.join("wasm32-unknown-unknown/release/game_module.wasm");
    let build = |features: &[&str], name: &str| {
        let mut command = cargo();
        command
            .current_dir(&module)
            .args(["build", "--release", "--target"]);
        command.arg("wasm32-unknown-unknown").args(features);
        match command.status().map_err(|e| format!("cargo: {e}"))? {
            status if status.success() => {}
            status => return Err(format!("the module does not build ({status})")),
        }
        let copy = dir.join(name);
        fs::copy(&built, &copy).map_err(at(&built))?;
        Ok(copy)
    };
    Ok([
        build(&[], "plain.wasm")?,
        build(&["--features", "another_build"], "another.wasm")?,
    ])
}

pub fn run(args: &[String]) -> Result<bool, String> {
    let kills = match args {
        [] => KILLS,
        [flag, n] if flag == "--kills" => n.parse().map_err(|_| USAGE)?,
        _ => return Err(USAGE.into()),
    };
    const WORLD: &str = "handoff-check";
    check_cli(root())?;
    let run = Throwaway::new(WORLD)?;
    // On disk, for the kills.
    run.server.start(false)?;
    let filler = Filler::build(true, Division::Many, WORLD)?;
    let builds = builds(&run.dir)?;
    publish(&run.server, &filler, false)?;
    let check = Check {
        run: &run,
        ask: run.server.asker()?,
        zones: filler.databases().iter().map(|d| d.name.as_str()).collect(),
        crowd: build_tool("net_bots", "crowd", true)?,
    };
    let bar = |what: &str, value: Option<f64>, most: f64| {
        let held = value.is_some_and(|value| value <= most);
        let value = value.map_or("not measured".into(), |value| format!("{value:.1}"));
        let mark = if held { "ok" } else { "FAILED" };
        println!("{what}: {value} ms, at most {most} ms  {mark}");
        held
    };

    for round in 0..CALM {
        let mut crowd = check.at_the_wall(round % 2)?;
        check.open(round % 2)?;
        crowd.wait_for("over")?;
        crowd.leave()?;
    }
    let players: Vec<String> = check.places()?.into_keys().collect();
    if players.len() != PLAYERS {
        return Err(format!("{} players in place of {PLAYERS}", players.len()));
    }
    let (peace, _) = check.audit(&players)?.transfers();
    // Those into the zone they gather in are single ones.
    let at_once = |t: &Transfer| {
        let close = |other: &&Transfer| (other.let_go - t.let_go).abs() < 100_000;
        peace.values().filter(close).count() >= PLAYERS / 2
    };
    let crossings: BTreeMap<u64, Transfer> = peace
        .iter()
        .filter(|(_, t)| at_once(t))
        .map(|(id, t)| (*id, t.clone()))
        .collect();
    println!(
        "{} handoffs in {CALM} crossings of {PLAYERS}",
        crossings.len()
    );
    if crossings.len() < PLAYERS * CALM as usize {
        return Err("they did not cross together".into());
    }
    let first_input = || times(&crossings, |t| t.first_input);
    let p50 = percentile(first_input(), 0.5).unwrap_or(f64::NAN);
    println!("to the first input, p50: {p50:.1} ms");
    let mut passed = bar(
        "to the first input, p95",
        percentile(first_input(), 0.95),
        HANDOFF_MS,
    );

    let (mut hit, mut longest, mut down) = (Hit::default(), 0, 0);
    let mut before: Option<BTreeMap<String, (u32, [f32; 3])>> = None;
    let mut known = peace;
    for round in 0..kills {
        let from = round % 2;
        let crowd = check.at_the_wall(from)?;
        if let Some(places) = before.take() {
            stand_where_they_were(&crowd.came, &places)?;
        }
        check.open(from)?;
        let fault = check.kill_after(KILL_WITHIN * round / kills.max(1))?;
        drop(crowd);
        let (all, _) = check.audit(&players)?.transfers();
        before = Some(check.places()?);
        let new: BTreeMap<u64, Transfer> = all
            .iter()
            .filter(|(id, _)| !known.contains_key(id))
            .map(|(id, t)| (*id, t.clone()))
            .collect();
        known = all;
        let this = Hit::of(&new, fault, |_| true);
        hit.add(this);
        let time = times(&new, |t| t.over)
            .into_iter()
            .max()
            .unwrap_or_default();
        longest = longest.max(time);
        down = down.max(fault.1 - fault.0);
        println!(
            "kill {}: {this}; down {} ms, in transit at most {} ms",
            round + 1,
            (fault.1 - fault.0) / 1000,
            time / 1000
        );
    }
    if let Some(places) = before {
        let crowd = Crowd::gather(&check, 0)?;
        stand_where_they_were(&crowd.came, &places)?;
        crowd.leave()?;
    }
    println!("the server was down for at most {} ms", down / 1000);
    passed &= bar(
        "in transit over a kill, longest",
        Some(longest as f64 / 1e3),
        IN_TRANSIT_MS,
    );
    if !hit.both() {
        println!("FAILED  the kills hit {hit:?}, and have to hit both");
        passed = false;
    }

    // What was under way when a zone got another build: with its clients connected or not,
    // and for the old zone or the new one.
    let mut hits = [[Hit::default(); 2]; 2];
    // A zone has answered most of what it ran before it is replaced, so for the new one a
    // result that is not back is rare.
    let all_hit = |hits: &[[Hit; 2]; 2]| hits.iter().all(|[old, new]| old.both() && new.call > 0);
    let (mut longest, mut rounds) = (0, 0);
    while !all_hit(&hits) {
        if rounds == PUBLISHES {
            println!("FAILED  {rounds} rounds of publishes did not hit every case: {hits:?}");
            return Ok(false);
        }
        rounds += 1;
        for zone in [0, 1] {
            let mut crowd = Crowd::gather(&check, 0)?;
            crowd.tell("hop")?;
            let mut faults = Vec::new();
            // To take the table away again disconnects.
            for (module, disconnects) in [(&builds[1], false), (&builds[0], true)] {
                // Long enough to go on hopping, or to come back and do.
                std::thread::sleep(HOPPING);
                let lost = crowd.lost();
                let fault = check.publish(zone, module)?;
                std::thread::sleep(HOPPING);
                let lost = crowd.lost() - lost;
                if disconnects != (lost > 0) {
                    return Err(format!(
                        "{lost} connections ended, and that the build ends them is {disconnects}"
                    ));
                }
                faults.push((fault, lost));
            }
            crowd.leave()?;
            let (all, _) = check.audit(&players)?.transfers();
            for (disconnects, (fault, lost)) in faults.into_iter().enumerate() {
                let old = Hit::of(&all, fault, |t| t.from == zone);
                let new = Hit::of(&all, fault, |t| t.from != zone);
                hits[disconnects][0].add(old);
                hits[disconnects][1].add(new);
                let over = |t: &Transfer| t.over.filter(|over| *over > fault.1);
                let under_way = all.values().filter(|t| t.let_go < fault.0);
                let time = under_way.filter_map(|t| Some(over(t)? - t.let_go)).max();
                longest = longest.max(time.unwrap_or_default());
                let after = |t: &&Transfer| (fault.1..fault.1 + 2_000_000).contains(&t.let_go);
                let goes_on = all.values().filter(after).count();
                println!(
                    "zone {zone} anew, {lost} connections ended: as the old zone {old}, as the \
                     new one {new}; it stood still for {} ms, and 2 s later {goes_on} handoffs \
                     more had begun",
                    (fault.1 - fault.0) / 1000
                );
                if goes_on == 0 {
                    return Err("nobody was handed over after that".into());
                }
            }
        }
    }
    passed &= bar(
        "in transit over a publish, longest",
        Some(longest as f64 / 1e3),
        IN_TRANSIT_MS,
    );
    if kills < KILLS {
        println!("{kills} kills are a look, the check has {KILLS}");
    }
    Ok(passed)
}

/// Whoever logged in after the kill was where the rows had them.
fn stand_where_they_were(
    came: &[Came],
    places: &BTreeMap<String, (u32, [f32; 3])>,
) -> Result<(), String> {
    for came in came {
        let place = places.get(&came.player);
        let same = |&(zone, at): &(u32, [f32; 3])| {
            let near = at
                .iter()
                .zip(came.pos)
                .all(|(a, b)| (a - b).abs() < SAME_PLACE_M);
            zone == came.zone && near
        };
        if !place.is_some_and(same) {
            let (zone, pos) = (came.zone, came.pos);
            return Err(format!(
                "somebody came back in zone {zone} at {pos:?}, and not at {place:?}"
            ));
        }
    }
    match came.len() {
        PLAYERS => Ok(()),
        n => Err(format!("{n} players came back")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handoffs::server_variants;

    #[test]
    fn a_full_border_has_the_number_of_the_server() {
        assert_eq!(server_variants("BorderState")[FULL], "Full");
    }

    #[test]
    fn the_time_of_a_line_in_the_servers_log() {
        // 2027-01-01 10:50:53.527383
        let at = 1_798_800_653_527_383;
        let line = "2027-01-01T10:50:53.527383Z  INFO x: Database updated, c200";
        assert_eq!(today(line, at + 5), Some(at));
        // After midnight.
        let line = "2026-12-31T23:59:59.000000Z  INFO";
        let midnight = at - at % 86_400_000_000;
        assert_eq!(today(line, midnight + 7), Some(midnight - 1_000_000));
        assert_eq!(today("no time", at), None);
    }

    #[test]
    fn a_fault_hits_calls_and_results() {
        let transfer = |let_go, admitted: Option<i64>, ended| Transfer {
            player: "a".into(),
            from: 0,
            let_go,
            admitted: admitted.map(|at| (1, at)),
            ended: Some((ended, admitted.is_some())),
            over: None,
            first_input: None,
        };
        let all = [
            // Before it, and after it.
            transfer(1, Some(2), 3),
            transfer(30, Some(32), 33),
            transfer(5, Some(25), 26),
            transfer(6, None, 27),
            transfer(7, Some(8), 28),
        ];
        let all: BTreeMap<u64, Transfer> = (0..).zip(all).collect();
        let hit = Hit::of(&all, (10, 20), |_| true);
        assert_eq!((hit.call, hit.result), (2, 1));
        assert!(!Hit::of(&all, (10, 20), |t| t.from == 1).both());
    }
}
