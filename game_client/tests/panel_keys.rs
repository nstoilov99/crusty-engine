//! Keys go to the panel that was clicked last, and to no other. Each of
//! these used to act on the asset browser and the scene together.
//!
//! Needs a Vulkan device, like `headless.rs`.
#![cfg(feature = "editor")]

mod common;

use common::project::{content, editor_on, project, run};
use common::{scratch, stderr, vulkan_support};

/// The asset is in it, and the browser shows one folder at a time.
const OPEN_THE_FOLDER: &str = r#"Click(widget: "dock/assets/folders/models")"#;
/// Without the tree, where the panel is narrow, the folders are among the files.
const OPEN_THE_FOLDER_NARROW: &str = r#"Click(widget: "dock/assets/items/models")"#;
const CLICK_THE_ASSET: &str = r#"Click(widget: "dock/assets/items/models|Duck.glb")"#;
const CLICK_THE_DUCK: &str = r#"Click(widget: "dock/hierarchy/entities/Duck")"#;

#[test]
fn delete_and_duplicate_act_on_the_panel_clicked_last() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-delete", &[]);
    run(
        &dir,
        &[
            OPEN_THE_FOLDER,
            CLICK_THE_ASSET,
            CLICK_THE_DUCK,
            r#"Tap(key: KeyD, with: [ControlLeft])"#,
            // The copy is selected, so Delete takes that one.
            r#"AssertWidget(widget: "dock/hierarchy/entities/Duck#2", checked: true)"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Duck#3", exists: false)"#,
            "AssertNamed",
            r#"Tap(key: Delete)"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Duck#2", exists: false)"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Duck", checked: false)"#,
            r#"AssertWidget(widget: "dock/assets/Delete Asset/Cancel", exists: false)"#,
            r#"Click(widget: "dock/hierarchy/entities/Sun")"#,
            CLICK_THE_ASSET,
            r#"Tap(key: Delete)"#,
            r#"AssertWidget(widget: "dock/assets/Delete Asset/Cancel")"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Sun")"#,
        ],
    );
}

/// What Tab rings in the list is what the keys act on, and not its folder. A menu over the list
/// has the arrows for itself.
#[test]
fn the_keys_of_the_assets_act_on_what_is_marked() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-assets", &[]);
    run(
        &dir,
        &[
            OPEN_THE_FOLDER,
            CLICK_THE_ASSET,
            r#"RightClick(widget: "dock/assets/items/models|Duck.glb")"#,
            r#"Tap(key: ArrowDown)"#,
            r#"Tap(key: Escape)"#,
            r#"AssertWidget(widget: "dock/assets/items/models|Duck.glb", checked: true)"#,
        ],
    );
    // From the search through the buttons beside it, to the files.
    let mut steps = vec![OPEN_THE_FOLDER, r#"Click(widget: "dock/assets/search")"#];
    steps.extend([r#"Tap(key: Tab)"#; 4]);
    steps.extend([
        r#"AssertWidget(widget: "dock/assets/items/models|Duck.glb", checked: true)"#,
        r#"Tap(key: Delete)"#,
        r#"AssertWidget(widget: "dock/assets/Delete Asset/Cancel")"#,
    ]);
    run(&dir, &steps);
}

/// The scene has its shortcuts from the key map, with both Ctrl keys, and its
/// history outlives Play. No key reaches it from the tab of a curve.
#[test]
fn the_scene_undoes_and_redoes_what_the_hierarchy_did() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-history", &["curves/duck_hop.curve"]);
    let rename = [
        CLICK_THE_DUCK,
        r#"Tap(key: F2)"#,
        r#"Tap(key: KeyA, with: [ControlLeft])"#,
        r#"Type("Goose")"#,
        r#"Tap(key: Enter)"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Goose", checked: true)"#,
    ];
    let undo = r#"Tap(key: KeyZ, with: [ControlRight])"#;
    let is_duck = r#"AssertWidget(widget: "dock/hierarchy/entities/Duck", checked: true)"#;
    let steps = [
        undo,
        is_duck,
        r#"Tap(key: KeyZ, with: [ControlLeft, ShiftLeft])"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Goose", checked: true)"#,
        undo,
        r#"Tap(key: Delete)"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Duck", exists: false)"#,
        r#"Tap(key: F5)"#,
        r#"Tap(key: F5)"#,
        undo,
        is_duck,
        r#"Tap(key: KeyC, with: [ControlLeft])"#,
        r#"Tap(key: Delete)"#,
        r#"Click(widget: "dock/assets/search")"#,
        r#"Type("duck_hop")"#,
        r#"DoubleClick(widget: "dock/assets/items/curves|duck_hop.curve")"#,
        undo,
        r#"Tap(key: KeyV, with: [ControlLeft])"#,
        r#"Click(widget: "dock/tabs/viewport:0")"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Sun")"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Duck", exists: false)"#,
        undo,
        is_duck,
    ];
    run(&dir, &[&rename[..], &steps].concat());
}

/// The game must not run on with a name that Stop takes back.
#[test]
fn a_rename_ends_when_the_game_starts() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-rename-play", &[]);
    run(
        &dir,
        &[
            CLICK_THE_DUCK,
            r#"Tap(key: F2)"#,
            r#"Tap(key: F5)"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Duck")"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/rename", exists: false)"#,
            r#"Type("Goose")"#,
            r#"Tap(key: Enter)"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Duck")"#,
        ],
    );
}

/// The key saves the document it is pressed in, and not the scene behind it.
#[test]
fn save_in_a_document_leaves_the_scene_alone() {
    if vulkan_support().is_none() {
        return;
    }
    let settings = "Defeated.fbx.import";
    let dir = project("keys-save", &["Defeated.fbx", settings]);
    let before = content(&dir, "scenes/demo.scene");
    // What a save would not write shows that there was none: it has no edits.
    let by_hand = format!("// By hand.\n{}", content(&dir, settings));
    std::fs::write(dir.join("content").join(settings), &by_hand).expect("writable");
    run(
        &dir,
        &[
            CLICK_THE_DUCK,
            r#"Tap(key: Delete)"#,
            r#"DoubleClick(widget: "dock/assets/items/Defeated.fbx")"#,
            r#"AssertWidget(widget: "dock/tabs/mesh:Defeated.fbx", checked: true)"#,
            r#"Tap(key: KeyS, with: [ControlLeft])"#,
            // The scene is not in front, and so it is told by its name.
            r#"AssertWidget(widget: "status/unsaved", text: "Demo Scene unsaved")"#,
        ],
    );
    assert_eq!(content(&dir, "scenes/demo.scene"), before);
    assert_eq!(content(&dir, settings), by_hand);
}

