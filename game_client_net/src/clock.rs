//! The clock of a server, as the client knows it (M5, plan D5). A pure state
//! machine, unit-testable.

/// EWMA weight for accepted clock offsets.
const CLOCK_ALPHA: f64 = 0.1;

/// Estimated server clock from NTP-style ping samples: outlier rejection on
/// RTT (vs. rolling minimum), then EWMA on the offset.
/// `server_time_us(t) = t + offset`, both on the timeline of
/// [`local_time_us`](crate::local_time_us).
#[derive(Default)]
pub struct NetClock {
    offset_us: Option<f64>,
    min_rtt_us: Option<u64>,
    last_rtt_us: u64,
}

impl NetClock {
    pub fn add_sample(&mut self, offset_us: i64, rtt_us: u64) {
        let min = *self.min_rtt_us.get_or_insert(rtt_us);
        // The answers before it waited for something, so they say little.
        if rtt_us < min / 2 {
            self.offset_us = None;
        }
        if rtt_us < min {
            self.min_rtt_us = Some(rtt_us);
        } else if rtt_us > min.saturating_mul(2) {
            return; // congestion spike: midpoint assumption is unreliable
        }
        self.last_rtt_us = rtt_us;
        match &mut self.offset_us {
            None => self.offset_us = Some(offset_us as f64),
            Some(o) => *o += CLOCK_ALPHA * (offset_us as f64 - *o),
        }
    }

    pub fn synced(&self) -> bool {
        self.offset_us.is_some()
    }

    pub fn server_time_us(&self, local_us: u64) -> Option<u64> {
        self.offset_us
            .map(|o| (local_us as f64 + o).max(0.0) as u64)
    }

    /// Last accepted RTT (overlay/status display).
    pub fn rtt_us(&self) -> u64 {
        self.last_rtt_us
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_initializes_from_first_sample() {
        let mut c = NetClock::default();
        assert!(!c.synced());
        c.add_sample(10_000, 20_000);
        assert_eq!(c.server_time_us(100), Some(10_100));
    }

    #[test]
    fn clock_ewma_moves_toward_new_offset() {
        let mut c = NetClock::default();
        c.add_sample(0, 20_000);
        c.add_sample(10_000, 20_000);
        // 0 + 0.1 * (10_000 - 0) = 1000
        assert_eq!(c.server_time_us(0), Some(1000));
    }

    #[test]
    fn clock_rejects_rtt_outliers() {
        let mut c = NetClock::default();
        c.add_sample(0, 20_000);
        c.add_sample(1_000_000, 100_000); // >2× min RTT: rejected
        assert_eq!(c.server_time_us(0), Some(0));
        c.add_sample(10_000, 30_000); // within 2×: accepted
        assert_eq!(c.server_time_us(0), Some(1000));
    }

    /// The first answer of a new link may have waited behind other things.
    #[test]
    fn clock_starts_again_with_a_much_shorter_round_trip() {
        let mut c = NetClock::default();
        c.add_sample(500_000, 1_000_000);
        c.add_sample(10_000, 20_000);
        assert_eq!(c.server_time_us(0), Some(10_000));
    }

    #[test]
    fn clock_lowers_rolling_min() {
        let mut c = NetClock::default();
        c.add_sample(0, 40_000);
        c.add_sample(0, 15_000); // new min, accepted
        c.add_sample(5_000, 35_000); // >2×15k: now rejected
        assert_eq!(c.server_time_us(0), Some(0));
    }
}
