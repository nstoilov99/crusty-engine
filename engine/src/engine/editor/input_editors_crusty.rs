//! Project Settings ▸ Input: the actions at the left, and at the right the keys of the one
//! that is chosen.
//!
//! Its state is in `input_page`; `input_labels` is what the rows call things.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::Key;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    show_tooltip_for, Button, Checkbox, DragValue, EmptyState, FormRow, KeyCaps, Label, Note,
    Popup, ScrollArea, SearchField, SectionTitle, SelectableValue, TextEdit,
};

use super::dialogs_crusty::{confirm, name_dialog, NameAnswer, NameState};
use super::icons::{own_colors, paint_icon};
use super::input_binding::{binding_row, hear_mouse, is_picking};
use super::input_errors::{advanced_id, errors, modifiers_id, triggers_id};
use super::input_labels::{
    first_of_each_device, keys_by_device, pretty_name, source_label, trigger_label,
    value_type_help, value_type_label, VALUE_TYPES,
};
use super::input_modifiers::{modifier_list, trigger_list, ModifiersOf};
use super::input_page::{
    BindingAt, InputPage, InputRename, Named, Naming, Place, Selected, CHANGED_OUTSIDE,
};
use super::settings_crusty::scrolling;
use super::settings_rows::{below, choice, group_is_open, label_toggles};
use crate::engine::input::enhanced_action::{EnhancedBinding, InputActionSet};
use crate::engine::input::input_file::INPUT_FILE;
use crate::engine::input::value::InputValueType;
use crate::engine::utils::file_manager::{reveal, REVEAL_LABEL};

pub(super) type Icons = HashMap<String, TextureId>;

/// For a name, a key of the keyboard and one of the gamepad.
const LIST_W: f32 = 274.0;
const ROW_H: f32 = 24.0;
const ICON: f32 = 16.0;
pub(super) const PAD: f32 = 8.0;
pub(super) const GAP: f32 = 4.0;
/// Of the labels at the right side.
pub(super) const LABEL_W: f32 = 130.0;
pub(super) const FIELD_W: f32 = 264.0;
/// The page. The window saves it, with its other pages.
pub(super) fn draw_input_page(ui: &mut Ui, area: Rect, page: &mut InputPage, icons: &Icons) {
    if let Some(why) = page.broken() {
        let empty = EmptyState::new("The file of the input actions cannot be read")
            .hint(why)
            .icon(icons.get("error").copied())
            .button(Button::new(REVEAL_LABEL));
        if empty.show(ui, area) {
            reveal(&crate::engine::assets::asset_source::resolve(INPUT_FILE));
        }
        return;
    }
    let mut area = area;
    if page.changed_outside() {
        area.min.y = changed_outside(ui, area, page);
    }
    hear_mouse(ui, page);
    if page.bind_heard() {
        ui.ctx_mut().input.consume_keys_and_presses();
    }

    let style = ui.style();
    let line = style.metrics.border;
    let split = area.min.x + LIST_W;
    let list = Rect::from_min_max(area.min, Pos2::new(split, area.max.y));
    let edge = Rect::from_min_size(Pos2::new(split, area.min.y), Vec2::new(line, area.height()));
    ui.painter().rect_filled(edge, 0.0, style.palette.stroke);
    let mut detail = Rect::from_min_max(Pos2::new(split + line, area.min.y), area.max);
    let was_listening = page.listening.is_some();
    let shown = page.shown();
    left_side(ui, list, page, shown.as_ref(), icons);
    let reveal = std::mem::take(&mut page.reveal);
    match shown {
        Some(row) if !page.contains(&row) => {
            let (kind, name, what) = match row {
                Selected::Action(name) => ("action", name, Named::NewAction),
                Selected::Context(name) => ("context", name, Named::NewContext),
            };
            let title = format!("No {kind} named “{name}”");
            let create = Button::new(format!("Create “{name}”…"));
            let creates = if let Some(new) = page.renamed_to.clone() {
                let show = Button::new(format!("Use {}", pretty_name(&new))).primary()
                    .tooltip("Open the renamed action and its keys. Pick it in the original field after saving.");
                let mut zone = detail;
                zone.max.y -= 40.0;
                if EmptyState::new(&title).button(show).show(ui, zone) {
                    page.select(&new);
                }
                let undo = Button::new("Undo Rename");
                let (a, b) = (create.desired_size(ui), undo.desired_size(ui));
                let at = zone.center() + Vec2::new(-(a.x + b.x + PAD) * 0.5, 37.0);
                let clicked = ui.named("missing", |ui| {
                    create.at(Rect::from_min_size(at, a)).show(ui).clicked
                });
                let after = at + Vec2::new(a.x + PAD, 0.0);
                page.undo_rename = undo.at(Rect::from_min_size(after, b)).show(ui).clicked;
                clicked
            } else {
                ui.named("missing", |ui| {
                    EmptyState::new(&title).button(create).show(ui, detail)
                })
            };
            if creates {
                page.ask_for_name(what);
                if let Some(naming) = &mut page.naming {
                    naming.name = name;
                }
            }
        }
        Some(row) => {
            let (kind, name) = match &row {
                Selected::Action(name) => ("action", name),
                Selected::Context(name) => ("context", name),
            };
            let id = Id::new("input detail").with((kind, name));
            ui.named(kind, |ui| {
                let renaming = page.renaming();
                let head_h = style.metrics.control_height + PAD;
                let head = Rect::from_min_size(detail.min, Vec2::new(detail.width(), head_h));
                let options = UiOptions {
                    padding: Vec2::new(16.0, PAD),
                    spacing: 0.0,
                };
                let ([renames, deletes], used) =
                    ui.run_at(head, Direction::TopDown, id.with("head"), options, |ui| {
                        heading(ui, name, icons, renaming)
                    });
                if renames
                    || (!renaming
                        && !ui.ctx().text_has_keys()
                        && page.listening.is_none()
                        && ui.ctx().input.key_pressed(Key::F(2)))
                {
                    page.ask_for_name(match &row {
                        Selected::Action(name) => Named::Action(name.clone()),
                        Selected::Context(name) => Named::Context(name.clone()),
                    });
                }
                if deletes {
                    page.users = None;
                    page.deleting = Some(row.clone());
                }
                detail.min.y += head_h.max(used.height() + PAD);
                scrolling(ui, detail, id.with(renaming), |ui| {
                    inline_name(ui, page, &row);
                    if !renaming {
                        for usage in &page.remaining {
                            if page.dirty() || usage.to != row || page.contains(&usage.from) {
                                continue;
                            }
                            let (Selected::Action(old) | Selected::Context(old)) = &usage.from;
                            let path = &usage.path;
                            let repair = !crate::engine::scene::is_prefab(path);
                            if other_file(ui, path, Some(old)) {
                                if repair {
                                    page.rename = Some(InputRename {
                                        scene: Some(path.clone()),
                                        from: usage.from.clone(),
                                        to: name.clone(),
                                    });
                                } else {
                                    page.open_file = Some(path.clone());
                                }
                            }
                        }
                    }
                    if reveal && ui.cursor().y < ui.clip_rect().min.y {
                        ui.scroll_to(Rect::from_min_size(ui.cursor(), Vec2::splat(1.0)));
                    }
                    match &row {
                        Selected::Action(name) => action_side(ui, page, name, icons),
                        Selected::Context(name) => context_side(ui, page, name),
                    }
                });
            });
        }
        None => {
            let empty = EmptyState::new("No actions yet")
                .hint("An action is something that a player does, such as Jump. Keys lead to it.")
                .icon(icons.get("input-mapping").copied())
                .button(Button::new("Add Action"));
            if ui.named("empty", |ui| empty.show(ui, detail)) {
                page.ask_for_name(Named::NewAction);
            }
        }
    }
    if was_listening
        && page.listening.is_some()
        && super::input_binding::cancel_listening(ui, detail)
    {
        page.stop_listening();
    }
}

