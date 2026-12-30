//! The path that a large world is measured on: 8 km through the origin, along the diagonal.
//! What it gives is the same on every system.

use game_shared::collision::heights::ground_under;
use game_shared::terrain::Terrain;
use glam::{Vec2, Vec3};

const LENGTH: f32 = 8_000.0;
/// Metres in a second.
const SPEED: f32 = 60.0;
/// How long it takes.
pub const SECONDS: f32 = LENGTH / SPEED;
/// The camera's distance from the ground, in metres.
const LOWEST: f32 = 2.0;
const HIGHEST: f32 = 80.0;
/// How far it is from one of the lowest places to the next.
const WAVE: f32 = 1_000.0;
/// Where the camera turns around once, and how many metres that takes.
const TURN: f32 = 4_500.0;
const TURN_LENGTH: f32 = 1_000.0;

/// Where the camera is, and in which direction it looks. Before the start and after the end
/// it stands still.
pub fn camera(seconds: f32, terrain: &Terrain) -> (Vec3, Vec3) {
    let along = (seconds * SPEED).clamp(0.0, LENGTH);
    let forward = Vec2::ONE.normalize();
    let place = forward * (along - LENGTH / 2.0);
    let wave = (along / WAVE).fract();
    let up = smooth(1.0 - (wave * 2.0 - 1.0).abs());
    // The world has none beside it.
    let ground = ground_under(place, |at| terrain.height(at)).unwrap_or(0.0);
    let height = ground + LOWEST + (HIGHEST - LOWEST) * up;
    (place.extend(height), direction(along, forward).extend(0.0))
}

/// By way of the four sides, which needs no `sin`.
fn direction(along: f32, forward: Vec2) -> Vec2 {
    let turned = ((along - TURN) / TURN_LENGTH).clamp(0.0, 1.0) * 4.0;
    let left = forward.perp();
    let sides = [forward, left, -forward, -left, forward];
    let from = (turned as usize).min(3);
    sides[from]
        .lerp(sides[from + 1], turned - from as f32)
        .normalize()
}

fn smooth(at: f32) -> f32 {
    at * at * (3.0 - 2.0 * at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::terrain::Sector;
    use glam::IVec2;

    #[test]
    fn the_path_is_as_long_and_as_high_as_the_gate_says() {
        let mut terrain = Terrain::default();
        // A slope through the middle of the world.
        terrain.insert(IVec2::ZERO, Sector::new("", |x, _| x as f32));
        let frames = 535;
        let at = |frame: i32| camera(frame as f32 * 0.25, &terrain);
        assert!(((frames - 2) as f32 * 0.25) < SECONDS && (frames - 1) as f32 * 0.25 > SECONDS);
        let (mut low, mut high, mut back, mut length) = (f32::MAX, f32::MIN, 0, 0.0);
        for frame in 0..frames {
            let (place, looks) = at(frame);
            let is_on_it = place.x >= 0.0 && place.x <= 256.0;
            let height = place.z - if is_on_it { place.x / 2.0 } else { 0.0 };
            low = low.min(height);
            high = high.max(height);
            back += i32::from(looks.truncate().dot(Vec2::ONE) < -1.4);
            assert!((looks.length() - 1.0).abs() < 1e-6);
            if frame > 0 {
                let step = place.truncate().distance(at(frame - 1).0.truncate());
                let wanted = if frame == frames - 1 { 5.0 } else { 15.0 };
                assert!((step - wanted).abs() < 0.01, "{frame}: {step}");
                length += step;
            }
        }
        assert!((length - LENGTH).abs() < 0.1 && at(0).0.truncate() == -at(534).0.truncate());
        assert!((2.0 - 1e-3..2.1).contains(&low) && (79.9..80.001).contains(&high));
        assert!(back > 0, "it looks back");
        assert_eq!(at(0).1, at(534).1);
    }
}
