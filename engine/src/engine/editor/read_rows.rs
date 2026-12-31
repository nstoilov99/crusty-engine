//! The rows of a value that nobody can change now, such as while the game runs: the same
//! labels in the same places as in [`rows`](super::rows), with text in place of fields.

use std::borrow::Cow;

use crusty_gui::context::Ui;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{format_number, show_tooltip_for, unit_suffix, MIXED};
use glam::Quat;
use schema::{Angle, Field, Kind, Step, Value};

use super::icons::{own_colors, paint_icon};
use super::inspector_panel::quaternion_to_euler_degrees;
use super::pick_list::Picture;
use super::row_layout::{label_of, FIELD_H, GAP};
use super::rows::{
    alone, field_label, is_hidden, is_pointed, is_vector, line, numbers, screen_color, unknown,
    About, Objects, INDENT,
};
use super::theme::Palette;

const CHIP_H: f32 = 18.0;

pub(super) struct ReadRows<'a> {
    pub objects: &'a dyn Objects,
    /// Of the same type: a row says where one of them is not the same.
    pub others: Cow<'a, [Value]>,
    path: Vec<Step>,
    /// The field below the pointer.
    pub pointed: Option<Vec<Step>>,
}

/// A piece of a row's text.
pub(super) struct Piece {
    text: String,
    family: FontFamily,
    color: Color,
}

impl<'a> ReadRows<'a> {
    pub fn new(objects: &'a dyn Objects, others: &'a [Value]) -> Self {
        Self {
            objects,
            others: Cow::Borrowed(others),
            path: Vec::new(),
            pointed: None,
        }
    }

    pub fn field(&mut self, ui: &mut Ui, field: &Field, value: Option<&Value>) {
        let value = value.unwrap_or(field.when_missing());
        self.called(ui, &field_label(field), field, value);
    }

    /// The row of `field` with another label.
    pub fn called(&mut self, ui: &mut Ui, label: &str, field: &Field, value: &Value) {
        let top = ui.cursor();
        self.below(Step::Field(field.key.clone()), |rows| {
            rows.node(ui, &About::of(label, field), &field.kind, value);
            // One in it was first.
            if rows.pointed.is_none() && is_pointed(ui, top) {
                rows.pointed = Some(rows.path.clone());
            }
        });
    }

    /// The row of something that is no field of a component of its own. `others` has what the
    /// others show there.
    pub fn stand_in(
        &mut self,
        ui: &mut Ui,
        label: &str,
        field: &Field,
        value: &Value,
        others: impl Iterator<Item = Value>,
    ) {
        let others = Cow::Owned(others.map(|it| alone(field, it)).collect());
        let others = std::mem::replace(&mut self.others, others);
        self.called(ui, label, field, value);
        self.others = others;
    }