impl super::settings_crusty::SettingsState {
    /// Only after the scene command succeeded. A later edit or undo clears the message.
    pub fn input_repaired(&mut self, rename: &InputRename, state: super::commands::State) {
        let Some(path) = &rename.scene else { return };
        let (Selected::Action(old) | Selected::Context(old)) = &rename.from;
        let scene = scene_title(path.rsplit('/').next().unwrap_or(path));
        let text = format!(
            "“{}” is “{}” in {scene} now",
            pretty_name(old),
            pretty_name(&rename.to)
        );
        self.input.repaired = Some((path.clone(), state, text));
    }

    pub fn back_to_input(
        &mut self,
        ui: &mut Ui,
        viewport: Rect,
        path: &str,
        state: super::commands::State,
    ) {
        let Some((file, revision, text)) = &self.input.repaired else {
            return;
        };
        if self.project_open || file != path || *revision != state {
            self.input.repaired = None;
            return;
        }
        let style = ui.style();
        let button = Button::new("Back to Input");
        let size = button.desired_size(ui);
        let room = (viewport.width() - size.x - 6.0 * PAD).max(0.0);
        let font = style.fonts.body;
        let shown = ui.painter().elide(text, font, room, Elide::Middle);
        let words = ui.painter().measure_text(&shown, font, None);
        let width = words.x + size.x + 3.0 * PAD;
        let at = Pos2::new(
            viewport.center().x - width * 0.5,
            viewport.max.y - size.y - 20.0,
        );
        let rect = Rect::from_min_size(at, Vec2::new(width, size.y + 2.0 * GAP));
        let area = crusty_gui::widgets::Area::new("input repair").default_pos(at);
        ui.ctx_mut()
            .memory
            .area_entry(area.id(), at, crusty_gui::layer::Order::Middle)
            .pos = at;
        let back = area.show(ui, |ui| {
            ui.painter()
                .rect_filled(rect, style.rounding.widget, style.palette.elevated);
            let start = Pos2::new(at.x + PAD, rect.center().y - words.y * 0.5);
            ui.painter()
                .text(start, &shown, font, style.palette.text, None);
            let place = Rect::from_min_size(Pos2::new(rect.max.x - PAD - size.x, at.y + GAP), size);
            ui.allocate(rect.size() - UiOptions::default().padding * 2.0);
            button.tooltip(text).at(place).show(ui).clicked
        });
        if back {
            self.input.repaired = None;
            self.open_project(super::settings_crusty::ProjectPage::Input);
            self.input.reveal = true;
        }
    }
}

fn scene_title(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    stem.split(['_', '-'])
        .map(pretty_name)
        .collect::<Vec<_>>()
        .join(" ")
}

fn other_file(ui: &mut Ui, path: &str, old: Option<&str>) -> bool {
    let file = path.rsplit('/').next().unwrap_or(path);
    let name = scene_title(file);
    let text = match old {
        Some(old) => format!("{file} still uses “{}”.", pretty_name(old)),
        None => format!("{file} uses it too."),
    };
    let verb = if old.is_some() && !crate::engine::scene::is_prefab(path) {
        "Update in"
    } else {
        "Open"
    };
    let font = ui.style().fonts.body;
    let room = ui.available_size().x - 30.0;
    let button = ui
        .painter()
        .elide(&format!("{verb} {name}"), font, room, Elide::Middle);
    let start = ui.cursor();
    let clicked = Note::new(&text).warning().button(Some(&button)).show(ui);
    let area = Rect::from_min_max(
        start,
        Pos2::new(start.x + ui.available_size().x, ui.cursor().y),
    );
    if ui.contains_pointer(area) {
        show_tooltip_for(ui, area, path);
    }
    ui.add_space(PAD);
    clicked
}

