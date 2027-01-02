//! A model's source that changes while the editor is open.

#![cfg(feature = "editor")]

mod common;

use common::project::{editor, editor_on, project};
use common::{stderr, vulkan_support};
use golden_image::{read_png, Image};

/// A model of this many triangles.
fn obj(triangles: usize) -> String {
    let corners = "v -9 0 -9\nv 9 0 -9\nv 0 0 9\n";
    let faces = (0..triangles).map(|_| "f 1 2 3\nf 3 2 1\n");
    corners.to_string() + &faces.collect::<String>()
}

#[test]
fn the_scene_shows_a_source_as_it_is_now() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("imports-changed", &[]);
    let content = dir.join("content");
    for (file, triangles) in [("shown.obj", 1), ("other.obj", 3)] {
        std::fs::write(content.join(file), obj(triangles)).expect("writable");
    }
    std::fs::write(content.join("broken.obj"), "v 1 2\n").expect("writable");
    let scene = content.join("scenes/demo.scene");
    let text = std::fs::read_to_string(&scene).expect("a scene");
    let named = "type: \"MeshRenderer\",";
    assert!(text.contains(named));
    let text = text.replace(named, &format!("{named}\nmesh_path: \"shown.obj\","));
    std::fs::write(&scene, text).expect("writable");

    // Another file takes the name of the one that the scene shows.
    let steps = [
        r#"Click(widget: "dock/assets/search")"#,
        r#"Type(".obj")"#,
        r#"Click(widget: "dock/assets/items/shown.obj")"#,
        r#"Tap(key: F2)"#,
        r#"Type("before")"#,
        r#"Tap(key: Enter)"#,
        r#"AssertWidget(widget: "dock/assets/items/before.obj")"#,
        r#"Capture("without")"#,
        r#"Click(widget: "dock/assets/items/other.obj")"#,
        r#"Tap(key: F2)"#,
        r#"Type("shown")"#,
        r#"Tap(key: Enter)"#,
        r#"Capture("changed")"#,
        r#"RightClick(widget: "dock/assets/items/shown.obj")"#,
        r#"AssertNamed"#,
        r#"Click(widget: "dock/assets/items/shown.obj/context/Reimport")"#,
        r#"Capture("again")"#,
        r#"Click(widget: "dock/assets/items/shown.obj")"#,
        r#"Tap(key: F2)"#,
        r#"Type("good")"#,
        r#"Tap(key: Enter)"#,
        r#"Click(widget: "dock/assets/items/broken.obj")"#,
        r#"Tap(key: F2)"#,
        r#"Type("shown")"#,
        r#"Tap(key: Enter)"#,
        r#"RightClick(widget: "dock/assets/items/shown.obj")"#,
        r#"Click(widget: "dock/assets/items/shown.obj/context/Reimport")"#,
        r#"Capture("broken")"#,
        r#"Click(widget: "dock/assets/items/shown.obj")"#,
        r#"Tap(key: F2)"#,
        r#"Type("still broken")"#,
        r#"Tap(key: Enter)"#,
        r#"Click(widget: "dock/assets/items/before.obj")"#,
        r#"Tap(key: F2)"#,
        r#"Type("shown")"#,
        r#"Tap(key: Enter)"#,
        r#"Capture("repaired")"#,
    ];
    let captures = dir.join("captures");
    let mut editor = editor(&dir, &steps);
    let output = editor.arg("--capture").arg(&captures).output();
    let output = output.expect("the client starts");
    assert!(output.status.success(), "{}", stderr(&output));

    let counters = std::fs::read(captures.join("counters.json")).expect("written");
    let counters: serde_json::Value = serde_json::from_slice(&counters).expect("JSON");
    let frames = counters["frames"].as_array().expect("frames").iter();
    let triangles = frames.map(|frame| frame["counters"]["triangles"].as_u64());
    let triangles: Vec<u64> = triangles.map(|n| n.expect("a number")).collect();
    // A source that is gone or broken stays on the screen as it was.
    assert_eq!(triangles, [2, 6, 6, 6, 2]);
}