    /// What is on or off, side by side. Those that are on stand out.
    pub fn switches(&mut self, ui: &mut Ui, fields: &[&Field], value: &Value) {
        let style = ui.style();
        let (font, border) = (style.fonts.small, style.metrics.border);
        let mut at = ui.cursor();
        let (start, end) = (at.x, ui.available().max.x);
        for field in fields {
            let Some(Value::Bool(on)) = value.field(&field.key) else {
                continue;
            };
            let label = field_label(field);
            let same = |other: &Value| other.field(&field.key) == Some(&Value::Bool(*on));
            let is_mixed = !self.others.iter().all(same);
            let on = *on && !is_mixed;
            let shown = match is_mixed {
                true => format!("{label}: {MIXED}"),
                false => label.clone(),
            };
            let size = ui.painter().measure_text(&shown, font, None);
            let width = size.x + 24.0;
            if at.x > start && at.x + width > end {
                at = Pos2::new(start, at.y + CHIP_H + GAP);
            }
            let chip = Rect::from_min_size(at, Vec2::new(width, CHIP_H));
            at.x += width + GAP;

            let palette = &style.palette;
            let good = Palette::invariant_status().success;
            let (line, dot, text) = match on {
                true => (good, good, palette.text),
                false => (
                    palette.stroke,
                    palette.text_disabled,
                    palette.text_secondary,
                ),
            };
            let round = style.rounding.widget;
            if on {
                ui.painter().rect_filled(chip, round, good.with_alpha(0.06));
            }
            ui.painter().rect_stroke(chip, round, border, line);
            let mid = chip.center().y;
            let dot_at = Pos2::new(chip.min.x + 9.0, mid);
            ui.painter().circle_filled(dot_at, 3.0, dot);
            let text_at = Pos2::new(chip.min.x + 16.0, mid - size.y * 0.5);
            ui.painter().text(text_at, &shown, font, text, None);
            let id = ui.alloc_id(&field.key);
            ui.name_next(&label);
            if let Some(node) = ui.record(id, WidgetKind::Label, &shown, chip) {
                node.checked = Some(on);
            }
            if ui.contains_pointer(chip) {
                self.pointed = Some(vec![Step::Field(field.key.clone())]);
                if !field.help.is_empty() {
                    show_tooltip_for(ui, chip, &field.help);
                }
            }
        }
        if at.x > start {
            let height = at.y - ui.cursor().y + CHIP_H + GAP;
            ui.allocate(Vec2::new(ui.available_size().x, height));
        }
    }

    fn below(&mut self, step: Step, draw: impl FnOnce(&mut Self)) {
        self.path.push(step);
        draw(self);
        self.path.pop();
    }

    fn others(&self) -> impl Iterator<Item = Option<&Value>> {
        self.others.iter().map(|other| other.at(&self.path))
    }

    fn indent(&self) -> f32 {
        let inner = self.path.iter().skip(1);
        inner.filter(|step| !matches!(step, Step::Case(_))).count() as f32 * INDENT
    }

