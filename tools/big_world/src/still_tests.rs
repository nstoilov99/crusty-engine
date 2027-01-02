//! What light meets in the worlds that are made here (`rust_engine::engine::world::still`).

use crate::project::{files, Change, SCENE};
use crate::props::{in_cell, is_large, mesh_path, KINDS};
use crate::{height, village};
use glam::{IVec2, IVec3, Vec2, Vec3};
use light_trace::Triangle;
use rust_engine::engine::assets::asset_source::AssetFiles;
use rust_engine::engine::world::{probes, still};
use std::collections::HashSet;
use std::path::PathBuf;

/// The files of a world, as long as it lives.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(cells: i32, change: Change, name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("{name}_{}", std::process::id()));
        for (path, bytes) in files(cells, change).expect("all made") {
            let file = folder.join(path);
            std::fs::create_dir_all(file.parent().expect("a folder")).expect("made");
            std::fs::write(file, bytes).expect("written");
        }
        Self(folder)
    }

    pub fn read(&self, cells: &[IVec2]) -> still::Still {
        let files = AssetFiles::in_folder(self.0.join("content"));
        let still = still::read(&files, SCENE, cells, true).expect("readable");
        assert!(still.missing.is_empty(), "{:?}", still.missing);
        still
    }

    pub fn probes(&self, camera: Vec3) -> probes::Captured {
        let files = AssetFiles::in_folder(self.0.join("content"));
        probes::of_scene(&files, SCENE, camera, Vec2::ZERO, true).expect("readable")
    }

    fn still(&self, cells: &[IVec2]) -> Vec<Triangle> {
        self.read(cells).triangles
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn light_meets_the_small_rocks_and_the_paint() {
    let painted = Change {
        painted: true,
        ..Default::default()
    };
    let cell = IVec2::new(1, -2);
    let triangles = Folder::new(8, painted, "still_painted").still(&[cell]);
    let (ground, rocks) = triangles.split_at(2 * 32 * 32);
    let meshes = crate::props::meshes();
    let count = |kind: usize| meshes[kind].meshes[0].indices.len() / 3;
    let props = in_cell(cell, height::height);
    let expected: usize = props.iter().map(|it| count(it.kind as usize)).sum();
    assert_eq!(rocks.len(), expected);
    // A small one has no collision, and is there all the same.
    let small = props.iter().find(|it| !is_large(it)).expect("some");
    let corner = meshes[small.kind as usize].meshes[0].vertices[0].position;
    let corner = small.matrix().transform_point3(corner.into());
    let is_it = |it: &&Triangle| it.corners.iter().any(|at| at.distance(corner) < 1e-4);
    assert!(rocks.iter().any(|it| is_it(&it)));

    // Patches of several colors, and not the one of the sector.
    let bright = |it: &Triangle| it.color.element_sum();
    let least = ground.iter().map(bright).fold(f32::MAX, f32::min);
    let most = ground.iter().map(bright).fold(f32::MIN, f32::max);
    assert!(least > 0.0 && most > least * 1.2, "{least} to {most}");
}

#[test]
fn light_meets_every_house_of_the_village() {
    let change = Change {
        village: true,
        ..Default::default()
    };
    let folder = Folder::new(village::LEAST_CELLS, change, "still_village");
    let triangles = folder.still(&[]);
    // Every roof has a triangle at its height with a corner at the corner of its house.
    let key = |at: Vec3| (at * 10.0).round().as_ivec3();
    let corners = triangles.iter().flat_map(|it| it.corners);
    let corners: HashSet<_> = corners.map(key).collect();
    let houses = village::houses(height::height);
    for house in &houses {
        let corner = house.place + house.turn * Vec3::new(5.0, 5.0, 6.0);
        let around = |i: i32| key(corner) + IVec3::new(i % 3, i / 3 % 3, i / 9) - 1;
        assert!((0..27).any(|i| corners.contains(&around(i))), "{house:?}");
    }
    let mean = triangles.len() / houses.len();
    assert!((300..1_000).contains(&mean), "{mean} each");
}

/// The test scenes show two of the rocks, and have copies of them.
#[test]
fn the_rocks_of_the_test_scenes_are_these() {
    let content = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/visual/project/content/models"
    );
    let meshes = crate::props::meshes();
    for (name, kind) in [("large_rock", 1), ("small_rock", KINDS)] {
        let file = std::fs::read(format!("{content}/{name}.mesh")).expect("readable");
        let made = rust_engine::engine::assets::mesh_import::mesh_binary_bytes(&meshes[kind]);
        assert!(file == made, "{name} is not {}", mesh_path(kind));
    }
}