fn inline_name(ui: &mut Ui, page: &mut InputPage, row: &Selected) {
    let renaming = page.renaming();
    let mut naming = if renaming {
        let Some(naming) = page.naming.take() else {
            return;
        };
        naming
    } else if let Selected::Action(name) = row {
        Naming {
            what: Named::Action(name.clone()),
            name: pretty_name(name),
            just_opened: false,
        }
    } else {
        return;
    };
    let out = FormRow::new("Name")
        .name("name")
        .label_width(LABEL_W)
        .max_field(360.0)
        .no_reset()
        .show(ui, |ui| {
            TextEdit::new(&mut naming.name)
                .id(Id::new("input name").with(&naming.what))
                .width(ui.available_size().x)
                .request_focus(naming.just_opened)
                .show_full(ui)
        })
        .inner;
    let field = out.response.rect;
    if out.response.hovered {
        show_tooltip_for(ui, field, &naming.saved_as());
    }
    if !renaming {
        if out.focused {
            page.users = None;
            page.naming = Some(naming);
        }
        ui.add_space(GAP);
        return;
    }
    let unchanged = naming.unchanged();
    let problem = if naming.name.trim().is_empty() {
        Some("Enter a name")
    } else if page.is_taken(&naming) {
        Some("This name is taken")
    } else {
        None
    };
    ui.add_space(GAP);
    let (cancel, apply) = below(ui, LABEL_W, f32::MAX, |ui| {
        ui.set_spacing(GAP);
        if let Some(why) = problem {
            Note::new(why).blocking_at(ui, field).show(ui);
            if page.is_taken(&naming) {
                let next = page.free_name(&naming);
                let label = pretty_name(&next);
                let room = ui.available_size().x - 60.0;
                let font = ui.style().fonts.body;
                let shown = ui.painter().elide(&label, font, room, Elide::Middle);
                ui.name_next(&format!("Use {next}"));
                if Button::new(format!("Use “{shown}”"))
                    .tooltip(&next)
                    .show(ui)
                    .clicked
                {
                    naming.name = label;
                }
            }
        }
        if let Some(users) = &mut page.users {
            if !users.open.is_empty()
                || users
                    .other
                    .iter()
                    .any(|path| !crate::engine::scene::is_prefab(path))
            {
                if users.playing {
                    Note::new("Stop the game to rename in scenes.").show(ui);
                } else {
                    let text = "Rename in scenes when saving settings";
                    let font = ui.style().fonts.body;
                    let width = ui.available_size().x - 28.0;
                    let shown = ui.painter().elide(text, font, width, Elide::Middle);
                    ui.name_next("Rename there too");
                    let check = Checkbox::new(&mut users.rename, shown).show(ui);
                    if check.hovered {
                        show_tooltip_for(
                            ui,
                            check.rect,
                            &format!("Save updates closed scene files and adds an undo step to open scenes.\n{}", users.open.join("\n")),
                        );
                    }
                }
            }
            for path in &users.other {
                if other_file(ui, path, None) {
                    page.open_file = Some(path.clone());
                }
            }
            for why in &users.unchecked {
                Note::new(why).warning().show(ui);
            }
        }
        ui.add_space(GAP);
        ui.row(ROW_H, |ui| {
            ui.set_spacing(PAD);
            (
                Button::new("Cancel").show(ui).clicked,
                Button::new("Rename")
                    .primary()
                    .blocked(problem.or(unchanged.then_some("Enter a different name")))
                    .show(ui)
                    .clicked,
            )
        })
    });
    let submit = (out.submitted || apply) && problem.is_none() && !unchanged;
    naming.just_opened = out.submitted && !submit;
    if out.cancelled || cancel {
        ui.ctx_mut().clear_focus();
    } else if submit {
        let from = match &naming.what {
            Named::Action(name) => Selected::Action(name.clone()),
            Named::Context(name) => Selected::Context(name.clone()),
            _ => return,
        };
        page.rename_input(from, naming);
        ui.ctx_mut().clear_focus();
    } else {
        page.naming = Some(naming);
    }
}

/// The question which of the two to keep. Returns where it ends.
fn changed_outside(ui: &mut Ui, area: Rect, page: &mut InputPage) -> f32 {
    let style = ui.style();
    let bar = Rect::from_min_size(area.min, Vec2::new(area.width(), 36.0));
    ui.painter().rect_filled(bar, 0.0, style.palette.elevated);
    let options = UiOptions {
        padding: Vec2::new(16.0, 6.0),
        spacing: PAD,
    };
    let id = Id::new("input file changed");
    ui.run_at(bar, Direction::LeftToRight, id, options, |ui| {
        ui.row(style.metrics.control_height, |ui| {
            let warning = super::theme::Palette::invariant_status().warning;
            let text = Label::new(CHANGED_OUTSIDE).color(warning);
            text.wrap(false).show(ui);
            let theirs = Button::new("Use the File")
                .danger_outline()
                .tooltip("Your changes on this page go away");
            if theirs.show(ui).clicked {
                page.revert();
            }
            let mine = Button::new("Keep Mine").tooltip("The next save replaces the file");
            if mine.show(ui).clicked {
                page.keep_edits();
            }
        });
    });
    bar.max.y
}

/// The dialogs of the page. Before the window, which reads the same keys.
pub(super) fn input_page_dialogs(ui: &mut Ui, page: &mut InputPage, icons: &Icons) {
    if let Some(row) = &page.deleting {
        let (kind, name) = match row {
            Selected::Action(name) => ("Action", name),
            Selected::Context(name) => ("Context", name),
        };
        let title = format!("Delete {kind}?");
        let why = format!(
            "Delete “{}” and its keys? You can undo this.",
            pretty_name(name)
        );
        let more = |ui: &mut Ui| {
            if let Some(users) = &page.users {
                let names: Vec<_> = users
                    .open
                    .iter()
                    .chain(&users.other)
                    .chain(&users.unchecked)
                    .cloned()
                    .collect();
                if !names.is_empty() {
                    Note::new("These references will stop working.").show(ui);
                    super::asset_browser_crusty::used_by(ui, &names, &users.pictures, icons);
                }
            }
        };
        if let Some(yes) = confirm(ui, [&title, &why, "Delete"], None, more) {
            if yes {
                match row.clone() {
                    Selected::Action(name) => page.edited_mut().remove_action(&name),
                    Selected::Context(name) => {
                        page.edited_mut().contexts.retain(|it| it.name != name)
                    }
                }
                page.selected = None;
            }
            page.deleting = None;
        }
        return;
    }
    if page.renaming() {
        if ui.ctx().input.key_pressed(Key::Escape) {
            page.naming = None;
            ui.ctx_mut().clear_focus();
            ui.ctx_mut().input.consume_keys_and_presses();
        }
        return;
    }
    let Some(mut naming) = page.naming.take() else {
        return;
    };
    let (title, does) = match naming.what {
        Named::NewAction => ("New Action", "Create"),
        Named::Action(_) => ("Rename Action", "Rename"),
        Named::NewContext => ("New Context", "Create"),
        Named::Context(_) => ("Rename Context", "Rename"),
    };
    let answer = name_dialog(
        ui,
        [title, does, "Name"],
        &mut naming,
        |naming| (&mut naming.name, &mut naming.just_opened),
        |naming| match naming.name.trim() {
            "" => NameState::Incomplete,
            _ if page.is_taken(naming) => NameState::Suggest(page.free_name(naming)),
            _ => NameState::Free,
        },
    );
    match answer {
        None => page.naming = Some(naming),
        Some(answer) => {
            if answer != NameAnswer::Cancel {
                page.give_name(naming);
            }
            ui.ctx_mut().input.consume_keys_and_presses();
            ui.ctx_mut().clear_focus();
        }
    }
}

