//! Proxy interpolation buffers (M5, plan D6). A pure state machine — no ECS,
//! unit-testable.

use game_shared::net::protocol::EntityKind;
use std::collections::VecDeque;

/// Render this far behind estimated server time so there is normally a
/// sample pair to interpolate between. Sized to ~1.5× the source's sample
/// spacing: players update at the 20Hz input rate, NPCs at the 100ms tick.
pub fn interp_delay_us(kind: EntityKind) -> u64 {
    match kind {
        EntityKind::Player => 75_000,
        EntityKind::Npc => 150_000,
    }
}

/// A gap between adjacent samples larger than this snaps instead of
/// interpolating a long glide through empty time.
const SNAP_GAP_US: u64 = 500_000;

const BUFFER_CAP: usize = 32;

/// Per-proxy ring buffer of authoritative samples, evaluated at a delayed
/// render time. Out-of-order or duplicate timestamps are dropped, so the
/// same state arriving as both snapshot diff and `StateUpdate` is harmless.
#[derive(Default)]
pub struct InterpBuffer {
    samples: VecDeque<(u64, [f32; 3], f32)>,
    /// Where the proxy was before the first sample, in no time that the samples know.
    from: Option<([f32; 3], f32)>,
}

/// So long a proxy takes from there to its first sample. Less if that one is late, and with
/// one that is over already it jumps.
const WALKS_ON_US: u64 = 50_000;

impl InterpBuffer {
    /// For a proxy that is there already, when its samples come from somewhere else now.
    pub fn walking_on(from: ([f32; 3], f32)) -> Self {
        Self {
            from: Some(from),
            ..Self::default()
        }
    }

    pub fn push(&mut self, server_time_us: u64, pos: [f32; 3], yaw: f32) {
        if let Some(&(last, _, _)) = self.samples.back() {
            if server_time_us <= last {
                return;
            }
        }
        if self.samples.len() == BUFFER_CAP {
            self.samples.pop_front();
        }
        self.samples.push_back((server_time_us, pos, yaw));
    }

    /// The newest sample, while the clock is not yet synced. Nothing before it counts any more.
    pub fn snap(&mut self) -> Option<([f32; 3], f32)> {
        self.from = None;
        self.samples.drain(..self.samples.len().saturating_sub(1));
        self.latest()
    }

    /// Newest sample.
    pub fn latest(&self) -> Option<([f32; 3], f32)> {
        self.samples.back().map(|&(_, p, y)| (p, y))
    }

    /// Evaluate at `render_time_us`, discarding samples that can no longer
    /// be needed. Clamps at both ends; snaps across over-large gaps.
    pub fn sample(&mut self, render_time_us: u64) -> Option<([f32; 3], f32)> {
        let first = self.samples.front()?.0;
        if let Some((pos, yaw)) = self.from.take() {
            let at = render_time_us.min(first.saturating_sub(WALKS_ON_US));
            self.samples.push_front((at, pos, yaw));
        }
        while self.samples.len() >= 2 && self.samples[1].0 <= render_time_us {
            self.samples.pop_front();
        }
        let &(t0, p0, y0) = self.samples.front()?;
        if self.samples.len() < 2 || render_time_us <= t0 {
            return Some((p0, y0));
        }
        let (t1, p1, y1) = self.samples[1];
        if t1 - t0 > SNAP_GAP_US {
            return Some((p1, y1));
        }
        let f = (render_time_us - t0) as f32 / (t1 - t0) as f32;
        let pos = [
            p0[0] + (p1[0] - p0[0]) * f,
            p0[1] + (p1[1] - p0[1]) * f,
            p0[2] + (p1[2] - p0[2]) * f,
        ];
        Some((pos, lerp_yaw(y0, y1, f)))
    }
}

