//! Closing and saving in the editor without losing work, end to end on the
//! built binary. Each test runs in a small project of its own, so what a
//! save wrote can be read back.
//!
//! Needs a Vulkan device, like `headless.rs`.
#![cfg(feature = "editor")]

mod common;

use common::project::{content, editor, editor_on, project, run};
use common::{stderr, vulkan_support};
use golden_image::{compare, read_png, Tolerance};
use rust_engine::engine::assets::asset_source::AssetFiles;
use rust_engine::engine::input::input_file::INPUT_FILE;
use std::path::{Path, PathBuf};
use std::process::Output;

const DUPLICATE_THE_DUCK: [&str; 3] = [
    r#"Click(widget: "dock/hierarchy/entities/Duck")"#,
    r#"Click(widget: "menu/Edit")"#,
    r#"Click(widget: "menu/Edit/Duplicate")"#,
];
const EXIT: [&str; 2] = [
    r#"Click(widget: "menu/File")"#,
    r#"Click(widget: "menu/File/Exit")"#,
];
const OPEN_THE_CURVE: [&str; 3] = [
    r#"Click(widget: "dock/assets/search")"#,
    r#"Type("duck_hop")"#,
    r#"DoubleClick(widget: "dock/assets/items/curves|duck_hop.curve")"#,
];
const OPEN_THE_PALETTE: &str = r#"Tap(key: KeyP, with: [ControlLeft, ShiftLeft])"#;
const EDIT_THE_CURVE: &str =
    r#"Drag(from: Widget("dock/curve:curves|duck_hop.curve/keys/2"), to: At(640, 300))"#;
const CLOSE_THE_CURVE: &str = r#"Click(widget: "dock/tabs/curve:curves|duck_hop.curve/close")"#;

/// Whether the editor closed itself, and did not just reach the last frame.
fn exited(output: &Output) -> bool {
    String::from_utf8_lossy(&output.stdout).contains("Closing...")
}

/// Whether the cache has the collision of the scene as its file is now.
fn is_cooked(project: &Path, scene: &str) -> bool {
    let files = AssetFiles::in_folder(project.join("content"));
    cook::collision::kept(&files, scene).is_some()
}

fn ducks(project: &Path, scene: &str) -> usize {
    content(project, scene).matches("name: \"Duck").count()
}

#[test]
fn exit_asks_about_unsaved_work_and_does_what_the_answer_says() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-exit", &[]);
    let clean = run(&dir, &EXIT);
    assert!(exited(&clean), "nothing unsaved, nothing to ask");

    let answer = |button: &'static str| {
        let click = format!("Click(widget: \"Save Changes?/{button}\")");
        let steps = [&DUPLICATE_THE_DUCK[..], &EXIT, &[&click]].concat();
        exited(&run(&dir, &steps))
    };
    assert!(!answer("Cancel"), "Cancel keeps the editor open");
    assert_eq!(ducks(&dir, "scenes/demo.scene"), 1);
    assert!(answer("Discard"));
    assert_eq!(ducks(&dir, "scenes/demo.scene"), 1);
    assert!(answer("Save"));
    assert_eq!(ducks(&dir, "scenes/demo.scene"), 2);
}

/// A number that somebody types is part of what they save, also without Enter.
#[test]
fn a_save_takes_a_typed_number_along() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-typed", &[]);
    let steps = [
        r#"Click(widget: "dock/hierarchy/entities/Duck")"#,
        r#"Click(widget: "dock/inspector/Transform/Position/x")"#,
        r#"Tap(key: KeyA, with: [ControlLeft])"#,
        r#"Type("71.5")"#,
        r#"Tap(key: KeyS, with: [ControlLeft])"#,
    ];
    run(&dir, &steps);
    assert!(content(&dir, "scenes/demo.scene").contains("71.5"));
}

/// It has nothing to save, and its field keeps the keyboard.
#[test]
fn the_save_key_leaves_a_palette_alone() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-palette", &[]);
    let steps = [
        OPEN_THE_PALETTE,
        r#"Type("save sce")"#,
        r#"Tap(key: KeyS, with: [ControlLeft])"#,
        r#"Type("ne as")"#,
        r#"Tap(key: Enter)"#,
        r#"AssertWidget(widget: "Save Scene As/Save")"#,
    ];
    run(&dir, &steps);
}

/// A new scene has no file, so saving it on the way out asks for a name.
#[test]
fn exit_saves_a_scene_without_a_file_through_save_as() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-untitled", &[]);
    let steps = [
        &[
            r#"Click(widget: "dock/hierarchy/entities/Duck")"#,
            r#"MoveTo(At(640, 300))"#,
            r#"Tap(key: KeyC, with: [ControlLeft])"#,
            r#"Click(widget: "dock/new tab")"#,
            r#"MoveTo(At(640, 300))"#,
            r#"Tap(key: KeyV, with: [ControlLeft])"#,
        ][..],
        &EXIT,
        &[
            r#"Click(widget: "Save Changes?/Save")"#,
            r#"Tap(key: KeyA, with: [ControlLeft])"#,
            r#"Type("second")"#,
            r#"Tap(key: Enter)"#,
        ],
    ]
    .concat();
    assert!(exited(&run(&dir, &steps)));
    assert_eq!(ducks(&dir, "scenes/second.scene"), 1);
    // The exit waits for the cook that a save starts.
    assert!(is_cooked(&dir, "scenes/second.scene"));
}

#[test]
fn closing_an_unsaved_scene_tab_asks_first() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-scene-tab", &[]);
    let steps = [
        &DUPLICATE_THE_DUCK[..],
        &[
            r#"Click(widget: "dock/new tab")"#,
            r#"Click(widget: "dock/tabs/viewport:0/close")"#,
            r#"Click(widget: "Save Changes?/Cancel")"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:0")"#,
            r#"Click(widget: "dock/tabs/viewport:0/close")"#,
            r#"Click(widget: "Save Changes?/Save")"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:0", exists: false)"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:1", checked: true)"#,
        ],
    ]
    .concat();
    run(&dir, &steps);
    assert_eq!(ducks(&dir, "scenes/demo.scene"), 2);
}

#[test]
fn closing_an_unsaved_mesh_editor_asks_first() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project(
        "unsaved-mesh",
        &[
            "Defeated.fbx",
            "Defeated.fbx.import",
            "Defeated_Beta_HighLimbsGeoSG3.material",
            "Defeated_Beta_Joints_MAT1.material",
        ],
    );
    let before = content(&dir, "Defeated.fbx.import");
    run(
        &dir,
        &[
            r#"DoubleClick(widget: "dock/assets/items/Defeated.fbx")"#,
            r#"Click(widget: "dock/mesh:Defeated.fbx/Materials/Beta_HighLimbsGeoSG3")"#,
            r#"Click(widget: "dock/mesh:Defeated.fbx/Materials/Beta_HighLimbsGeoSG3/None")"#,
            r#"Click(widget: "dock/tabs/mesh:Defeated.fbx/close")"#,
            r#"AssertWidget(widget: "dock/tabs/mesh:Defeated.fbx")"#,
            r#"Click(widget: "Save Changes?/Save")"#,
            r#"AssertWidget(widget: "dock/tabs/mesh:Defeated.fbx", exists: false)"#,
        ],
    );
    assert_ne!(content(&dir, "Defeated.fbx.import"), before);
}

