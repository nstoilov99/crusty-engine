//! Scenes with links to prefabs, end to end on the built editor, in a small project of
//! their own.
//!
//! Needs a Vulkan device, like `headless.rs`.
#![cfg(feature = "editor")]

mod common;

use common::project::{content, project, run};
use common::vulkan_support;
use rust_engine::engine::ecs::{ComponentRegistry, Transform};
use rust_engine::engine::scene::{EntityData, ParentData, Prefab};
use std::path::Path;

const CUBE: &str = "prefabs/graph_cube.prefab";
const LAMP: &str = "prefabs/lamp.prefab";
const SCENE: &str = "scenes/demo.scene";
const SAVE: &str = r#"Tap(key: KeyS, with: [ControlLeft])"#;
const ADD_THE_CUBE: [&str; 3] = [
    r#"Click(widget: "dock/hierarchy/add")"#,
    // The list is not as long as the window: a prefab further down is searched.
    r#"Type("graph_cube")"#,
    r#"Click(widget: "dock/hierarchy/add/prefabs|graph_cube.prefab")"#,
];

/// How often `text` is in the scene's file.
fn count(project: &Path, text: &str) -> usize {
    content(project, SCENE).matches(text).count()
}

#[test]
fn a_placed_prefab_is_saved_as_a_link_and_what_is_different() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("prefab-link", &[CUBE]);
    let field = "dock/inspector/Transform/Scale/x";
    let click = format!(r#"Click(widget: "{field}")"#);
    let steps = [
        &ADD_THE_CUBE[..],
        &[SAVE],
        &[
            &click,
            r#"Tap(key: KeyA, with: [ControlLeft])"#,
            r#"Type("0.25")"#,
            r#"Tap(key: Enter)"#,
            SAVE,
        ],
    ];
    run(&dir, &steps[..2].concat());
    assert_eq!(count(&dir, "prefab: \"prefabs/graph_cube.prefab\""), 1);
    assert_eq!(count(&dir, "__primitive__/Cube"), 0);
    assert_eq!(count(&dir, "Set("), 0);

    let dir = project("prefab-link", &[CUBE]);
    run(&dir, &steps.concat());
    assert_eq!(count(&dir, "Set("), 1);
    assert_eq!(count(&dir, "0.25"), 1);
}

/// Somebody else saves the prefab while the scene is open, and again while it is behind
/// another tab.
#[test]
fn a_prefab_that_changes_on_disk_changes_in_the_open_scenes() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("prefab-changes", &[CUBE]);
    run(&dir, &[&ADD_THE_CUBE[..], &[SAVE]].concat());
    let before = content(&dir, SCENE);

    let cube = content(&dir, CUBE);
    let end = cube
        .trim_end()
        .strip_suffix("    ],\n)")
        .expect("the end of a prefab");
    for name in ["Lid", "Lid of steel"] {
        let child = format!(
            r#"(name: "{name}", guid: Some("00000000-0000-0000-0000-000000000005"),
            components: [(type: "Parent", parent_name: "GraphCube", parent_guid: Some("6d1c7d0e-3f0b-4a55-9d2c-8f2f6f0a7c11"))]),"#
        );
        std::fs::write(dir.join(name), format!("{end}{child}\n    ],\n)")).expect("writable");
    }
    let steps = [
        r#"Click(widget: "dock/hierarchy/entities/GraphCube")"#,
        r#"Replace(file: "content/prefabs/graph_cube.prefab", with: "Lid")"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/GraphCube", checked: true)"#,
        r#"Click(widget: "dock/hierarchy/entities/GraphCube/expand")"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Lid")"#,
        r#"Click(widget: "dock/new tab")"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Lid", exists: false)"#,
        r#"Replace(file: "content/prefabs/graph_cube.prefab", with: "Lid of steel")"#,
        r#"Click(widget: "dock/tabs/viewport:0")"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Lid", exists: false)"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Lid of steel")"#,
        r#"MoveTo(At(640, 300))"#,
        SAVE,
    ];
    run(&dir, &steps);
    assert_eq!(content(&dir, SCENE), before);

    // In the frame of a save, which then says nothing of the prefab.
    let in_one_frame =
        format!("Replace(file: \"content/prefabs/graph_cube.prefab\", with: \"Lid\")\n{SAVE}");
    let duplicate = [
        r#"Click(widget: "dock/hierarchy/entities/Duck")"#,
        r#"MoveTo(At(640, 300))"#,
        r#"Tap(key: KeyD, with: [ControlLeft])"#,
        &in_one_frame,
    ];
    run(&dir, &duplicate);
    let after = content(&dir, SCENE);
    assert_eq!(after.matches("name: \"Duck").count(), 2);
    assert_eq!(count(&dir, "Set("), 0);
    let look = [
        r#"Click(widget: "dock/hierarchy/entities/GraphCube/expand")"#,
        r#"AssertWidget(widget: "dock/hierarchy/entities/Lid")"#,
    ];
    run(&dir, &look);
}

