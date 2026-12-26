//! The scenario `reference_ssao_4km` compares the reference scene 4 km away
//! with the one at the origin. These tests show that the comparison notices a
//! missing pass: the scene without SSAO, or without shadows, does not pass it.
//!
//! Presets are the standalone client's.
#![cfg(not(feature = "editor"))]

mod common;

use common::{client, repo_root, scratch, stderr, vulkan_support};
use golden_image::{compare, read_png, Image, Tolerance};
use std::path::Path;

const SCENE: &str = "scenes/locomotion_demo.scene";

/// Frame 0 of the scene in `dir`.
fn frame(dir: &Path, preset: &str) -> Image {
    let captures = dir.join(preset);
    let output = client()
        .current_dir(dir)
        .args(["--scene", SCENE, "--preset", preset, "--frames", "1"])
        .args(["--capture-frames", "0", "--capture"])
        .arg(&captures)
        .output()
        .expect("the client starts");
    assert!(output.status.success(), "{}", stderr(&output));
    read_png(&captures.join("frame_00000.png")).expect("captured")
}

fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("writable");
    for entry in std::fs::read_dir(from).expect("a folder") {
        let entry = entry.expect("readable");
        let to = to.join(entry.file_name());
        if entry.file_type().expect("readable").is_dir() {
            copy_folder(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).expect("copied");
        }
    }
}

fn tolerance_of(name: &str) -> Tolerance {
    #[derive(serde::Deserialize)]
    struct Scenario {
        name: String,
        tolerance: Option<Tolerance>,
    }
    let file = std::fs::read_to_string(repo_root().join("tests/visual/render.ron"));
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    let scenarios: Vec<Scenario> = options
        .from_str(&file.expect("readable"))
        .expect("scenarios");
    let scenario = scenarios.into_iter().find(|s| s.name == name);
    scenario.and_then(|s| s.tolerance).expect("a tolerance")
}

#[test]
fn the_4_km_comparison_notices_missing_ssao_and_missing_shadows() {
    if vulkan_support().is_none() {
        return;
    }
    // The scene is edited below, so in a copy.
    let dir = scratch("far-from-origin");
    for folder in ["content", "presets"] {
        copy_folder(&repo_root().join(folder), &dir.join(folder));
    }
    let scene = dir.join("content").join(SCENE);
    let with_shadows = std::fs::read_to_string(&scene).expect("a scene");
    let without_shadows = with_shadows.replace("shadow_enabled: true", "shadow_enabled: false");
    assert_ne!(with_shadows, without_shadows);

    let reference = frame(&dir, "floor_ssao");
    let without_ssao = frame(&dir, "floor");
    std::fs::write(&scene, without_shadows).expect("writable");
    let without_shadows = frame(&dir, "floor_ssao");

    let tolerance = tolerance_of("reference_ssao_4km");
    for (what, image) in [("SSAO", without_ssao), ("shadows", without_shadows)] {
        let found = compare(&image, &reference, tolerance).expect("one size");
        println!(
            "without {what}: {} of {} pixels",
            found.differing, found.total
        );
        assert!(!found.passed(), "nobody would notice missing {what}");
    }
}