/// Save and close keeps the document when the file cannot be written.
#[test]
fn a_curve_that_cannot_be_saved_stays_open() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-curve", &["curves/duck_hop.curve"]);
    let before = content(&dir, "curves/duck_hop.curve");
    let steps = [
        &OPEN_THE_CURVE[..],
        &[
            EDIT_THE_CURVE,
            CLOSE_THE_CURVE,
            r#"Click(widget: "Save Changes?/Save")"#,
            r#"Click(widget: "Could Not Save/OK")"#,
            r#"AssertWidget(widget: "dock/tabs/curve:curves|duck_hop.curve")"#,
            CLOSE_THE_CURVE,
            r#"AssertWidget(widget: "Save Changes?/Save")"#,
        ],
    ]
    .concat();
    let child = editor(&dir, &steps).spawn().expect("the client starts");
    // A folder where the save puts its temporary file makes it fail on
    // every platform.
    let in_the_way = format!("content/curves/duck_hop.curve.{}.tmp", child.id());
    std::fs::create_dir(dir.join(in_the_way)).expect("writable");
    let output = child.wait_with_output().expect("the client ends");
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(content(&dir, "curves/duck_hop.curve"), before);
}

/// A drag marks its document unsaved only when it ends, and an exit can come
/// before that.
#[test]
fn exit_in_the_middle_of_a_drag_saves_it() {
    if vulkan_support().is_none() {
        return;
    }
    for (file, tab, part) in [
        (
            "curves/duck_hop.curve",
            "curve:curves|duck_hop.curve",
            "keys/2",
        ),
        ("graphs/demo.graph", "graph:graphs|demo.graph", "nodes/calc"),
    ] {
        let dir = project("unsaved-mid-drag", &[file]);
        let before = content(&dir, file);
        let item = file.replace('/', "|");
        let (_, name) = file.split_once('/').expect("a folder");
        let steps = [
            r#"Click(widget: "dock/assets/search")"#,
            &format!("Type({name:?})"),
            &format!("DoubleClick(widget: \"dock/assets/items/{item}\")"),
            &format!("MoveTo(Widget(\"dock/{tab}/{part}\"))"),
            "MouseDown(Left)",
            "MoveTo(At(640, 280))",
            "MoveTo(At(640, 300))",
            OPEN_THE_PALETTE,
            r#"Type("quit")"#,
            r#"Tap(key: Enter)"#,
            r#"AssertWidget(widget: "Save Changes?/Save")"#,
            "MouseUp(Left)",
            r#"Click(widget: "Save Changes?/Save")"#,
        ];
        assert!(exited(&run(&dir, &steps)), "{file}");
        assert_ne!(content(&dir, file), before, "{file}");
    }
}

