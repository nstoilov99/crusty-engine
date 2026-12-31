//! Crusty-gui modal dialogs: the central [`DialogStack`], the model import
//! dialog, the Save Scene As dialog and the file-drop overlay. Reads state
//! from `dialogs/mod.rs`, `import_dialog.rs` and `game_client/src/app.rs`.

use std::collections::HashMap;
use std::path::Path;

use super::command_palette::EditorAction;
use super::dialogs::{DialogButtons, DialogStack};
use super::icons::paint_icon;
use super::import_dialog::{FileUnit, ImportDialogAction, ImportDialogState, ImportWhat};
use super::make_prefab::NewPrefab;
use super::path_field::{Browse, PathField};
use super::scene_tab::{SaveAsCommit, SaveAsConflict, SaveAsDialog};
use super::settings_rows::{below, choice};
use crate::engine::assets::asset_source;
use crate::engine::assets::mesh_import::UpAxis;
use crusty_gui::context::Ui;
use crusty_gui::input::Key;
use crusty_gui::math::{Pos2, Rect, Rounding, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::widgets::{
    format_number, Button, ButtonBar, Checkbox, DragValue, FormRow, Label, Note, TextEdit, Window,
};

/// Between two rows of a dialog.
const ROW_GAP: f32 = 4.0;
/// Of the icon beside a question.
const WARNING_SIZE: f32 = 24.0;
/// Of the labels of the import dialog.
const IMPORT_LABEL_W: f32 = 130.0;
const SAVE_LABEL_W: f32 = 70.0;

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
    texts: [&str; 3],
    browse: Option<Browse<'_>>,
    dialog: &mut D,
    field: impl FnOnce(&mut D) -> (&mut String, &mut bool),
    state: impl FnOnce(&D) -> NameState,
) -> Option<NameAnswer> {
    question_with_name(ui, texts, browse, dialog, None, field, state)
}

/// Draws the rows above the name.
type Above<'a, D> = &'a mut dyn FnMut(&mut Ui, &mut D);

