//! What a process of bots counts. `tools/xtask/src/server_gate.rs` reads it
//! and adds the processes of a run up.

use std::collections::BTreeMap;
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
}

/// How often each value was seen.
type Counts = BTreeMap<u64, u64>;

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
    /// The server's answers to inputs that the client had predicted.
    pub acks: u64,
    /// How far each of them that did not match moved the newest predicted
    /// position, in millimetres.
    pub corrections: Counts,
    /// Answers to an input the client had an answer to already, or no longer
    /// knew: the server moved the player on without an input.
    pub acks_off_record: u64,
}

impl Window {
    pub fn round_trip(&mut self, micros: u64) {
        *self.round_trips.entry(micros / 100).or_default() += 1;
    }

    /// An input that was due, sent this late. `Duration::MAX`: never.
    pub fn input(&mut self, late: Duration) {
        self.inputs_due += 1;
        self.inputs_missed += u64::from(late > INPUT_TOLERANCE);
    }

    pub fn ack(&mut self, check: AckCheck) {
        if !check.on_record {
            self.acks_off_record += 1;
            return;
        }
        self.acks += 1;
        if let Some(jump) = check.jump {
            let millimetres = (jump * 1000.0).round() as u64;
            *self.corrections.entry(millimetres).or_default() += 1;
        }
    }

    pub fn players(&mut self, count: usize, ages_micros: impl Iterator<Item = u64>) {
        *self.players.entry(count as u64).or_default() += 1;
        for age in ages_micros {
            *self.staleness.entry(age / 1000).or_default() += 1;
        }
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
    fn a_repeated_ack_says_nothing_about_the_prediction() {
        let mut window = Window::default();
        for (on_record, jump) in [(true, None), (true, Some(0.25)), (false, Some(9.0))] {
            window.ack(AckCheck { on_record, jump });
        }
        assert_eq!((window.acks, window.acks_off_record), (2, 1));
        assert_eq!(window.corrections, Counts::from([(250, 1)]));
    }

    #[test]
    fn values_are_counted_by_step() {
        let mut window = Window::default();
        window.round_trip(8_449);
        window.round_trip(8_400);
        assert_eq!(window.round_trips, Counts::from([(84, 2)]));
        window.players(2, [50_900, 51_000].into_iter());
        assert_eq!(window.players, Counts::from([(2, 1)]));
        assert_eq!(window.staleness, Counts::from([(50, 1), (51, 1)]));
    }
}
