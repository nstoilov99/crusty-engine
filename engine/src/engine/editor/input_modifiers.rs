//! The lists of modifiers and triggers on the Input page.

use crusty_gui::context::Ui;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::widgets::{
    show_tooltip_for, Button, Checkbox, ComboBox, DragValue, DragValueOutput, FormRow, Note, Popup,
    SelectableValue,
};

use super::input_editors_crusty::{trash_button, Icons, FIELD_W, GAP, LABEL_W};
use super::input_errors::{modifier_problem, trigger_problem, TRIGGER};
use super::input_labels::{
    curve_label, modifier_help, modifier_label, pretty_name, swizzle_label, trigger_help,
    trigger_label, SWIZZLE_ORDERS,
};
use super::row_layout::axis_colors;
use super::settings_rows::{below, choice};
use crate::engine::input::modifier::{CurveType, DeadZoneKind, InputModifier, SwizzleOrder};
use crate::engine::input::trigger::InputTrigger;
use crate::engine::input::value::InputValueType;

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

/// What an item of a list does, below its fields.
fn explain(ui: &mut Ui, text: &str) {
    Note::new(text).show(ui);
}

/// Rows of a list, each with the button that takes it out: `1/Dead zone/lower`, `1/remove`, `add`.
/// The way of a link leads to the item `goes_to`.
fn list_of<T>(
    ui: &mut Ui,
    items: &mut Vec<T>,
    goes_to: Option<usize>,
    draw: impl Fn(&mut Ui, &mut T) -> Rect,
    icons: &Icons,
) {
    let mut removed = None;
    for (at, item) in items.iter_mut().enumerate() {
        ui.named(&(at + 1).to_string(), |ui| {
            let height = ui.style().metrics.control_height;
            let start = ui.cursor();
            if goes_to == Some(at) {
                let row = ui.focus_first(|ui| draw(ui, item));
                // With the line that says what is wrong.
                ui.scroll_to(row.expand(row.height()));
            } else {
                draw(ui, item);
            }
            let at_end = start + Vec2::new(LABEL_W + FIELD_W + 3.0 * GAP, 0.0);
            let trash = Rect::from_min_size(at_end, Vec2::splat(height));
            if trash_button(ui, trash, "remove", "Remove", icons, false) {
                removed = Some(at);
            }
        });
        ui.add_space(GAP);
    }
    if let Some(at) = removed {
        items.remove(at);
    }
}

pub(super) fn modifier_list(
    ui: &mut Ui,
    modifiers: &mut Vec<InputModifier>,
    value_type: InputValueType,
    icons: &Icons,
    goes_to: Option<usize>,
) {
    let draw = |ui: &mut Ui, it: &mut InputModifier| modifier_rows(ui, it, value_type);
    list_of(ui, modifiers, goes_to, draw, icons);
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
    if let Some(at) = add_menu(ui, "Add Modifier", &names, icons) {
        modifiers.extend(all.into_iter().nth(at));
    }
}

fn modifier_rows(ui: &mut Ui, it: &mut InputModifier, value_type: InputValueType) -> Rect {
    let [label, help] = [modifier_label(it), modifier_help(it)];
    let problem = modifier_problem(it);
    let row = FormRow::new(label).label_width(LABEL_W).max_field(FIELD_W);
    let row = row.no_reset().warning(problem);
    let row = row.fix(can_swap(it).then_some("Swap"));
    let row = row.show(ui, |ui| modifier_fields(ui, it, value_type));
    if row.fix {
        swap(it);
    }
    ui.add_space(GAP);
    below(ui, LABEL_W, FIELD_W, |ui| match it {
        InputModifier::DeadZone { lower, upper, kind } => {
            dead_zone_kind(ui, kind);
            // Of numbers that make no sense it would be a picture of nothing.
            if problem.is_none() {
                ui.add_space(GAP);
                explain_dead_zone(ui, [*lower, *upper], *kind);
            }
        }
        _ => explain(ui, help),
    });
    row.rect
}

/// Whether the two numbers are right the other way round. Two that are the same are not.
fn can_swap(modifier: &InputModifier) -> bool {
    let mut swapped = modifier.clone();
    swap(&mut swapped);
    modifier_problem(modifier).is_some() && modifier_problem(&swapped).is_none()
}

