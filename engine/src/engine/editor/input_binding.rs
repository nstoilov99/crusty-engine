//! One key of an action on the Input page: the key, where it pushes the value, and what
//! happens to that first.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::input::MouseButton as CMouseButton;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    paint_chevron, paint_field_chevron, show_tooltip_for, Button, ChevronDirection, FormRow,
    KeyCaps, Note, Popup,
};

use super::icons::{own_colors, paint_icon};
use super::input_editors_crusty::{line_at, trash_button, Icons, FIELD_W, GAP, LABEL_W, PAD};
use super::input_errors::modifier_problem;
use super::input_labels::{
    all_sources, modifier_label, modifier_words, pretty_name, source_label, ways, Way,
};
use super::input_modifiers::{modifier_list, small_number, ModifiersOf};
use super::input_page::{BindingAt, InputPage, Place, Selected};
use super::pick_list::{toggle, Pick, PickField, PickList, Picked, Picture};
use super::settings_rows::below;
use crate::engine::input::action::{InputSource, MouseButton};
use crate::engine::input::enhanced_action::EnhancedBinding;
use crate::engine::input::modifier::InputModifier;
use crate::engine::input::value::InputValueType;

/// Of the button that opens the details.
const FOLD_W: f32 = 24.0;
/// From the left edge to the middle of its chevron, as in the headers on the page.
const FOLD_X: f32 = 10.0;

/// For the longest name of a stick, and the arrow of its list.
const SLOT_W: f32 = 140.0;
/// The part of the slot that opens the list of all keys.
const LIST_W: f32 = 24.0;
const WAY_W: f32 = 140.0;
const ARROW_W: f32 = 14.0;
/// Of the picture of a warning in a closed row.
const WARNING: f32 = 16.0;
/// The way of a key that has numbers of its own.
const CUSTOM: &str = "Custom";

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
        let button = Button::new("").ghost();
        let button = button.tooltip("Modifiers and axis settings for this key");
        let rect = place(row.min.x, FOLD_W);
        is_open ^= button.at(rect).show(ui).clicked;
        let toward = ChevronDirection::disclosure(is_open);
        let color = palette.text_secondary;
        let mut painter = ui.painter();
        let at = Pos2::new(rect.min.x + FOLD_X, middle);
        paint_chevron(painter.paint_mut(), at, 4.0, 1.5, toward, color);
    }
    let has_direction = binding
        .as_ref()
        .is_some_and(|b| !ways(&b.source, value_type).is_empty());
    let slot = place(
        row.min.x + FOLD_W,
        if has_direction { SLOT_W } else { FIELD_W },
    );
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
    if waits {
        ui.scroll_to(row);
        ui.add_space(GAP);
        return false;
    }
    let Some(binding) = binding else {
        return false;
    };

    let others = page.others_with(&at, &binding.source);
    let first_other = others.first().map(ToString::to_string);
    let others: Vec<String> = others.into_iter().map(pretty_name).collect();
    let mut x = slot.max.x + PAD;
    let all = ways(&binding.source, value_type);
    if !all.is_empty() {
        let list = id.with("way");
        // A new key: Up is a guess. Not while the list of the keys closes.
        if page.asks_way.as_ref() == Some(&at) && !Popup::is_open(ui, id.with("list")) {
            page.asks_way = None;
            Popup::toggle_by_key(ui, list);
        }
        // The line below the row says what the key does, too: the list is not to cover it.
        let field = WayField {
            rect: place(x, WAY_W),
            id,
            all,
            upward: first_other.is_some(),
        };
        // Its own numbers are in the details.
        is_open |= field.show(ui, binding);
        x += WAY_W + PAD;
    }
    let trash = place(x, height);
    if !is_open {
        let room = Rect::from_min_max(Pos2::new(trash.max.x + GAP, row.min.y), row.max);
        first_mark(ui, id, room, &binding.modifiers, icons);
    }
    ui.ctx_mut().memory.data_insert(fold, is_open);
    let removes = trash_button(
        ui,
        (!is_open).then_some(row),
        trash,
        "remove",
        "Remove this key",
        icons,
    );
    ui.add_space(GAP);

    if let Some(other) = first_other {
        let key = source_label(&binding.source);
        let context = page.edited().contexts.get(at.context);
        let context = context.map_or(String::new(), |it| pretty_name(&it.name));
        let others = others.join(" and ");
        let text = format!("{key} also triggers {others} in {context}, which is allowed.");
        let shows = format!("Show {}", pretty_name(&other));
        let shows = below(ui, FOLD_W, SLOT_W + PAD + WAY_W + 126.0, |ui| {
            Note::new(&text).button(Some(&shows)).show(ui)
        });
        if shows {
            page.selected = Some(Selected::Action(other));
            page.search.clear();
        }
    }
    if is_open {
        ui.named("details", |ui| {
            below(ui, FOLD_W, f32::MAX, |ui| {
                details(ui, id, binding, value_type, icons, goes_to)
            })
        });
        ui.add_space(PAD);
    }
    removes
}