/// A prefab with every component, and one that nobody knows.
#[test]
fn a_look_at_a_prefab_changes_nothing() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("prefab-look", &[CUBE]);
    let registry = ComponentRegistry::engine();
    let id = |own| uuid::Uuid::from_u128(own);
    let mut entities = vec![EntityData::new("All")
        .with_id(id(1))
        .with(&Transform::default())];
    for (component, own) in registry.iter().zip(2..) {
        let mut part = EntityData::new(&*component.ty.key).with_id(id(own));
        part = part.with(&Transform::default());
        part.parent = Some(ParentData {
            name: "All".into(),
            guid: Some(id(1).to_string()),
            instance: None,
        });
        if !component.is::<Transform>() {
            let value = component.ty.default_value();
            part.components.push((component.ty.key.clone(), value));
        }
        entities.push(part);
    }
    let prefab = Prefab {
        name: "All".into(),
        description: String::new(),
        entities,
        editor: Default::default(),
    };
    let text = prefab.to_text(&registry);
    let odd = "components: [\n                (type: \"Hologram\", power: 3),";
    let text = text.replacen("components: [", odd, 1);
    std::fs::write(dir.join("content").join(CUBE), text).expect("writable");
    run(&dir, &[&ADD_THE_CUBE[..], &[SAVE]].concat());
    let before = content(&dir, SCENE);
    assert_eq!(count(&dir, "prefab: \"prefabs/graph_cube.prefab\""), 1);
    assert!(before.contains("overrides: []"), "{before}");

    let wait = [r#"MoveTo(At(640, 300))"#; 15];
    let steps = [
        &wait[..],
        &[r#"Click(widget: "toolbar/play")"#],
        &wait[..4],
        &[
            r#"Tap(key: F5)"#,
            r#"AssertWidget(widget: "toolbar/play", enabled: true)"#,
            r#"Click(widget: "dock/new tab")"#,
            r#"MoveTo(At(640, 300))"#,
            r#"Click(widget: "dock/tabs/viewport:0")"#,
            // A scene without a change is not written.
            r#"Click(widget: "dock/hierarchy/entities/Duck")"#,
            r#"MoveTo(At(640, 300))"#,
            r#"Tap(key: KeyD, with: [ControlLeft])"#,
            SAVE,
        ],
    ];
    run(&dir, &steps.concat());
    let after = content(&dir, SCENE);
    let link = |text: &str| {
        let start = text.find("name: \"All\"").expect("the link");
        let end = text[start..]
            .find("overrides: []")
            .expect("nothing changed");
        text[start..start + end].to_string()
    };
    assert_eq!(link(&after), link(&before));
    let names = |text: &str| text.matches("name: ").count();
    assert_eq!(names(&after), names(&before) + 1, "the Duck alone is new");
}

/// What is different about an instance, from its strip in the Inspector.
#[test]
fn the_inspector_shows_an_instance_as_a_whole() {
    if vulkan_support().is_none() {
        return;
    }
    let strip = "dock/inspector/Instance";
    let changed = [
        &ADD_THE_CUBE[..],
        &[
            r#"Click(widget: "dock/inspector/Transform/Scale/x")"#,
            r#"Tap(key: KeyA, with: [ControlLeft])"#,
            r#"Type("0.25")"#,
            r#"Tap(key: Enter)"#,
        ],
    ]
    .concat();
    let says = |widget: &str, text: &str| {
        format!(r#"AssertWidget(widget: "{strip}/{widget}", text: "{text}")"#)
    };
    let click = |widget: &str| format!(r#"Click(widget: "{strip}/{widget}")"#);
    let with = |steps: &[String]| {
        let steps = steps.iter().map(String::as_str);
        changed
            .iter()
            .copied()
            .chain(steps)
            .map(String::from)
            .collect::<Vec<_>>()
    };
    let run_in = |dir: &Path, steps: Vec<String>| {
        run(dir, &steps.iter().map(String::as_str).collect::<Vec<_>>());
    };

    // It is somewhere, so the menu of its place says why that stays.
    let menu = "dock/inspector/context/Transform";
    let steps = [
        r#"RightClick(widget: "dock/inspector/Transform")"#.into(),
        "AssertNamed".into(),
        format!(r#"AssertWidget(widget: "{menu}/Remove Component", enabled: false)"#),
        format!(r#"AssertWidget(widget: "{menu}/Component Help", enabled: true)"#),
    ];
    run_in(&project("prefab-strip", &[CUBE]), with(&steps));

    // One change back by its line, all of them, and none of them once it is unlinked.
    for (ends, links) in [
        (vec![click("changes"), click("Transform | Scale/reset")], 1),
        (vec![click("revert all")], 1),
        (vec![click("more"), click("more/Unlink Prefab")], 0),
    ] {
        let dir = project("prefab-strip", &[CUBE]);
        let ends = [&[says("changes", "1 override")][..], &ends, &[SAVE.into()]].concat();
        run_in(&dir, with(&ends));
        assert_eq!(count(&dir, "Set("), 0);
        assert_eq!(count(&dir, "prefab: "), links);
        if links == 0 {
            assert_eq!(count(&dir, "name: \"GraphCube\""), 1);
            assert_eq!(count(&dir, "scale: (0.25, 0.4, 0.4)"), 1);
        }
    }

    // The prefab loses what one of them is of, and then its file.
    let dir = project("prefab-strip", &[CUBE, LAMP]);
    run_in(&dir, with(&[SAVE.into()]));
    let scene = content(&dir, SCENE);
    let (field, gone) = (
        r#"Component("Transform"), Field("scale")"#,
        r#"Component("Camera"), Field("fov")"#,
    );
    let other = scene.replace(field, gone);
    assert_ne!(other, scene);
    let value = other.find("value: (").expect("three numbers");
    let end = value + other[value..].find(')').expect("their end");
    let other = format!("{}value: 5.0{}", &other[..value], &other[end + 1..]);
    std::fs::write(dir.join("content").join(SCENE), &other).expect("writable");
    let select = r#"Click(widget: "dock/hierarchy/entities/GraphCube")"#;
    let steps = [
        select.into(),
        click("changes"),
        says("Camera | Field of view/change", "not in prefab"),
        // Nothing would have it then, which has to be all right.
        click("more"),
        click("more/Unlink Prefab"),
        r#"Click(widget: "Unlink Prefab?/Cancel")"#.into(),
        says("changes", "1 override"),
        click("more"),
        click("more/Unlink Prefab"),
        r#"Click(widget: "Unlink Prefab?/Unlink")"#.into(),
        format!(r#"AssertWidget(widget: "{strip}/changes", exists: false)"#),
        r#"Tap(key: KeyZ, with: [ControlLeft])"#.into(),
        select.into(),
        click("Camera | Field of view/reset"),
        says("changes", "No overrides"),
    ];
    run_in(&dir, steps.into());
    std::fs::remove_file(dir.join("content").join(CUBE)).expect("there");
    std::fs::write(dir.join("content").join(SCENE), &scene).expect("writable");
    let steps = [
        select.into(),
        says("changes", "1 override"),
        says("trouble", "prefabs/graph_cube.prefab is missing"),
        click("more"),
        format!(r#"AssertWidget(widget: "{strip}/more/Unlink Prefab", enabled: false)"#),
        r#"Tap(key: Escape)"#.into(),
        click("revert all"),
        says("changes", "No overrides"),
        // The search of a list that closed does not keep the keys.
        click("Prefab"),
        r#"Tap(key: Escape)"#.into(),
        r#"Tap(key: KeyZ, with: [ControlLeft])"#.into(),
        click("Prefab"),
        click("Prefab/prefabs|lamp.prefab"),
        format!(r#"AssertWidget(widget: "{strip}/revert all")"#),
        SAVE.into(),
    ];
    run_in(&dir, steps.into());
    assert_eq!(content(&dir, SCENE), scene.replace(CUBE, LAMP));
}

/// Opened from an instance, changed and saved, and the scene behind it follows.
#[test]
fn a_prefab_is_edited_in_a_tab_of_its_own() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("prefab-tab", &[CUBE]);
    let gone = r#"Click(widget: "dock/hierarchy/entities/GraphCube")"#;
    let size = [
        r#"Click(widget: "dock/inspector/Transform/Scale/x")"#,
        r#"Tap(key: KeyA, with: [ControlLeft])"#,
        r#"Type("0.25")"#,
        r#"Tap(key: Enter)"#,
    ];
    // With nothing unsaved the status bar does not say so.
    let none = r#"AssertWidget(widget: "status/unsaved", exists: false)"#;
    let one = r#"AssertWidget(widget: "status/unsaved", text: "graph_cube unsaved")"#;
    let two = r#"AssertWidget(widget: "status/unsaved", text: "2 unsaved")"#;
    let in_front = r#"AssertWidget(widget: "dock/tabs/viewport:1", checked: true)"#;
    run(&dir, &[&ADD_THE_CUBE[..], &[SAVE]].concat());
    let scene = content(&dir, SCENE);
    let steps = [
        &[
            gone,
            r#"Click(widget: "dock/inspector/Instance/more")"#,
            r#"Click(widget: "dock/inspector/Instance/more/Open Prefab")"#,
            in_front,
            r#"AssertWidget(widget: "dock/tabs/viewport:1", text: "graph_cube")"#,
            // Its root is selected, and the light around it is in no list.
            r#"AssertWidget(widget: "dock/hierarchy/entities/GraphCube", checked: true)"#,
            r#"AssertWidget(widget: "dock/inspector/Instance/changes", exists: false)"#,
            r#"AssertWidget(widget: "toolbar/play", enabled: false)"#,
            // What it has no way to be.
            r#"Tap(key: F5)"#,
            r#"AssertWidget(widget: "toasts/1", text: "Play: a prefab is open, go to a scene first")"#,
            r#"Tap(key: Delete)"#,
            r#"AssertWidget(widget: "toasts/1", text: "Delete GraphCube could not be done: the root entity of a prefab stays")"#,
            r#"Tap(key: KeyD, with: [ControlLeft])"#,
            r#"AssertWidget(widget: "toasts/1", text: "Duplicate GraphCube could not be done: everything in a prefab stays below its root entity")"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/GraphCube")"#,
            none,
        ][..],
        &size,
        &[
            one,
            r#"Click(widget: "dock/tabs/viewport:1/close")"#,
            r#"Click(widget: "Save Changes?/Cancel")"#,
            r#"Click(widget: "dock/tabs/viewport:0")"#,
            // The Duck comes later, so that both are unsaved.
            r#"Click(widget: "dock/hierarchy/entities/Duck")"#,
            r#"MoveTo(At(640, 300))"#,
            r#"Tap(key: KeyD, with: [ControlLeft])"#,
            two,
            r#"Click(widget: "status/unsaved")"#,
            r#"Click(widget: "status/unsaved/Save All")"#,
            none,
            r#"AssertWidget(widget: "dock/tabs/viewport:0", checked: true)"#,
            gone,
            r#"AssertWidget(widget: "dock/inspector/Transform/Scale/x", value: "0.25")"#,
            r#"AssertWidget(widget: "dock/inspector/Instance/changes", text: "No overrides")"#,
            // A second time it is the same tab.
            r#"Click(widget: "dock/inspector/Instance/more")"#,
            r#"Click(widget: "dock/inspector/Instance/more/Open Prefab")"#,
            in_front,
            r#"AssertWidget(widget: "dock/tabs/viewport:2", exists: false)"#,
            // A prefab is no scene to stay with.
            r#"Click(widget: "dock/tabs/viewport:0/close")"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:0")"#,
            r#"Click(widget: "dock/tabs/viewport:1/close")"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:1", exists: false)"#,
        ],
    ];
    let before = content(&dir, CUBE);
    run(&dir, &steps.concat());
    let after = content(&dir, CUBE);
    assert_ne!(after, before);
    assert!(after.contains("scale: (0.25, "), "{after}");
    assert_eq!(after.lines().count(), before.lines().count());
    let link = "prefab: \"prefabs/graph_cube.prefab\"";
    let saved = content(&dir, SCENE);
    assert_eq!((count(&dir, link), count(&dir, "Set(")), (1, 0));
    assert_eq!(
        saved.matches("name: \"Duck").count(),
        scene.matches("name: \"Duck").count() + 1
    );
}

/// Create Prefab from the menu, a variant of it from the asset browser, and both dragged into
/// the scene.
#[test]
fn a_prefab_is_made_in_the_editor_and_dragged_into_the_scene() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("prefab-made", &[CUBE]);
    let rows = "dock/hierarchy/entities";
    let duck = format!("{rows}/Duck");
    let menu = |row: &str, item: &str| {
        [
            format!(r#"RightClick(widget: "{rows}/{row}")"#),
            format!(r#"Click(widget: "{rows}/{row}/context/{item}")"#),
        ]
    };
    let is_there = |widget: &str| format!(r#"AssertWidget(widget: "{widget}")"#);
    let is_gone = |widget: &str| format!(r#"AssertWidget(widget: "{widget}", exists: false)"#);
    let made = |name: &str| format!("dock/assets/items/prefabs|{name}.prefab");
    let new_duck = made("Duck");
    let variant = made("Duck_variant");
    let mut steps: Vec<String> = menu("Duck", "Create Prefab").into();
    steps.extend([
        // The name of another prefab is refused.
        r#"Tap(key: KeyA, with: [ControlLeft])"#.into(),
        r#"Type("graph_cube")"#.into(),
        r#"AssertWidget(widget: "Create Prefab/Create", enabled: false)"#.into(),
        r#"Tap(key: KeyA, with: [ControlLeft])"#.into(),
        r#"Type("Duck")"#.into(),
        r#"Tap(key: Enter)"#.into(),
        is_gone("Create Prefab"),
        r#"AssertWidget(widget: "dock/inspector/Instance/Prefab", value: "prefabs/Duck.prefab")"#
            .into(),
        r#"Tap(key: KeyZ, with: [ControlLeft])"#.into(),
        is_gone("dock/inspector/Instance/Prefab"),
        r#"Tap(key: KeyY, with: [ControlLeft])"#.into(),
        r#"Click(widget: "dock/assets/search")"#.into(),
        r#"Type("duck")"#.into(),
        format!(r#"RightClick(widget: "{new_duck}")"#),
        format!(r#"Click(widget: "{new_duck}/context/Create Prefab Variant")"#),
        // Its name can be typed at once.
        r#"Tap(key: Enter)"#.into(),
        is_there(&variant),
        format!(r#"Drag(from: Widget("{variant}"), to: At(560, 300))"#),
        is_there(&format!("{rows}/Duck 2")),
        format!(r#"Drag(from: Widget("{new_duck}"), to: Widget("{duck}"))"#),
        is_there(&format!("{rows}/Duck 3")),
        is_there(&format!("{duck}/expand")),
    ]);
    steps.extend(menu("Duck 3", "Unparent"));
    steps.push(is_gone(&format!("{duck}/expand")));
    // A click beside an open menu opens that of another row, and is about that one.
    steps.push(format!(r#"RightClick(widget: "{rows}/Duck 3")"#));
    steps.extend(menu("Duck 2", "Cut"));
    steps.push(is_gone(&format!("{rows}/Duck 2")));
    steps.push(is_there(&format!("{rows}/Duck 3")));
    steps.push(r#"Tap(key: KeyZ, with: [ControlLeft])"#.into());
    steps.extend(menu("Duck 3", "Cut"));
    steps.push(is_gone(&format!("{rows}/Duck 3")));
    steps.push(SAVE.into());
    let steps: Vec<_> = steps.iter().map(String::as_str).collect();
    run(&dir, &steps);
    let variant = content(&dir, "prefabs/Duck_variant.prefab");
    assert!(
        variant.contains("prefab: \"prefabs/Duck.prefab\""),
        "{variant}"
    );
    assert!(content(&dir, "prefabs/Duck.prefab").contains("MeshRenderer"));
    assert_eq!(count(&dir, "prefab: \"prefabs/Duck.prefab\""), 1);
    assert_eq!(count(&dir, "prefab: \"prefabs/Duck_variant.prefab\""), 1);
    assert_eq!(count(&dir, "MeshRenderer"), 0);
    // It stands where it was dropped.
    let scene = content(&dir, SCENE);
    let dropped = scene.split("name: \"Duck 2\"").nth(1).expect("the variant");
    let place = dropped.split("position: ").nth(1).expect("its place");
    let place = place.split(')').next().expect("three numbers");
    assert!(!place.contains("(0.0, 0.0"), "{place}");
}

/// Three of them, and what is changed on one becomes the prefab's, which the user takes back
/// once in its own tab.
#[test]
fn a_change_is_applied_to_the_prefab_and_reaches_the_others() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("prefab-apply", &[CUBE]);
    let old = content(&dir, CUBE);
    // What another program leaves behind, for a save that fails.
    std::fs::write(dir.join("broken"), "(version: 2, name:").expect("writable");
    std::fs::write(dir.join("whole"), &old).expect("writable");
    let row = |name: &str| format!(r#"Click(widget: "dock/hierarchy/entities/{name}")"#);
    let tab = |id: u32| format!(r#"Click(widget: "dock/tabs/viewport:{id}")"#);
    let x_is = |x: &str| {
        format!(r#"AssertWidget(widget: "dock/inspector/Transform/Scale/x", value: "{x}")"#)
    };
    let changes = |text: &str| {
        format!(r#"AssertWidget(widget: "dock/inspector/Instance/changes", text: "{text}")"#)
    };
    // With nothing unsaved the status bar does not say so.
    let unsaved = |count: u32| match count {
        0 => r#"AssertWidget(widget: "status/unsaved", exists: false)"#.to_string(),
        // One is told by its name.
        1 => r#"AssertWidget(widget: "status/unsaved", text: "Demo Scene unsaved")"#.to_string(),
        _ => format!(r#"AssertWidget(widget: "status/unsaved", text: "{count} unsaved")"#),
    };
    let apply = r#"Click(widget: "dock/inspector/Instance/Transform | Scale/apply")"#;
    let save = r#"Click(widget: "dock/inspector/Instance/applied/Save graph_cube")"#;
    let add = ADD_THE_CUBE.map(String::from);
    let mut steps = [add.clone(), add.clone(), add].concat();
    steps.extend([
        r#"Click(widget: "dock/inspector/Transform/Scale/x")"#.into(),
        r#"Tap(key: KeyA, with: [ControlLeft])"#.into(),
        r#"Type("0.25")"#.into(),
        r#"Tap(key: Enter)"#.into(),
        r#"Click(widget: "dock/inspector/Instance/changes")"#.into(),
        apply.into(),
        // Behind the scene, which stays in front.
        r#"AssertWidget(widget: "dock/tabs/viewport:1", checked: false)"#.into(),
        unsaved(2),
        changes("No overrides"),
        tab(1),
        x_is("0.25"),
        r#"Tap(key: KeyZ, with: [ControlLeft])"#.into(),
        x_is("0.4"),
        // The scene is not in front, and so it is told by its name.
        r#"AssertWidget(widget: "status/unsaved", text: "Demo Scene unsaved")"#.into(),
        tab(0),
        changes("1 override"),
        apply.into(),
        // The line with the save is still there after one that failed.
        format!(r#"Replace(file: "content/{CUBE}", with: "broken")"#),
        save.into(),
        r#"Click(widget: "Could Not Save/OK")"#.into(),
        changes("No overrides"),
        unsaved(2),
        format!(r#"Replace(file: "content/{CUBE}", with: "whole")"#),
        save.into(),
        changes("No overrides"),
        unsaved(1),
        // Applied again, it is in the file already.
        r#"Tap(key: KeyZ, with: [ControlLeft])"#.into(),
        changes("1 override"),
        apply.into(),
        changes("No overrides"),
        SAVE.into(),
        unsaved(0),
        r#"Tap(key: KeyZ, with: [ControlLeft])"#.into(),
        changes("1 override"),
        x_is("0.25"),
        r#"Tap(key: KeyY, with: [ControlLeft])"#.into(),
        changes("No overrides"),
        unsaved(0),
        row("GraphCube"),
        x_is("0.25"),
        row("GraphCube 2"),
        x_is("0.25"),
        changes("No overrides"),
    ]);
    run(&dir, &steps.iter().map(String::as_str).collect::<Vec<_>>());
    let new = old.replace("scale: (0.4, 0.4, 0.4)", "scale: (0.25, 0.4, 0.4)");
    assert_eq!(content(&dir, CUBE), new);
    assert_eq!(count(&dir, "prefab: \"prefabs/graph_cube.prefab\""), 3);
    assert_eq!(count(&dir, "Set("), 0);

    // All at once, saved with the scene; and a prefab that is closed without a save.
    let height = [
        r#"Click(widget: "dock/hierarchy/entities/GraphCube 2")"#,
        r#"Click(widget: "dock/inspector/Transform/Scale/y")"#,
        r#"Tap(key: KeyA, with: [ControlLeft])"#,
        r#"Type("0.75")"#,
        r#"Tap(key: Enter)"#,
        r#"Click(widget: "dock/inspector/Instance/apply all")"#,
        r#"AssertWidget(widget: "dock/inspector/Instance/apply all", exists: false)"#,
    ];
    let before = content(&dir, CUBE);
    let closed = [
        SAVE,
        r#"Click(widget: "dock/tabs/viewport:1/close")"#,
        r#"Click(widget: "Save Changes?/Discard")"#,
        r#"AssertWidget(widget: "dock/inspector/Instance/changes", text: "1 override")"#,
    ];
    run(&dir, &[&height[..], &closed].concat());
    assert_eq!(content(&dir, CUBE), before);
    assert_eq!(count(&dir, "0.75"), 1);
    let all = [
        r#"Click(widget: "dock/hierarchy/entities/GraphCube 2")"#,
        height[5],
        r#"Click(widget: "status/unsaved")"#,
        r#"Click(widget: "status/unsaved/Save All")"#,
        r#"AssertWidget(widget: "status/unsaved", exists: false)"#,
        r#"AssertWidget(widget: "dock/inspector/Instance/changes", text: "No overrides")"#,
    ];
    run(&dir, &all);
    assert!(content(&dir, CUBE).contains("0.75"));
    assert_eq!(count(&dir, "Set("), 0);
}

/// What was applied to the first prefab still waits when the second one is saved.
#[test]
fn a_save_of_an_applied_change_is_of_the_prefab_that_the_instance_has_now() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("prefab-apply-relinked", &[CUBE]);
    let other = "prefabs/other_cube.prefab";
    let old = content(&dir, CUBE);
    std::fs::write(dir.join("content").join(other), &old).expect("writable");
    let apply = r#"Click(widget: "dock/inspector/Instance/Transform | Scale/apply")"#;
    let steps = [
        &ADD_THE_CUBE[..],
        &[
            r#"Click(widget: "dock/inspector/Transform/Scale/x")"#,
            r#"Tap(key: KeyA, with: [ControlLeft])"#,
            r#"Type("0.25")"#,
            r#"Tap(key: Enter)"#,
            r#"Click(widget: "dock/inspector/Instance/changes")"#,
            apply,
            r#"Click(widget: "dock/inspector/Instance/Prefab")"#,
            r#"Click(widget: "dock/inspector/Instance/Prefab/prefabs|other_cube.prefab")"#,
            apply,
            r#"AssertWidget(widget: "status/unsaved", text: "3 unsaved")"#,
            r#"Click(widget: "dock/inspector/Instance/applied/Save other_cube")"#,
            r#"AssertWidget(widget: "dock/inspector/Instance/changes", text: "No overrides")"#,
            r#"AssertWidget(widget: "status/unsaved", text: "2 unsaved")"#,
        ],
    ];
    run(&dir, &steps.concat());
    assert_eq!(content(&dir, CUBE), old);
    let new = old.replace("scale: (0.4, 0.4, 0.4)", "scale: (0.25, 0.4, 0.4)");
    assert_eq!(content(&dir, other), new);
}