/// Of a curve 3 is a shape of a key, and here it is the key of the user for Save: it saves
/// what there is, and changes nothing first. While a name is typed it is a 3.
#[test]
fn a_key_of_the_user_goes_before_that_of_the_panel() {
    if vulkan_support().is_none() {
        return;
    }
    let file = "curves/duck_hop.curve";
    let dir = project("keys-user", &[file]);
    let steps = |last: &'static str| {
        let tab = |step: &str| step.replace("TAB", "dock/curve:curves|duck_hop.curve");
        [
            r#"Click(widget: "menu/Edit")"#.to_string(),
            r#"Click(widget: "menu/Edit/Keyboard Shortcuts…")"#.into(),
            r#"Click(widget: "Editor Preferences/search")"#.into(),
            r#"Type("Save")"#.into(),
            r#"Click(widget: "Editor Preferences/file.save")"#.into(),
            r#"Tap(key: Digit3)"#.into(),
            r#"Tap(key: Escape)"#.into(),
            r#"Click(widget: "dock/assets/search")"#.into(),
            r#"Type("duck_hop")"#.into(),
            r#"DoubleClick(widget: "dock/assets/items/curves|duck_hop.curve")"#.into(),
            tab(r#"Click(widget: "TAB/Tracks/tracks/lean")"#),
            tab(r#"Click(widget: "TAB/keys/2")"#),
            tab(r#"AssertWidget(widget: "TAB/keys/2", checked: true)"#),
            // Step, which is still a key of the panel.
            r#"Tap(key: Digit1)"#.into(),
            tab(last),
            r#"Tap(key: Digit3)"#.into(),
            r#"Tap(key: Escape)"#.into(),
        ]
    };
    let drive = |last| {
        let steps = steps(last);
        run(&dir, &steps.each_ref().map(|step| step.as_str()));
        content(&dir, file)
    };
    let before = content(&dir, file);
    let in_name = drive(r#"DoubleClick(widget: "TAB/Tracks/tracks/lean")"#);
    assert_eq!(in_name, before);
    let after = drive("AssertNamed");
    let count = |text: &str, interp: &str| text.matches(interp).count();
    assert_eq!(count(&after, "Linear"), count(&before, "Linear") - 1);
    assert_eq!(count(&after, "Constant"), 1);
    assert_eq!(count(&after, "Cubic"), count(&before, "Cubic"));
}

/// Ctrl may be up again before the frame that reads the S.
#[test]
fn a_quick_ctrl_s_in_a_field_saves() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-quick", &[]);
    run(
        &dir,
        &[
            CLICK_THE_DUCK,
            r#"Tap(key: Delete)"#,
            r#"Click(widget: "dock/hierarchy/search")"#,
            r#"AssertWidget(widget: "status/unsaved", text: "Demo Scene unsaved")"#,
            "KeyDown(ControlLeft)",
            "KeyDown(KeyS)\nKeyUp(ControlLeft)",
            "KeyUp(KeyS)",
            r#"AssertWidget(widget: "status/unsaved", exists: false)"#,
        ],
    );
}

/// A file that cannot be read has no document: Ctrl+S would replace what the
/// user can still repair by hand.
#[test]
fn save_does_not_replace_a_file_that_cannot_be_read() {
    if vulkan_support().is_none() {
        return;
    }
    let files = ["input/default.input", "Defeated.fbx.import"];
    let dir = project("keys-unread", &["Defeated.fbx"]);
    let broken = "(name: \"mine\", oops";
    for file in files {
        std::fs::write(dir.join("content").join(file), broken).expect("writable");
    }
    run(
        &dir,
        &[
            r#"DoubleClick(widget: "dock/assets/items/Defeated.fbx")"#,
            r#"Tap(key: KeyS, with: [ControlLeft])"#,
            r#"AssertWidget(widget: "dock/tabs/mesh:Defeated.fbx", exists: false)"#,
            // The page has nothing to edit.
            r#"Click(widget: "dock/assets/search")"#,
            r#"Type("default")"#,
            r#"DoubleClick(widget: "dock/assets/items/input|default.input")"#,
            r#"AssertWidget(widget: "Project Settings/categories/Input", checked: true)"#,
            r#"AssertWidget(widget: "Project Settings/New action", exists: false)"#,
            r#"Tap(key: KeyS, with: [ControlLeft])"#,
        ],
    );
    for file in files {
        assert_eq!(content(&dir, file), broken, "{file}");
    }
}

/// The key that ends an edit takes the keyboard from the field at once. One
/// pressed before it in the same frame was still the field's.
#[test]
fn a_key_pressed_with_the_enter_of_a_rename_is_the_fields() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-one-frame", &[]);
    run(
        &dir,
        &[
            CLICK_THE_DUCK,
            r#"Tap(key: F2)"#,
            "KeyDown(Delete)\nKeyDown(Enter)",
            "KeyUp(Delete)\nKeyUp(Enter)",
            r#"AssertWidget(widget: "status/unsaved", exists: false)"#,
            r#"Tap(key: Delete)"#,
            r#"AssertWidget(widget: "status/unsaved", text: "Demo Scene unsaved")"#,
        ],
    );
}

/// Half a drag is no state of the scene: undoing or deleting there would put
/// "saved" on something else than the file has.
#[test]
fn no_shortcut_changes_the_scene_during_a_drag() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = scratch("keys-drag");
    let undo = r#"Tap(key: KeyZ, with: [ControlLeft])"#;
    let y = |value: &str| {
        format!(r#"AssertWidget(widget: "dock/inspector/Transform/Position/y", value: "{value}")"#)
    };
    // With nothing unsaved the status bar does not say so.
    let none = r#"AssertWidget(widget: "status/unsaved", exists: false)"#;
    let one = r#"AssertWidget(widget: "status/unsaved", text: "Locomotion Demo unsaved")"#;
    let (at_0, at_1) = (y("0.0"), y("1.016"));
    let steps = [
        r#"Click(widget: "dock/hierarchy/entities/Stair 8")"#,
        r#"Tap(key: F2)"#,
        r#"Tap(key: KeyA, with: [ControlLeft])"#,
        r#"Type("Step")"#,
        r#"Tap(key: Enter)"#,
        // On the green arrow of the gizmo.
        r#"MoveTo(At(620, 174))"#,
        r#"Tap(key: KeyW)"#,
        r#"MouseDown(Left)"#,
        r#"MoveTo(At(635, 174))"#,
        r#"MoveTo(At(652, 174))"#,
        &at_1,
        undo,
        r#"Tap(key: Delete)"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Step", checked: true)"#,
        r#"MouseUp(Left)"#,
        &at_1,
        undo,
        &at_0,
        one,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Step", checked: true)"#,
        undo,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Stair 8", checked: true)"#,
        none,
        // Play ends the drag, and what it did can be undone after Stop.
        r#"MoveTo(At(620, 174))"#,
        r#"MouseDown(Left)"#,
        r#"MoveTo(At(635, 174))"#,
        r#"MoveTo(At(652, 174))"#,
        r#"Tap(key: F5)"#,
        r#"MouseUp(Left)"#,
        r#"Tap(key: F5)"#,
        &at_1,
        one,
        undo,
        &at_0,
        none,
        // Nor has an edit from the palette the rest of it: what is new stays
        // where it was made, with the button still down.
        r#"Tap(key: KeyC, with: [ControlLeft])"#,
        r#"MoveTo(At(620, 174))"#,
        r#"MouseDown(Left)"#,
        r#"MoveTo(At(635, 174))"#,
        r#"MoveTo(At(652, 174))"#,
        r#"Tap(key: KeyP, with: [ControlLeft, ShiftLeft])"#,
        r#"Type("paste")"#,
        r#"Tap(key: Enter)"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Stair 8#2", checked: true)"#,
        r#"MoveTo(At(670, 174))"#,
        r#"MoveTo(At(690, 174))"#,
        &at_0,
        r#"MouseUp(Left)"#,
        &at_0,
        undo,
        undo,
        none,
        // The list went down to the copy, and its last line takes the room of a row.
        r#"MoveTo(Widget("dock/hierarchy/entities/Sky"))"#,
        "Scroll(100)",
        r#"Click(widget: "dock/hierarchy/entities/Stair 8")"#,
        // Neither a tool's key nor Escape loses it, and no other object gets it.
        r#"MoveTo(At(620, 174))"#,
        r#"MouseDown(Left)"#,
        r#"MoveTo(At(635, 174))"#,
        r#"MoveTo(At(652, 174))"#,
        r#"Tap(key: KeyQ)"#,
        r#"Tap(key: Escape)"#,
        r#"MouseUp(Left)"#,
        r#"Click(widget: "dock/hierarchy/entities/Stair 7")"#,
        &at_0,
        one,
        undo,
        none,
        r#"Click(widget: "dock/hierarchy/entities/Stair 8")"#,
        &at_0,
    ];
    let scene = "scenes/locomotion_demo.scene";
    let output = editor_on(scene, &dir, &steps).output().expect("it starts");
    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn escape_and_f2_act_on_the_panel_clicked_last() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-escape", &[]);
    run(
        &dir,
        &[
            r#"Click(widget: "dock/assets/search")"#,
            r#"Type("duck")"#,
            CLICK_THE_ASSET,
            CLICK_THE_DUCK,
            r#"Tap(key: F2)"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Duck/rename")"#,
            r#"AssertWidget(widget: "dock/assets/items/models|Duck.glb/rename", exists: false)"#,
            r#"Tap(key: Escape)"#,
            r#"Tap(key: Escape)"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Duck", checked: false)"#,
            r#"AssertWidget(widget: "dock/assets/search", value: "duck")"#,
            r#"AssertWidget(widget: "dock/assets/items/models|Duck.glb", checked: true)"#,
        ],
    );
}

/// Add is for a scene: over a curve's tab there is none. Its entity
/// goes into the scene, which has the keys then: Ctrl+Z takes the entity back.
#[test]
fn add_is_over_a_scene_and_gives_it_the_keys() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-add", &["curves/duck_hop.curve"]);
    run(
        &dir,
        &[
            r#"Click(widget: "dock/assets/search")"#,
            r#"Type("duck_hop")"#,
            r#"DoubleClick(widget: "dock/assets/items/curves|duck_hop.curve")"#,
            r#"AssertWidget(widget: "dock/tabs/curve:curves|duck_hop.curve", checked: true)"#,
            r#"AssertWidget(widget: "dock/hierarchy/add", exists: false)"#,
            r#"Click(widget: "dock/tabs/viewport:0")"#,
            r#"Click(widget: "dock/hierarchy/add")"#,
            r#"Click(widget: "dock/hierarchy/add/Point Light")"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Point Light", checked: true)"#,
            r#"Tap(key: KeyZ, with: [ControlLeft])"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Point Light", exists: false)"#,
        ],
    );
}