/// What happens to the value first, in a row that is closed: words and no button, as the
/// arrow at the left opens it.
fn first_mark(ui: &mut Ui, id: Id, room: Rect, modifiers: &[InputModifier], icons: &Icons) {
    let text = match modifiers {
        [] => return,
        [InputModifier::DeadZone { lower, .. }] => format!("Dead zone {lower}"),
        [InputModifier::Smooth { speed, .. }] => format!("Smooth {speed}"),
        [one] => modifier_label(one).to_string(),
        several => format!("{} modifiers", several.len()),
    };
    let style = ui.style();
    let wrong = modifiers.iter().find_map(modifier_problem);
    let middle = room.center().y;
    let mut x = room.min.x;
    if let (Some(_), Some(icon)) = (wrong, icons.get("error")) {
        let center = Pos2::new(x + WARNING * 0.5, middle);
        paint_icon(ui, *icon, center, WARNING, own_colors(false));
        x += WARNING + 4.0;
    }
    let font = style.fonts.body;
    let mut painter = ui.painter();
    let shown = painter.elide(&text, font, room.max.x - x, Elide::End);
    let size = painter.measure_text(&shown, font, None);
    let at = Pos2::new(x, middle - size.y * 0.5);
    painter.text(at, &shown, font, style.palette.text_secondary, None);
    let rect = Rect::from_min_max(
        Pos2::new(room.min.x, room.min.y),
        Pos2::new(x + size.x, room.max.y),
    );
    ui.name_next("what happens first");
    ui.record(id.with("mark"), WidgetKind::Label, &text, rect);
    if ui.contains_pointer(rect) {
        let all: Vec<String> = modifiers.iter().map(modifier_words).collect();
        let tip = match wrong {
            Some(wrong) => wrong.to_string(),
            None => format!("Happens to its value first\n{}", all.join(", ")),
        };
        show_tooltip_for(ui, rect, &tip);
    }
}

/// Whether the key has numbers that the list of the ways does not have, or the user asked
/// for them.
fn is_custom(ui: &mut Ui, id: Id, all: &[Way], binding: &EnhancedBinding) -> bool {
    let memory = &mut ui.ctx_mut().memory;
    let asked = *memory.data_get_or_insert_with(id.with("custom"), || false);
    let is_way = all
        .iter()
        .any(|way| way.amount == binding.axis_contribution);
    asked || !is_way
}

