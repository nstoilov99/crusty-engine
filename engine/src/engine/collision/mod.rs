//! Static collision (`docs/roadmap/COMPLETED.md` ▸ Task M2). The format and the
//! queries are `game_shared::collision`'s.
//!
//! The game has `world`, which loads cooked chunks, and the names they are found
//! by. `cook` and `output` make them from a scene, with `asset-disk` alone.

#[cfg(feature = "asset-disk")]
pub mod cook;
#[cfg(feature = "asset-disk")]
pub mod output;
pub mod world;

pub use world::{CollisionLoadReport, CollisionWorld};

use crate::engine::assets::asset_source::normalize_content_path;
use std::path::Path;

/// The scene's file name without its extension. A scene may name its folder with
/// a `\\`, also on Linux.
fn file_stem(scene_relative: &str) -> Option<String> {
    let path = normalize_content_path(scene_relative);
    Some(Path::new(&path).file_stem()?.to_str()?.to_string())
}

/// Directory name for a scene's cooked collision, derived from the scene's
/// content-relative path stem (e.g. `"scenes/main.scene"` → `"main"`).
pub fn scene_stem(scene_relative: &str) -> String {
    file_stem(scene_relative).unwrap_or_else(|| scene_relative.to_string())
}

/// Content-relative directory of a scene's cooked collision. `None` for a path
/// whose stem names no directory of its own: a cook replaces its directory, which
/// would then be another scene's, one that holds every scene's, or all content.
/// Those are no stem, `.` and `..`, and a stem that ends in a dot or a space, which
/// Windows drops: it opens `demo.` as `demo`.
///
/// Two scenes with the same file name in different folders still share one (CRU-145).
pub fn collision_dir_rel(scene_relative: &str) -> Option<String> {
    let stem = file_stem(scene_relative)?;
    (!stem.ends_with(['.', ' '])).then(|| format!("collision/{stem}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_stem_strips_dir_and_extension() {
        assert_eq!(scene_stem("scenes/main.scene"), "main");
        assert_eq!(scene_stem("demo.scene"), "demo");
        assert_eq!(scene_stem("scenes\\main.scene"), "main");
    }

    #[test]
    fn a_scene_with_no_name_has_no_directory_of_its_own() {
        for nameless in [
            "",
            "/",
            "..",
            "scenes/..scene",
            "scenes/...scene",
            "scenes/demo..scene",
            "scenes/demo .scene",
            "scenes\\..",
        ] {
            assert_eq!(collision_dir_rel(nameless), None, "{nameless}");
        }
        assert_eq!(
            collision_dir_rel("scenes/a.b.scene").as_deref(),
            Some("collision/a.b")
        );
        assert_eq!(
            collision_dir_rel("scenes\\demo.scene").as_deref(),
            Some("collision/demo")
        );
    }
}