fn swap(modifier: &mut InputModifier) {
    match modifier {
        InputModifier::DeadZone { lower, upper, .. } => std::mem::swap(lower, upper),
        InputModifier::Clamp { min, max } => std::mem::swap(min, max),
        _ => {}
    }
}

/// A number of a row that has room for `count` of them.
pub(super) fn small_number(
    ui: &mut Ui,
    name: &str,
    value: &mut f32,
    count: usize,
) -> DragValueOutput {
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
    field
}

fn modifier_fields(ui: &mut Ui, modifier: &mut InputModifier, value_type: InputValueType) {
    let axes = match value_type {
        InputValueType::Digital | InputValueType::Axis1D => 1,
        InputValueType::Axis2D => 2,
        InputValueType::Axis3D => 3,
    };
    // Each of the two that do not fit together has an edge. The row draws that of the last.
    let is_wrong = modifier_problem(modifier).is_some();
    let edge = |ui: &mut Ui, field: Rect| {
        if is_wrong {
            let style = ui.style();
            ui.painter().warning_edge(field, &style);
            ui.is_the_field(field);
        }
    };
    match modifier {
        InputModifier::Negate { x, y, z } => {
            let all = [(x, "x"), (y, "y"), (z, "z")];
            for (on, axis) in all.into_iter().take(axes) {
                Checkbox::new(on, axis).show(ui);
            }
        }
        InputModifier::DeadZone { lower, upper, .. } => {
            let dim = ui.style().palette.text_secondary;
            for (name, value) in [("Inner", lower), ("Outer", upper)] {
                ui.name_next(name);
                let field = DragValue::new(value)
                    .range(0.0..=1.0)
                    .speed(0.01)
                    .decimals(2)
                    .axis(name, dim)
                    .range_line(true)
                    .width((FIELD_W - 6.0) * 0.5)
                    .show(ui);
                edge(ui, field.rect);
            }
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
                let field = small_number(ui, name, &mut number, 2);
                if field.changed {
                    *value = glam::Vec3::splat(number);
                }
                edge(ui, field.response.rect);
            }
        }
        InputModifier::Swizzle { order } => {
            choice(ui, "axis order", order, SWIZZLE_ORDERS, swizzle_label);
        }
    }
}

/// The shape of a dead zone.
fn dead_zone_kind(ui: &mut Ui, kind: &mut DeadZoneKind) {
    let height = ui.style().metrics.control_height;
    ui.named("kind", |ui| {
        ui.row(height, |ui| {
            let kinds = [DeadZoneKind::Radial, DeadZoneKind::PerAxis];
            choice(ui, "dead zone", kind, &kinds, |kind| match kind {
                DeadZoneKind::Radial => "Round",
                DeadZoneKind::PerAxis => "Each axis",
            });
        });
    });
}

/// What its two numbers mean on a stick.
fn explain_dead_zone(ui: &mut Ui, numbers: [f32; 2], kind: DeadZoneKind) {
    const PICTURE: f32 = 56.0;
    ui.horizontal(|ui| {
        ui.set_spacing(10.0);
        let place = ui.allocate(Vec2::splat(PICTURE));
        paint_dead_zone(ui, place, numbers, kind);
        let text = "Within the dark middle a push does nothing. From the bright line on it \
                    counts as pushed all the way.";
        Note::new(text).show(ui);
    });
}

