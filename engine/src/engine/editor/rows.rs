//! One row for each field of a value, drawn from its description. The rows change
//! nothing: they say what the user wants to change, and whoever has the value does
//! it. So they work for a component as well as for a row of a table.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    show_tooltip_for, Button, Checkbox, ColorPicker, ComboBox, DragValue, EyedropperState, Popup,
    SelectableValue, Slider, TextEdit,
};
use glam::Quat;
use hecs::Entity;
use schema::{Angle, Choice, Field, Int, Kind, Name, Shape, Step, Type, Value};

use super::asset_browser::AssetBrowserPanel;
use super::asset_field_crusty::AssetField;
use super::icons::{own_colors, paint_icon};
use super::inspector_panel::{
    euler_degrees_to_quaternion, quaternion_to_euler_degrees, quaternions_approximately_equal,
};
use super::pick_list::{self, line_text, Pick, PickList, Picture};
use super::theme::Palette;
use crate::engine::assets::asset_type::AssetType;

pub(super) const LABEL_W: f32 = 90.0;
const NARROW_LABEL_W: f32 = 58.0;
pub(super) const FIELD_H: f32 = 22.0;
const GAP: f32 = 4.0;
const ICON: f32 = 16.0;
/// How much further right the labels of a part inside another begin.
const INDENT: f32 = 10.0;
const NUMBER_W: f32 = 80.0;
const SLIDER_W: f32 = 76.0;
/// A field with less room than this cuts its number.
const NARROW: f32 = 56.0;

/// An object as the list shows it, with the one it belongs to as the note.
pub(crate) type Object = Pick<Entity>;

/// The objects that a value can name.
pub(super) trait Objects {
    /// The one with this id, if there is one.
    fn find(&self, id: &str) -> Option<Object>;
    /// All that can be picked, which have the component `with`. `opened`: the list
    /// has just been opened, and what an earlier one had is out of date.
    fn list(&mut self, with: Option<&str>, opened: bool) -> &[Object];
}

/// A change of one place in a value. `None` is a place where nothing is.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Edit {
    pub path: Vec<Step>,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

/// What the user wants.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Request {
    Edit(Edit),
    /// This object at the path. It may have no id yet.
    SetObject(Vec<Step>, Entity),
    /// The eyedropper for the object at the path.
    PickObject(Vec<Step>),
    StopPicking,
}

/// The saved colours, and the eyedropper for the whole screen.
pub(super) struct Picker<'a> {
    pub swatches: &'a mut Vec<Color>,
    pub eye: &'a mut EyedropperState,
    pub icon: Option<TextureId>,
}

pub(super) struct Rows<'a> {
    /// Tells the fields, the lists that are open and the angles that were typed from
    /// those of other values.
    pub id: Id,
    pub icons: &'a HashMap<String, TextureId>,
    pub assets: &'a mut AssetBrowserPanel,
    pub colors: Picker<'a>,
    pub objects: &'a mut dyn Objects,
    /// Where the eyedropper for an object is at work.
    pub picking: Option<&'a [Step]>,
    /// The value has only those fields that somebody set. The others show their
    /// default, and the way back to it takes a field away.
    pub only_set: bool,
    path: Vec<Step>,
    requests: Vec<Request>,
}

/// What the button at the end of a row does with the whole of it.
#[derive(Clone, Copy, PartialEq)]
enum End<'a> {
    /// With what it goes back to.
    Reset(&'a Value),
    Remove,
}

/// What a row shows, beside the value.
#[derive(Clone, Copy)]
struct About<'a> {
    label: &'a str,
    help: &'a str,
    unit: &'a str,
    range: schema::Range,
    /// How many of them are side by side in it.
    numbers: usize,
}

impl<'a> About<'a> {
    fn new(label: &'a str) -> Self {
        Self {
            label,
            help: "",
            unit: "",
            range: Default::default(),
            numbers: 1,
        }
    }

    fn of(label: &'a str, field: &'a Field) -> Self {
        Self {
            label,
            help: &field.help,
            unit: &field.unit,
            range: field.range,
            numbers: 1,
        }
    }
}

/// `fall_speed` as people read it: `Fall Speed`.
pub(super) fn label_of(key: &str) -> String {
    let mut label = String::with_capacity(key.len() + 2);
    let mut before = ' ';
    for c in key.chars() {
        let starts = before == ' ' || (c.is_uppercase() && before.is_lowercase());
        if starts && before != ' ' {
            label.push(' ');
        }
        match c {
            '_' => label.push(' '),
            c if starts => label.extend(c.to_uppercase()),
            c => label.push(c),
        }
        before = if c == '_' { ' ' } else { c };
    }
    label
}

/// The label at the start of `line`, in a column that is `width` wide.
pub(super) fn draw_label(ui: &mut Ui, line: Rect, label: &str, help: &str, width: f32) {
    let style = ui.style();
    let (font, dim) = (style.fonts.body, style.palette.text_secondary);
    let name = Rect::from_min_size(line.min, Vec2::new(width - GAP, FIELD_H));
    let shown = ui.painter().elide(label, font, name.width(), Elide::End);
    let at = Pos2::new(name.min.x, name.min.y + 3.0);
    ui.painter().text(at, &shown, font, dim, None);
    let tip = match (shown == label, help.is_empty()) {
        (true, _) => help.to_string(),
        (false, true) => label.to_string(),
        (false, false) => format!("{label}\n{help}"),
    };
    if !tip.is_empty() && ui.contains_pointer(name) {
        show_tooltip_for(ui, name, &tip);
    }
}