/// A toolbar button does not keep the keys after a click on it.
#[test]
fn ctrl_z_still_undoes_after_a_click_on_save() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-toolbar", &[]);
    run(
        &dir,
        &[
            r#"Click(widget: "dock/hierarchy/add")"#,
            r#"Click(widget: "dock/hierarchy/add/Cube")"#,
            r#"Click(widget: "status/save")"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Cube")"#,
            r#"Tap(key: KeyZ, with: [ControlLeft])"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Cube", exists: false)"#,
        ],
    );
}

/// The layout menu and its dialog do not keep the keys either.
#[test]
fn ctrl_z_still_undoes_after_a_choice_of_layout() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-layout", &[]);
    let add = [
        r#"Click(widget: "dock/hierarchy/add")"#,
        r#"Click(widget: "dock/hierarchy/add/Cube")"#,
        r#"Click(widget: "menu/layout")"#,
    ];
    let undo = [
        r#"AssertWidget(widget: "dock/hierarchy/entities/Cube")"#,
        r#"Tap(key: KeyZ, with: [ControlLeft])"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Cube", exists: false)"#,
    ];
    let choose = [r#"Click(widget: "menu/layout/Debug")"#];
    let save = [
        r#"Click(widget: "menu/layout/Save Layout As…")"#,
        r#"Type("Mine")"#,
        r#"Tap(key: Enter)"#,
        r#"AssertWidget(widget: "menu/layout", text: "Layout: Mine")"#,
    ];
    // Escape, also when the name does not have the focus.
    let cancel = [
        r#"Click(widget: "menu/layout/Save Layout As…")"#,
        r#"AssertWidget(widget: "Save Layout As/name")"#,
        r#"Tap(key: Tab)"#,
        r#"Tap(key: Escape)"#,
        r#"AssertWidget(widget: "Save Layout As/name", exists: false)"#,
    ];
    for steps in [&choose[..], &save, &cancel] {
        run(&dir, &[&add[..], steps, &undo].concat());
    }
}

