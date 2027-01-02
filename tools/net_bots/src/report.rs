//! What a process of bots counts. `tools/xtask/src/server_gate.rs` reads it
//! and adds the processes of a run up.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::time::{Duration, Instant};

use game_client_net::prediction::AckCheck;
use serde::Serialize;

pub const INPUT_INTERVAL: Duration = Duration::from_millis(50); // 20 Hz
/// An input sent later than this has missed its deadline.
const INPUT_TOLERANCE: Duration = Duration::from_millis(25);
/// The gate limits interest swaps per 120 s.
pub const SWAP_WINDOW: Duration = Duration::from_secs(120);

#[derive(Serialize)]
pub struct Report {
    pub main: Window,
    /// After the hotspot dispersed.
    pub recovery: Option<Window>,
    /// In the whole run, the warm-up included.
    pub unexpected_disconnects: u64,
    /// And of zones that a bot looked into.
    pub neighbours_lost: u64,
    /// `seam`: the players that this process had heard of when the window began.
    pub known: u64,
}

/// How often each value was seen.
type Counts = BTreeMap<u64, u64>;
/// By the zone of the client and the one that it looks into.
type Borders<T> = BTreeMap<u32, BTreeMap<u32, T>>;

#[derive(Default, Serialize)]
pub struct Window {
    /// Answered pings, in tenths of a millisecond.
    pub round_trips: Counts,
    /// Pings without an answer when the next one was due, 2 s later.
    pub pings_lost: u64,
    pub inputs_due: u64,
    pub inputs_missed: u64,
    /// Once a second and bot: the other online players it has in full detail.
    pub players: Counts,
    /// And how old each living one's state is, in milliseconds.
    pub staleness: Counts,
    /// Of one bot in one [`SWAP_WINDOW`].
    pub most_swaps: u32,
    /// States the server sent for a client's own player.
    pub acks: u64,
    /// How far each of them that did not match the prediction moved the newest
    /// predicted position, in millimetres.
    pub corrections: Counts,
    /// Those of all `acks` that answered no open input: the server moved the
    /// player on without one, or lags by more than the 2 s the client keeps.
    pub acks_off_record: u64,
    /// The largest position error around each handoff, in millimetres: see [`Crossings`].
    pub crossings: Counts,
    /// The round trips to each zone, by those who play in it.
    pub zone_trips: BTreeMap<u32, Counts>,
    /// As `staleness`, of players in other zones than the client's own. For `seam` of all
    /// who should be there, in each look: who is not is as old as the time since they were.
    pub beyond: Borders<Counts>,
    /// `seam`: the longest time between two sights of somebody, in milliseconds.
    pub longest_gap: u64,
    /// How often somebody was there twice.
    pub twice: u64,
    /// How long it took from when a bot wanted to look into a zone until its link could be
    /// used, in milliseconds. Somebody need not be there.
    pub opened: Borders<Counts>,
    pub closed: Borders<u64>,
}

impl Window {
    pub fn round_trip(&mut self, zone_id: u32, micros: u64) {
        for trips in [
            &mut self.round_trips,
            self.zone_trips.entry(zone_id).or_default(),
        ] {
            *trips.entry(micros / 100).or_default() += 1;
        }
    }

    pub fn beyond(&mut self, (own, zone): (u32, u32), age: Duration) {
        let ages = self.beyond.entry(own).or_default().entry(zone).or_default();
        *ages.entry(age.as_millis() as u64).or_default() += 1;
    }

    /// One's own zone and the one looked into, as in [`Self::beyond`].
    pub fn opened(&mut self, (own, zone): (u32, u32), after: Duration) {
        let times = self.opened.entry(own).or_default().entry(zone).or_default();
        *times.entry(after.as_millis() as u64).or_default() += 1;
    }

    pub fn closed(&mut self, (own, zone): (u32, u32)) {
        *self.closed.entry(own).or_default().entry(zone).or_default() += 1;
    }

    /// An input that was due, sent this late. `Duration::MAX`: never.
    pub fn input(&mut self, late: Duration) {
        self.inputs_due += 1;
        self.inputs_missed += u64::from(late > INPUT_TOLERANCE);
    }

    pub fn ack(&mut self, check: AckCheck) {
        self.acks += 1;
        self.acks_off_record += u64::from(!check.on_record);
        if let Some(jump) = check.jump {
            let millimetres = (jump * 1000.0).round() as u64;
            *self.corrections.entry(millimetres).or_default() += 1;
        }
    }

    pub fn crossing(&mut self, off: f32) {
        let millimetres = (off * 1000.0).round() as u64;
        *self.crossings.entry(millimetres).or_default() += 1;
    }

