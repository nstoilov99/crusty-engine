//! Project Settings ▸ Input: the actions at the left, and at the right the keys of the one
//! that is chosen.
//!
//! Its state is in `input_page`; `input_labels` is what the rows call things.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::MouseButton as CMouseButton;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    show_tooltip_for, Button, Checkbox, CollapsingHeader, DragValue, EmptyState, FormRow, KeyCaps,
    Label, Note, Popup, ScrollArea, SearchField, SectionTitle, SelectableValue,
};

use super::dialogs_crusty::{name_dialog, NameAnswer, NameState};
use super::icons::paint_icon;
use super::input_labels::{
    all_sources, curve_label, device_label, modifier_help, modifier_label, pretty_name,
    source_label, trigger_help, trigger_label, value_type_label, SWIZZLE_ORDERS, VALUE_TYPES,
};
use super::input_page::{BindingAt, InputPage, Named, Selected, CHANGED_OUTSIDE};
use super::pick_list::{Pick, PickField, PickList, Picked, Picture};
use super::row_layout::axis_colors;
use super::settings_crusty::scrolling;
use super::settings_rows::choice;
use crate::engine::input::action::{InputSource, MouseButton};
use crate::engine::input::enhanced_action::{EnhancedBinding, InputActionSet};
use crate::engine::input::input_file::INPUT_FILE;
use crate::engine::input::modifier::{CurveType, DeadZoneKind, InputModifier, SwizzleOrder};
use crate::engine::input::trigger::InputTrigger;
use crate::engine::input::value::InputValueType;
use crate::engine::utils::file_manager::{reveal, REVEAL_LABEL};

type Icons = HashMap<String, TextureId>;

const LIST_W: f32 = 250.0;
const ROW_H: f32 = 24.0;
const ICON: f32 = 16.0;
const PAD: f32 = 8.0;
const GAP: f32 = 4.0;
/// Of the labels at the right side.
const LABEL_W: f32 = 130.0;
const FIELD_W: f32 = 260.0;
/// Of the names of the devices, with the button before them.
const DEVICE_W: f32 = 84.0;
const SLOT_W: f32 = 150.0;
const NUMBER_W: f32 = 58.0;

const TIGHT: UiOptions = UiOptions {
    padding: Vec2::ZERO,
    spacing: 0.0,
};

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
    let detail = Rect::from_min_max(Pos2::new(split + line, area.min.y), area.max);

    let shown = page.shown();
    left_side(ui, list, page, shown.as_ref(), icons);
    match shown {
        Some(Selected::Action(name)) => {
            let id = Id::new("input action").with(&name);
            scrolling(ui, detail, id, |ui| {
                ui.named("action", |ui| action_side(ui, page, &name, icons));
            });
        }
        Some(Selected::Context(name)) => {
            let id = Id::new("input context").with(&name);
            scrolling(ui, detail, id, |ui| {
                ui.named("context", |ui| context_side(ui, page, &name, icons));
            });
        }
        None => {
            let empty = EmptyState::new("No actions yet")
                .hint("An action is something that a player does, such as Jump. Keys lead to it.")
                .icon(icons.get("input-mapping").copied())
                .button(Button::new("New action"));
            if ui.named("empty", |ui| empty.show(ui, detail)) {
                page.ask_for_name(Named::NewAction);
            }
        }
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
            let theirs = Button::new("Use the file").tooltip("Your changes on this page go away");
            if theirs.show(ui).clicked {
                page.revert();
            }
            let mine = Button::new("Keep mine").tooltip("The next save replaces the file");
            if mine.show(ui).clicked {
                page.keep_edits();
            }
        });
    });
    bar.max.y
}

