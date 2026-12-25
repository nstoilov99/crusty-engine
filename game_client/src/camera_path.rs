//! `--camera-path <file>`: fly the camera of a headless run along keys.
//!
//! ```text
//! (keys: [
//!     (at: 0.0, from: (-24.0, 0.0, 14.0), to: (0.0, 0.0, 5.0)),
//!     (at: 4.0, from: (24.0, 0.0, 14.0), to: (0.0, 0.0, 5.0)),
//! ])
//! ```
//!
//! `at` is in seconds of the run, `from` is where the camera is and `to`
//! the point it looks at, both Z-up. Between keys both move in a straight
//! line; after the last key the camera stands still. A streamed world
//! streams around it.

use glam::Vec3;
use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraPath {
    keys: Vec<Key>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Key {
    at: f32,
    from: Vec3,
    to: Vec3,
}

impl CameraPath {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn parse(text: &str) -> Result<Self, String> {
        let path: Self = ron::from_str(text).map_err(|e| e.to_string())?;
        if path.keys.is_empty() {
            return Err("a camera path needs a key".into());
        }
        // RON reads `NaN` and `inf` as numbers.
        let finite = |k: &Key| k.at.is_finite() && k.from.is_finite() && k.to.is_finite();
        if !path.keys.iter().all(finite) {
            return Err("a key has a number that is not finite".into());
        }
        if path.keys.windows(2).any(|pair| pair[0].at >= pair[1].at) {
            return Err("the keys must be in order of time".into());
        }
        // Looking nowhere, or straight up or down, has no view matrix.
        let last = path.keys.len() - 1;
        let blind = |i: &usize| least_level(path.keys[*i], path.keys[last.min(i + 1)]) < 1e-3;
        if let Some(i) = (0..=last).find(blind) {
            return Err(format!(
                "from the key at {} on, the camera looks straight up, down or nowhere",
                path.keys[i].at
            ));
        }
        Ok(path)
    }

    /// Position and target at `seconds`, Z-up.
    pub fn at(&self, seconds: f32) -> (Vec3, Vec3) {
        let next = self.keys.partition_point(|key| key.at <= seconds);
        let before = self.keys[next.saturating_sub(1)];
        let Some(after) = self.keys.get(next) else {
            return (before.from, before.to);
        };
        // Before the first key `before` is `after`, and the camera waits.
        let span = after.at - before.at;
        let t = if span > 0.0 {
            (seconds - before.at) / span
        } else {
            0.0
        };
        (before.from.lerp(after.from, t), before.to.lerp(after.to, t))
    }
}

/// How far apart position and target come at least, seen from above, on the
/// way from one key to the next.
fn least_level(a: Key, b: Key) -> f32 {
    let start = (a.to - a.from).truncate();
    let change = (b.to - b.from).truncate() - start;
    let t = -start.dot(change) / change.length_squared().max(f32::MIN_POSITIVE);
    (start + change * t.clamp(0.0, 1.0)).length()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATH: &str = "(keys: [
        (at: 1.0, from: (0.0, 0.0, 2.0), to: (10.0, 0.0, 0.0)),
        (at: 3.0, from: (4.0, 8.0, 2.0), to: (10.0, 0.0, 4.0)),
    ])";

    #[test]
    fn the_camera_moves_between_keys_and_waits_outside_them() {
        let path = CameraPath::parse(PATH).expect("a good path");
        let first = (Vec3::new(0.0, 0.0, 2.0), Vec3::new(10.0, 0.0, 0.0));
        let last = (Vec3::new(4.0, 8.0, 2.0), Vec3::new(10.0, 0.0, 4.0));
        assert_eq!(path.at(0.0), first);
        assert_eq!(path.at(1.0), first);
        assert_eq!(
            path.at(2.0),
            (Vec3::new(2.0, 4.0, 2.0), Vec3::new(10.0, 0.0, 2.0))
        );
        assert_eq!(path.at(3.0), last);
        assert_eq!(path.at(60.0), last);
    }

    #[test]
    fn a_path_that_cannot_be_flown_is_refused() {
        let error = |text: &str| CameraPath::parse(text).expect_err("refused");
        assert!(error("(keys: [])").contains("needs a key"));
        for (good, bad) in [("at: 1.0", "at: NaN"), ("0.0, 2.0", "0.0, inf")] {
            assert!(error(&PATH.replacen(good, bad, 1)).contains("not finite"));
        }
        let unordered = PATH.replace("at: 3.0", "at: 1.0");
        assert!(error(&unordered).contains("order of time"));
        let straight_down = PATH.replace("to: (10.0, 0.0, 0.0)", "to: (0.0, 0.0, 0.0)");
        assert!(error(&straight_down).contains("the key at 1 on"));
        // Good at both keys, and through the camera itself between them.
        let turn = "(keys: [
            (at: 0.0, from: (0.0, 0.0, 2.0), to: (10.0, 0.0, 2.0)),
            (at: 1.0, from: (0.0, 0.0, 2.0), to: (-10.0, 0.0, 2.0)),
        ])";
        assert!(error(turn).contains("the key at 0 on"));
    }
}
