//! The rows of a value that nobody can change now, such as while the game runs: the same
//! labels and values in the same places as in [`rows`](super::rows), so that nothing jumps
//! when the game starts. A value is on the quiet ground of a field without its border,
//! and a switch is a tick on such a ground, or the ground alone.

use std::borrow::Cow;

use std::collections::HashMap;

use crusty_gui::context::Ui;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    decimals_of, format_number, hex_of, show_tooltip_for, unit_suffix, ColorField, MIXED,
};
use glam::Quat;
use schema::{Angle, Field, Kind, Step, Value};

use super::asset_browser::AssetBrowserPanel;
use super::asset_field_crusty::{asset_name, AssetField};
use super::icons::{own_colors, paint_icon};
use super::input_labels::pretty_name;
use super::inspector_panel::quaternion_to_euler_degrees;
use super::pick_list::Picture;
use super::row_layout::{
    axis_colors, cut_path, draw_label, label_width, sentence, LabelOf, END_W, FIELD_H, GAP,
    LABEL_ABOVE_H,
};
use super::rows::{
    alone, cell_widths, field_label, is_hidden, is_pointed, is_vector, line, mixed_fits, numbers,
    screen_color, unknown, About, Line, Objects, INDENT,
};
use super::theme::Palette;
use crate::engine::assets::asset_type::AssetType;

/// Between two that are on or off in a line.
const STATE_GAP: f32 = 12.0;
/// What an empty slot says, as that of an asset does.
const NOTHING: &str = "None";
/// What a value says that the game has only at times, while it has none.
const NOT_NOW: &str = "Not now";
/// What a setting says that can be left out, as the button of its field does.
const NOT_SET: &str = "Not set";
/// From the edge of the field of an axis to its letter, behind the strip in its colour.
const AXIS_X: f32 = 7.0;
/// Of that letter.
const AXIS_FONT: f32 = 10.0;
/// Beside the number of an axis.
const AXIS_GAP: f32 = 3.0;
/// Between the edge of a slot and the text in it, as in a field.
pub(super) const SLOT_PAD: f32 = 6.0;

/// What the row of an asset needs for its picture.
pub(super) struct Pictures<'a> {
    pub assets: &'a mut AssetBrowserPanel,
    pub icons: &'a HashMap<String, TextureId>,
}

pub(super) struct ReadRows<'a> {
    pub objects: &'a dyn Objects,
    /// With them an asset has its picture, as in the field. Without: its name.
    pub pictures: Option<Pictures<'a>>,
    /// The key that opens the whole help, which the help of a row names.
    pub help_key: &'a str,
    /// See [`Rows::mark`](super::rows::Rows::mark).
    pub mark: &'a str,
    /// Why the rows between others that can be changed cannot: their tooltips say so.
    pub why: &'a str,
    /// Of the same type: a row says where one of them is not the same.
    pub others: Cow<'a, [Value]>,
    path: Vec<Step>,
    /// Nothing is cut: a value that has no room beside its label is below it. Not for rows in
    /// the place of fields, which would be somewhere else then.
    pub is_whole: bool,
    /// The value alone, over the whole width: its name stands elsewhere.
    pub is_bare: bool,
    /// The line of the first value, for a button at its end.
    pub first: Option<Rect>,
    /// The field below the pointer.
    pub pointed: Option<Vec<Step>>,
    /// The values are what the game does right now, and no settings.
    pub is_live: bool,
    /// The game changes the numbers all the time: they have one decimal, or nobody could read
    /// them. The tooltip has the rest.
    pub is_moving: bool,
}

/// A piece of a row's text.
pub(super) struct Piece {
    text: String,
    family: FontFamily,
    color: Color,
}

impl Piece {
    pub fn new(text: &str, family: FontFamily, color: Color) -> Self {
        Self {
            text: text.into(),
            family,
            color,
        }
    }
}

