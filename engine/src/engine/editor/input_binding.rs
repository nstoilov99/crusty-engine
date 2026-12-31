//! One key of an action on the Input page: the key, where it pushes the value, and what
//! happens to that first.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::input::MouseButton as CMouseButton;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    paint_chevron, paint_field_chevron, show_tooltip_for, Button, ChevronDirection, FormRow,
    KeyCaps, Note, Popup,
};

use super::input_editors_crusty::{line_at, trash_button, Icons, FIELD_W, GAP, LABEL_W, PAD};
use super::input_errors::modifier_problem;
use super::input_labels::{
    all_sources, device_label, modifier_label, pretty_name, source_label, ways, Way,
};
use super::input_modifiers::{modifier_list, small_number};
use super::input_page::{BindingAt, InputPage, Place, Selected};
use super::pick_list::{toggle, Pick, PickField, PickList, Picked, Picture};
use super::settings_rows::below;
use crate::engine::input::action::{InputSource, MouseButton};
use crate::engine::input::enhanced_action::EnhancedBinding;
use crate::engine::input::value::InputValueType;

/// Of the button that opens the details.
const FOLD_W: f32 = 22.0;
/// From the left edge to the middle of its chevron, as in the headers on the page.
const FOLD_X: f32 = 6.0;
/// From there to the text beside it.
const FOLD_TEXT: f32 = 18.0;
/// Up to the key: that button and the name of the device.
const DEVICE_W: f32 = 80.0;
const SLOT_W: f32 = 150.0;
/// The part of the slot that opens the list of all keys.
const LIST_W: f32 = 22.0;
const WAY_W: f32 = 146.0;
const ARROW_W: f32 = 14.0;