/// Another `.anim` file takes the name of one that was played before.
#[test]
fn a_game_plays_an_animation_file_as_it_is_now() {
    if vulkan_support().is_none() {
        return;
    }
    // What the game shows, some frames after it started. Both animations move every bone:
    // one that a clip leaves alone stays as the clip before it had it.
    let played = |name: &str, on_disk: bool, steps: &[&str]| {
        let dir = project(
            name,
            &[
                "scenes/locomotion_demo.scene",
                "materials/floor.material",
                "Defeated.fbx",
                "Defeated.fbx.import",
                "Defeated_Beta_HighLimbsGeoSG3.material",
                "Defeated_Beta_Joints_MAT1.material",
                "graphs/locomotion_demo.animgraph",
                "anims/Idle.anim",
                "anims/Idle_1.anim",
                "anims/Running.anim",
                "anims/Walking.anim",
            ],
        );
        // The other one, under the name that is played or beside it.
        let anims = dir.join("content/anims");
        let copy = if on_disk { "Idle.anim" } else { "Other.anim" };
        std::fs::copy(anims.join("Idle_1.anim"), anims.join(copy)).expect("copied");
        let play = [
            r#"Tap(key: F5)"#,
            r#"AssertWidget(widget: "dock/viewport:0/play state", text: "Playing")"#,
            r#"Capture("playing")"#,
        ];
        let captures = dir.join("captures");
        let mut editor = editor_on(
            "scenes/locomotion_demo.scene",
            &dir,
            &[steps, &play].concat(),
        );
        editor.arg("--capture").arg(&captures).current_dir(&dir);
        let output = editor.output().expect("the client starts");
        assert!(output.status.success(), "{}", stderr(&output));
        let mut files = std::fs::read_dir(captures).expect("captured").flatten();
        let picture = files.find(|file| file.path().extension().is_some_and(|e| e == "png"));
        view(&read_png(&picture.expect("one").path()).expect("a picture"))
    };
    let once = [
        r#"Tap(key: F5)"#,
        r#"AssertWidget(widget: "dock/viewport:0/play state", text: "Playing")"#,
        r#"Tap(key: F5)"#,
    ];
    let swap = [
        r#"Click(widget: "dock/assets/search")"#,
        r#"Type(".anim")"#,
        r#"Click(widget: "dock/assets/items/anims|Idle.anim")"#,
        r#"Tap(key: F2)"#,
        r#"Type("before")"#,
        r#"Tap(key: Enter)"#,
        r#"Click(widget: "dock/assets/items/anims|Other.anim")"#,
        r#"Tap(key: F2)"#,
        r#"Type("Idle")"#,
        r#"Tap(key: Enter)"#,
        r#"AssertWidget(widget: "dock/assets/items/anims|before.anim")"#,
    ];
    let swapped = [&once[..], &swap].concat();
    let runs = [
        ("anim-idle", false, &once[..]),
        ("anim-other", true, &once),
        ("anim-changed", false, &swapped),
    ];
    let [idle, other, changed] = std::thread::scope(|scope| {
        let played = &played;
        runs.map(|(name, on_disk, steps)| scope.spawn(move || played(name, on_disk, steps)))
            .map(|run| run.join().expect("the run"))
    });
    assert!(idle != other, "two animations look alike");
    assert!(changed == other, "it plays what was there before");
}

/// The inside of the viewport, without the panels around it.
fn view(picture: &Image) -> Vec<u8> {
    let row = picture.size()[0] as usize * 4;
    let rows = picture.rgba().chunks(row).skip(150).take(350);
    rows.flat_map(|row| &row[240 * 4..960 * 4])
        .copied()
        .collect()
}