    pub fn players(&mut self, count: usize, ages_micros: impl Iterator<Item = u64>) {
        *self.players.entry(count as u64).or_default() += 1;
        for age in ages_micros {
            *self.staleness.entry(age / 1000).or_default() += 1;
        }
    }
}

/// How far the prediction was off around the handoffs of one player: at the input that the
/// server answered, or as the newest place was corrected, whichever is more.
#[derive(Default)]
pub struct Crossings {
    /// The checks that a handoff can still need.
    checks: VecDeque<(Instant, f32)>,
    /// Handoffs that are not measured yet.
    changed: VecDeque<Instant>,
}

/// So long before and after a zone gives the player back.
const AROUND: (Duration, Duration) = (Duration::from_secs(1), Duration::from_secs(2));

impl Crossings {
    pub fn check(&mut self, now: Instant, check: AckCheck) {
        self.checks.push_back((now, check.off()));
    }

    pub fn handed_over(&mut self, now: Instant) {
        self.changed.push_back(now);
    }

    /// The next handoff whose time is over, and how far off it was. To be asked all the time.
    /// One without an answer after it says nothing.
    pub fn measured(&mut self, now: Instant) -> Option<(Instant, f32)> {
        // Before the loop, which may leave a handoff there each time.
        let oldest = self.changed.front().copied().unwrap_or(now);
        while (self.checks.front()).is_some_and(|(when, _)| *when + AROUND.0 < oldest) {
            self.checks.pop_front();
        }
        while let Some(at) = self.changed.pop_front() {
            if now < at + AROUND.1 {
                self.changed.push_front(at);
                return None;
            }
            // By when they were, and not by when this is asked: a busy bot asks late.
            let around = |when: Instant| when + AROUND.0 >= at && when <= at + AROUND.1;
            let checks = self.checks.iter().filter(|(when, _)| around(*when));
            if checks.clone().any(|(when, _)| *when > at) {
                return Some((at, checks.fold(0.0, |most, (_, off)| most.max(*off))));
            }
        }
        None
    }
}

/// Whom a client should see all the time, and when it last did.
pub struct Presence<Who>(HashMap<Who, Instant>);

impl<Who> Default for Presence<Who> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

/// What one look at them says.
#[derive(Debug, Default, PartialEq)]
pub struct Look<Who> {
    /// The longest time that somebody was not seen for, up to now.
    pub longest: Duration,
    /// Who is there more than once.
    pub twice: u64,
    /// Who is not there, and for how long.
    pub missing: Vec<(Who, Duration)>,
}

impl<Who: Copy + Eq + Hash> Presence<Who> {
    /// `known` are all who should be there. `from` is when it began to count.
    pub fn look(
        &mut self,
        known: impl IntoIterator<Item = Who>,
        there: &[Who],
        from: Instant,
        now: Instant,
    ) -> Look<Who> {
        let mut look = Look {
            longest: Duration::ZERO,
            twice: 0,
            missing: Vec::new(),
        };
        let now_there: HashSet<Who> = there.iter().copied().collect();
        look.twice = (there.len() - now_there.len()) as u64;
        for who in known {
            let last = self.0.entry(who).or_insert(from);
            // Somebody who was gone between two looks is not noticed, and somebody who
            // is back counts until this look: at most one interval too long.
            let gap = now.saturating_duration_since((*last).max(from));
            look.longest = look.longest.max(gap);
            match now_there.contains(&who) {
                true => *last = now,
                false => look.missing.push((who, gap)),
            }
        }
        look
    }

    /// The longest time that somebody was not seen for, when the looks ended.
    pub fn at_the_end(&self, to: Instant) -> Duration {
        let gaps = self.0.values();
        let gaps = gaps.map(|last| to.saturating_duration_since(*last));
        gaps.max().unwrap_or_default()
    }
}

