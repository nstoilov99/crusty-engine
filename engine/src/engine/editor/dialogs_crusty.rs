//! Crusty-gui modal dialogs: the central [`DialogStack`], the model import
//! dialog, the Save Scene As dialog and the file-drop overlay. Reads state
//! from `dialogs/mod.rs`, `import_dialog.rs` and `game_client/src/app.rs`.

use std::collections::HashMap;
use std::path::Path;

use super::asset_browser::{AssetBrowserPanel, AssetUses};
use super::command_palette::{CloseTarget, EditorAction};
use super::dialogs::SaveChoice;
use super::dialogs::{DialogButtons, DialogStack};
use super::icons::{own_colors, paint_icon};
use super::import_dialog::{ImportDialogAction, ImportDialogState};
use super::import_name::NameRow;
use super::import_settings::{ImportRows, ImportWhat};
use super::input_editors_crusty::Icons;
use super::make_prefab::NewPrefab;
use super::path_field::{content_folder, Browse, PathField};
use super::scene_tab::{SaveAsCommit, SaveAsConflict, SaveAsDialog};
use super::settings_rows::below;
use crate::engine::assets::asset_source;
use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::input::Key;
use crusty_gui::math::{Pos2, Rect, Rounding, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::widgets::{Button, ButtonBar, FormRow, Label, Note, TextEdit, Window};
use crusty_gui::widgets::{Checkbox, ScrollArea};

/// Of the icon beside a question.
const WARNING_SIZE: f32 = 16.0;
/// Of the labels of the import dialog.
const IMPORT_LABEL_W: f32 = 130.0;
const SAVE_LABEL_W: f32 = 70.0;

/// It can be closed with its cross, too, if it has [`Window::open`].
pub(super) fn dialog_window<'a>(title: &str, width: f32) -> Window<'a> {
    Window::new(title)
        .modal(true)
        .resizable(false)
        .collapsible(false)
        .anchor_dialog()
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

fn save_choices(ui: &mut Ui, choices: &mut [SaveChoice]) {
    const ROW: f32 = 28.0;
    let style = ui.style();
    ScrollArea::new(ROW * choices.len().min(9) as f32)
        .inset(0.0)
        .rows(ROW)
        .spacing(0.0)
        .show(ui, |ui| {
            for (index, choice) in choices.iter_mut().enumerate() {
                ui.row(ROW, |ui| {
                    ui.name_next(&format!("file {}", index + 1));
                    Checkbox::new(&mut choice.checked, "").show(ui);
                    ui.add_space(6.0);
                    let row = ui.allocate(Vec2::new(ui.available_size().x, ROW));
                    let id = ui.alloc_id(("save choice", index));
                    if ui.interact(id, row).clicked {
                        choice.checked = !choice.checked;
                    }
                    let width = row.width() * 0.43;
                    super::pick_list::name_text(
                        ui,
                        row.min.x,
                        row,
                        width,
                        &choice.name,
                        style.palette.text,
                    );
                    let path = if choice.path.is_empty() {
                        "Untitled"
                    } else {
                        &choice.path
                    };
                    let room = row.width() - width - 8.0;
                    let path = super::row_layout::cut_path(ui, path, style.fonts.body, room);
                    super::pick_list::line_text(
                        ui,
                        row.max.x - room,
                        row,
                        room,
                        &path,
                        style.palette.text_secondary,
                    );
                    if ui.contains_pointer(row) {
                        crusty_gui::widgets::show_tooltip_for(
                            ui,
                            row,
                            &format!("{}\n{}", choice.name, choice.path),
                        );
                    }
                });
            }
        });
}

fn unsaved_notice(choices: &[SaveChoice]) -> Option<String> {
    let mut skipped = choices.iter().filter(|row| !row.checked);
    let first = skipped.next()?;
    let what = match skipped.count() {
        0 => first.name.clone(),
        more => format!("{} files", more + 1),
    };
    Some(format!("{what} will close without saving"))
}

/// Show the top dialog of the stack as a centered modal. Clicking a button
/// pops the dialog and returns its bound actions.
pub fn dialog_stack_panel(ui: &mut Ui, stack: &mut DialogStack) -> Vec<EditorAction> {
    let Some(dialog) = stack.top_mut() else {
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
    let is_recovery = matches!(dialog.buttons, DialogButtons::RestoreDeleteLater);
    let width = if !dialog.choices.is_empty() || is_recovery {
        680.0
    } else {
        400.0
    };
    let mut open = true;
    let multiple = !dialog.choices.is_empty();
    if matches!(dialog.buttons, DialogButtons::SaveDiscardCancel) {
        ui.name_next("Save Changes?");
    }
    let window = dialog_window(&dialog.title, width).open(&mut open);
    window.show(ui, |ui| {
        if multiple {
            save_choices(ui, &mut dialog.choices);
        } else {
            message_lines(ui, &dialog.message);
        }
        if is_recovery {
            ui.add_space(8.0);
            Note::new("Deleting the copies loses those changes. This cannot be undone.").show(ui);
        }
        let skipped: Vec<_> = dialog
            .choices
            .iter()
            .filter(|row| !row.checked)
            .map(|row| row.file.clone())
            .collect();
        let count = dialog.choices.len() - skipped.len();
        if multiple {
            if let Some(message) = unsaved_notice(&dialog.choices) {
                ui.add_space(8.0);
                Label::new(message).show(ui);
            }
            dialog.actions.primary =
                Some(EditorAction::SaveAndClose(CloseTarget::AppExcept(skipped)));
        }
        ui.add_space(12.0);
        let actions = &dialog.actions;
        // In the order in which a bar counts them: first the one at the left.
        let (bar, gives) = match dialog.buttons {
            DialogButtons::Ok => (
                ButtonBar::new().right(Button::new("Close").name("OK").primary()),
                vec![&actions.primary],
            ),
            DialogButtons::Does(what) => (
                ButtonBar::new()
                    .right(Button::new("Cancel"))
                    .right(Button::new(what).danger()),
                vec![&actions.cancel, &actions.primary],
            ),
            DialogButtons::SaveDiscardCancel => (
                ButtonBar::new()
                    .left(
                        Button::new(if multiple { "Discard All" } else { "Discard" })
                            .name("Discard")
                            .danger_outline(),
                    )
                    .right(Button::new("Cancel"))
                    .right(
                        Button::new(if multiple {
                            format!("Save {count} of {}", dialog.choices.len())
                        } else {
                            "Save".to_string()
                        })
                        .blocked(
                            (multiple && count == 0)
                                .then_some("Choose a file to save or discard all changes"),
                        )
                        .name("Save")
                        .primary(),
                    ),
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
pub(super) fn confirm_dialog(ui: &mut Ui, texts: [&str; 3]) -> Option<bool> {
    confirm(ui, texts, None, |_| {})
}

/// [`confirm_dialog`] for what does not come back, with the sign of a warning and more below
/// its message.
pub(super) fn confirm_dialog_with(
    ui: &mut Ui,
    texts: [&str; 3],
    icons: &HashMap<String, TextureId>,
    more: impl FnOnce(&mut Ui),
) -> Option<bool> {
    confirm(ui, texts, Some(icons), more)
}

pub(super) fn confirm(
    ui: &mut Ui,
    [title, message, does]: [&str; 3],
    deletion: Option<&HashMap<String, TextureId>>,
    more: impl FnOnce(&mut Ui),
) -> Option<bool> {
    confirmation(
        ui,
        title,
        message,
        Button::new(does).danger(),
        deletion,
        more,
    )
}

/// A reversible switch can affect other settings without deleting anything.
pub(super) fn confirm_switch(ui: &mut Ui, [title, message, does]: [&str; 3]) -> Option<bool> {
    confirmation(
        ui,
        title,
        message,
        Button::new(does).danger_outline(),
        None,
        |_| {},
    )
}

fn confirmation(
    ui: &mut Ui,
    title: &str,
    message: &str,
    button: Button,
    deletion: Option<&HashMap<String, TextureId>>,
    more: impl FnOnce(&mut Ui),
) -> Option<bool> {
    let mut open = true;
    let mut answer = None;
    dialog_window(title, 400.0).open(&mut open).show(ui, |ui| {
        ui.horizontal(|ui| {
            if let Some(&icon) = deletion.and_then(|icons| icons.get("warning")) {
                let place = ui.allocate(Vec2::splat(WARNING_SIZE));
                let warning = own_colors(false);
                paint_icon(ui, icon, place.center(), WARNING_SIZE, warning);
                ui.add_space(4.0);
            }
            ui.vertical(|ui| message_lines(ui, message));
        });
        more(ui);
        if deletion.is_some() {
            ui.add_space(8.0);
            Note::new("This cannot be undone.").show(ui);
        }
        ui.add_space(12.0);
        let bar = ButtonBar::new().right(Button::new("Cancel"));
        let clicked = bar.right(button).show(ui);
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

/// A question before something that takes nothing away for good.
pub(super) fn question_dialog(ui: &mut Ui, [title, message, does]: [&str; 3]) -> Option<bool> {
    let mut open = true;
    let mut answer = None;
    dialog_window(title, 400.0).open(&mut open).show(ui, |ui| {
        message_lines(ui, message);
        ui.add_space(12.0);
        let bar = ButtonBar::new().right(Button::new("Cancel"));
        let clicked = bar.right(Button::new(does).primary()).show(ui);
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
    /// Suggested name. A file or layout needs confirmation before overwriting it.
    Taken(String),
    /// A target that cannot safely be overwritten, such as a prefab.
    Suggest(String),
    SceneTaken(String, String),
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
    field: impl Fn(&mut D) -> (&mut String, &mut bool),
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
    field: impl Fn(&mut D) -> (&mut String, &mut bool),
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
    field: impl Fn(&mut D) -> (&mut String, &mut bool),
    state: impl FnOnce(&D) -> NameState,
) -> Option<NameAnswer> {
    let mut answer = None;
    let mut open = true;
    let replacing = Id::new("replace named item").with(title);
    let (name, first) = field(dialog);
    let pending = ui.ctx_mut().memory.data_remove::<String>(replacing);
    if let Some(item) = pending.filter(|item| !*first && item == name) {
        let file = browse.is_some();
        let title = if file {
            "Replace File?"
        } else {
            "Replace Layout?"
        };
        let question = format!("The saved version of “{item}” will be lost.");
        let icons = Icons::new();
        return match confirm(ui, [title, &question, "Replace"], Some(&icons), |_| {}) {
            Some(true) => Some(NameAnswer::Replace),
            Some(false) => None,
            None => {
                ui.ctx_mut().memory.data_insert(replacing, item);
                None
            }
        };
    }
    let label_w = if above.is_some() { SAVE_LABEL_W } else { 0.0 };
    dialog_window(title, 520.0).open(&mut open).show(ui, |ui| {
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
            None if !is_alone => super::import_name::name_field(ui, name, ".scene", just_opened),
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
        ui.add_space(4.0);
        below(ui, label_w, f32::MAX, |ui| match &state {
            NameState::SceneTaken(next, _) | NameState::Taken(next) | NameState::Suggest(next) => {
                if let NameState::SceneTaken(_, path) = &state {
                    Label::new(path).color(dim).show(ui);
                }
                let can_replace = !matches!(state, NameState::Suggest(_));
                let (use_name, replace) = taken_name(
                    ui,
                    out.response.rect,
                    next,
                    can_replace.then_some("Replace"),
                );
                if use_name {
                    *field(dialog).0 = next.clone();
                }
                if replace {
                    if matches!(state, NameState::SceneTaken(..)) {
                        answer = Some(NameAnswer::Replace);
                    } else {
                        ui.ctx_mut()
                            .memory
                            .data_insert(replacing, field(dialog).0.clone());
                        ui.ctx_mut().clear_focus();
                    }
                }
            }
            NameState::Blocked(text) => {
                Note::new(text).blocking_at(ui, out.response.rect).show(ui);
            }
            NameState::Goes(path) => {
                Label::new(path).color(dim).show(ui);
            }
            NameState::Free | NameState::Incomplete => {}
        });
        ui.add_space(4.0);
        let why = match &state {
            NameState::Blocked(why) => Some(why.as_str()),
            NameState::Incomplete => Some("Enter a name and a valid folder"),
            _ if !free => Some("This name is taken"),
            _ => None,
        };
        let button = Button::new(does).primary().blocked(why);
        let bar = ButtonBar::new().right(Button::new("Cancel")).right(button);
        match bar.show(ui) {
            Some(0) => answer = Some(NameAnswer::Cancel),
            Some(_) => answer = Some(NameAnswer::Save),
            None => {}
        }
    });
    answer.or((!open).then_some(NameAnswer::Cancel))
}

/// The alternatives stay below the field, leaving the footer for Cancel and Save.
pub(super) fn taken_name(
    ui: &mut Ui,
    field: Rect,
    next: &str,
    replace: Option<&'static str>,
) -> (bool, bool) {
    Note::new("This name is taken")
        .blocking_at(ui, field)
        .show(ui);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.set_spacing(8.0);
        let font = ui.style().fonts.body;
        let width = (ui.available_size().x - 146.0).max(64.0);
        let name = ui
            .painter()
            .elide(next, font, width, crusty_gui::text::Elide::Middle);
        let use_name = Button::new(format!("Use {name}"))
            .tooltip(next)
            .show(ui)
            .clicked;
        let replace = replace.is_some_and(|id| {
            Button::new("Replace…")
                .name(id)
                .danger_outline()
                .show(ui)
                .clicked
        });
        (use_name, replace)
    })
}

/// A row of a dialog that saves something.
fn save_row(label: &str) -> FormRow<'_> {
    FormRow::new(label).label_width(SAVE_LABEL_W).no_reset()
}

/// Collected once per confirmation, including unsaved edits in other tabs.
#[derive(Clone, Debug, Default)]
pub struct ReplacementUsers {
    uses: Option<AssetUses>,
}

impl ReplacementUsers {
    pub fn set(&mut self, uses: AssetUses) {
        self.uses = Some(uses);
    }

    /// Keep the window and the draft. Only the confirmation is interactive.
    pub(super) fn review(&self, ui: &mut Ui, path: &str, icons: &Icons) -> Option<bool> {
        let mut open = true;
        let mut answer = None;
        ui.name_next("Replace File?");
        let file = path.rsplit('/').next().unwrap_or(path);
        dialog_window(&format!("Replace {file}?"), 400.0)
            .open(&mut open)
            .show(ui, |ui| {
                let what = if path.ends_with(".scene") {
                    "scene"
                } else {
                    "file"
                };
                Note::new(&format!("The {what} saved here will be lost."))
                    .warning()
                    .show(ui);
                Note::new(&format!("Content/{path}")).show(ui);
                if crate::engine::assets::import::is_source(path) {
                    Note::new("This also replaces the import settings.").show(ui);
                }
                if let Some(uses) = &self.uses {
                    super::asset_browser_crusty::asset_users(ui, uses, icons);
                }
                ui.add_space(8.0);
                Note::new("This cannot be undone.").show(ui);
                ui.add_space(4.0);
                answer = ButtonBar::new()
                    .right(Button::new("Back").name("Cancel"))
                    .right(Button::new("Replace").danger())
                    .show(ui)
                    .map(|at| at == 1);
            });
        let answer = answer.or((!open).then_some(false));
        if answer.is_some() {
            ui.ctx_mut().clear_focus();
            ui.ctx_mut().input.consume_keys_and_presses();
        }
        answer
    }
}

pub fn replacement_to_check<'a>(
    scene: Option<&'a mut SaveAsDialog>,
    model: Option<&'a mut ImportDialogState>,
    browser: &'a mut AssetBrowserPanel,
) -> Option<(String, &'a mut ReplacementUsers)> {
    if let Some(scene) = scene {
        if let Some(path) = &scene.replacing {
            return scene
                .users
                .uses
                .is_none()
                .then(|| (path.clone(), &mut scene.users));
        }
    }
    let prompt = model.map_or(&mut browser.replace, |model| &mut model.replace);
    let path = prompt.pending.as_ref()?.asset();
    prompt
        .users
        .uses
        .is_none()
        .then(|| (path.to_owned(), &mut prompt.users))
}

/// Save Scene As: folder and filename entry. Sets `dlg.commit` on Save, Replace or Enter;
/// returns true when the dialog should close without saving (Cancel/Escape).
pub fn save_as_dialog_panel(ui: &mut Ui, dlg: &mut SaveAsDialog, icons: &Icons) -> bool {
    if let Some(path) = dlg.replacing.as_ref() {
        if let Some(yes) = dlg.users.review(ui, path, icons) {
            if yes && dlg.relative_path().as_ref() == Some(path) {
                dlg.commit = Some(SaveAsCommit::Replace);
            }
            dlg.replacing = None;
        }
        return false;
    }
    let mut above = |ui: &mut Ui, dlg: &mut SaveAsDialog| {
        let why = dlg.folder_problem();
        let row = save_row("Folder")
            .name("folder")
            .note(why.map(|why| Note::new(why).blocking(true)));
        // The window puts its rows 28 px apart.
        row.show(ui, |ui| {
            content_folder(ui, "folder of a scene", &mut dlg.folder);
        });
    };
    let answer = question_with_name(
        ui,
        ["Save Scene As", "Save", "File name"],
        None,
        dlg,
        Some(&mut above),
        |dlg| (&mut dlg.filename, &mut dlg.just_opened),
        |dlg| {
            let Some(path) = dlg.relative_path() else {
                return NameState::Incomplete;
            };
            let conflict = dlg.conflict();
            let is_open = conflict == Some(SaveAsConflict::OpenInAnotherTab);
            if is_open || dlg.is_open_elsewhere(&path) {
                let why = "is open in another tab. Choose another name.";
                NameState::Blocked(format!("Content/{path} {why}"))
            } else if conflict.is_some() || dlg.replaces(&path, asset_source::exists) {
                let why = format!("Content/{path} already exists.");
                match dlg.free_name(asset_source::exists) {
                    Some(next) => NameState::SceneTaken(next, format!("Content/{path}")),
                    None => NameState::Blocked(why),
                }
            } else {
                NameState::Goes(format!("Will be saved as Content/{path}"))
            }
        },
    );
    match answer {
        Some(NameAnswer::Save) => dlg.commit = Some(SaveAsCommit::Save),
        Some(NameAnswer::Replace) => {
            dlg.replacing = dlg.relative_path();
            dlg.users = ReplacementUsers::default();
            ui.ctx_mut().clear_focus();
        }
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
                Some(_) if asset_source::exists(&path) => {
                    let (folder, file) = path.rsplit_once('/').unwrap_or(("", &path));
                    let base = file.trim_end_matches(".prefab");
                    let next = asset_source::free_file_name(base, "prefab", |name| {
                        asset_source::exists(&format!("{folder}/{name}"))
                    });
                    NameState::Suggest(next.trim_end_matches(".prefab").into())
                }
                Some(why) => NameState::Blocked(format!("Content/{path} {why}.")),
                None => NameState::Goes(format!("Will be saved as Content/{path}")),
            },
        },
    );
    dialog.commit = answer.is_some_and(|answer| answer != NameAnswer::Cancel);
    answer == Some(NameAnswer::Cancel)
}

/// Import a model: what is in the file, how to read it, and where it goes.
pub fn import_dialog_panel(
    ui: &mut Ui,
    state: &mut ImportDialogState,
    icons: &Icons,
) -> ImportDialogAction {
    let title = match state.source_files.len() {
        0 | 1 => format!("Import {}", state.current_file_name()),
        count => format!(
            "Import {} ({} of {count})",
            state.current_file_name(),
            state.current_file_index + 1,
        ),
    };
    let mut open = true;
    if state.replace.pending.is_some() {
        return if state.replace.confirmed(ui, icons) {
            ImportDialogAction::Import(None)
        } else {
            ImportDialogAction::None
        };
    }
    let mut action = ImportDialogAction::None;
    // The title names the file; the window is `Import Model` whichever.
    ui.name_next("Import Model");
    dialog_window(&title, 520.0).open(&mut open).show(ui, |ui| {
        let dim = ui.style().palette.text_secondary;
        Label::new(state.contents()).color(dim).show(ui);
        ui.add_space(8.0);
        let row = |label, help| {
            let row = FormRow::new(label).help(help);
            let row = row.label_width(IMPORT_LABEL_W);
            row.no_reset()
        };
        let name = state.current_file_name();
        let preview = state.preview.as_ref();
        let has_clips = preview.is_some_and(|preview| preview.animation_count > 0);
        let rows = ImportRows {
            id: Id::new("import of").with((&name, state.current_file_index)),
            source: &name,
            what: if has_clips { &ImportWhat::ALL } else { &[] },
            size: preview.map(|preview| preview.size),
            was: None,
            label_w: IMPORT_LABEL_W,
        };
        rows.show(ui, &mut state.settings);

        let why = "It has to be a folder in Content";
        let folder = row("Folder", "A folder in Content").name("folder");
        let folder = folder.note(
            state
                .folder()
                .is_none()
                .then(|| Note::new(why).blocking(true)),
        );
        folder.show(ui, |ui| {
            content_folder(ui, "folder of an import", &mut state.target_folder);
        });

        let mut result = match state.folder() {
            None => Err("Choose a folder in Content"),
            Some(_) => Ok(None),
        };
        let source = state.current_file().cloned();
        if let (Some(folder), Some(source)) = (state.folder(), source) {
            if state.source_files.len() == 1 {
                let row = NameRow {
                    folder: &asset_source::resolve(&folder),
                    root: &asset_source::resolve(""),
                    replace: &mut state.replace,
                    source: &source,
                    adopts: true,
                    label_w: IMPORT_LABEL_W,
                };
                result = row.show(ui, &mut state.name).map(Some);
            } else {
                below(ui, IMPORT_LABEL_W, f32::MAX, |ui| {
                    Note::new("A file whose name is taken gets a number, as Tree_1").show(ui);
                });
            }
        }
        ui.add_space(4.0);
        let import = Button::new("Import")
            .primary()
            .blocked(result.as_ref().err().copied());
        match ButtonBar::new()
            .right(Button::new("Cancel"))
            .right(import)
            .show(ui)
        {
            Some(0) => action = ImportDialogAction::Cancel,
            Some(_) => {
                let name = result.unwrap_or_default();
                let folder = asset_source::resolve(&state.folder().unwrap_or_default());
                let replace = &mut state.replace;
                let adopted = state.source_files.get(state.current_file_index);
                let is_free =
                    |name: &String| replace.is_still_free(&folder, adopted.map(|it| &**it), name);
                if name.as_ref().is_none_or(is_free) {
                    action = ImportDialogAction::Import(name);
                }
            }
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

#[cfg(test)]
mod tests {
    use super::super::command_palette::SaveFile;
    use super::*;

    #[test]
    fn the_notice_names_one_skipped_file_and_counts_several() {
        let choice = |name: &str, file| SaveChoice {
            name: name.into(),
            path: String::new(),
            file,
            checked: true,
        };
        let mut files = [
            choice("Project Settings", SaveFile::Project),
            choice("Input", SaveFile::Input),
        ];
        assert_eq!(unsaved_notice(&files), None);
        files[1].checked = false;
        assert_eq!(
            unsaved_notice(&files).as_deref(),
            Some("Input will close without saving")
        );
        files[0].checked = false;
        assert_eq!(
            unsaved_notice(&files).as_deref(),
            Some("2 files will close without saving")
        );
    }
}
