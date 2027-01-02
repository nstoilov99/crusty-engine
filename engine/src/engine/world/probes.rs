//! The probes of Hearth for what stands still.

use super::still::Still;
use glam::IVec2;
use hearth::{Apart, Kind, Packed, Probes, Scene, Sites};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;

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
        Probes::new(*cell, &near, sites, None)
    };
    let all: Vec<Probes> = cells.par_iter().map(of_cell).collect();
    let sites: HashMap<IVec2, &Sites> = all.iter().map(|it| (it.cell, &it.sites)).collect();
    let sites = |cell: IVec2| sites.get(&cell).copied();
    let packed = all.par_iter().map(|it| {
        let seen_by = it.seen_by(&scene.around(it.cell), sites);
        Arc::new(Packed::new(it, &seen_by, sites))
    });
    packed.collect()
}
