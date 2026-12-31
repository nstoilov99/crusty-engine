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
use golden_image::read_png;
use rust_engine::engine::editor::ground_edits::GroundEdits;
use std::path::{Path, PathBuf};
use std::process::Output;

const SCENE: &str = "scenes/hills.scene";
const WORLD: &str = "world/hills.world.ron";
const SECTORS: [i32; 2] = [-1, 0];
const RESTORE: &str = r#"Click(widget: "Unsaved Work Found/Restore")"#;
const UNSAVED: &str = r#"AssertWidget(widget: "status/unsaved", text: "1 unsaved")"#;
const SAVED: &str = r#"AssertWidget(widget: "status/unsaved", text: "0 unsaved", enabled: false)"#;
const SAVE: &str = "Tap(key: KeyS, with: [ControlLeft])";

fn flat(height: f32) -> Sector {
    Sector::new("", |_, _| height)
}

fn heights(sector: i32) -> String {
    format!("terrain/hills/{sector}.heights")
}

/// On the edge of the two sectors, before the camera, and inside of the second.
const EDGE: DVec2 = DVec2::new(0.0, 2.0);
const INSIDE: DVec2 = DVec2::new(100.0, 100.0);

/// A project with a flat world of two sectors, and in its folder of copies a hill at this place
/// and a scene with another name for the duck. The second is what the ground is with that.
fn crashed(name: &str, hill: DVec2) -> (PathBuf, GroundEdits) {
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
            })
            .into(),
        cells: Vec::new(),
        zones: Vec::new(),
        spawn_points: Vec::new(),
    };
    let mut ground = GroundEdits::default();
    ground.loaded(&terrain, &manifest.sectors);
    ground.begin_stroke(Sculpt {
        tool: Tool::Raise,
        brush: Brush {
            radius: 600,
            falloff: 0.5,
        },
        strength: 1.0,
    });
    ground.move_stroke(Some(hill));
    ground.end_stroke();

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
    let copy = scene.replace("\"Duck\"", "\"Goose\"") + &ground.to_text();
    write(&format!(".autosave/1-1/content/{SCENE}"), copy.as_bytes());
    (dir, ground)
}

/// Copies unsaved work in each frame.
fn run(project: &Path, steps: &[&str]) -> Output {
    let mut editor = editor_on(SCENE, project, steps);
    editor.current_dir(project).args(["--autosave", "0"]);
    editor.arg("--capture").arg(project.join("captures"));
    let output = editor.output().expect("the client starts");
    assert!(output.status.success(), "{steps:?}: {}", stderr(&output));
    output
}

/// The ground lines of the one copy that is there.
fn copied(project: &Path) -> Option<String> {
    let folder = std::fs::read_dir(project.join(".autosave")).ok()?.next()?;
    let file = folder.expect("readable").path().join("content").join(SCENE);
    let text = std::fs::read_to_string(file).ok()?;
    Some(text[text.find("\n// ground ")?..].to_string())
}

fn on_disk(project: &Path) -> Terrain {
    let mut terrain = Terrain::default();
    for x in SECTORS {
        let bytes = std::fs::read(project.join("content").join(heights(x)));
        let sector = Sector::read(&bytes.expect("a file")).expect("a sector");
        terrain.insert(IVec2::new(x, 0), sector);
    }
    terrain
}

