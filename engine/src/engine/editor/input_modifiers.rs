//! The lists of modifiers and triggers on the Input page.

use crusty_gui::context::Ui;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::widgets::{
    show_tooltip_for, Button, Checkbox, ComboBox, DragValue, DragValueOutput, FormRow, Note, Popup,
    SelectableValue,
};

use super::input_editors_crusty::{trash_button, Icons, FIELD_W, GAP, LABEL_W, PAD};
use super::input_errors::{modifier_problem, trigger_conflict, trigger_problem, TRIGGER};
use super::input_labels::{
    curve_label, modifier_help, modifier_label, pretty_name, swizzle_label, trigger_help,
    trigger_label, SWIZZLE_ORDERS,
};
use super::row_layout::axis_colors;
use super::settings_rows::{below, choice, label_toggles};
use crate::engine::input::action::{GamepadAxisType, InputSource};
use crate::engine::input::modifier::{CurveType, DeadZoneKind, InputModifier, SwizzleOrder};
use crate::engine::input::trigger::InputTrigger;
use crate::engine::input::value::InputValueType;

/// A button that adds one of `options`, which it shows when it is clicked. Each is a name
/// and what it is for.
fn add_menu(ui: &mut Ui, label: &str, options: &[(&str, &str, Option<String>)]) -> Option<usize> {
    let id = ui.alloc_id(("add menu", label));
    let button = Button::add(ui, label);
    ui.name_next("add");
    let button = button.show(ui);
    if button.clicked {
        Popup::toggle(ui, id);
    }
    let mut chosen = None;
    Popup::new(id, button.rect, 220.0).show(ui, |ui| {
        ui.named("add", |ui| {
            for (at, (name, help, blocked)) in options.iter().enumerate() {
                if let Some(why) = blocked {
                    ui.menu_item_blocked(name, None, Some(why));
                    continue;
                }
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

/// The row of what a link leads to, with the lines below it that say what is wrong.
fn with_message(row: Rect) -> Rect {
    let below = Vec2::new(0.0, row.height() * 2.5);
    Rect::from_min_max(row.min, row.max + below)
}

/// Rows of a list, each with the button that takes it out: `1/Dead zone/Inner`, `1/remove`,
/// `add`. `draw` hears whether the way of a link leads to its item. The item `skip` is
/// drawn elsewhere.
fn list_of<T>(
    ui: &mut Ui,
    items: &mut Vec<T>,
    [goes_to, skip]: [Option<usize>; 2],
    draw: impl Fn(&mut Ui, &mut T, bool, &[T], &[T]) -> bool,
    icons: &Icons,
) {
    let mut removed = None;
    for at in 0..items.len() {
        if skip == Some(at) {
            continue;
        }
        ui.named(&(at + 1).to_string(), |ui| {
            let height = ui.style().metrics.control_height;
            let start = ui.cursor();
            let (before, tail) = items.split_at_mut(at);
            let Some((item, after)) = tail.split_first_mut() else {
                return;
            };
            let remove = draw(ui, item, goes_to == Some(at), before, after);
            let at_end = start + Vec2::new(LABEL_W + FIELD_W + PAD, 0.0);
            let trash = Rect::from_min_size(at_end, Vec2::splat(height));
            if trash_button(ui, None, trash, "remove", "Remove", icons) || remove {
                removed = Some(at);
            }
        });
        ui.add_space(GAP);
    }
    if let Some(at) = removed {
        items.remove(at);
    }
}

/// As it is when it is added.
const NEW_DEAD_ZONE: InputModifier = InputModifier::DeadZone {
    lower: 0.15,
    upper: 0.95,
    kind: DeadZoneKind::Radial,
};

/// Whose modifiers a list has.
#[derive(Clone, Copy)]
pub(super) enum ModifiersOf<'a> {
    Key(&'a InputSource),
    Action,
}

impl ModifiersOf<'_> {
    /// How the dead zone looks. The value of a key has one axis until it gets to the action,
    /// also in one that takes two: there is nothing round about it.
    fn zone_shape(self, value_type: InputValueType) -> ZoneShape {
        use GamepadAxisType::{LeftTrigger, RightTrigger};
        let has_one_axis = matches!(value_type, InputValueType::Digital | InputValueType::Axis1D);
        match self {
            Self::Key(InputSource::GamepadAxis(LeftTrigger | RightTrigger)) => ZoneShape::Pull,
            Self::Key(_) => ZoneShape::Line,
            Self::Action if has_one_axis => ZoneShape::Line,
            Self::Action => ZoneShape::Area,
        }
    }
}

/// Where the values of a dead zone lie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ZoneShape {
    /// From nothing to a full pull.
    Pull,
    /// To both sides.
    Line,
    /// Any way from the middle: here a dead zone is round, or for each axis.
    Area,
}

/// The dead zone of a stick or a trigger of a gamepad is a switch above the list.
pub(super) fn modifier_list(
    ui: &mut Ui,
    modifiers: &mut Vec<InputModifier>,
    value_type: InputValueType,
    icons: &Icons,
    goes_to: Option<usize>,
    of: ModifiersOf,
) {
    let of_stick = matches!(of, ModifiersOf::Key(InputSource::GamepadAxis(_)));
    let shape = of.zone_shape(value_type);
    let zone = of_stick.then(|| stick_dead_zone(ui, modifiers, goes_to, shape));
    let skip = zone.and_then(|(at, _)| at);
    let draw = |ui: &mut Ui, it: &mut InputModifier, goes_here: bool, _: &[_], _: &[_]| {
        modifier_rows(ui, it, value_type, goes_here, shape);
        false
    };
    let added = ui.alloc_id("added modifier");
    list_of(ui, modifiers, [goes_to, skip], draw, icons);
    if ui.ctx_mut().memory.data_remove::<()>(added).is_some() {
        // The last modifier may have more below its fields, such as a dead zone preview.
        ui.scroll_to(Rect::from_min_size(ui.cursor(), Vec2::splat(1.0)));
    }
    let mut all = vec![
        InputModifier::Negate {
            x: true,
            y: false,
            z: false,
        },
        InputModifier::Scale {
            factor: glam::Vec3::ONE,
        },
        NEW_DEAD_ZONE,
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
    all.retain(|it| !(of_stick && is_dead_zone(it)));
    let names: Vec<_> = all
        .iter()
        .map(|it| (modifier_label(it), modifier_help(it), None))
        .collect();
    if let Some(at) = add_menu(ui, "Add Modifier", &names) {
        modifiers.extend(all.into_iter().nth(at));
        ui.ctx_mut().memory.data_insert(added, ());
    }
    // After the list, which counts the places as they were.
    match zone {
        Some((None, true)) => modifiers.insert(0, NEW_DEAD_ZONE),
        Some((Some(at), false)) => {
            modifiers.remove(at);
        }
        _ => {}
    }
}

fn is_dead_zone(modifier: &InputModifier) -> bool {
    matches!(modifier, InputModifier::DeadZone { .. })
}

/// A stick has its dead zone as a switch of its own, and not as one more thing in a list:
/// nearly every stick needs one. Returns where it is among the modifiers, and whether the
/// user wants one.
fn stick_dead_zone(
    ui: &mut Ui,
    modifiers: &mut [InputModifier],
    goes_to: Option<usize>,
    shape: ZoneShape,
) -> (Option<usize>, bool) {
    let at = modifiers.iter().position(is_dead_zone);
    let mut is_on = at.is_some();
    let goes_here = at.is_some() && goes_to == at;
    let zone = at.and_then(|at| modifiers.get_mut(at));
    let label = modifier_label(&NEW_DEAD_ZONE);
    // What scripts call the first of a list, which it is when it is new.
    ui.named(&(at.unwrap_or(0) + 1).to_string(), |ui| {
        let start = ui.cursor();
        FormRow::new(label)
            .indent(16.0)
            .label_width(LABEL_W)
            .max_field(FIELD_W)
            .help(modifier_help(&NEW_DEAD_ZONE))
            .no_reset()
            .show(ui, |ui| {
                ui.name_next("on");
                Checkbox::new(&mut is_on, "").show(ui);
            });
        label_toggles(ui, start, (LABEL_W, label), &mut is_on);
        ui.add_space(GAP);
        if let Some(zone) = zone {
            zone_rows(ui, zone, shape, goes_here);
        }
    });
    (at, is_on)
}

fn modifier_rows(
    ui: &mut Ui,
    it: &mut InputModifier,
    value_type: InputValueType,
    goes_here: bool,
    shape: ZoneShape,
) {
    if is_dead_zone(it) {
        Note::new("Dead zone").show(ui);
        ui.add_space(PAD);
        return zone_rows(ui, it, shape, goes_here);
    }
    let [label, help] = [modifier_label(it), modifier_help(it)];
    let problem = modifier_problem(it);
    let row = FormRow::new(label).label_width(LABEL_W).max_field(FIELD_W);
    let swap_it = can_swap(it).then_some("Swap");
    let problem = problem.map(|why| Note::new(why).blocking(true).button(swap_it));
    let row = row.help(help).no_reset().note(problem);
    let row = row.show(ui, |ui| match goes_here {
        true => ui.focus_first(|ui| modifier_fields(ui, it, value_type)),
        false => modifier_fields(ui, it, value_type),
    });
    if row.fix {
        swap(it);
    }
    if goes_here {
        ui.scroll_to(with_message(row.rect));
    }
    ui.add_space(GAP);
}

/// The kind of a dead zone if there is a choice, and the picture of it, below its numbers.
fn dead_zone_more(
    ui: &mut Ui,
    modifier: &mut InputModifier,
    shape: ZoneShape,
    focus: Option<usize>,
) {
    let is_wrong = modifier_problem(modifier).is_some();
    let InputModifier::DeadZone { lower, upper, kind } = modifier else {
        return;
    };
    below(ui, LABEL_W, FIELD_W, |ui| {
        if shape != ZoneShape::Area {
            return explain_line(ui, [*lower, *upper], shape, is_wrong, focus);
        }
        dead_zone_kind(ui, kind);
        ui.add_space(GAP);
        explain_dead_zone(ui, [*lower, *upper], *kind, is_wrong);
    });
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
    let is_wrong = modifier_problem(modifier).is_some();
    let edge = |ui: &mut Ui, field: Rect| wrong_edge(ui, field, is_wrong);
    match modifier {
        InputModifier::Negate { x, y, z } => {
            let all = [(x, "x"), (y, "y"), (z, "z")];
            for (on, axis) in all.into_iter().take(axes) {
                Checkbox::new(on, axis).show(ui);
            }
        }
        InputModifier::DeadZone { .. } => {} // Has its own rows.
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

/// Each of two numbers that do not fit together has an edge. The row draws that of the last.
fn wrong_edge(ui: &mut Ui, field: Rect, is_wrong: bool) {
    if is_wrong {
        crusty_gui::widgets::error_sign(ui, field);
        ui.mark_row_field(field);
    }
}

/// Keep the same columns for a stick and for an action modifier.
fn zone_rows(ui: &mut Ui, zone: &mut InputModifier, shape: ZoneShape, goes_here: bool) {
    let problem = modifier_problem(zone);
    let swaps = can_swap(zone);
    let InputModifier::DeadZone { lower, upper, .. } = zone else {
        return;
    };
    let mut focus = None;
    let mut fix = false;
    ui.named("Dead zone", |ui| {
        for (i, (name, value)) in [("Inner", lower), ("Outer", upper)].into_iter().enumerate() {
            let mut row = FormRow::new(name)
                .indent(16.0)
                .label_width(LABEL_W)
                .max_field(FIELD_W)
                .no_reset();
            if i == 0 {
                row = row.help("Moves smaller than this are ignored");
            } else {
                let swap_it = swaps.then_some("Swap");
                row = row.note(problem.map(|why| Note::new(why).blocking(true).button(swap_it)));
            }
            let row = row.show(ui, |ui| {
                let field = DragValue::new(value)
                    .range(0.0..=1.0)
                    .speed(0.01)
                    .decimals(2)
                    .range_line(true)
                    .width(ui.available_size().x);
                let field = if goes_here && i == 0 {
                    ui.focus_first(|ui| field.show(ui))
                } else {
                    field.show(ui)
                };
                if field.pressed
                    || ui
                        .ctx()
                        .memory
                        .focused_widget
                        .is_some_and(|id| id == field.id || id == field.id.with("text"))
                {
                    focus = Some(i);
                }
            });
            if goes_here && i == 0 {
                ui.scroll_to(with_message(row.rect));
            }
            fix |= row.fix;
            ui.add_space(GAP);
        }
    });
    if fix {
        swap(zone);
    }
    dead_zone_more(ui, zone, shape, focus);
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

/// What its two numbers mean on a stick. Numbers that do not fit together keep their
/// picture: it shows which of them is in the way.
fn explain_dead_zone(ui: &mut Ui, numbers: [f32; 2], kind: DeadZoneKind, is_wrong: bool) {
    const PICTURE: f32 = 56.0;
    ui.horizontal(|ui| {
        ui.set_spacing(10.0);
        let place = ui.allocate(Vec2::splat(PICTURE));
        paint_dead_zone(
            ui,
            place,
            numbers.map(|it| it.clamp(0.0, 1.0)),
            kind,
            is_wrong,
        );
        if !is_wrong {
            Note::new("The dark area ignores small movements. The outline marks full input.")
                .show(ui);
        }
    });
}

/// Zero is the resting position. A trigger pulls one way and a stick moves both ways.
fn explain_line(
    ui: &mut Ui,
    numbers: [f32; 2],
    shape: ZoneShape,
    is_wrong: bool,
    focus: Option<usize>,
) {
    let style = ui.style();
    let palette = style.palette;
    let font = style.fonts.small;
    let mono = crusty_gui::text::FontFamily::Mono;
    let room = ui.allocate(Vec2::new(ui.available_size().x.min(FIELD_W), 54.0));
    let bar = Rect::from_min_size(
        room.min + Vec2::new(8.0, 23.0),
        Vec2::new(room.width() - 16.0, 12.0),
    );
    let [inner, outer] = numbers.map(|it| it.clamp(0.0, 1.0));
    let (zero, whole, sides) = match shape {
        ZoneShape::Pull => (bar.min.x, bar.width(), &[1.0][..]),
        _ => (bar.center().x, bar.width() * 0.5, &[-1.0, 1.0][..]),
    };
    let mut painter = ui.painter();
    painter.rect_filled(bar, 0.0, palette.active);
    painter.rect_stroke(bar, 0.0, 1.0, palette.stroke_strong);
    let mut number = |x, text: &str| {
        let w = painter.measure_text_family(text, font, None, mono).x;
        painter.text_family(
            Pos2::new(x - w * 0.5, bar.max.y + 2.0),
            text,
            font,
            palette.text_secondary,
            None,
            mono,
        );
    };
    number(zero, "0");
    for side in sides {
        number(zero + side * whole, if *side < 0.0 { "−1" } else { "1" });
    }
    for side in sides {
        let end = zero + side * whole * inner;
        let dead = Rect::from_min_max(
            Pos2::new(zero.min(end), bar.min.y),
            Pos2::new(zero.max(end), bar.max.y),
        );
        painter.rect_filled(dead, 0.0, palette.input);
        let width = if focus == Some(0) { 3.0 } else { 1.5 };
        painter.line_segment(
            Pos2::new(end, bar.min.y),
            Pos2::new(end, bar.max.y),
            width,
            palette.text,
        );
        let x = zero + side * whole * outer;
        let mark = if focus == Some(1) { 5.0 } else { 3.5 };
        let tip = Pos2::new(x, bar.min.y + 1.0);
        let color = if is_wrong {
            palette.danger_text
        } else {
            palette.text_secondary
        };
        painter.convex_polygon_filled(
            vec![
                tip,
                tip - Vec2::new(mark, mark + 2.0),
                tip + Vec2::new(mark, -mark - 2.0),
            ],
            color,
        );
        painter.line_segment(tip, Pos2::new(x, bar.max.y), 1.5, color);
    }
    let inner_x = zero + inner * whole;
    let outer_x = zero + outer * whole;
    // Keep the words apart even for two nearly equal thresholds.
    let outer_left = (outer_x - 14.0)
        .min(room.max.x - 34.0)
        .max(room.min.x + 42.0);
    let inner_left = (inner_x - 14.0).clamp(room.min.x, outer_left - 38.0);
    for (text, x, left, color) in [
        ("Inner", inner_x, inner_left, palette.text),
        ("Outer", outer_x, outer_left, palette.text_secondary),
    ] {
        let at = Pos2::new(left, room.min.y);
        painter.text(at, text, font, color, None);
        painter.line_segment(
            at + Vec2::new(14.0, 14.0),
            Pos2::new(x, bar.min.y - 3.0),
            1.0,
            color,
        );
    }
}

/// A stick from above: dark where a push does nothing, a line from where it is all.
fn paint_dead_zone(
    ui: &mut Ui,
    place: Rect,
    [inner, outer]: [f32; 2],
    kind: DeadZoneKind,
    is_wrong: bool,
) {
    let palette = ui.style().palette;
    let center = place.center();
    let whole = place.width() * 0.5 - 1.0;
    let works = palette.active;
    let line = match is_wrong {
        true => super::theme::Palette::invariant_status().error,
        false => palette.accent_active,
    };
    let mut painter = ui.painter();
    match kind {
        DeadZoneKind::Radial => {
            painter.circle_filled(center, whole, works);
            painter.circle_filled(center, whole * inner, palette.input);
            painter.circle_stroke(center, whole * outer, 1.5, line);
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
            painter.rect_stroke(square(whole * outer), 0.0, 1.5, line);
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
    let draw = |ui: &mut Ui, it: &mut InputTrigger, goes_here: bool, before: &[_], after: &[_]| {
        trigger_rows(ui, it, (own, actions), goes_here, before, after)
    };
    list_of(ui, triggers, [goes_to, None], draw, icons);
    let all = every_trigger();
    let names = all.each_ref().map(|it| {
        (
            trigger_label(it),
            trigger_help(it),
            trigger_conflict(triggers, it, &[]),
        )
    });
    if let Some(at) = add_menu(ui, "Add Trigger", &names) {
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

/// What the row below the kind of a trigger is called.
fn fields_label(trigger: &InputTrigger) -> &'static str {
    match trigger {
        InputTrigger::Held { .. } => "Hold time",
        InputTrigger::Tap { .. } => "Longest press",
        InputTrigger::Pulse { .. } => "Every",
        InputTrigger::ChordAction { .. } => "Action",
        InputTrigger::Down | InputTrigger::Pressed | InputTrigger::Released => "",
    }
}

/// Which one it is, and under it the numbers of those that have some. `others` is the
/// action that has it, and all there are.
fn trigger_rows(
    ui: &mut Ui,
    it: &mut InputTrigger,
    (own, actions): (&str, &[String]),
    goes_here: bool,
    before: &[InputTrigger],
    after: &[InputTrigger],
) -> bool {
    let label = trigger_label(it);
    let conflict = trigger_conflict(before, it, &[]);
    let fix = conflict.as_ref().map(|_| format!("Remove {label}"));
    let row = |label| {
        let row = FormRow::new(label).label_width(LABEL_W);
        row.no_reset().max_field(FIELD_W)
    };
    let mut other = None;
    let conflict = conflict
        .as_deref()
        .map(|why| Note::new(why).blocking(true).button(fix.as_deref()));
    let first = row(TRIGGER)
        .help(trigger_help(it))
        .note(conflict)
        .show(ui, |ui| {
            ui.name_next("kind");
            let list = ComboBox::new("trigger").selected_text(label).width(FIELD_W);
            list.show_ui(ui, |ui| {
                for one in every_trigger() {
                    let mut is_it = trigger_label(&one) == label;
                    let name = trigger_label(&one);
                    if let Some(why) = trigger_conflict(before, &one, after) {
                        ui.menu_item_blocked(name, None, Some(&why));
                        continue;
                    }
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
    let is_there = |name: &str| actions.iter().any(|it| it == name);
    let problem = trigger_problem(it, own, is_there);
    let mut rect = first.rect;
    let fields = fields_label(it);
    if !fields.is_empty() {
        // What scripts call it stays the kind, whatever its row says.
        let fields = row(fields)
            .name(label)
            .note(problem.map(|why| Note::new(why).blocking(true)));
        let fields = fields.show(ui, |ui| match goes_here {
            // The field that is wrong, and not the kind above it.
            true => ui.focus_first(|ui| trigger_fields(ui, it, own, actions)),
            false => trigger_fields(ui, it, own, actions),
        });
        rect = fields.rect;
        ui.add_space(GAP);
    }
    if goes_here {
        ui.scroll_to(with_message(rect));
    }
    if let Some(other) = other {
        *it = other;
    }
    first.fix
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

#[cfg(test)]
mod tests {
    use super::*;

    /// One axis of a stick has a bar, also in an action that takes both.
    #[test]
    fn only_a_value_of_two_axes_has_a_round_dead_zone() {
        let both = InputValueType::Axis2D;
        let stick = InputSource::GamepadAxis(GamepadAxisType::LeftStickX);
        let trigger = InputSource::GamepadAxis(GamepadAxisType::RightTrigger);
        assert_eq!(ModifiersOf::Key(&stick).zone_shape(both), ZoneShape::Line);
        assert_eq!(ModifiersOf::Key(&trigger).zone_shape(both), ZoneShape::Pull);
        assert_eq!(ModifiersOf::Action.zone_shape(both), ZoneShape::Area);
        let one = InputValueType::Axis1D;
        assert_eq!(ModifiersOf::Action.zone_shape(one), ZoneShape::Line);
    }
}