    /// A value with all that is in it.
    fn node(&mut self, ui: &mut Ui, about: &About<'_>, kind: &Kind, value: &Value) {
        let is_mixed = self.others().any(|other| other != Some(value));
        match (kind, value) {
            (Kind::Optional(inner), value) if *value != Value::None => {
                self.node(ui, about, inner, value);
            }
            (Kind::Type(ty), Value::Struct(_)) => {
                self.row(ui, about, |_, _, _| ());
                ui.named(about.label, |ui| {
                    for field in ty.fields().iter().filter(|it| !is_hidden(it)) {
                        self.field(ui, field, value.field(&field.key));
                    }
                });
            }
            (Kind::Type(ty), Value::Choice(key, _)) => {
                let is_other = |other: Option<&Value>| match other {
                    Some(Value::Choice(other, _)) => other != key,
                    _ => true,
                };
                if self.others().any(is_other) {
                    self.mixed(ui, about);
                    return;
                }
                self.words(ui, about, &label_of(key), false);
                let case = ty.cases().iter().find(|case| case.key == *key);
                self.below(Step::Case(key.clone()), |rows| {
                    ui.named(about.label, |ui| {
                        for field in case.map_or(&[][..], |case| &case.fields) {
                            if !is_hidden(field) {
                                rows.field(ui, field, value.field(&field.key));
                            }
                        }
                    });
                });
            }
            (Kind::List(_) | Kind::Array(..), Value::List(items))
                if items.iter().all(|item| matches!(item, Value::Bool(_)))
                    && (1..=4).contains(&items.len()) =>
            {
                let axes = ["X", "Y", "Z", "W"].iter().zip(items);
                let on = axes.filter(|(_, item)| **item == Value::Bool(true));
                let on: Vec<_> = on.map(|(name, _)| *name).collect();
                match on.is_empty() {
                    _ if is_mixed => self.mixed(ui, about),
                    true => self.words(ui, about, "None", false),
                    false => self.words(ui, about, &on.join(" "), false),
                }
            }
            (Kind::List(item) | Kind::Array(item, _), Value::List(items)) => {
                let is_other = |other: Option<&Value>| match other {
                    Some(Value::List(other)) => other.len() != items.len(),
                    _ => true,
                };
                if self.others().any(is_other) {
                    self.mixed(ui, about);
                    return;
                }
                self.words(ui, about, &count_of(items.len()), true);
                ui.named(about.label, |ui| {
                    for (place, value) in items.iter().enumerate() {
                        let label = (place + 1).to_string();
                        self.below(Step::Index(place), |rows| {
                            rows.node(ui, &About::new(&label), item, value);
                        });
                    }
                });
            }
            (Kind::Map(item), Value::Map(map)) => {
                let is_other = |other: Option<&Value>| match other {
                    Some(Value::Map(other)) => !other.keys().eq(map.keys()),
                    _ => true,
                };
                if self.others().any(is_other) {
                    self.mixed(ui, about);
                    return;
                }
                self.words(ui, about, &count_of(map.len()), true);
                ui.named(about.label, |ui| {
                    for (key, value) in map {
                        self.below(Step::Key(key.clone()), |rows| {
                            rows.node(ui, &About::new(key), item, value);
                        });
                    }
                });
            }
            (Kind::Vector(count), value) if is_vector(value, *count) => {
                let numbers = numbers(value).unwrap_or_default();
                self.vector(ui, about, &numbers, about.unit, |other| {
                    self::numbers(other)
                });
            }
            (Kind::Rotation, value) if is_vector(value, 4) => {
                let angles = |value: &Value| {
                    let numbers = numbers(value).filter(|numbers| numbers.len() == 4)?;
                    let turn = Quat::from_slice(&numbers);
                    Some(quaternion_to_euler_degrees(&turn).to_vec())
                };
                let shown = angles(value).unwrap_or_default();
                self.vector(ui, about, &shown, "\u{b0}", angles);
            }
            _ if is_mixed => self.mixed(ui, about),
            (Kind::Color(count @ (3 | 4)), value) if is_vector(value, *count) => {
                let numbers = numbers(value).unwrap_or_default();
                self.row(ui, about, |_, ui, room| {
                    swatch(ui, room, &numbers, about.srgb)
                });
            }
            (Kind::Entity { .. }, Value::Text(id)) if !id.is_empty() => {
                let object = self.objects.find(id);
                self.row(ui, about, |_, ui, room| match object {
                    Some(it) => {
                        let mut room = room;
                        if let Picture::Icon(Some(icon)) = it.picture {
                            let at = Pos2::new(room.min.x + 8.0, room.center().y);
                            paint_icon(ui, icon, at, 16.0, own_colors(false));
                            room.min.x += 20.0;
                        }
                        let color = ui.style().palette.text;
                        read_out(ui, room, &[word(&it.name, color)], &it.name);
                    }
                    None => {
                        let error = Palette::invariant_status().error;
                        let text = "Not in the scene";
                        read_out(ui, room, &[word(text, error)], text);
                    }
                });
            }
            (_, Value::Raw(text)) => self.row(ui, about, |_, ui, room| unknown(ui, room, text)),
            (_, Value::None) => self.words(ui, about, "Not set", true),
            (Kind::Entity { .. } | Kind::Asset(_), Value::Text(text)) if text.is_empty() => {
                self.words(ui, about, "Not set", true);
            }
            (Kind::Asset(_), Value::Text(path)) => {
                // As in the field: the whole path is in the tooltip.
                let file = std::path::Path::new(path).file_name();
                let file = file.map_or(path.into(), |file| file.to_string_lossy());
                self.row(ui, about, |_, ui, room| {
                    let color = ui.style().palette.text;
                    let is_cut = read_out(ui, room, &[word(&file, color)], path);
                    if !is_cut && ui.contains_pointer(room) {
                        show_tooltip_for(ui, room, path);
                    }
                });
            }
            (_, Value::Text(text)) => {
                self.row(ui, about, |_, ui, room| path_text(ui, room, text));
            }
            (_, Value::Bool(on)) => {
                self.words(ui, about, if *on { "on" } else { "off" }, false);
            }
            (_, Value::Int(int)) => self.number(ui, about, int.value.to_string(), about.unit),
            (Kind::Angle(Angle::Radians), Value::F32(angle)) => {
                self.number(ui, about, degrees(angle.to_degrees()), "\u{b0}");
            }
            (Kind::Angle(_), Value::F32(angle)) => {
                self.number(ui, about, degrees(*angle), "\u{b0}");
            }
            (_, Value::F32(number)) => self.number(ui, about, exact(*number), about.unit),
            _ => self.row(ui, about, |_, ui, room| unknown(ui, room, "")),
        }
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        about: &About<'_>,
        value: impl FnOnce(&mut Self, &mut Ui, Rect),
    ) {
        let (_, room) = line(ui, about, self.indent());
        ui.named_field(about.label, |ui| value(self, ui, room));
    }