/// Of the capture with this name: the middle of the viewport, without what lies over it.
fn view(project: &Path, name: &str) -> Vec<u8> {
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

#[test]
fn unsaved_ground_comes_back_and_is_saved_with_its_scene() {
    if vulkan_support().is_none() {
        return;
    }
    let (dir, ground) = crashed("ground-save", EDGE);
    let before = on_disk(&dir);
    let marked = || dir.join("content/terrain/hills/sculpted").exists();
    let restored = r#"Capture("restored")"#;

    // As it was before, without the question about the copy.
    let (copies, aside) = (dir.join(".autosave"), dir.join("aside"));
    std::fs::rename(&copies, &aside).expect("movable");
    run(&dir, &[r#"Capture("flat")"#]);
    _ = std::fs::remove_dir_all(&copies);
    std::fs::rename(&aside, &copies).expect("movable");

    // While the game runs, and behind another tab, and in front again.
    let play = "Tap(key: F5)";
    let playing = r#"AssertWidget(widget: "status/state", text: "Playing")"#;
    let other = r#"Click(widget: "dock/new tab")"#;
    let back = r#"Click(widget: "dock/tabs/viewport:1")"#;
    for steps in [
        &[RESTORE, UNSAVED, restored][..],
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
        assert_eq!(on_disk(&dir), before);
        assert!(!marked());
    }

    run(&dir, &[RESTORE, SAVE, SAVED, r#"Capture("saved")"#]);
    assert_eq!(copied(&dir), None);
    assert_eq!(&on_disk(&dir), ground.heights());
    assert!(marked());
    let scene = content(&dir, SCENE);
    assert!(scene.contains("Goose") && !scene.contains("// ground"));
    // The next start reads all of it.
    run(&dir, &[SAVED, r#"Capture("opened")"#]);
    let [flat, restored, saved, opened] =
        ["flat", "restored", "saved", "opened"].map(|name| view(&dir, name));
    assert!(flat != restored, "no hill");
    assert!(restored == opened, "not that of the files");
    assert!(saved == opened, "another one after the cook");
}

/// Before the editor hears of it, as here, where nothing watches the files.
#[test]
fn a_save_goes_with_what_another_program_did_to_the_ground() {
    if vulkan_support().is_none() {
        return;
    }
    let (dir, ground) = crashed("ground-others", INSIDE);
    let whole = content(&dir, WORLD);
    let file = |name: &str, bytes: &[u8]| std::fs::write(dir.join(name), bytes).expect("writable");
    file("higher", &flat(3.0).to_bytes());
    file("broken", b"(version:");
    file("whole", whole.as_bytes());
    let replace = |file: &str, with| format!(r#"Replace(file: "content/{file}", with: "{with}")"#);
    let before = on_disk(&dir);
    let kept = |what: &str| {
        assert_eq!(on_disk(&dir), before, "{what}");
        assert_eq!(copied(&dir), Some(ground.to_text()), "{what}");
    };

    // What the world is made of cannot be read: no scene without its ground opens.
    // Or that has no such sector.
    let mut fewer: WorldManifest = ron::from_str(&whole).expect("a manifest");
    fewer.sectors.retain(|it| it.coord == [-1, 0]);
    for world in ["(version:".into(), ron::to_string(&fewer).expect("a text")] {
        file(&format!("content/{WORLD}"), world.as_bytes());
        run(
            &dir,
            &[
                RESTORE,
                r#"AssertWidget(widget: "dock/tabs/viewport:1", exists: false)"#,
            ],
        );
        kept("restore");
        assert_eq!(
            std::fs::read_dir(dir.join(".autosave"))
                .expect("copies")
                .count(),
            1
        );
    }
    file(&format!("content/{WORLD}"), whole.as_bytes());

    // Then the objects alone are saved, and nothing closes.
    let told = r#"Click(widget: "Could Not Save/OK")"#;
    let steps = [RESTORE, &replace(WORLD, "broken"), SAVE, told, UNSAVED];
    run(&dir, &steps);
    kept("save");
    assert!(content(&dir, SCENE).contains("Goose"));
    file(&format!("content/{WORLD}"), whole.as_bytes());
    let steps = [
        RESTORE,
        // The last tab does not close.
        r#"Click(widget: "dock/new tab")"#,
        r#"Click(widget: "dock/tabs/viewport:1")"#,
        &replace(WORLD, "broken"),
        r#"Click(widget: "dock/tabs/viewport:1/close")"#,
        r#"Click(widget: "Unsaved Scene/Save")"#,
        told,
        UNSAVED,
    ];
    run(&dir, &steps);
    kept("save and close");
    file(&format!("content/{WORLD}"), whole.as_bytes());

    // The sector beside the hill is another now. It stays so, but for the edge.
    let steps = [
        RESTORE,
        &replace(WORLD, "broken"),
        SAVE,
        told,
        &replace(WORLD, "whole"),
        &replace(&heights(-1), "higher"),
        SAVE,
        SAVED,
    ];
    run(&dir, &steps);
    assert_eq!(copied(&dir), None);
    let (now, own) = (on_disk(&dir), IVec2::ZERO);
    assert_eq!(now.sector(own), ground.heights().sector(own));
    assert_eq!(now.ground_at(glam::Vec2::new(-50.0, 50.0)), Some(3.0));
    assert_eq!(now.check_edges(), Ok(()));
}