/// The label of a row, and the rest of its line for the value. `numbers`: so many
/// of them are side by side. In a narrow panel they begin right after the label.
fn line(ui: &mut Ui, label: &str, help: &str, indent: f32, numbers: usize) -> Rect {
    let width = ui.available_size().x;
    let mut line = ui.allocate(Vec2::new(width, FIELD_H));
    line.max.x -= GAP;
    let mut start = LABEL_W;
    if (line.width() - LABEL_W - FIELD_H) / (numbers as f32) < NARROW {
        let font = ui.style().fonts.body;
        let own = indent + ui.painter().measure_text(label, font, None).x + 2.0 * GAP;
        // Short ones share a column.
        start = own.clamp(NARROW_LABEL_W, LABEL_W);
    }
    let name = Rect::from_min_max(Pos2::new(line.min.x + indent, line.min.y), line.max);
    draw_label(ui, name, label, help, start - indent);
    let start = line.min.x + start;
    line.max.x = line.max.x.max(start + 60.0);
    line.min.x = start;
    line
}

/// The numbers of a vector, and a button that is always there. Returns whether it
/// was clicked.
pub(super) fn vector_row(
    ui: &mut Ui,
    label: &str,
    numbers: &mut [f32],
    look: impl Fn(DragValue<'_>) -> DragValue<'_>,
) -> bool {
    let cell = line(ui, label, "", 0.0, numbers.len());
    ui.named(label, |ui| {
        in_cell(ui, cell, Id::new("vector").with(label), |ui, width| {
            vector(ui, width - FIELD_H - GAP, numbers, look);
            ui.name_next("reset");
            let reset = Button::new("R").exact_size(Vec2::splat(FIELD_H));
            reset.tooltip("Reset").show(ui).clicked
        })
    })
}

/// Draws `fields` side by side in `cell`.
fn in_cell<R>(ui: &mut Ui, cell: Rect, id: Id, fields: impl FnOnce(&mut Ui, f32) -> R) -> R {
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: GAP,
    };
    let across = Direction::LeftToRight;
    let width = cell.width();
    ui.run_at(cell, across, id, options, |ui| fields(ui, width))
        .0
}

fn drag<'a>(ui: &Ui, field: DragValue<'a>) -> DragValue<'a> {
    field.height(FIELD_H).fill(ui.style().palette.input)
}

/// The numbers of a vector, each with the colour and the letter of its axis.
fn vector(
    ui: &mut Ui,
    width: f32,
    numbers: &mut [f32],
    look: impl Fn(DragValue<'_>) -> DragValue<'_>,
) {
    let axis = Palette::invariant_axis();
    let axes = [("X", axis.x), ("Y", axis.y), ("Z", axis.z)];
    let count = numbers.len() as f32;
    let width = (width - (count - 1.0) * GAP) / count;
    for (place, number) in numbers.iter_mut().enumerate() {
        let field = look(drag(ui, DragValue::new(number)).width(width));
        match axes.get(place) {
            Some((name, color)) => {
                ui.name_next(&name.to_lowercase());
                field.axis(*name, *color).show(ui);
            }
            None => {
                ui.name_next(if place == 3 { "w" } else { "more" });
                field.show(ui);
            }
        }
    }
}

fn numbers(value: &Value) -> Option<Vec<f32>> {
    let Value::List(items) = value else {
        return None;
    };
    let number = |item: &Value| match item {
        Value::F32(number) => Some(*number),
        _ => None,
    };
    items.iter().map(number).collect()
}

/// `new` as a value, where its bits differ from those of `old`.
fn changed(old: &[f32], new: &[f32]) -> Option<Value> {
    let same = old.iter().zip(new).all(|(a, b)| a.to_bits() == b.to_bits());
    (!same).then(|| Value::List(new.iter().copied().map(Value::F32).collect()))
}

fn asset_types(asset: &str) -> &'static [AssetType] {
    match asset {
        "mesh" => &[AssetType::Mesh, AssetType::Model],
        "material" => &[AssetType::Material],
        "texture" => &[AssetType::Texture],
        "audio" => &[AssetType::Audio],
        "graph" => &[AssetType::Graph],
        "animgraph" => &[AssetType::AnimGraph],
        _ => &[],
    }
}

impl<'a> Rows<'a> {
    pub fn new(
        id: Id,
        icons: &'a HashMap<String, TextureId>,
        assets: &'a mut AssetBrowserPanel,
        colors: Picker<'a>,
        objects: &'a mut dyn Objects,
    ) -> Self {
        Self {
            id,
            icons,
            assets,
            colors,
            objects,
            picking: None,
            only_set: false,
            path: Vec::new(),
            requests: Vec::new(),
        }
    }