/// `None` is a binding that is there once it has its key. Returns whether it is to go away.
pub(super) fn binding_row(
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

    let fold = id.with("fold");
    let memory = &mut ui.ctx_mut().memory;
    let mut is_open = memory.data_get(fold).copied().unwrap_or(false) && binding.is_some();
    let goes_to = match &page.goes_to {
        Some(Place::Key(key, item)) if *key == at && binding.is_some() => Some(*item),
        _ => None,
    };
    if goes_to.is_some() {
        page.goes_to = None;
        is_open = true;
    }
    if binding.is_some() {
        ui.name_next("details");
        let button = Button::new("").ghost().takes_focus(false);
        let button = button.tooltip("What happens to its value first");
        let rect = place(row.min.x, FOLD_W);
        is_open ^= button.at(rect).show(ui).clicked;
        let toward = ChevronDirection::disclosure(is_open);
        let color = palette.text_secondary;
        let mut painter = ui.painter();
        let at = Pos2::new(rect.min.x + FOLD_X, middle);
        paint_chevron(painter.paint_mut(), at, 4.0, 1.5, toward, color);
    }
    let device = binding.as_ref().map(|it| device_label(&it.source));
    let device_at = Pos2::new(row.min.x + FOLD_TEXT, middle);
    let room = DEVICE_W - FOLD_TEXT - 4.0;
    line_at(
        ui,
        device_at,
        device.unwrap_or("New"),
        palette.text_secondary,
        room,
    );

    let slot = place(row.min.x + DEVICE_W, SLOT_W);
    let source = binding.as_ref().map(|it| it.source.clone());
    match source_slot(ui, slot, id, source.as_ref(), waits) {
        SlotDoes::Nothing => {}
        SlotDoes::Listen => page.listen(at.clone()),
        SlotDoes::OpenList if source.is_none() => page.picking = Some(at.clone()),
        SlotDoes::OpenList => {}
        SlotDoes::Take(source) => match binding.as_deref_mut() {
            Some(binding) => binding.source = source,
            None => {
                page.bind(&at, source);
                page.picking = None;
            }
        },
    }
    let Some(binding) = binding else {
        return false;
    };

    let mut x = slot.max.x + PAD;
    let all = ways(&binding.source, value_type);
    if !all.is_empty() {
        let list = id.with("way");
        // A new key: Up is a guess. Not while the list of the keys closes.
        if page.asks_way.as_ref() == Some(&at) && !Popup::is_open(ui, id.with("list")) {
            page.asks_way = None;
            Popup::toggle_by_key(ui, list);
        }
        way_field(ui, place(x, WAY_W), list, all, binding);
        x += WAY_W + PAD;
    }
    // What the arrow at the left opens, in words.
    let modifiers = match binding.modifiers.as_slice() {
        [] => None,
        [one] => Some(modifier_label(one).to_string()),
        several => Some(format!("{} modifiers", several.len())),
    };
    let trash = place(row.max.x - height, height);
    if let Some(text) = modifiers {
        let button = Button::new(text).open(is_open).takes_focus(false);
        let wrong = binding.modifiers.iter().find_map(modifier_problem);
        let tip = "Happens to its value first. Click to change it";
        let button = button.tooltip(wrong.unwrap_or(tip));
        let width = button.desired_size(ui).x.min(trash.min.x - GAP - x);
        ui.name_next("what happens first");
        let chip = place(x, width);
        is_open ^= button.at(chip).show(ui).clicked;
        if wrong.is_some() && !is_open {
            ui.painter().warning_edge(chip, &style);
        }
    }
    ui.ctx_mut().memory.data_insert(fold, is_open);
    let others = page.others_with(&at, &binding.source);
    let first_other = others.first().map(ToString::to_string);
    let others: Vec<String> = others.into_iter().map(pretty_name).collect();
    // One in each row is a wall of them: it is there for the row that the user is at.
    let lists = ["list", "way"].map(|list| Popup::is_open(ui, id.with(list)));
    let is_used = is_open || waits || first_other.is_some() || lists.contains(&true);
    let is_quiet = !is_used && !ui.contains_pointer(row);
    let removes = trash_button(ui, trash, "remove", "Remove this key", icons, is_quiet);
    ui.add_space(GAP);

    if let Some(other) = first_other {
        let key = source_label(&binding.source);
        let context = page.edited().contexts.get(at.context);
        let context = context.map_or(String::new(), |it| pretty_name(&it.name));
        let text = format!("{key} also triggers {} in {context}.", others.join(" and "));
        ui.painter().warning_edge(slot, &style);
        let shows = format!("Show {}", pretty_name(&other));
        let shows = below(ui, DEVICE_W, SLOT_W + PAD + WAY_W + 120.0, |ui| {
            Note::new(&text).warning().button(Some(&shows)).show(ui)
        });
        if shows {
            page.selected = Some(Selected::Action(other));
            page.search.clear();
        }
    }
    if is_open {
        ui.horizontal(|ui| {
            ui.add_space(FOLD_TEXT);
            ui.vertical(|ui| {
                ui.named("details", |ui| {
                    details(ui, binding, value_type, icons, goes_to)
                });
            });
        });
        ui.add_space(PAD);
    }
    removes
}

/// All that is not in the row itself.
fn details(
    ui: &mut Ui,
    binding: &mut EnhancedBinding,
    value_type: InputValueType,
    icons: &Icons,
    goes_to: Option<usize>,
) {
    if !ways(&binding.source, value_type).is_empty() {
        let count = if value_type == InputValueType::Axis1D {
            1
        } else {
            2
        };
        let row = FormRow::new("Amount")
            .label_width(LABEL_W)
            .max_field(FIELD_W);
        let row = row.help("This much goes to each axis while the key is down");
        row.no_reset().show(ui, |ui| {
            let (x, y) = &mut binding.axis_contribution;
            for (axis, value) in [("x", x), ("y", y)].into_iter().take(count) {
                small_number(ui, axis, value, count);
                *value = value.clamp(-10.0, 10.0);
            }
        });
        ui.add_space(GAP);
    }
    ui.named("modifiers", |ui| {
        modifier_list(ui, &mut binding.modifiers, value_type, icons, goes_to);
    });
}

/// What the user does with the slot of a key.
enum SlotDoes {
    Nothing,
    /// Clicked: the next key goes in.
    Listen,
    OpenList,
    /// Picked in the list.
    Take(InputSource),
}

/// Where the slot was in the last frame in which it waited.
fn slot_id() -> Id {
    Id::new("input slot that waits")
}

