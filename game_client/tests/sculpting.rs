//! The Landscape mode with the mouse and the keys, on the built editor.
//!
//! Needs a Vulkan device, like `headless.rs`.
#![cfg(feature = "editor")]

mod common;

use common::hills::{
    heights, hills, on_disk, run, view, SAVE, SAVED, SCENE, SECTORS, UNSAVED, WORLD,
};
use common::project::content;
use common::vulkan_support;
use game_shared::terrain::Terrain;
use glam::Vec2;

const SCULPT: &str = r#"Click(widget: "dock/viewport:0/sculpt")"#;
const UNDO: &str = "Tap(key: KeyZ, with: [ControlLeft])";
/// From beside the world over the edge of the two sectors, on ground that is 1 m high.
const STROKE: &str = "Drag(from: At(480, 420), to: At(800, 420))";
const IN_IT: &str = "MoveTo(At(740, 420))";

fn tool(name: &str) -> String {
    format!(r#"Click(widget: "dock/inspector/Landscape/{name}")"#)
}

fn radius(metres: u32) -> String {
    format!(r#"AssertWidget(widget: "dock/inspector/Landscape/Radius", value: "{metres}.0 m")"#)
}

fn highest(ground: &Terrain) -> f32 {
    let of = |edge: f32| (0..400).map(move |i| Vec2::new(edge, i as f32 * 0.25 - 50.0));
    let all = (-40..160).flat_map(|x| of(x as f32 * 0.25));
    all.filter_map(|at| ground.ground_at(at))
        .fold(f32::MIN, f32::max)
}

#[test]
fn a_hill_is_made_undone_and_saved_with_the_mouse() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = hills("sculpt-hill");
    let before = on_disk(&dir);
    let steps = [
        SCULPT,
        IN_IT,
        r#"Capture("before")"#,
        STROKE,
        IN_IT,
        UNSAVED,
        r#"Capture("hill")"#,
        UNDO,
        SAVED,
        r#"Capture("undone")"#,
        "Tap(key: KeyY, with: [ControlLeft])",
        UNSAVED,
        r#"Capture("again")"#,
        SAVE,
        SAVED,
    ];
    run(&dir, &steps);
    let [flat, hill, undone, again] =
        ["before", "hill", "undone", "again"].map(|name| view(&dir, name));
    assert!(flat != hill, "no hill");
    assert!(flat == undone, "the undo left something");
    assert!(hill == again, "the redo did something else");
    let after = on_disk(&dir);
    assert_eq!(after.check_edges(), Ok(()));
    assert_eq!(after.others_than(&before).count(), 2, "over the edge");
    assert!(highest(&after) > 1.1, "{}", highest(&after));
    assert!(dir.join("content/terrain/hills/sculpted").exists());
}

/// Of ground that was not flat before: the files are those from before the stroke, byte for byte.
#[test]
fn an_undo_of_what_was_saved_brings_the_files_back() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = hills("sculpt-undo");
    run(&dir, &[SCULPT, STROKE, SAVE, SAVED]);
    let files = || {
        let read = |x| std::fs::read(dir.join("content").join(heights(x))).expect("a file");
        SECTORS.map(read)
    };
    let before = files();
    let other = "Drag(from: At(480, 520), to: At(800, 520))";
    // The files have the stroke when its undo makes the ground another one than theirs.
    let steps = [SCULPT, other, SAVE, SAVED, UNDO, UNSAVED, SAVE, SAVED];
    run(&dir, &steps);
    assert!(files() == before, "the undo left something in the files");
}