    /// What the user did in the rows since the last call.
    pub fn take(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// Rows for everything in `value`.
    #[cfg_attr(not(test), expect(dead_code, reason = "for the new Inspector"))]
    pub fn value(&mut self, ui: &mut Ui, ty: &Type, value: &Value) {
        match (&ty.shape, value) {
            (Shape::Struct(fields), _) => self.fields(ui, fields, value),
            (Shape::Choice(choice), Value::Choice(..)) => {
                self.choice(ui, &About::new("Type"), choice, value, None);
            }
            _ => {}
        }
    }

    fn fields(&mut self, ui: &mut Ui, fields: &[Field], value: &Value) {
        for field in fields.iter().filter(|field| !field.transient) {
            self.field(ui, &label_of(&field.key), field, value.field(&field.key));
        }
    }

    /// The row of one field, called `label`. `None`: the value has none.
    pub fn field(&mut self, ui: &mut Ui, label: &str, field: &Field, value: Option<&Value>) {
        let shown = value.unwrap_or(&field.default);
        let only_set = self.only_set && self.path.is_empty();
        let is_set = value.is_some_and(|value| only_set || *value != field.default);
        // The list of an object has a row for none already.
        let is_object = match &field.kind {
            Kind::Optional(kind) => matches!(**kind, Kind::Entity { .. }),
            kind => matches!(kind, Kind::Entity { .. }),
        };
        let end = (is_set && !is_object).then_some(End::Reset(&field.default));
        self.below(Step::Field(field.key.clone()), |rows| {
            let earlier = rows.requests.len();
            if rows.node(ui, &About::of(label, field), &field.kind, shown, end) {
                rows.edit(shown, (!only_set).then(|| field.default.clone()));
            }
            if value.is_some() {
                return;
            }
            // Only the default was there to see: an edit of a part of it makes the
            // whole field.
            for request in &mut rows.requests[earlier..] {
                if let Request::Edit(edit) = request {
                    let part = edit.path.split_off(rows.path.len());
                    let mut whole = shown.clone();
                    whole.put(&part, edit.after.take());
                    (edit.before, edit.after) = (None, Some(whole));
                }
            }
        });
    }

    fn below<R>(&mut self, step: Step, draw: impl FnOnce(&mut Self) -> R) -> R {
        let id = self.id;
        self.id = match &step {
            Step::Field(key) | Step::Case(key) => id.with(&**key),
            Step::Key(key) => id.with(("key", key)),
            Step::Index(index) => id.with(index),
        };
        self.path.push(step);
        let result = draw(self);
        self.path.pop();
        self.id = id;
        result
    }

    fn edit(&mut self, before: &Value, after: Option<Value>) {
        self.requests.push(Request::Edit(Edit {
            path: self.path.clone(),
            before: Some(before.clone()),
            after,
        }));
    }

    /// How far right the label of a row begins.
    fn indent(&self) -> f32 {
        let inner = self.path.iter().skip(1);
        // The fields of a case are below the row that has the case.
        inner.filter(|step| !matches!(step, Step::Case(_))).count() as f32 * INDENT
    }

    /// A value with all that is in it. Returns whether the button at the end was
    /// clicked.
    fn node(
        &mut self,
        ui: &mut Ui,
        about: &About<'_>,
        kind: &Kind,
        value: &Value,
        end: Option<End<'_>>,
    ) -> bool {
        match (kind, value) {
            (Kind::Asset(asset), Value::Text(path)) if !asset_types(asset).is_empty() => {
                self.asset(ui, about, asset_types(asset), path, value, end)
            }
            (Kind::Optional(inner), value) if !matches!(**inner, Kind::Entity { .. }) => {
                if *value == Value::None {
                    let (clicked, add) = self.row(ui, about, end, |rows, ui, cell| {
                        in_cell(ui, cell, rows.id, |ui, _| {
                            Button::new("Not set").show(ui).clicked
                        })
                    });
                    if add {
                        self.edit(value, Some(inner.new_value()));
                    }
                    clicked
                } else {
                    // Its button leads to nothing, which is more than the default.
                    if self.node(ui, about, inner, value, Some(End::Remove)) {
                        self.edit(value, Some(Value::None));
                    }
                    false
                }
            }
            (Kind::Type(ty), Value::Struct(_)) => {
                let (clicked, ()) = self.row(ui, about, end, |_, _, _| ());
                ui.named(about.label, |ui| self.fields(ui, ty.fields(), value));
                clicked
            }
            (Kind::Type(ty), Value::Choice(..)) => match &ty.shape {
                Shape::Choice(choice) => self.choice(ui, about, choice, value, end),
                Shape::Struct(_) => false,
            },
            (Kind::Array(item, length), Value::List(items))
                if **item != Kind::Bool || *length > 4 =>
            {
                let (clicked, ()) = self.row(ui, about, end, |_, _, _| ());
                ui.named(about.label, |ui| self.items(ui, item, items, false));
                clicked
            }
            (Kind::List(item), Value::List(items)) => {
                let (clicked, add) = self.row(ui, about, end, |rows, ui, cell| {
                    in_cell(ui, cell, rows.id, |ui, _| {
                        ui.name_next("add");
                        Button::new("Add").show(ui).clicked
                    })
                });
                if add {
                    let mut longer = items.clone();
                    longer.push(item.new_value());
                    self.edit(value, Some(Value::List(longer)));
                }
                ui.named(about.label, |ui| self.items(ui, item, items, true));
                clicked
            }
            (Kind::Map(item), Value::Map(map)) => {
                let clicked = self.new_key(ui, about, item, value, end);
                ui.named(about.label, |ui| {
                    for (key, entry) in map {
                        self.below(Step::Key(key.clone()), |rows| {
                            let end = Some(End::Remove);
                            if rows.node(ui, &About::new(key), item, entry, end) {
                                rows.edit(entry, None);
                            }
                        });
                    }
                });
                clicked
            }
            _ => {
                let numbers = match kind {
                    Kind::Vector(count) => (*count).max(1),
                    Kind::Rotation => 3,
                    _ => 1,
                };
                let about = &About { numbers, ..*about };
                let (clicked, after) = self.row(ui, about, end, |rows, ui, cell| {
                    let button = Pos2::new(cell.max.x - FIELD_H - GAP, cell.max.y);
                    let room = Rect::from_min_max(cell.min, button);
                    match kind {
                        // The eyedropper is at the end, if nothing else is.
                        Kind::Entity { .. } | Kind::Optional(_) if end.is_none() => {
                            rows.single(ui, cell, about, kind, value)
                        }
                        _ => rows.single(ui, room, about, kind, value),
                    }
                });
                if let Some(after) = after {
                    self.edit(value, Some(after));
                }
                clicked
            }
        }
    }

    /// The items of a list. `loose`: they can be taken away.
    fn items(&mut self, ui: &mut Ui, kind: &Kind, items: &[Value], loose: bool) {
        for (place, item) in items.iter().enumerate() {
            let label = (place + 1).to_string();
            let end = loose.then_some(End::Remove);
            let clicked = self.below(Step::Index(place), |rows| {
                rows.node(ui, &About::new(&label), kind, item, end)
            });
            if clicked {
                let mut shorter = items.to_vec();
                shorter.remove(place);
                self.edit(&Value::List(items.to_vec()), Some(Value::List(shorter)));
            }
        }
    }

    /// The row of a map: the name for a new entry, and the button that adds it.
    fn new_key(
        &mut self,
        ui: &mut Ui,
        about: &About<'_>,
        item: &Kind,
        value: &Value,
        end: Option<End<'_>>,
    ) -> bool {
        let Value::Map(map) = value else {
            return false;
        };
        let id = self.id.with("new key");
        let mut key: String = ui.ctx().memory.data_get(id).cloned().unwrap_or_default();
        let (clicked, add) = self.row(ui, about, end, |_, ui, cell| {
            in_cell(ui, cell, id, |ui, width| {
                let edit = TextEdit::new(&mut key).hint("New name");
                ui.name_next("new");
                edit.width(width - 44.0).height(FIELD_H).show(ui);
                ui.name_next("add");
                let button = Button::new("Add").exact_size(Vec2::new(40.0, FIELD_H));
                button.show(ui).clicked
            })
        });
        let name = key.trim();
        if add && !name.is_empty() && !map.contains_key(name) {
            let mut longer = map.clone();
            longer.insert(name.to_string(), item.new_value());
            self.edit(value, Some(Value::Map(longer)));
            key.clear();
        }
        ui.ctx_mut().memory.data_insert(id, key);
        clicked
    }

    /// The case, then its fields.
    fn choice(
        &mut self,
        ui: &mut Ui,
        about: &About<'_>,
        choice: &Choice,
        value: &Value,
        end: Option<End<'_>>,
    ) -> bool {
        let Value::Choice(case, fields) = value else {
            return false;
        };
        let known = choice.cases.iter().position(|other| other.key == *case);
        let mut now = known;
        let (clicked, ()) = self.row(ui, about, end, |rows, ui, cell| {
            in_cell(ui, cell, rows.id, |ui, width| {
                ComboBox::new("case")
                    .selected_text(label_of(case))
                    .width(width.min(160.0))
                    .height(FIELD_H)
                    .show_ui(ui, |ui| {
                        for (place, other) in choice.cases.iter().enumerate() {
                            let label = label_of(&other.key);
                            SelectableValue::new(&mut now, Some(place), label).show(ui);
                        }
                    });
            })
        });
        if let Some(new) = now.filter(|_| now != known) {
            // A field that both have keeps its value.
            let new = &choice.cases[new];
            let old = known.map_or(&[][..], |known| &choice.cases[known].fields);
            let kept = new.fields.iter().filter(|field| !field.transient);
            let kept = kept.map(|field| {
                let same = |old: &&Field| old.key == field.key && old.kind == field.kind;
                let value = old.iter().find(same).and(value.field(&field.key));
                (field.key.clone(), value.unwrap_or(&field.default).clone())
            });
            let after = Value::Choice(new.key.clone(), kept.collect());
            self.edit(value, Some(after));
        } else if let Some(known) = known.filter(|_| !fields.is_empty()) {
            let case: Name = case.clone();
            self.below(Step::Case(case), |rows| {
                ui.named(about.label, |ui| {
                    rows.fields(ui, &choice.cases[known].fields, value);
                });
            });
        }
        clicked
    }

    /// One line. Returns whether the button at its end was clicked, and what the
    /// value says.
    fn row<R>(
        &mut self,
        ui: &mut Ui,
        about: &About<'_>,
        end: Option<End<'_>>,
        value: impl FnOnce(&mut Self, &mut Ui, Rect) -> R,
    ) -> (bool, R) {
        let cell = line(ui, about.label, about.help, self.indent(), about.numbers);
        let at = Pos2::new(cell.max.x - FIELD_H, cell.min.y);
        let button = Rect::from_min_size(at, Vec2::splat(FIELD_H));
        ui.named_field(about.label, |ui| {
            let result = value(self, ui, cell);
            let Some(end) = end else {
                return (false, result);
            };
            let (name, shown, tip) = match end {
                End::Reset(default) => {
                    let tip = format!("Back to the default: {}", in_words(default));
                    ("reset", Button::new("R"), tip)
                }
                End::Remove => {
                    let icon = self.icons.get("delete").copied();
                    ("remove", Button::new("").icon(icon), "Remove".into())
                }
            };
            ui.name_next(name);
            let clicked = in_cell(ui, button, self.id.with("end"), |ui, _| {
                shown.at(button).tooltip(tip).show(ui).clicked
            });
            (clicked, result)
        })
    }

    fn asset(
        &mut self,
        ui: &mut Ui,
        about: &About<'_>,
        types: &[AssetType],
        path: &str,
        value: &Value,
        end: Option<End<'_>>,
    ) -> bool {
        let mut now = path.to_string();
        let field = AssetField {
            id: self.id,
            label: about.label,
            help: about.help,
            indent: self.indent(),
            types,
            removable: end == Some(End::Remove),
        };
        let removed = field.show(ui, &mut now, self.assets, self.icons);
        if now != path {
            self.edit(value, Some(Value::Text(now)));
        }
        removed
    }

    /// A value that fits into one line. Returns what it is now, if that is
    /// something else.
    fn single(
        &mut self,
        ui: &mut Ui,
        room: Rect,
        about: &About<'_>,
        kind: &Kind,
        value: &Value,
    ) -> Option<Value> {
        let id = self.id;
        match (kind, value) {
            (_, Value::Raw(text)) => {
                unknown(ui, room, text);
                None
            }
            (Kind::Entity { with }, value) => self.object(ui, room, with.as_deref(), value, false),
            (Kind::Optional(inner), value) => match &**inner {
                Kind::Entity { with } => self.object(ui, room, with.as_deref(), value, true),
                _ => None,
            },
            (Kind::Bool, Value::Bool(before)) => in_cell(ui, room, id, |ui, _| {
                let mut now = *before;
                Checkbox::new(&mut now, "").show(ui);
                (now != *before).then_some(Value::Bool(now))
            }),
            (Kind::Int(ty), Value::Int(before)) => in_cell(ui, room, id, |ui, width| {
                let mut now = before.value;
                let limit = |limit: Option<f64>, or: i128| limit.map_or(or, |limit| limit as i128);
                let min = limit(about.range.min, ty.min()).max(ty.min());
                let max = limit(about.range.max, ty.max()).min(ty.max());
                drag(ui, DragValue::int(&mut now, min..=max.max(min)))
                    .speed(0.05)
                    .suffix(suffix(about.unit))
                    .width(width.min(NUMBER_W))
                    .show(ui);
                let now = Int {
                    value: now,
                    ty: *ty,
                };
                (now != *before).then_some(Value::Int(now))
            }),
            (Kind::F32, Value::F32(before)) => in_cell(ui, room, id, |ui, width| {
                let now = number(ui, width, *before, about.range, 0.05, &suffix(about.unit));
                (now.to_bits() != before.to_bits()).then_some(Value::F32(now))
            }),
            (Kind::Angle(angle), Value::F32(before)) => in_cell(ui, room, id, |ui, width| {
                let radians = *angle == Angle::Radians;
                let (shown, range) = match radians {
                    true => {
                        let degrees = |limit: Option<f64>| limit.map(f64::to_degrees);
                        let range = schema::Range {
                            min: degrees(about.range.min),
                            max: degrees(about.range.max),
                        };
                        (before.to_degrees(), range)
                    }
                    false => (*before, about.range),
                };
                let now = number(ui, width, shown, range, 0.5, "\u{b0}");
                // Only an edit goes back: a degree has other bits than its radian.
                (now.to_bits() != shown.to_bits()).then(|| {
                    Value::F32(match radians {
                        true => now.to_radians(),
                        false => now,
                    })
                })
            }),
            (Kind::Text | Kind::Asset(_), Value::Text(before)) => {
                in_cell(ui, room, id, |ui, width| {
                    let mut now = before.clone();
                    let fill = ui.style().palette.input;
                    let edit = TextEdit::new(&mut now).width(width).height(FIELD_H);
                    edit.fill(fill).show(ui);
                    (now != *before).then_some(Value::Text(now))
                })
            }
            (Kind::Vector(_), value) => {
                let before = numbers(value)?;
                in_cell(ui, room, id, |ui, width| {
                    let mut now = before.clone();
                    let (min, max) = limits(about.range);
                    let suffix = suffix(about.unit);
                    vector(ui, width, &mut now, |field| {
                        field.speed(0.05).range(min..=max).suffix(suffix.clone())
                    });
                    changed(&before, &now)
                })
            }
            (Kind::Rotation, value) => {
                let before = numbers(value)?;
                let quat = Quat::from_slice(before.get(..4)?);
                in_cell(ui, room, id, |ui, width| rotation(ui, width, id, quat))
            }
            (Kind::Color(_), value) => {
                let before = numbers(value)?;
                in_cell(ui, room, id, |ui, _| self.color(ui, &before))
            }
            (Kind::Array(..), Value::List(items)) => in_cell(ui, room, id, |ui, _| {
                let mut now = items.clone();
                for (place, item) in now.iter_mut().enumerate() {
                    if let Value::Bool(on) = item {
                        let name = ["X", "Y", "Z", "W"][place];
                        ui.name_next(&name.to_lowercase());
                        Checkbox::new(on, name).show(ui);
                    }
                }
                (now != *items).then_some(Value::List(now))
            }),
            _ => {
                unknown(ui, room, "");
                None
            }
        }
    }

    fn color(&mut self, ui: &mut Ui, before: &[f32]) -> Option<Value> {
        let (&[r, g, b], alpha) = before.split_first_chunk::<3>()?;
        let alpha = alpha.first().copied();
        let shown = Color::rgba(r, g, b, alpha.unwrap_or(1.0));
        let mut now = shown;
        let id = format!("{:?}", self.id);
        let mut picker = ColorPicker::new(id, &mut now)
            .alpha(alpha.is_some())
            .swatches(self.colors.swatches)
            .eyedropper(self.colors.eye);
        if let Some(icon) = self.colors.icon {
            picker = picker.eyedropper_icon(icon);
        }
        picker.show(ui);
        let now = [now.r, now.g, now.b, now.a];
        changed(before, &now[..before.len()])
    }

    /// An object: its icon and name, which open the list, and the eyedropper.
    fn object(
        &mut self,
        ui: &mut Ui,
        cell: Rect,
        with: Option<&str>,
        value: &Value,
        optional: bool,
    ) -> Option<Value> {
        let id = self.id.with("object");
        let named = value.as_text().filter(|named| !named.is_empty());
        let object = named.map(|named| self.objects.find(named));
        let picking = self.picking == Some(&self.path[..]);
        let style = ui.style();
        let at = Pos2::new(cell.max.x - FIELD_H, cell.min.y);
        let eye = Rect::from_min_size(at, Vec2::splat(FIELD_H));
        let field = Rect::from_min_max(cell.min, Pos2::new(eye.min.x - GAP, cell.max.y));

        let open = Popup::is_open(ui, id);
        ui.name_next("object");
        let resp = ui.interact(id.with("field"), field);
        let (text, color, picture) = match &object {
            _ if picking => ("Click an object", style.palette.accent_active, None),
            None => ("Not set", style.palette.text_secondary, None),
            Some(None) => ("Not in the scene", Palette::invariant_status().error, None),
            Some(Some(it)) => (&*it.name, style.palette.text, Some(it.picture)),
        };
        if let Some(node) = ui.record(id.with("field"), WidgetKind::ComboBox, "object", field) {
            node.value = Some(text.to_string());
        }
        let border = match open || picking {
            true => style.palette.focus_ring,
            false => style.palette.stroke,
        };
        let fill = match resp.hovered {
            true => style.palette.hover,
            false => style.palette.input,
        };
        ui.painter().rect_filled(field, 3.0, fill);
        ui.painter().rect_stroke(field, 3.0, 1.0, border);
        let mut x = field.min.x + 6.0;
        if let Some(Picture::Icon(Some(icon))) = picture {
            let center = Pos2::new(x + ICON * 0.5, field.center().y);
            paint_icon(ui, icon, center, ICON, own_colors(false));
            x += ICON + 6.0;
        }
        let caret = field.max.x - 16.0;
        line_text(ui, x, field, caret - GAP - x, text, color);
        let glyph = if open { "\u{25B2}" } else { "\u{25BC}" };
        let at = Pos2::new(caret, field.min.y + 6.0);
        let dim = style.palette.text_secondary;
        ui.painter().text(at, glyph, 8.0, dim, None);
        if resp.clicked {
            self.requests.push(Request::StopPicking);
            pick_list::toggle(ui, id);
        }

        ui.name_next("pick");
        let pipette = Button::new("")
            .icon(self.icons.get("eyedropper").copied())
            .toggled(picking)
            .takes_focus(false)
            .tooltip("Pick it in the scene")
            .at(eye);
        if in_cell(ui, eye, id, |ui, _| pipette.show(ui).clicked) {
            self.requests.push(match picking {
                true => Request::StopPicking,
                false => Request::PickObject(self.path.clone()),
            });
        }

        if !Popup::is_open(ui, id) {
            return None;
        }
        let list = PickList {
            id,
            anchor: field,
            nothing: "Not set",
            empty: "No object found",
            chip: None,
        };
        let current = object.as_ref().and_then(Option::as_ref).map(|it| &it.key);
        let objects = self.objects.list(with, resp.clicked);
        match list.show(ui, objects, current, |_, _| {})? {
            Some(object) => {
                let path = self.path.clone();
                self.requests.push(Request::SetObject(path, object));
                None
            }
            None => {
                let nothing = match optional {
                    true => Value::None,
                    false => Value::Text(String::new()),
                };
                named.map(|_| nothing)
            }
        }
    }
}

/// In place of a value that this build cannot read, with what the file says.
fn unknown(ui: &mut Ui, room: Rect, text: &str) {
    let color = ui.style().palette.text_disabled;
    let words = "Not known to this version";
    line_text(ui, room.min.x, room, room.width(), words, color);
    if !text.is_empty() && ui.contains_pointer(room) {
        show_tooltip_for(ui, room, text);
    }
}

fn suffix(unit: &str) -> String {
    match unit {
        "" => String::new(),
        "\u{b0}" => unit.to_string(),
        unit => format!(" {unit}"),
    }
}

fn limits(range: schema::Range) -> (f32, f32) {
    let min = range.min.map_or(f32::MIN, |min| min as f32);
    let max = range.max.map_or(f32::MAX, |max| max as f32);
    (min, max.max(min))
}

/// A number, with a slider if it has a lowest and a highest value and there is room.
fn number(
    ui: &mut Ui,
    width: f32,
    mut value: f32,
    range: schema::Range,
    speed: f64,
    suffix: &str,
) -> f32 {
    let (min, max) = limits(range);
    let both = range.min.is_some() && range.max.is_some();
    let speed = match both {
        true => f64::from((max - min) / SLIDER_W),
        false => speed,
    };
    let left = width - SLIDER_W - GAP;
    let mut width = width.min(NUMBER_W);
    if both && left >= 50.0 {
        ui.name_next("slider");
        Slider::new(&mut value, min..=max).width(SLIDER_W).show(ui);
        width = left.min(NUMBER_W);
    }
    drag(ui, DragValue::new(&mut value))
        .speed(speed)
        .range(min..=max)
        .suffix(suffix)
        .width(width)
        .show(ui);
    value
}

/// The angles about the axes. One rotation has several, so those that the user
/// typed stay while the rotation is still theirs.
fn rotation(ui: &mut Ui, width: f32, id: Id, before: Quat) -> Option<Value> {
    let id = id.with("angles");
    let typed: Option<(Quat, [f32; 3])> = ui.ctx().memory.data_get(id).copied();
    let shown = match typed {
        Some((of, angles)) if quaternions_approximately_equal(&of, &before) => angles,
        _ => quaternion_to_euler_degrees(&before),
    };
    let mut now = shown;
    vector(ui, width, &mut now, |field| {
        field.speed(1.0).range(-180.0..=180.0).suffix("\u{b0}")
    });
    changed(&shown, &now)?;
    let after = euler_degrees_to_quaternion(&now);
    ui.ctx_mut().memory.data_insert(id, (after, now));
    changed(&before.to_array(), &after.to_array())
}

/// Short, for a tooltip.
fn in_words(value: &Value) -> String {
    match value {
        Value::Bool(true) => "on".into(),
        Value::Bool(false) => "off".into(),
        Value::Int(int) => int.value.to_string(),
        Value::F32(number) => number.to_string(),
        Value::Text(text) if text.is_empty() => "empty".into(),
        Value::Text(text) => text.clone(),
        Value::List(items) if items.is_empty() => "empty".into(),
        Value::List(items) if items.iter().all(|item| matches!(item, Value::F32(_))) => {
            let items: Vec<_> = items.iter().map(in_words).collect();
            items.join(", ")
        }
        Value::List(items) => format!("{} items", items.len()),
        Value::Map(map) if map.is_empty() => "empty".into(),
        Value::Map(map) => format!("{} items", map.len()),
        Value::Struct(_) => "as in a new one".into(),
        Value::Choice(case, _) => label_of(case),
        Value::None => "not set".into(),
        Value::Raw(text) => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crusty_gui::context::Context;
    use crusty_gui::input::{Event, Key, Modifiers, MouseButton, RawInput};
    use crusty_gui::text::TextRenderer;
    use schema::{Case, IntType};

    use super::*;
    use crate::engine::ecs::ComponentRegistry;
    use crate::engine::rendering::GpuContext;

    /// A scene with nothing in it.
    struct Nothing;

    impl Objects for Nothing {
        fn find(&self, _: &str) -> Option<Object> {
            None
        }

        fn list(&mut self, _: Option<&str>, _: bool) -> &[Object] {
            &[]
        }
    }

    /// Draws the rows of one value, and does what they ask for.
    struct Screen {
        ctx: Context,
        text: TextRenderer,
        assets: AssetBrowserPanel,
        time: f64,
        only_set: bool,
        ty: Arc<Type>,
        value: Value,
        edits: Vec<Edit>,
    }

    impl Screen {
        fn new(ty: impl Into<Arc<Type>>, value: Value) -> Option<Self> {
            let gpu = GpuContext::for_tests()?;
            let mut ctx = Context::new();
            ctx.record_ui_tree(true);
            Some(Self {
                ctx,
                text: TextRenderer::new(gpu.device.clone(), [1024, 1024]),
                assets: AssetBrowserPanel::new("no such folder".into(), None),
                time: 0.0,
                only_set: false,
                ty: ty.into(),
                value,
                edits: Vec::new(),
            })
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 1.0 / 60.0;
            let size = Vec2::new(340.0, 2000.0);
            let screen_rect = Rect::from_min_size(Pos2::ZERO, size);
            self.ctx.begin_frame(RawInput {
                screen_rect,
                pixels_per_point: 1.0,
                time: self.time,
                predicted_dt: 1.0 / 60.0,
                modifiers: Modifiers::empty(),
                events,
            });
            let colors = Picker {
                swatches: &mut Vec::new(),
                eye: &mut EyedropperState::default(),
                icon: None,
            };
            let icons = HashMap::new();
            let mut nothing = Nothing;
            let id = Id::new("test");
            let mut rows = Rows::new(id, &icons, &mut self.assets, colors, &mut nothing);
            rows.only_set = self.only_set;
            self.ctx.run_root(&mut self.text, screen_rect, |ui| {
                rows.value(ui, &self.ty, &self.value);
            });
            for request in rows.take() {
                if let Request::Edit(edit) = request {
                    assert_eq!(self.value.at(&edit.path), edit.before.as_ref());
                    assert!(self.value.put(&edit.path, edit.after.clone()), "{edit:?}");
                    self.edits.push(edit);
                }
            }
            self.ctx.end_frame();
        }

        fn click(&mut self, widget: &str) {
            // A list that opens is in its place one frame later.
            self.frame(vec![]);
            self.frame(vec![]);
            let tree = self.ctx.ui_tree().expect("recorded");
            assert_eq!(tree.problems, [""; 0]);
            assert_eq!(tree.duplicates(), [""; 0]);
            let at = self.ctx.widget_point(widget);
            let at = at.unwrap_or_else(|e| panic!("{widget}: {e:?}"));
            let press = |pressed| Event::PointerButton {
                pos: at,
                button: MouseButton::Primary,
                pressed,
                modifiers: Modifiers::empty(),
            };
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(vec![press(true)]);
            self.frame(vec![press(false)]);
            self.frame(vec![]);
        }

        fn key(&mut self, key: Key) {
            let press = |pressed| Event::Key {
                key,
                pressed,
                repeat: false,
                modifiers: Modifiers::empty(),
            };
            self.frame(vec![press(true), press(false)]);
        }

        /// Types over what is in the field.
        fn fill(&mut self, widget: &str, text: &str) {
            self.click(widget);
            self.key(Key::End);
            for _ in 0..20 {
                self.key(Key::Backspace);
            }
            self.frame(vec![Event::Text(text.into())]);
            self.key(Key::Enter);
        }

        fn has(&self, widget: &str) -> bool {
            self.ctx.widget_point(widget).is_ok()
        }

        /// The edits since the last call.
        fn edits(&mut self) -> Vec<Edit> {
            std::mem::take(&mut self.edits)
        }
    }

    fn field(key: &'static str) -> Step {
        Step::Field(key.into())
    }

    fn int(value: i128) -> Value {
        let ty = IntType::U64;
        Value::Int(Int { value, ty })
    }

    /// One that no program has: a row of a table, made while it runs.
    fn weapon() -> Type {
        let case = |key: &'static str, fields| Case {
            key: key.into(),
            rust: "".into(),
            help: "".into(),
            fields,
        };
        let length = || Field::new("length", Kind::F32, Value::F32(1.0));
        let edge = Field::new("edge", Kind::Bool, Value::Bool(true));
        let mut form = Type::new("Form", vec![]);
        form.shape = Shape::Choice(Choice {
            tag: "type".into(),
            braces: true,
            cases: vec![
                case("Blade", vec![length(), edge]),
                case("LongBow", vec![length()]),
            ],
            default: 0,
        });
        let form = Arc::new(form);
        let mut damage = Field::new("base_damage", Kind::F32, Value::F32(5.0));
        damage.range.max = Some(100.0);
        let list = |kind: &Kind| Kind::List(Box::new(kind.clone()));
        let map = Kind::Map(Box::new(Kind::Bool));
        Type::new(
            "Weapon",
            vec![
                damage,
                Field::new("price", Kind::Int(IntType::U64), int(1)),
                Field::new("name", Kind::Text, Value::Text("Sword".into())),
                Field::new("turn", Kind::Angle(Angle::Radians), Value::F32(0.0)),
                Field::new("form", Kind::Type(form.clone()), form.default_value()),
                Field::new("stops", list(&Kind::F32), Value::List(vec![])),
                Field::new("marks", map, Value::Map(Default::default())),
                Field::new("limit", Kind::Optional(Box::new(Kind::F32)), Value::None),
            ],
        )
    }

    #[test]
    fn the_rows_edit_a_value_that_is_in_no_scene() {
        let ty = weapon();
        let new = ty.default_value();
        let Some(mut screen) = Screen::new(ty, new.clone()) else {
            return;
        };
        screen.frame(vec![]);
        assert!(!screen.has("Base Damage/reset"));

        // An edit has the path and both values, and keeps to the limits.
        screen.fill("Base Damage", "250");
        let damage = |before, after| Edit {
            path: vec![field("base_damage")],
            before: Some(Value::F32(before)),
            after: Some(Value::F32(after)),
        };
        assert_eq!(screen.edits(), [damage(5.0, 100.0)]);
        screen.click("Base Damage/reset");
        assert_eq!(screen.edits(), [damage(100.0, 5.0)]);

        // Every digit.
        let price = u64::MAX - 1;
        screen.fill("Price", &price.to_string());
        assert_eq!(screen.value.field("price"), Some(&int(price.into())));
        screen.fill("Turn", "180");
        let half = Value::F32(180f32.to_radians());
        assert_eq!(screen.value.field("turn"), Some(&half));
        screen.edits();

        // Another case keeps the field that both have.
        let blade = [field("form"), Step::Case("Blade".into()), field("length")];
        screen.fill("Form/Length", "2.5");
        assert_eq!(screen.value.at(&blade), Some(&Value::F32(2.5)));
        screen.click("Form");
        screen.click("Form/Long Bow");
        let bow = Value::Choice("LongBow".into(), vec![("length".into(), Value::F32(2.5))]);
        assert_eq!(screen.value.field("form"), Some(&bow));
        assert_eq!(screen.edits().len(), 2);

        screen.click("Stops/add");
        screen.click("Stops/add");
        screen.fill("Stops/2", "0.5");
        screen.click("Stops/1/remove");
        let stops = Value::List(vec![Value::F32(0.5)]);
        assert_eq!(screen.value.field("stops"), Some(&stops));
        assert_eq!(screen.edits().len(), 4);

        screen.fill("Marks/new", "old");
        screen.click("Marks/add");
        screen.click("Marks/old");
        let old = [field("marks"), Step::Key("old".into())];
        assert_eq!(screen.value.at(&old), Some(&Value::Bool(true)));
        screen.click("Marks/old/remove");
        assert_eq!(screen.edits().len(), 3);

        screen.click("Limit/Not set");
        screen.fill("Limit", "3");
        assert_eq!(screen.value.field("limit"), Some(&Value::F32(3.0)));
        screen.click("Limit/remove");

        for reset in ["Price", "Turn", "Form", "Stops"] {
            screen.click(&format!("{reset}/reset"));
        }
        assert_eq!(screen.value, new);
    }

    #[test]
    fn a_field_that_nobody_set_shows_its_default() {
        let empty = Value::Struct(vec![]);
        let Some(mut screen) = Screen::new(weapon(), empty.clone()) else {
            return;
        };
        screen.only_set = true;
        screen.fill("Base Damage", "7");
        let set = Value::Struct(vec![("base_damage".into(), Value::F32(7.0))]);
        assert_eq!(screen.value, set);
        // The default is a value like any other here.
        screen.fill("Base Damage", "5");
        screen.click("Base Damage/reset");
        assert_eq!(screen.value, empty);

        // A part of it needs the whole.
        screen.click("Form/Edge");
        let edge = [field("form"), Step::Case("Blade".into()), field("edge")];
        assert_eq!(screen.value.at(&edge), Some(&Value::Bool(false)));
        let length = [&edge[..2], &[field("length")]].concat();
        assert_eq!(screen.value.at(&length), Some(&Value::F32(1.0)));
    }

    /// Any value of any component: strange numbers, unknown parts, broken paths.
    #[test]
    fn rows_that_nobody_touches_ask_for_nothing() {
        let mut dice = schema::sample::Dice::new(3);
        for component in ComponentRegistry::engine().iter() {
            let ty: &Arc<Type> = component.ty;
            for case in 0..ty.cases().len().max(4) {
                let value = dice.of_type(ty, case % ty.cases().len().max(1));
                let Some(mut screen) = Screen::new(ty.clone(), value) else {
                    return;
                };
                if let Some((_, first)) = screen.value.fields_mut().and_then(|f| f.first_mut()) {
                    if case == 3 {
                        *first = Value::Raw("Unknown(1)".into());
                    }
                }
                // Also with the pointer over the rows.
                for y in 0..30 {
                    let at = Pos2::new(150.0, 20.0 * y as f32);
                    screen.frame(vec![Event::PointerMoved(at)]);
                }
                assert_eq!(screen.edits(), [], "{} {:?}", ty.key, screen.value);
            }
        }
    }

    #[test]
    fn keys_become_labels() {
        for (key, label) in [
            ("fall_speed", "Fall Speed"),
            ("InverseSquare", "Inverse Square"),
            ("SFX", "SFX"),
            ("is_2d", "Is 2d"),
            ("", ""),
        ] {
            assert_eq!(label_of(key), label);
        }
    }
}