    /// A row that says this. `dim`: it is no value.
    fn words(&mut self, ui: &mut Ui, about: &About<'_>, text: &str, dim: bool) {
        self.row(ui, about, |_, ui, room| {
            let palette = ui.style().palette;
            let color = if dim {
                palette.text_secondary
            } else {
                palette.text
            };
            read_out(ui, room, &[word(text, color)], text);
        });
    }

    fn mixed(&mut self, ui: &mut Ui, about: &About<'_>) {
        self.row(ui, about, |_, ui, room| {
            let color = ui.style().palette.text_disabled;
            read_out(ui, room, &[word(MIXED, color)], MIXED);
        });
    }

    fn number(&mut self, ui: &mut Ui, about: &About<'_>, number: String, unit: &str) {
        self.row(ui, about, |_, ui, room| {
            let pieces = with_unit(ui, &number, unit);
            read_out(ui, room, &pieces, &joined(&pieces));
        });
    }

    /// Numbers side by side, each with the letter of its axis.
    fn vector(
        &mut self,
        ui: &mut Ui,
        about: &About<'_>,
        numbers: &[f32],
        unit: &str,
        of: impl Fn(&Value) -> Option<Vec<f32>>,
    ) {
        let others: Vec<_> = self.others().map(|other| of(other?)).collect();
        // Two of them are below the first two of three.
        let count = numbers.len().max(3);
        let about = &About {
            numbers: count,
            ..*about
        };
        self.row(ui, about, |_, ui, room| {
            let axis = Palette::invariant_axis();
            let axes = [("X", axis.x), ("Y", axis.y), ("Z", axis.z)];
            let dim = ui.style().palette.text_secondary;
            let step = (room.width() + GAP) / count as f32;
            let is_angle = unit == "\u{b0}";
            for (place, number) in numbers.iter().enumerate() {
                let (name, color) = axes.get(place).copied().unwrap_or(("W", dim));
                let left = room.min.x + step * place as f32;
                let cell = Rect::from_min_max(
                    Pos2::new(left, room.min.y),
                    Pos2::new(left + step - GAP, room.max.y),
                );
                let same = |other: &Option<Vec<f32>>| {
                    let other = other.as_ref().and_then(|other| other.get(place));
                    other.is_some_and(|other| match is_angle {
                        // One rotation has several, which differ by a hair.
                        true => short(*other) == short(*number),
                        false => other == number,
                    })
                };
                let value = match others.iter().all(same) {
                    true if is_angle => with_unit(ui, &degrees(*number), unit),
                    true => with_unit(ui, &exact(*number), ""),
                    false => vec![word(MIXED, ui.style().palette.text_disabled)],
                };
                let whole = joined(&value);
                let mut pieces = vec![Piece {
                    text: format!("{name} "),
                    family: FontFamily::Mono,
                    color,
                }];
                pieces.extend(value);
                ui.name_next(&name.to_lowercase());
                read_out(ui, cell, &pieces, &whole);
            }
        });
    }
}