#[test]
fn save_as_replaces_another_scene_only_on_request() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-replace", &["scenes/main.scene"]);
    let before = content(&dir, "scenes/main.scene");
    let ask = [
        r#"Click(widget: "dock/new tab")"#,
        r#"Tap(key: KeyS, with: [ControlLeft])"#,
        r#"Tap(key: KeyA, with: [ControlLeft])"#,
        r#"Type("main")"#,
        r#"Tap(key: Enter)"#,
        r#"Tap(key: Enter)"#,
        r#"AssertWidget(widget: "Save Scene As/Replace")"#,
    ];
    run(&dir, &ask);
    assert_eq!(content(&dir, "scenes/main.scene"), before);

    let review = [&ask[..], &[r#"Click(widget: "Save Scene As/Replace")"#]].concat();
    run(
        &dir,
        &[&review[..], &[r#"Click(widget: "Replace File?/Cancel")"#]].concat(),
    );
    assert_eq!(content(&dir, "scenes/main.scene"), before);
    let replace = [&review[..], &[r#"Click(widget: "Replace File?/Replace")"#]].concat();
    run(&dir, &replace);
    assert_ne!(content(&dir, "scenes/main.scene"), before);
}

/// The filename keeps the keyboard while Save Scene As is open, also after a
/// name that is taken, and the editor has it again afterwards.
#[test]
fn save_as_gives_the_keys_back() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-keys", &["scenes/main.scene"]);
    let ask = [
        r#"Click(widget: "dock/new tab")"#,
        r#"Click(widget: "dock/hierarchy/add")"#,
        r#"Click(widget: "dock/hierarchy/add/Sphere")"#,
        r#"Tap(key: KeyS, with: [ControlLeft])"#,
        r#"Tap(key: KeyA, with: [ControlLeft])"#,
        r#"Type("main")"#,
        r#"Tap(key: Enter)"#,
        r#"AssertWidget(widget: "Save Scene As/Replace")"#,
    ];
    let undo = [
        r#"AssertWidget(widget: "Save Scene As/name", exists: false)"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Sphere")"#,
        r#"Tap(key: KeyZ, with: [ControlLeft])"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Sphere", exists: false)"#,
    ];
    let another = [r#"Type("2")"#, r#"Tap(key: Enter)"#];
    run(&dir, &[&ask[..], &another, &undo].concat());
    assert!(dir.join("content/scenes/main2.scene").exists());
    run(&dir, &[&ask[..], &[r#"Tap(key: Escape)"#], &undo].concat());
}

/// The Save button writes what Ctrl+S writes: the document in front, and the
/// scene when that is in front.
#[test]
fn the_save_button_saves_what_is_in_front() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-toolbar", &["curves/duck_hop.curve"]);
    let curve = content(&dir, "curves/duck_hop.curve");
    let steps = [
        &DUPLICATE_THE_DUCK[..],
        &OPEN_THE_CURVE,
        &[EDIT_THE_CURVE, r#"Click(widget: "status/save")"#],
    ]
    .concat();
    run(&dir, &steps);
    assert_ne!(content(&dir, "curves/duck_hop.curve"), curve);
    assert_eq!(ducks(&dir, "scenes/demo.scene"), 1);

    let steps = [
        &DUPLICATE_THE_DUCK[..],
        &[r#"Click(widget: "status/save")"#],
    ]
    .concat();
    run(&dir, &steps);
    assert_eq!(ducks(&dir, "scenes/demo.scene"), 2);
}

/// Playing and stopping changes nothing about what is saved, and the
/// running game is never written over the scene.
#[test]
fn play_mode_neither_saves_the_scene_nor_forgets_it_is_unsaved() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-play", &[]);
    let before = content(&dir, "scenes/demo.scene");
    let steps = [
        &DUPLICATE_THE_DUCK[..],
        &[
            r#"Click(widget: "toolbar/play")"#,
            r#"Tap(key: F1)"#,
            r#"MoveTo(At(640, 300))"#,
            r#"Tap(key: KeyS, with: [ControlLeft])"#,
            OPEN_THE_PALETTE,
            r#"AssertWidget(widget: "command palette/search")"#,
            r#"Type("save scene as")"#,
            r#"Tap(key: Enter)"#,
            r#"AssertWidget(widget: "Save Scene As/Save", exists: false)"#,
            // It says why not, and stays open.
            r#"Tap(key: Escape)"#,
            r#"Tap(key: F5)"#,
        ],
        &EXIT,
        &[r#"AssertWidget(widget: "Save Changes?/Save")"#],
    ]
    .concat();
    run(&dir, &steps);
    assert_eq!(content(&dir, "scenes/demo.scene"), before);
}

/// What was changed in the game, or after Stop still waits, is in no file: the close asks.
#[test]
fn exit_asks_about_the_values_that_a_game_changed() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-in-game", &[]);
    let before = content(&dir, "scenes/demo.scene");
    let set_in_game = [
        r#"Click(widget: "dock/hierarchy/entities/Duck")"#,
        r#"Tap(key: F5)"#,
        r#"Tap(key: F8)"#,
        r#"DoubleClick(widget: "dock/inspector/Transform/Position/x")"#,
        r#"Tap(key: KeyA, with: [ControlLeft])"#,
        r#"Type("71.5")"#,
        r#"Tap(key: Enter)"#,
    ];
    let list = |button: &str| format!(r#"Click(widget: "Changed While Playing/{button}")"#);
    let exit_with = |steps: &[&str]| exited(&run(&dir, &[&set_in_game, steps].concat()));

    let [later, discard, keep] = ["Decide Later", "Discard", "Keep"].map(list);
    assert!(
        !exit_with(&[&EXIT[..], &[&later]].concat()),
        "it stays open"
    );
    let stop = r#"Tap(key: F5)"#;
    // Escape is the way out of the list, and no answer.
    let escape = r#"Tap(key: Escape)"#;
    assert!(!exit_with(&[&[stop], &EXIT[..], &[escape]].concat()));
    // Another game ends the close that waited.
    let play = [OPEN_THE_PALETTE, r#"Type("play")"#, r#"Tap(key: Enter)"#];
    let chip = r#"Click(widget: "dock/viewport:0/Discard")"#;
    let again = [&[stop], &EXIT[..], &play, &set_in_game[2..], &[stop, chip]].concat();
    assert!(!exit_with(&again));
    assert!(exit_with(&[&[stop], &EXIT[..], &[&discard]].concat()));
    assert_eq!(content(&dir, "scenes/demo.scene"), before);
    let save = r#"Click(widget: "Save Changes?/Save")"#;
    assert!(exit_with(&[&EXIT[..], &[&keep, save]].concat()));
    assert!(content(&dir, "scenes/demo.scene").contains("71.5"));
}

/// A document is no part of the game that runs.
#[test]
fn delete_works_in_a_document_while_the_game_runs() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-play-delete", &["curves/duck_hop.curve"]);
    let keys = || {
        content(&dir, "curves/duck_hop.curve")
            .matches("interp:")
            .count()
    };
    let before = keys();
    let steps = [
        &OPEN_THE_CURVE[..],
        &[
            r#"Tap(key: F5)"#,
            r#"Tap(key: F8)"#,
            r#"Click(widget: "dock/tabs/curve:curves|duck_hop.curve")"#,
            r#"Click(widget: "dock/curve:curves|duck_hop.curve/keys/2")"#,
            r#"Tap(key: Delete)"#,
            r#"Tap(key: KeyS, with: [ControlLeft])"#,
        ],
    ]
    .concat();
    run(&dir, &steps);
    assert_eq!(keys(), before - 1);
}

/// Two tabs on one file would overwrite each other's edits, whichever way
/// the name is spelled.
#[test]
fn save_as_refuses_a_scene_that_is_open_in_another_tab() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-two-tabs", &[]);
    let before = content(&dir, "scenes/demo.scene");
    run(
        &dir,
        &[
            r#"Click(widget: "dock/new tab")"#,
            r#"Tap(key: KeyS, with: [ControlLeft])"#,
            r#"Tap(key: KeyA, with: [ControlLeft])"#,
            r#"Type("./demo")"#,
            r#"Tap(key: Enter)"#,
            r#"AssertWidget(widget: "Save Scene As/Save", enabled: false)"#,
        ],
    );
    assert_eq!(content(&dir, "scenes/demo.scene"), before);
}

/// The Asset Browser spells a path in its own way, and still finds the tab.
#[test]
fn a_scene_saved_under_another_spelling_opens_in_its_own_tab() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-spelling", &["scenes/main.scene"]);
    run(
        &dir,
        &[
            r#"Click(widget: "dock/new tab")"#,
            r#"Tap(key: KeyS, with: [ControlLeft])"#,
            r#"Tap(key: KeyA, with: [ControlLeft])"#,
            r#"Type("./main")"#,
            r#"Tap(key: Enter)"#,
            r#"Click(widget: "Save Scene As/Replace")"#,
            r#"Click(widget: "Replace File?/Replace")"#,
            r#"Click(widget: "dock/tabs/viewport:0")"#,
            r#"Click(widget: "dock/assets/search")"#,
            r#"Type("main")"#,
            r#"DoubleClick(widget: "dock/assets/items/scenes|main.scene")"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:1", checked: true)"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:2", exists: false)"#,
        ],
    );
}

/// Save As belongs to the scene it was opened for, and the question about
/// closing the editor shows above it.
#[test]
fn a_command_under_the_save_as_dialog_does_not_mix_up_scenes() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-save-as", &[]);
    let save_as = [
        OPEN_THE_PALETTE,
        r#"Type("save scene as")"#,
        r#"Tap(key: Enter)"#,
        r#"AssertWidget(widget: "Save Scene As/Save")"#,
        OPEN_THE_PALETTE,
    ];
    let other_scene = [
        &save_as[..],
        &[
            r#"Type("new scene")"#,
            r#"Tap(key: Enter)"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:1", checked: true)"#,
            r#"AssertWidget(widget: "Save Scene As/Save", exists: false)"#,
        ],
    ]
    .concat();
    run(&dir, &other_scene);

    let quit = [
        &DUPLICATE_THE_DUCK[..],
        &save_as,
        &[
            r#"Type("quit")"#,
            r#"Tap(key: Enter)"#,
            r#"Click(widget: "Save Changes?/Discard")"#,
        ],
    ]
    .concat();
    assert!(exited(&run(&dir, &quit)));
}

/// The tab the dock shows next is the scene that keys and saves act on.
#[test]
fn the_scene_shown_after_a_close_is_the_active_one() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-middle-tab", &[]);
    run(
        &dir,
        &[
            r#"Click(widget: "dock/new tab")"#,
            r#"Click(widget: "dock/new tab")"#,
            r#"Click(widget: "dock/new tab")"#,
            // Left of the scene in front: that one stays in front.
            r#"Click(widget: "dock/tabs/viewport:2")"#,
            r#"Click(widget: "dock/tabs/viewport:1/close")"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:2", checked: true)"#,
            // The one in front: its right neighbour takes over.
            r#"Click(widget: "dock/tabs/viewport:2/close")"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:3", checked: true)"#,
            r#"Click(widget: "dock/tabs/viewport:0/close")"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:3", checked: true)"#,
            r#"Tap(key: KeyS, with: [ControlLeft])"#,
            // It has no file yet, so this asks for a name.
            r#"AssertWidget(widget: "Save Scene As/Save")"#,
        ],
    );
}

/// The tab of a material writes the file with the one Save, and a step back is unsaved again.
#[test]
fn a_material_is_saved_from_its_tab() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-material", &["materials/floor.material"]);
    const METALLIC: &str = "dock/material:materials|floor.material/Surface/Metallic";
    let saved = r#"AssertWidget(widget: "status/unsaved", exists: false)"#;
    let steps = [
        r#"Click(widget: "dock/assets/search")"#,
        r#"Type("floor.material")"#,
        r#"DoubleClick(widget: "dock/assets/items/materials|floor.material")"#,
        saved,
        &format!("Click(widget: {METALLIC:?})"),
        r#"Tap(key: KeyA, with: [ControlLeft])"#,
        r#"Type("0.75")"#,
        r#"Tap(key: Enter)"#,
        r#"AssertWidget(widget: "status/unsaved", text: "floor unsaved", enabled: true)"#,
        r#"Tap(key: KeyS, with: [ControlLeft])"#,
        saved,
        r#"Tap(key: KeyZ, with: [ControlLeft])"#,
        r#"AssertWidget(widget: "status/unsaved", text: "floor unsaved", enabled: true)"#,
    ];
    let before = content(&dir, "materials/floor.material");
    assert!(before.contains("metallic_factor: 0.0"), "{before}");
    run(&dir, &steps);
    let after = content(&dir, "materials/floor.material");
    assert_eq!(
        after,
        before.replace("metallic_factor: 0.0", "metallic_factor: 0.75")
    );
}

/// Save has nothing to write there, and the file may have more than the tab knows.
#[test]
fn a_material_without_changes_is_not_written() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("clean-material", &["materials/floor.material"]);
    let by_hand = format!("// By hand.\n{}", content(&dir, "materials/floor.material"));
    let file = dir.join("content/materials/floor.material");
    std::fs::write(file, &by_hand).expect("written");
    let steps = [
        r#"Click(widget: "dock/assets/search")"#,
        r#"Type("floor.material")"#,
        r#"DoubleClick(widget: "dock/assets/items/materials|floor.material")"#,
        r#"Click(widget: "dock/material:materials|floor.material/Surface/Metallic")"#,
        r#"Tap(key: KeyS, with: [ControlLeft])"#,
        r#"AssertWidget(widget: "status/unsaved", exists: false)"#,
    ];
    run(&dir, &steps);
    assert_eq!(content(&dir, "materials/floor.material"), by_hand);
}

#[test]
fn exit_asks_about_unsaved_animation_markers() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-markers", &["Defeated.fbx", "Defeated.fbx.import"]);
    let steps = [
        r#"RightClick(widget: "dock/assets/items/Defeated.fbx")"#,
        r#"Click(widget: "dock/assets/items/Defeated.fbx/context/Open Animation")"#,
        r#"Click(widget: "dock/clip:Defeated.fbx/Markers/Add Marker")"#,
        OPEN_THE_PALETTE,
        r#"Type("quit")"#,
        r#"Tap(key: Enter)"#,
        r#"Click(widget: "Save Changes?/Save")"#,
    ];
    let before = content(&dir, "Defeated.fbx.import");
    assert!(before.contains("events: []"), "{before}");
    assert!(exited(&run(&dir, &steps)));
    let after = content(&dir, "Defeated.fbx.import");
    assert!(!after.contains("events: []"), "{after}");
}

/// A scene that does not load opens no tab, so there is nothing to save
/// over the file.
#[test]
fn a_scene_that_does_not_load_keeps_its_file() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-broken", &[]);
    let broken = "(version: \"1.0\", name: \"Broken\", entities: [";
    std::fs::write(dir.join("content/scenes/broken.scene"), broken).expect("writable");
    let steps = [
        r#"Click(widget: "dock/assets/search")"#,
        r#"Type("broken")"#,
        r#"DoubleClick(widget: "dock/assets/items/scenes|broken.scene")"#,
        r#"Capture("could-not-open")"#,
        r#"Click(widget: "Could Not Open/OK")"#,
        r#"AssertWidget(widget: "dock/tabs/viewport:1", exists: false)"#,
        r#"MoveTo(At(640, 300))"#,
        r#"Tap(key: KeyS, with: [ControlLeft])"#,
    ];
    let output = editor(&dir, &steps)
        .arg("--capture")
        .arg(dir.join("captures"))
        .output()
        .expect("the client starts");
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(content(&dir, "scenes/broken.scene"), broken);
}

/// The Inspector and the Hierarchy write to the world on their own, so each
/// has to say that the scene is unsaved, and only when it is.
#[test]
fn edits_in_the_inspector_and_the_hierarchy_are_unsaved_work() {
    if vulkan_support().is_none() {
        return;
    }
    const DUCK: &str = r#"Click(widget: "dock/hierarchy/entities/Duck")"#;
    const RENAME: [&str; 2] = [DUCK, r#"Tap(key: F2)"#];
    const ENTER: &str = r#"Tap(key: Enter)"#;
    let dir = project("unsaved-panels", &[]);
    let asks = |edit: &[&str]| !exited(&run(&dir, &[edit, &EXIT].concat()));

    assert!(
        asks(&[
            DUCK,
            r#"Click(widget: "dock/inspector/Transform/Position/x")"#,
            r#"Type("3")"#,
            ENTER,
        ]),
        "a moved entity"
    );
    assert!(
        asks(&[r#"Click(widget: "dock/hierarchy/add")"#, ENTER]),
        "a new entity"
    );
    assert!(
        asks(&[&RENAME[..], &[r#"Type("Goose")"#, ENTER]].concat()),
        "a renamed entity"
    );
    assert!(
        !asks(
            &[
                &RENAME[..],
                &[
                    ENTER,
                    r#"Click(widget: "dock/hierarchy/entities/Main Camera")"#,
                    r#"Click(widget: "dock/hierarchy/entities/Sun")"#,
                ]
            ]
            .concat()
        ),
        "looking around"
    );
    // It is in the file of the scene.
    assert!(
        asks(&[r#"Click(widget: "dock/hierarchy/entities/Duck/visible")"#]),
        "an entity that is hidden in the editor"
    );
}

/// The click on the × also ends the edit, in the same frame.
#[test]
fn an_edit_that_the_close_button_ends_is_unsaved_work() {
    if vulkan_support().is_none() {
        return;
    }
    const DUCK: &str = r#"Click(widget: "dock/hierarchy/entities/Duck")"#;
    let dir = project("unsaved-same-frame", &[]);
    for (start, text) in [
        (
            r#"Click(widget: "dock/inspector/Transform/Position/x")"#,
            r#"Type("3")"#,
        ),
        (r#"Tap(key: F2)"#, r#"Type("Goose")"#),
    ] {
        run(
            &dir,
            &[
                r#"Click(widget: "dock/new tab")"#,
                r#"Click(widget: "dock/tabs/viewport:0")"#,
                DUCK,
                start,
                text,
                r#"Click(widget: "dock/tabs/viewport:0/close")"#,
                r#"AssertWidget(widget: "Save Changes?/Cancel")"#,
            ],
        );
    }
}

/// The field that has the number goes with its panel.
#[test]
fn a_key_that_hides_the_panel_leaves_what_was_typed_in_it() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-hidden-panel", &[]);
    let steps = [
        r#"Click(widget: "dock/hierarchy/entities/Duck")"#,
        // In the panel it takes the whole height, so that the row is in sight.
        r#"Drag(from: Widget("dock/split/hierarchy+assets"), to: At(640, 200))"#,
        r#"Drag(from: Widget("dock/tabs/inspector"), to: Widget("dock/tabs/assets"))"#,
        r#"Click(widget: "dock/inspector/Transform/Position/x")"#,
        r#"Type("71.5")"#,
        r#"Tap(key: Space, with: [ControlLeft])"#,
        r#"AssertWidget(widget: "dock/inspector/Transform", exists: false)"#,
        r#"Tap(key: KeyS, with: [ControlLeft])"#,
    ];
    run(&dir, &steps);
    let scene = content(&dir, "scenes/demo.scene");
    assert!(scene.contains("71.5"), "{scene}");
}

/// The field shows fewer decimals than the file has.
#[test]
fn a_look_into_a_number_field_does_not_round_the_value() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-look", &[]);
    let scene = content(&dir, "scenes/demo.scene");
    let precise = scene.replacen(
        "position: (0.0, 0.0, 0.0)",
        "position: (1.23456, 0.0, 0.0)",
        1,
    );
    assert_ne!(precise, scene);
    std::fs::write(dir.join("content/scenes/demo.scene"), precise).expect("writable");
    let look = [
        r#"Click(widget: "dock/hierarchy/entities/Duck")"#,
        r#"Click(widget: "dock/inspector/Transform/Position/x")"#,
        r#"Click(widget: "dock/hierarchy/entities/Duck")"#,
    ];
    assert!(exited(&run(&dir, &[&look[..], &EXIT].concat())));
}

/// A move that Play cuts short can be undone after Stop.
#[test]
fn a_move_that_play_cuts_short_can_be_undone() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-play-drag", &[]);
    let y = |value: &str| {
        format!(r#"AssertWidget(widget: "dock/inspector/Transform/Position/y", value: "{value}")"#)
    };
    let steps = [
        // Without the entity before it, the Duck has another handle after Stop.
        r#"Click(widget: "dock/hierarchy/entities/Main Camera")"#,
        r#"Tap(key: Delete)"#,
        r#"Click(widget: "dock/hierarchy/entities/Duck")"#,
        r#"Click(widget: "dock/viewport:0/translate")"#,
        r#"MoveTo(At(640, 400))"#,
        r#"Tap(key: KeyF)"#,
        // The Y arrow.
        r#"MoveTo(At(615, 293))"#,
        "MouseDown(Left)",
        r#"MoveTo(At(715, 293))"#,
        &y("0.79"),
        r#"Tap(key: F5)"#,
        "MouseUp(Left)",
        // Another selection while the game runs: Stop selects the Duck again.
        r#"Tap(key: F8)"#,
        r#"Click(widget: "dock/hierarchy/entities/Sun")"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Sun", checked: true)"#,
        r#"Tap(key: F5)"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Duck", checked: true)"#,
        &y("0.79"),
        r#"Tap(key: KeyZ, with: [ControlLeft])"#,
        &y("0.0"),
    ];
    run(&dir, &steps);
}

/// The project's input actions are saved with Project Settings, and their file
/// opens there.
#[test]
fn the_input_page_is_saved_with_the_project_settings() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-input", &[]);
    // Save does something while something is unsaved.
    let saved = r#"AssertWidget(widget: "Project Settings/Save", enabled: false)"#;
    let steps = [
        r#"Click(widget: "dock/assets/search")"#,
        r#"Type("default")"#,
        r#"DoubleClick(widget: "dock/assets/items/input|default.input")"#,
        r#"AssertWidget(widget: "Project Settings/categories/Input", checked: true)"#,
        r#"AssertWidget(widget: "Project Settings/Revert", enabled: false)"#,
        saved,
        r#"Click(widget: "Project Settings/New action")"#,
        r#"Type("fly")"#,
        r#"Tap(key: Enter)"#,
        r#"AssertWidget(widget: "Project Settings/Save", enabled: true)"#,
        r#"Click(widget: "Project Settings/Revert")"#,
        saved,
        r#"Click(widget: "Project Settings/New action")"#,
        r#"Type("fly")"#,
        r#"Tap(key: Enter)"#,
        r#"Click(widget: "Project Settings/Save")"#,
        saved,
        r#"Click(widget: "Project Settings/New action")"#,
        r#"Type("hover")"#,
        r#"Tap(key: Enter)"#,
        r#"AssertWidget(widget: "Project Settings/Save", enabled: true)"#,
        r#"Tap(key: KeyS, with: [ControlLeft])"#,
        saved,
        // Another page, but the search knows the names on this one.
        r#"Click(widget: "Project Settings/categories/World")"#,
        r#"Click(widget: "Project Settings/search")"#,
        r#"Type("jump")"#,
        r#"Click(widget: "Project Settings/Jump/Show Action")"#,
        r#"AssertWidget(widget: "Project Settings/actions/jump", checked: true)"#,
    ];
    run(&dir, &steps);
    let file = content(&dir, INPUT_FILE);
    assert!(file.contains("\"fly\"") && file.contains("\"hover\""));
    assert!(!dir.join("project.ron").exists(), "only what changed");

    // The file cannot be written: the changes stay, and stay unsaved, also on
    // the pages of the other file.
    let dir = project("unsaved-input-fails", &[]);
    std::fs::remove_dir_all(dir.join("content/input")).expect("removable");
    std::fs::write(dir.join("content/input"), "").expect("writable");
    let steps = [
        r#"Tap(key: KeyP, with: [ControlLeft, ShiftLeft])"#,
        r#"Type("Input Settings")"#,
        r#"Tap(key: Enter)"#,
        r#"Click(widget: "Project Settings/categories/Input")"#,
        r#"Click(widget: "Project Settings/New action")"#,
        r#"Type("swim")"#,
        r#"Tap(key: Enter)"#,
        r#"Click(widget: "Project Settings/categories/Networking")"#,
        r#"Click(widget: "Project Settings/Connect at the start")"#,
        r#"Click(widget: "Project Settings/categories/Input")"#,
        r#"Click(widget: "Project Settings/Save")"#,
        r#"AssertWidget(widget: "Project Settings/Save", enabled: true)"#,
        r#"AssertWidget(widget: "Project Settings/Revert", enabled: true)"#,
    ];
    run(&dir, &steps);
    assert!(!dir.join("project.ron").exists());
}

/// A key that is bound by pressing it, also Escape, and an action with another name.
#[test]
fn what_is_pressed_is_bound_and_works_in_play() {
    if vulkan_support().is_none() {
        return;
    }
    let scene = "scenes/locomotion_demo.scene";
    let dir = project("unsaved-input-listen", &[scene]);
    let binding = |context: &str| format!("Project Settings/action/{context}/binding 1");
    let bind = |binding: &str, key: &str| {
        [
            format!(r#"Click(widget: "{binding}/Rebind")"#),
            key.to_string(),
            format!(r#"AssertWidget(widget: "{binding}/Cancel", exists: false)"#),
        ]
    };
    let input = |binding: &str, name: &str| {
        format!(r#"AssertWidget(widget: "{binding}/input", value: "{name}")"#)
    };
    let (pause, walk) = (binding("global"), binding("gameplay"));
    let mut steps = [
        OPEN_THE_PALETTE,
        r#"Type("Input Settings")"#,
        r#"Tap(key: Enter)"#,
        r#"Click(widget: "Project Settings/categories/Input")"#,
        r#"Click(widget: "Project Settings/actions/jump")"#,
        r#"Click(widget: "Project Settings/action/more")"#,
        r#"Click(widget: "Project Settings/action/Rename…")"#,
        r#"Tap(key: KeyA, with: [ControlLeft])"#,
        r#"Type("hop")"#,
        r#"Tap(key: Enter)"#,
        r#"AssertWidget(widget: "Project Settings/actions/hop")"#,
    ]
    .map(String::from)
    .to_vec();
    steps.push(r#"Click(widget: "Project Settings/actions/pause")"#.into());
    steps.extend(bind(&pause, "Tap(key: KeyP)"));
    steps.push(input(&pause, "P"));
    steps.extend(bind(&pause, "Tap(key: Escape)"));
    steps.push(input(&pause, "Esc"));
    steps.push(r#"Click(widget: "Project Settings/actions/move")"#.into());
    steps.extend(bind(&walk, "Tap(key: KeyI)"));
    steps.push(input(&walk, "I"));
    let speed = r#"AssertWidget(widget: "dock/inspector/Live/Character Movement/Speed", text: "#;
    let player = r#"Click(widget: "dock/hierarchy/entities/Player")"#;
    steps.extend(
        [
            r#"Click(widget: "Project Settings/Save")"#,
            r#"Tap(key: Escape)"#,
            r#"Click(widget: "dock/hierarchy/search")"#,
            r#"Type("Player")"#,
            player,
            r#"Tap(key: F5)"#,
            "KeyDown(KeyW)",
            &format!(r#"{speed}"0.0 m/s")"#),
            "KeyUp(KeyW)\nKeyDown(KeyI)",
            &format!(r#"{speed}"1.6 m/s")"#),
            "KeyUp(KeyI)",
        ]
        .map(String::from),
    );
    let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
    let mut editor = editor_on(scene, &dir, &steps);
    let output = editor
        .current_dir(&dir)
        .output()
        .expect("the client starts");
    assert!(output.status.success(), "{}", stderr(&output));
    let file = content(&dir, INPUT_FILE);
    assert!(file.contains("action_name: \"hop\"") && !file.contains("action_name: \"jump\""));
}

/// To show a number is no edit, also one that is not exact as an `f32`.
#[test]
fn input_that_is_only_shown_has_no_edits() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-input-shown", &[]);
    let text = content(&dir, INPUT_FILE);
    let pulse = "Pulse(interval: 1.0, trigger_limit: 16777217),";
    let edited = text.replacen("Pressed,", pulse, 1);
    assert_ne!(edited, text);
    std::fs::write(dir.join("content").join(INPUT_FILE), &edited).expect("writable");
    let steps = [
        r#"Click(widget: "dock/assets/search")"#,
        r#"Type("default")"#,
        r#"DoubleClick(widget: "dock/assets/items/input|default.input")"#,
        r#"Click(widget: "Project Settings/actions/ability_1")"#,
        r#"AssertWidget(widget: "Project Settings/action/Triggers", exists: false)"#,
        r#"Click(widget: "Project Settings/action/Advanced")"#,
        r#"AssertWidget(widget: "Project Settings/action/Triggers", checked: true)"#,
        r#"AssertWidget(widget: "Project Settings/action/Triggers/1/Repeat while held/limit")"#,
        r#"Click(widget: "Project Settings/action/Triggers")"#,
        r#"AssertWidget(widget: "Project Settings/action/Triggers", checked: false)"#,
        r#"Click(widget: "Project Settings/action/Triggers")"#,
        r#"AssertWidget(widget: "Project Settings/action/Triggers/1/Repeat while held/limit")"#,
        r#"AssertWidget(widget: "Project Settings/Save", enabled: false)"#,
    ];
    run(&dir, &steps);
}

/// Every open scene has its own copy of the input actions: a save reaches the
/// ones behind other tabs too.
#[test]
fn saved_input_actions_reach_all_open_scenes() {
    if vulkan_support().is_none() {
        return;
    }
    let scene = "scenes/locomotion_demo.scene";
    let dir = project("unsaved-input-scenes", &[scene]);
    let player = r#"Click(widget: "dock/hierarchy/entities/Player")"#;
    let steps = [
        r#"Click(widget: "dock/new tab")"#,
        OPEN_THE_PALETTE,
        r#"Type("Input Settings")"#,
        r#"Tap(key: Enter)"#,
        r#"Click(widget: "Project Settings/categories/Input")"#,
        r#"Click(widget: "Project Settings/actions/move")"#,
        r#"Click(widget: "Project Settings/action/more")"#,
        r#"Click(widget: "Project Settings/action/delete")"#,
        r#"Click(widget: "Delete Action?/Cancel")"#,
        r#"AssertWidget(widget: "Project Settings/actions/move", checked: true)"#,
        r#"Click(widget: "Project Settings/action/more")"#,
        r#"Click(widget: "Project Settings/action/delete")"#,
        r#"Click(widget: "Delete Action?/Delete")"#,
        r#"AssertWidget(widget: "Project Settings/actions/move", exists: false)"#,
        r#"Click(widget: "Project Settings/Save")"#,
        r#"Tap(key: Escape)"#,
        r#"Click(widget: "dock/tabs/viewport:0")"#,
        r#"Click(widget: "dock/hierarchy/search")"#,
        r#"Type("Player")"#,
        player,
        r#"Tap(key: F5)"#,
        "KeyDown(KeyW)",
        r#"AssertWidget(widget: "dock/inspector/Live/Character Movement/Grounded", checked: true)"#,
        r#"AssertWidget(widget: "dock/inspector/Live/Character Movement/Speed", text: "0.0 m/s")"#,
        "KeyUp(KeyW)",
    ];
    let mut editor = editor_on(scene, &dir, &steps);
    let output = editor
        .current_dir(&dir)
        .output()
        .expect("the client starts");
    assert!(output.status.success(), "{}", stderr(&output));
}

/// Save All writes everything that is unsaved, asks for the name of a scene
/// that has none, and leaves it all open.
#[test]
fn save_all_saves_everything_and_keeps_it_open() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-save-all", &["curves/duck_hop.curve"]);
    let curve = content(&dir, "curves/duck_hop.curve");
    let steps = [
        &DUPLICATE_THE_DUCK[..],
        &OPEN_THE_CURVE,
        &[
            EDIT_THE_CURVE,
            r#"Click(widget: "dock/new tab")"#,
            r#"Click(widget: "dock/hierarchy/add")"#,
            r#"Tap(key: Enter)"#,
            r#"AssertWidget(widget: "status/unsaved", text: "3 unsaved")"#,
            r#"Click(widget: "status/unsaved")"#,
            r#"Click(widget: "status/unsaved/Save All")"#,
            r#"Tap(key: KeyA, with: [ControlLeft])"#,
            r#"Type("new")"#,
            r#"Tap(key: Enter)"#,
            r#"AssertWidget(widget: "status/unsaved", exists: false)"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:1", checked: true)"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:0")"#,
            r#"AssertWidget(widget: "dock/tabs/curve:curves|duck_hop.curve")"#,
        ],
    ]
    .concat();
    run(&dir, &steps);
    assert_eq!(ducks(&dir, "scenes/demo.scene"), 2);
    assert_ne!(content(&dir, "curves/duck_hop.curve"), curve);
}

/// While the game runs, Save All saves the documents. The scene waits, and
/// the game goes on.
#[test]
fn save_all_does_not_stop_the_game() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-save-all-play", &["curves/duck_hop.curve"]);
    let curve = content(&dir, "curves/duck_hop.curve");
    let steps = [
        &DUPLICATE_THE_DUCK[..],
        &OPEN_THE_CURVE,
        &[
            EDIT_THE_CURVE,
            r#"Tap(key: F5)"#,
            // The mouse is the game's until then.
            r#"Tap(key: F8)"#,
            r#"Click(widget: "status/unsaved")"#,
            r#"Click(widget: "status/unsaved/Save All")"#,
            r#"AssertWidget(widget: "status/state", text: "Playing \u{b7} Ejected")"#,
            r#"AssertWidget(widget: "status/unsaved", text: "Demo Scene unsaved")"#,
        ],
    ]
    .concat();
    run(&dir, &steps);
    assert_eq!(ducks(&dir, "scenes/demo.scene"), 1);
    assert_ne!(content(&dir, "curves/duck_hop.curve"), curve);
}

/// A cook runs beside the editor, and the status bar shows it.
#[test]
fn a_cook_shows_in_the_status_bar_until_it_is_done() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-cook", &[]);
    let replay = dir.join("cook.replay.ron");
    // A headless run waits for the cook in the frame after it starts.
    let steps = r#"(steps: [
        (frame: 4, do: Click(widget: "menu/Debug")),
        (frame: 9, do: Click(widget: "menu/Debug/Build Collision")),
        (frame: 12, do: AssertWidget(widget: "status/task", text: "Cooking collision 0%")),
        (frame: 14, do: AssertWidget(widget: "status/task", exists: false)),
    ])"#;
    std::fs::write(&replay, steps).expect("writable");
    let mut client = common::client();
    client.current_dir(&dir);
    client.args(["--scene", "scenes/demo.scene", "--size", "1280x720"]);
    client.args(["--frames", "16", "--replay"]);
    let output = client.arg(&replay).output().expect("the client starts");
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(is_cooked(&dir, "scenes/demo.scene"));
}

/// Save All cooks a scene that is behind another tab by the time that is done.
/// Its new collision is there when the user comes back.
#[test]
fn a_scene_behind_another_tab_gets_its_new_collision() {
    if vulkan_support().is_none() {
        return;
    }
    let scene = "scenes/locomotion_demo.scene";
    let dir = project("unsaved-parked-cook", &[scene]);
    // A scene whose world file does not load does not stream.
    let world = dir.join("content/world");
    std::fs::create_dir_all(&world).expect("writable");
    std::fs::write(world.join("locomotion_demo.world.ron"), "broken").expect("writable");
    // Only the floor and the first ramp stand still. The ramp is in fewer cells.
    let text = content(&dir, scene);
    let ramp = text.find("\"Ramp 15 Landing\"").expect("it is after them");
    let (still, rest) = text.split_at(ramp);
    let text = still.to_string() + &rest.replace("\"Static\"", "\"Kinematic\"");
    std::fs::write(dir.join("content").join(scene), text).expect("writable");
    // The grid has lines only where there is cooked collision.
    // The menu stays open after a tick, for the next one.
    let grid = [
        r#"Click(widget: "dock/viewport:0/view menu")"#,
        r#"Click(widget: "dock/viewport:0/view menu/Collision parts")"#,
        r#"Tap(key: Escape)"#,
        r#"MoveTo(At(640, 300))"#,
    ];
    let steps = [
        &grid[..],
        &[r#"Capture("before")"#],
        &grid,
        &[r#"Capture("bare")"#],
        &[
            r#"Click(widget: "dock/hierarchy/entities/Floor")"#,
            r#"Tap(key: Delete)"#,
            r#"Click(widget: "dock/new tab")"#,
            r#"Click(widget: "dock/hierarchy/add")"#,
            r#"Tap(key: Enter)"#,
            r#"Click(widget: "status/unsaved")"#,
            r#"Click(widget: "status/unsaved/Save All")"#,
            r#"Tap(key: KeyA, with: [ControlLeft])"#,
            r#"Type("new")"#,
            r#"Tap(key: Enter)"#,
            r#"AssertWidget(widget: "status/unsaved", exists: false)"#,
            r#"Click(widget: "dock/tabs/viewport:0")"#,
            r#"MoveTo(At(640, 300))"#,
        ],
        &grid,
        &[r#"Capture("grid")"#],
        &grid,
        &[r#"Capture("off")"#],
        &grid,
        &[r#"Capture("again")"#],
    ]
    .concat();
    let shots = dir.join("shots");
    let mut editor = editor_on(scene, &dir, &steps);
    let output = editor
        .current_dir(&dir)
        .arg("--capture")
        .arg(&shots)
        .output();
    let output = output.expect("the client starts");
    assert!(output.status.success(), "{}", stderr(&output));
    let differing = |a: &str, b: &str| {
        let [a, b] = [a, b].map(|name| {
            let files = std::fs::read_dir(&shots).expect("captured").flatten();
            let mut files = files.map(|file| file.path());
            let end = format!("_{name}.png");
            let file = files.find(|path| path.to_string_lossy().ends_with(&end));
            read_png(&file.expect(name)).expect("a picture")
        });
        compare(&a, &b, Tolerance::default())
            .expect("the same size")
            .differing
    };
    // The character moves too.
    let moves = differing("grid", "again");
    let (before, after) = (differing("before", "bare"), differing("grid", "off"));
    assert!(before > 2 * moves, "{before} pixels, and {moves} without");
    assert!(after > 2 * moves, "{after} pixels, and {moves} without");
    assert!(
        after + 2 * moves < before,
        "{after} pixels, {before} before"
    );
}

/// The scene that Save All stops at comes to the front.
#[test]
fn a_scene_that_cannot_be_saved_comes_to_the_front() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-stuck-scene", &[]);
    let steps = [
        &DUPLICATE_THE_DUCK[..],
        &[
            r#"Click(widget: "dock/new tab")"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:1", checked: true)"#,
            r#"Click(widget: "dock/hierarchy/search")"#,
            r#"Click(widget: "status/unsaved")"#,
            r#"Click(widget: "status/unsaved/Save All")"#,
            r#"Click(widget: "Could Not Save/OK")"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:0", checked: true)"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Duck")"#,
        ],
    ]
    .concat();
    let child = editor(&dir, &steps).spawn().expect("the client starts");
    // A folder where the save puts its temporary file.
    let in_the_way = format!("content/scenes/demo.scene.{}.tmp", child.id());
    std::fs::create_dir(dir.join(in_the_way)).expect("writable");
    let output = child.wait_with_output().expect("the client ends");
    assert!(output.status.success(), "{}", stderr(&output));
}

/// Save in the settings window gives the new values to the open scenes, as
/// Ctrl+S does.
#[test]
fn the_settings_window_saves_values_that_the_game_uses() {
    if vulkan_support().is_none() {
        return;
    }
    let scene = "scenes/locomotion_demo.scene";
    let dir = project("unsaved-gravity", &[scene]);
    let steps = [
        r#"Click(widget: "menu/File")"#,
        r#"Click(widget: "menu/File/Project Settings…")"#,
        r#"Click(widget: "Project Settings/categories/World")"#,
        r#"DoubleClick(widget: "Project Settings/Gravity")"#,
        r#"Tap(key: KeyA, with: [ControlLeft])"#,
        r#"Type("40")"#,
        r#"Tap(key: Enter)"#,
        r#"Click(widget: "Project Settings/Save")"#,
        r#"Tap(key: Escape)"#,
        r#"Click(widget: "dock/hierarchy/search")"#,
        r#"Type("Player")"#,
        r#"Click(widget: "dock/hierarchy/entities/Player")"#,
        r#"Tap(key: F5)"#,
        r#"MoveTo(At(640, 300))"#,
        // It falls upwards.
        r#"AssertWidget(widget: "dock/inspector/Live/Character Movement/Grounded", checked: false)"#,
        r#"AssertWidget(widget: "dock/inspector/Live/Character Movement/Speed", text: "0.0 m/s")"#,
    ];
    let mut editor = editor_on(scene, &dir, &steps);
    let output = editor
        .current_dir(&dir)
        .output()
        .expect("the client starts");
    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn putting_a_project_checkbox_back_by_hand_clears_the_unsaved_marks() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-put-back", &[]);
    let toggle = r#"Click(widget: "Project Settings/Connect at the start")"#;
    run(
        &dir,
        &[
            r#"Click(widget: "menu/File")"#,
            r#"Click(widget: "menu/File/Project Settings…")"#,
            r#"Click(widget: "Project Settings/categories/Networking")"#,
            toggle,
            r#"AssertWidget(widget: "Project Settings/Connect at the start/reset")"#,
            r#"AssertWidget(widget: "Project Settings/Save", enabled: true)"#,
            r#"AssertWidget(widget: "status/unsaved", text: "Project Settings unsaved")"#,
            toggle,
            r#"AssertWidget(widget: "Project Settings/Connect at the start/reset", exists: false)"#,
            r#"AssertWidget(widget: "Project Settings/Save", enabled: false)"#,
            r#"AssertWidget(widget: "status/unsaved", exists: false)"#,
        ],
    );
}

#[test]
fn exit_saves_only_the_checked_files() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("unsaved-select", &[]);
    let edits = [
        r#"Click(widget: "menu/File")"#,
        r#"Click(widget: "menu/File/Project Settings…")"#,
        r#"Click(widget: "Project Settings/categories/Networking")"#,
        r#"Click(widget: "Project Settings/Connect at the start")"#,
        r#"Tap(key: Escape)"#,
    ];
    let choose = [
        r#"AssertWidget(widget: "Save Changes?/Save", text: "Save 2 of 2")"#,
        r#"Click(widget: "Save Changes?/file 1")"#,
        r#"AssertWidget(widget: "Save Changes?/Save", text: "Save 1 of 2")"#,
        r#"Click(widget: "Save Changes?/Save")"#,
    ];
    let steps = [&DUPLICATE_THE_DUCK[..], &edits, &EXIT, &choose].concat();
    assert!(exited(&run(&dir, &steps)));
    assert_eq!(ducks(&dir, "scenes/demo.scene"), 1);
    assert!(dir.join("project.ron").exists());
}

/// Only Save reaches the scenes. Both open tabs retain independent undo histories.
#[test]
fn save_renames_inputs() {
    if vulkan_support().is_none() {
        return;
    }
    let scene = "scenes/locomotion_demo.scene";
    let dir = project("unsaved-rename-open", &[scene]);
    let original = content(&dir, scene);
    for copy in ["demo", "closed"] {
        std::fs::write(dir.join(format!("content/scenes/{copy}.scene")), &original).unwrap();
    }
    let undo = r#"Tap(key: KeyZ, with: [ControlLeft])"#;
    let redo = r#"Tap(key: KeyZ, with: [ControlLeft, ShiftLeft])"#;
    let two = r#"AssertWidget(widget: "status/unsaved", text: "2 unsaved")"#;
    let one = r#"AssertWidget(widget: "status/unsaved", text: "Locomotion Demo unsaved")"#;
    let settings = r#"AssertWidget(widget: "status/unsaved", text: "Project Settings unsaved")"#;
    let clean = r#"AssertWidget(widget: "status/unsaved", exists: false)"#;
    let rename = [
        r#"Click(widget: "dock/assets/search")"#,
        r#"Type("locomotion_demo")"#,
        r#"DoubleClick(widget: "dock/assets/items/scenes|locomotion_demo.scene")"#,
        r#"AssertWidget(widget: "dock/tabs/viewport:1", checked: true)"#,
        OPEN_THE_PALETTE,
        r#"Type("Input Settings")"#,
        r#"Tap(key: Enter)"#,
        r#"Click(widget: "Project Settings/categories/Input")"#,
        r#"Click(widget: "Project Settings/actions/jump")"#,
        r#"Tap(key: F2)"#,
        r#"AssertWidget(widget: "Project Settings/action/Rename there too", checked: true)"#,
        r#"Tap(key: KeyA, with: [ControlLeft])"#,
        r#"Type("spring")"#,
        r#"Tap(key: Enter)"#,
        settings,
    ];
    let close = r#"Click(widget: "Project Settings/close")"#;
    let discard = [
        close,
        settings,
        EXIT[0],
        EXIT[1],
        r#"Click(widget: "Save Changes?/Discard")"#,
    ];
    let input = content(&dir, INPUT_FILE);
    assert!(exited(&run(&dir, &[&rename[..], &discard].concat())));
    for path in [scene, "scenes/demo.scene", "scenes/closed.scene"] {
        assert_eq!(content(&dir, path), original);
    }
    assert_eq!(content(&dir, INPUT_FILE), input);

    let save = [
        r#"Click(widget: "Project Settings/Undo")"#,
        clean,
        r#"Click(widget: "Project Settings/Redo")"#,
        settings,
        r#"Click(widget: "Project Settings/Revert")"#,
        clean,
        r#"Click(widget: "Project Settings/Undo")"#,
        settings,
        r#"Click(widget: "Project Settings/Save")"#,
        close,
        two,
        undo,
        one,
        redo,
        two,
        r#"Click(widget: "dock/tabs/viewport:0")"#,
        undo,
        one,
        redo,
        two,
        r#"Click(widget: "status/unsaved")"#,
        r#"Click(widget: "status/unsaved/Save All")"#,
        clean,
    ];
    run(&dir, &[&rename[..], &save].concat());
    for path in [scene, "scenes/demo.scene", "scenes/closed.scene"] {
        assert!(
            content(&dir, path).contains("jump_action: \"spring\""),
            "{path}"
        );
    }
}

const RENAME_JUMP: [&str; 10] = [
    OPEN_THE_PALETTE,
    r#"Type("Input Settings")"#,
    r#"Tap(key: Enter)"#,
    r#"Click(widget: "Project Settings/categories/Input")"#,
    r#"Click(widget: "Project Settings/actions/jump")"#,
    r#"Tap(key: F2)"#,
    r#"Tap(key: KeyA, with: [ControlLeft])"#,
    r#"Type("hop")"#,
    r#"Tap(key: Enter)"#,
    r#"Click(widget: "Project Settings/close")"#,
];

/// The demo scene with a player in it, and a copy of it that is not open.
fn project_with_players(name: &str) -> PathBuf {
    let scene = "scenes/locomotion_demo.scene";
    let dir = project(name, &[scene]);
    let player = content(&dir, scene);
    for copy in ["demo", "closed"] {
        std::fs::write(dir.join(format!("content/scenes/{copy}.scene")), &player).unwrap();
    }
    dir
}

#[test]
fn exit_in_play_mode_saves_a_renamed_input() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project_with_players("unsaved-rename-play");
    let save = [
        "Tap(key: F5)",
        "Tap(key: F8)",
        EXIT[0],
        EXIT[1],
        r#"Click(widget: "Save Changes?/Save")"#,
    ];
    assert!(exited(&run(&dir, &[&RENAME_JUMP[..], &save].concat())));
    for path in ["scenes/demo.scene", "scenes/closed.scene"] {
        let text = content(&dir, path);
        assert!(text.contains(r#"jump_action: "hop""#), "{path}");
    }
}

/// The scene is left out of the exit list, so its file has the old name. The next start
/// offers to bring it up to date.
#[test]
fn a_scene_that_exit_leaves_out_is_offered_the_new_name_later() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project_with_players("unsaved-rename-left");
    let leave = [
        r#"Click(widget: "dock/hierarchy/search")"#,
        r#"Type("Sun")"#,
        r#"Click(widget: "dock/hierarchy/entities/Sun")"#,
        r#"Tap(key: KeyD, with: [ControlLeft])"#,
        EXIT[0],
        EXIT[1],
        r#"AssertWidget(widget: "Save Changes?/Save", text: "Save 2 of 2")"#,
        r#"Click(widget: "Save Changes?/file 1")"#,
        r#"Click(widget: "Save Changes?/Save")"#,
    ];
    assert!(exited(&run(&dir, &[&RENAME_JUMP[..], &leave].concat())));
    let demo = "scenes/demo.scene";
    assert!(!content(&dir, demo).contains("hop"));
    assert!(content(&dir, "scenes/closed.scene").contains("hop"));

    let update = [
        &RENAME_JUMP[..4],
        &[
            r#"Click(widget: "Project Settings/actions/hop")"#,
            r#"Click(widget: "Project Settings/action/Update in Demo")"#,
            r#"Tap(key: KeyS, with: [ControlLeft])"#,
        ],
    ];
    run(&dir, &update.concat());
    assert!(content(&dir, demo).contains(r#"jump_action: "hop""#));
}

/// Somebody moves a body that falls: the way back, Stop and Keep are the same as for a light.
#[test]
fn a_body_that_falls_can_be_moved_and_kept() {
    if vulkan_support().is_none() {
        return;
    }
    const SCENE: &str = "scenes/demo.scene";
    let dir = project("move-a-body", &[]);
    let scene = content(&dir, SCENE);
    let ball = r#"(
            name: "Ball",
            guid: Some("00000000-0000-0000-0000-0000000000ba"),
            components: [
                (type: "Transform", position: (1.0, 2.0, 500.0)),
                (type: "RigidBody", body_type: "Dynamic"),
                (type: "Collider"),
            ],
        ),"#;
    let at = scene.find("entities: [").expect("the objects") + "entities: [".len();
    let scene = format!("{}\n        {ball}{}", &scene[..at], &scene[at..]);
    std::fs::write(dir.join("content").join(SCENE), scene).expect("writable");

    let x = "dock/inspector/Transform/Position/x";
    let is = |value: &str| format!(r#"AssertWidget(widget: "{x}", value: "{value}")"#);
    let steps: [String; 19] = [
        r#"Click(widget: "dock/hierarchy/entities/Ball")"#.into(),
        is("1.0"),
        "Tap(key: F5)".into(),
        "Tap(key: F8)".into(),
        format!(r#"DoubleClick(widget: "{x}")"#),
        "Tap(key: KeyA, with: [ControlLeft])".into(),
        r#"Type("9")"#.into(),
        "Tap(key: Enter)".into(),
        is("9.0"),
        "Tap(key: KeyZ, with: [ControlLeft])".into(),
        is("1.0"),
        "Tap(key: KeyY, with: [ControlLeft])".into(),
        is("9.0"),
        "Tap(key: F5)".into(),
        is("1.0"),
        r#"Click(widget: "dock/viewport:0/Keep")"#.into(),
        is("9.0"),
        r#"AssertWidget(widget: "dock/inspector/Transform/Position/z", value: "500.0")"#.into(),
        "Tap(key: KeyS, with: [ControlLeft])".into(),
    ];
    run(&dir, &steps.each_ref().map(String::as_str));
    assert!(content(&dir, SCENE).contains("position: (9.0, 2.0, 500.0)"));
}