/// Delete in the name of a layout takes a letter, not the node that is selected
/// in the graph behind the dialog.
#[test]
fn the_name_of_a_layout_does_not_edit_the_graph_behind_the_dialog() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-layout-graph", &["graphs/demo.graph"]);
    let open = [
        r#"Click(widget: "dock/assets/search")"#,
        r#"Type("demo")"#,
        r#"DoubleClick(widget: "dock/assets/items/graphs|demo.graph")"#,
        r#"Click(widget: "dock/graph:graphs|demo.graph/nodes/calc")"#,
    ];
    let delete = r#"Tap(key: Delete)"#;
    let quit = [
        r#"Tap(key: KeyP, with: [ControlLeft, ShiftLeft])"#,
        r#"Type("quit")"#,
        r#"Tap(key: Enter)"#,
    ];
    let named = [
        r#"Click(widget: "menu/layout")"#,
        r#"Click(widget: "menu/layout/Save Layout As…")"#,
        delete,
        r#"Tap(key: Escape)"#,
    ];
    let asks = r#"AssertWidget(widget: "Save Changes?/Save")"#;
    // Without the dialog it does, and the editor asks before it quits.
    run(&dir, &[&open[..], &[delete], &quit, &[asks]].concat());
    let asked_not = r#"AssertWidget(widget: "Save Changes?/Save", exists: false)"#;
    run(&dir, &[&open[..], &named, &quit, &[asked_not]].concat());
}

/// The tools of the viewport have letters, which are text while a field has the
/// keyboard, also when the mouse is over the viewport.
#[test]
fn letters_typed_in_a_field_do_not_choose_a_tool() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-tools", &[]);
    let over = r#"MoveTo(At(640, 300))"#;
    let scale = r#"AssertWidget(widget: "dock/viewport:0/scale", checked: true)"#;
    let translate = r#"AssertWidget(widget: "dock/viewport:0/translate", checked: true)"#;
    run(
        &dir,
        &[
            over,
            r#"Type("r")"#,
            scale,
            r#"Type("w")"#,
            translate,
            r#"Click(widget: "menu/File")"#,
            r#"Click(widget: "menu/File/Open Scene…")"#,
            over,
            r#"Type("greybox")"#,
            translate,
            r#"Tap(key: Escape)"#,
            r#"Click(widget: "dock/hierarchy/search")"#,
            over,
            r#"Type("r")"#,
            translate,
        ],
    );
}

/// A project with more prefabs than fit in the Add list: the last one is
/// reached by scrolling.
#[test]
fn a_long_prefab_list_scrolls() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("add-many-prefabs", &["prefabs/graph_cube.prefab"]);
    let prefabs = dir.join("content/prefabs");
    for n in 10..50 {
        let copy = prefabs.join(format!("crate_{n}.prefab"));
        std::fs::copy(prefabs.join("graph_cube.prefab"), copy).expect("writable");
    }
    run(
        &dir,
        &[
            r#"Click(widget: "dock/hierarchy/add")"#,
            r#"MoveTo(Widget("dock/hierarchy/add/Cube"))"#,
            "Scroll(-120)",
            r#"Click(widget: "dock/hierarchy/add/prefabs|graph_cube.prefab")"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/GraphCube", checked: true)"#,
        ],
    );
}

const HIDE_THE_PANEL: &str = r#"Tap(key: Space, with: [ControlLeft])"#;

/// Docked somewhere else, and with the Console moved to the Inspector's tabs,
/// it is still one panel, with one of each tab.
#[test]
fn the_bottom_panel_is_found_where_it_was_moved() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-moved-panel", &[]);
    run(
        &dir,
        &[
            r#"Drag(from: Widget("dock/tabs/console"), to: Widget("dock/tabs/inspector"))"#,
            r#"Drag(from: Widget("dock/tabs/profiler"), to: Widget("dock/tabs/hierarchy"))"#,
            r#"Drag(from: Widget("dock/tabs/assets"), to: Widget("dock/tabs/profiler"))"#,
            OPEN_THE_FOLDER_NARROW,
            CLICK_THE_ASSET,
            r#"AssertWidget(widget: "dock/tabs/assets", checked: true)"#,
            HIDE_THE_PANEL,
            r#"AssertWidget(widget: "dock/tabs/assets", exists: false)"#,
            r#"AssertWidget(widget: "dock/tabs/console")"#,
            "AssertNamed",
            HIDE_THE_PANEL,
            r#"AssertWidget(widget: "dock/tabs/assets", checked: true)"#,
            "AssertNamed",
            // The tabs that do not fit beside the Hierarchy do not lie over
            // the scene's tools.
            r#"Click(widget: "dock/viewport:0/translate")"#,
            r#"AssertWidget(widget: "dock/viewport:0/translate", checked: true)"#,
        ],
    );
}