/// The key of a binding. A click in it waits for another one, and the arrow at its right end
/// has the list of all there are.
fn source_slot(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    source: Option<&InputSource>,
    waits: bool,
) -> SlotDoes {
    let style = ui.style();
    let palette = style.palette;
    let list = id.with("list");
    let label = source.map(source_label).unwrap_or_default();
    let split = rect.max.x - LIST_W;
    let main = Rect::from_min_max(rect.min, Pos2::new(split, rect.max.y));
    let end = Rect::from_min_max(Pos2::new(split, rect.min.y), rect.max);

    ui.name_next("Rebind");
    let key = ui.interact(id.with("key"), main);
    if let Some(node) = ui.record(id.with("key"), WidgetKind::Button, "Rebind", main) {
        node.value = Some(label.clone());
    }
    ui.name_next("input");
    let arrow = ui.interact(id.with("arrow"), end);
    if let Some(node) = ui.record(id.with("arrow"), WidgetKind::ComboBox, "input", end) {
        node.value = Some(label.clone());
    }

    let is_open = Popup::is_open(ui, list);
    let round = style.rounding.widget;
    ui.painter().rect_filled(rect, round, palette.input);
    for (part, resp) in [(main, &key), (end, &arrow)] {
        if resp.hovered && !waits {
            ui.painter().rect_filled(part, round, palette.hover);
        }
    }
    let border = match waits || is_open {
        true => palette.focus_ring,
        false => palette.stroke,
    };
    let line = style.metrics.border;
    ui.painter().rect_stroke(rect, round, line, border);
    paint_field_chevron(ui, rect, is_open);

    let mut x = main.min.x + 6.0;
    let middle = rect.center().y;
    if source.is_some() {
        let caps = KeyCaps::new(&label).dim(waits);
        let width = caps.width(ui);
        caps.paint(ui, Pos2::new(x, middle));
        x += width + 8.0;
    }
    if waits {
        let room = main.max.x - x;
        let asks = "Press a key\u{2026}";
        if ui.painter().measure_text(asks, style.fonts.body, None).x <= room {
            line_at(ui, Pos2::new(x, middle), asks, palette.text, room);
        }
        ui.ctx_mut().memory.data_insert(slot_id(), main);
    } else if key.hovered {
        show_tooltip_for(ui, main, "Click, then press the new key or button");
    }
    if arrow.hovered && !is_open {
        let tip = "Choose from all keys and buttons, also those of a gamepad that is not here";
        show_tooltip_for(ui, end, tip);
    }

    if arrow.clicked {
        toggle(ui, list);
        if !is_open {
            return SlotDoes::OpenList;
        }
    }
    if key.clicked && !waits {
        return SlotDoes::Listen;
    }
    match pick_source(ui, list, rect, source) {
        Some(source) => SlotDoes::Take(source),
        None => SlotDoes::Nothing,
    }
}

/// The list of all that can be bound.
fn pick_source(
    ui: &mut Ui,
    list: Id,
    anchor: Rect,
    current: Option<&InputSource>,
) -> Option<InputSource> {
    if !Popup::is_open(ui, list) {
        return None;
    }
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
        anchor,
        nothing: None,
        hint: "Search keys and buttons",
        empty: "No key or button is called this",
        mixed: false,
        rows: 12,
    };
    match shown.show(ui, &picks, current, |_, _| {}) {
        Some(Picked::This(source)) => Some(source),
        Some(Picked::Nothing) | None => None,
    }
}

/// Whether the list of a new binding is still open.
pub(super) fn is_picking(ui: &Ui, at: &BindingAt) -> bool {
    let id = Id::new("input binding").with((at.context, &at.action, at.binding));
    Popup::is_open(ui, id.with("list"))
}

/// Where the key pushes the value: an arrow with its name.
fn way_field(ui: &mut Ui, rect: Rect, list: Id, all: &[Way], binding: &mut EnhancedBinding) {
    let palette = ui.style().palette;
    let amount = binding.axis_contribution;
    let current = all.iter().find(|way| way.amount == amount);
    // The numbers of its own, which are in the details.
    let own = match all.len() {
        2 => number_words(amount.0),
        _ => format!("X {}, Y {}", number_words(amount.0), number_words(amount.1)),
    };
    let shown = current.map_or(own.as_str(), |way| way.name);
    PickField {
        id: list,
        rect,
        name: "direction",
        script_value: shown,
        shown: "",
        color: palette.text,
        picture: None,
        note: None,
        waits: false,
    }
    .show(ui);
    let left = Pos2::new(rect.min.x + 6.0, rect.center().y);
    let mut x = left.x;
    if let Some(way) = current {
        paint_way(ui, left, way, all, palette.text_secondary);
        x += ARROW_W + 6.0;
    }
    let room = rect.max.x - 20.0 - x;
    line_at(ui, Pos2::new(x, left.y), shown, palette.text, room);
    let is_open = Popup::is_open(ui, list);
    if ui.contains_pointer(rect) && !is_open {
        let note = current.map_or("Its own numbers, which are in the details", |way| way.note);
        show_tooltip_for(ui, rect, &format!("Where it pushes the value\n{note}"));
    }
    Popup::new(list, rect, rect.width().max(200.0)).show(ui, |ui| {
        for way in all {
            if way_row(ui, list, way, all, way.amount == amount) {
                binding.axis_contribution = way.amount;
                ui.ctx_mut().memory.popup_close_requested = true;
            }
        }
    });
}

