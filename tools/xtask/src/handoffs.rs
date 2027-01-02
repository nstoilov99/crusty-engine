//! What the zones of a world say about the players they handed over: the logs of all
//! zones put together, and whether every player is there once.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::project::nearest_rank;
use crate::spacetime::Asker;

/// From letting go to the first input in the new zone, for 95 of 100.
pub const HANDOFF_MS: f64 = 500.0;
/// A handoff whose answer got lost takes a few seconds.
const TIMEOUT: Duration = Duration::from_secs(40);

/// `Happened` of `server/game_module/src/handoff.rs`, in its order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Happened {
    LoggedIn,
    LoggedOut,
    LetGo,
    Admitted,
    Committed,
    RolledBack,
    TakenOver,
    FirstInput,
    Lapsed,
}

impl Happened {
    const ALL: [Self; 9] = {
        use Happened::*;
        [
            LoggedIn, LoggedOut, LetGo, Admitted, Committed, RolledBack, TakenOver, FirstInput,
            Lapsed,
        ]
    };

    fn from_row(value: &Value) -> Option<Self> {
        Self::ALL.get(value[0].as_u64()? as usize).copied()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub zone: u32,
    /// In the order of its zone.
    pub id: u64,
    pub at: i64,
    pub player: String,
    /// 0 for a login or a logout.
    pub transfer: u64,
    pub what: Happened,
    /// Of `LetGo`.
    pub to: Option<u32>,
}

/// A player's rows in one zone.
#[derive(Clone, Debug, PartialEq)]
pub struct Here {
    pub zone: u32,
    pub player: String,
    pub character: u64,
    pub handoffs: u64,
}

/// What all zones know at one moment.
#[derive(Clone, Debug, Default)]
pub struct Zones {
    pub log: Vec<Entry>,
    pub players: Vec<Here>,
    /// Zone, player and character.
    pub accounts: Vec<(u32, String, u64)>,
    /// Zone and player, and for the second one where they went.
    pub transits: Vec<(u32, String)>,
    pub moved_to: BTreeMap<(u32, String), u32>,
}

/// One handoff, from the logs of both zones.
#[derive(Clone, Debug)]
pub struct Transfer {
    pub player: String,
    pub from: u32,
    pub let_go: i64,
    /// Where, and when.
    pub admitted: Option<(u32, i64)>,
    /// When the old zone knew, and whether the player was gone.
    pub ended: Option<(i64, bool)>,
    /// When the client was there again, or the player was offline.
    pub over: Option<i64>,
    pub first_input: Option<i64>,
}

fn text(value: &Value) -> String {
    // An identity comes as a list with one text.
    let text = value[0].as_str().or(value.as_str()).unwrap_or_default();
    text.trim_start_matches("0x").to_string()
}

/// Waits until nobody is under way any more. Also wakes every zone after a start of the server.
pub fn settled(ask: &Asker, databases: &[&str]) -> Result<(), String> {
    let started = Instant::now();
    for table in ["transit", "arrival"] {
        let query = format!("SELECT player FROM {table}");
        loop {
            let mut left = 0;
            for database in databases {
                left += ask.rows(database, &query)?.len();
            }
            if left == 0 {
                break;
            }
            if started.elapsed() > TIMEOUT {
                return Err(format!(
                    "{left} rows in {table} after {} s",
                    TIMEOUT.as_secs()
                ));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    Ok(())
}

impl Zones {
    /// Of the databases by their zones' numbers.
    pub fn read(ask: &Asker, databases: &[&str]) -> Result<Self, String> {
        let mut all = Self::default();
        for (database, zone) in databases.iter().zip(0..) {
            let rows = |query: &str| ask.rows(database, query);
            let number = |value: &Value| value.as_u64().unwrap_or_default();
            for row in
                rows("SELECT id, at_micros, player, transfer, what, to_zone FROM handoff_log")?
            {
                let what = Happened::from_row(&row[4]);
                all.log.push(Entry {
                    zone,
                    id: number(&row[0]),
                    at: row[1].as_i64().unwrap_or_default(),
                    player: text(&row[2]),
                    transfer: number(&row[3]),
                    what: what.ok_or_else(|| format!("the log of zone {zone} has {row}"))?,
                    // An option: the first of two cases, and its value.
                    to: row[5][1].as_u64().map(|to| to as u32),
                });
            }
            for row in rows("SELECT owner_identity, character_id, handoffs FROM player")? {
                all.players.push(Here {
                    zone,
                    player: text(&row[0]),
                    character: number(&row[1]),
                    handoffs: number(&row[2]),
                });
            }
            for row in rows("SELECT identity, character_id FROM account")? {
                all.accounts.push((zone, text(&row[0]), number(&row[1])));
            }
            for row in rows("SELECT player FROM transit")? {
                all.transits.push((zone, text(&row[0])));
            }
            for row in rows("SELECT player, zone_id FROM moved_to")? {
                all.moved_to
                    .insert((zone, text(&row[0])), number(&row[1]) as u32);
            }
        }
        Ok(all)
    }

    /// Everybody who ever logged in.
    pub fn who_played(&self) -> Vec<String> {
        let all: BTreeSet<&String> = self.log.iter().map(|entry| &entry.player).collect();
        all.into_iter().cloned().collect()
    }

    /// Every handoff by its id, and what the logs say that cannot be.
    pub fn transfers(&self) -> (BTreeMap<u64, Transfer>, Vec<String>) {
        use Happened::*;
        let mut wrong = Vec::new();
        let mut transfers = BTreeMap::new();
        let mut of: BTreeMap<u64, Vec<&Entry>> = BTreeMap::new();
        for entry in self.log.iter().filter(|entry| entry.transfer != 0) {
            of.entry(entry.transfer).or_default().push(entry);
        }
        for (id, entries) in of {
            let mut once = |what: Happened| {
                let mut all = entries.iter().filter(|entry| entry.what == what);
                let first = all.next().copied();
                if all.next().is_some() {
                    wrong.push(format!("transfer {id:x}: twice {what:?}"));
                }
                first
            };
            let [
                let_go,
                admitted,
                committed,
                rolled_back,
                taken_over,
                lapsed,
                first_input,
            ] = [
                LetGo, Admitted, Committed, RolledBack, TakenOver, Lapsed, FirstInput,
            ]
            .map(&mut once);
            let Some(let_go) = let_go else {
                wrong.push(format!("transfer {id:x}: nobody was let go"));
                continue;
            };
            let ended = match (committed, rolled_back) {
                (Some(end), None) => Some((end.at, true)),
                (None, Some(end)) => Some((end.at, false)),
                (None, None) => None,
                _ => {
                    wrong.push(format!("transfer {id:x}: committed and rolled back"));
                    None
                }
            };
            if let Some((_, gone)) = ended
                && gone != admitted.is_some()
            {
                let there = if gone { "nowhere" } else { "twice" };
                wrong.push(format!("transfer {id:x}: the player was {there}"));
            }
            if let Some(there) = admitted
                && let_go.to != Some(there.zone)
            {
                wrong.push(format!("transfer {id:x} is to {:?}: {there:?}", let_go.to));
            }
            if let Some(other) = entries.iter().find(|e| e.player != let_go.player) {
                wrong.push(format!("transfer {id:x} is of two players: {other:?}"));
            }
            // From then on one zone could be played in.
            let can_be = admitted.or(rolled_back);
            let back = can_be.and_then(|can_be| {
                // A login takes the right away.
                let login = self.log.iter().filter(|e| {
                    let after = e.zone == can_be.zone && e.id > can_be.id;
                    e.what == LoggedIn && e.player == can_be.player && after
                });
                let all = taken_over.into_iter().chain(lapsed).chain(login);
                all.map(|entry| entry.at).min()
            });
            let transfer = Transfer {
                player: let_go.player.clone(),
                from: let_go.zone,
                let_go: let_go.at,
                admitted: admitted.map(|entry| (entry.zone, entry.at)),
                ended,
                // Whoever had left is offline with the rollback.
                over: back.or(ended.and_then(|(at, gone)| (!gone).then_some(at))),
                first_input: first_input.map(|entry| entry.at),
            };
            transfers.insert(id, transfer);
        }
        (transfers, wrong)
    }

    /// Everything that is wrong once nobody is under way: a player who is missing or there
    /// twice, and a handoff that did not end as one of the two. `expected` are all who play.
    pub fn audit(&self, expected: &[String]) -> Vec<String> {
        let (transfers, mut wrong) = self.transfers();
        for (zone, player) in &self.transits {
            wrong.push(format!("{player} is in transit in zone {zone}"));
        }
        for (id, transfer) in &transfers {
            if transfer.ended.is_none() || transfer.over.is_none() {
                wrong.push(format!("transfer {id:x} did not end: {transfer:?}"));
            }
        }
        for player in expected {
            let here: Vec<&Here> = self
                .players
                .iter()
                .filter(|p| p.player == *player)
                .collect();
            let [here] = here[..] else {
                wrong.push(format!("{player} is in {} zones", here.len()));
                continue;
            };
            let accounts: Vec<_> = self.accounts.iter().filter(|a| a.1 == *player).collect();
            if accounts != [&(here.zone, player.clone(), here.character)] {
                wrong.push(format!(
                    "{player} is in {here:?} with accounts {accounts:?}"
                ));
            }
            // As a client does that knows nothing.
            let (mut at, mut steps) = (0, 0);
            while let Some(next) = self.moved_to.get(&(at, player.clone())) {
                (at, steps) = (*next, steps + 1);
                if steps > 8 {
                    break;
                }
            }
            if at != here.zone {
                wrong.push(format!("{player} is in zone {}, led to {at}", here.zone));
            }
            // One zone after the other, and each from where they were.
            let mut own: Vec<&Transfer> =
                transfers.values().filter(|t| t.player == *player).collect();
            own.sort_by_key(|transfer| transfer.let_go);
            for pair in own.windows(2) {
                let (zone, since) = match pair[0].admitted {
                    Some((zone, at)) => (zone, Some(at)),
                    None => (pair[0].from, pair[0].ended.map(|(at, _)| at)),
                };
                if pair[1].from != zone || since.is_none_or(|since| since > pair[1].let_go) {
                    wrong.push(format!("{player} was in two zones: {pair:?}"));
                }
            }
            let last = own.last().map_or(here.zone, |last| {
                last.admitted.map_or(last.from, |(zone, _)| zone)
            });
            let over = own.iter().filter(|t| t.admitted.is_some()).count() as u64;
            if last != here.zone || over != here.handoffs {
                let they = format!("{player} went over {over} times, last to {last}");
                wrong.push(format!("{they}, and is {here:?}"));
            }
        }
        wrong
    }
}

/// From letting go to `end`, in microseconds.
pub fn times(transfers: &BTreeMap<u64, Transfer>, end: fn(&Transfer) -> Option<i64>) -> Vec<i64> {
    let time = |t: &Transfer| end(t).map(|end| end - t.let_go);
    transfers.values().filter_map(time).collect()
}

/// In ms, that which `part` of them does not exceed.
pub fn percentile(mut micros: Vec<i64>, part: f64) -> Option<f64> {
    micros.sort_unstable();
    nearest_rank(&micros, part).map(|micros| micros as f64 / 1e3)
}

/// The variants of an enum of the server's `handoff.rs`, in the order that gives them their
/// numbers in a query.
#[cfg(test)]
pub fn server_variants(of: &str) -> Vec<&'static str> {
    let server = include_str!("../../../server/game_module/src/handoff.rs");
    let (_, after) = server
        .split_once(&format!("pub enum {of} {{"))
        .expect("there");
    let (names, _) = after.split_once('}').expect("it ends");
    let names = names.lines().map(str::trim);
    names
        .filter(|line| !line.is_empty() && !line.starts_with("///"))
        .map(|line| line.trim_end_matches(','))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::Happened::*;
    use super::*;

    /// The log has only a number for it.
    #[test]
    fn what_happened_is_read_in_the_order_of_the_server() {
        let names = server_variants("Happened");
        assert_eq!(names, Happened::ALL.map(|what| format!("{what:?}")));
    }

    /// One player who goes from zone 0 to zone 1, is refused on the way back, and is there.
    fn good() -> Zones {
        let back = 1 << 48 | 1;
        let log = [
            (0, 10, 0, LoggedIn),
            (0, 20, 1, LetGo),
            (1, 30, 1, Admitted),
            (0, 40, 1, Committed),
            (1, 50, 1, TakenOver),
            (1, 60, 1, FirstInput),
            (1, 70, back, LetGo),
            (1, 80, back, RolledBack),
            (1, 90, back, TakenOver),
        ];
        let log = log
            .iter()
            .zip(0..)
            .map(|(&(zone, at, transfer, what), id)| Entry {
                zone,
                id,
                at,
                player: "a".into(),
                transfer,
                what,
                to: (what == LetGo).then_some(1 - zone),
            });
        Zones {
            log: log.collect(),
            players: vec![Here {
                zone: 1,
                player: "a".into(),
                character: 7,
                handoffs: 1,
            }],
            accounts: vec![(1, "a".into(), 7)],
            transits: vec![],
            moved_to: [((0, "a".to_string()), 1)].into(),
        }
    }

    #[test]
    fn a_player_who_is_there_once_is_all_right() {
        let zones = good();
        assert_eq!(zones.audit(&["a".into()]), [""; 0]);
        let (transfers, _) = zones.transfers();
        let first = &transfers[&1];
        assert_eq!((first.over, first.first_input), (Some(50), Some(60)));
    }

    /// Each change of a good world, and a part of what the audit has to say then.
    #[test]
    fn whoever_is_missing_or_twice_is_found() {
        type Change = fn(&mut Zones);
        let cases: [(&str, Change); 13] = [
            ("is to None", |z| z.log[1].to = None),
            ("in 0 zones", |z| z.players.clear()),
            ("in 2 zones", |z| {
                let here = z.players[0].clone();
                z.players.push(Here { zone: 0, ..here });
            }),
            ("accounts", |z| z.accounts.push((0, "a".into(), 7))),
            ("accounts", |z| z.accounts[0].2 = 8),
            ("in transit", |z| z.transits.push((0, "a".into()))),
            ("led to 0", |z| z.moved_to.clear()),
            ("nowhere", |z| _ = z.log.remove(2)),
            ("was twice", |z| z.log[7].what = Admitted),
            ("did not end", |z| _ = z.log.remove(3)),
            ("twice Admitted", |z| z.log[3].what = Admitted),
            ("two zones", |z| z.log[6].at = 25),
            ("went over 1 times", |z| z.players[0].handoffs = 2),
        ];
        for (expected, change) in cases {
            let mut zones = good();
            change(&mut zones);
            if expected == "was twice" {
                // Admitted and rolled back.
                zones.log[8].what = RolledBack;
            }
            let wrong = zones.audit(&["a".into()]);
            assert!(
                wrong.iter().any(|w| w.contains(expected)),
                "{expected}: {wrong:?}"
            );
        }
    }

    #[test]
    fn a_percentile_is_one_of_the_times() {
        let times = || (1..=100).rev().map(|ms| ms * 1000).collect();
        assert_eq!(percentile(times(), 0.95), Some(95.0));
        assert_eq!(percentile(times(), 1.0), Some(100.0));
        assert_eq!(percentile(vec![3000], 0.5), Some(3.0));
        assert_eq!(percentile(vec![], 0.5), None);
    }
}