/// All that is not in the row itself.
fn details(
    ui: &mut Ui,
    id: Id,
    binding: &mut EnhancedBinding,
    value_type: InputValueType,
    icons: &Icons,
    goes_to: Option<usize>,
) {
    let all = ways(&binding.source, value_type);
    // The list says the others in words.
    if !all.is_empty() && is_custom(ui, id, all, binding) {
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
        let modifiers = &mut binding.modifiers;
        let of = ModifiersOf::Key(&binding.source);
        modifier_list(ui, modifiers, value_type, icons, goes_to, of);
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

/// Shared by project input and editor shortcuts. Only the arrow opens the picker.
pub(super) struct KeyField<'a> {
    pub id: Id,
    pub rect: Rect,
    pub labels: &'a [String],
    pub waits: bool,
    pub enabled: bool,
    pub name: &'a str,
    pub chooser: &'a str,
}

impl KeyField<'_> {
    /// Returns (listen, opened the list).
    pub fn show(self, ui: &mut Ui) -> (bool, bool) {
        let Self {
            id,
            rect,
            labels,
            waits,
            enabled,
            name,
            chooser,
        } = self;
        let style = ui.style();
        let palette = style.palette;
        let list = id.with("list");
        let open = Popup::is_open(ui, list);
        let split = rect.max.x - if enabled { LIST_W } else { 0.0 };
        let main = Rect::from_min_max(rect.min, Pos2::new(split, rect.max.y));
        let end = Rect::from_min_max(Pos2::new(split, rect.min.y), rect.max);
        let round = style.rounding.widget;
        ui.painter().rect_filled(
            rect,
            round,
            if enabled {
                palette.input
            } else {
                style.read_ground()
            },
        );
        let mut listen = false;
        let mut opens = false;
        for (part, key, label, kind) in [
            (main, id.with("key"), name, WidgetKind::Button),
            (end, id.with("arrow"), chooser, WidgetKind::ComboBox),
        ] {
            if part == end && !enabled {
                break;
            }
            if !label.is_empty() {
                ui.name_next(label);
            }
            let (response, focused) = if enabled {
                ui.interact_focusable(key, part)
            } else {
                (ui.interact(key, part), false)
            };
            if let Some(node) = ui.record(key, kind, label, part) {
                node.value = Some(labels.join(", "));
                node.enabled = enabled;
            }
            if enabled && response.hovered && !waits {
                ui.painter().rect_filled(part, round, palette.hover);
            }
            if focused && !waits {
                ui.painter().focus_ring(part, round, &style);
            }
            if response.hovered && !open && !waits {
                let tip = if !enabled {
                    "This key closes windows and menus and cancels edits"
                } else if part == end {
                    "Choose from a list"
                } else {
                    "Change key    Enter"
                };
                show_tooltip_for(ui, part, tip);
            }
            if enabled && response.clicked {
                if part == end {
                    toggle(ui, list);
                    opens = !open;
                } else {
                    listen = !waits;
                }
            }
        }
        if enabled {
            let border = if waits || open {
                palette.focus_ring
            } else {
                palette.stroke
            };
            ui.painter()
                .rect_stroke(rect, round, style.metrics.border, border);
            paint_field_chevron(ui, rect, open);
        }
        let mut x = rect.min.x + 6.0;
        let middle = rect.center().y;
        if waits || labels.is_empty() {
            let (text, color) = if waits {
                ("Press a key…", palette.text)
            } else {
                ("No key", palette.text_secondary)
            };
            line_at(ui, Pos2::new(x, middle), text, color, main.max.x - x);
        } else {
            for (at, label) in labels.iter().enumerate() {
                let caps = KeyCaps::new(label);
                let width = caps.width(ui);
                let gap = if at > 0 { 20.0 } else { 0.0 };
                if x + gap + width > main.max.x {
                    let rest = labels[at..].join(" or ");
                    line_at(
                        ui,
                        Pos2::new(x, middle),
                        &rest,
                        palette.text_secondary,
                        main.max.x - x,
                    );
                    if ui.contains_pointer(main) {
                        show_tooltip_for(ui, main, &labels.join(" or "));
                    }
                    break;
                }
                if at > 0 {
                    line_at(ui, Pos2::new(x, middle), "or", palette.text_secondary, 18.0);
                    x += 20.0;
                }
                caps.paint(ui, Pos2::new(x, middle));
                x += width + 8.0;
            }
        }
        if !enabled {
            let text = "Can’t be changed";
            let w = ui.painter().measure_text(text, style.fonts.body, None).x + 1.0;
            line_at(
                ui,
                Pos2::new(rect.max.x - w - 8.0, middle),
                text,
                palette.text_secondary,
                w,
            );
        }
        (listen, opens)
    }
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
    let list = id.with("list");
    let label = source.map(source_label);
    let labels = label.as_slice();
    let field = KeyField {
        id,
        rect,
        labels,
        waits,
        enabled: true,
        name: "Rebind",
        chooser: "input",
    };
    let (listen, opens) = field.show(ui);
    if waits {
        ui.ctx_mut().memory.data_insert(slot_id(), rect);
    }
    if opens {
        return SlotDoes::OpenList;
    }
    if listen {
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
struct WayField<'a> {
    rect: Rect,
    /// Of the binding.
    id: Id,
    all: &'a [Way],
    /// The list opens above it.
    upward: bool,
}

impl WayField<'_> {
    /// Returns whether the user wants numbers of their own.
    fn show(self, ui: &mut Ui, binding: &mut EnhancedBinding) -> bool {
        let Self { rect, id, all, .. } = self;
        let palette = ui.style().palette;
        let (list, custom) = (id.with("way"), id.with("custom"));
        let amount = binding.axis_contribution;
        let is_own = is_custom(ui, id, all, binding);
        let current = all.iter().find(|way| way.amount == amount);
        let current = current.filter(|_| !is_own);
        let own = match all.len() {
            2 => number_words(amount.0),
            _ => format!("X {}, Y {}", number_words(amount.0), number_words(amount.1)),
        };
        let shown = current.map_or(CUSTOM, |way| way.name);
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
            behind: 0.0,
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
            let note = current.map_or(own.as_str(), |way| way.note);
            show_tooltip_for(ui, rect, &format!("Where it pushes the value\n{note}"));
        }
        let mut asks = false;
        let popup = Popup::new(list, rect, rect.width().max(200.0)).upward(self.upward);
        popup.show(ui, |ui| {
            for way in all {
                let row = WayRow {
                    name: way.name,
                    note: way.note,
                    arrow: Some((way, all)),
                    is_current: current == Some(way),
                };
                if row.show(ui, list) {
                    binding.axis_contribution = way.amount;
                    ui.ctx_mut().memory.data_insert(custom, false);
                    ui.ctx_mut().memory.popup_close_requested = true;
                }
            }
            let row = WayRow {
                name: CUSTOM,
                note: "Your own numbers",
                arrow: None,
                is_current: current.is_none(),
            };
            if row.show(ui, list) {
                asks = true;
                ui.ctx_mut().memory.data_insert(custom, true);
                ui.ctx_mut().memory.popup_close_requested = true;
            }
        });
        asks
    }
}

