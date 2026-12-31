//! A project with ground that a test can change, and what it looks like and has on the disk.

use super::project::{content, editor_on, project};
use super::stderr;
use game_shared::terrain::{Sector, Terrain};
use game_shared::world_manifest::{
    ControllerRef, SectorEntry, WorldManifest, WORLD_MANIFEST_VERSION,
};
use glam::IVec2;
use golden_image::read_png;
use std::path::{Path, PathBuf};
use std::process::Output;

pub const SCENE: &str = "scenes/hills.scene";
pub const WORLD: &str = "world/hills.world.ron";
pub const SECTORS: [i32; 2] = [-1, 0];
pub const UNSAVED: &str = r#"AssertWidget(widget: "status/unsaved", text: "1 unsaved")"#;
pub const SAVED: &str =
    r#"AssertWidget(widget: "status/unsaved", text: "0 unsaved", enabled: false)"#;
pub const SAVE: &str = "Tap(key: KeyS, with: [ControlLeft])";

pub fn flat(height: f32) -> Sector {
    Sector::new("", |_, _| height)
}

pub fn heights(sector: i32) -> String {
    format!("terrain/hills/{sector}.heights")
}

/// A project with a flat world of two sectors, 1 m high.
pub fn hills(name: &str) -> PathBuf {
    let dir = project(name, &[]);
    let scene = content(&dir, "scenes/demo.scene");
    let mut terrain = Terrain::default();
    for x in SECTORS {
        terrain.insert(IVec2::new(x, 0), flat(1.0));
    }
    let manifest = WorldManifest {
        version: WORLD_MANIFEST_VERSION,
        scene: SCENE.into(),
        cell_size: 64.0,
        controller_ref: ControllerRef {
            slope_limit_deg: 45.0,
            step_height: 0.3,
            jump_gap: 2.0,
        },
        sectors: SECTORS
            .map(|x| SectorEntry {
                coord: [x, 0],
                heights: heights(x),
                props: None,
            })
            .into(),
        cells: Vec::new(),
        zones: Vec::new(),
        spawn_points: Vec::new(),
        prop_kinds: Vec::new(),
        large_props: None,
    };
    let write = |file: &str, bytes: &[u8]| {
        let file = dir.join(file);
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("writable");
        std::fs::write(file, bytes).expect("writable");
    };
    write(&format!("content/{SCENE}"), scene.as_bytes());
    let text = ron::to_string(&manifest).expect("a text");
    write(&format!("content/{WORLD}"), text.as_bytes());
    for (at, sector) in terrain.sectors() {
        write(&format!("content/{}", heights(at.x)), &sector.to_bytes());
    }
    dir
}

/// Copies unsaved work in each frame.
pub fn run(project: &Path, steps: &[&str]) -> Output {
    let mut editor = editor_on(SCENE, project, steps);
    editor.current_dir(project).args(["--autosave", "0"]);
    editor.arg("--capture").arg(project.join("captures"));
    let output = editor.output().expect("the client starts");
    assert!(output.status.success(), "{steps:?}: {}", stderr(&output));
    output
}

pub fn on_disk(project: &Path) -> Terrain {
    let mut terrain = Terrain::default();
    for x in SECTORS {
        let bytes = std::fs::read(project.join("content").join(heights(x)));
        let sector = Sector::read(&bytes.expect("a file")).expect("a sector");
        terrain.insert(IVec2::new(x, 0), sector);
    }
    terrain
}

/// Of the capture with this name: the middle of the viewport, without what lies over it.
pub fn view(project: &Path, name: &str) -> Vec<u8> {
    let mut files = std::fs::read_dir(project.join("captures")).expect("captured");
    let end = format!("_{name}.png");
    let file = files.find_map(|file| {
        let path = file.expect("readable").path();
        path.to_string_lossy().ends_with(&end).then_some(path)
    });
    let picture = read_png(&file.expect(name)).expect("a picture");
    let row = picture.size()[0] as usize * 4;
    let rows = picture.rgba().chunks(row).skip(200).take(200);
    let view: Vec<u8> = rows
        .flat_map(|row| row[400 * 4..800 * 4].to_vec())
        .collect();
    assert_eq!(view.len(), 200 * 400 * 4);
    view
}