// ── The left side ────────────────────────────────────────────────────────

fn left_side(
    ui: &mut Ui,
    area: Rect,
    page: &mut InputPage,
    shown: Option<&Selected>,
    icons: &Icons,
) {
    let options = UiOptions {
        padding: Vec2::new(16.0, PAD),
        spacing: GAP,
    };
    let id = Id::new("input list");
    ui.run_at(area, Direction::TopDown, id, options, |ui| {
        ui.set_spacing(0.0);
        super::settings_crusty::page_title(ui, "Input");
        ui.set_spacing(GAP);
        list_heading(ui, page, "Actions", Named::NewAction);
        SearchField::new(&mut page.search, "Search actions and keys")
            .name("search actions")
            .show(ui);
        let without = page
            .edited()
            .actions
            .keys()
            .filter(|name| !has_keys(page.edited(), name))
            .count();
        ui.row(ROW_H, |ui| {
            ui.name_next("without a key");
            Checkbox::new(&mut page.unbound_only, format!("No key ({without})")).show(ui);
        });
        let actions = found_actions(page)
            .into_iter()
            .map(Selected::Action)
            .collect::<Vec<_>>();
        let contexts = by_priority(page.edited())
            .into_iter()
            .map(|at| Selected::Context(page.edited().contexts[at].name.clone()))
            .collect::<Vec<_>>();
        let head_h = ui.style().metrics.control_height;
        let context_h = ROW_H * contexts.len().clamp(1, 3) as f32;
        let height = (ui.available_size().y - context_h - head_h - 2.0 * GAP).max(ROW_H);
        let empty = if page.unbound_only {
            "No matching actions without a key"
        } else if page.search.is_empty() {
            "No actions yet"
        } else {
            "No matching actions or keys"
        };
        let rows_h = ((height - GAP) / ROW_H)
            .floor()
            .min(actions.len().max(1) as f32)
            * ROW_H;
        let errors = row_errors(page.edited());
        input_list(ui, page, &actions, shown, rows_h, icons, empty, &errors);
        ui.add_space(GAP);
        list_heading(ui, page, "Contexts", Named::NewContext);
        input_list(
            ui,
            page,
            &contexts,
            shown,
            context_h,
            icons,
            "No contexts yet",
            &errors,
        );
    });
}

fn list_heading(ui: &mut Ui, page: &mut InputPage, title: &str, what: Named) {
    let (name, tip) = match what {
        Named::NewAction => ("New action", "Add Action"),
        _ => ("New context", "Add Context"),
    };
    let add = Button::add(ui, "Add").tooltip(tip);
    let size = add.desired_size(ui);
    let row = ui.allocate(Vec2::new(ui.available_size().x, size.y));
    let button = Rect::from_min_size(Pos2::new(row.max.x - size.x, row.min.y), size);
    let end = Pos2::new(button.min.x - PAD, row.max.y);
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let label = Rect::from_min_max(row.min + Vec2::new(0.0, (size.y - 18.0) * 0.5), end);
    ui.run_at(label, Direction::TopDown, Id::new(title), options, |ui| {
        SectionTitle::new(title).first().show(ui);
    });
    if what == Named::NewContext {
        show_tooltip_for(
            ui,
            label,
            "Highest priority first. Player Input components pick a context by name.",
        );
    }
    ui.name_next(name);
    if add.at(button).show(ui).clicked {
        page.ask_for_name(what);
    }
}

fn row_errors(set: &InputActionSet) -> HashMap<Selected, String> {
    let mut by_row = HashMap::new();
    for error in errors(set) {
        by_row.entry(error.owner()).or_insert(error.why);
    }
    by_row
}

#[allow(clippy::too_many_arguments)]
fn input_list(
    ui: &mut Ui,
    page: &mut InputPage,
    rows: &[Selected],
    shown: Option<&Selected>,
    height: f32,
    icons: &Icons,
    empty: &str,
    errors: &HashMap<Selected, String>,
) {
    let mut scroll = ScrollArea::new(height)
        .rows(ROW_H)
        .auto_shrink(false)
        .inset(0.0)
        .spacing(0.0);
    if page.reveal {
        if let Some(at) = rows.iter().position(|row| Some(row) == shown) {
            scroll = scroll.reveal(at as f32 * ROW_H, (at + 1) as f32 * ROW_H);
        }
    }
    scroll.show(ui, |ui| {
        if rows.is_empty() {
            Label::new(empty)
                .color(ui.style().palette.text_secondary)
                .show(ui);
        }
        for (index, row) in rows.iter().enumerate() {
            if list_row(
                ui,
                page,
                row,
                shown == Some(row),
                icons,
                index + 1,
                errors.get(row),
            ) {
                page.naming = None;
                page.selected = Some(row.clone());
                ui.scroll_to(Rect::from_min_size(
                    ui.cursor() - Vec2::new(0.0, ROW_H),
                    Vec2::new(ui.available_size().x, ROW_H),
                ));
                if ui.ctx().input.press_was_double {
                    page.ask_for_name(match row {
                        Selected::Action(name) => Named::Action(name.clone()),
                        Selected::Context(name) => Named::Context(name.clone()),
                    });
                }
            }
        }
    });
}

/// The places of the contexts, the first one first.
fn by_priority(set: &InputActionSet) -> Vec<usize> {
    let mut all: Vec<usize> = (0..set.contexts.len()).collect();
    all.sort_by_key(|at| std::cmp::Reverse(set.contexts[*at].priority));
    all
}