#[test]
fn a_stroke_can_be_taken_back_and_the_mode_left() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = hills("sculpt-escape");
    let is_on =
        |on: bool| format!(r#"AssertWidget(widget: "dock/viewport:0/sculpt", checked: {on})"#);
    let (on, off) = (is_on(true), is_on(false));
    let (down, up) = ("MouseDown(Left)", "MouseUp(Left)");
    let escape = "Tap(key: Escape)";
    let play = "Tap(key: F5)";
    // Escape takes the stroke back, and only then leaves the mode. So does Ctrl+Z, and the
    // button that is still down goes on with nothing.
    let (before, during) = (r#"Capture("before")"#, r#"Capture("during")"#);
    let back = r#"Capture("back")"#;
    let away = "MoveTo(At(820, 420))";
    for undo in [escape, UNDO] {
        _ = std::fs::remove_dir_all(dir.join("captures"));
        let stroke = [SCULPT, IN_IT, before, down, IN_IT, during, undo, &on];
        let then = [away, IN_IT, up, back, SAVED, escape, &off];
        run(&dir, &[&stroke[..], &then].concat());
        let [before, during, back] = ["before", "during", "back"].map(|name| view(&dir, name));
        assert!(before != during, "{undo}: no stroke");
        assert!(before == back, "{undo}: something stays");
    }
    // A stroke that does nothing is no step: what was before it stays.
    let beside = "MoveTo(At(480, 420))";
    let empty = [beside, down, beside, UNDO, up, UNSAVED, UNDO, SAVED];
    run(&dir, &[&[SCULPT, STROKE, UNSAVED], &empty[..]].concat());
    // Without the mode the same drag changes nothing.
    for leave in [
        SCULPT,
        r#"Click(widget: "dock/hierarchy/entities/Sun")"#,
        r#"Click(widget: "dock/viewport:0/translate")"#,
    ] {
        run(&dir, &[SCULPT, leave, &off, STROKE, SAVED]);
    }
    for steps in [
        // The keys that fly do not leave it.
        &[SCULPT, IN_IT, "Tap(key: KeyW)", &on][..],
        &[
            SCULPT,
            play,
            r#"AssertWidget(widget: "dock/viewport:0/play state", text: "Playing")"#,
            play,
            SAVED,
        ],
    ] {
        run(&dir, steps);
    }
    assert!(!content(&dir, SCENE).contains("ground"));
}

/// What the brush does with its settings, by what is saved.
#[test]
fn keys_and_tools_change_what_the_brush_does() {
    if vulkan_support().is_none() {
        return;
    }
    let height = |name: &str, steps: &[&str]| {
        let dir = hills(name);
        run(
            &dir,
            &[&[SCULPT, IN_IT], steps, &[UNSAVED, SAVE, SAVED]].concat(),
        );
        let after = on_disk(&dir);
        let lowest = after.sectors().flat_map(|(_, sector)| {
            let all = (0..=128).flat_map(|y| (0..=128).map(move |x| glam::IVec2::new(x, y)));
            all.map(|at| sector.height(at)).collect::<Vec<_>>()
        });
        (lowest.fold(f32::MAX, f32::min), highest(&after))
    };
    let (down, up) = ("MouseDown(Left)", "MouseUp(Left)");
    let stronger = "Tap(key: BracketRight, with: [ShiftLeft])";
    let (lower, larger) = (tool("Lower"), "Tap(key: BracketRight)");
    let (ten, thirteen) = (radius(10), radius(13));
    let once = height("sculpt-once", &[STROKE]);
    let strong = height(
        "sculpt-strong",
        &[stronger, stronger, stronger, stronger, STROKE],
    );
    let large = height("sculpt-large", &[&ten, larger, &thirteen, IN_IT, STROKE]);
    let shift = ["KeyDown(ShiftLeft)", STROKE, "KeyUp(ShiftLeft)"];
    let shifted = height("sculpt-shift", &shift);
    let lowered = height("sculpt-lower", &[&lower, IN_IT, STROKE]);
    let short = height("sculpt-short", &[down, up]);
    let long = height("sculpt-long", &[down, IN_IT, IN_IT, IN_IT, IN_IT, up]);
    // Over a panel it does nothing, and the camera's button ends it.
    let panel = "MoveTo(At(1100, 300))";
    let over = height("sculpt-panel", &[down, panel, panel, panel, panel, up]);
    let (right, right_up) = ("MouseDown(Right)", "MouseUp(Right)");
    let turned = [down, right, IN_IT, IN_IT, IN_IT, right_up, IN_IT, up];
    let turned = height("sculpt-right", &turned);
    assert_eq!((over, turned), (short, short));
    assert_eq!((once.0, shifted.1), (1.0, 1.0));
    assert!(strong.1 > once.1, "{strong:?} {once:?}");
    assert!(
        large.1 > once.1,
        "a hill of a larger brush is as steep: {large:?}"
    );
    assert_eq!(shifted, lowered, "Shift is the other way round");
    assert!(shifted.0 < 0.9, "{shifted:?}");
    assert!(
        long.1 > short.1 + 0.2,
        "it goes on while it is held: {long:?} {short:?}"
    );
}

/// Two scenes that lie on the same files: the second is refused until the first is saved.
#[test]
fn only_one_open_scene_changes_the_same_ground() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = hills("sculpt-twins");
    let twin = |file: &str| file.replace("hills.", "twin.");
    for file in [SCENE, WORLD] {
        let text = content(&dir, file).replace(SCENE, &twin(SCENE));
        std::fs::write(dir.join("content").join(twin(file)), text).expect("writable");
    }
    let open = |name: &str| {
        [
            "Tap(key: KeyP, with: [ControlLeft, ShiftLeft])".into(),
            format!(r#"Type("{name}.scene")"#),
            "Tap(key: Enter)".into(),
        ]
    };
    let (twin, hills) = (open("twin"), open("hills"));
    let [twin, hills] = [&twin, &hills].map(|it| it.each_ref().map(String::as_str));
    let sculpt = r#"Click(widget: "dock/viewport:1/sculpt")"#;
    let refused = r#"AssertWidget(widget: "toasts/1", text: "Sculpt Ground: save Demo Scene first, it changes the same ground")"#;
    let undo_refused = r#"AssertWidget(widget: "toasts/1", text: "Undo could not be done: save Demo Scene first, it changes the same ground")"#;
    // The scene that is not in front is told by its name.
    let behind = r#"AssertWidget(widget: "status/unsaved", text: "Demo Scene unsaved")"#;
    let steps = [
        &[SCULPT, STROKE, UNSAVED][..],
        &twin,
        &[sculpt, STROKE, refused, behind],
        &hills,
        &[SAVE, SAVED],
        &twin,
        &[STROKE, UNSAVED],
        // The first has its stroke in the history still.
        &hills,
        &[UNDO, undo_refused, behind],
    ];
    run(&dir, &steps.concat());
}

#[test]
fn a_scene_without_ground_cannot_be_sculpted() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = common::project::project("sculpt-nothing", &[]);
    let steps = [
        r#"AssertWidget(widget: "dock/viewport:0/translate")"#,
        r#"AssertWidget(widget: "dock/viewport:0/sculpt", exists: false)"#,
        "Tap(key: KeyP, with: [ControlLeft, ShiftLeft])",
        r#"Type("sculpt")"#,
        "Tap(key: Enter)",
        r#"AssertWidget(widget: "toasts/1", text: "Sculpt Ground: this scene has no ground")"#,
    ];
    common::project::run(&dir, &steps);
}