/// With rows `above` the name, all labels are at the left of their fields. A field that is
/// alone has its label above it.
fn question_with_name<D>(
    ui: &mut Ui,
    [title, does, prompt]: [&str; 3],
    browse: Option<Browse<'_>>,
    dialog: &mut D,
    above: Option<Above<'_, D>>,
    field: impl FnOnce(&mut D) -> (&mut String, &mut bool),
    state: impl FnOnce(&D) -> NameState,
) -> Option<NameAnswer> {
    let mut answer = None;
    let mut open = true;
    let (width, label_w) = match above {
        Some(_) => (400.0, SAVE_LABEL_W),
        None => (360.0, 0.0),
    };
    dialog_window(title, width).open(&mut open).show(ui, |ui| {
        let dim = ui.style().palette.text_secondary;
        let is_alone = above.is_none();
        if let Some(above) = above {
            above(ui, dialog);
        }
        let (name, just_opened) = field(dialog);
        let just_opened = std::mem::take(just_opened);
        let mut edit = |ui: &mut Ui| match browse {
            Some(browse) => PathField::new(title, &mut *name, browse)
                .relative_to(Path::new("."))
                .alone(just_opened)
                .show(ui),
            None => TextEdit::new(&mut *name)
                .width(ui.available_size().x)
                .keep_focus_on_submit(true)
                .request_focus(just_opened)
                .show_full(ui),
        };
        let out = if is_alone {
            Label::new(prompt).color(dim).show(ui);
            ui.name_next("name");
            edit(ui)
        } else {
            save_row(prompt).name("name").show(ui, &mut edit).inner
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
        if let NameState::Blocked(_) | NameState::Taken(_) = &state {
            let style = ui.style();
            ui.painter().warning_edge(out.response.rect, &style);
        }
        ui.add_space(4.0);
        below(ui, label_w, f32::MAX, |ui| match &state {
            NameState::Blocked(text) | NameState::Taken(text) => {
                Note::new(text).warning().show(ui);
            }
            NameState::Goes(path) => {
                Label::new(path).color(dim).show(ui);
            }
            NameState::Free | NameState::Incomplete => {}
        });
        ui.add_space(4.0);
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

/// A row of a dialog that saves something.
fn save_row(label: &str) -> FormRow<'_> {
    FormRow::new(label).label_width(SAVE_LABEL_W).no_reset()
}

/// The field for a folder below the content folder.
fn content_folder(ui: &mut Ui, id: &str, folder: &mut String) {
    PathField::new(id, folder, Browse::Folder)
        .relative_to(&asset_source::resolve(""))
        .show(ui);
}

/// Save Scene As: folder and filename entry. Sets `dlg.commit` on Save, Replace or Enter;
/// returns true when the dialog should close without saving (Cancel/Escape).
pub fn save_as_dialog_panel(ui: &mut Ui, dlg: &mut SaveAsDialog) -> bool {
    let mut above = |ui: &mut Ui, dlg: &mut SaveAsDialog| {
        let why = dlg.folder_problem();
        let row = save_row("Folder").name("folder").warning(why);
        row.show(ui, |ui| {
            content_folder(ui, "folder of a scene", &mut dlg.folder);
        });
        ui.add_space(ROW_GAP);
    };
    let answer = question_with_name(
        ui,
        ["Save Scene As", "Save", "Name"],
        None,
        dlg,
        Some(&mut above),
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
            let row = FormRow::new(label).help(help);
            let row = row.label_width(IMPORT_LABEL_W);
            row.no_reset()
        };
        let preview = state.preview.as_ref();
        let has_clips = preview.is_some_and(|preview| preview.animation_count > 0);
        if has_clips {
            let help = "Take only the animations if the project has the model already";
            row("Import", help).show(ui, |ui| {
                let mut what = state.what();
                choice(
                    ui,
                    "import what",
                    &mut what,
                    &ImportWhat::ALL,
                    ImportWhat::label,
                );
                state.set_what(what);
            });
            ui.add_space(ROW_GAP);
        }
        let help = "The unit that it was made in. The game counts in metres";
        row("The file is in", help).show(ui, |ui| {
            let before = state.unit();
            let mut unit = before;
            choice(
                ui,
                "import unit",
                &mut unit,
                &FileUnit::ALL,
                FileUnit::label,
            );
            if unit != before {
                state.set_unit(unit);
            }
        });
        ui.add_space(ROW_GAP);
        if state.unit() == FileUnit::Custom {
            row("Scale", "So many metres is 1 of the file").show(ui, |ui| {
                let width = ui.available_size().x;
                DragValue::new(&mut state.settings.scale)
                    .speed(0.01)
                    .range(0.001..=1000.0)
                    .range_line(false)
                    .unit("m")
                    .width(width)
                    .show(ui);
            });
            ui.add_space(ROW_GAP);
        }
        let help = "The wrong one leaves the model on its back";
        row("Up in the file", help).show(ui, |ui| {
            let axes = [UpAxis::YUp, UpAxis::ZUp];
            let up = &mut state.settings.up_axis;
            choice(ui, "import up axis", up, &axes, |axis| match axis {
                UpAxis::YUp => "Y",
                UpAxis::ZUp => "Z",
            });
        });
        ui.add_space(ROW_GAP);
        if let Some(height) = state.height() {
            let height = format!("{} m high in the game", format_number(height, 2, 2));
            below(ui, IMPORT_LABEL_W, f32::MAX, |ui| {
                Note::new(&height).show(ui)
            });
            if let Some((why, unit)) = state.other_unit() {
                let does = format!("Use {}", unit.label());
                let uses = below(ui, IMPORT_LABEL_W, f32::MAX, |ui| {
                    let note = Note::new(why).warning().button(Some(&does));
                    ui.named("height", |ui| note.show(ui))
                });
                if uses {
                    state.set_unit(unit);
                }
            }
        }
        let settings = &mut state.settings;
        if !settings.animation_only {
            let checks = [
                (
                    "Import materials",
                    "Also the colours and the textures of the file",
                    &mut settings.import_materials,
                ),
                (
                    "Compute tangents",
                    "Normal maps, which give a surface fine bumps, need them",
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
        }

        let why = "It has to be a folder in the content folder.";
        let folder = row("Folder", "Below the content folder").name("folder");
        let folder = folder.warning(state.target().is_none().then_some(why));
        folder.show(ui, |ui| {
            content_folder(ui, "folder of an import", &mut state.target_folder);
        });
        ui.add_space(ROW_GAP);
        let target = state.target();
        let is_there = target.as_deref().is_some_and(asset_source::exists);
        if let Some(path) = &target {
            below(ui, IMPORT_LABEL_W, f32::MAX, |ui| {
                Note::new(&format!("content/{path}")).show(ui);
                if is_there {
                    ui.add_space(ROW_GAP);
                    let text = "A file with this name exists. Importing replaces it.";
                    ui.named("folder", |ui| Note::new(text).warning().show(ui));
                }
            });
        }
        ui.add_space(4.0);
        let why = target
            .is_none()
            .then_some("Choose a folder in the content folder");
        let imports = match is_there {
            true => Button::new("Replace File").danger(),
            false => Button::new("Import").primary(),
        };
        let imports = imports.blocked(why);
        let bar = ButtonBar::new().right(Button::new("Cancel")).right(imports);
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
