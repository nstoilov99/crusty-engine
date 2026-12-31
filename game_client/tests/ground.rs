//! Ground that is not saved, on the built editor. No tool changes it here: a copy that a crash
//! left does.
//!
//! Needs a Vulkan device, like `headless.rs`.
#![cfg(feature = "editor")]

mod common;

use common::project::{content, editor_on, project};
use common::{stderr, vulkan_support};
use game_shared::brush::Brush;
use game_shared::sculpt::{Sculpt, Tool};
use game_shared::terrain::{Sector, Terrain};
use game_shared::world_manifest::{
    ControllerRef, SectorEntry, WorldManifest, WORLD_MANIFEST_VERSION,
};
use glam::{DVec2, IVec2};
use rust_engine::engine::editor::ground_edits::GroundEdits;
use std::path::{Path, PathBuf};
use std::process::Output;

const SCENE: &str = "scenes/hills.scene";
const RESTORE: &str = r#"Click(widget: "Unsaved Work Found/Restore")"#;
const UNSAVED: &str = r#"AssertWidget(widget: "status/unsaved", text: "1 unsaved")"#;
const SAVED: &str = r#"AssertWidget(widget: "status/unsaved", text: "0 unsaved", enabled: false)"#;
const SAVE: &str = "Tap(key: KeyS, with: [ControlLeft])";

fn heights(sector: i32) -> String {
    format!("terrain/hills/{sector}.heights")
}

/// A project with a flat world of two sectors, and in its folder of copies a hill on their edge.
/// The second is what the ground is with that.
fn crashed(name: &str) -> (PathBuf, GroundEdits) {
    let dir = project(name, &[]);
    let scene = content(&dir, "scenes/demo.scene");
    let mut terrain = Terrain::default();
    for at in [IVec2::ZERO, IVec2::X] {
        terrain.insert(at, Sector::new("", |_, _| 1.0));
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
        sectors: (0..2)
            .map(|x| SectorEntry {
                coord: [x, 0],
                heights: heights(x),
            })
            .collect(),
        cells: Vec::new(),
        zones: Vec::new(),
        spawn_points: Vec::new(),
    };
    let mut ground = GroundEdits::default();
    ground.loaded(&terrain, &manifest.sectors);
    ground.begin_stroke(Sculpt {
        tool: Tool::Raise,
        brush: Brush {
            radius: 2_000,
            falloff: 0.5,
        },
        strength: 1.0,
    });
    ground.move_stroke(Some(DVec2::new(256.0, 60.0)));
    ground.end_stroke();

    let write = |file: &str, bytes: &[u8]| {
        let file = dir.join(file);
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("writable");
        std::fs::write(file, bytes).expect("writable");
    };
    write(&format!("content/{SCENE}"), scene.as_bytes());
    let text = ron::to_string(&manifest).expect("a text");
    write("content/world/hills.world.ron", text.as_bytes());
    for (at, sector) in terrain.sectors() {
        write(&format!("content/{}", heights(at.x)), &sector.to_bytes());
    }
    let copy = scene + &ground.to_text();
    write(&format!(".autosave/1-1/content/{SCENE}"), copy.as_bytes());
    (dir, ground)
}

/// Copies unsaved work in each frame.
fn run(project: &Path, steps: &[&str]) -> Output {
    let mut editor = editor_on(SCENE, project, steps);
    editor.current_dir(project).args(["--autosave", "0"]);
    let output = editor.output().expect("the client starts");
    assert!(output.status.success(), "{}", stderr(&output));
    output
}

/// The ground lines of the one copy that is there.
fn copied(project: &Path) -> Option<String> {
    let folder = std::fs::read_dir(project.join(".autosave")).ok()?.next()?;
    let file = folder.expect("readable").path().join("content").join(SCENE);
    let text = std::fs::read_to_string(file).ok()?;
    Some(text[text.find("\n// ground ")?..].to_string())
}

fn sector(project: &Path, x: i32) -> Sector {
    let bytes = std::fs::read(project.join("content").join(heights(x)));
    Sector::read(&bytes.expect("a file")).expect("a sector")
}

#[test]
fn unsaved_ground_comes_back_and_is_saved_with_its_scene() {
    if vulkan_support().is_none() {
        return;
    }
    let (dir, ground) = crashed("ground-save");
    let flat = Sector::new("", |_, _| 1.0);
    let marked = || dir.join("content/terrain/hills/sculpted").exists();

    // While the game runs, and behind another tab, and in front again.
    let play = "Tap(key: F5)";
    let playing = r#"AssertWidget(widget: "status/state", text: "Playing")"#;
    let other = r#"Click(widget: "dock/new tab")"#;
    let back = r#"Click(widget: "dock/tabs/viewport:1")"#;
    for steps in [
        &[RESTORE, UNSAVED][..],
        &[RESTORE, play, playing, UNSAVED],
        &[RESTORE, play, playing, play, UNSAVED],
        // The server would have the ground of the files.
        &[
            RESTORE,
            r#"Click(widget: "toolbar/play settings")"#,
            r#"Click(widget: "toolbar/play settings/Mode")"#,
            r#"Click(widget: "toolbar/play settings/Mode/Play As Client")"#,
            "Tap(key: Escape)",
            play,
            r#"AssertWidget(widget: "status/state", text: "Ready")"#,
        ],
        &[RESTORE, other],
        &[RESTORE, other, back, UNSAVED],
    ] {
        run(&dir, steps);
        assert_eq!(copied(&dir), Some(ground.to_text()), "{steps:?}");
        assert_eq!(
            [0, 1].map(|x| sector(&dir, x)),
            [flat.clone(), flat.clone()]
        );
        assert!(!marked());
    }

    run(&dir, &[RESTORE, SAVE, SAVED]);
    assert_eq!(copied(&dir), None);
    for (at, sector_now) in ground.heights().sectors() {
        assert_eq!(&sector(&dir, at.x), sector_now, "{at}");
    }
    assert!(marked());
    assert!(!content(&dir, SCENE).contains("// ground"));
    // The next start reads all of it.
    let output = run(&dir, &[SAVED]);
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(!said.contains("ERROR"), "{said}");
}