impl<'a> ReadRows<'a> {
    pub fn new(objects: &'a dyn Objects, others: &'a [Value]) -> Self {
        Self {
            objects,
            pictures: None,
            help_key: "",
            mark: "",
            why: "",
            others: Cow::Borrowed(others),
            path: Vec::new(),
            is_whole: false,
            is_bare: false,
            first: None,
            pointed: None,
            is_live: false,
            is_moving: false,
        }
    }

    pub fn field(&mut self, ui: &mut Ui, field: &Field, value: Option<&Value>) {
        let value = value.unwrap_or(field.when_missing());
        self.called(ui, &field_label(field), field, value);
    }

    /// The row of `field` with another label.
    pub fn called(&mut self, ui: &mut Ui, label: &str, field: &Field, value: &Value) {
        let top = ui.cursor();
        let help = match field.help.is_empty() || self.why.is_empty() {
            true => format!("{}{}", field.help, self.why),
            false => format!("{}\n{}", field.help, self.why),
        };
        self.below(Step::Field(field.key.clone()), |rows| {
            let about = About {
                help: &help,
                help_key: rows.help_key,
                mark: rows.mark,
                ..About::of(label, field)
            };
            rows.node(ui, &about, &field.kind, value);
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

    /// What is on or off, in one row: before each its tick, as the rows of the components
    /// below have it. One alone is a row like any other.
    pub fn switches(&mut self, ui: &mut Ui, fields: &[&Field], value: &Value) {
        if let [field] = fields {
            self.field(ui, field, value.field(&field.key));
            return;
        }
        let style = ui.style();
        let font = style.fonts.body;
        let lead = style.sizes.checkbox + style.spacing.box_label_gap;
        let mut states = Vec::new();
        let mut widest = 0.0_f32;
        for field in fields {
            let Some(Value::Bool(on)) = value.field(&field.key) else {
                continue;
            };
            let label = field_label(field);
            let same = |other: &Value| other.field(&field.key) == Some(&Value::Bool(*on));
            let state = self.others.iter().all(same).then_some(*on);
            let shown = match state {
                None => format!("{label}: {MIXED}"),
                Some(_) => label.clone(),
            };
            widest = widest.max(lead + ui.painter().measure_text(&shown, font, None).x);
            states.push((field, label, shown, state));
        }
        let width = ui.available_size().x;
        let grid = StateGrid::of(width, states.len(), widest);
        let all = ui.allocate(Vec2::new(width, grid.height()));
        let line = Rect::from_min_size(all.min, Vec2::new(width, FIELD_H));
        let about = LabelOf {
            text: "State",
            ..Default::default()
        };
        draw_label(ui, line, line, about, label_width(width));
        for (place, (field, label, shown, state)) in states.into_iter().enumerate() {
            let cell = grid.cell(place).translate(all.min.to_vec2());
            read_box(ui, cell, state);
            // What is on stands out; what is off is still to be read.
            let text = match state {
                Some(true) => style.palette.text,
                _ => style.palette.text_secondary,
            };
            let size = ui.painter().measure_text(&shown, font, None);
            let text_at = Pos2::new(cell.min.x + lead, cell.center().y - size.y * 0.5);
            ui.painter().text(text_at, &shown, font, text, None);
            let id = ui.alloc_id(&field.key);
            ui.name_next(&label);
            if let Some(node) = ui.record(id, WidgetKind::Label, &shown, cell) {
                node.checked = Some(state == Some(true));
            }
            if ui.contains_pointer(cell) {
                self.pointed = Some(vec![Step::Field(field.key.clone())]);
                let now = match state {
                    None => "Not the same for all",
                    Some(true) => "Yes",
                    Some(false) => "No",
                };
                let tip = match field.help.is_empty() {
                    true => format!("{label}: {now}"),
                    false => format!("{label}: {now}\n{}", field.help),
                };
                show_tooltip_for(ui, cell, &tip);
            }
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
                self.words(ui, about, &sentence(key), false);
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
                let whole = match on.is_empty() {
                    _ if is_mixed => MIXED.to_string(),
                    true => "None".to_string(),
                    false => on.join(" "),
                };
                let others: Vec<_> = self.others().collect();
                let is_other = |place: usize| {
                    let at = |other: &Option<&Value>| match other {
                        Some(Value::List(other)) => other.get(place).cloned(),
                        _ => None,
                    };
                    others
                        .iter()
                        .any(|other| at(other).as_ref() != items.get(place))
                };
                let mixed: Vec<_> = (0..items.len()).map(is_other).collect();
                let about = &About {
                    numbers: items.len(),
                    switches: true,
                    ..*about
                };
                self.row(ui, about, |_, ui, room| {
                    // Where the boxes of the field are.
                    let step = ((room.width() + GAP) / items.len() as f32).min(40.0);
                    for (place, name) in ["X", "Y", "Z", "W"].iter().enumerate() {
                        let Some(Value::Bool(on)) = items.get(place) else {
                            continue;
                        };
                        let at = Pos2::new(room.min.x + place as f32 * step, room.min.y);
                        let cell = Rect::from_min_size(at, Vec2::new(step, room.height()));
                        let state = match mixed[place] {
                            true => None,
                            false => Some(*on),
                        };
                        let end = read_box(ui, cell, state);
                        let color = ui.style().palette.text;
                        let gap = ui.style().spacing.box_label_gap;
                        super::pick_list::line_text(ui, end + gap, cell, step, name, color);
                    }
                    let id = ui.alloc_id("value");
                    if let Some(node) = ui.record(id, WidgetKind::Label, "", room) {
                        node.text = whole.clone();
                    }
                });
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
                self.vector(ui, about, &numbers, self::numbers);
            }
            (Kind::Rotation, value) if is_vector(value, 4) => {
                let angles = |value: &Value| {
                    let numbers = numbers(value).filter(|numbers| numbers.len() == 4)?;
                    let turn = Quat::from_slice(&numbers);
                    Some(quaternion_to_euler_degrees(&turn).to_vec())
                };
                let shown = angles(value).unwrap_or_default();
                let unit = "\u{b0}";
                self.vector(ui, &About { unit, ..*about }, &shown, angles);
            }
            (Kind::Asset(asset), Value::Text(path))
                if self.pictures.is_some() && !AssetType::of_field(asset).is_empty() =>
            {
                let types = AssetType::of_field(asset);
                let field = AssetField {
                    help: about.help,
                    mark: about.mark,
                    indent: self.indent(),
                    mixed: is_mixed,
                    is_read_only: true,
                    ..AssetField::new(ui.alloc_id(("asset", about.label)), about.label, types)
                };
                let line = field.line(ui.available_size().x);
                let line = line.translate(ui.cursor().to_vec2());
                self.first.get_or_insert(line);
                if let Some(Pictures { assets, icons }) = &mut self.pictures {
                    field.show(ui, path, assets, icons);
                }
            }
            _ if is_mixed => self.mixed(ui, about),
            (Kind::Color(count @ (3 | 4)), value) if is_vector(value, *count) => {
                let numbers = numbers(value).unwrap_or_default();
                let least = match self.is_whole {
                    true => swatch_width(ui, &numbers, about.srgb),
                    false => 0.0,
                };
                self.row(ui, &About { least, ..*about }, |_, ui, room| {
                    swatch(ui, room, &numbers, about.srgb)
                });
            }
            (Kind::Entity { .. }, Value::Text(id)) if !id.is_empty() => {
                let object = self.objects.find(id);
                self.row(ui, about, |_, ui, room| match object {
                    Some(it) => {
                        let mut room = slot(ui, room);
                        if let Picture::Icon(Some(icon)) = it.picture {
                            let at = Pos2::new(room.min.x + 8.0, room.center().y);
                            paint_icon(ui, icon, at, 16.0, own_colors(false));
                            room.min.x += 20.0;
                        }
                        let color = ui.style().palette.text;
                        read_out(ui, room, &[word(&it.name, color)], &it.name);
                    }
                    None => {
                        let room = slot(ui, room);
                        let error = Palette::invariant_status().error;
                        let text = "Not in the scene";
                        read_out(ui, room, &[word(text, error)], text);
                    }
                });
            }
            (_, Value::Raw(text)) => self.row(ui, about, |_, ui, room| unknown(ui, room, text)),
            // The row stays, so that nothing below it moves when there is a value again.
            (Kind::Optional(_), Value::None) if self.is_live => {
                self.words(ui, about, NOT_NOW, true);
            }
            (Kind::Optional(inner), Value::None)
                if !matches!(**inner, Kind::Entity { .. } | Kind::Asset(_)) =>
            {
                self.words(ui, about, NOT_SET, true);
            }
            (_, Value::None) => self.words(ui, about, NOTHING, true),
            (Kind::Entity { .. } | Kind::Asset(_), Value::Text(text)) if text.is_empty() => {
                self.words(ui, about, NOTHING, true);
            }
            (Kind::Asset(_), Value::Text(path)) => {
                // As in the field: the whole path is in the tooltip.
                let file = asset_name(path);
                self.row(ui, about, |_, ui, room| {
                    let room = slot(ui, room);
                    let color = ui.style().palette.text;
                    let is_cut = read_out(ui, room, &[word(file, color)], path);
                    if !is_cut && ui.contains_pointer(room) {
                        show_tooltip_for(ui, room, path);
                    }
                });
            }
            // As its list shows it.
            (_, Value::Text(name)) if about.input_name.is_some() => {
                self.words(ui, about, &pretty_name(name), false);
            }
            (_, Value::Text(text)) => {
                self.row(ui, about, |_, ui, room| {
                    let room = slot(ui, room);
                    path_text(ui, room, text);
                });
            }
            (_, Value::Bool(on)) => {
                let on = *on;
                self.row(ui, about, |_, ui, room| {
                    read_box(ui, room, Some(on));
                    let id = ui.alloc_id("value");
                    if let Some(node) = ui.record(id, WidgetKind::Label, "", room) {
                        node.text = if on { "on" } else { "off" }.into();
                        node.checked = Some(on);
                    }
                });
            }
            (_, Value::Int(int)) => self.row(ui, about, |_, ui, room| {
                number_slot(ui, room, &int.value.to_string(), about.unit);
            }),
            (Kind::Angle(Angle::Radians), Value::F32(angle)) => {
                self.number(ui, about, angle.to_degrees(), "\u{b0}");
            }
            (Kind::Angle(_), Value::F32(angle)) => self.number(ui, about, *angle, "\u{b0}"),
            (_, Value::F32(number)) => self.number(ui, about, *number, about.unit),
            _ => self.row(ui, about, |_, ui, room| unknown(ui, room, "")),
        }
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        about: &About<'_>,
        value: impl FnOnce(&mut Self, &mut Ui, Rect),
    ) {
        let Line { line, room } = match self.is_bare {
            true => {
                let all = ui.allocate(Vec2::new(ui.available_size().x, FIELD_H));
                Line {
                    line: all,
                    room: all,
                }
            }
            false => line(ui, about, self.indent()),
        };
        self.first.get_or_insert(line);
        // Before the value: what that has to say goes before it.
        if !self.why.is_empty() {
            show_tooltip_for(ui, room, self.why);
        }
        ui.named_field(about.label, |ui| value(self, ui, room));
    }

    /// A row that says this. `dim`: it is no value.
    fn words(&mut self, ui: &mut Ui, about: &About<'_>, text: &str, dim: bool) {
        self.row(ui, about, |_, ui, room| {
            let room = slot(ui, room);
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
            let room = slot(ui, room);
            let color = ui.style().palette.text_secondary;
            read_out(ui, room, &[word(MIXED, color)], MIXED);
        });
    }

    fn number(&mut self, ui: &mut Ui, about: &About<'_>, number: f32, unit: &str) {
        let shown = self.shown(number, unit);
        self.row(ui, about, |rows, ui, room| {
            number_slot(ui, room, &shown, unit);
            all_digits(ui, room, &shown, number, unit, rows.why);
        });
    }

    /// `number` as its row has it.
    fn shown(&self, number: f32, unit: &str) -> String {
        match (self.is_moving, decimals_of(unit)) {
            // A time that runs needs all of its digits: it is a moment in a clip.
            (true, Some((least @ 2.., _))) => format_number(number, least, least),
            (true, _) => format_number(number, 1, 1),
            (false, _) => at_rest(number, unit),
        }
    }

    /// The room that all digits of these need side by side.
    fn vector_width(&self, ui: &mut Ui, numbers: &[f32], unit: &str) -> f32 {
        let font = ui.style().fonts.body;
        let mono = FontFamily::Mono;
        let mut painter = ui.painter();
        let axis = painter.measure_text_family("X", AXIS_FONT, None, mono).x;
        let mut width = |number: &f32| {
            let shown = self.shown(*number, unit);
            painter.measure_text_family(&shown, font, None, mono).x
        };
        let widest = numbers.iter().map(&mut width).fold(0.0, f32::max);
        let cell = (widest + AXIS_X + axis + 2.0 * AXIS_GAP).ceil() + 1.0;
        let columns = numbers.len().max(3) as f32;
        columns * (cell + GAP) - GAP
    }

    /// Numbers side by side, each with the letter of its axis.
    fn vector(
        &mut self,
        ui: &mut Ui,
        about: &About<'_>,
        numbers: &[f32],
        of: impl Fn(&Value) -> Option<Vec<f32>>,
    ) {
        let others: Vec<_> = self.others().map(|other| of(other?)).collect();
        let about = &About {
            numbers: numbers.len(),
            least: match self.is_whole {
                true => self.vector_width(ui, numbers, about.unit),
                false => 0.0,
            },
            ..*about
        };
        let unit = about.unit;
        self.row(ui, about, |rows, ui, room| {
            // One ground for all of it, as every value that is only read has: no fields.
            slot(ui, room);
            let [x, y, z] = axis_colors();
            let axes = [("X", x), ("Y", y), ("Z", z)];
            let palette = ui.style().palette;
            let dim = palette.text_secondary;
            let (each, most) = cell_widths(room.width(), numbers.len());
            // As in the fields: the dash in all, where the word has no room in one.
            let mixed = if mixed_fits(ui, each) {
                MIXED
            } else {
                "\u{2014}"
            };
            let is_angle = unit == "\u{b0}";
            let last = numbers.len().saturating_sub(1);
            for (place, number) in numbers.iter().enumerate() {
                let (name, color) = axes.get(place).copied().unwrap_or(("W", dim));
                let left = room.min.x + (each + GAP) * place as f32;
                // As its field.
                let width = if place == last { most } else { each };
                let cell = Rect::from_min_size(
                    Pos2::new(left, room.min.y),
                    Vec2::new(width, room.height()),
                );
                let inner = axis_slot(ui, cell, name, color);
                let same = |other: &Option<Vec<f32>>| {
                    let other = other.as_ref().and_then(|other| other.get(place));
                    other.is_some_and(|other| match is_angle {
                        // One rotation has several, which differ by a hair.
                        true => short(*other) == short(*number),
                        false => other == number,
                    })
                };
                ui.name_next(&name.to_lowercase());
                if !others.iter().all(same) {
                    read_out(ui, inner, &[word(mixed, dim)], MIXED);
                    continue;
                }
                let whole = rows.shown(*number, unit);
                let shown = fitted(ui, *number, &whole, inner);
                // A script sees the small step that one decimal hides.
                read_out(ui, inner, &[shown], &at_rest(*number, unit));
                all_digits(ui, inner, &whole, *number, unit, rows.why);
            }
        });
    }
}

/// The letter of a read-only axis, in the Inspector and in a mesh's dimensions. Returns the
/// room for its number.
pub(super) fn axis_slot(ui: &mut Ui, cell: Rect, name: &str, color: Color) -> Rect {
    // As in its field: a small letter needs more light than a strip.
    let light = color.lerp(Color::WHITE, 0.12);
    let letter = Piece::new(name, FontFamily::Mono, light);
    // Where the field has them: nothing moves when the game starts.
    let at = Pos2::new(cell.min.x + AXIS_X, cell.min.y);
    let end = paint_piece_at(ui, Rect::from_min_max(at, cell.max), &letter, AXIS_FONT);
    Rect::from_min_max(
        Pos2::new(end + AXIS_GAP, cell.min.y),
        Pos2::new(cell.max.x - AXIS_GAP, cell.max.y),
    )
}

/// The number as the game has it, for one that is `shown` with fewer digits, and `why` nobody
/// can change it.
fn all_digits(ui: &mut Ui, room: Rect, shown: &str, number: f32, unit: &str, why: &str) {
    let whole = number.to_string();
    let is_whole = shown == whole || shown.strip_suffix(".0") == Some(&*whole);
    if !is_whole && ui.contains_pointer(room) {
        let text = format!("{whole}{}\n{why}", unit_suffix(unit));
        show_tooltip_for(ui, room, text.trim_end());
    }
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

/// The digits of a value that does not move.
fn at_rest(number: f32, unit: &str) -> String {
    match (unit, decimals_of(unit)) {
        ("\u{b0}", _) => short(number),
        // As its field: a time has all three.
        (_, Some((least @ 2.., most))) => format_number(number, least, most),
        _ => exact(number),
    }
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

/// A number that cannot be changed now, where its field is: the unit is at the end, as in
/// the field.
pub(super) fn number_slot(ui: &mut Ui, room: Rect, number: &str, unit: &str) {
    let room = slot(ui, room);
    let pieces = with_unit(ui, number, unit);
    let whole = joined(&pieces);
    let (number, unit) = pieces.split_at(1);
    let width = |ui: &mut Ui, piece: &Piece| {
        let font = ui.style().fonts.body;
        let mut painter = ui.painter();
        painter
            .measure_text_family(piece.text.trim_start(), font, None, piece.family)
            .x
    };
    let unit_w = unit.first().map_or(0.0, |unit| width(ui, unit));
    let number_w = number.first().map_or(0.0, |number| width(ui, number));
    if unit_w == 0.0 || number_w + 6.0 + unit_w > room.width() {
        read_out(ui, room, &pieces, &whole);
        return;
    }
    read_out(ui, room, number, &whole);
    let at = Rect::from_min_max(Pos2::new(room.max.x - unit_w, room.min.y), room.max);
    let unit = Piece {
        text: unit[0].text.trim_start().into(),
        family: unit[0].family,
        color: unit[0].color,
    };
    paint_piece(ui, at, &unit);
}

/// The quiet ground of a value that cannot be changed now: where its field is, without
/// the border of one. Returns the room for the text on it.
pub(super) fn slot(ui: &mut Ui, room: Rect) -> Rect {
    let style = ui.style();
    ui.painter()
        .rect_filled(room, style.rounding.widget, style.read_ground());
    Rect::from_min_max(
        Pos2::new(room.min.x + SLOT_PAD, room.min.y),
        Pos2::new(
            (room.max.x - SLOT_PAD).max(room.min.x + SLOT_PAD),
            room.max.y,
        ),
    )
}

/// The tick of a checkbox, `size` wide, around `center`.
fn tick(ui: &mut Ui, center: Pos2, size: f32, color: Color) {
    let at = |x: f32, y: f32| Pos2::new(center.x + x * size, center.y + y * size);
    ui.ctx_mut().paint.push(PaintCmd::Path {
        points: vec![at(-0.28, 0.02), at(-0.08, 0.22), at(0.29, -0.2)],
        closed: false,
        width: size * 0.14,
        color,
    });
}

/// Something that is on or off, at the start of `room`: a tick on a quiet ground, that ground
/// alone, or a dash for `None`, which is several that are not the same. Without an edge, which only a box that can be clicked has. Returns where it ends.
fn read_box(ui: &mut Ui, room: Rect, state: Option<bool>) -> f32 {
    let style = ui.style();
    let size = style.sizes.checkbox;
    let at = Pos2::new(room.min.x, room.center().y - size * 0.5);
    let rect = Rect::from_min_size(at, Vec2::splat(size));
    let round = style.rounding.small;
    // Lighter than that of a text, as without a tick it is all that there is to see.
    ui.painter().rect_filled(rect, round, style.palette.hover);
    match state {
        Some(true) => tick(ui, rect.center(), size, style.palette.text),
        Some(false) => {}
        None => {
            let dash = Rect::from_center_size(rect.center(), Vec2::new(size * 0.5, 2.0));
            ui.painter()
                .rect_filled(dash, 0.0, style.palette.text_secondary);
        }
    }
    rect.max.x
}

/// One piece at the start of `room`, in the middle of its height.
fn paint_piece(ui: &mut Ui, room: Rect, piece: &Piece) {
    let font = ui.style().fonts.body;
    paint_piece_at(ui, room, piece, font);
}

/// The same in another size. Returns where it ends.
fn paint_piece_at(ui: &mut Ui, room: Rect, piece: &Piece, font: f32) -> f32 {
    let mut painter = ui.painter();
    let size = painter.measure_text_family(&piece.text, font, None, piece.family);
    let at = Pos2::new(room.min.x, room.center().y - size.y * 0.5);
    painter.text_family(at, &piece.text, font, piece.color, None, piece.family);
    at.x + size.x
}

/// `whole`, or the number with as many of its decimals as have room. If it has none even with
/// one it is cut, and ends in an ellipsis: a number without its end says what is not true.
fn fitted(ui: &mut Ui, number: f32, whole: &str, room: Rect) -> Piece {
    let color = ui.style().palette.text;
    let font = ui.style().fonts.body;
    let fits = |ui: &mut Ui, text: &str| {
        let mono = FontFamily::Mono;
        let mut painter = ui.painter();
        painter.measure_text_family(text, font, None, mono).x <= room.width()
    };
    let most = whole.split_once('.').map_or(0, |(_, digits)| digits.len());
    let shorter = (1..most).rev().map(|most| format_number(number, 1, most));
    let mut texts = std::iter::once(whole.to_string()).chain(shorter);
    let text = texts.find(|text| fits(ui, text));
    Piece::new(text.as_deref().unwrap_or(whole), FontFamily::Mono, color)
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
            let mut painter = ui.painter();
            shown = painter.elide_family(&piece.text, font, left, Elide::End, piece.family);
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

/// A text, or a path: of one that does not fit, the name of the file is what counts.
pub(super) fn path_text(ui: &mut Ui, room: Rect, text: &str) {
    let font = ui.style().fonts.body;
    let color = ui.style().palette.text;
    let shown = cut_path(ui, text, font, room.width());
    read_out(ui, room, &[word(&shown, color)], text);
    if shown != text && ui.contains_pointer(room) {
        show_tooltip_for(ui, room, text);
    }
}

/// Where the states of a component are in their row, which begins at 0, 0.
#[derive(Debug, Clone, Copy, PartialEq)]
struct StateGrid {
    start: Pos2,
    columns: usize,
    lines: usize,
    column: f32,
}

impl StateGrid {
    /// All in one line of equal columns: beside the label, or below it where there is more
    /// room. If that is not enough either, one below the other. The widest state is this
    /// `widest`.
    fn of(width: f32, count: usize, widest: f32) -> Self {
        let count = count.max(1);
        let beside = label_width(width);
        let each = |start: f32| {
            let room = width - start - END_W + STATE_GAP;
            room / count as f32 - STATE_GAP
        };
        let (start, columns) = match (each(beside) >= widest, each(0.0) >= widest) {
            (true, _) => (Pos2::new(beside, 0.0), count),
            (false, true) => (Pos2::new(0.0, LABEL_ABOVE_H), count),
            (false, false) => (Pos2::new(beside, 0.0), 1),
        };
        let column = match columns {
            1 => (width - start.x - END_W).max(1.0),
            _ => each(start.x),
        };
        Self {
            start,
            columns,
            lines: count.div_ceil(columns),
            column,
        }
    }

    fn height(self) -> f32 {
        self.start.y + self.lines as f32 * FIELD_H
    }

    fn cell(self, place: usize) -> Rect {
        let at = Vec2::new(
            (place % self.columns) as f32 * (self.column + STATE_GAP),
            (place / self.columns) as f32 * FIELD_H,
        );
        Rect::from_min_size(self.start + at, Vec2::new(self.column, FIELD_H))
    }
}

/// What [`swatch`] says of a colour: its digits, or its numbers where those cannot say of a
/// light that it is brighter than white.
fn color_text(color: Color, numbers: &[f32]) -> String {
    match numbers.iter().all(|part| (0.0..=1.0).contains(part)) {
        true => hex_of(color, numbers.len() > 3),
        false => parts_of(numbers),
    }
}

fn parts_of(numbers: &[f32]) -> String {
    let parts: Vec<_> = numbers.iter().map(|number| short(*number)).collect();
    parts.join(", ")
}

/// The room that all of a [`swatch`] needs.
fn swatch_width(ui: &mut Ui, numbers: &[f32], srgb: bool) -> f32 {
    let Some(color) = screen_color(numbers, srgb) else {
        return 0.0;
    };
    let (width, gap) = ColorField::SWATCH;
    let font = ui.style().fonts.body;
    let text = color_text(color, numbers);
    let text = ui
        .painter()
        .measure_text_family(&text, font, None, FontFamily::Mono);
    width + gap + 2.0 * SLOT_PAD + text.x.ceil() + 1.0
}

fn swatch(ui: &mut Ui, room: Rect, numbers: &[f32], srgb: bool) {
    let Some(color) = screen_color(numbers, srgb) else {
        return;
    };
    let style = ui.style();
    // Both are where the field has them: the swatch, and the digits behind it.
    let (width, gap) = ColorField::SWATCH;
    let chip = Rect::from_min_size(room.min, Vec2::new(width, room.height()));
    let round = style.rounding.widget;
    ui.painter().rect_filled(chip, round, color);
    let (border, line) = (style.metrics.border, style.palette.stroke);
    ui.painter().rect_stroke(chip, round, border, line);
    let (parts, text) = (parts_of(numbers), color_text(color, numbers));
    let left = Rect::from_min_max(Pos2::new(chip.max.x + gap, room.min.y), room.max);
    let left = slot(ui, left);
    let mono = Piece::new(&text, FontFamily::Mono, style.palette.text);
    read_out(ui, left, &[mono], &text);
    if text != parts && ui.contains_pointer(room) {
        show_tooltip_for(ui, room, &format!("{text}\n{parts}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_are_in_one_line_or_one_below_the_other() {
        // Beside the label, in columns of one width that end where the fields do.
        let wide = StateGrid::of(600.0, 3, 80.0);
        assert_eq!((wide.columns, wide.lines, wide.start.y), (3, 1, 0.0));
        assert!((wide.cell(2).max.x - (600.0 - END_W)).abs() < 0.01);
        assert_eq!(wide.cell(1).width(), wide.cell(0).width());
        // Below it, where all three have room there.
        let panel = StateGrid::of(326.0, 3, 80.0);
        assert_eq!((panel.columns, panel.start.x), (3, 0.0));
        assert_eq!(panel.height(), LABEL_ABOVE_H + FIELD_H);
        // Never two and one.
        let narrow = StateGrid::of(212.0, 3, 80.0);
        assert_eq!((narrow.columns, narrow.lines), (1, 3));
        assert_eq!(narrow.cell(1).min.x, narrow.cell(0).min.x);
        assert_eq!(narrow.height(), 3.0 * FIELD_H);
    }
}