/// All bindings of the action, those of the first context first.
fn bindings_of(set: &InputActionSet, action: &str) -> Vec<(usize, usize, EnhancedBinding)> {
    let mut all = Vec::new();
    for context in by_priority(set) {
        let entries = &set.contexts[context].entries;
        let Some(entry) = entries.iter().find(|it| it.action_name == action) else {
            continue;
        };
        for (at, binding) in entry.bindings.iter().enumerate() {
            all.push((context, at, binding.clone()));
        }
    }
    all
}

fn has_keys(set: &InputActionSet, name: &str) -> bool {
    set.contexts
        .iter()
        .enumerate()
        .any(|(i, _)| !bindings_in(set, i, name).is_empty())
}

/// Those that the search finds, by their name or by one of their keys.
fn found_actions(page: &InputPage) -> Vec<String> {
    let mut names = matching_actions(page);
    if page.unbound_only {
        names.retain(|name| !has_keys(page.edited(), name));
    }
    names.sort_by(|a, b| name_order(a, b));
    names
}

fn name_order(mut a: &str, mut b: &str) -> std::cmp::Ordering {
    while !a.is_empty() && !b.is_empty() {
        if a.as_bytes()[0].is_ascii_digit() && b.as_bytes()[0].is_ascii_digit() {
            let run = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
            let (x, y) = (run(a), run(b));
            let (l, r) = (
                a[..x].trim_start_matches('0'),
                b[..y].trim_start_matches('0'),
            );
            let order = (l.len(), l).cmp(&(r.len(), r));
            if !order.is_eq() {
                return order;
            }
            a = &a[x..];
            b = &b[y..];
        } else {
            let (mut l, mut r) = (a.chars(), b.chars());
            let order = l.next().cmp(&r.next());
            if !order.is_eq() {
                return order;
            }
            a = l.as_str();
            b = r.as_str();
        }
    }
    a.cmp(b)
}

fn matching_actions(page: &InputPage) -> Vec<String> {
    let wanted = page.search.trim().to_lowercase();
    let set = page.edited();
    if wanted.is_empty() {
        return set.actions.keys().cloned().collect();
    }
    let has = |text: &str| text.to_lowercase().contains(&wanted);
    // `w` is a key, and in half of all names.
    let is_key = |name: &str| {
        let mut bindings = bindings_of(set, name).into_iter();
        bindings.any(|(.., it)| source_label(&it.source).to_lowercase() == wanted)
    };
    let names = set.actions.keys();
    let by_key: Vec<String> = names.clone().filter(|it| is_key(it)).cloned().collect();
    if !by_key.is_empty() {
        return by_key;
    }
    let names = names.filter(|it| {
        let keys = bindings_of(set, it);
        let mut keys = keys.iter().map(|(.., it)| source_label(&it.source));
        has(it) || has(&pretty_name(it)) || keys.any(|key| has(&key))
    });
    names.cloned().collect()
}