/// The row over the window holds documents only: a side panel can be docked
/// beside the scene, not among its tabs.
#[test]
fn a_side_panel_does_not_join_the_document_tabs() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-panel-beside", &[]);
    run(
        &dir,
        &[
            r#"MoveTo(Widget("dock/tabs/console"))"#,
            "MouseDown(Left)",
            r#"MoveTo(Widget("dock/viewport:0/view"))"#,
            r#"AssertWidget(widget: "dock/drop/viewport:0/tabs", exists: false)"#,
            r#"AssertWidget(widget: "dock/drop/viewport:0/center", exists: false)"#,
            r#"MoveTo(Widget("dock/drop/viewport:0/south"))"#,
            "MouseUp(Left)",
            r#"AssertWidget(widget: "dock/split/viewport:0+console")"#,
            "AssertNamed",
        ],
    );
}

/// A scene that is not the active one, dropped in the row or let go over
/// nothing, comes to the front and is the one that is drawn.
#[test]
fn a_scene_that_is_dropped_is_the_active_one() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-dropped-scene", &[]);
    let duck = "dock/hierarchy/entities/Duck";
    let shown = format!("AssertWidget(widget: {duck:?})");
    let not_shown = format!("AssertWidget(widget: {duck:?}, exists: false)");
    run(
        &dir,
        &[
            r#"Click(widget: "dock/new tab")"#,
            &not_shown,
            r#"MoveTo(Widget("dock/tabs/viewport:0"))"#,
            "MouseDown(Left)",
            r#"MoveTo(Widget("dock/hierarchy/search"))"#,
            "MouseUp(Left)",
            r#"AssertWidget(widget: "dock/tabs/viewport:0", checked: true)"#,
            r#"AssertWidget(widget: "dock/viewport:0/translate")"#,
            &shown,
            r#"MoveTo(Widget("dock/tabs/viewport:1"))"#,
            "MouseDown(Left)",
            r#"MoveTo(Widget("dock/hierarchy/search"))"#,
            r#"MoveTo(Widget("dock/drop/viewport:0/tabs"))"#,
            "MouseUp(Left)",
            r#"AssertWidget(widget: "dock/tabs/viewport:1", checked: true)"#,
            r#"AssertWidget(widget: "dock/viewport:1/translate")"#,
            &not_shown,
        ],
    );
}

/// A new scene moves the camera of its own tab only.
#[test]
fn each_scene_tab_keeps_its_view() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-scene-view", &[]);
    let from_the_top =
        r#"AssertWidget(widget: "dock/viewport:0/compass/z", text: "Look from the bottom (-Z)")"#;
    run(
        &dir,
        &[
            r#"Click(widget: "dock/viewport:0/compass/z")"#,
            from_the_top,
            r#"Click(widget: "menu/File")"#,
            r#"Click(widget: "menu/File/New Scene")"#,
            r#"AssertWidget(widget: "dock/viewport:1/compass/z", text: "Look from the top (+Z)")"#,
            r#"Click(widget: "dock/tabs/viewport:0")"#,
            from_the_top,
            r#"Click(widget: "dock/tabs/viewport:1")"#,
            r#"AssertWidget(widget: "dock/viewport:1/compass/z", text: "Look from the top (+Z)")"#,
        ],
    );
}

/// The only scene, picked up by accident: the row and its place in the window
/// wait for it.
#[test]
fn the_only_scene_goes_back_to_its_place() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-only-scene", &[]);
    run(
        &dir,
        &[
            r#"MoveTo(Widget("dock/tabs/viewport:0"))"#,
            "MouseDown(Left)",
            r#"MoveTo(Widget("dock/hierarchy/search"))"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:0", exists: false)"#,
            "AssertNamed",
            r#"MoveTo(Widget("dock/drop/strip/tabs"))"#,
            "MouseUp(Left)",
            r#"AssertWidget(widget: "dock/split/hierarchy+viewport:0")"#,
            r#"AssertWidget(widget: "dock/split/viewport:0+inspector")"#,
            // Let go over nothing, it goes back by itself.
            r#"MoveTo(Widget("dock/tabs/viewport:0"))"#,
            "MouseDown(Left)",
            r#"MoveTo(Widget("dock/hierarchy/search"))"#,
            "MouseUp(Left)",
            r#"AssertWidget(widget: "dock/split/hierarchy+viewport:0")"#,
            r#"AssertWidget(widget: "dock/split/viewport:0+inspector")"#,
            CLICK_THE_DUCK,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Duck", checked: true)"#,
        ],
    );
}

/// Also with another scene docked beside it, which would be the strip without
/// it.
#[test]
fn a_carried_scene_keeps_its_place_beside_another() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-scene-beside", &[]);
    run(
        &dir,
        &[
            r#"Click(widget: "dock/new tab")"#,
            r#"MoveTo(Widget("dock/tabs/viewport:1"))"#,
            "MouseDown(Left)",
            r#"MoveTo(Widget("dock/hierarchy/search"))"#,
            r#"MoveTo(Widget("dock/drop/viewport:0/east"))"#,
            "MouseUp(Left)",
            r#"AssertWidget(widget: "dock/split/viewport:0+viewport:1")"#,
            r#"MoveTo(Widget("dock/tabs/viewport:0"))"#,
            "MouseDown(Left)",
            r#"MoveTo(Widget("dock/hierarchy/search"))"#,
            r#"AssertWidget(widget: "dock/drop/strip/tabs")"#,
            // Let go over nothing, it goes back by itself.
            "MouseUp(Left)",
            r#"AssertWidget(widget: "dock/split/viewport:0+viewport:1")"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:0", checked: true)"#,
        ],
    );
}

/// A tab that is carried is in no panel, and must not open a second time.
#[test]
fn the_panel_does_not_open_while_its_last_tab_is_carried() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-carried", &[]);
    run(
        &dir,
        &[
            r#"Click(widget: "dock/tabs/assets/close")"#,
            r#"Click(widget: "dock/tabs/profiler")"#,
            r#"Click(widget: "dock/tabs/profiler/close")"#,
            r#"MoveTo(Widget("dock/tabs/console"))"#,
            "MouseDown(Left)",
            r#"MoveTo(Widget("dock/viewport:0/view"))"#,
            r#"AssertWidget(widget: "dock/tabs/console", exists: false)"#,
            HIDE_THE_PANEL,
            r#"MoveTo(Widget("dock/drop/inspector/tabs"))"#,
            "MouseUp(Left)",
            r#"AssertWidget(widget: "dock/tabs/console", checked: true)"#,
            "AssertNamed",
        ],
    );
}

