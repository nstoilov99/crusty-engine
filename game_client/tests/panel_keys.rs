//! Keys go to the panel that was clicked last, and to no other. Each of
//! these used to act on the asset browser and the scene together.
//!
//! Needs a Vulkan device, like `headless.rs`.
#![cfg(feature = "editor")]

mod common;

use common::project::{project, run};
use common::vulkan_support;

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
            CLICK_THE_ASSET,
            CLICK_THE_DUCK,
            r#"Tap(key: KeyD, with: [ControlLeft])"#,
            // One copy: two would share a name.
            r#"AssertWidget(widget: "dock/hierarchy/entities/Duck (Copy)")"#,
            "AssertNamed",
            r#"Tap(key: Delete)"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Duck", exists: false)"#,
            r#"AssertWidget(widget: "dock/assets/Delete Asset/Cancel", exists: false)"#,
            r#"Click(widget: "dock/hierarchy/entities/Sun")"#,
            CLICK_THE_ASSET,
            r#"Tap(key: Delete)"#,
            r#"AssertWidget(widget: "dock/assets/Delete Asset/Cancel")"#,
            r#"AssertWidget(widget: "dock/hierarchy/entities/Sun")"#,
        ],
    );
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

const HIDE_THE_PANEL: &str = r#"Tap(key: Space, with: [ControlLeft])"#;

/// Docked somewhere else, and with the Console moved to the scene's tabs,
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
            r#"Drag(from: Widget("dock/tabs/console"), to: Widget("dock/tabs/viewport:0"))"#,
            r#"Drag(from: Widget("dock/tabs/profiler"), to: Widget("dock/tabs/hierarchy"))"#,
            r#"Drag(from: Widget("dock/tabs/assets"), to: Widget("dock/tabs/profiler"))"#,
            CLICK_THE_ASSET,
            r#"AssertWidget(widget: "dock/tabs/assets", checked: true)"#,
            HIDE_THE_PANEL,
            r#"AssertWidget(widget: "dock/tabs/assets", exists: false)"#,
            r#"AssertWidget(widget: "dock/tabs/viewport:0")"#,
            "AssertNamed",
            HIDE_THE_PANEL,
            r#"AssertWidget(widget: "dock/tabs/assets", checked: true)"#,
            "AssertNamed",
        ],
    );
}

/// With its last tab beside the scene there is no bottom panel, and the key
/// opens the other two, not a second Console.
#[test]
fn showing_the_bottom_panel_makes_no_second_tab() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("keys-one-console", &[]);
    run(
        &dir,
        &[
            r#"Drag(from: Widget("dock/tabs/console"), to: Widget("dock/tabs/viewport:0"))"#,
            r#"Click(widget: "dock/tabs/assets/close")"#,
            r#"Click(widget: "dock/tabs/profiler")"#,
            r#"Click(widget: "dock/tabs/profiler/close")"#,
            r#"AssertWidget(widget: "dock/tabs/profiler", exists: false)"#,
            HIDE_THE_PANEL,
            r#"AssertWidget(widget: "dock/tabs/assets")"#,
            r#"AssertWidget(widget: "dock/tabs/profiler")"#,
            r#"AssertWidget(widget: "dock/tabs/console")"#,
            // Two Consoles would share a name.
            "AssertNamed",
        ],
    );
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

/// A cook is filed under the scene file's hash, so it must not be of edits
/// the file does not have.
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
            &format!("AssertWidget(widget: {cook:?})"),
            CLICK_THE_DUCK,
            r#"Tap(key: KeyD, with: [ControlLeft])"#,
            r#"Tap(key: Escape)"#,
            r#"AssertWidget(widget: "dock/inspector/Scene/Gravity/Change…")"#,
            &format!("AssertWidget(widget: {cook:?}, exists: false)"),
        ],
    );
}