fn ordinal(rank: usize) -> String {
    let suffix = match (rank % 100, rank % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{rank}{suffix}")
}

/// An action shows its keys, a context its position in priority order.
fn list_row(
    ui: &mut Ui,
    page: &InputPage,
    row: &Selected,
    is_chosen: bool,
    icons: &Icons,
    rank: usize,
    wrong: Option<&String>,
) -> bool {
    let style = ui.style();
    let palette = style.palette;
    let (kind, name) = match row {
        Selected::Action(name) => ("actions", name),
        Selected::Context(name) => ("contexts", name),
    };
    let rect = ui.allocate(Vec2::new(ui.available_size().x, ROW_H));
    let id = Id::new("input row").with((kind, name));
    let (resp, focused) = ui.named(kind, |ui| {
        ui.name_next(name);
        let resp = ui.interact_focusable(id, rect);
        if let Some(node) = ui.record(id, WidgetKind::Selectable, name, rect) {
            node.checked = Some(is_chosen);
        }
        resp
    });
    let round = style.rounding.widget;
    if is_chosen {
        ui.painter().selected_row(rect, round, &style);
    } else if resp.hovered {
        ui.painter().hovered_row(rect, round, &style);
    }
    let (text, dim) = match is_chosen {
        true => (palette.selection_text, palette.selection_text),
        false => (palette.text, palette.text_secondary),
    };
    let middle = rect.center().y;
    let mut right = rect.max.x - 6.0;
    if let (Some(_), Some(icon)) = (&wrong, icons.get("error")) {
        let center = Pos2::new(right - ICON * 0.5, middle);
        paint_icon(ui, *icon, center, ICON, own_colors(false));
    }
    if wrong.is_some() {
        right -= ICON + 4.0;
    }
    match row {
        Selected::Context(name) => {
            let priority = page.edited().context(name).map_or(0, |it| it.priority);
            let shown = ordinal(rank);
            let font = style.fonts.body;
            let mut painter = ui.painter();
            let size = painter.measure_text(&shown, font, None);
            right -= size.x;
            let at = Pos2::new(right, middle - size.y * 0.5);
            painter.text(at, &shown, font, dim, None);
            if resp.hovered {
                show_tooltip_for(
                    ui,
                    rect,
                    &format!(
                        "{} · Priority {priority}\nThe higher one goes first",
                        pretty_name(name)
                    ),
                );
            }
        }
        Selected::Action(name) => {
            let bindings = bindings_of(page.edited(), name);
            let sources: Vec<_> = bindings.into_iter().map(|(.., it)| it.source).collect();
            // The name needs room, too.
            let least = rect.min.x + 100.0;
            let labels = first_of_each_device(&sources);
            let mut widths: Vec<f32> = Vec::new();
            for label in &labels {
                let width = KeyCaps::new(label).width(ui) + 4.0;
                if right - widths.iter().sum::<f32>() - width < least {
                    break;
                }
                widths.push(width);
            }
            let rest = sources.len() - widths.len();
            if rest > 0 {
                let more = format!("+{rest}");
                let measure = |ui: &mut Ui, text: &str| {
                    ui.painter().measure_text(text, style.fonts.body, None).x
                };
                let width = measure(ui, &more) + 6.0;
                // The last one makes room for it.
                while right - widths.iter().sum::<f32>() - width < least {
                    if widths.pop().is_none() {
                        break;
                    }
                }
                let more = format!("+{}", sources.len() - widths.len());
                right -= width;
                line_at(ui, Pos2::new(right + 6.0, middle), &more, dim, width);
            }
            right -= widths.iter().sum::<f32>();
            let mut x = right + 4.0;
            for (label, width) in labels.iter().zip(&widths) {
                KeyCaps::new(label).paint(ui, Pos2::new(x, middle));
                x += width;
            }
            if sources.is_empty() {
                let label = "No key";
                let width = ui
                    .painter()
                    .measure_text(label, style.fonts.body, None)
                    .x
                    .ceil();
                right -= width;
                line_at(
                    ui,
                    Pos2::new(right, middle),
                    label,
                    palette.text_secondary,
                    width,
                );
            }
            if resp.hovered || focused {
                let keys = match sources.is_empty() {
                    true => "No key".to_string(),
                    false => keys_by_device(&sources),
                };
                // A key that does two things is allowed: here alone it is said.
                let warning = wrong.cloned().or_else(|| clash_of(page, name));
                let warning = warning.map_or(String::new(), |why| format!("\n{why}"));
                show_tooltip_for(ui, rect, &format!("{}\n{keys}{warning}", pretty_name(name)));
            }
        }
    }
    let at = Pos2::new(rect.min.x + 8.0, middle);
    line_at(ui, at, &pretty_name(name), text, right - 6.0 - at.x);
    resp.clicked
}

/// Another action that one of its keys does, too.
fn clash_of(page: &InputPage, action: &str) -> Option<String> {
    let bindings = bindings_of(page.edited(), action).into_iter();
    let mut clashes = bindings.filter_map(|(context, binding, it)| {
        let at = BindingAt {
            context,
            action: action.into(),
            binding,
        };
        let others = page.others_with(&at, &it.source);
        let other = pretty_name(others.first()?);
        Some(format!(
            "{} also triggers {other}",
            source_label(&it.source)
        ))
    });
    clashes.next()
}

/// A line of text whose middle is at the height of `at`, cut at `room`.
pub(super) fn line_at(ui: &mut Ui, at: Pos2, text: &str, color: Color, room: f32) {
    let font = ui.style().fonts.body;
    let shown = ui.painter().elide(text, font, room, Elide::End);
    let size = ui.painter().measure_text(&shown, font, None);
    let at = Pos2::new(at.x, at.y - size.y * 0.5);
    ui.painter().text(at, &shown, font, color, None);
}

// ── The right side ───────────────────────────────────────────────────────

/// The name as the title of the page, with the buttons for the whole of it. Returns whether
/// it gets another name, and whether it goes away.
fn heading(ui: &mut Ui, name: &str, icons: &Icons, renaming: bool) -> [bool; 2] {
    let title = pretty_name(name);
    let style = ui.style();
    let height = style.metrics.control_height;
    let row = ui.allocate(Vec2::new(ui.available_size().x, height));
    let place = Rect::from_min_size(
        Pos2::new(row.max.x - height, row.min.y),
        Vec2::splat(height),
    );
    let room = place.min.x - PAD - row.min.x;
    let (large, medium) = (super::settings_crusty::PAGE_TITLE, FontFamily::Medium);
    let title_area = Rect::from_min_size(row.min, Vec2::new(room, height));
    let id = ui.alloc_id("input title");
    ui.name_next("title");
    let (press, focus) = if renaming {
        (ui.interact(id, title_area), false)
    } else {
        ui.interact_focusable(id, title_area)
    };
    ui.record(id, WidgetKind::Button, &title, title_area);
    if press.hovered && !renaming {
        ui.painter()
            .hovered_row(title_area, style.rounding.widget, &style);
        show_tooltip_for(ui, title_area, &format!("Rename   F2\n{name}"));
    }
    if focus {
        ui.painter()
            .focus_ring(title_area, style.rounding.widget, &style);
    }
    let mut painter = ui.painter();
    let shown = painter.elide_family(&title, large, room, Elide::Middle, medium);
    let size = painter.measure_text_family(&shown, large, None, medium);
    let at = Pos2::new(row.min.x, row.center().y - size.y * 0.5);
    painter.text_family(at, &shown, large, style.palette.text, None, medium);
    if renaming {
        return [false, false];
    }
    let mut renames = press.clicked;
    let mut deletes = false;
    let menu = id.with("actions");
    ui.name_next("more");
    let button = Button::new("")
        .icon(icons.get("more").copied())
        .tooltip("Rename or delete")
        .ghost()
        .at(place)
        .show(ui);
    if button.clicked {
        Popup::toggle(ui, menu);
    }
    Popup::new(menu, place, 120.0).show(ui, |ui| {
        ui.name_next("Rename…");
        renames |= ui.menu_item_shortcut("Rename…", "F2", true);
        ui.name_next("delete");
        deletes = ui.menu_item_danger("Delete…", None, None);
    });
    [renames, deletes]
}

/// The bin after the last control of a row. With a `row` it shows while the pointer is in
/// that, or when Tab has reached it; its place is kept. What it takes away comes back with undo.
pub(super) fn trash_button(
    ui: &mut Ui,
    row: Option<Rect>,
    rect: Rect,
    name: &str,
    tip: &str,
    icons: &Icons,
) -> bool {
    let style = ui.style();
    let id = ui.alloc_id(("bin", name));
    ui.name_next(name);
    let (bin, focused) = ui.interact_focusable(id, rect);
    ui.record(id, WidgetKind::Button, tip, rect);
    let is_quiet = row.is_some_and(|row| !ui.contains_pointer(row.union(rect)));
    if is_quiet && !focused {
        return bin.clicked;
    }
    if bin.hovered {
        let round = style.rounding.widget;
        ui.painter().rect_filled(rect, round, style.palette.hover);
        show_tooltip_for(ui, rect, tip);
    }
    if focused {
        ui.painter().focus_ring(rect, style.rounding.widget, &style);
    }
    if let Some(icon) = icons.get("delete") {
        let tint = match bin.hovered {
            true => super::theme::Palette::invariant_status().error,
            false => style.palette.text_secondary,
        };
        paint_icon(ui, *icon, rect.center(), ICON, tint);
    }
    bin.clicked
}

fn advanced_title(
    triggers: &[crate::engine::input::trigger::InputTrigger],
    modifiers: usize,
) -> String {
    let mut title = String::from("Advanced");
    match triggers {
        [] => (),
        [one] => title.push_str(&format!(" · {}", trigger_label(one))),
        many => title.push_str(&format!(" · {} triggers", many.len())),
    }
    match modifiers {
        0 => (),
        1 => title.push_str(" · 1 modifier"),
        n => title.push_str(&format!(" · {n} modifiers")),
    }
    title
}

fn action_side(ui: &mut Ui, page: &mut InputPage, name: &str, icons: &Icons) {
    let Some(action) = page.edited().actions.get(name) else {
        return;
    };
    let value_type = action.value_type;
    let contexts = by_priority(page.edited());
    SectionTitle::new("Keys").first().show(ui);
    for context in contexts {
        let title = page.edited().contexts[context].name.clone();
        ui.named(&title, |ui| {
            context_bindings(ui, page, context, name, value_type, icons);
        });
    }
    if !page.edited().contexts.is_empty() {
        ui.add_space(PAD);
        if let Some(context) = add_key(ui, page.edited()) {
            page.listen(BindingAt {
                context,
                action: name.into(),
                binding: bindings_in(page.edited(), context, name).len(),
            });
        }
    }
    if page.edited().contexts.is_empty() {
        ui.add_space(PAD);
        let dim = ui.style().palette.text_secondary;
        let text = "Keys are in contexts, and there is none yet.";
        Label::new(text).color(dim).show(ui);
        ui.add_space(GAP);
        if Button::add(ui, "Add Context").show(ui).clicked {
            page.ask_for_name(Named::NewContext);
        }
    }

    ui.add_space(10.0);
    let goes_to = page.goes_to.take();
    let [to_trigger, to_modifier] = match &goes_to {
        Some(Place::Trigger(of, item)) if of == name => [Some(*item), None],
        Some(Place::Modifier(of, item)) if of == name => [None, Some(*item)],
        _ => [None, None],
    };
    let others: Vec<String> = page.edited().actions.keys().cloned().collect();
    let Some(action) = page.edited_mut().actions.get_mut(name) else {
        return;
    };
    let row = |label, help| {
        let row = FormRow::new(label).help(help).label_width(LABEL_W);
        row.max_field(360.0).no_reset()
    };
    row("Value type", "What the game gets").show(ui, |ui| {
        let value_type = &mut action.value_type;
        choice(ui, "input value", value_type, VALUE_TYPES, value_type_label);
    });

    ui.add_space(PAD);
    let value_type = action.value_type;
    explain(ui, value_type_help(value_type));
    let summary = advanced_title(&action.triggers, action.modifiers.len());
    let counted = |title: &str, count| {
        if count == 0 {
            title.to_owned()
        } else {
            format!("{title} · {count}")
        }
    };
    if !group_is_open(ui, advanced_id(name), "Advanced", &summary, false) {
        return;
    }
    ui.add_space(PAD);
    let start = ui.cursor();
    let label = "Block lower contexts";
    let blocks = "Lower-priority contexts don’t receive this key.";
    row(label, blocks).show(ui, |ui| {
        Checkbox::new(&mut action.consumes_input, "").show(ui);
    });
    label_toggles(ui, start, (LABEL_W, label), &mut action.consumes_input);
    ui.add_space(GAP);
    explain(ui, "Lower-priority contexts won’t receive the same key.");

    if group_is_open(
        ui,
        triggers_id(name),
        "Triggers",
        &counted("Action triggers", action.triggers.len()),
        action.triggers.len() == 1,
    ) {
        ui.named("Triggers", |ui| {
            ui.add_space(PAD);
            let hint = if action.triggers.len() >= 2 {
                "All of them must match at once"
            } else {
                "Triggers decide when the action starts, such as after a long press."
            };
            explain(ui, hint);
            trigger_list(ui, &mut action.triggers, name, &others, icons, to_trigger);
        });
    }
    ui.add_space(10.0);
    if group_is_open(
        ui,
        modifiers_id(name),
        "Modifiers",
        &counted("Action modifiers", action.modifiers.len()),
        false,
    ) {
        ui.named("Modifiers", |ui| {
            ui.add_space(PAD);
            explain(
                ui,
                "Modifiers change the value from all keys of this action.",
            );
            modifier_list(
                ui,
                &mut action.modifiers,
                value_type,
                icons,
                to_modifier,
                ModifiersOf::Action,
            );
        });
    }
}

/// Of a number, as in all settings.
const NUMBER_W: f32 = super::settings_rows::NUMBER_W;

/// What the row before it does, in line with its field.
fn explain(ui: &mut Ui, text: &str) {
    below(ui, LABEL_W, f32::MAX, |ui| Note::new(text).show(ui));
}

fn context_side(ui: &mut Ui, page: &mut InputPage, name: &str) {
    let set = page.edited_mut();
    let Some(context) = set.context_mut(name) else {
        return;
    };
    let row = FormRow::new("Priority").label_width(LABEL_W);
    let row = row.help("If two contexts use a key, the one with the higher number gets it");
    row.no_reset().show(ui, |ui| {
        DragValue::int(&mut context.priority, -1000..=1000)
            .range_line(false)
            .width(NUMBER_W)
            .show(ui);
    });
    ui.add_space(GAP);
    explain(ui, "The higher one goes first.");
    let mut entries: Vec<_> = context.entries.iter().collect();
    entries.sort_by(|a, b| name_order(&a.action_name, &b.action_name));
    SectionTitle::new("Actions with keys here").show(ui);
    if entries.is_empty() {
        Note::new("Choose an action on the left and add a key.").show(ui);
    }
    let mut selected = None;
    for entry in entries {
        let action = &entry.action_name;
        let room = ui.available_size().x;
        let start = LABEL_W;
        let mut x = start;
        let mut y = ROW_H * 0.5;
        let mut caps = Vec::new();
        for binding in &entry.bindings {
            let label = source_label(&binding.source);
            let width = KeyCaps::new(&label).width(ui);
            if x > start && x + width > room - PAD {
                x = start;
                y += ROW_H;
            }
            caps.push((label, Vec2::new(x, y)));
            x += width + GAP;
        }
        let rect = ui.allocate(Vec2::new(room, y + ROW_H * 0.5));
        let id = ui.alloc_id(("context action", action));
        let (resp, focused) = ui.interact_focusable(id, rect);
        ui.named("actions", |ui| {
            ui.record(id, WidgetKind::Selectable, action, rect);
        });
        let style = ui.style();
        if resp.hovered || focused {
            ui.painter()
                .hovered_row(rect, style.rounding.widget, &style);
        }
        line_at(
            ui,
            Pos2::new(rect.min.x + PAD, rect.min.y + ROW_H * 0.5),
            &pretty_name(action),
            style.palette.text,
            start - PAD * 2.0,
        );
        for (label, offset) in caps {
            KeyCaps::new(&label).paint(ui, rect.min + offset);
        }
        if resp.hovered || focused {
            let sources: Vec<_> = entry.bindings.iter().map(|it| it.source.clone()).collect();
            show_tooltip_for(ui, rect, &format!("{action}\n{}", keys_by_device(&sources)));
        }
        if resp.clicked {
            selected = Some(action.clone());
        }
    }
    if let Some(action) = selected {
        page.select(&action);
    }
}

/// The keys of the action in this context.
pub(super) fn bindings_in<'a>(
    set: &'a InputActionSet,
    context: usize,
    action: &str,
) -> &'a [EnhancedBinding] {
    let mut entries = set.contexts[context].entries.iter();
    let entry = entries.find(|it| it.action_name == action);
    entry.map_or(&[], |entry| &entry.bindings)
}

