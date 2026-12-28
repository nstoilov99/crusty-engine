//! The scenes used last, which the start screen lists.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::engine::assets::asset_source::content_key;

/// Scenes remembered: two rows of the start screen.
const RECENT: usize = 8;

/// A scene the user opened or saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecentScene {
    /// Content-relative.
    pub path: String,
    /// What its tab is called; empty from before this was kept.
    #[serde(default)]
    pub name: String,
    /// Seconds since 1970.
    pub used: u64,
}

/// Put the scene at `path`, which is called `name`, first in `recent`.
pub fn remember_scene(recent: &mut Vec<RecentScene>, path: &str, name: &str) {
    // As the asset browser spells it; a name typed on Windows may have `\\`.
    let path = path.replace('\\', "/");
    recent.retain(|scene| content_key(&scene.path) != content_key(&path));
    let scene = RecentScene {
        path,
        name: name.to_string(),
        used: now(),
    };
    recent.insert(0, scene);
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
        for path in ["./a", "b", "c", "a"] {
            remember_scene(&mut recent, path, "");
        }
        let paths = |recent: &[RecentScene]| -> Vec<String> {
            recent.iter().map(|scene| scene.path.clone()).collect()
        };
        assert_eq!(paths(&recent), ["a", "c", "b"]);
        for n in 0..RECENT {
            remember_scene(&mut recent, &n.to_string(), "");
        }
        assert_eq!(recent.len(), RECENT);
        assert!(!paths(&recent).contains(&"a".to_string()));
    }
}