/// The panel that comes back covers the row that is being renamed. The rename
/// goes on meanwhile, and when the row is seen again.
#[test]
fn showing_the_panel_over_a_rename_does_not_end_it() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-covered-rename", &[]);
    let entity = |n: u32| {
        let transform = "(type: \"Transform\", position: (0.0, 0.0, 0.0), \
             rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0))";
        format!("(name: \"Row {n}\", components: [{transform}]),")
    };
    let scene = format!(
        "(version: \"1.0\", name: \"Rows\", entities: [{}])",
        (1..=30).map(entity).collect::<String>()
    );
    std::fs::write(dir.join("content/scenes/demo.scene"), scene).expect("writable");
    // In the list only while the panel is hidden.
    const ROW: &str = "dock/hierarchy/entities/Row 20";
    run(
        &dir,
        &[
            HIDE_THE_PANEL,
            &format!("Click(widget: {ROW:?})"),
            r#"Tap(key: F2)"#,
            r#"Type("Go")"#,
            HIDE_THE_PANEL,
            &format!("AssertWidget(widget: \"{ROW}/rename\", value: \"Go\")"),
            HIDE_THE_PANEL,
            &format!("AssertWidget(widget: \"{ROW}/rename\", value: \"Go\")"),
        ],
    );
}

/// A tab that is held down, but not moved yet, would leave a hidden panel.
#[test]
fn the_panel_stays_while_one_of_its_tabs_is_held() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-held-tab", &[]);
    run(
        &dir,
        &[
            r#"MoveTo(Widget("dock/tabs/console"))"#,
            "MouseDown(Left)",
            HIDE_THE_PANEL,
            r#"AssertWidget(widget: "dock/tabs/console")"#,
            "MouseUp(Left)",
            HIDE_THE_PANEL,
            r#"AssertWidget(widget: "dock/tabs/console", exists: false)"#,
        ],
    );
}

/// Nor does the panel close under a tab that is moved within its bar.
#[test]
fn the_panel_stays_while_its_tabs_are_reordered() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-reorder", &[]);
    run(
        &dir,
        &[
            r#"MoveTo(Widget("dock/tabs/console"))"#,
            "MouseDown(Left)",
            r#"MoveTo(Widget("dock/tabs/profiler"))"#,
            HIDE_THE_PANEL,
            "MouseUp(Left)",
            r#"AssertWidget(widget: "dock/tabs/console")"#,
            r#"AssertWidget(widget: "dock/tabs/assets")"#,
        ],
    );
}

/// Bound to a bare letter, the key is text while a field is typed in.
#[test]
fn a_letter_bound_to_the_panel_is_text_in_a_field() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-letter", &[]);
    run(
        &dir,
        &[
            r#"Click(widget: "menu/Edit")"#,
            r#"Click(widget: "menu/Edit/Keyboard Shortcuts…")"#,
            r#"Click(widget: "Editor Preferences/search")"#,
            r#"Type("Bottom Panel")"#,
            r#"Click(widget: "Editor Preferences/view.toggle_bottom_panel")"#,
            // Alone it is no shortcut: the row still waits.
            r#"Tap(key: ControlLeft)"#,
            r#"Tap(key: KeyJ)"#,
            r#"Tap(key: Escape)"#,
            r#"Click(widget: "dock/hierarchy/search")"#,
            r#"Tap(key: KeyJ)"#,
            r#"AssertWidget(widget: "dock/hierarchy/search", value: "j")"#,
            r#"AssertWidget(widget: "dock/tabs/assets")"#,
            r#"Click(widget: "dock/tabs/assets")"#,
            r#"Tap(key: KeyJ)"#,
            r#"AssertWidget(widget: "dock/tabs/assets", exists: false)"#,
        ],
    );
}

/// A field that was reached with Tab gives the keyboard up with its panel.
#[test]
fn a_hidden_field_does_not_keep_the_keyboard() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-hidden-field", &[]);
    let mut steps = vec![r#"Click(widget: "dock/hierarchy/search")"#];
    // Back through the tabs of the panel, the toolbar, the menus, the status
    // bar, the button that opens the first folder, and the buttons and the
    // slider of the asset browser: a bar is one stop.
    steps.extend([r#"Tap(key: Tab, with: [ShiftLeft])"#; 10]);
    steps.extend([
        r#"Type("Du")"#,
        r#"AssertWidget(widget: "dock/assets/search", value: "Du")"#,
        HIDE_THE_PANEL,
        HIDE_THE_PANEL,
        r#"Type("ck")"#,
        r#"AssertWidget(widget: "dock/assets/search", value: "Du")"#,
    ]);
    run(&dir, &steps);
}

/// The key does nothing behind a dialog, and leaves a name that is being
/// typed in another panel alone.
#[test]
fn hiding_the_panel_does_not_interrupt_other_edits() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-interrupt", &[]);
    run(
        &dir,
        &[
            CLICK_THE_DUCK,
            r#"Tap(key: F2)"#,
            r#"Type("Go")"#,
            HIDE_THE_PANEL,
            r#"AssertWidget(widget: "dock/assets/search", exists: false)"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Duck/rename")"#,
            r#"Tap(key: Escape)"#,
            HIDE_THE_PANEL,
            OPEN_THE_FOLDER,
            CLICK_THE_ASSET,
            r#"Tap(key: Delete)"#,
            r#"AssertWidget(widget: "dock/assets/Delete Asset/Cancel")"#,
            HIDE_THE_PANEL,
            r#"AssertWidget(widget: "dock/assets/Delete Asset/Cancel")"#,
            r#"Click(widget: "dock/assets/Delete Asset/Cancel")"#,
            HIDE_THE_PANEL,
            r#"AssertWidget(widget: "dock/assets/search", exists: false)"#,
        ],
    );
}

/// The game's collision is cooked from the file, so there is nothing to cook while the
/// scene has edits that the file does not have. Opening the scene has cooked it, but for
/// a mesh that is missing.
#[test]
fn an_edited_scene_is_not_cooked() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-cook", &[]);
    let cook = r#"dock/inspector/Scene/Collision/Cook"#;
    run(
        &dir,
        &[
            r#"AssertWidget(widget: "dock/inspector/Scene/Gravity/Change…")"#,
            &format!("AssertWidget(widget: {cook:?}, exists: false)"),
        ],
    );
    let text = content(&dir, "scenes/demo.scene");
    let ground = r#"entities: [(name: "Ground", components: [
        (type: "MeshRenderer", mesh_path: "models/gone.mesh"), (type: "StaticCollision"),
    ]),"#;
    let text = text.replacen("entities: [", ground, 1);
    std::fs::write(dir.join("content/scenes/demo.scene"), text).expect("writable");
    run(
        &dir,
        &[
            &format!("AssertWidget(widget: {cook:?})"),
            CLICK_THE_DUCK,
            r#"Tap(key: KeyD, with: [ControlLeft])"#,
            r#"Tap(key: Escape)"#,
            r#"AssertWidget(widget: "dock/inspector/Scene/Gravity/Change…")"#,
            &format!("AssertWidget(widget: {cook:?}, exists: false)"),
        ],
    );
}