/// The button that adds a key, which asks for the context if there is more than one. Returns
/// the place of the one that gets it.
fn add_key(ui: &mut Ui, set: &InputActionSet) -> Option<usize> {
    let contexts = by_priority(set);
    let id = ui.alloc_id("add key");
    let button = Button::add(ui, "Add Key").open(Popup::is_open(ui, id));
    ui.name_next("Add Key");
    let button = button.tooltip("Then press the key or the button").show(ui);
    if let [only] = contexts[..] {
        return button.clicked.then_some(only);
    }
    if button.clicked {
        Popup::toggle(ui, id);
    }
    let mut chosen = None;
    Popup::new(id, button.rect, 200.0).show(ui, |ui| {
        ui.named("Add Key", |ui| {
            ui.menu_group_header("In which context?");
            for at in contexts {
                let context = &set.contexts[at];
                let mut is_chosen = false;
                ui.name_next(&context.name);
                let row = SelectableValue::new(&mut is_chosen, true, pretty_name(&context.name));
                if row.show(ui).clicked {
                    chosen = Some(at);
                }
            }
        });
    });
    chosen
}

/// The keys of the action in one context, if it has some there.
fn context_bindings(
    ui: &mut Ui,
    page: &mut InputPage,
    context: usize,
    action: &str,
    value_type: InputValueType,
    icons: &Icons,
) {
    let set = page.edited();
    let bindings = bindings_in(set, context, action).to_vec();

    let at = |binding| BindingAt {
        context,
        action: action.into(),
        binding,
    };
    let new = Some(at(bindings.len()));
    let is_new = page.listening.as_ref().map(|it| &it.binding) == new.as_ref();
    let is_new = is_new || page.picking == new;
    if bindings.is_empty() && !is_new {
        return;
    }
    let mut removed = None;
    for (index, before) in bindings.iter().enumerate() {
        let mut binding = before.clone();
        ui.named(&format!("binding {}", index + 1), |ui| {
            if binding_row(ui, page, at(index), Some(&mut binding), value_type, icons) {
                removed = Some(index);
            }
        });
        if binding != *before {
            let entries = &mut page.edited_mut().contexts[context].entries;
            let entry = entries.iter_mut().find(|it| it.action_name == action);
            if let Some(place) = entry.and_then(|entry| entry.bindings.get_mut(index)) {
                *place = binding;
            }
        }
    }
    if page.picking == new && !new.as_ref().is_some_and(|it| is_picking(ui, it)) {
        page.picking = None;
    }
    if is_new {
        ui.named("new binding", |ui| {
            binding_row(ui, page, at(bindings.len()), None, value_type, icons);
        });
    }
    if let Some(index) = removed {
        let entries = &mut page.edited_mut().contexts[context].entries;
        if let Some(entry) = entries.iter_mut().find(|it| it.action_name == action) {
            entry.bindings.remove(index);
        }
        entries.retain(|it| it.action_name != action || !it.bindings.is_empty());
        page.stop_listening();
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn list_errors() {
        use crate::engine::input::enhanced_action::InputActionDefinition;
        let mut set = InputActionSet::new();
        set.add_action("", InputActionDefinition::new(InputValueType::Digital));
        let errors = row_errors(&set);
        assert!(errors.contains_key(&Selected::Action(String::new())));
        assert!(!errors.contains_key(&Selected::Context(String::new())));
    }

    use super::*;
    #[test]
    fn context_order_and_advanced_summaries() {
        use crate::engine::input::trigger::InputTrigger::{Pressed, Released};
        assert_eq!(
            [1, 2, 3, 11, 12, 13, 21].map(ordinal),
            ["1st", "2nd", "3rd", "11th", "12th", "13th", "21st"]
        );
        assert_eq!(advanced_title(&[Pressed], 0), "Advanced · Pressed");
        assert_eq!(
            advanced_title(&[Pressed, Released], 1),
            "Advanced · 2 triggers · 1 modifier"
        );
    }

    #[test]
    fn numbers_inside_action_names_sort_numerically() {
        let mut names = [
            "Extra 20",
            "Extra 2",
            "Extra 11",
            "Extra 1",
            "Extra 1a3",
            "Extra 1a20",
        ];
        names.sort_by(|a, b| name_order(a, b));
        assert_eq!(
            names,
            [
                "Extra 1",
                "Extra 1a3",
                "Extra 1a20",
                "Extra 2",
                "Extra 11",
                "Extra 20"
            ]
        );
    }
}