fn number_words(number: f32) -> String {
    crusty_gui::widgets::format_number(number, 0, 2)
}

fn way_row(ui: &mut Ui, list: Id, way: &Way, all: &[Way], is_current: bool) -> bool {
    let style = ui.style();
    let palette = style.palette;
    let rect = ui.allocate(Vec2::new(ui.available_size().x, super::pick_list::ROW_H));
    let id = list.with(way.name);
    ui.name_next(way.name);
    let (resp, focused) = ui.interact_focusable(id, rect);
    if let Some(node) = ui.record(id, WidgetKind::Selectable, way.name, rect) {
        node.checked = Some(is_current);
    }
    let round = style.rounding.widget;
    if is_current {
        ui.painter().selected_row(rect, round, &style);
    } else if resp.hovered {
        ui.painter().hovered_row(rect, round, &style);
    }
    if focused {
        ui.painter().focus_ring(rect, round, &style);
    }
    let (text, dim) = match is_current {
        true => (palette.selection_text, palette.selection_text),
        false => (palette.text, palette.text_secondary),
    };
    let left = Pos2::new(rect.min.x + 8.0, rect.center().y);
    paint_way(ui, left, way, all, dim);
    let at = Pos2::new(left.x + ARROW_W + 8.0, left.y);
    line_at(ui, at, way.name, text, rect.max.x - at.x);
    let width = ui
        .painter()
        .measure_text(way.note, style.fonts.body, None)
        .x;
    let at = Pos2::new(rect.max.x - 8.0 - width, left.y);
    line_at(ui, at, way.note, dim, width + 1.0);
    resp.clicked
}

/// An arrow, with two heads if the input goes both ways by itself. More and less have a sign.
fn paint_way(ui: &mut Ui, left: Pos2, way: &Way, all: &[Way], color: Color) {
    const HALF: f32 = 6.0;
    const HEAD: f32 = 3.5;
    const LINE: f32 = 1.5;
    let center = Pos2::new(left.x + ARROW_W * 0.5, left.y);
    let (x, y) = way.amount;
    let along = match all.len() {
        2 => Vec2::new(1.0, 0.0),
        // Up is the other way on the screen.
        _ => Vec2::new(x, -y),
    };
    let mut painter = ui.painter();
    if all.len() == 2 {
        painter.line_segment(center - along * HALF, center + along * HALF, LINE, color);
        if x > 0.0 {
            let up = Vec2::new(0.0, HALF);
            painter.line_segment(center - up, center + up, LINE, color);
        }
        return;
    }
    painter.line_segment(center - along * HALF, center + along * HALF, LINE, color);
    let is_both = way.name.contains(" and ");
    for sign in if is_both {
        &[1.0, -1.0][..]
    } else {
        &[1.0][..]
    } {
        let along = along * *sign;
        let tip = center + along * HALF;
        let toward = match (along.x > 0.0, along.x < 0.0, along.y > 0.0) {
            (true, ..) => ChevronDirection::Right,
            (_, true, _) => ChevronDirection::Left,
            (.., true) => ChevronDirection::Down,
            _ => ChevronDirection::Up,
        };
        let at = tip - along * (HEAD * 0.5);
        paint_chevron(painter.paint_mut(), at, HEAD, LINE, toward, color);
    }
}

/// While a binding waits, a press in its slot is what it waits for, and one elsewhere is a
/// no.
pub(super) fn hear_mouse(ui: &mut Ui, page: &mut InputPage) {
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
