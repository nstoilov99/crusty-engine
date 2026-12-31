//! The table editor, end to end on the built editor, in a small project of its own.
//!
//! Needs a Vulkan device, like `headless.rs`.
#![cfg(feature = "editor")]

mod common;

use common::project::{content, project, run};
use common::vulkan_support;
use std::path::Path;

const TABLE: &str = "data/abilities.table";
const OPEN: [&str; 4] = [
    r#"Click(widget: "dock/assets/search")"#,
    r#"Type("abilities")"#,
    r#"DoubleClick(widget: "dock/assets/items/data|abilities.table")"#,
    r#"Click(widget: "dock/table:data|abilities.table/all fields")"#,
];
const SAVE: &str = r#"Tap(key: KeyS, with: [ControlLeft])"#;
const UNDO: &str = r#"Tap(key: KeyZ, with: [ControlLeft])"#;
/// The next letter goes into this cell.
const MARK: &str = r#"Click(widget: "dock/table:data|abilities.table/rows/heal/mana_cost")"#;

fn mana(value: &str) -> String {
    let cell = "dock/table:data|abilities.table/rows/heal/mana_cost";
    format!("AssertWidget(widget: \"{cell}\", value: \"{value}\")")
}

/// A file with other mana for the heal, beside the project's content.
fn other_table(project: &Path, name: &str, mana: &str) {
    let text = content(project, TABLE);
    assert!(text.contains("mana_cost: 35.0"));
    let text = text.replace("mana_cost: 35.0", &format!("mana_cost: {mana}"));
    std::fs::write(project.join(name), text).expect("writable");
}

fn is_saved(project: &Path, mana: &str) -> bool {
    content(project, TABLE).contains(&format!("mana_cost: {mana},"))
}

#[test]
fn a_save_takes_what_is_typed_and_refuses_what_is_no_value() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("table-save", &[TABLE]);
    run(&dir, &[&OPEN[..], &[MARK, r#"Type("90")"#, SAVE]].concat());
    assert!(is_saved(&dir, "90.0"));

    let refused = r#"AssertWidget(widget: "Could Not Save/OK")"#;
    let steps = [MARK, r#"Type("many")"#, SAVE, refused];
    run(&dir, &[&OPEN[..], &steps].concat());
    assert!(is_saved(&dir, "90.0"));
}

#[test]
fn undo_goes_to_the_table_and_a_closed_tab_asks_first() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("table-undo", &[TABLE]);
    let (new, old) = (mana("90.0"), mana("35.0"));
    let edit = [MARK, r#"Type("90")"#, r#"Tap(key: Enter)"#, &new];
    let undone = [UNDO, &old, SAVE];
    run(&dir, &[&OPEN[..], &edit, &undone].concat());
    assert!(is_saved(&dir, "35.0"));

    let close = r#"Click(widget: "dock/tabs/table:data|abilities.table/close")"#;
    let answer = r#"Click(widget: "Unsaved Table/Save")"#;
    run(&dir, &[&OPEN[..], &edit, &[close, answer]].concat());
    assert!(is_saved(&dir, "90.0"));
}

/// Another program saves the file while it is open: first when nothing is lost by taking
/// it, then over unsaved work.
#[test]
fn a_table_that_changes_on_disk_is_never_taken_over_unsaved_work() {
    if vulkan_support().is_none() {
        return;
    }
    let dir = project("table-disk", &[TABLE]);
    other_table(&dir, "one", "50.0");
    other_table(&dir, "two", "60.0");
    let replace = |with| format!(r#"Replace(file: "content/{TABLE}", with: "{with}")"#);
    let (one, two) = (replace("one"), replace("two"));
    let (first, mine, second) = (mana("50.0"), mana("90.0"), mana("60.0"));
    let steps = [
        &one,
        &first,
        MARK,
        r#"Type("90")"#,
        r#"Tap(key: Enter)"#,
        &two,
        &mine,
        // Until the user has said which one is right.
        SAVE,
        r#"Click(widget: "Could Not Save/OK")"#,
        r#"Click(widget: "dock/table:data|abilities.table/Reload")"#,
        &second,
        // What was here comes back.
        r#"Click(widget: "menu/Edit")"#,
        r#"Click(widget: "menu/Edit/Undo")"#,
        &mine,
        SAVE,
    ];
    run(&dir, &[&OPEN[..], &steps].concat());
    assert!(is_saved(&dir, "90.0"));
}