/// What a component is set to, in a few words: what says alone what it is, such as its mesh,
/// or else its first numbers, or else its first text or switch. `values`: one of each object
/// that is shown.
pub(super) fn summary(objects: &dyn Objects, fields: &[&Field], values: &[Value]) -> String {
    /// More would only be cut.
    const MOST: usize = 2;
    let words = |field: &Field, say: &dyn Fn(&Value) -> Option<String>| {
        let mut all = values.iter().map(|value| value.field(&field.key));
        // One of them can have nothing to say.
        let text = all.clone().flatten().find_map(say)?;
        let first = all.next()?;
        let is_same = all.all(|other| other == first);
        Some(if is_same { text } else { MIXED.into() })
    };
    let labelled = |field: &Field, text: String| format!("{} {text}", field_label(field));
    let names = fields.iter();
    let names = names.filter_map(|it| words(it, &|value| name_in(objects, &it.kind, value)));
    let names: Vec<_> = names.take(MOST).collect();
    if !names.is_empty() {
        return names.join(", ");
    }
    let mut numbers = Vec::new();
    for field in fields {
        if let Some(text) = words(field, &|value| number_in(field, value)) {
            numbers.push(labelled(field, text));
            // Several numbers are as long as two fields.
            if numbers.len() == MOST || matches!(field.kind, Kind::Vector(_)) {
                break;
            }
        }
    }
    if !numbers.is_empty() {
        return numbers.join(", ");
    }
    let other = |value: &Value| match value {
        Value::Text(text) if !text.is_empty() => Some(text.clone()),
        Value::Bool(on) => Some(if *on { "on" } else { "off" }.to_string()),
        _ => None,
    };
    let mut others = fields.iter();
    let other = others.find_map(|it| Some(labelled(it, words(it, &other)?)));
    other.unwrap_or_default()
}

/// A choice, a file or an object: it needs no label.
fn name_in(objects: &dyn Objects, kind: &Kind, value: &Value) -> Option<String> {
    match (kind, value) {
        (Kind::Optional(inner), value) => name_in(objects, inner, value),
        (Kind::Type(_), Value::Choice(key, _)) => Some(label_of(key)),
        (Kind::Asset(_), Value::Text(path)) => {
            let file = std::path::Path::new(path).file_name()?;
            Some(file.to_string_lossy().into_owned())
        }
        (Kind::Entity { .. }, Value::Text(id)) => Some(objects.find(id)?.name),
        _ => None,
    }
}

fn number_in(field: &Field, value: &Value) -> Option<String> {
    let (number, unit) = match (&field.kind, value) {
        (Kind::Vector(count), value) if is_vector(value, *count) => {
            let numbers = numbers(value)?.into_iter().map(short);
            (numbers.collect::<Vec<_>>().join(", "), "")
        }
        (Kind::Angle(Angle::Radians), Value::F32(angle)) => (degrees(angle.to_degrees()), "\u{b0}"),
        (Kind::Angle(_), Value::F32(angle)) => (degrees(*angle), "\u{b0}"),
        (_, Value::F32(number)) => (exact(*number), &*field.unit),
        (_, Value::Int(int)) => (int.value.to_string(), &*field.unit),
        _ => return None,
    };
    Some(number + &unit_suffix(unit))
}

fn count_of(items: usize) -> String {
    match items {
        0 => "Empty".into(),
        1 => "1 item".into(),
        count => format!("{count} items"),
    }
}

/// With up to three decimals. A field has as many as its drag needs, which depends on the
/// number and on the width of the panel: here they would come and go while the game runs.
fn short(number: f32) -> String {
    format_number(number, 1, 3)
}

/// An angle, as in a field.
fn degrees(angle: f32) -> String {
    format_number(angle, 0, 3)
}

