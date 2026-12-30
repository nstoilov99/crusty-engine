//! The scenarios `reference_ssao_4km` and `reference_16km` compare a scene far away
//! with the one at the origin. These tests show that the comparison notices what is
//! missing: the scene without it does not pass.
//!
//! Presets are the standalone client's, and debug lines the editor's.

mod common;

use common::{client, copy_folder, repo_root, scratch, stderr, vulkan_support};
use golden_image::{compare, read_png, Image, Tolerance};
use std::path::{Path, PathBuf};

/// The last of so many frames of a scene in `dir`.
/// A replay that captures it calls it `name`.
fn last_frame(dir: &Path, scene: &str, frames: usize, name: &str, args: &[&str]) -> Image {
    let captures = dir.join("captures");
    let last = (frames - 1).to_string();
    let output = client()
        .current_dir(dir)
        .args(["--scene", scene, "--frames", &frames.to_string()])
        .args(["--capture-frames", &last, "--capture"])
        .arg(&captures)
        .args(args)
        .output()
        .expect("the client starts");
    assert!(output.status.success(), "{}", stderr(&output));
    read_png(&captures.join(format!("frame_{last:0>5}{name}.png"))).expect("captured")
}

/// The scenes are edited, so in a copy.
fn project(name: &str) -> PathBuf {
    let dir = scratch(name);
    for folder in ["content", "presets"] {
        copy_folder(&repo_root().join(folder), &dir.join(folder));
    }
    dir
}

/// Holds pictures that lack something against the whole one, as the scenario does.
fn all_are_noticed(scenario: &str, whole: &Image, lacking: &[(&str, Image)]) {
    let tolerance = tolerance_of(scenario);
    for (what, image) in lacking {
        let found = compare(image, whole, tolerance).expect("one size");
        println!(
            "without {what}: {} of {} pixels",
            found.differing, found.total
        );
        assert!(!found.passed(), "nobody would notice missing {what}");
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

#[cfg(not(feature = "editor"))]
#[test]
fn the_4_km_comparison_notices_missing_ssao_and_missing_shadows() {
    const SCENE: &str = "scenes/locomotion_demo.scene";
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("far-from-origin");
    let scene = dir.join("content").join(SCENE);
    let with_shadows = std::fs::read_to_string(&scene).expect("a scene");
    let without_shadows = with_shadows.replace("shadow_enabled: true", "shadow_enabled: false");
    assert_ne!(with_shadows, without_shadows);

    let frame = |preset: &str| last_frame(&dir, SCENE, 1, "", &["--preset", preset]);
    let reference = frame("floor_ssao");
    let without_ssao = frame("floor");
    std::fs::write(&scene, without_shadows).expect("writable");
    let without_shadows = frame("floor_ssao");
    let lacking = [("SSAO", without_ssao), ("shadows", without_shadows)];
    all_are_noticed("reference_ssao_4km", &reference, &lacking);
}

#[cfg(feature = "editor")]
#[test]
fn the_16_km_comparison_notices_missing_particles_and_lines() {
    const SCENE: &str = "scenes/precision.scene";
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("16-km-from-origin");
    let scene = dir.join("content").join(SCENE);
    let whole = std::fs::read_to_string(&scene).expect("a scene");
    let replay = repo_root().join("tests/visual/replays/reference_close.replay.ron");
    let replay = replay.to_str().expect("a path");
    let frame = |offset: &str| {
        let args = ["--size", "1280x720", "--replay", replay, "--offset", offset];
        last_frame(&dir, SCENE, 60, "_close", &args)
    };
    let reference = frame("0,0");
    let lacking = [
        ("particles", "emission_rate: 240.0", "emission_rate: 0.0"),
        ("lines", "show_gizmos: true", "show_gizmos: false"),
        (
            "movement",
            "initial_velocity: (0.0, 0.02, 0.0)",
            "initial_velocity: (0.0, 0.0, 0.0)",
        ),
    ];
    let lacking = lacking.map(|(what, from, to)| {
        assert!(whole.contains(from), "{from}");
        std::fs::write(&scene, whole.replace(from, to)).expect("writable");
        (what, frame("16002.24609375,16000.13671875"))
    });
    all_are_noticed("reference_16km", &reference, &lacking);
}