/// A stick from above: dark where a push does nothing, a line from where it is all.
fn paint_dead_zone(ui: &mut Ui, place: Rect, [inner, outer]: [f32; 2], kind: DeadZoneKind) {
    let palette = ui.style().palette;
    let center = place.center();
    let whole = place.width() * 0.5 - 1.0;
    let works = palette.active;
    let mut painter = ui.painter();
    match kind {
        DeadZoneKind::Radial => {
            painter.circle_filled(center, whole, works);
            painter.circle_filled(center, whole * inner, palette.input);
            painter.circle_stroke(center, whole * outer, 1.5, palette.accent_active);
            painter.circle_stroke(center, whole, 1.0, palette.stroke_strong);
        }
        DeadZoneKind::PerAxis => {
            let square = |half: f32| {
                let half = Vec2::splat(half);
                Rect::from_min_max(center - half, center + half)
            };
            let (all, dead) = (square(whole), whole * inner);
            painter.rect_filled(all, 0.0, works);
            let upright = Rect::from_min_max(
                Pos2::new(center.x - dead, all.min.y),
                Pos2::new(center.x + dead, all.max.y),
            );
            let level = Rect::from_min_max(
                Pos2::new(all.min.x, center.y - dead),
                Pos2::new(all.max.x, center.y + dead),
            );
            painter.rect_filled(upright, 0.0, palette.input);
            painter.rect_filled(level, 0.0, palette.input);
            painter.rect_stroke(square(whole * outer), 0.0, 1.5, palette.accent_active);
            painter.rect_stroke(all, 0.0, 1.0, palette.stroke_strong);
        }
    }
}

pub(super) fn trigger_list(
    ui: &mut Ui,
    triggers: &mut Vec<InputTrigger>,
    own: &str,
    actions: &[String],
    icons: &Icons,
    goes_to: Option<usize>,
) {
    let draw = |ui: &mut Ui, it: &mut InputTrigger| trigger_rows(ui, it, own, actions);
    list_of(ui, triggers, goes_to, draw, icons);
    let all = every_trigger();
    let names = all
        .each_ref()
        .map(|it| (trigger_label(it), trigger_help(it)));
    if let Some(at) = add_menu(ui, "Add Trigger", &names, icons) {
        triggers.extend(all.into_iter().nth(at));
    }
}

/// As they are when they are added.
fn every_trigger() -> [InputTrigger; 7] {
    [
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
    ]
}

/// Which one it is, and under it the numbers of those that have some.
fn trigger_rows(ui: &mut Ui, it: &mut InputTrigger, own: &str, actions: &[String]) -> Rect {
    let label = trigger_label(it);
    let row = |label| {
        let row = FormRow::new(label).label_width(LABEL_W);
        row.no_reset().max_field(FIELD_W)
    };
    let mut other = None;
    let first = row(TRIGGER).help("When the action happens").show(ui, |ui| {
        ui.name_next("kind");
        let list = ComboBox::new("trigger").selected_text(label).width(FIELD_W);
        list.show_ui(ui, |ui| {
            for one in every_trigger() {
                let mut is_it = trigger_label(&one) == label;
                let name = trigger_label(&one);
                let line = SelectableValue::new(&mut is_it, true, name).show(ui);
                if line.hovered {
                    show_tooltip_for(ui, line.rect, trigger_help(&one));
                }
                if line.clicked && name != label {
                    other = Some(one);
                }
            }
        });
    });
    ui.add_space(GAP);
    let is_plain = matches!(
        it,
        InputTrigger::Down | InputTrigger::Pressed | InputTrigger::Released
    );
    let is_there = |name: &str| actions.iter().any(|it| it == name);
    let problem = trigger_problem(it, own, is_there);
    let mut rect = first.rect;
    if !is_plain {
        let fields = row("").name(label).warning(problem);
        rect = fields
            .show(ui, |ui| trigger_fields(ui, it, own, actions))
            .rect;
        ui.add_space(GAP);
    }
    if problem.is_none() {
        below(ui, LABEL_W, FIELD_W, |ui| explain(ui, trigger_help(it)));
    }
    if let Some(other) = other {
        *it = other;
    }
    rect
}

fn trigger_fields(ui: &mut Ui, trigger: &mut InputTrigger, own: &str, actions: &[String]) {
    let seconds = |ui: &mut Ui, name: &str, value: &mut f32, width: f32| {
        ui.name_next(name);
        let field = DragValue::new(value).range(0.01..=10.0).speed(0.02);
        field.unit("s").width(width).show(ui);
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
            let shown = match action_name.is_empty() {
                true => "Choose an action".to_string(),
                false => pretty_name(action_name),
            };
            ui.name_next("action");
            ComboBox::new("chord action")
                .selected_text(shown)
                .width(FIELD_W)
                .show_ui(ui, |ui| {
                    for action in actions.iter().filter(|it| *it != own) {
                        let mut is_it = action == action_name;
                        if SelectableValue::new(&mut is_it, true, pretty_name(action))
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