/// The same, but a small number is not shown as nothing. A field does show that: an angle
/// that came back from a rotation is hardly ever zero.
fn exact(number: f32) -> String {
    match short(number) {
        text if text == "0.0" && number.abs() >= 1e-6 => {
            let digits = -number.abs().log10().floor();
            format!("{number:.*}", digits as usize)
        }
        text => text,
    }
}

pub(super) fn word(text: &str, color: Color) -> Piece {
    Piece {
        text: text.into(),
        family: FontFamily::Ui,
        color,
    }
}

fn with_unit(ui: &Ui, number: &str, unit: &str) -> Vec<Piece> {
    let palette = ui.style().palette;
    let piece = |text: String, color| Piece {
        text,
        family: FontFamily::Mono,
        color,
    };
    vec![
        piece(number.into(), palette.text),
        piece(unit_suffix(unit), palette.text_secondary),
    ]
}

fn joined(pieces: &[Piece]) -> String {
    pieces.iter().map(|piece| &*piece.text).collect()
}

/// The pieces one after the other in the middle of `room`. What is cut there is whole in a
/// tooltip. A script reads `whole`. Returns whether it is cut.
pub(super) fn read_out(ui: &mut Ui, room: Rect, pieces: &[Piece], whole: &str) -> bool {
    let font = ui.style().fonts.body;
    let mut x = room.min.x;
    let mut is_cut = false;
    for piece in pieces {
        let left = room.max.x - x;
        let measure = |ui: &mut Ui, text: &str| {
            let mut painter = ui.painter();
            painter.measure_text_family(text, font, None, piece.family)
        };
        let mut size = measure(ui, &piece.text);
        let mut shown = piece.text.clone();
        if size.x > left {
            is_cut = true;
            shown = ui.painter().elide(&piece.text, font, left, Elide::End);
            size = measure(ui, &shown);
        }
        let at = Pos2::new(x, room.center().y - size.y * 0.5);
        let mut painter = ui.painter();
        painter.text_family(at, &shown, font, piece.color, None, piece.family);
        x += size.x;
        if is_cut {
            break;
        }
    }
    let id = ui.alloc_id("value");
    // With no label of its own it is called as its row.
    if let Some(node) = ui.record(id, WidgetKind::Label, "", room) {
        node.text = whole.into();
    }
    if is_cut && ui.contains_pointer(room) {
        show_tooltip_for(ui, room, whole);
    }
    is_cut
}

/// A text, or a path: of one that does not fit, the end is what counts.
fn path_text(ui: &mut Ui, room: Rect, text: &str) {
    let font = ui.style().fonts.body;
    let color = ui.style().palette.text;
    let from = if text.contains('/') {
        Elide::Start
    } else {
        Elide::End
    };
    let shown = ui.painter().elide(text, font, room.width(), from);
    read_out(ui, room, &[word(&shown, color)], text);
    if shown != text && ui.contains_pointer(room) {
        show_tooltip_for(ui, room, text);
    }
}

fn swatch(ui: &mut Ui, room: Rect, numbers: &[f32], srgb: bool) {
    let Some(color) = screen_color(numbers, srgb) else {
        return;
    };
    let style = ui.style();
    let height = FIELD_H - 8.0;
    let at = Pos2::new(room.min.x, room.center().y - height * 0.5);
    let chip = Rect::from_min_size(at, Vec2::new(28.0, height));
    let round = style.rounding.widget;
    ui.painter().rect_filled(chip, round, color);
    let (border, line) = (style.metrics.border, style.palette.stroke);
    ui.painter().rect_stroke(chip, round, border, line);
    let text: Vec<_> = numbers.iter().map(|number| short(*number)).collect();
    let text = text.join(", ");
    let left = Rect::from_min_max(Pos2::new(chip.max.x + 6.0, room.min.y), room.max);
    let mono = Piece {
        text: text.clone(),
        family: FontFamily::Mono,
        color: style.palette.text_secondary,
    };
    read_out(ui, left, &[mono], &text);
}