/// The dialogs of the page. Before the window, which reads the same keys.
pub(super) fn input_page_dialogs(ui: &mut Ui, page: &mut InputPage) {
    let Some(mut naming) = page.naming.take() else {
        return;
    };
    let (title, does) = match naming.what {
        Named::NewAction => ("New action", "Create"),
        Named::Action(_) => ("Rename action", "Rename"),
        Named::NewContext => ("New context", "Create"),
        Named::Context(_) => ("Rename context", "Rename"),
    };
    let answer = name_dialog(
        ui,
        [title, does, "Name"],
        &mut naming,
        |naming| (&mut naming.name, &mut naming.just_opened),
        |naming| match naming.name.trim() {
            "" => NameState::Incomplete,
            _ if page.is_taken(naming) => {
                NameState::Blocked("Another one has this name.".to_string())
            }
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
        padding: Vec2::splat(PAD),
        spacing: GAP,
    };
    let id = Id::new("input list");
    ui.run_at(area, Direction::TopDown, id, options, |ui| {
        let width = ui.available_size().x;
        let new = Button::new("New action")
            .icon(icons.get("add").copied())
            .min_size(Vec2::new(width, ui.style().metrics.control_height));
        if new.show(ui).clicked {
            page.ask_for_name(Named::NewAction);
        }
        SearchField::new(&mut page.search, "Search actions and keys")
            .name("search actions")
            .show(ui);
        let height = ui.available_size().y;
        let scroll = ScrollArea::new(height).auto_shrink(false).inset(0.0);
        scroll.spacing(0.0).show(ui, |ui| {
            let found = found_actions(page);
            if found.is_empty() && !page.search.is_empty() {
                let dim = ui.style().palette.text_secondary;
                Label::new("No action or key is called this.")
                    .color(dim)
                    .show(ui);
            }
            for name in found {
                let row = Selected::Action(name);
                if list_row(ui, page, &row, shown == Some(&row), icons) {
                    page.selected = Some(row);
                }
            }
            if !page.search.is_empty() {
                return;
            }
            contexts(ui, page, shown, icons);
        });
    });
}

fn contexts(ui: &mut Ui, page: &mut InputPage, shown: Option<&Selected>, icons: &Icons) {
    ui.add_space(GAP);
    let title = SectionTitle::new("Contexts").show(ui);
    let about = "When the keys work: global always, gameplay while it is played. The game turns \
                 the others on by their names";
    if ui.contains_pointer(title) {
        show_tooltip_for(ui, title, about);
    }
    let size = Vec2::splat(ROW_H);
    let at = Pos2::new(title.max.x - size.x, title.max.y - size.y);
    let new = Button::new("")
        .icon(icons.get("add").copied())
        .ghost()
        .tooltip("New context\u{2026}")
        .at(Rect::from_min_size(at, size));
    ui.name_next("New context");
    if new.show(ui).clicked {
        page.ask_for_name(Named::NewContext);
    }
    for at in by_priority(page.edited()) {
        let row = Selected::Context(page.edited().contexts[at].name.clone());
        if list_row(ui, page, &row, shown == Some(&row), icons) {
            page.selected = Some(row);
        }
    }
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

/// Those that the search finds, by their name or by one of their keys.
fn found_actions(page: &InputPage) -> Vec<String> {
    let wanted = page.search.trim().to_lowercase();
    let set = page.edited();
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

/// Returns whether it was clicked. An action shows its keys, a context its priority.
fn list_row(ui: &mut Ui, page: &InputPage, row: &Selected, is_chosen: bool, icons: &Icons) -> bool {
    let style = ui.style();
    let palette = style.palette;
    let (kind, name) = match row {
        Selected::Action(name) => ("actions", name),
        Selected::Context(name) => ("contexts", name),
    };
    let rect = ui.allocate(Vec2::new(ui.available_size().x, ROW_H));
    let id = Id::new("input row").with((kind, name));
    let resp = ui.named(kind, |ui| {
        ui.name_next(name);
        let resp = ui.interact(id, rect);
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
    match row {
        Selected::Context(name) => {
            let priority = page.edited().context(name).map_or(0, |it| it.priority);
            let shown = format!("priority {priority}");
            let width = ui.painter().measure_text(&shown, style.fonts.body, None).x;
            right -= width;
            line_at(ui, Pos2::new(right, middle), &shown, dim, width + 1.0);
        }
        Selected::Action(name) => {
            let bindings = bindings_of(page.edited(), name);
            let clash = bindings.iter().find_map(|(context, at, binding)| {
                let at = BindingAt {
                    context: *context,
                    action: name.clone(),
                    binding: *at,
                };
                let others = page.others_with(&at, &binding.source);
                let other = pretty_name(others.first()?);
                Some(format!(
                    "{} also does {other}",
                    source_label(&binding.source)
                ))
            });
            if let (Some(_), Some(icon)) = (&clash, icons.get("warning")) {
                let warning = super::theme::Palette::invariant_status().warning;
                let center = Pos2::new(right - ICON * 0.5, middle);
                paint_icon(ui, *icon, center, ICON, warning);
                right -= ICON + 4.0;
            }
            // The first ones: the name needs room, too.
            let least = rect.min.x + 100.0;
            let labels: Vec<String> = bindings
                .iter()
                .map(|(.., binding)| source_label(&binding.source))
                .collect();
            let mut widths: Vec<f32> = Vec::new();
            for label in &labels {
                let width = KeyCaps::new(label).width(ui) + 4.0;
                if right - widths.iter().sum::<f32>() - width < least {
                    break;
                }
                widths.push(width);
            }
            right -= widths.iter().sum::<f32>();
            let mut x = right + 4.0;
            for (label, width) in labels.iter().zip(&widths) {
                KeyCaps::new(label).paint(ui, Pos2::new(x, middle));
                x += width;
            }
            if labels.is_empty() {
                let width = ui
                    .painter()
                    .measure_text("No key", style.fonts.body, None)
                    .x;
                right -= width;
                line_at(ui, Pos2::new(right, middle), "No key", dim, width + 1.0);
            }
            if resp.hovered {
                let keys = match labels.is_empty() {
                    true => "No key yet".to_string(),
                    false => labels.join(", "),
                };
                let clash = clash.map_or(String::new(), |clash| format!("\n{clash}"));
                show_tooltip_for(ui, rect, &format!("{name}\n{keys}{clash}"));
            }
        }
    }
    let at = Pos2::new(rect.min.x + 8.0, middle);
    line_at(ui, at, &pretty_name(name), text, right - 6.0 - at.x);
    resp.clicked
}

/// A line of text whose middle is at the height of `at`, cut at `room`.
fn line_at(ui: &mut Ui, at: Pos2, text: &str, color: Color, room: f32) {
    let font = ui.style().fonts.body;
    let shown = ui.painter().elide(text, font, room, Elide::End);
    let size = ui.painter().measure_text(&shown, font, None);
    let at = Pos2::new(at.x, at.y - size.y * 0.5);
    ui.painter().text(at, &shown, font, color, None);
}

// ── The right side ───────────────────────────────────────────────────────

/// The title with the buttons for the whole of it. Returns whether it goes away.
fn heading(ui: &mut Ui, name: &str, icons: &Icons, rename: &str, delete: &str) -> [bool; 2] {
    let title = pretty_name(name);
    let line = SectionTitle::new(&title).first();
    // What the code calls it, if that is not the same.
    let title = match title.eq_ignore_ascii_case(name) {
        true => line.show(ui),
        false => line.note(name).show(ui),
    };
    let height = title.height();
    let trash = Rect::from_min_size(
        Pos2::new(title.max.x - height, title.min.y),
        Vec2::splat(height),
    );
    let deletes = trash_button(ui, trash, "delete", delete, icons);
    let button = Button::new("Rename\u{2026}").tooltip(rename);
    let width = button.desired_size(ui).x;
    let at = Pos2::new(trash.min.x - PAD - width, title.min.y);
    let place = Rect::from_min_size(at, Vec2::new(width, height));
    let renames = button.at(place).show(ui).clicked;
    ui.add_space(GAP);
    [renames, deletes]
}

/// Quiet until the pointer is on it. What it takes away comes back with undo.
fn trash_button(ui: &mut Ui, rect: Rect, name: &str, tip: &str, icons: &Icons) -> bool {
    let tint = match ui.contains_pointer(rect) {
        true => super::theme::Palette::invariant_status().error,
        false => ui.style().palette.text_secondary,
    };
    ui.name_next(name);
    let button = Button::new("").icon(icons.get("delete").copied()).ghost();
    let button = button.icon_tint(tint).tooltip(tip).takes_focus(false);
    button.at(rect).show(ui).clicked
}

fn action_side(ui: &mut Ui, page: &mut InputPage, name: &str, icons: &Icons) {
    let rename = "Graphs and the game find an action by its name";
    let [renames, deletes] = heading(ui, name, icons, rename, "Delete this action and its keys");
    if renames {
        page.ask_for_name(Named::Action(name.into()));
    }
    if deletes {
        page.edited_mut().remove_action(name);
        return;
    }
    let Some(action) = page.edited_mut().actions.get_mut(name) else {
        return;
    };
    let row = |label, help| {
        let row = FormRow::new(label).help(help).label_width(LABEL_W);
        row.max_field(FIELD_W).no_reset()
    };
    let help = "What the game gets: whether it happens, or how far along so many axes";
    row("Gives", help).show(ui, |ui| {
        let value_type = &mut action.value_type;
        choice(ui, "input value", value_type, VALUE_TYPES, value_type_label);
    });
    ui.add_space(GAP);
    let help = "The keys of this action do nothing else in contexts with a lower priority";
    row("Only this action", help).show(ui, |ui| {
        Checkbox::new(&mut action.consumes_input, "").show(ui);
    });
    let value_type = action.value_type;

    for context in by_priority(page.edited()) {
        let title = page.edited().contexts[context].name.clone();
        ui.named(&title, |ui| {
            context_bindings(ui, page, context, name, value_type, icons);
        });
    }
    if page.edited().contexts.is_empty() {
        ui.add_space(PAD);
        let dim = ui.style().palette.text_secondary;
        let text = "Keys are in contexts, and there is none yet.";
        Label::new(text).color(dim).show(ui);
        ui.add_space(PAD);
        if Button::new("New context").show(ui).clicked {
            page.ask_for_name(Named::NewContext);
        }
    }

    ui.add_space(PAD);
    let Some(action) = page.edited_mut().actions.get(name) else {
        return;
    };
    let count = action.triggers.len() + action.modifiers.len();
    let others: Vec<String> = page.edited().actions.keys().cloned().collect();
    ui.name_next("When and how");
    CollapsingHeader::new(match count {
        0 => "When and how".to_string(),
        count => format!("When and how ({count})"),
    })
    .id(Id::new("when and how").with(name))
    .show(ui, |ui| {
        if let Some(action) = page.edited_mut().actions.get_mut(name) {
            ui.named("triggers", |ui| {
                trigger_list(ui, &mut action.triggers, &others, icons);
            });
            ui.add_space(PAD);
            ui.named("modifiers", |ui| {
                modifier_list(ui, &mut action.modifiers, value_type, icons);
            });
        }
    });
}

fn context_side(ui: &mut Ui, page: &mut InputPage, name: &str, icons: &Icons) {
    let rename = "The game turns a context on by its name";
    let delete = "Delete this context and the keys in it";
    let [renames, deletes] = heading(ui, name, icons, rename, delete);
    if renames {
        page.ask_for_name(Named::Context(name.into()));
    }
    let set = page.edited_mut();
    if deletes {
        set.contexts.retain(|context| context.name != name);
        return;
    }
    let Some(context) = set.context_mut(name) else {
        return;
    };
    let row = FormRow::new("Priority").label_width(LABEL_W);
    let help = "Contexts with a higher number get a key first";
    let row = row.help(help).max_field(FIELD_W).no_reset();
    row.show(ui, |ui| {
        let width = ui.available_size().x;
        DragValue::int(&mut context.priority, -1000..=1000)
            .range_line(false)
            .width(width)
            .show(ui);
    });
    let actions: Vec<String> = context
        .entries
        .iter()
        .map(|entry| entry.action_name.clone())
        .collect();
    SectionTitle::new("Actions with keys here").show(ui);
    if actions.is_empty() {
        let dim = ui.style().palette.text_secondary;
        let text = "None yet: choose an action at the left, and add a key to it.";
        Label::new(text).color(dim).show(ui);
    }
    for action in actions {
        let row = Selected::Action(action);
        if list_row(ui, page, &row, false, icons) {
            page.selected = Some(row);
        }
    }
}

/// The keys of the action in one context.
fn context_bindings(
    ui: &mut Ui,
    page: &mut InputPage,
    context: usize,
    action: &str,
    value_type: InputValueType,
    icons: &Icons,
) {
    let set = page.edited();
    let entries = &set.contexts[context].entries;
    let entry = entries.iter().find(|it| it.action_name == action);
    let bindings = entry.map_or_else(Vec::new, |entry| entry.bindings.clone());
    let title = format!("In {}", pretty_name(&set.contexts[context].name));
    let title = SectionTitle::new(&title);
    let title = match bindings.is_empty() {
        true => title.note("no key"),
        false => title,
    };
    let title = title.show(ui);
    let button = Button::new("Add key").icon(icons.get("add").copied());
    let button = button.ghost().tooltip("Then press the key or the button");
    let size = Vec2::new(button.desired_size(ui).x, ui.style().metrics.control_height);
    let at = title.max - size;
    let place = Rect::from_min_size(at, size);
    let adds = button.at(place).show(ui).clicked;
    ui.add_space(GAP);

    let at = |binding| BindingAt {
        context,
        action: action.into(),
        binding,
    };
    if adds {
        page.listen(at(bindings.len()));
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
    let is_new = page.listening.as_ref().map(|it| &it.binding) == Some(&at(bindings.len()));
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

/// `None` is a binding that is there once it has heard its key. Returns whether it is to go
/// away.
fn binding_row(
    ui: &mut Ui,
    page: &mut InputPage,
    at: BindingAt,
    mut binding: Option<&mut EnhancedBinding>,
    value_type: InputValueType,
    icons: &Icons,
) -> bool {
    let style = ui.style();
    let palette = style.palette;
    let height = style.metrics.control_height;
    let id = Id::new("input binding").with((at.context, &at.action, at.binding));
    let waits = page.listening.as_ref().map(|it| &it.binding) == Some(&at);
    let row = ui.allocate(Vec2::new(ui.available_size().x, height));
    let middle = row.center().y;
    let place =
        |x: f32, width: f32| Rect::from_min_size(Pos2::new(x, row.min.y), Vec2::new(width, height));

    // The fold for the modifiers: open at once if there are some.
    let fold = id.with("fold");
    let mut is_open = binding.as_ref().is_some_and(|binding| {
        let memory = &mut ui.ctx_mut().memory;
        *memory.data_get_or_insert_with(fold, || !binding.modifiers.is_empty())
    });
    if binding.is_some() {
        let icon = if is_open { "caret-down" } else { "caret-right" };
        let button = Button::new("").icon(icons.get(icon).copied()).ghost();
        let button = button.icon_tint(palette.text_secondary).takes_focus(false);
        ui.name_next("details");
        let button = button.tooltip("What happens to its value first");
        if button.at(place(row.min.x, 20.0)).show(ui).clicked {
            is_open = !is_open;
            ui.ctx_mut().memory.data_insert(fold, is_open);
        }
    }
    let device = binding
        .as_ref()
        .map_or("New", |it| device_label(&it.source));
    let device_at = Pos2::new(row.min.x + 22.0, middle);
    let dim = palette.text_secondary;
    line_at(ui, device_at, device, dim, DEVICE_W - 26.0);

    let slot = place(row.min.x + DEVICE_W, SLOT_W);
    source_slot(ui, slot, id, binding.as_deref_mut(), waits);
    if waits {
        ui.ctx_mut().memory.data_insert(slot_id(), slot);
    }

    let mut x = slot.max.x + PAD;
    if waits {
        let button = Button::new("Cancel").at(place(x, 70.0));
        if button.show(ui).clicked {
            page.stop_listening();
        }
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_space(DEVICE_W);
            let hint = "Press a key or a gamepad button. For a mouse button, click in the field \
                        with it. A click elsewhere cancels.";
            Label::new(hint).color(dim).show(ui);
        });
        ui.add_space(PAD);
        return false;
    }
    let Some(binding) = binding else {
        return false;
    };
    let numbers = match value_type {
        InputValueType::Digital => 0,
        InputValueType::Axis1D => 1,
        InputValueType::Axis2D | InputValueType::Axis3D => 2,
    };
    let (x_value, y_value) = &mut binding.axis_contribution;
    let axes = [("x", "X", x_value), ("y", "Y", y_value)];
    for (at, (axis, letter, value)) in axes.into_iter().enumerate().take(numbers) {
        let area = place(x, NUMBER_W);
        ui.run_at(area, Direction::LeftToRight, id.with(axis), TIGHT, |ui| {
            ui.name_next(axis);
            let field = DragValue::new(value)
                .range(-10.0..=10.0)
                .speed(0.05)
                .decimals(2)
                .min_decimals(0)
                .axis(letter, axis_colors()[at])
                .range_line(false)
                .width(NUMBER_W)
                .show(ui);
            if field.hovered {
                let tip = "So much goes to this axis while the key is down";
                show_tooltip_for(ui, field.rect, tip);
            }
        });
        x += NUMBER_W + GAP;
    }
    let rebind = Button::new("Rebind").tooltip("Then press the new key or button");
    let width = rebind.desired_size(ui).x;
    if rebind.at(place(x, width)).show(ui).clicked {
        page.listen(at.clone());
    }
    x += width + GAP;
    let removes = trash_button(ui, place(x, height), "remove", "Remove this key", icons);
    ui.add_space(GAP);

    let others = page.others_with(&at, &binding.source);
    if !others.is_empty() {
        let others: Vec<String> = others.into_iter().map(pretty_name).collect();
        let text = format!("The same key does {} here, too.", others.join(" and "));
        ui.horizontal(|ui| {
            ui.add_space(DEVICE_W);
            Note::new(&text).warning().show(ui);
        });
        ui.add_space(GAP);
    }
    if is_open {
        ui.horizontal(|ui| {
            ui.add_space(22.0);
            ui.vertical(|ui| {
                ui.named_in(&["details", "modifiers"], |ui| {
                    modifier_list(ui, &mut binding.modifiers, value_type, icons);
                });
            });
        });
        ui.add_space(PAD);
    }
    removes
}

/// Where the slot was in the last frame in which it waited.
fn slot_id() -> Id {
    Id::new("input slot that waits")
}

/// The key of a binding, over the list of all there are.
fn source_slot(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    binding: Option<&mut EnhancedBinding>,
    waits: bool,
) {
    let list = id.with("list");
    let label = binding.as_ref().map(|it| source_label(&it.source));
    let label = label.unwrap_or_default();
    let palette = ui.style().palette;
    let field = PickField {
        id: list,
        rect,
        name: "input",
        script_value: &label,
        shown: if waits { "Press a key\u{2026}" } else { "" },
        color: palette.text,
        picture: None,
        note: None,
        waits,
    };
    if waits {
        // A click in it is the button to bind, and not one for the list.
        Popup::close(ui, list);
        let was_open = ui.ctx().input.pointer_pressed;
        field.show(ui);
        if was_open {
            Popup::close(ui, list);
        }
        return;
    }
    field.show(ui);
    let at = Pos2::new(rect.min.x + 6.0, rect.center().y);
    KeyCaps::new(&label).paint(ui, at);
    let (Some(binding), true) = (binding, Popup::is_open(ui, list)) else {
        return;
    };
    let picks: Vec<Pick<InputSource>> = all_sources()
        .into_iter()
        .map(|(group, source)| Pick {
            name: source_label(&source),
            note: None,
            picture: Picture::Icon(None),
            widget: source_label(&source),
            words: String::new(),
            group: group.into(),
            blocked: None,
            key: source,
        })
        .collect();
    let shown = PickList {
        id: list,
        anchor: rect,
        nothing: None,
        hint: "Search keys and buttons",
        empty: "No key or button is called this",
        chip: None,
        mixed: false,
        rows: 12,
    };
    let current = binding.source.clone();
    if let Some(Picked::This(source)) = shown.show(ui, &picks, Some(&current), |_, _| {}) {
        binding.source = source;
    }
}

/// While a binding waits, a press in its slot is what it waits for, and one elsewhere is a
/// no.
fn hear_mouse(ui: &mut Ui, page: &mut InputPage) {
    if page.listening.is_none() {
        return;
    }
    let Some(pressed) = ui.ctx().input.button_presses.first().copied() else {
        return;
    };
    let slot = ui.ctx().memory.data_get::<Rect>(slot_id()).copied();
    let is_in_slot = slot.is_some_and(|slot| ui.contains_pointer(slot));
    match crusty_button_to_mouse(pressed).filter(|_| is_in_slot) {
        Some(button) => {
            page.hear(InputSource::MouseButton(button));
        }
        None => page.stop_listening(),
    }
}

fn crusty_button_to_mouse(b: CMouseButton) -> Option<MouseButton> {
    match b {
        CMouseButton::Primary => Some(MouseButton::Left),
        CMouseButton::Secondary => Some(MouseButton::Right),
        CMouseButton::Middle => Some(MouseButton::Middle),
        CMouseButton::Back => Some(MouseButton::Back),
        CMouseButton::Forward => Some(MouseButton::Forward),
        CMouseButton::Other(_) => None,
    }
}

// ── Modifiers and triggers ───────────────────────────────────────────────

/// A button that adds one of `options`, which it shows when it is clicked. Each is a name
/// and what it is for.
fn add_menu(
    ui: &mut Ui,
    label: &str,
    options: &[(&'static str, &'static str)],
    icons: &Icons,
) -> Option<usize> {
    let id = ui.alloc_id(("add menu", label));
    let button = Button::new(label).icon(icons.get("add").copied());
    ui.name_next("add");
    let button = button.show(ui);
    if button.clicked {
        Popup::toggle(ui, id);
    }
    let mut chosen = None;
    Popup::new(id, button.rect, 220.0).show(ui, |ui| {
        ui.named("add", |ui| {
            for (at, (name, help)) in options.iter().enumerate() {
                let mut is_chosen = false;
                let row = SelectableValue::new(&mut is_chosen, true, *name).show(ui);
                if row.hovered {
                    show_tooltip_for(ui, row.rect, help);
                }
                if row.clicked {
                    chosen = Some(at);
                }
            }
        });
    });
    chosen
}

/// Rows of a list, each with the button that takes it out: `1/Dead zone/lower`, `1/remove`, `add`.
fn list_of<T>(
    ui: &mut Ui,
    items: &mut Vec<T>,
    words: impl Fn(&T) -> [&'static str; 2],
    fields: impl Fn(&mut Ui, &mut T),
    icons: &Icons,
) {
    let mut removed = None;
    for (at, item) in items.iter_mut().enumerate() {
        ui.named(&(at + 1).to_string(), |ui| {
            let [label, help] = words(item);
            let height = ui.style().metrics.control_height;
            let start = ui.cursor();
            let row = FormRow::new(label).help(help).label_width(LABEL_W);
            row.no_reset().max_field(FIELD_W).show(ui, |ui| {
                fields(ui, item);
            });
            let at_end = start + Vec2::new(LABEL_W + FIELD_W + 3.0 * GAP, 0.0);
            let trash = Rect::from_min_size(at_end, Vec2::splat(height));
            if trash_button(ui, trash, "remove", "Remove", icons) {
                removed = Some(at);
            }
        });
        ui.add_space(GAP);
    }
    if let Some(at) = removed {
        items.remove(at);
    }
}

fn modifier_list(
    ui: &mut Ui,
    modifiers: &mut Vec<InputModifier>,
    value_type: InputValueType,
    icons: &Icons,
) {
    let words = |it: &InputModifier| [modifier_label(it), modifier_help(it)];
    let fields = |ui: &mut Ui, it: &mut InputModifier| modifier_fields(ui, it, value_type);
    list_of(ui, modifiers, words, fields, icons);
    let all = [
        InputModifier::Negate {
            x: true,
            y: false,
            z: false,
        },
        InputModifier::Scale {
            factor: glam::Vec3::ONE,
        },
        InputModifier::DeadZone {
            lower: 0.15,
            upper: 0.95,
            kind: DeadZoneKind::Radial,
        },
        InputModifier::Smooth {
            speed: 10.0,
            previous: None,
        },
        InputModifier::ResponseCurve {
            curve: CurveType::Linear,
        },
        InputModifier::Clamp {
            min: glam::Vec3::splat(-1.0),
            max: glam::Vec3::splat(1.0),
        },
        InputModifier::Swizzle {
            order: SwizzleOrder::YXZ,
        },
    ];
    let names = all
        .each_ref()
        .map(|it| (modifier_label(it), modifier_help(it)));
    if let Some(at) = add_menu(ui, "Add modifier", &names, icons) {
        modifiers.extend(all.into_iter().nth(at));
    }
}

/// A number of a row that has room for `count` of them.
fn small_number(ui: &mut Ui, name: &str, value: &mut f32, count: usize) -> bool {
    let gaps = 6.0 * (count - 1) as f32;
    let width = ((FIELD_W - gaps) / count as f32).floor();
    ui.name_next(name);
    let mut field = DragValue::new(value).speed(0.02).decimals(2);
    if let Some(axis) = ["x", "y", "z"].iter().position(|axis| *axis == name) {
        field = field.axis(name.to_uppercase(), axis_colors()[axis]);
    }
    let field = field.min_decimals(0).width(width).show_full(ui);
    if field.response.hovered && name.len() > 1 {
        show_tooltip_for(ui, field.response.rect, name);
    }
    field.changed
}

fn modifier_fields(ui: &mut Ui, modifier: &mut InputModifier, value_type: InputValueType) {
    let axes = match value_type {
        InputValueType::Digital | InputValueType::Axis1D => 1,
        InputValueType::Axis2D => 2,
        InputValueType::Axis3D => 3,
    };
    match modifier {
        InputModifier::Negate { x, y, z } => {
            let all = [(x, "x"), (y, "y"), (z, "z")];
            for (on, axis) in all.into_iter().take(axes) {
                Checkbox::new(on, axis).show(ui);
            }
        }
        InputModifier::DeadZone { lower, upper, kind } => {
            for (name, value) in [("lower", lower), ("upper", upper)] {
                small_number(ui, name, value, 4);
                *value = value.clamp(0.0, 1.0);
            }
            ui.named_field("kind", |ui| {
                let kinds = [DeadZoneKind::Radial, DeadZoneKind::PerAxis];
                choice(ui, "dead zone", kind, &kinds, |kind| match kind {
                    DeadZoneKind::Radial => "Round",
                    DeadZoneKind::PerAxis => "Each axis",
                });
            });
        }
        InputModifier::Scale { factor } => {
            let all = [
                ("x", &mut factor.x),
                ("y", &mut factor.y),
                ("z", &mut factor.z),
            ];
            for (axis, value) in all.into_iter().take(axes) {
                small_number(ui, axis, value, axes);
            }
        }
        InputModifier::Smooth { speed, .. } => {
            small_number(ui, "speed", speed, 1);
            *speed = speed.clamp(0.1, 100.0);
        }
        InputModifier::ResponseCurve { curve } => {
            let all = [CurveType::Linear, CurveType::Quadratic, CurveType::Cubic];
            // One that the file has with its own points is none of them.
            let mut at = all.iter().position(|it| it == curve);
            let before = at;
            let label = |at: Option<usize>| at.map_or("Custom", |at| curve_label(&all[at]));
            let options = [Some(0), Some(1), Some(2)];
            choice(ui, "response curve", &mut at, &options, label);
            if let Some(at) = at.filter(|_| at != before) {
                *curve = all[at].clone();
            }
        }
        InputModifier::Clamp { min, max } => {
            // One number for all axes, as the page has always written it, if it is touched.
            for (name, value) in [("least", min), ("most", max)] {
                let mut number = value.x;
                if small_number(ui, name, &mut number, 2) {
                    *value = glam::Vec3::splat(number);
                }
            }
        }
        InputModifier::Swizzle { order } => {
            choice(
                ui,
                "axis order",
                order,
                SWIZZLE_ORDERS,
                |order| match order {
                    SwizzleOrder::YXZ => "YXZ",
                    SwizzleOrder::ZYX => "ZYX",
                    SwizzleOrder::XZY => "XZY",
                    SwizzleOrder::YZX => "YZX",
                    SwizzleOrder::ZXY => "ZXY",
                },
            );
        }
    }
}

fn trigger_list(ui: &mut Ui, triggers: &mut Vec<InputTrigger>, actions: &[String], icons: &Icons) {
    let words = |it: &InputTrigger| [trigger_label(it), trigger_help(it)];
    let fields = |ui: &mut Ui, it: &mut InputTrigger| trigger_fields(ui, it, actions);
    list_of(ui, triggers, words, fields, icons);
    let all = [
        InputTrigger::Pressed,
        InputTrigger::Released,
        InputTrigger::Down,
        InputTrigger::Tap {
            max_duration: 0.3,
            elapsed: 0.0,
            was_active: false,
        },
        InputTrigger::Held {
            duration: 0.5,
            elapsed: 0.0,
            fired: false,
        },
        InputTrigger::Pulse {
            interval: 0.5,
            trigger_limit: 0,
            elapsed: 0.0,
            pulse_count: 0,
        },
        InputTrigger::ChordAction {
            action_name: String::new(),
        },
    ];
    let names = all
        .each_ref()
        .map(|it| (trigger_label(it), trigger_help(it)));
    if let Some(at) = add_menu(ui, "Add trigger", &names, icons) {
        triggers.extend(all.into_iter().nth(at));
    }
}

fn trigger_fields(ui: &mut Ui, trigger: &mut InputTrigger, actions: &[String]) {
    let seconds = |ui: &mut Ui, name: &str, value: &mut f32, width: f32| {
        ui.name_next(name);
        let field = DragValue::new(value).range(0.01..=10.0).speed(0.02);
        field.decimals(2).unit("s").width(width).show(ui);
    };
    match trigger {
        InputTrigger::Held { duration, .. } => seconds(ui, "duration", duration, FIELD_W),
        InputTrigger::Tap { max_duration, .. } => {
            seconds(ui, "max duration", max_duration, FIELD_W);
        }
        InputTrigger::Pulse {
            interval,
            trigger_limit,
            ..
        } => {
            let width = (FIELD_W - 6.0) * 0.5;
            seconds(ui, "interval", interval, width);
            // One that nobody touches stays, however large it is.
            let mut limit = i32::try_from(*trigger_limit).unwrap_or(i32::MAX);
            ui.name_next("limit");
            let field = DragValue::int(&mut limit, 0..=i32::MAX)
                .speed(0.1)
                .range_line(false)
                .unit("times")
                .width(width);
            if let (true, Ok(limit)) = (field.show_full(ui).changed, limit.try_into()) {
                *trigger_limit = limit;
            }
        }
        InputTrigger::ChordAction { action_name } => {
            let names: Vec<String> = actions.iter().map(|name| pretty_name(name)).collect();
            let shown = match action_name.is_empty() {
                true => "Choose an action".to_string(),
                false => pretty_name(action_name),
            };
            ui.name_next("action");
            crusty_gui::widgets::ComboBox::new("chord action")
                .selected_text(shown)
                .width(FIELD_W)
                .show_ui(ui, |ui| {
                    for (action, name) in actions.iter().zip(&names) {
                        let mut is_it = action == action_name;
                        if SelectableValue::new(&mut is_it, true, name)
                            .show(ui)
                            .clicked
                        {
                            action_name.clone_from(action);
                        }
                    }
                });
        }
        InputTrigger::Down | InputTrigger::Pressed | InputTrigger::Released => {}
    }
}