/// Shortest-arc yaw interpolation (radians).
fn lerp_yaw(a: f32, b: f32, f: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let d = (b - a + PI).rem_euclid(TAU) - PI;
    a + d * f
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    fn buf(times: &[u64]) -> InterpBuffer {
        let mut b = InterpBuffer::default();
        for &t in times {
            b.push(t, [t as f32, 0.0, 0.0], 0.0);
        }
        b
    }

    #[test]
    fn a_clock_that_comes_late_moves_nobody_back() {
        let mut b = buf(&[1_000_000, 1_050_000, 1_100_000]);
        let newest = b.snap();
        assert!(newest.is_some());
        assert_eq!(b.sample(1_040_000), newest);
    }

    #[test]
    fn interpolates_between_samples() {
        let mut b = InterpBuffer::default();
        b.push(1000, [0.0, 0.0, 0.0], 0.0);
        b.push(2000, [10.0, 0.0, 0.0], 1.0);
        let (pos, yaw) = b.sample(1500).unwrap();
        assert_eq!(pos, [5.0, 0.0, 0.0]);
        assert!((yaw - 0.5).abs() < 1e-6);
    }

    #[test]
    fn walks_on_from_where_it_was() {
        let at = |x: f32| ([x, 0.0, 0.0], 0.0);
        let first = 1_000_000;
        // 100 ms before the first sample, and then half way there.
        let mut b = InterpBuffer::walking_on(at(0.0));
        b.push(first, [10.0, 0.0, 0.0], 0.0);
        assert_eq!(b.sample(first - 100_000), Some(at(0.0)));
        assert_eq!(b.sample(first - 50_000), Some(at(5.0)));
        assert_eq!(b.sample(first), Some(at(10.0)));
        // Its samples were late: no way back.
        let mut b = InterpBuffer::walking_on(at(0.0));
        b.push(first, [10.0, 0.0, 0.0], 0.0);
        assert_eq!(b.sample(first + 50_000), Some(at(10.0)));
        // Without a clock it is at the newest one, and stays there when there is a clock.
        let mut b = InterpBuffer::walking_on(at(0.0));
        b.push(first, [10.0, 0.0, 0.0], 0.0);
        assert_eq!(b.snap(), Some(at(10.0)));
        assert_eq!(b.sample(first - 100_000), Some(at(10.0)));
    }

    #[test]
    fn clamps_before_first_and_after_last() {
        let mut b = buf(&[1000, 2000]);
        assert_eq!(b.sample(500).unwrap().0, [1000.0, 0.0, 0.0]);
        assert_eq!(b.sample(9000).unwrap().0, [2000.0, 0.0, 0.0]);
    }

    #[test]
    fn drops_stale_and_duplicate_samples() {
        let mut b = buf(&[1000, 2000, 1500, 2000]);
        // Only 1000 and 2000 were kept.
        assert_eq!(b.sample(1500).unwrap().0, [1500.0, 0.0, 0.0]);
    }

    #[test]
    fn snaps_across_large_gaps() {
        let mut b = InterpBuffer::default();
        b.push(1000, [0.0, 0.0, 0.0], 0.0);
        b.push(1000 + SNAP_GAP_US + 1, [10.0, 0.0, 0.0], 0.0);
        assert_eq!(b.sample(2000).unwrap().0, [10.0, 0.0, 0.0]);
    }

    #[test]
    fn discards_consumed_samples_and_caps() {
        let mut b = InterpBuffer::default();
        for i in 0..100u64 {
            b.push(i * 1000, [0.0; 3], 0.0);
        }
        assert!(b.samples.len() <= BUFFER_CAP);
        b.sample(98_500);
        assert_eq!(b.samples.len(), 2); // 98_000 kept as left edge, 99_000
    }

    #[test]
    fn yaw_takes_shortest_arc() {
        // From near +π to near −π should wrap through π, not through 0.
        let y = lerp_yaw(PI - 0.1, -PI + 0.1, 0.5);
        assert!((y.abs() - PI).abs() < 1e-5);
    }
}
