//! Keys go to the panel that was clicked last, and to no other. Each of
//! these used to act on the asset browser and the scene together.
//!
//! Needs a Vulkan device, like `headless.rs`.
#![cfg(feature = "editor")]

mod common;

use common::project::{project, run};
use common::vulkan_support;

const SHOW_ASSETS: &str = r#"Click(widget: "status/Assets")"#;
/// It opens over the Hierarchy; beside the Console, both can be seen.
const PLACE_ASSETS: &str =
    r#"Drag(from: Widget("dock/tabs/assets"), to: Widget("dock/tabs/console"))"#;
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
            SHOW_ASSETS,
            PLACE_ASSETS,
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
            SHOW_ASSETS,
            PLACE_ASSETS,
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