/// `first` is the next slot of a bot's fixed 20 Hz grid. Returns how many slots
/// went by entirely, the slot that is due now, and the one after it; nothing
/// before `first`. No slot is made up for: the server would drop the burst.
pub fn input_slots(first: Instant, now: Instant) -> Option<(u32, Instant, Instant)> {
    let late = now.checked_duration_since(first)?;
    let skipped = (late.as_micros() / INPUT_INTERVAL.as_micros()) as u32;
    let due = first + INPUT_INTERVAL * skipped;
    Some((skipped, due, due + INPUT_INTERVAL))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_stay_on_their_grid() {
        let first = Instant::now();
        let after = |ms| first + Duration::from_millis(ms);
        assert_eq!(input_slots(after(1), first), None, "not due yet");
        assert_eq!(input_slots(first, first), Some((0, first, after(50))));
        // Late, but the next one is due at its own time all the same.
        assert_eq!(input_slots(first, after(49)), Some((0, first, after(50))));
        // Two slots went by without an input.
        assert_eq!(
            input_slots(first, after(120)),
            Some((2, after(100), after(150)))
        );
    }

    #[test]
    fn a_late_input_misses() {
        let mut window = Window::default();
        for late in [0, 25] {
            window.input(Duration::from_millis(late));
        }
        assert_eq!((window.inputs_due, window.inputs_missed), (2, 0));
        window.input(Duration::from_millis(26));
        window.input(Duration::MAX);
        assert_eq!((window.inputs_due, window.inputs_missed), (4, 2));
    }

    #[test]
    fn the_worst_around_a_handoff_counts() {
        let first = Instant::now();
        let at = |ms| first + Duration::from_millis(ms);
        let check = |error, jump| AckCheck {
            on_record: true,
            error,
            jump,
        };
        let mut crossings = Crossings::default();
        crossings.check(at(900), check(9.0, None));
        crossings.check(at(1100), check(0.1, Some(0.3)));
        crossings.handed_over(at(2000));
        assert_eq!(crossings.measured(at(3999)), None);
        crossings.check(at(3990), check(0.2, Some(0.1)));
        assert_eq!(crossings.measured(at(4000)), Some((at(2000), 0.3)));
        assert_eq!(crossings.measured(at(4002)), None);
        crossings.handed_over(at(5000));
        assert_eq!(crossings.measured(at(7100)), None, "nobody answered");
        // Asked late, and with the next handoff already there.
        crossings.check(at(9050), check(0.4, None));
        crossings.handed_over(at(10_000));
        assert_eq!(crossings.measured(at(10_100)), None);
        crossings.check(at(10_500), check(0.1, None));
        crossings.handed_over(at(11_600));
        crossings.check(at(12_050), check(0.7, None));
        assert_eq!(crossings.measured(at(13_700)), Some((at(10_000), 0.4)));
        assert_eq!(crossings.measured(at(13_700)), Some((at(11_600), 0.7)));
        // One a second, so that there is always another one that is not over.
        for ms in (20_000..80_000).step_by(50) {
            if ms % 1000 == 0 {
                crossings.handed_over(at(ms));
            }
            crossings.check(at(ms), check(0.1, None));
            while crossings.measured(at(ms)).is_some() {}
        }
        assert!(crossings.checks.len() < 100, "{}", crossings.checks.len());
    }

    #[test]
    fn every_correction_counts() {
        let mut window = Window::default();
        for (on_record, jump) in [(true, None), (true, Some(0.25)), (false, Some(9.0))] {
            window.ack(AckCheck {
                on_record,
                error: 0.0,
                jump,
            });
        }
        assert_eq!((window.acks, window.acks_off_record), (3, 1));
        assert_eq!(window.corrections, Counts::from([(250, 1), (9000, 1)]));
    }

    #[test]
    fn a_gap_lasts_from_the_last_look_to_the_next() {
        let from = Instant::now();
        let after = |ms| from + Duration::from_millis(ms);
        let ms = Duration::from_millis;
        let mut presence = Presence::default();
        let mut look = |there: &[u8], at| presence.look([1, 2], there, from, after(at));
        assert_eq!(look(&[1, 2], 0).longest, ms(0));
        assert_eq!(look(&[1, 2], 200).longest, ms(200));
        // Gone right after a look, and back right before the last one.
        let gone = look(&[1], 400);
        assert_eq!((gone.longest, gone.missing), (ms(200), vec![(2, ms(200))]));
        assert_eq!(look(&[1], 1_200).missing, [(2, ms(1_000))]);
        assert_eq!(look(&[1, 2], 1_400).longest, ms(1_200));
        assert_eq!(look(&[1, 2], 1_600).longest, ms(200));
        // Gone for good: also the time after the last look counts.
        assert_eq!(look(&[1], 2_500).longest, ms(900));
        assert_eq!(presence.at_the_end(after(2_699)), ms(1_099));
        // Never there: since it began to count.
        let mut presence = Presence::default();
        assert_eq!(
            presence.look([1], &[], from, after(1_100)).longest,
            ms(1_100)
        );
    }

    #[test]
    fn somebody_who_is_there_twice_counts() {
        let now = Instant::now();
        let look = Presence::default().look([1, 2], &[1, 2, 1], now, now);
        assert_eq!((look.twice, look.missing.len()), (1, 0));
    }

    #[test]
    fn values_are_counted_by_step() {
        let mut window = Window::default();
        window.round_trip(0, 8_449);
        window.round_trip(1, 8_400);
        assert_eq!(window.round_trips, Counts::from([(84, 2)]));
        assert_eq!(window.zone_trips[&1], Counts::from([(84, 1)]));
        window.players(2, [50_900, 51_000].into_iter());
        assert_eq!(window.players, Counts::from([(2, 1)]));
        assert_eq!(window.staleness, Counts::from([(50, 1), (51, 1)]));
    }
}