fn number_words(number: f32) -> String {
    crusty_gui::widgets::format_number(number, 0, 2)
}

/// A way in the list of them.
struct WayRow<'a> {
    name: &'a str,
    note: &'a str,
    /// Its picture, among all of them.
    arrow: Option<(&'a Way, &'a [Way])>,
    is_current: bool,
}

impl WayRow<'_> {
    /// Returns whether it was chosen.
    fn show(self, ui: &mut Ui, list: Id) -> bool {
        let style = ui.style();
        let palette = style.palette;
        let rect = ui.allocate(Vec2::new(ui.available_size().x, super::pick_list::ROW_H));
        let id = list.with(self.name);
        ui.name_next(self.name);
        let (resp, focused) = ui.interact_focusable(id, rect);
        if let Some(node) = ui.record(id, WidgetKind::Selectable, self.name, rect) {
            node.checked = Some(self.is_current);
        }
        let round = style.rounding.widget;
        if self.is_current {
            ui.painter().selected_row(rect, round, &style);
        } else if resp.hovered {
            ui.painter().hovered_row(rect, round, &style);
        }
        if focused {
            ui.painter().focus_ring(rect, round, &style);
        }
        let (text, dim) = match self.is_current {
            true => (palette.selection_text, palette.selection_text),
            false => (palette.text, palette.text_secondary),
        };
        let left = Pos2::new(rect.min.x + 8.0, rect.center().y);
        if let Some((way, all)) = self.arrow {
            paint_way(ui, left, way, all, dim);
        }
        let at = Pos2::new(left.x + ARROW_W + 8.0, left.y);
        line_at(ui, at, self.name, text, rect.max.x - at.x);
        let font = style.fonts.body;
        let width = ui.painter().measure_text(self.note, font, None).x;
        let at = Pos2::new(rect.max.x - 8.0 - width, left.y);
        line_at(ui, at, self.note, dim, width + 1.0);
        resp.clicked
    }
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

fn cancel_rect(slot: Rect) -> Rect {
    Rect::from_min_size(
        Pos2::new(slot.max.x + PAD, slot.min.y),
        Vec2::new(72.0, slot.height()),
    )
}

/// Beside the listening slot, with one stable widget path for all bindings.
pub(super) fn cancel_listening(ui: &mut Ui, area: Rect) -> bool {
    let Some(slot) = ui.ctx().memory.data_get::<Rect>(slot_id()).copied() else {
        return false;
    };
    if slot.min.y < area.min.y || slot.max.y > area.max.y {
        return false;
    }
    ui.named("listening", |ui| {
        Button::new("Cancel").at(cancel_rect(slot)).show(ui).clicked
    })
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
    // Keep Cancel in the row until it receives the click. Otherwise the direction
    // list appears under the pointer on mouse-down and opens on mouse-up.
    if pressed == CMouseButton::Primary
        && slot.is_some_and(|slot| ui.contains_pointer(cancel_rect(slot)))
    {
        return;
    }
    let is_in_slot = slot.is_some_and(|mut slot| {
        slot.max.x -= LIST_W;
        ui.contains_pointer(slot)
    });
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
