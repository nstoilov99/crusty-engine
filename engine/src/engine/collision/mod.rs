//! Static collision (`docs/roadmap/COMPLETED.md` ▸ Task M2). The format and the
//! queries are `game_shared::collision`'s.
//!
//! The game has `world`, which loads cooked chunks, and the names they are found
//! by. `crates/cook` makes them from a scene.

pub mod world;

pub use world::{CollisionLoadReport, CollisionWorld};

use crate::engine::assets::asset_source::clean;

/// What a scene is called in the folders that have files made for it: `sub/demo` for
/// `scenes/sub/demo.scene`. A scene may name its folder with a `\\`, also on Linux.
///
/// `None` for a scene that is not in `scenes`, and for a name that could mean another
/// scene's folder: Windows drops a dot or a space at the end, and opens `demo.` as `demo`.
pub fn scene_name(scene_relative: &str) -> Option<String> {
    let path = clean(scene_relative);
    let name = path.strip_prefix("scenes/")?.strip_suffix(".scene")?;
    let is_name = |part: &str| !part.is_empty() && !part.ends_with(['.', ' ']);
    name.split('/').all(is_name).then(|| name.to_string())
}

/// Content-relative directory of a scene's cooked collision, if it has a [`scene_name`].
pub fn collision_dir_rel(scene_relative: &str) -> Option<String> {
    scene_name(scene_relative).map(|name| format!("collision/{name}"))
}

/// Content-relative path of the manifest of a scene that streams its cells.
pub fn world_manifest_rel(scene_relative: &str) -> Option<String> {
    scene_name(scene_relative).map(|name| format!("world/{name}.world.ron"))
}

/// Content-relative path of the list of what the ground of a scene is painted with.
pub fn paint_list_rel(scene_relative: &str) -> Option<String> {
    scene_name(scene_relative).map(|name| format!("world/{name}.paint.ron"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_scene_has_a_directory_of_its_own() {
        for (scene, dir) in [
            ("scenes/demo.scene", "collision/demo"),
            ("scenes\\demo.scene", "collision/demo"),
            ("./scenes/x/../demo.scene", "collision/demo"),
            ("scenes/sub/demo.scene", "collision/sub/demo"),
            ("scenes/a.b.scene", "collision/a.b"),
        ] {
            assert_eq!(collision_dir_rel(scene).as_deref(), Some(dir), "{scene}");
        }
        for nameless in [
            "",
            "/",
            "..",
            "demo.scene",
            "maps/demo.scene",
            "scenes/../demo.scene",
            "scenes/demo.txt",
            "scenes/.scene",
            "scenes/..scene",
            "scenes/...scene",
            "scenes/demo..scene",
            "scenes/demo .scene",
            "scenes/sub./demo.scene",
            "scenes\\..",
        ] {
            assert_eq!(collision_dir_rel(nameless), None, "{nameless}");
        }
    }
}
