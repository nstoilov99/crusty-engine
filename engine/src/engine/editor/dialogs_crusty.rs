//! Crusty-gui modal dialogs: the central [`DialogStack`], the model import
//! dialog, the Save Scene As dialog and the file-drop overlay. Reads state
//! from `dialogs/mod.rs`, `import_dialog.rs` and `game_client/src/app.rs`.

use std::collections::HashMap;
use std::path::Path;

use super::command_palette::EditorAction;
use super::dialogs::{DialogButtons, DialogStack};
use super::icons::paint_icon;
use super::import_dialog::{ImportDialogAction, ImportDialogState};
use super::make_prefab::NewPrefab;
use super::path_field::{Browse, PathField};
use super::scene_tab::{SaveAsCommit, SaveAsConflict, SaveAsDialog};
use super::settings_rows::choice;
use crate::engine::assets::asset_source;
use crate::engine::assets::mesh_import::UpAxis;
use crusty_gui::context::Ui;
use crusty_gui::input::Key;
use crusty_gui::math::{Pos2, Rect, Rounding, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::widgets::{
    Button, ButtonBar, Checkbox, DragValue, FormRow, Label, Note, ReadSlot, TextEdit, Window,
};

/// Between two rows of a dialog.
const ROW_GAP: f32 = 4.0;
/// Of the icon beside a question.
const WARNING_SIZE: f32 = 24.0;
/// Of the buttons for the usual scales.
const SCALE_W: f32 = 36.0;

/// It can be closed with its cross, too, if it has [`Window::open`].
pub(super) fn dialog_window<'a>(title: &str, width: f32) -> Window<'a> {
    Window::new(title)
        .modal(true)
        .resizable(false)
        .collapsible(false)
        .anchor_center(true)
        .default_size(Vec2::new(width, 120.0))
        .padding(Vec2::splat(16.0))
        .auto_size(true)
}

pub(super) fn message_lines(ui: &mut Ui, message: &str) {
    for line in message.split('\n') {
        if line.is_empty() {
            ui.add_space(6.0);
        } else {
            Label::new(line).show(ui);
        }
    }
}

/// Show the top dialog of the stack as a centered modal. Clicking a button
/// pops the dialog and returns its bound actions.
pub fn dialog_stack_panel(ui: &mut Ui, stack: &mut DialogStack) -> Vec<EditorAction> {
    let Some(dialog) = stack.top().cloned() else {
        return Vec::new();
    };

    let mut close = false;
    let mut actions = Vec::new();
    let mut clicked = |action: &Option<EditorAction>| {
        if let Some(action) = action.clone() {
            actions.push(action);
        }
        close = true;
    };

    // Its lines are files with what happened to them.
    let is_list = matches!(dialog.buttons, DialogButtons::RestoreDeleteLater);
    let width = if is_list { 460.0 } else { 360.0 };
    let mut open = true;
    let window = dialog_window(&dialog.title, width).open(&mut open);
    window.show(ui, |ui| {
        message_lines(ui, &dialog.message);
        ui.add_space(12.0);
        let actions = &dialog.actions;
        // In the order in which a bar counts them: first the one at the left.
        let (bar, gives) = match dialog.buttons {
            DialogButtons::Ok => (
                ButtonBar::new().right(Button::new("OK").primary()),
                vec![&actions.primary],
            ),
            DialogButtons::Does(what) => (
                ButtonBar::new()
                    .right(Button::new("Cancel"))
                    .right(Button::new(what).primary()),
                vec![&actions.cancel, &actions.primary],
            ),
            DialogButtons::SaveDiscardCancel => (
                ButtonBar::new()
                    .left(Button::new("Discard").danger_outline())
                    .right(Button::new("Cancel"))
                    .right(Button::new("Save").primary()),
                vec![&actions.secondary, &actions.cancel, &actions.primary],
            ),
            DialogButtons::RestoreDeleteLater => (
                ButtonBar::new()
                    .left(Button::new("Delete Copies").danger_outline())
                    .right(Button::new("Later"))
                    .right(Button::new("Restore").primary()),
                vec![&actions.secondary, &actions.cancel, &actions.primary],
            ),
        };
        if let Some(at) = bar.show(ui) {
            clicked(gives[at]);
        }
    });
    if !open {
        clicked(match dialog.buttons {
            DialogButtons::Ok => &dialog.actions.primary,
            _ => &dialog.actions.cancel,
        });
    }

    if close {
        stack.pop_top();
        // The button has the keys, and is not drawn again.
        ui.ctx_mut().clear_focus();
    }
    actions
}

/// A question before something that takes much away: its title, what happens, and what the red
/// button says. `None` while the user thinks about it.
pub(super) fn confirm_dialog(
    ui: &mut Ui,
    [title, message, does]: [&str; 3],
    icons: &HashMap<String, TextureId>,
) -> Option<bool> {
    let mut open = true;
    let mut answer = None;
    dialog_window(title, 380.0).open(&mut open).show(ui, |ui| {
        ui.horizontal(|ui| {
            if let Some(icon) = icons.get("warning") {
                let place = ui.allocate(Vec2::splat(WARNING_SIZE));
                let warning = super::theme::Palette::invariant_status().warning;
                paint_icon(ui, *icon, place.center(), WARNING_SIZE, warning);
                ui.add_space(4.0);
            }
            ui.vertical(|ui| message_lines(ui, message));
        });
        ui.add_space(12.0);
        let bar = ButtonBar::new().right(Button::new("Cancel"));
        let clicked = bar.right(Button::new(does).danger()).show(ui);
        answer = clicked.map(|at| at == 1);
    });
    let answer = answer.or((!open).then_some(false));
    if answer.is_some() {
        // The button has the keys, and is not drawn again.
        ui.ctx_mut().clear_focus();
        ui.ctx_mut().input.consume_keys_and_presses();
    }
    answer
}

/// What the name in a [`name_dialog`] is good for.
pub(super) enum NameState {
    Free,
    /// So is this one, and the path that it gives shows where it goes.
    Goes(String),
    /// Not a name yet; nothing to say about it.
    Incomplete,
    /// It cannot be had, for the reason to show.
    Blocked(String),
    /// Something else has it, and the question to show asks to replace that.
    Taken(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NameAnswer {
    Save,
    Replace,
    Cancel,
}

/// Ask for the name to save something under. One that is taken needs a click
/// on Replace: Enter, which the user may still be pressing from the first try,
/// does not give it. `does` is what the button says. `field` is the name in `dialog` and whether the dialog
/// has just opened. The name keeps the keyboard, since the dialog can stay open
/// after an answer: who closes it calls [`Context::clear_focus`].
///
/// [`Context::clear_focus`]: crusty_gui::context::Context::clear_focus
pub(super) fn name_dialog<D>(
    ui: &mut Ui,
    texts: [&str; 3],
    dialog: &mut D,
    field: impl FnOnce(&mut D) -> (&mut String, &mut bool),
    state: impl FnOnce(&D) -> NameState,
) -> Option<NameAnswer> {
    file_dialog(ui, texts, None, dialog, field, state)
}

/// [`name_dialog`] for a file of the computer, which can also be looked for.
pub(super) fn file_dialog<D>(
    ui: &mut Ui,
    [title, does, prompt]: [&str; 3],
    browse: Option<Browse<'_>>,
    dialog: &mut D,
    field: impl FnOnce(&mut D) -> (&mut String, &mut bool),
    state: impl FnOnce(&D) -> NameState,
) -> Option<NameAnswer> {
    let mut answer = None;
    let mut open = true;
    dialog_window(title, 360.0).open(&mut open).show(ui, |ui| {
        let dim = ui.style().palette.text_secondary;
        Label::new(prompt).color(dim).show(ui);
        ui.name_next("name");
        let (name, just_opened) = field(dialog);
        let just_opened = std::mem::take(just_opened);
        let out = match browse {
            Some(browse) => PathField::new(title, name, browse)
                .relative_to(Path::new("."))
                .alone(just_opened)
                .show(ui),
            None => TextEdit::new(name)
                .width(ui.available_size().x)
                .keep_focus_on_submit(true)
                .request_focus(just_opened)
                .show_full(ui),
        };
        // Also when the name does not have the focus.
        if out.cancelled || ui.ctx().input.key_pressed(Key::Escape) {
            answer = Some(NameAnswer::Cancel);
        }
        let state = state(dialog);
        let free = matches!(state, NameState::Free | NameState::Goes(_));
        if out.submitted && free {
            answer = Some(NameAnswer::Save);
        }
        if let NameState::Blocked(text) | NameState::Taken(text) = &state {
            ui.add_space(4.0);
            Note::new(text).warning().show(ui);
        }
        if let NameState::Goes(path) = &state {
            ui.add_space(4.0);
            Label::new(path).color(dim).show(ui);
        }
        ui.add_space(12.0);
        let (button, gives) = match state {
            NameState::Taken(_) => (Button::new("Replace").danger(), NameAnswer::Replace),
            _ => {
                let save = Button::new(does).primary().enabled(free);
                (save, NameAnswer::Save)
            }
        };
        let bar = ButtonBar::new().right(Button::new("Cancel")).right(button);
        match bar.show(ui) {
            Some(0) => answer = Some(NameAnswer::Cancel),
            Some(_) => answer = Some(gives),
            None => {}
        }
    });
    answer.or((!open).then_some(NameAnswer::Cancel))
}

/// Save Scene As: filename entry. Sets `dlg.commit` on Save, Replace or Enter;
/// returns true when the dialog should close without saving (Cancel/Escape).
pub fn save_as_dialog_panel(ui: &mut Ui, dlg: &mut SaveAsDialog) -> bool {
    let answer = name_dialog(
        ui,
        ["Save Scene As", "Save", "Name"],
        dlg,
        |dlg| (&mut dlg.filename, &mut dlg.just_opened),
        |dlg| match (dlg.relative_path(), dlg.conflict()) {
            (None, _) => NameState::Incomplete,
            (Some(path), None) => NameState::Goes(format!("content/{path}")),
            (Some(path), Some(SaveAsConflict::Exists)) => {
                NameState::Taken(format!("content/{path} already exists. Replace it?"))
            }
            (Some(path), Some(SaveAsConflict::OpenInAnotherTab)) => NameState::Blocked(format!(
                "content/{path} is open in another tab. Choose another name."
            )),
        },
    );
    match answer {
        Some(NameAnswer::Save) => dlg.commit = Some(SaveAsCommit::Save),
        Some(NameAnswer::Replace) => dlg.commit = Some(SaveAsCommit::Replace),
        Some(NameAnswer::Cancel) => return true,
        None => {}
    }
    false
}

/// Create Prefab: its filename. Sets `dialog.commit` on Create or Enter; returns true when it
/// should close without a prefab.
pub fn new_prefab_panel(ui: &mut Ui, dialog: &mut NewPrefab) -> bool {
    let answer = name_dialog(
        ui,
        [dialog.title(), "Create", "Name"],
        dialog,
        |dialog| (&mut dialog.filename, &mut dialog.just_opened),
        |dialog| match dialog.path() {
            None => NameState::Incomplete,
            Some(path) => match dialog.taken {
                Some(why) => NameState::Blocked(format!("content/{path} {why}.")),
                None => NameState::Goes(format!("content/{path}")),
            },
        },
    );
    dialog.commit = answer.is_some_and(|answer| answer != NameAnswer::Cancel);
    answer == Some(NameAnswer::Cancel)
}

/// Import a model: what is in the file, how to read it, and where it goes.
pub fn import_dialog_panel(ui: &mut Ui, state: &mut ImportDialogState) -> ImportDialogAction {
    let title = match state.source_files.len() {
        0 | 1 => format!("Import {}", state.current_file_name()),
        count => format!(
            "Import {} ({} of {count})",
            state.current_file_name(),
            state.current_file_index + 1,
        ),
    };
    let mut open = true;
    let mut action = ImportDialogAction::None;
    // The title names the file; the window is `Import Model` whichever.
    ui.name_next("Import Model");
    dialog_window(&title, 440.0).open(&mut open).show(ui, |ui| {
        let dim = ui.style().palette.text_secondary;
        Label::new(state.contents()).color(dim).show(ui);
        ui.add_space(8.0);
        let row = |label, help| {
            let row = FormRow::new(label).help(help).label_width(130.0);
            row.no_reset()
        };
        let settings = &mut state.settings;
        let has_clips = state.preview.as_ref();
        let has_clips = has_clips.is_some_and(|preview| preview.animation_count > 0);
        if has_clips {
            let help = "Only the clips: for a file of clips whose model the project has already";
            row("Animations only", help).show(ui, |ui| {
                Checkbox::new(&mut settings.animation_only, "").show(ui);
            });
            ui.add_space(ROW_GAP);
        }
        let help = "A file in centimetres needs 0.01 to have its real size in metres";
        row("Scale", help).show(ui, |ui| {
            let width = ui.available_size().x;
            DragValue::new(&mut settings.scale)
                .speed(0.01)
                .range(0.001..=1000.0)
                .range_line(false)
                .decimals(3)
                .min_decimals(0)
                .unit("x")
                .width(width - 2.0 * (SCALE_W + 6.0))
                .show(ui);
            for (label, scale) in [("m", 1.0), ("cm", 0.01)] {
                let tip = format!("The file is in {label}: scale {scale}");
                let size = Vec2::new(SCALE_W, ui.style().metrics.control_height);
                let button = Button::new(label).tooltip(tip).exact_size(size);
                if button.toggled(settings.scale == scale).show(ui).clicked {
                    settings.scale = scale;
                }
            }
        });
        ui.add_space(ROW_GAP);
        let help = "What is up in the file. The wrong one leaves the model on its back";
        row("Up axis", help).show(ui, |ui| {
            let axes = [UpAxis::YUp, UpAxis::ZUp];
            choice(
                ui,
                "import up axis",
                &mut settings.up_axis,
                &axes,
                |axis| match axis {
                    UpAxis::YUp => "Y",
                    UpAxis::ZUp => "Z",
                },
            );
        });
        ui.add_space(ROW_GAP);
        if !settings.animation_only {
            let checks = [
                (
                    "Materials",
                    "Also the colours and the textures of the file",
                    &mut settings.import_materials,
                ),
                (
                    "Tangents",
                    "Needed for normal maps",
                    &mut settings.generate_tangents,
                ),
                (
                    "Flip textures",
                    "Turns textures upside down, for files that have them the other way",
                    &mut settings.flip_uvs,
                ),
            ];
            for (label, help, value) in checks {
                row(label, help).show(ui, |ui| Checkbox::new(value, "").show(ui));
                ui.add_space(ROW_GAP);
            }
            if has_clips {
                row("Animations", "Each clip is an asset of its own").show(ui, |ui| {
                    Checkbox::new(&mut settings.import_animations, "").show(ui);
                });
                ui.add_space(ROW_GAP);
            }
        }

        let path = state.target_folder.join(state.current_file_name());
        let path = path.to_string_lossy().replace('\\', "/");
        row("Goes to", "The folder that the Assets panel shows").show(ui, |ui| {
            let whole = format!("content/{path}");
            ReadSlot::new(&whole).cut(Elide::Start).show(ui);
        });
        if asset_source::exists(&path) {
            ui.add_space(ROW_GAP);
            let text = "This file is there already, and will be replaced.";
            Note::new(text).warning().show(ui);
        }
        ui.add_space(12.0);
        let bar = ButtonBar::new()
            .right(Button::new("Cancel"))
            .right(Button::new("Import").primary());
        match bar.show(ui) {
            Some(0) => action = ImportDialogAction::Cancel,
            Some(_) => action = ImportDialogAction::Import,
            None => {}
        }
    });
    match open {
        true => action,
        false => ImportDialogAction::Cancel,
    }
}

/// Full-screen tint + border + hint while external files hover the window.
pub fn file_drop_overlay(ui: &mut Ui, screen: Rect) {
    let palette = ui.style().palette;
    let mut p = ui.overlay_painter();
    // A 12% wash over the whole editor: it has to read as "drop here", not as
    // a curtain drawn across the window.
    p.rect_filled_translucent(
        screen,
        Rounding::ZERO,
        palette.accent_active.with_alpha(0.12),
    );
    p.rect_stroke(
        screen.shrink(4.0),
        Rounding::same(8.0),
        3.0,
        palette.accent_active,
    );
    let text = "Drop files to import them into the open folder";
    let size = p.measure_text(text, 24.0, None);
    p.text(
        Pos2::new(
            screen.center().x - size.x * 0.5,
            screen.center().y - size.y * 0.5,
        ),
        text,
        24.0,
        palette.text,
        None,
    );
}
