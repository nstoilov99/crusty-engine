//! Complete generated-output set as (content-relative path, bytes) —
//! shared by the write mode and the `--check` drift guard.

use rust_engine::engine::assets::mesh_import::mesh_binary_bytes;

use crate::params::{MAX_CELL, MIN_CELL};
use crate::{scene, terrain};

pub fn generate_all() -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for cy in MIN_CELL..MAX_CELL {
        for cx in MIN_CELL..MAX_CELL {
            out.push((
                terrain::cell_mesh_path(cx, cy),
                mesh_binary_bytes(&terrain::cell_model(cx, cy)),
            ));
        }
    }
    out.push((
        scene::SCENE_PATH.to_string(),
        scene::scene_bytes(&scene::build_scene()),
    ));
    out.push((
        scene::MANIFEST_PATH.to_string(),
        scene::manifest_bytes(&scene::build_manifest()),
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every cell chunk the world manifest references must exist in the
    /// checked-in cooked set (the cooked set may contain extra border-sliver
    /// chunks — manifest ⊆ cooked is the invariant).
    #[test]
    fn manifest_chunks_are_subset_of_cooked_set() {
        use game_shared::collision::format::CollisionManifest;
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../content/collision/greybox/manifest.ron"
        );
        let text = std::fs::read_to_string(path)
            .expect("cooked greybox collision missing — run collision_cooker scenes/greybox.scene");
        let cooked: CollisionManifest = ron::from_str(&text).unwrap();
        let coords: std::collections::HashSet<[i32; 2]> =
            cooked.chunks.iter().map(|c| c.coord).collect();
        for cell in crate::scene::build_manifest().cells {
            assert!(
                coords.contains(&cell.coord),
                "cell {:?} chunk not in cooked set",
                cell.coord
            );
        }
    }

    /// Spawn points must sit on (or ≤1 m above) the terrain surface.
    #[test]
    fn spawn_points_rest_on_ground() {
        let manifest = crate::scene::build_manifest();
        let zones = manifest.zones.iter();
        let zones = zones.map(|zone| (format!("zone {}", zone.id), zone.spawn_point));
        let named = manifest.spawn_points.iter();
        let named = named.map(|sp| (sp.name.clone(), sp.position));
        for (name, [x, y, z]) in named.chain(zones) {
            let h = crate::height::height_at_world(x, y);
            assert!(
                z >= h - 0.01 && z - h <= 1.01,
                "spawn '{name}' z={z} vs terrain h={h}",
            );
        }
    }

    #[test]
    fn the_world_can_run_as_one_zone_and_as_four() {
        use game_shared::zones::{from_manifest, touch, Division, Zone};
        let manifest = crate::scene::build_manifest();
        let four = from_manifest(&manifest, "w", Division::Many).expect("valid");
        assert_eq!(four.len(), 4);
        for zone in &four {
            let meets = |other: &&Zone| touch(&zone.cells, &other.cells);
            assert_eq!(four.iter().filter(meets).count(), 4, "at the origin");
            // NPCs walk there at one height.
            let [x, y, z] = zone.spawn_point.into();
            for (dx, dy) in [(10.0, 0.0), (-10.0, 0.0), (0.0, 10.0), (0.0, -10.0)] {
                let h = crate::height::height_at_world(x + dx, y + dy);
                assert!((h - z).abs() < 0.3, "zone {}: {h}, not {z}", zone.id);
            }
        }
        let one = from_manifest(&manifest, "w", Division::One).expect("valid");
        assert_eq!((one.len(), one[0].cells.len()), (1, 64));
    }

    #[test]
    fn generation_is_deterministic() {
        let a = generate_all();
        let b = generate_all();
        assert_eq!(a.len(), b.len());
        for ((pa, ba), (pb, bb)) in a.iter().zip(b.iter()) {
            assert_eq!(pa, pb);
            assert_eq!(ba, bb, "output drifted between runs: {pa}");
        }
    }
}
