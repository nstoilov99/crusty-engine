//! The run seed (`--seed`, headless runs): one number every random source
//! in the engine is derived from, so two runs with the same seed draw the
//! same values.
//!
//! No seed is set in a windowed run. Then [`mix`] returns its input
//! unchanged and [`new_uuid`] is a random UUID, exactly as before.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use uuid::Uuid;

static SEEDED: AtomicBool = AtomicBool::new(false);
static SEED: AtomicU64 = AtomicU64::new(0);
static UUIDS_ISSUED: AtomicU64 = AtomicU64::new(0);

/// Fix the seed for the rest of the process. Call once, before any world
/// or renderer exists.
pub fn set(seed: u64) {
    SEED.store(seed, Ordering::Relaxed);
    UUIDS_ISSUED.store(0, Ordering::Relaxed);
    SEEDED.store(true, Ordering::Relaxed);
}

/// Whether the program draws the same values in each run.
pub fn is_set() -> bool {
    SEEDED.load(Ordering::Relaxed)
}

/// `value` combined with the run seed; `value` itself when no seed is set.
/// For sources that already have a stable per-source value (a graph path
/// hash, a frame counter) and only need the seed folded in.
pub fn mix(value: u64) -> u64 {
    if SEEDED.load(Ordering::Relaxed) {
        splitmix64(value ^ SEED.load(Ordering::Relaxed))
    } else {
        value
    }
}

/// A fresh UUID: random normally, the next of a seeded sequence when a seed
/// is set. The sequence follows creation order, which is fixed for a fixed
/// scene and input.
pub fn new_uuid() -> Uuid {
    if !SEEDED.load(Ordering::Relaxed) {
        return Uuid::new_v4();
    }
    seeded_uuid(
        SEED.load(Ordering::Relaxed),
        UUIDS_ISSUED.fetch_add(1, Ordering::Relaxed),
    )
}

/// The `n`th UUID of the sequence for `seed`.
fn seeded_uuid(seed: u64, n: u64) -> Uuid {
    // Hash the seed before adding the index, or seeds 6 and 7 would share
    // most of a sequence.
    let high = splitmix64(splitmix64(seed).wrapping_add(n));
    let low = splitmix64(high);
    // Marked as a version-4 UUID so it reads like every other one.
    uuid::Builder::from_random_bytes((u128::from(high) << 64 | u128::from(low)).to_be_bytes())
        .into_uuid()
}

/// Spreads `x` over all 64 bits; the same on every system.
pub fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The seed is process-wide and other tests create entities, so these
    // check the sequence itself and never call `set`.
    #[test]
    fn a_seed_fixes_its_uuid_sequence() {
        let sequence = |seed| (0..64).map(|n| seeded_uuid(seed, n)).collect::<Vec<_>>();
        let first = sequence(7);
        assert_eq!(first, sequence(7), "same seed, same sequence");
        assert_ne!(first, sequence(8), "another seed, another sequence");
        assert_eq!(first[0].get_version_num(), 4);
        let unique: std::collections::HashSet<_> = first.iter().collect();
        assert_eq!(unique.len(), first.len());
    }

    #[test]
    fn unseeded_mixing_changes_nothing() {
        assert_eq!(mix(42), 42);
    }
}
