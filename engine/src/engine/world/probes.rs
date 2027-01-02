//! The probes of Hearth for what stands still.

use super::still::{self, Still};
use crate::engine::assets::asset_source::AssetFiles;
use crate::engine::rendering::frame_packet::ProbeCells;
use crate::engine::rendering::rendering_3d::hearth_pass::PROBES;
use glam::{IVec2, Vec2, Vec3};
use hearth::{cell_of, share_out, Apart, Kind, Near, Packed, Probes, Scene, Sites, CELL, FAR};
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// So many cells each way around the camera's have probes in a streamed world, until they come
/// and go with it. Farther away is the sky's light alone.
const STREAMED: i32 = 3;
/// And in a scene that is all there.
const WHOLE: i32 = 8;

/// The probes of a scene as it starts.
pub struct Captured {
    /// The nearest to the camera first.
    pub cells: ProbeCells,
    /// What could not be read, and why.
    pub missing: BTreeSet<String>,
}

/// Those around a camera, in a scene that is moved by `offset`, with or without its props. This takes long, with all threads.
pub fn of_scene(
    files: &AssetFiles,
    scene: &str,
    camera: Vec3,
    offset: Vec2,
    has_props: bool,
) -> Result<Captured, String> {
    let is_streamed = still::streamed_by(files, scene).is_some();
    let around = |middle: IVec2, reach: i32| {
        let side = reach * 2 + 1;
        (0..side * side).map(move |i| middle + IVec2::new(i % side, i / side) - reach)
    };
    let read: Vec<IVec2> = match is_streamed {
        true => {
            // All that the last ones see. Moved, a cell lies in up to four.
            let beyond = FAR as i32 / CELL + i32::from(offset != Vec2::ZERO);
            let middle = cell_of(camera - offset.extend(0.0));
            around(middle, STREAMED + beyond).collect()
        }
        false => Vec::new(),
    };
    let mut still = still::read(files, scene, &read)?;
    if !has_props {
        still
            .triangles
            .truncate(still.of_entities + still.of_ground);
    }
    if offset != Vec2::ZERO {
        for corner in still.triangles.iter_mut().flat_map(|it| &mut it.corners) {
            *corner += offset.extend(0.0);
        }
    }
    let missing = std::mem::take(&mut still.missing);
    let scene = scene_of(&still);
    drop(still);

    let middle = cell_of(camera);
    let mut cells: Vec<IVec2> = match is_streamed {
        true => around(middle, STREAMED).collect(),
        false => {
            let is_near = |it: &IVec2| (*it - middle).abs().max_element() <= WHOLE;
            scene.cells().into_iter().filter(is_near).collect()
        }
    };
    let camera = camera.truncate();
    cells.sort_by(|a, b| {
        let away = |it: &IVec2| ((it.as_vec2() + 0.5) * CELL as f32).distance_squared(camera);
        away(a).total_cmp(&away(b))
    });
    Ok(Captured {
        cells: capture_around(&scene, &cells, camera).into(),
        missing,
    })
}

pub fn scene_of(still: &Still) -> Scene {
    let (built, others) = still.triangles.split_at(still.of_entities);
    let (ground, props) = others.split_at(still.of_ground);
    Scene::of([
        (Kind::Built, built),
        (Kind::Ground, ground),
        (Kind::Prop, props),
    ])
}

/// The probes of these cells, each there once, and what they see, in the same order. This takes
/// long.
pub fn capture(scene: &Scene, cells: &[(IVec2, Apart)]) -> Vec<Arc<Packed>> {
    let of_cell = |(cell, apart): &(IVec2, Apart)| {
        let near = scene.around(*cell);
        let sites = Sites::new(&near, *apart);
        (*cell, near, sites)
    };
    see(cells.par_iter().map(of_cell).collect())
}

/// As close to each other as the camera's place wants them and the pool has room for.
fn capture_around(scene: &Scene, cells: &[IVec2], camera: Vec2) -> Vec<Arc<Packed>> {
    let near: Vec<Near> = cells.par_iter().map(|it| scene.around(*it)).collect();
    let wanted = (0..cells.len()).into_par_iter().map(|i| {
        let apart = Apart::of(cells[i], camera);
        ((i, apart), Sites::new(&near[i], apart))
    });
    let mut sites: HashMap<(usize, Apart), Sites> = wanted.collect();
    let shares = share_out(cells, camera, PROBES as usize, |i, apart| {
        let made = sites.entry((i, apart));
        let made = made.or_insert_with(|| Sites::new(&near[i], apart));
        made.places().len()
    });
    let all = near.into_iter().zip(shares).enumerate();
    let all = all.filter_map(|(i, (near, apart))| {
        let sites = sites.remove(&(i, apart?))?;
        Some((cells[i], near, sites))
    });
    see(all.collect())
}

/// What the probes of these cells see.
fn see(all: Vec<(IVec2, Near, Sites)>) -> Vec<Arc<Packed>> {
    let look = |(cell, near, sites): (IVec2, Near, Sites)| {
        let probes = Probes::new(cell, &near, sites, None);
        (near, probes)
    };
    let all: Vec<(Near, Probes)> = all.into_par_iter().map(look).collect();
    let sites = all.iter().map(|(_, it)| (it.cell, &it.sites));
    let sites: HashMap<IVec2, &Sites> = sites.collect();
    let sites = |cell: IVec2| sites.get(&cell).copied();
    let packed = all.par_iter().map(|(near, it)| {
        let seen_by = it.seen_by(near, sites);
        Arc::new(Packed::new(it, near, &seen_by, sites))
    });
    packed.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::IVec3;

    /// The nearest cells come first, and the probes stand on the scene wherever it is moved to.
    #[test]
    fn a_scene_has_its_probes_around_the_camera() {
        let project = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../tests/visual/project/content"
        );
        let files = AssetFiles::in_folder(project);
        let of = |offset: Vec2| {
            let camera = Vec3::new(3.0, 5.0, 2.0) + offset.extend(0.0);
            let found =
                of_scene(&files, "scenes/houses.scene", camera, offset, true).expect("readable");
            assert!(found.missing.is_empty(), "{:?}", found.missing);
            found.cells
        };
        let here = of(Vec2::ZERO);
        assert!(here.len() > 9);
        assert_eq!(here[0].cell, IVec2::ZERO);
        let away =
            |it: &Arc<Packed>| (it.cell.as_vec2() * 64.0 + 32.0).distance(Vec2::new(3.0, 5.0));
        assert!(here.windows(2).all(|two| away(&two[0]) <= away(&two[1])));
        // As the camera has them, and not all alike.
        let most = here[0].places.len();
        assert!(here.last().expect("some").places.len() * 4 < most, "{most}");

        let moved = of(Vec2::new(128.0, -64.0));
        assert_eq!(here.len(), moved.len());
        for (here, moved) in here.iter().zip(moved.iter()) {
            assert_eq!(here.cell + IVec2::new(2, -1), moved.cell);
            // A surface that lies just where a probe would see it is rounded to either side.
            let is_there = |it: &&IVec3| moved.places.contains(it);
            let same = here.places.iter().filter(is_there).count();
            let most = here.places.len().max(moved.places.len());
            assert!(same * 10 >= most * 9, "{same} of {most}");
        }
    }
}
