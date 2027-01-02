//! The world that M16's gate is measured in: 8 × 8 km around the origin, made from a seed.
//! It is never committed, so what it comes to is pinned by its hash.
//!
//! The same on every system: whole numbers, and of the operations on floats only those that
//! IEEE 754 rounds exactly.

#[cfg(test)]
mod count;
#[cfg(test)]
mod hearth_tests;
pub mod height;
mod paint;
pub mod project;
pub mod props;
#[cfg(test)]
mod still_tests;
pub mod textures;
pub mod village;

/// Changes all of the world.
pub const SEED: u32 = 9;

/// A number that looks like chance, from three others.
pub fn random(a: i32, b: i32, salt: u32) -> u32 {
    let mut x = (a as u32)
        .wrapping_mul(0x9e37_79b9)
        .wrapping_add((b as u32).wrapping_mul(0x85eb_ca6b))
        .wrapping_add(SEED.wrapping_add(salt));
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ x >> 16
}