/// Only the servers' world has its collision in the content folder. A scene with no file
/// has none at all.
#[test]
fn a_cook_leaves_the_content_folder_alone() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-cook-others", &[]);
    let other = dir.join("content/collision/other");
    std::fs::create_dir_all(&other).expect("writable");
    std::fs::write(other.join("manifest.ron"), "()").expect("writable");
    let cook = [
        r#"Click(widget: "menu/Debug")"#,
        r#"Click(widget: "menu/Debug/Build Collision")"#,
    ];
    let steps = [&cook[..], &[r#"Click(widget: "dock/new tab")"#], &cook].concat();
    run(&dir, &steps);
    assert!(!dir.join("content/collision/demo").exists());
    assert!(other.join("manifest.ron").exists());
}

/// A cook replaces its directory, and those names stand for a directory that
/// is not the scene's own; on Windows `demo.` is `demo`.
#[test]
fn a_scene_name_cannot_end_in_a_dot() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-dots", &[]);
    for name in [".", "..", "demo.", "../demo"] {
        run(
            &dir,
            &[
                r#"Click(widget: "dock/new tab")"#,
                r#"Tap(key: KeyS, with: [ControlLeft])"#,
                r#"Tap(key: KeyA, with: [ControlLeft])"#,
                &format!("Type({name:?})"),
                r#"AssertWidget(widget: "Save Scene As/Save", enabled: false)"#,
                r#"Tap(key: Enter)"#,
                // Escape closes it from anywhere in it, not only the field.
                r#"Click(widget: "Save Scene As")"#,
                r#"Tap(key: Escape)"#,
                r#"AssertWidget(widget: "Save Scene As/Save", exists: false)"#,
            ],
        );
        assert!(dir.join("content/scenes/demo.scene").exists());
        assert!(!dir.join("content/collision").exists());
    }
}

