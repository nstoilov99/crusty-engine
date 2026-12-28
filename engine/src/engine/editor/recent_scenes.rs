//! The scenes used last, which the start screen lists.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Scenes remembered: as many as fit on the start screen.
const RECENT: usize = 6;

/// A scene the user opened or saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecentScene {
    /// Content-relative.
    pub path: String,
    /// Seconds since 1970.
    pub used: u64,
}

/// Put the scene at `path` first in `recent`.
pub fn remember_scene(recent: &mut Vec<RecentScene>, path: &str) {
    // As the asset browser spells it; a name typed on Windows may have `\\`.
    let path = path.replace('\\', "/");
    recent.retain(|scene| scene.path != path);
    recent.insert(0, RecentScene { path, used: now() });
    recent.truncate(RECENT);
}

/// Seconds since 1970.
pub(super) fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or(Duration::ZERO).as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scene_used_last_comes_first_and_only_once() {
        let mut recent = Vec::new();
        for path in ["a", "b", "c", "a"] {
            remember_scene(&mut recent, path);
        }
        let paths = |recent: &[RecentScene]| -> Vec<String> {
            recent.iter().map(|scene| scene.path.clone()).collect()
        };
        assert_eq!(paths(&recent), ["a", "c", "b"]);
        for n in 0..RECENT {
            remember_scene(&mut recent, &n.to_string());
        }
        assert_eq!(recent.len(), RECENT);
        assert!(!paths(&recent).contains(&"a".to_string()));
    }
}