#[test]
fn a_mesh_keeps_its_undo_history_through_revert_and_reimport() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("imports-mesh-fields", &[]);
    common::project::run(
        &dir,
        &[
            r#"Click(widget: "dock/assets/search")"#,
            r#"Type("Duck.glb")"#,
            r#"DoubleClick(widget: "dock/assets/items/models|Duck.glb")"#,
            r#"Click(widget: "dock/mesh:models|Duck.glb/Materials")"#,
            r#"AssertWidget(widget: "dock/mesh:models|Duck.glb/Import/Revert", exists: false)"#,
            r#"Click(widget: "dock/mesh:models|Duck.glb/Import/Advanced")"#,
            r#"Click(widget: "dock/mesh:models|Duck.glb/Import/Flip textures")"#,
            r#"AssertNamed"#,
            r#"Click(widget: "dock/mesh:models|Duck.glb/Import/Revert")"#,
            r#"AssertWidget(widget: "dock/mesh:models|Duck.glb/Import/Flip textures", checked: false)"#,
            r#"Tap(key: KeyZ, with: [ControlLeft])"#,
            r#"AssertWidget(widget: "dock/mesh:models|Duck.glb/Import/Flip textures", checked: true)"#,
            r#"AssertWidget(widget: "status/save", text: "Save and Reimport")"#,
            r#"Click(widget: "status/save")"#,
            r#"AssertWidget(widget: "dock/mesh:models|Duck.glb/Import/Flip textures", checked: true)"#,
            r#"Tap(key: KeyZ, with: [ControlLeft])"#,
            r#"AssertWidget(widget: "dock/mesh:models|Duck.glb/Import/Flip textures", checked: false)"#,
        ],
    );
    // Undo changes the open document, until its next save.
    assert!(common::project::content(&dir, "models/Duck.glb.import").contains("flip_uvs: true"));
}

#[test]
fn replacing_a_model_requires_confirmation_and_keeps_the_other_files() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("replace-model", &[]);
    let target = dir.join("content/tree.obj");
    std::fs::write(&target, obj(1)).expect("original");
    std::fs::write(dir.join("tree.obj"), obj(2)).expect("replacement");
    let ask = [
        r#"DropFiles(["tree.obj"])"#,
        r#"DoubleClick(widget: "Import Model/name")"#,
        r#"Tap(key: KeyA, with: [ControlLeft])"#,
        r#"Type("tree")"#,
        r#"Click(widget: "Import Model/name/Replace…")"#,
        r#"AssertWidget(widget: "Replace File?/Replace")"#,
    ];
    common::project::run(
        &dir,
        &[
            &ask[..],
            &[
                r#"Tap(key: Escape)"#,
                r#"Click(widget: "Import Model/Cancel")"#,
            ],
        ]
        .concat(),
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), obj(1));
    common::project::run(
        &dir,
        &[
            &ask[..],
            &[
                r#"Click(widget: "Replace File?/Replace")"#,
                r#"AssertWidget(widget: "Import Model/Cancel", exists: false)"#,
            ],
        ]
        .concat(),
    );
    assert_eq!(std::fs::read_to_string(target).unwrap(), obj(2));
    assert!(!dir.join("content/tree_1.obj").exists());
}

#[test]
fn replacing_a_copy_can_be_cancelled_before_writing() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("replace-copy", &[]);
    let target = dir.join("content/data.ron");
    std::fs::write(&target, "old").unwrap();
    std::fs::write(dir.join("data.ron"), "new").unwrap();
    let ask = [
        r#"Click(widget: "dock/assets/add")"#,
        r#"Click(widget: "dock/assets/add/Import…")"#,
        r#"Click(widget: "dock/assets/Import Asset/file")"#,
        r#"Type("data.ron")"#,
        r#"DoubleClick(widget: "dock/assets/Import Asset/name")"#,
        r#"Tap(key: KeyA, with: [ControlLeft])"#,
        r#"Type("data")"#,
        r#"Click(widget: "dock/assets/Import Asset/name/Replace…")"#,
        r#"AssertWidget(widget: "dock/assets/Replace File?/Replace")"#,
    ];
    common::project::run(
        &dir,
        &[
            &ask[..],
            &[r#"Click(widget: "dock/assets/Replace File?/Cancel")"#],
        ]
        .concat(),
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "old");
    common::project::run(
        &dir,
        &[
            &ask[..],
            &[r#"Click(widget: "dock/assets/Replace File?/Replace")"#],
        ]
        .concat(),
    );
    assert_eq!(std::fs::read_to_string(target).unwrap(), "new");
    assert!(!dir.join("content/data_1.ron").exists());
}