/// F11 is Full Size and, in a graph that is paused on a breakpoint, Resume.
/// The graph has it only while the graph has the focus or the pointer.
#[test]
fn f11_resumes_the_graph_it_is_pressed_on_and_is_full_size_elsewhere() {
    if vulkan_support().is_none() {
        return;
    }
    const GRAPH: &str = "graph:graphs|runner_demo.graph";
    let dir = project(
        "keys-f11",
        &["graphs/runner_demo.graph", "curves/duck_hop.curve"],
    );
    // The one scene with an entity that runs a graph from its start.
    let scene = common::repo_root().join("content/scenes/main.scene");
    std::fs::copy(scene, dir.join("content/scenes/demo.scene")).expect("writable");
    // Its second Print runs once, after a delay: the breakpoint is set by then.
    let graph = dir.join("content/graphs/runner_demo.graph");
    let text = std::fs::read_to_string(&graph).expect("readable");
    let quick = text.replace(r#""duration": Float(1.0)"#, r#""duration": Float(0.3)"#);
    assert_ne!(text, quick, "the delay of the graph");
    std::fs::write(&graph, quick).expect("writable");
    let on_graph = |step: &str| step.replace("GRAPH", GRAPH);
    let steps = [
        // The graph with a breakpoint.
        r#"Click(widget: "dock/assets/search")"#,
        r#"Type("runner")"#,
        r#"DoubleClick(widget: "dock/assets/items/graphs|runner_demo.graph")"#,
        r#"MoveTo(Widget("dock/GRAPH/background"))"#,
        "Tap(key: Home)",
        r##"Click(widget: "dock/GRAPH/nodes/Print#2")"##,
        "Tap(key: F9)",
        // The graph beside the scene, in the layout that the scene has.
        r#"Click(widget: "dock/tabs/viewport:0")"#,
        r#"MoveTo(Widget("dock/tabs/GRAPH"))"#,
        "MouseDown(Left)",
        r#"MoveTo(Widget("dock/viewport:0/view"))"#,
        r#"MoveTo(Widget("dock/drop/viewport:0/east"))"#,
        "MouseUp(Left)",
        r#"Click(widget: "dock/viewport:0/view")"#,
        // Breakpoints are for the selected entity.
        r#"Click(widget: "dock/hierarchy/entities/Duck")"#,
        "Tap(key: F5)",
        "Tap(key: F1)",
        r#"Click(widget: "dock/viewport:0/view")"#,
        r#"MoveTo(Widget("dock/viewport:0/view"))"#,
        r#"AssertWidget(widget: "dock/GRAPH/Resume")"#,
        // On the scene.
        "Tap(key: F11)",
        r#"AssertWidget(widget: "dock/GRAPH/Resume", exists: false)"#,
        r#"AssertWidget(widget: "dock/viewport:0/full size", checked: true)"#,
        "Tap(key: F11)",
        r#"AssertWidget(widget: "dock/viewport:0/full size", checked: false)"#,
        r#"AssertWidget(widget: "dock/GRAPH/Resume")"#,
        // With the pointer on the graph.
        r#"MoveTo(Widget("dock/GRAPH/background"))"#,
        "Tap(key: F11)",
        r#"AssertWidget(widget: "dock/GRAPH/Resume", exists: false)"#,
        r#"AssertWidget(widget: "dock/viewport:0/full size", checked: false)"#,
        // Which object it shows the run of. The first click is for the layout of graphs.
        r#"Click(widget: "dock/GRAPH/background")"#,
        r#"Click(widget: "dock/GRAPH/instance")"#,
        "AssertNamed",
        r#"Click(widget: "dock/GRAPH/follow selection")"#,
        r#"AssertWidget(widget: "dock/GRAPH/follow selection", exists: false)"#,
    ]
    .map(on_graph);
    run(&dir, &steps.each_ref().map(String::as_str));
}

/// Flying away while ejected leaves the streamed world where the player is.
#[test]
fn the_world_stays_with_the_game_while_the_editor_flies() {
    if vulkan_support().is_none() {
        return;
    }
    let zone = |current: u32| {
        format!(
            r#"AssertWidget(widget: "dock/inspector/Information/Zones", text: "4, now in zone {current}")"#
        )
    };
    let fly = [
        r#"MoveTo(At(640, 300))"#,
        "MouseDown(Right)",
        // Ten times as fast.
        "Scroll(100)",
        r#"KeyDown(KeyW)"#,
        r#"MoveTo(At(640, 300))"#,
        r#"MoveTo(At(640, 300))"#,
        r#"KeyUp(KeyW)"#,
        "MouseUp(Right)",
    ];
    let show = r#"Click(widget: "dock/hierarchy/world")"#;
    let (here, there) = (zone(1), zone(0));
    let unfold = r#"Click(widget: "dock/inspector/Information")"#;
    let ejected = [
        &[r#"Tap(key: F5)"#, r#"Tap(key: F8)"#, show, unfold, &here][..],
        &fly,
        &[&here],
    ]
    .concat();
    // The same flight in edit mode does take the world with it.
    let editing = [&[show, unfold, &here][..], &fly, &[&there]].concat();
    for steps in [editing, ejected] {
        let dir = scratch("eject-streaming");
        let output = editor_on("scenes/greybox.scene", &dir, &steps).output();
        let output = output.expect("the client starts");
        assert!(output.status.success(), "{}", stderr(&output));
    }
}

/// The node search with a word that no node has: the arrow keys and Enter do
/// nothing to it, the field keeps the focus, and the wheel over the list does
/// not reach the canvas. Then the word is one, and Enter comes right after it.
#[test]
fn the_node_search_survives_a_word_that_finds_nothing() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-node-search", &["graphs/demo.graph"]);
    let on_graph = |step: &str| step.replace("GRAPH", "dock/graph:graphs|demo.graph");
    let steps = [
        r#"Click(widget: "dock/assets/search")"#,
        r#"Type("demo")"#,
        r#"DoubleClick(widget: "dock/assets/items/graphs|demo.graph")"#,
        r#"MoveTo(Widget("GRAPH/background"))"#,
        "Tap(key: Tab)",
        r#"Type("qqqq")"#,
        "Tap(key: ArrowDown)",
        "Tap(key: ArrowUp)",
        "Tap(key: Enter)",
        r#"AssertWidget(widget: "GRAPH/palette search", value: "qqqq")"#,
        "Tap(key: Backspace)",
        "Tap(key: Backspace)",
        "Tap(key: Backspace)",
        "Tap(key: Backspace)",
        r#"Type("sequence")"#,
        "Tap(key: Enter)",
        r#"AssertWidget(widget: "GRAPH/palette search", exists: false)"#,
        r#"AssertWidget(widget: "GRAPH/nodes/Sequence")"#,
    ]
    .map(on_graph);
    run(&dir, &steps.each_ref().map(String::as_str));
}

/// The keys go over what is drawn: folders are among the files, and what is chosen stays when the
/// tiles become a list.
#[test]
fn the_arrow_keys_walk_over_the_assets_and_their_folders() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-assets", &["curves/duck_hop.curve"]);
    let is_on =
        |item: &str| format!(r#"AssertWidget(widget: "dock/assets/items/{item}", checked: true)"#);
    let [curves, input, models] = ["curves", "input", "models"].map(is_on);
    let duck = is_on("models|Duck.glb");
    run(
        &dir,
        &[
            // Without the tree beside them, the folders are among the files.
            r#"Click(widget: "dock/assets/toggle folders")"#,
            r#"Click(widget: "dock/assets/search")"#,
            r#"Tap(key: ArrowDown)"#,
            &curves,
            r#"Tap(key: ArrowRight)"#,
            r#"Tap(key: ArrowRight)"#,
            &models,
            r#"Tap(key: ArrowLeft)"#,
            &input,
            r#"Click(widget: "dock/assets/list view")"#,
            &input,
            r#"Click(widget: "dock/assets/search")"#,
            r#"Tap(key: ArrowDown)"#,
            r#"Tap(key: ArrowDown)"#,
            r#"Tap(key: ArrowDown)"#,
            &models,
            r#"Tap(key: Enter)"#,
            r#"Tap(key: ArrowDown)"#,
            &duck,
            r#"Tap(key: Backspace)"#,
            r#"AssertWidget(widget: "dock/assets/items/models")"#,
        ],
    );
}

#[test]
fn the_arrow_keys_walk_over_the_rows_of_the_hierarchy() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-rows", &[]);
    run(
        &dir,
        &[
            r#"Click(widget: "dock/hierarchy/search")"#,
            r#"Type("duck")"#,
            r#"Tap(key: Enter)"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Duck", checked: true)"#,
            // The search is done, and the other rows are there again.
            r#"AssertWidget(widget: "dock/hierarchy/entities/Sun")"#,
            r#"Tap(key: Home)"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Duck", checked: false)"#,
            // The keys of the rows work where the arrows left them.
            r#"Click(widget: "dock/hierarchy/search")"#,
            r#"Type("sun")"#,
            r#"Tap(key: Enter)"#,
            r#"Tap(key: Delete)"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Sun", exists: false)"#,
        ],
    );
}
