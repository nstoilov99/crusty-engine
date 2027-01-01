//! One row for each field of a value, drawn from its description. The rows change
//! nothing: they say what the user wants to change, and whoever has the value does
//! it. So they work for a component as well as for a row of a table.

use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    clock_text, context_menu_at, context_menu_opens, decimals_of, format_number, hex_of, in_groups,
    show_tooltip_for, with_unit_of, Button, Checkbox, ColorField, ComboBox, DragValue,
    EyedropperState, Popup, SelectableValue, TextEdit, MIXED,
};
use glam::Quat;
use hecs::Entity;
use schema::{Angle, Case, Choice, Field, Int, Kind, Name, Shape, Step, Type, Value};

use super::asset_browser::AssetBrowserPanel;
use super::asset_field_crusty::{asset_name, AssetField};
use super::commands::Turn;
use super::input_names::{InputName, InputNameField, InputPick};
use super::inspector_panel::{euler_degrees_to_quaternion, quaternion_to_euler_degrees};
use super::pick_list::{line_text, Pick, PickField, PickList, Picked};
use super::row_layout::{
    axis_colors, center_checkbox, draw_label, icon_button, in_words, label_width, sentence, End,
    LabelOf, END_W, FIELD_H, GAP, ICON_BUTTON, LABEL_ABOVE_H,
};
use super::theme::Palette;
use crate::engine::assets::asset_type::AssetType;
use crate::engine::input::enhanced_action::InputActionSet;
use crate::engine::scene::links::{is_of_the_place, Part, TRANSFORM};

/// How much further right the labels of a part inside another begin.
pub(super) const INDENT: f32 = 10.0;
/// A field across which a drag goes through more than this is too coarse to hit anything.
const RANGE_SPAN: f64 = 200.0;
/// A field with less room than this has its number close to the letter of its axis: three of them
/// are below the label then.
const NARROW: f32 = 70.0;
/// The same for a checkbox with a letter.
const NARROW_SWITCH: f32 = 34.0;

const UNKNOWN: &str = "Not known to this version";

/// An object as the list shows it, with the one it belongs to as the note.
pub(crate) type Object = Pick<Entity>;

/// The objects that a value can name.
pub(super) trait Objects {
    /// The one with this id, if there is one.
    fn find(&self, id: &str) -> Option<Object>;
    /// All that can be picked, which have the component `with`. Asked once for a list
    /// that opens: nothing else happens while it is open.
    fn all(&self, with: Option<&str>) -> Vec<Object>;
}

/// A change of one place in a value. `None` is a place where nothing is.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Edit {
    pub path: Vec<Step>,
    pub before: Option<Value>,
    pub after: Option<Value>,
    /// What the [`others`](Rows::others) have there after it, in their order.
    pub others: Vec<Option<Value>>,
    /// Of rotations: which angles are new.
    pub turn: Option<Turn>,
}

/// What the user made of a value in a row.
struct New {
    value: Value,
    /// Of the others, if not all of them get the same.
    others: Option<Vec<Value>>,
    turn: Option<Turn>,
}

impl From<Value> for New {
    fn from(value: Value) -> Self {
        Self {
            value,
            others: None,
            turn: None,
        }
    }
}

/// What the user wants.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Request {
    Edit(Edit),
    /// This object at the path. It may have no id yet.
    SetObject(Vec<Step>, Entity),
    /// The next object that is clicked in the scene is the one at the path.
    StartEyedropper(Vec<Step>),
    StopEyedropper,
    /// Project Settings, on the Input page.
    OpenInputSettings(super::input_page::InputLink),
    /// The value of its prefab for each of them, at this path.
    ToPrefab(Vec<Step>),
}

/// Where the buttons at the ends of the rows lead.
#[derive(Clone, Default)]
pub(super) enum Back {
    #[default]
    ToDefault,
    /// Several are shown for which that is not the same thing.
    Nowhere,
    /// Of each of the values, the one that is shown first.
    ToPrefab(Rc<[OfPrefab]>),
}

/// What the prefab of a part of an instance has for a component of it.
pub(super) struct OfPrefab {
    pub value: Value,
    /// Where the part has something of its own.
    pub own: Vec<Vec<Step>>,
    /// It is the place of the instance, which is nobody else's.
    pub is_place: bool,
}

impl Back {
    /// For a [`stand_in`](Rows::stand_in) with this field, which is about what there is at
    /// `path`. `shown`: what it shows for a value of the component.
    pub fn of_stand_in(
        &self,
        field: &Field,
        path: &[Step],
        shown: impl Fn(&Value) -> Value,
    ) -> Self {
        let Self::ToPrefab(prefabs) = self else {
            return self.clone();
        };
        let each = prefabs.iter();
        let each = each.map(|it| OfPrefab::of_stand_in(field, shown(&it.value), it.has_own(path)));
        Self::ToPrefab(each.collect())
    }
}

impl OfPrefab {
    /// For a [`stand_in`](Rows::stand_in) with this field, that shows this for the prefab.
    pub fn of_stand_in(field: &Field, shown: Value, is_own: bool) -> Self {
        let here = is_own.then(|| vec![Step::Field(field.key.clone())]);
        Self {
            value: alone(field, shown),
            own: here.into_iter().collect(),
            is_place: false,
        }
    }

    /// Whether something at, above or below `path` is the part's own.
    pub fn has_own(&self, path: &[Step]) -> bool {
        let mut own = self.own.iter();
        own.any(|it| it.starts_with(path) || path.starts_with(it))
    }

    fn is_own(&self, path: &[Step], value: Option<&Value>) -> bool {
        let mut own = self.own.iter();
        own.any(|it| {
            // Of something that is another one as a whole, only what differs.
            it.starts_with(path) || (path.starts_with(it) && self.value.at(path) != value)
        })
    }
}

/// The saved colours, and the eyedropper for the whole screen.
pub(super) struct Colors<'a> {
    pub swatches: &'a mut Vec<Color>,
    pub eye: &'a mut EyedropperState,
    pub icon: Option<TextureId>,
}

pub(super) struct Rows<'a> {
    /// Keeps the fields, open lists and typed angles of this value apart from those
    /// of other values.
    pub id: Id,
    pub icons: &'a HashMap<String, TextureId>,
    pub assets: &'a mut AssetBrowserPanel,
    pub colors: Colors<'a>,
    pub objects: &'a dyn Objects,
    /// With them the name of an action or a context is a list, and else a text.
    pub input: Option<&'a InputActionSet>,
    /// The path that waits for a click on an object.
    pub eyedropper_at: Option<Vec<Step>>,
    /// Its row was drawn.
    pub waits_for_object: bool,
    /// The value has only those fields that somebody set. The others show their
    /// default, and the way back to it takes a field away.
    only_set: bool,
    /// Values of the same type that are edited together with the one that is shown. A row
    /// says where one of them is not the same, and an edit is for all.
    pub others: Cow<'a, [Value]>,
    pub back: Back,
    /// What was there before somebody changed it while the game runs: its row has a mark.
    pub was: Vec<Was>,
    /// The game runs: only what was changed since has its arrow, and the other way back is in the
    /// menu of the row.
    pub is_playing: bool,
    path: Vec<Step>,
    /// The field below the pointer.
    pub pointed: Option<Vec<Step>>,
    /// The field that is to come into view, with the keyboard in it.
    pub goes_to: Option<Vec<Step>>,
    /// The key that opens the help of what the rows are of, if it has any.
    pub help_key: &'a str,
    /// What the panel is searched for: the labels show where it is in them.
    pub mark: &'a str,
    /// Fields whose numbers are whole wherever they are shown beside this value, as in the
    /// column of a table: they have no ".0" here either.
    pub whole: &'a [Name],
    /// See [`AssetSlot::in_file`](super::asset_field_crusty::AssetSlot::in_file).
    pub in_file: bool,
    /// The rows of a table of data: a number with a unit shows the digits that it has, and
    /// this many at least, as its column does. `8.0 s` there, and not the `8.000 s` of a
    /// moment on a ruler.
    pub least_digits: Option<usize>,
    /// The widest that the field of one number is, where the column of the fields is wider:
    /// the rule of the settings windows, for the wide panel of a document.
    pub most_number: Option<f32>,
    requests: Vec<Request>,
}

/// A place in the value that somebody changed while the game runs.
#[derive(Clone)]
pub(super) struct Was {
    pub path: Vec<Step>,
    /// `None` if it was not the same in all of several objects.
    pub old: Option<Option<Value>>,
}

impl Was {
    /// Those of `all` that are about the place `at`, for a [`stand_in`](Rows::stand_in) with the
    /// field `field`. `default`: what is there while nobody set it.
    pub fn of_stand_in(all: &[Self], at: &[Step], field: &Field) -> Vec<Self> {
        let here = [Step::Field(field.key.clone())];
        let one = |it: &Self| {
            if let Some(rest) = it.path.strip_prefix(at) {
                let path = [&here[..], rest].concat();
                let or_default = |old: Option<Value>| {
                    let is_all = rest.is_empty();
                    old.or_else(|| is_all.then(|| field.default.clone()))
                };
                let old = it.old.clone().map(or_default);
                return Some(Self { path, old });
            }
            let rest = at.strip_prefix(&it.path[..])?;
            let old = it.old.as_ref().map(|old| {
                let old = old.as_ref().and_then(|old| old.at(rest));
                Some(old.unwrap_or(&field.default).clone())
            });
            Some(Self {
                path: here.to_vec(),
                old,
            })
        };
        all.iter().filter_map(one).collect()
    }
}

/// What a row shows, beside the value.
#[derive(Clone, Copy)]
pub(super) struct About<'a> {
    pub label: &'a str,
    pub help: &'a str,
    pub unit: &'a str,
    pub range: schema::Range,
    /// The numbers of a colour are as a screen has them, and not linear.
    pub srgb: bool,
    /// The text is the name of an action or a context of the input settings.
    pub input_name: Option<InputName>,
    /// How many of them are side by side in it.
    pub numbers: usize,
    /// They are no numbers, but on or off.
    pub switches: bool,
    /// The value is not the default, or not that of the prefab: the label says so.
    pub is_changed: bool,
    /// The key that opens the whole help, which the help of the row names.
    pub help_key: &'a str,
    /// See [`LabelOf::mark`].
    pub mark: &'a str,
    /// Of a value that somebody changed while the game runs.
    pub was: Option<&'a WasHere>,
    /// How many objects the row stands for: a new value is for all of them. 0 if it is only
    /// to read.
    pub count: usize,
    /// They do not have the same value.
    pub is_mixed: bool,
    /// See [`Rows::whole`].
    pub is_whole: bool,
    /// See [`Rows::least_digits`].
    pub least_digits: Option<usize>,
}

impl<'a> About<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            help: "",
            unit: "",
            range: Default::default(),
            srgb: false,
            input_name: None,
            numbers: 1,
            switches: false,
            is_changed: false,
            help_key: "",
            mark: "",
            was: None,
            count: 0,
            is_mixed: false,
            is_whole: false,
            least_digits: None,
        }
    }

    pub fn of(label: &'a str, field: &'a Field) -> Self {
        Self {
            label,
            help: &field.help,
            unit: &field.unit,
            range: field.range,
            srgb: field.flags.iter().any(|flag| flag == "srgb"),
            input_name: InputName::of(&field.flags),
            numbers: 1,
            switches: false,
            is_changed: false,
            help_key: "",
            mark: "",
            was: None,
            count: 0,
            is_mixed: false,
            is_whole: false,
            least_digits: None,
        }
    }
}

/// What the row of `field` is called.
pub(super) fn field_label(field: &Field) -> String {
    match field.label.is_empty() {
        true => key_label(&field.key),
        false => sentence(&field.label),
    }
}

/// The row says by itself what a number is.
fn key_label(key: &str) -> String {
    let ends = ["_path", "_deg", "_rad", "_db", "_secs", "_mps", "_m"];
    sentence(
        ends.iter()
            .find_map(|end| key.strip_suffix(end))
            .unwrap_or(key),
    )
}

/// The place `path` in a value of the type `ty` as its rows call it: `Shape radius`.
pub(super) fn words_of(ty: &Type, path: &[Step]) -> String {
    let word = |(at, step): (usize, &Step)| match step {
        Step::Field(key) => {
            let field = ty.fields_at(&path[..at]).iter().find(|it| it.key == *key);
            Some(field.map_or_else(|| key_label(key), field_label))
        }
        Step::Key(key) => Some(sentence(key)),
        Step::Index(index) => Some((index + 1).to_string()),
        Step::Case(_) => None,
    };
    let words: Vec<_> = path.iter().enumerate().filter_map(word).collect();
    sentence(&words.join(" "))
}

/// The case `case` with a value for each field that a file has: what `value` says, or
/// what is in a new one.
fn case_with<'a>(case: &'a Case, value: impl Fn(&Field) -> Option<&'a Value>) -> Value {
    let fields = case.fields.iter().filter(|field| !field.transient);
    let fields = fields.map(|field| {
        let value = value(field).unwrap_or(&field.default);
        (field.key.clone(), value.clone())
    });
    Value::Choice(case.key.clone(), fields.collect())
}

/// Whether the rows leave a field out: runtime state, and what has no effect yet.
pub(super) fn is_hidden(field: &Field) -> bool {
    field.transient || field.is_flagged_hidden()
}

/// Where the parts of a row are.
pub(super) struct Line {
    /// The line that has the value, from edge to edge.
    pub line: Rect,
    /// The room for the value in that line.
    pub room: Rect,
}

/// What a slot says behind the name, small: its field has that in the place of a unit.
pub(super) fn note_of<'a>(about: &About<'a>) -> Option<&'a str> {
    Some(about.unit).filter(|it| !it.is_empty())
}

/// The limits of a number in words, for the help of its row: `0 to 2 m`.
fn limits_in_words(range: schema::Range, unit: &str) -> String {
    let number = |limit: f64| with_unit_of(&(limit as f32).to_string(), unit);
    match (range.min, range.max) {
        (Some(min), Some(max)) => format!("{} to {}", min as f32, number(max)),
        (Some(min), None) => format!("At least {}", number(min)),
        (None, Some(max)) => format!("At most {}", number(max)),
        (None, None) => String::new(),
    }
}

/// What the help of a row says below its text: the limits, and the key of the whole help.
fn more_of(about: &About<'_>) -> String {
    let limits = limits_in_words(about.range, about.unit);
    let key = match (about.help, about.help_key) {
        ("", _) | (_, "") => String::new(),
        (_, key) => format!("{key} for more"),
    };
    // What somebody types in a row of several is for all of them.
    let of_all = match about.count {
        0 | 1 => String::new(),
        count => format!("A new value is for all {count} entities"),
    };
    let parts = [of_all, limits, key];
    let parts: Vec<_> = parts.iter().filter(|it| !it.is_empty()).cloned().collect();
    parts.join("  \u{b7}  ")
}

/// How wide the label of numbers side by side is in a row of this width. If they do not fit beside
/// a whole one, but beside a shorter one, the label has less room: `Position`, `Rotation` and
/// `Scale` take three lines and not six.
fn beside_numbers(ui: &mut Ui, about: &About<'_>, width: f32, indent: f32) -> f32 {
    const SHORT: f32 = 88.0;
    let whole = label_width(width);
    let each = |start: f32| cell_widths(width - start - END_W, about.numbers).0;
    if each(whole) >= NARROW || each(SHORT) < NARROW {
        return whole;
    }
    let font = ui.style().fonts.body;
    let small = ui.style().fonts.small;
    let mut painter = ui.painter();
    let label = painter.measure_text(about.label, font, None).x;
    let unit = match about.unit {
        "" => 0.0,
        unit => painter.measure_text(unit, small, None).x + 6.0,
    };
    match indent + label + unit + GAP <= SHORT {
        true => SHORT,
        false => whole,
    }
}

/// The label of a row, and where its value is. Numbers that are side by side are below the
/// label where the panel is narrow.
pub(super) fn line(ui: &mut Ui, about: &About<'_>, indent: f32) -> Line {
    let width = ui.available_size().x;
    let start = match about.numbers > 1 && !about.switches {
        true => beside_numbers(ui, about, width, indent),
        false => label_width(width),
    };
    let least = match about.switches {
        true => NARROW_SWITCH,
        false => NARROW,
    };
    let each = match about.switches {
        true => (width - start - END_W + GAP) / about.numbers as f32 - GAP,
        false => cell_widths(width - start - END_W, about.numbers).0,
    };
    let is_below = about.numbers > 1 && each < least;
    let height = if is_below {
        LABEL_ABOVE_H + FIELD_H
    } else {
        FIELD_H
    };
    let all = ui.allocate(Vec2::new(width, height));
    let first = Rect::from_min_size(all.min, Vec2::new(width, all.height() - height + FIELD_H));
    let name = Rect::from_min_max(Pos2::new(first.min.x + indent, first.min.y), first.max);
    let end = all.max.x - END_W;
    let (label_w, room) = match is_below {
        true => (
            width - END_W - indent,
            Rect::from_min_max(
                Pos2::new(name.min.x, all.max.y - FIELD_H),
                Pos2::new(end, all.max.y),
            ),
        ),
        false => (
            start - indent,
            Rect::from_min_max(
                Pos2::new(all.min.x + start, all.min.y),
                Pos2::new(end.max(all.min.x + start), all.max.y),
            ),
        ),
    };
    let label = LabelOf {
        text: about.label,
        unit: match about.numbers > 1 {
            true => about.unit,
            false => "",
        },
        help: about.help,
        mark: about.mark,
        more: &more_of(about),
        is_changed: about.is_changed,
    };
    // A label above its numbers is close to them.
    let name = match is_below {
        true => Rect::from_min_size(
            Pos2::new(name.min.x, all.min.y + LABEL_ABOVE_H - FIELD_H + 2.0),
            name.size(),
        ),
        false => name,
    };
    draw_label(ui, name, all, label, label_w);
    let from = Pos2::new(all.min.x, room.min.y);
    let line = Rect::from_min_max(from, Pos2::new(all.max.x, room.max.y));
    Line { line, room }
}

/// Whether the pointer is over what was drawn since the cursor was at `top`.
pub(super) fn is_pointed(ui: &Ui, top: Pos2) -> bool {
    let end = Pos2::new(ui.available().max.x, ui.cursor().y);
    ui.contains_pointer(Rect::from_min_max(top, end))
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

/// How wide `count` fields side by side are in `width`, and the last of them, which ends where
/// all fields do. There are three columns at least: two numbers are below the first two of
/// three, and so all vectors are one grid.
pub(super) fn cell_widths(width: f32, count: usize) -> (f32, f32) {
    let columns = count.max(3) as f32;
    let each = ((width - (columns - 1.0) * GAP) / columns).floor();
    match count < 3 {
        true => (each, each),
        false => (each, width - (columns - 1.0) * (each + GAP)),
    }
}

/// How many decimals numbers side by side have, each in a field with the letter of its axis
/// that is this wide: as many as the one that needs most, or as fit in all of them. `None` if
/// each is better off alone.
pub(super) fn common_decimals(ui: &mut Ui, numbers: &[f32], width: f32) -> Option<usize> {
    const MOST: usize = 3;
    if numbers.iter().any(|it| !it.is_finite()) {
        return None;
    }
    let used = |number: &f32| {
        let text = format_number(*number, 1, MOST);
        text.split_once('.').map_or(0, |(_, digits)| digits.len())
    };
    let used = numbers.iter().map(used).max()?;
    (1..=used).rev().find(|digits| {
        numbers.iter().all(|number| {
            let text = format_number(*number, *digits, *digits);
            // Something small is not shown as nothing.
            let is_none = !text.contains(|c| matches!(c, '1'..='9'));
            let is_right = !is_none || format_number(*number, 1, MOST) == "0.0";
            is_right && DragValue::axis_width(ui, &text) <= width
        })
    })
}

/// Whether the word for values that are not the same has room in the field of an axis that
/// is this wide.
pub(super) fn mixed_fits(ui: &mut Ui, width: f32) -> bool {
    width >= DragValue::mixed_width(ui)
}

/// The numbers of a vector, each with the colour and the letter of its axis. The `unit` is
/// that of all of them and stands once, behind the label. Returns which of them are new.
fn vector(
    ui: &mut Ui,
    width: f32,
    numbers: &mut [f32],
    mixed: &[bool],
    unit: &str,
    look: impl Fn(DragValue<'_>) -> DragValue<'_>,
) -> Vec<bool> {
    let [x, y, z] = axis_colors();
    let axes = [("X", x), ("Y", y), ("Z", z)];
    let (each, most) = cell_widths(width, numbers.len());
    let last = numbers.len().saturating_sub(1);
    // One row says it in one way: the dash in all, where the word has no room in one.
    let is_dash = !mixed_fits(ui, each);
    let same: Vec<f32> = (numbers.iter().zip(mixed))
        .filter_map(|(number, mixed)| (!mixed).then_some(*number))
        .collect();
    let digits = common_decimals(ui, &same, each);
    let numbers = numbers.iter_mut().enumerate();
    let is_new = numbers.map(|(place, number)| {
        let (before, mixed) = (*number, mixed[place]);
        let width = if place == last { most } else { each };
        let field = look(drag(ui, DragValue::new(number)).width(width)).mixed(mixed);
        let field = field.mixed_dash(is_dash).unit_elsewhere(unit);
        let field = field.shown_decimals(digits);
        let out = match axes.get(place) {
            Some((name, color)) => {
                ui.name_next(&name.to_lowercase());
                field.axis(*name, *color).show_full(ui)
            }
            None => {
                ui.name_next(if place == 3 { "w" } else { "more" });
                field.show_full(ui)
            }
        };
        number.to_bits() != before.to_bits() || (mixed && out.changed)
    });
    is_new.collect()
}

/// A value that has only this field.
pub(super) fn alone(field: &Field, value: Value) -> Value {
    Value::Struct(vec![(field.key.clone(), value)])
}

/// `own` with those of `now` that are new.
fn with_new<T: Clone>(own: &[T], now: &[T], is_new: &[bool]) -> Vec<T> {
    let all = own.iter().zip(now).zip(is_new);
    all.map(|((own, now), is_new)| if *is_new { now } else { own }.clone())
        .collect()
}

fn from_numbers(numbers: &[f32]) -> Value {
    Value::List(numbers.iter().copied().map(Value::F32).collect())
}

pub(super) fn is_vector(value: &Value, count: usize) -> bool {
    numbers(value).is_some_and(|numbers| numbers.len() == count)
}

pub(super) fn numbers(value: &Value) -> Option<Vec<f32>> {
    let Value::List(items) = value else {
        return None;
    };
    let number = |item: &Value| match item {
        Value::F32(number) => Some(*number),
        _ => None,
    };
    items.iter().map(number).collect()
}

/// Of several that were not the same.
const WAS_SEVERAL: &str = "mixed";

/// The number as its field has it, without the unit, or another value in words.
fn without_unit(value: &Value) -> String {
    match value {
        Value::F32(number) => in_groups(&format_number(*number, 1, 3)),
        value => in_words(value),
    }
}

/// What there was in a row before somebody changed it while the game runs.
pub(super) struct WasHere {
    /// `4.0`.
    words: String,
    /// The same for each axis of a vector that is another one now: its place and `4.0`.
    axes: Vec<(usize, String)>,
    /// What the arrow puts back: `Some(None)` if nothing was set, `None` if that is not the same
    /// for all that the row stands for.
    old: Option<Option<Value>>,
}

const AXES: [&str; 4] = ["X", "Y", "Z", "W"];

/// `X 4.0, Z 1.0`.
fn axes_in_words(axes: &[(usize, String)]) -> String {
    let word = |(at, text): &(usize, String)| format!("{} {text}", AXES.get(*at).unwrap_or(&""));
    axes.iter().map(word).collect::<Vec<_>>().join(", ")
}

/// Of a vector that was `old` as a whole: the axes that show another number now.
fn axes_that_differ(kind: &Kind, old: &Value, now: &Value) -> Vec<(usize, String)> {
    let shown = |value: &Value| {
        let numbers = match kind {
            Kind::Vector(count) if is_vector(value, *count) => numbers(value)?,
            Kind::Rotation if is_vector(value, 4) => {
                quaternion_to_euler_degrees(&Quat::from_slice(&numbers(value)?)).to_vec()
            }
            _ => return None,
        };
        let text = |number: &f32| without_unit(&Value::F32(*number));
        Some(numbers.iter().map(text).collect::<Vec<_>>())
    };
    let Some((old, now)) = shown(old).zip(shown(now)) else {
        return Vec::new();
    };
    let all = old.into_iter().zip(now).enumerate();
    let other = all.filter(|(_, (old, now))| old != now);
    other.map(|(at, (old, _))| (at, old)).collect()
}

/// What is in it, if it is set.
fn inner_kind(mut kind: &Kind) -> &Kind {
    while let Kind::Optional(inner) = kind {
        kind = inner;
    }
    kind
}

/// What a row had before somebody changed it while the game runs: on a line of its own under the
/// field, at its left edge, and for X Y Z under that field. `field`: where they are.
fn say_was(ui: &mut Ui, id: Id, was: &WasHere, label: &str, field: Rect, numbers: usize) {
    const HIGH: f32 = 14.0;
    /// Closer to its field than to the next row.
    const UP: f32 = 2.0;
    let style = ui.style();
    let (font, color) = (style.fonts.small, style.palette.text_secondary);
    let (each, _) = cell_widths(field.width(), numbers);
    let whole = [(0, was.words.clone())];
    let is_whole = was.axes.is_empty() || numbers < 2;
    let (parts, room) = match is_whole {
        true => (&whole[..], field.width()),
        false => (&was.axes[..], each),
    };
    let at = ui.cursor();
    ui.set_cursor(Pos2::new(at.x, at.y - UP));
    let line = ui.allocate(Vec2::new(ui.available_size().x, HIGH));
    for (place, text) in parts {
        let text = format!("was {text}");
        let left = field.min.x + *place as f32 * (each + GAP);
        let mut painter = ui.painter();
        let shown = painter.elide(&text, font, room, Elide::End);
        let high = painter.measure_text(&shown, font, None).y;
        let at = Pos2::new(left, (line.center().y - high * 0.5).round());
        let used = painter.text(at, &shown, font, color, None);
        let all = Rect::from_min_size(at, used);
        if shown != text {
            show_tooltip_for(ui, all, &text);
        }
        ui.named(label, |ui| {
            let axis = AXES.get(*place).filter(|_| !is_whole);
            ui.name_next(&match axis {
                Some(axis) => format!("was {}", axis.to_lowercase()),
                None => "was".to_string(),
            });
            ui.record(id.with(("was", place)), WidgetKind::Label, &text, all);
        });
    }
}

/// The last sentence of the help of a field, for one where nobody would look for it.
fn help_below(ui: &mut Ui, help: &str) {
    let help = help.trim_end_matches('.');
    let last = help.rsplit_once(". ").map_or(help, |(_, last)| last);
    let style = ui.style();
    let (font, color) = (style.fonts.body, style.palette.text_secondary);
    let width = ui.available_size().x;
    let left = label_width(width);
    let room = (width - left - END_W).max(1.0);
    let size = ui.painter().measure_text(last, font, Some(room));
    let line = ui.allocate(Vec2::new(width, size.y));
    let at = line.min + Vec2::new(left, 0.0);
    ui.painter().text(at, last, font, color, Some(room));
}

fn why_no_old(was: Option<&WasHere>) -> Option<&'static str> {
    match was {
        Some(was) if was.old.is_some() => None,
        Some(_) => Some("It was not the same in all of them"),
        None => Some("Not changed since Play"),
    }
}

/// The ways back of a row while the game runs, in the menu of a right-click on the row that began
/// at `top`: to what was there before Play, `was`, and the `way` that it has without the game.
/// `words`: what the first one leads to. Both are always there, so that each has one place.
fn ways_in_menu<'a>(
    ui: &mut Ui,
    id: Id,
    top: Pos2,
    has_children: bool,
    (words, was): (&str, Option<&'a WasHere>),
    way: Option<End<'a>>,
) -> Option<End<'a>> {
    let end = Pos2::new(ui.available().max.x, ui.cursor().y);
    let mut row = Rect::from_min_max(top, end);
    if has_children {
        // What is in it has rows with menus of their own.
        row.max.y = row.min.y + FIELD_H;
    }
    // Under the row: the field and what it was stay in sight.
    let opens = context_menu_opens(ui, row).map(|at| Pos2::new(at.x, row.max.y));
    let mut chosen = None;
    context_menu_at(ui, id.with("way back"), opens, |ui| {
        let to_old = format!("Back to {words}");
        if ui.menu_item_blocked(&to_old, None, why_no_old(was)) {
            chosen = was
                .and_then(|it| it.old.as_ref())
                .map(|old| End::Was(old.as_ref()));
        }
        let (to_default, no_way) = match way {
            Some(End::Prefab { .. }) => ("Reset to Prefab", None),
            Some(_) => ("Reset to Default", None),
            None => ("Reset to Default", Some("It has the default")),
        };
        if ui.menu_item_blocked(to_default, None, no_way) {
            chosen = way;
        }
    });
    chosen
}

/// Whether the button at the end of a row is dim until the pointer is in the row. Most
/// objects are made with other values than the defaults of their components: a loud arrow in
/// each of these rows would say that somebody changed them, as the one to the prefab does.
fn is_quiet(end: Option<End<'_>>) -> bool {
    matches!(end, Some(End::Reset(_)))
}

impl<'a> Rows<'a> {
    pub fn new(
        id: Id,
        icons: &'a HashMap<String, TextureId>,
        assets: &'a mut AssetBrowserPanel,
        colors: Colors<'a>,
        objects: &'a dyn Objects,
    ) -> Self {
        Self {
            id,
            icons,
            assets,
            colors,
            objects,
            input: None,
            eyedropper_at: None,
            waits_for_object: false,
            only_set: false,
            others: Cow::Borrowed(&[]),
            back: Back::ToDefault,
            was: Vec::new(),
            is_playing: false,
            path: Vec::new(),
            pointed: None,
            goes_to: None,
            help_key: "",
            mark: "",
            whole: &[],
            in_file: false,
            least_digits: None,
            most_number: None,
            requests: Vec::new(),
        }
    }

    /// What the user did in the rows since the last call.
    pub fn take(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// Rows for everything in `value`.
    pub fn value(&mut self, ui: &mut Ui, ty: &Type, value: &Value) {
        match (&ty.shape, value) {
            (Shape::Struct(fields), _) => self.fields(ui, fields, value),
            (Shape::Choice(choice), _) => {
                self.choice(ui, &About::new("Type"), choice, value, None);
            }
        }
    }

    fn fields(&mut self, ui: &mut Ui, fields: &[Field], value: &Value) {
        for field in fields.iter().filter(|field| !is_hidden(field)) {
            self.field(ui, &field_label(field), field, value.field(&field.key));
        }
    }

    /// The row of one field, called `label`. `None`: the value has none.
    pub fn field(&mut self, ui: &mut Ui, label: &str, field: &Field, value: Option<&Value>) {
        let only_set = self.only_set && self.path.is_empty();
        let shown = value.unwrap_or(match only_set {
            true => &field.default,
            false => field.when_missing(),
        });
        // A choice of the same case differs in the rows below it, which say so themselves.
        let differs = |value: &Value| match (value, &field.default) {
            (Value::Choice(case, _), Value::Choice(default, _)) => case != default,
            (value, default) => value != default,
        };
        let is_set = value.is_some_and(|value| only_set || differs(value));
        let here = [&self.path[..], &[Step::Field(field.key.clone())]].concat();
        let mut others = self.others.iter().filter_map(|other| other.at(&here));
        let is_set = is_set || (!only_set && others.any(differs));
        let default = is_set.then_some(End::Reset(&field.default));
        let back = self.back.clone();
        let (is_own, way_back) = self.end_at(&back, &here, value, default);
        let was = self.was_at(&here, field, shown);
        // While the game runs, what somebody tried goes back to what the scene has.
        let old = was.as_ref().and_then(|was| was.old.as_ref());
        let end = old.map(|old| End::Was(old.as_ref()));
        let end = end.or(way_back.filter(|_| !self.is_playing));
        let top = ui.cursor();
        let tab_place = ui.ctx().memory.tab_place();
        let is_whole = self.path.is_empty() && self.whole.contains(&field.key);
        self.below(Step::Field(field.key.clone()), |rows| {
            let earlier = rows.requests.len();
            let about = About {
                is_mixed: !matches!(shown, Value::Struct(_)) && rows.is_mixed(shown),
                is_changed: is_own || matches!(way_back, Some(End::Reset(_))),
                help_key: rows.help_key,
                mark: rows.mark,
                was: was.as_ref(),
                count: rows.others.len() + 1,
                is_whole,
                least_digits: rows.least_digits,
                ..About::of(label, field)
            };
            let is_clicked = rows.node(ui, &about, &field.kind, shown, end);
            let mut chosen = end.filter(|_| is_clicked);
            if rows.is_playing && (was.is_some() || way_back.is_some()) {
                let now;
                let words = match &was {
                    Some(was) => &*was.words,
                    None => {
                        now = rows.was_text(field, shown);
                        &now
                    }
                };
                let old = (words, was.as_ref());
                // Vectors are stored as lists too, but have no child rows.
                let has_children =
                    matches!(shown, Value::Struct(_) | Value::Choice(..) | Value::Map(_))
                        || matches!(inner_kind(&field.kind), Kind::List(_) | Kind::Array(..));
                let from_menu = ways_in_menu(ui, rows.id, top, has_children, old, way_back);
                chosen = chosen.or(from_menu);
            }
            if chosen.is_some() {
                match chosen {
                    Some(End::Prefab { .. }) => {
                        rows.requests.push(Request::ToPrefab(rows.path.clone()))
                    }
                    Some(End::Was(old)) => rows.edit(shown, old.cloned()),
                    _ => rows.edit(shown, (!only_set).then(|| field.default.clone())),
                }
            }
            if value.is_some() {
                return;
            }
            // Only the default was there to see: an edit of a part of it makes the
            // whole field.
            let new = rows.requests.split_off(earlier);
            let is_mixed = rows.is_mixed(shown);
            for mut request in new {
                if let Request::Edit(edit) = &mut request {
                    let part = edit.path.split_off(rows.path.len());
                    let whole = |own: &Value, after: &mut Option<Value>| {
                        let mut whole = own.clone();
                        whole.put(&part, after.take());
                        *after = Some(whole);
                    };
                    for (after, own) in edit.others.iter_mut().zip(rows.others()) {
                        whole(own.unwrap_or(shown), after);
                    }
                    whole(shown, &mut edit.after);
                    edit.before = None;
                    // To choose what is shown anyway sets nothing.
                    if !is_mixed && edit.after.as_ref() == Some(shown) {
                        continue;
                    }
                }
                rows.requests.push(request);
            }
        });
        if self.goes_to.as_ref() == Some(&here) {
            self.goes_to = None;
            // With what is beside it: what was asked for is not at the edge of the panel.
            let beside = 2.0 * ui.style().metrics.row_height;
            let end = Pos2::new(top.x + ui.available().width(), ui.cursor().y + beside);
            let top = Pos2::new(top.x, top.y - beside);
            ui.scroll_to(Rect::from_min_max(top, end));
            ui.ctx_mut().memory.focus_from(tab_place);
        }
        // One in it was first.
        if self.pointed.is_none() && is_pointed(ui, top) {
            self.pointed = Some(here);
        }
        if field.flags.iter().any(|flag| flag == "help_below") {
            help_below(ui, &field.help);
        }
    }

    /// What was there, if somebody changed the value in the row of `field` while the game runs.
    /// What has rows of its own in it is marked there.
    fn was_at(&self, here: &[Step], field: &Field, now: &Value) -> Option<WasHere> {
        let several = || WasHere {
            words: WAS_SEVERAL.into(),
            axes: Vec::new(),
            old: None,
        };
        let kind = inner_kind(&field.kind);
        let above = self.was.iter().find(|it| here.starts_with(&it.path));
        if let Some(was) = above {
            let Some(old) = &was.old else {
                return Some(several());
            };
            let rest = &here[was.path.len()..];
            let old = match rest {
                [] => old.as_ref(),
                rest => old.as_ref().and_then(|it| it.at(rest)),
            };
            let value = old.unwrap_or(&Value::None);
            let is_same = match (value, now) {
                (Value::Choice(old, _), Value::Choice(now, _)) => old == now,
                (old, now) => old == now,
            };
            let has_rows = matches!(value, Value::Struct(_));
            return (!is_same && !has_rows).then(|| WasHere {
                axes: axes_that_differ(kind, value, now),
                words: self.was_text(field, value),
                old: Some(old.cloned()),
            });
        }
        if matches!(now, Value::Struct(_) | Value::Choice(..)) {
            return None;
        }
        let parts: Vec<_> = (self.was.iter())
            .filter(|it| it.path.starts_with(here))
            .collect();
        parts.first()?;
        let mut whole = now.clone();
        let mut axes = Vec::new();
        for was in parts {
            let Some(old) = &was.old else {
                return Some(several());
            };
            let rest = &was.path[here.len()..];
            if let (Kind::Vector(_), [Step::Index(at)], Some(old)) = (kind, rest, old) {
                axes.push((*at, without_unit(old)));
            }
            whole.put(rest, old.clone());
        }
        // The game may have moved the other axes since.
        let words = match axes.is_empty() {
            true => self.was_text(field, &whole),
            false => axes_in_words(&axes),
        };
        // Of several objects, each has its own other axes.
        let old = self.others.is_empty().then_some(Some(whole));
        Some(WasHere { words, axes, old })
    }

    /// What the row of `field` shows for `old`, in words.
    fn was_text(&self, field: &Field, old: &Value) -> String {
        let (kind, srgb) = (inner_kind(&field.kind), About::of("", field).srgb);
        let degrees = |angle: f32| without_unit(&Value::F32(angle));
        match (kind, old) {
            (_, Value::Text(text)) if text.is_empty() => "none".into(),
            (Kind::Asset(_), Value::Text(path)) => asset_name(path).into(),
            (Kind::Entity { .. }, Value::Text(id)) => match self.objects.find(id) {
                Some(object) => object.name,
                None => "another entity".into(),
            },
            (_, Value::F32(hour)) if is_hour(&field.unit, field.range) => clock_text(*hour),
            (Kind::Angle(Angle::Radians), Value::F32(angle)) => degrees(angle.to_degrees()),
            (Kind::Angle(_), Value::F32(angle)) => degrees(*angle),
            (Kind::Rotation, old) if is_vector(old, 4) => {
                let turn = Quat::from_slice(&numbers(old).unwrap_or_default());
                let angles = quaternion_to_euler_degrees(&turn).map(degrees);
                angles.join(", ")
            }
            (Kind::Color(_), old) => {
                let old = numbers(old).and_then(|it| screen_color(&it, srgb));
                old.map_or("none".into(), |old| hex_of(old, false))
            }
            (Kind::Array(..), Value::List(items)) => {
                let on = AXES.iter().zip(items);
                let on = on.filter(|(_, on)| **on == Value::Bool(true));
                let on: Vec<&str> = on.map(|(axis, _)| *axis).collect();
                match on.is_empty() {
                    true => "off".into(),
                    false => on.join(", "),
                }
            }
            (_, old) => without_unit(old),
        }
    }

    /// Whether one of the values at `path` is its own and not that of its prefab, and the
    /// button at the end of the row there. `default`: the one that leads to the default.
    fn end_at<'v>(
        &self,
        back: &'v Back,
        path: &[Step],
        value: Option<&Value>,
        default: Option<End<'v>>,
    ) -> (bool, Option<End<'v>>) {
        let prefabs = match back {
            Back::ToDefault => return (false, default),
            Back::Nowhere => return (false, None),
            Back::ToPrefab(prefabs) => prefabs,
        };
        let part = Part::Component(TRANSFORM.into());
        let is_place = |it: &OfPrefab| it.is_place && is_of_the_place(&part, path);
        if prefabs.iter().any(is_place) {
            let end = default.filter(|_| prefabs.iter().all(is_place));
            return (false, end);
        }
        let others = self.others.iter().map(|other| other.at(path));
        let values = std::iter::once(value).chain(others);
        let mut all = prefabs.iter().zip(values);
        if !all.clone().any(|(it, value)| it.is_own(path, value)) {
            return (false, None);
        }
        let is_same = all.all(|(it, value)| it.value.at(path) == value);
        // Below another case than that of the prefab there is no way back but to that.
        let is_there = self.only_set || prefabs.iter().all(|it| it.value.at(path).is_some());
        let value = prefabs.first().and_then(|it| it.value.at(path));
        let is_one = prefabs.iter().all(|it| it.value.at(path) == value);
        let end = End::Prefab {
            value,
            is_same,
            is_one,
        };
        (true, is_there.then_some(end))
    }

    /// The row of something that is no field of a component of its own, such as one slot of
    /// its materials: `None` if nobody set it. `others` has what the others show there.
    /// Returns what the user did in it.
    pub fn stand_in(
        &mut self,
        ui: &mut Ui,
        label: &str,
        field: &Field,
        value: Option<&Value>,
        others: impl Iterator<Item = Value>,
        back: Back,
    ) -> Vec<Request> {
        let others = Cow::Owned(others.map(|it| alone(field, it)).collect());
        let others = std::mem::replace(&mut self.others, others);
        let only_set = std::mem::replace(&mut self.only_set, true);
        let back = std::mem::replace(&mut self.back, back);
        self.field(ui, label, field, value);
        (self.others, self.only_set, self.back) = (others, only_set, back);
        self.take()
    }

    fn below<R>(&mut self, step: Step, draw: impl FnOnce(&mut Self) -> R) -> R {
        let id = self.id;
        // Apart from what a row calls its own parts.
        self.id = match &step {
            Step::Field(key) => id.with(("field", &**key)),
            Step::Case(key) => id.with(("case", &**key)),
            Step::Key(key) => id.with(("key", key)),
            Step::Index(index) => id.with(("item", index)),
        };
        self.path.push(step);
        let result = draw(self);
        self.path.pop();
        self.id = id;
        result
    }

    fn edit(&mut self, before: &Value, after: Option<Value>) {
        let others = vec![after.clone(); self.others.len()];
        self.request(Some(before.clone()), after, others, None);
    }

    fn request(
        &mut self,
        before: Option<Value>,
        after: Option<Value>,
        others: Vec<Option<Value>>,
        turn: Option<Turn>,
    ) {
        self.requests.push(Request::Edit(Edit {
            path: self.path.clone(),
            before,
            after,
            others,
            turn,
        }));
    }

    /// Changes each of the values here with `change`.
    fn edit_each(&mut self, value: &Value, change: impl Fn(&Value) -> Value) {
        let others = self.others().map(|own| change(own.unwrap_or(value)));
        let new = New {
            value: change(value),
            others: Some(others.collect()),
            turn: None,
        };
        self.take_new(value, new);
    }

    fn take_new(&mut self, before: &Value, new: New) {
        match new.others {
            Some(others) => {
                let others = others.into_iter().map(Some).collect();
                self.request(Some(before.clone()), Some(new.value), others, new.turn);
            }
            None => self.edit(before, Some(new.value)),
        }
    }

    /// What the others have here.
    fn others(&self) -> impl Iterator<Item = Option<&Value>> {
        self.others.iter().map(|other| other.at(&self.path))
    }

    /// Whether one of the others has something else here.
    fn is_mixed(&self, value: &Value) -> bool {
        self.others().any(|other| other != Some(value))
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
            (Kind::Asset(asset), Value::Text(path)) if !AssetType::of_field(asset).is_empty() => {
                self.asset(ui, about, AssetType::of_field(asset), path, value, end)
            }
            (Kind::Optional(inner), value) if !matches!(**inner, Kind::Entity { .. }) => {
                let is_none = |value: Option<&Value>| value == Some(&Value::None);
                let (none, mut others) = (is_none(Some(value)), self.others());
                let is_mixed = others.any(|other| is_none(other) != none);
                drop(others);
                if none || is_mixed {
                    let text = if is_mixed { MIXED } else { "Not set" };
                    let (clicked, add) = self.row(ui, about, end, |rows, ui, cell| {
                        in_cell(ui, cell, rows.id, |ui, _| {
                            Button::new(text).show(ui).clicked
                        })
                    });
                    if add {
                        self.edit_each(value, |own| match own {
                            Value::None => inner.new_value(),
                            own => own.clone(),
                        });
                    }
                    clicked
                } else {
                    if matches!(end, Some(End::Prefab { .. } | End::Was(_))) {
                        return self.node(ui, about, inner, value, end);
                    }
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
            (Kind::Type(ty), Value::Choice(..) | Value::Raw(_)) if !ty.cases().is_empty() => {
                match &ty.shape {
                    Shape::Choice(choice) => self.choice(ui, about, choice, value, end),
                    Shape::Struct(_) => false,
                }
            }
            (Kind::Array(item, length), Value::List(items))
                if **item != Kind::Bool || *length > 4 =>
            {
                let (clicked, ()) = self.row(ui, about, end, |_, _, _| ());
                ui.named(about.label, |ui| self.items(ui, item, items, false));
                clicked
            }
            (Kind::List(_), Value::List(items))
                if self.others().any(|other| match other {
                    Some(Value::List(other)) => other.len() != items.len(),
                    _ => true,
                }) =>
            {
                self.mixed_row(ui, about, end)
            }
            (Kind::Map(_), Value::Map(map))
                if self.others().any(|other| match other {
                    Some(Value::Map(other)) => !other.keys().eq(map.keys()),
                    _ => true,
                }) =>
            {
                self.mixed_row(ui, about, end)
            }
            (Kind::List(item), Value::List(items)) => {
                let (clicked, new) = self.row(ui, about, end, |rows, ui, cell| {
                    in_cell(ui, cell, rows.id, |ui, _| new_item(ui, item))
                });
                if let Some(new) = new {
                    self.edit_each(value, |own| {
                        let mut longer = own.clone();
                        if let Value::List(items) = &mut longer {
                            items.push(new.clone());
                        }
                        longer
                    });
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
                            let about = About {
                                is_changed: rows
                                    .end_at(&rows.back, &rows.path, Some(entry), None)
                                    .0,
                                ..About::new(key)
                            };
                            if rows.node(ui, &about, item, entry, end) {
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
                    Kind::Array(_, count) => (*count).max(1),
                    _ => 1,
                };
                let switches = matches!(kind, Kind::Array(..));
                // The help names the limits as the field shows them.
                let (range, unit) = match kind {
                    Kind::Angle(Angle::Radians) => (in_degrees(about.range), "\u{b0}"),
                    Kind::Angle(_) | Kind::Rotation => (about.range, "\u{b0}"),
                    _ => (about.range, about.unit),
                };
                let shown = &About {
                    numbers,
                    switches,
                    range,
                    unit,
                    ..*about
                };
                let (clicked, new) = self.row(ui, shown, end, |rows, ui, cell| {
                    rows.single(ui, cell, about, kind, value)
                });
                if let Some(new) = new {
                    self.take_new(value, new);
                }
                clicked
            }
        }
    }

    /// For a list or a map of which they do not have the same items.
    fn mixed_row(&mut self, ui: &mut Ui, about: &About<'_>, end: Option<End<'_>>) -> bool {
        let row = self.row(ui, about, end, |rows, ui, cell| {
            in_cell(ui, cell, rows.id, |ui, _| mixed_text(ui))
        });
        row.0
    }

    /// The items of a list, each with a button that takes it out if `removable`.
    fn items(&mut self, ui: &mut Ui, kind: &Kind, items: &[Value], removable: bool) {
        let id = self.id;
        // What is half typed in an item is not for the one that takes its place. So the
        // ids are others each time the list got shorter.
        let memory = &mut ui.ctx_mut().memory;
        let (mut length, mut shortened) = memory.data_get(id).copied().unwrap_or((0, 0u32));
        shortened += u32::from(items.len() < length);
        length = items.len();
        memory.data_insert(id, (length, shortened));
        self.id = id.with(("items", shortened));
        for (place, item) in items.iter().enumerate() {
            let label = (place + 1).to_string();
            let end = removable.then_some(End::Remove);
            let clicked = self.below(Step::Index(place), |rows| {
                rows.node(ui, &About::new(&label), kind, item, end)
            });
            if clicked {
                self.edit_each(&Value::List(items.to_vec()), |own| {
                    let mut shorter = own.clone();
                    if let Value::List(items) = &mut shorter {
                        items.remove(place);
                    }
                    shorter
                });
            }
        }
        self.id = id;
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
                let button = Button::add(ui, "Add");
                let button_w = button.desired_size(ui).x;
                let edit = TextEdit::new(&mut key).hint("New name");
                ui.name_next("new");
                let width = (width - button_w - GAP).max(1.0);
                edit.width(width).height(FIELD_H).show(ui);
                ui.name_next("add");
                button.show(ui).clicked
            })
        });
        let name = key.trim();
        if add && !name.is_empty() && !map.contains_key(name) {
            self.below(Step::Key(name.to_string()), |rows| {
                let new = Some(item.new_value());
                rows.request(None, new.clone(), vec![new; rows.others.len()], None);
            });
            key.clear();
        }
        ui.ctx_mut().memory.data_insert(id, key);
        clicked
    }

    /// The case, then its fields. One that this build does not know can be changed
    /// into another.
    fn choice(
        &mut self,
        ui: &mut Ui,
        about: &About<'_>,
        choice: &Choice,
        value: &Value,
        end: Option<End<'_>>,
    ) -> bool {
        let (case, unread) = match value {
            Value::Choice(case, _) => (Some(case), ""),
            Value::Raw(text) => (None, &**text),
            _ => (None, ""),
        };
        let case_of = |value: &Value| match value {
            Value::Choice(case, _) => choice.cases.iter().position(|it| it.key == *case),
            _ => None,
        };
        let is_other = |other: Option<&Value>| match other {
            Some(Value::Choice(other, _)) => Some(other) != case,
            other => other != Some(value),
        };
        let is_mixed = self.others().any(is_other);
        let known = case_of(value).filter(|_| !is_mixed);
        let shown = match case {
            Some(case) => sentence(case),
            None => UNKNOWN.to_string(),
        };
        let mut now = known;
        let top = ui.cursor();
        let (clicked, ()) = self.row(ui, about, end, |rows, ui, cell| {
            in_cell(ui, cell, rows.id, |ui, width| {
                let list = ComboBox::new("case")
                    .mixed(is_mixed)
                    .selected_text(shown)
                    .width(width)
                    .height(FIELD_H)
                    .show_ui(ui, |ui| {
                        for (place, other) in choice.cases.iter().enumerate() {
                            let label = sentence(&other.key);
                            SelectableValue::new(&mut now, Some(place), label).show(ui);
                        }
                    });
                if !unread.is_empty() && list.hovered {
                    show_tooltip_for(ui, list.rect, unread);
                }
            })
        });
        if let Some(new) = now.filter(|_| now != known) {
            // A field that both have keeps its value.
            let new = &choice.cases[new];
            self.edit_each(value, |own| {
                // Also with what nobody knows in it.
                if case_of(own) == now {
                    return own.clone();
                }
                let old = case_of(own).map_or(&[][..], |old| &choice.cases[old].fields);
                case_with(new, |field| {
                    let same = |old: &&Field| old.key == field.key && old.kind == field.kind;
                    old.iter().find(same).and(own.field(&field.key))
                })
            });
        } else if let Some(known) = known {
            let known = &choice.cases[known];
            // Help that is asked for on the line of the choice is told which case it has.
            let is_asked = is_pointed(ui, top);
            self.below(Step::Case(known.key.clone()), |rows| {
                if is_asked && rows.pointed.is_none() {
                    rows.pointed = Some(rows.path.clone());
                }
                ui.named(about.label, |ui| rows.fields(ui, &known.fields, value));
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
        let Line { line, room } = line(ui, about, self.indent());
        let out = ui.named_field(about.label, |ui| {
            // First: a button in the row says what it does instead.
            if about.is_mixed {
                show_tooltip_for(ui, room, &format!("{MIXED}\n{}", more_of(about)));
            }
            let result = value(self, ui, room);
            let is_loud = !is_quiet(end) || ui.contains_pointer(line);
            let show = |end: End<'_>| {
                let tip = end.tip_for(about.label, about.count);
                end.show_with(ui, self.id, line, self.icons, tip, is_loud)
            };
            (end.is_some_and(show), result)
        });
        if let Some(was) = about.was {
            say_was(ui, self.id, was, about.label, room, about.numbers);
        }
        out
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
        let mixed = self.is_mixed(value);
        let field = AssetField {
            help: about.help,
            mark: about.mark,
            more: &more_of(about),
            indent: self.indent(),
            mixed,
            is_changed: about.is_changed,
            end,
            count: about.count,
            is_quiet_end: is_quiet(end),
            in_file: self.in_file,
            note: note_of(about),
            ..AssetField::new(self.id, about.label, types)
        };
        let list = field.field_in(ui.available_size().x);
        let list = list.translate(Vec2::new(ui.cursor().x, 0.0));
        let (clicked, new) = field.show(ui, path, self.assets, self.icons);
        if let Some(was) = about.was {
            say_was(ui, self.id, was, about.label, list, 1);
        }
        if let Some(new) = new.filter(|new| mixed || new != path) {
            self.edit(value, Some(Value::Text(new)));
        }
        clicked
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
    ) -> Option<New> {
        let id = self.id;
        let room = match (self.most_number, kind) {
            (Some(most), Kind::Int(_) | Kind::F32 | Kind::Angle(_)) => {
                let size = Vec2::new(room.width().min(most), room.height());
                Rect::from_min_size(room.min, size)
            }
            _ => room,
        };
        for value in std::iter::once(value).chain(self.others().flatten()) {
            if let Value::Raw(text) = value {
                unknown(ui, room, text);
                return None;
            }
        }
        let mixed = self.is_mixed(value);
        let new = match (kind, value) {
            (Kind::Entity { with }, value) => self.object(ui, room, with.as_deref(), value, false),
            (Kind::Optional(inner), value) => match &**inner {
                Kind::Entity { with } => self.object(ui, room, with.as_deref(), value, true),
                _ => None,
            },
            (Kind::Bool, Value::Bool(before)) => in_cell(ui, room, id, |ui, _| {
                center_checkbox(ui);
                let mut now = *before;
                let clicked = Checkbox::new(&mut now, "").mixed(mixed).show(ui).clicked;
                (now != *before || (mixed && clicked)).then_some(Value::Bool(now))
            }),
            (Kind::Int(ty), Value::Int(before)) if before.ty == *ty => {
                in_cell(ui, room, id, |ui, width| {
                    let mut now = before.value;
                    let limit =
                        |limit: Option<f64>, or: i128| limit.map_or(or, |limit| limit as i128);
                    let min = limit(about.range.min, ty.min()).max(ty.min());
                    let max = limit(about.range.max, ty.max()).min(ty.max());
                    let span = span_of(about.range);
                    let speed = speed_of(before.value as f64, about.range, 0.05);
                    let out = drag(ui, DragValue::int(&mut now, min..=max.max(min)))
                        .speed(span.map_or(speed, |span| span / f64::from(width)))
                        // One that goes below zero ranks something, and is no share of it.
                        .range_line(span.is_some() && about.range.min >= Some(0.0))
                        .unit(about.unit)
                        .width(width)
                        .mixed(mixed)
                        .show_full(ui);
                    let edited = Value::Int(Int {
                        value: now,
                        ty: *ty,
                    });
                    (now != before.value || (mixed && out.changed)).then_some(edited)
                })
            }
            (Kind::F32, Value::F32(before)) => in_cell(ui, room, id, |ui, width| {
                let unit = Unit(about.unit, about.is_whole, about.least_digits);
                number(ui, width, *before, about.range, 0.01, unit, mixed).map(Value::F32)
            }),
            (Kind::Angle(angle), Value::F32(before)) => in_cell(ui, room, id, |ui, width| {
                let radians = *angle == Angle::Radians;
                let (shown, range) = match radians {
                    true => (before.to_degrees(), in_degrees(about.range)),
                    false => (*before, about.range),
                };
                let now = number(
                    ui,
                    width,
                    shown,
                    range,
                    0.5,
                    Unit("\u{b0}", false, None),
                    mixed,
                )?;
                // Only an edit goes back: a degree has other bits than its radian.
                Some(Value::F32(match radians {
                    true => now.to_radians(),
                    false => now,
                }))
            }),
            // Half a path is no file: it goes in as a whole.
            (Kind::Asset(_), Value::Text(before)) => in_cell(ui, room, id, |ui, width| {
                let id = id.with("typed");
                let typed = ui.ctx_mut().memory.data_remove::<String>(id);
                let before = if mixed { "" } else { before };
                let mut now = typed.unwrap_or_else(|| before.to_string());
                let edit = text_field(ui, &mut now, width, mixed).show_full(ui);
                if now == *before || edit.cancelled {
                    return None;
                }
                let memory = &mut ui.ctx_mut().memory;
                if edit.focused {
                    memory.data_insert(id, now);
                    return None;
                }
                memory.took_typed = true;
                Some(Value::Text(now))
            }),
            (Kind::Text, Value::Text(before))
                if self.input.is_some() && about.input_name.is_some() =>
            {
                let (input, what) = self.input.zip(about.input_name)?;
                let field = InputNameField {
                    id: id.with("input name"),
                    rect: room,
                    what,
                    input,
                    current: before,
                    mixed,
                };
                match field.show(ui)? {
                    InputPick::Name(name) => {
                        (mixed || name != **before).then_some(Value::Text(name))
                    }
                    InputPick::OpenSettings(link) => {
                        self.requests.push(Request::OpenInputSettings(link));
                        None
                    }
                }
            }
            (Kind::Text, Value::Text(before)) => in_cell(ui, room, id, |ui, width| {
                let before = if mixed { "" } else { before };
                let mut now = before.to_string();
                text_field(ui, &mut now, width, mixed).show(ui);
                (now != *before).then_some(Value::Text(now))
            }),
            (Kind::Vector(count), value) if is_vector(value, *count) => {
                let before = numbers(value)?;
                let others: Option<Vec<_>> = self.others().map(|it| numbers(it?)).collect();
                let others = others?;
                let is_mixed = |place: usize| {
                    let same = |other: &Vec<f32>| other.get(place) == before.get(place);
                    !others.iter().all(same)
                };
                let mixed: Vec<_> = (0..*count).map(is_mixed).collect();
                return in_cell(ui, room, id, |ui, width| {
                    let mut now = before.clone();
                    let (min, max) = limits(about.range);
                    let largest = before.iter().fold(0.0f32, |most, it| most.max(it.abs()));
                    // A place far from the middle of the world is no bigger thing.
                    let speed = speed_of(largest.into(), about.range, 0.01).min(0.1);
                    let is_new = vector(ui, width, &mut now, &mixed, about.unit, |field| {
                        let field = field.speed(speed).min_decimals(1).decimals(3);
                        field.range(min..=max)
                    });
                    let own = |own: &Vec<f32>| from_numbers(&with_new(own, &now, &is_new));
                    is_new.contains(&true).then(|| New {
                        value: from_numbers(&now),
                        others: Some(others.iter().map(own).collect()),
                        turn: None,
                    })
                });
            }
            (Kind::Rotation, value) if is_vector(value, 4) => {
                let all = std::iter::once(Some(value)).chain(self.others());
                let quat = |value: Option<&Value>| {
                    let numbers = numbers(value?).filter(|numbers| numbers.len() == 4)?;
                    Some(Quat::from_slice(&numbers))
                };
                let all: Option<Vec<Quat>> = all.map(quat).collect();
                let all = all?;
                return in_cell(ui, room, id, |ui, width| rotation(ui, width, id, &all));
            }
            (Kind::Color(count @ (3 | 4)), value) if is_vector(value, *count) => {
                let all = std::iter::once(Some(value)).chain(self.others());
                let all: Option<Vec<_>> = all.map(|it| numbers(it?)).collect();
                let all = all?;
                return in_cell(ui, room, id, |ui, _| self.color(ui, about, &all));
            }
            (Kind::Array(..), Value::List(items)) => {
                let list = |value: Option<&Value>| match value {
                    Some(Value::List(list)) if list.len() == items.len() => Some(list.clone()),
                    _ => None,
                };
                let others: Option<Vec<_>> = self.others().map(list).collect();
                let others = others?;
                return in_cell(ui, room, id, |ui, width| {
                    center_checkbox(ui);
                    let start = ui.cursor();
                    let step = (width + GAP) / items.len().max(1) as f32;
                    // They belong together, also with a lot of room.
                    let step = step.min(40.0);
                    let mut now = items.clone();
                    let mut is_new = vec![false; items.len()];
                    for (place, name) in ["X", "Y", "Z", "W"].into_iter().enumerate() {
                        if let Some(Value::Bool(on)) = now.get_mut(place) {
                            let mixed = others.iter().any(|it| it[place] != items[place]);
                            ui.name_next(&name.to_lowercase());
                            ui.set_cursor(Pos2::new(start.x + place as f32 * step, start.y));
                            is_new[place] = Checkbox::new(on, name).mixed(mixed).show(ui).clicked;
                        }
                    }
                    let own = |own: &Vec<_>| Value::List(with_new(own, &now, &is_new));
                    is_new.contains(&true).then(|| New {
                        others: Some(others.iter().map(own).collect()),
                        value: Value::List(now.clone()),
                        turn: None,
                    })
                });
            }
            _ => {
                unknown(ui, room, "");
                None
            }
        };
        new.map(New::from)
    }

    /// The color of the first of `all`. The others get the parts that the user sets, and
    /// keep the rest.
    fn color(&mut self, ui: &mut Ui, about: &About<'_>, all: &[Vec<f32>]) -> Option<New> {
        let srgb = about.srgb;
        let before = all.first()?;
        let shown = screen_color(before, srgb)?;
        let mut now = shown;
        let id = format!("{:?}", self.id);
        let mixed = [0, 1, 2, 3].map(|part| {
            let is_same = |own: &Vec<f32>| own.get(part) == before.get(part);
            !all.iter().all(is_same)
        });
        let field = ColorField::new(&id, &mut now)
            .title(about.label)
            .alpha(before.len() > 3)
            .mixed(mixed)
            .swatches(self.colors.swatches)
            .eyedropper(self.colors.eye, self.colors.icon);
        let edited = field.show(ui).edited;
        if !edited.contains(&true) {
            return None;
        }
        let mut after = [now.r, now.g, now.b, now.a];
        if srgb {
            // A part that nobody touched keeps its bits.
            let shown = [shown.r, shown.g, shown.b];
            for ((after, shown), before) in after.iter_mut().zip(shown).zip(before) {
                *after = match after.to_bits() == shown.to_bits() {
                    true => *before,
                    false => linear_to_srgb(*after),
                };
            }
        }
        let mut after = all.iter().map(|own| with_new(own, &after, &edited));
        let value = from_numbers(&after.next()?);
        let others: Vec<_> = after.map(|own| from_numbers(&own)).collect();
        let is_same = others.is_empty() && value == from_numbers(before);
        (!is_same).then_some(New {
            value,
            others: Some(others),
            turn: None,
        })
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
        let mixed = self.is_mixed(value);
        let object = object.filter(|_| !mixed);
        let picking = self.eyedropper_at.as_ref() == Some(&self.path);
        self.waits_for_object |= picking;
        let style = ui.style();
        let at = Pos2::new(
            cell.max.x - ICON_BUTTON,
            cell.center().y - ICON_BUTTON * 0.5,
        );
        let eye = Rect::from_min_size(at, Vec2::splat(ICON_BUTTON));
        // The eyedropper is behind the edge of the field, as at that of an asset.
        let field = Rect::from_min_max(cell.min, Pos2::new(eye.min.x - GAP, cell.max.y));

        let (text, color, picture) = match &object {
            _ if picking => ("Click an entity", style.palette.accent_active, None),
            None if mixed => (MIXED, style.palette.text_secondary, None),
            None => ("None", style.palette.text_secondary, None),
            Some(None) => ("Not in the scene", Palette::invariant_status().error, None),
            Some(Some(it)) => (&*it.name, style.palette.text, Some(it.picture)),
        };
        // The name says more than the icon, which is in the list, too.
        let is_narrow = field.width() < 100.0;
        let picture = picture.filter(|_| !is_narrow);
        let shown = match &object {
            _ if is_narrow && picking => "Pick\u{2026}",
            Some(None) if is_narrow => "Missing",
            _ => text,
        };
        let shown = PickField {
            id,
            rect: field,
            name: "object",
            script_value: text,
            shown,
            color,
            picture,
            note: None,
            waits: picking,
        };
        let clicked = shown.show(ui);
        if clicked {
            self.requests.push(Request::StopEyedropper);
        }

        ui.name_next("pick");
        let icon = self.icons.get("eyedropper").copied();
        let pipette = icon_button(ui, icon, "Pick it in the scene");
        let pipette = pipette.toggled(picking).at(eye);
        if in_cell(ui, eye, id, |ui, _| pipette.show(ui).clicked) {
            self.requests.push(match picking {
                true => Request::StopEyedropper,
                false => Request::StartEyedropper(self.path.clone()),
            });
        }

        if !Popup::is_open(ui, id) {
            return None;
        }
        let list = PickList {
            id,
            anchor: field,
            nothing: Some("None"),
            hint: "Search entities",
            empty: "No entities yet",
            mixed,
            rows: 10,
        };
        let current = object.as_ref().and_then(Option::as_ref).map(|it| &it.key);
        let memory = &mut ui.ctx_mut().memory;
        let earlier = memory.data_get_mut::<Rc<Vec<Object>>>(id).cloned();
        let objects = match earlier.filter(|_| !clicked) {
            Some(objects) => objects,
            None => {
                let objects = Rc::new(self.objects.all(with));
                memory.data_insert(id, objects.clone());
                objects
            }
        };
        match list.show(ui, &objects, current, |_, _| {})? {
            Picked::This(object) => {
                let path = self.path.clone();
                self.requests.push(Request::SetObject(path, object));
                None
            }
            Picked::Nothing => {
                let nothing = match optional {
                    true => Value::None,
                    false => Value::Text(String::new()),
                };
                // One that somebody set to nothing can be taken away, too.
                (mixed || *value != nothing || self.only_set).then_some(nothing)
            }
        }
    }
}

/// The button that adds an item to a list. It opens the cases if the item has some.
fn new_item(ui: &mut Ui, item: &Kind) -> Option<Value> {
    ui.name_next("add");
    let cases = match item {
        Kind::Type(ty) => ty.cases(),
        _ => &[],
    };
    let button = Button::add(ui, "Add").show(ui);
    if cases.is_empty() {
        return button.clicked.then(|| item.new_value());
    }
    let list = ui.alloc_id("new item");
    if button.clicked {
        Popup::toggle(ui, list);
    }
    let mut new = None;
    let popup = Popup::new(list, button.rect, 160.0).opener(button.id);
    popup.show(ui, |ui| {
        ui.named("add", |ui| {
            for case in cases {
                if ui.menu_item(sentence(&case.key)) {
                    new = Some(case_with(case, |_| None));
                }
            }
        });
    });
    new
}

/// In place of a value that this build cannot read, with what the file says.
pub(super) fn unknown(ui: &mut Ui, room: Rect, text: &str) {
    let color = ui.style().palette.text_secondary;
    line_text(ui, room.min.x, room, room.width(), UNKNOWN, color);
    if !text.is_empty() && ui.contains_pointer(room) {
        show_tooltip_for(ui, room, text);
    }
}

/// The limits of an angle in radians as its field shows them.
fn in_degrees(range: schema::Range) -> schema::Range {
    schema::Range {
        min: range.min.map(f64::to_degrees),
        max: range.max.map(f64::to_degrees),
    }
}

fn limits(range: schema::Range) -> (f32, f32) {
    let min = range.min.map_or(f32::MIN, |min| min as f32);
    let max = range.max.map_or(f32::MAX, |max| max as f32);
    (min, max.max(min))
}

/// How much a number changes for each point that the pointer goes: a hundredth of what
/// it is, so that a small one can be set as well as a big one.
fn speed_of(value: f64, range: schema::Range, least: f64) -> f64 {
    let most = match (range.min, range.max) {
        (Some(min), Some(max)) => (max - min) / 1000.0,
        _ => 1.0,
    };
    let speed = value.abs() * 0.01;
    // Also when it is no number.
    speed.max(least).min(most.max(f64::MIN_POSITIVE))
}

/// From the lowest to the highest value, if there are both and they are not far apart: its
/// field shows where the number is between them, and a drag across it goes through them.
fn span_of(range: schema::Range) -> Option<f64> {
    let span = range.max? - range.min?;
    (span > 0.0 && span <= RANGE_SPAN).then_some(span)
}

/// A number. Returns a new one. If it is `mixed`, that can be the same.
/// The unit of a number, whether it is whole where no unit says how many digits it has, and
/// [`Rows::least_digits`].
struct Unit<'a>(&'a str, bool, Option<usize>);

/// Whether a number is an hour of the day, which has the look of a time: `09:00`.
pub(super) fn is_hour(unit: &str, range: schema::Range) -> bool {
    unit == "h" && range.max == Some(24.0)
}

fn number(
    ui: &mut Ui,
    width: f32,
    before: f32,
    range: schema::Range,
    least_speed: f64,
    Unit(unit, is_whole, least): Unit,
    mixed: bool,
) -> Option<f32> {
    let mut value = before;
    let (min, max) = limits(range);
    let span = span_of(range);
    let speed = speed_of(value.into(), range, least_speed);
    let field = drag(ui, DragValue::new(&mut value));
    let field = match (decimals_of(unit), least) {
        (Some(_), Some(least)) => field.min_decimals(least),
        (Some(_), None) => field,
        (None, _) => field.min_decimals(usize::from(!is_whole)),
    };
    let is_clock = is_hour(unit, range);
    let field = match is_clock {
        true => field.clock(),
        false => field.unit(unit),
    };
    let out = field
        .speed(span.map_or(speed, |span| span / f64::from(width)))
        .range_line(span.is_some())
        .range(min..=max)
        .width(width)
        .mixed(mixed)
        .show_full(ui);
    (value.to_bits() != before.to_bits() || (mixed && out.changed)).then_some(value)
}

fn text_field<'a>(ui: &Ui, text: &'a mut String, width: f32, mixed: bool) -> TextEdit<'a> {
    let edit = TextEdit::new(text).width(width).height(FIELD_H);
    let edit = edit.fill(ui.style().palette.input);
    edit.hint(if mixed { MIXED } else { "" })
}

fn mixed_text(ui: &mut Ui) {
    let room = Rect::from_min_size(ui.cursor(), Vec2::new(ui.available_size().x, FIELD_H));
    let dim = ui.style().palette.text_secondary;
    line_text(ui, room.min.x, room, room.width(), MIXED, dim);
}

/// The angles about the axes, of the first of `all`. One rotation has several, so those
/// that the user typed stay while the rotation is still theirs.
fn rotation(ui: &mut Ui, width: f32, id: Id, all: &[Quat]) -> Option<New> {
    /// What the fields do not show is no difference.
    const LEAST: f32 = 0.0005;
    let id = |place: usize| id.with(("angles", place));
    let memory = &mut ui.ctx_mut().memory;
    let angles = all.iter().enumerate().map(|(place, before)| {
        let typed: Option<&mut (Quat, [f32; 3])> = memory.data_get_mut(id(place));
        match typed {
            Some((of, angles)) if of == before => *angles,
            _ => quaternion_to_euler_degrees(before),
        }
    });
    let angles: Vec<_> = angles.collect();
    let mut now = *angles.first()?;
    let mixed = [0, 1, 2].map(|axis| {
        let is_same = |other: &[f32; 3]| (other[axis] - now[axis]).abs() < LEAST;
        !angles.iter().skip(1).all(is_same)
    });
    let is_new = vector(ui, width, &mut now, &mixed, "\u{b0}", |field| {
        field.speed(1.0).range(-180.0..=180.0)
    });
    if !is_new.contains(&true) {
        return None;
    }
    let turn = |(place, before): (usize, &[f32; 3])| {
        let own = with_new(before, &now, &is_new);
        let own = [own[0], own[1], own[2]];
        if own == *before {
            // The way back from angles has other bits.
            return from_numbers(&all[place].to_array());
        }
        let after = euler_degrees_to_quaternion(&own);
        ui.ctx_mut().memory.data_insert(id(place), (after, own));
        from_numbers(&after.to_array())
    };
    let mut after = angles.iter().enumerate().map(turn);
    let value = after.next()?;
    let others: Vec<_> = after.collect();
    let is_same = others.is_empty() && value == from_numbers(&all[0].to_array());
    let typed = |axis: usize| is_new[axis].then_some(now[axis]);
    (!is_same).then_some(New {
        value,
        others: Some(others),
        turn: Some([0, 1, 2].map(typed)),
    })
}

/// Three or four numbers as a colour to draw.
pub(super) fn screen_color(numbers: &[f32], srgb: bool) -> Option<Color> {
    let (rgb, alpha) = numbers.split_first_chunk::<3>()?;
    let [r, g, b] = match srgb {
        true => rgb.map(srgb_to_linear),
        false => *rgb,
    };
    Some(Color::rgba(r, g, b, alpha.first().copied().unwrap_or(1.0)))
}

fn srgb_to_linear(part: f32) -> f32 {
    match part <= 0.04045 {
        true => part / 12.92,
        false => ((part + 0.055) / 1.055).powf(2.4),
    }
}

fn linear_to_srgb(part: f32) -> f32 {
    match part <= 0.003_130_8 {
        true => part * 12.92,
        false => 1.055 * part.powf(1.0 / 2.4) - 0.055,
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

        fn all(&self, _: Option<&str>) -> Vec<Object> {
            Vec::new()
        }
    }

    fn draw(
        ctx: &mut Context,
        text: &mut TextRenderer,
        time: &mut f64,
        events: Vec<Event>,
        draw: impl FnOnce(&mut Ui),
    ) {
        *time += 1.0 / 60.0;
        let screen_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(340.0, 2000.0));
        ctx.begin_frame(RawInput {
            screen_rect,
            pixels_per_point: 1.0,
            time: *time,
            predicted_dt: 1.0 / 60.0,
            modifiers: Modifiers::empty(),
            events,
        });
        ctx.run_root(text, screen_rect, draw);
        ctx.end_frame();
    }

    /// Draws the rows of one value, and does what they ask for.
    struct Screen {
        ctx: Context,
        text: TextRenderer,
        assets: AssetBrowserPanel,
        time: f64,
        only_set: bool,
        was: Vec<Was>,
        is_playing: bool,
        ty: Arc<Type>,
        value: Value,
        /// The rows are for these, too.
        others: Vec<Value>,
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
                was: Vec::new(),
                is_playing: false,
                ty: ty.into(),
                value,
                others: Vec::new(),
                edits: Vec::new(),
            })
        }

        fn frame(&mut self, events: Vec<Event>) {
            let colors = Colors {
                swatches: &mut Vec::new(),
                eye: &mut EyedropperState::default(),
                icon: None,
            };
            let icons = HashMap::new();
            let id = Id::new("test");
            let mut rows = Rows::new(id, &icons, &mut self.assets, colors, &Nothing);
            rows.only_set = self.only_set;
            rows.was = self.was.clone();
            rows.is_playing = self.is_playing;
            let others = self.others.clone();
            rows.others = Cow::Borrowed(&others);
            draw(
                &mut self.ctx,
                &mut self.text,
                &mut self.time,
                events,
                |ui| {
                    rows.value(ui, &self.ty, &self.value);
                },
            );
            for request in rows.take() {
                if let Request::Edit(edit) = request {
                    assert_eq!(self.value.at(&edit.path), edit.before.as_ref());
                    assert!(self.value.put(&edit.path, edit.after.clone()), "{edit:?}");
                    assert_eq!(self.others.len(), edit.others.len());
                    for (other, after) in self.others.iter_mut().zip(&edit.others) {
                        assert!(other.put(&edit.path, after.clone()), "{edit:?}");
                    }
                    self.edits.push(edit);
                }
            }
        }

        fn click(&mut self, widget: &str) {
            self.press(widget, MouseButton::Primary);
        }

        fn press(&mut self, widget: &str, button: MouseButton) {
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
                button,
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
        assert!(!screen.has("Base damage/reset"));

        // An edit has the path and both values, and keeps to the limits.
        screen.fill("Base damage", "250");
        let damage = |before, after| Edit {
            path: vec![field("base_damage")],
            before: Some(Value::F32(before)),
            after: Some(Value::F32(after)),
            others: vec![],
            turn: None,
        };
        assert_eq!(screen.edits(), [damage(5.0, 100.0)]);
        screen.click("Base damage/reset");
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
        screen.click("Form/Long bow");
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
        // The button that leads back to the default is there now, too.
        screen.fill("Marks/new", "other");
        screen.click("Marks/add");
        let both = |value: &Value| matches!(value, Value::Map(map) if map.len() == 2);
        assert!(screen.value.field("marks").is_some_and(both));
        screen.click("Marks/other/remove");
        screen.click("Marks/old/remove");
        assert_eq!(screen.edits().len(), 5);

        screen.click("Limit/Not set");
        screen.fill("Limit", "3");
        assert_eq!(screen.value.field("limit"), Some(&Value::F32(3.0)));
        screen.click("Limit/remove");

        for reset in ["Price", "Turn", "Form", "Stops"] {
            screen.click(&format!("{reset}/reset"));
        }
        assert_eq!(screen.value, new);
    }

    /// While the game runs, the arrow of a row goes back to what the scene has, and not to the
    /// default.
    #[test]
    fn what_was_changed_in_the_game_goes_back_to_the_scene() {
        let ty = weapon();
        let mut value = ty.default_value();
        value.set("base_damage", Value::F32(9.0));
        value.set("limit", Value::F32(3.0));
        let Some(mut screen) = Screen::new(ty, value) else {
            return;
        };
        let was = |key, old| Was {
            path: vec![field(key)],
            old: Some(old),
        };
        screen.was = vec![
            was("base_damage", Some(Value::F32(4.0))),
            was("limit", Some(Value::F32(2.0))),
        ];
        // What it was is there without the pointer, until it is that again.
        screen.frame(vec![]);
        assert!(screen.has("Base damage/was") && !screen.has("Price/was"));
        screen.click("Base damage/reset");
        assert!(!screen.has("Base damage/was"));
        screen.click("Limit/reset");
        let damage = screen.value.field("base_damage");
        assert_eq!(damage, Some(&Value::F32(4.0)));
        assert_eq!(screen.value.field("limit"), Some(&Value::F32(2.0)));
        // It is as it was, and that is not the default. The arrow is only for what was changed in
        // this run: the way to the default is in the menu of the row until Stop.
        screen.edits();
        // The menu has both ways back, each with what it leads to.
        screen.value.set("base_damage", Value::F32(9.0));
        screen.is_playing = true;
        screen.frame(vec![]);
        screen.press("Base damage", MouseButton::Secondary);
        screen.click("context/Back to 4.0");
        assert_eq!(screen.value.field("base_damage"), Some(&Value::F32(4.0)));
        screen.frame(vec![]);
        assert!(!screen.has("Base damage/reset"));
        screen.press("Base damage", MouseButton::Secondary);
        screen.click("context/Reset to Default");
        assert_eq!(screen.value.field("base_damage"), Some(&Value::F32(5.0)));
        screen.value.set("base_damage", Value::F32(4.0));
        screen.is_playing = false;
        screen.click("Base damage/reset");
        assert_eq!(screen.value.field("base_damage"), Some(&Value::F32(5.0)));
    }

    /// Each number that was another one says so below itself.
    #[test]
    fn what_was_is_below_the_axis_that_changed() {
        let old = from_numbers(&[1.0, 2000.0, 3.0]);
        let place = Field::new("place", Kind::Vector(3), old.clone());
        let ty = Type::new("Spot", vec![place]);
        let mut value = ty.default_value();
        value.set("place", from_numbers(&[1.0, 5.0, 6.0]));
        let Some(mut screen) = Screen::new(ty, value) else {
            return;
        };
        screen.was = vec![Was {
            path: vec![field("place")],
            old: Some(Some(old)),
        }];
        screen.frame(vec![]);
        assert!(!screen.has("Place/was x"));
        for (axis, says) in [("y", "was 2,000.0"), ("z", "was 3.0")] {
            let tree = screen.ctx.ui_tree().expect("recorded");
            let find = |name: String| {
                let all: Vec<&str> = tree.widgets.iter().map(|it| &*it.path).collect();
                let found = tree.find(&name).cloned();
                found.unwrap_or_else(|_| panic!("no {name} in {all:?}"))
            };
            let (was, field) = (
                find(format!("Place/was {axis}")),
                find(format!("Place/{axis}")),
            );
            assert_eq!(was.text, says);
            assert!(was.rect.min.y >= field.rect.max.y - 3.0);
            assert!((was.rect.min.x - field.rect.min.x).abs() < 4.0, "{axis}");
        }
    }

    /// Of a value of each object, only what somebody sets is new. The rest keeps its bits.
    #[test]
    fn an_edit_of_several_leaves_the_rest_of_each() {
        let case = |key: &'static str| Case {
            key: key.into(),
            rust: "".into(),
            help: "".into(),
            fields: vec![],
        };
        let mut form = Type::new("Form", vec![]);
        form.shape = Shape::Choice(Choice {
            tag: "type".into(),
            braces: true,
            cases: vec![case("Ball"), case("Cube")],
            default: 0,
        });
        let form = Arc::new(form);
        let vector = |numbers: &[f32]| from_numbers(numbers);
        let ty = Type::new(
            "Lamp",
            vec![
                Field::new("tint", Kind::Color(4), vector(&[1.0; 4])),
                Field::new("turn", Kind::Rotation, vector(&[0.0, 0.0, 0.0, 1.0])),
                Field::new("form", Kind::Type(form.clone()), form.default_value()),
            ],
        );
        let lamp = |tint: [f32; 4], turn: Quat, form: Value| {
            let mut value = ty.default_value();
            value.set("tint", vector(&tint));
            value.set("turn", vector(&turn.to_array()));
            value.set("form", form);
            value
        };
        let future = vec![("future".into(), Value::Raw("7".into()))];
        let cube = Value::Choice("Cube".into(), future);
        let turn = Quat::from_xyzw(0.1, 0.2, 0.3, 0.9).normalize();
        let first = lamp([0.1, 0.2, 0.3, 1.0], Quat::IDENTITY, form.default_value());
        let Some(mut screen) = Screen::new(ty.clone(), first) else {
            return;
        };
        screen.others = vec![lamp([0.7, 0.8, 0.9, 0.25], turn, cube.clone())];
        let numbers = |value: &Value, field: &str| {
            numbers(value.field(field).expect("there")).expect("numbers")
        };
        let tints =
            |screen: &Screen| [&screen.value, &screen.others[0]].map(|it| numbers(it, "tint"));

        screen.click("Tint");
        assert_eq!(screen.edits(), [], "nobody set anything");
        screen.fill("Tint/a", "51");
        assert_eq!(screen.edits().len(), 1);
        assert_eq!(tints(&screen), [[0.1, 0.2, 0.3, 0.2], [0.7, 0.8, 0.9, 0.2]]);
        screen.fill("Tint/r", "200");
        let [one, two] = tints(&screen);
        assert_eq!(one[0], two[0]);
        assert_eq!([&one[1..], &two[1..]], [[0.2, 0.3, 0.2], [0.8, 0.9, 0.2]]);
        // All of the first one is an edit for the others. Six digits have no alpha.
        let [r, g, b, _] = Color::rgba(one[0], one[1], one[2], 1.0).to_srgb_u8();
        screen.fill("Tint/hex", &format!("#{r:02X}{g:02X}{b:02X}"));
        let [one, two] = tints(&screen);
        assert_eq!(one, two);
        screen.others[0].set("tint", vector(&[0.7, 0.8, 0.9, 0.25]));
        screen.fill("Tint/hex", "FF0000");
        assert_eq!(
            tints(&screen),
            [[1.0, 0.0, 0.0, 0.2], [1.0, 0.0, 0.0, 0.25]]
        );
        screen.fill("Tint/hex", "00FF00FF");
        assert_eq!(tints(&screen), [[0.0, 1.0, 0.0, 1.0]; 2]);
        // What the first one has already, typed into a part that differs.
        screen.others[0].set("tint", vector(&[0.5, 0.25, 0.75, 1.0]));
        screen.fill("Tint/g", "255");
        assert_eq!(
            tints(&screen),
            [[0.0, 1.0, 0.0, 1.0], [0.5, 1.0, 0.75, 1.0]]
        );
        screen.key(Key::Escape);

        let [x, ..] = quaternion_to_euler_degrees(&turn);
        screen.edits();
        screen.fill("Turn/x", "15");
        screen.fill("Turn/x", "0");
        assert_ne!(numbers(&screen.others[0], "turn"), turn.to_array());
        assert_ne!(x, 0.0);
        // This one is turned like that already.
        screen.others.push(lamp([0.0; 4], turn, cube.clone()));
        screen.value.set("turn", vector(&turn.to_array()));
        screen.fill("Turn/x", &x.to_string());
        assert_eq!(numbers(&screen.others[1], "turn"), turn.to_array());

        screen.click("Form");
        screen.click("Form/Cube");
        assert_eq!(
            screen.value.field("form"),
            Some(&Value::Choice("Cube".into(), vec![]))
        );
        assert_eq!(
            screen.others[1].field("form"),
            Some(&cube),
            "it was one before"
        );
    }

    #[test]
    fn a_field_that_nobody_set_shows_its_default() {
        let empty = Value::Struct(vec![]);
        let Some(mut screen) = Screen::new(weapon(), empty.clone()) else {
            return;
        };
        screen.only_set = true;
        screen.fill("Base damage", "7");
        let set = Value::Struct(vec![("base_damage".into(), Value::F32(7.0))]);
        assert_eq!(screen.value, set);
        // The default is a value like any other here.
        screen.fill("Base damage", "5");
        screen.click("Base damage/reset");
        assert_eq!(screen.value, empty);

        // A part of it needs the whole.
        screen.click("Form/Edge");
        let edge = [field("form"), Step::Case("Blade".into()), field("edge")];
        assert_eq!(screen.value.at(&edge), Some(&Value::Bool(false)));
        let length = [&edge[..2], &[field("length")]].concat();
        assert_eq!(screen.value.at(&length), Some(&Value::F32(1.0)));
    }

    /// Else a mistake in the mark leaves a text field, where one has to know the path.
    #[test]
    fn each_kind_of_asset_has_a_list_to_pick_from() {
        fn assets(kind: &Kind, all: &mut Vec<schema::Name>) {
            match kind {
                Kind::Asset(asset) => all.push(asset.clone()),
                Kind::Optional(inner)
                | Kind::List(inner)
                | Kind::Map(inner)
                | Kind::Array(inner, _) => assets(inner, all),
                Kind::Type(ty) => {
                    let of_cases = ty.cases().iter().flat_map(|case| &case.fields);
                    for field in ty.fields().iter().chain(of_cases) {
                        assets(&field.kind, all);
                    }
                }
                _ => {}
            }
        }
        let mut all = Vec::new();
        for component in ComponentRegistry::engine().iter() {
            assets(&Kind::Type(component.ty.clone()), &mut all);
        }
        // The asset browser does not know scripts.
        all.retain(|asset| asset != "claw");
        assert!(all.len() >= 6, "{all:?}");
        for asset in all {
            assert!(!AssetType::of_field(&asset).is_empty(), "{asset}");
        }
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

    fn one(key: &'static str, kind: Kind, value: Value) -> (Type, Value) {
        let default = kind.new_value();
        let ty = Type::new("One", vec![Field::new(key, kind, default)]);
        (ty, Value::Struct(vec![(key.into(), value)]))
    }

    /// Whoever makes a description while the program runs can get it wrong.
    #[test]
    fn a_value_that_does_not_fit_its_kind_stays_as_it_is() {
        let floats = |count| Value::List(vec![Value::F32(0.5); count]);
        let bools = Value::List(vec![Value::Bool(true); 5]);
        let switches = Kind::Array(Box::new(Kind::Bool), 3);
        for (kind, value) in [
            (Kind::Int(IntType::I32), int(7)),
            (Kind::Int(IntType::I32), int(u64::MAX.into())),
            (Kind::Color(3), floats(5)),
            (Kind::Color(5), floats(5)),
            (Kind::Vector(3), floats(0)),
            (Kind::Rotation, floats(3)),
            (switches, bools),
            (Kind::F32, Value::Text("a".into())),
        ] {
            let (ty, value) = one("it", kind, value);
            let Some(mut screen) = Screen::new(ty, value) else {
                return;
            };
            screen.frame(vec![]);
            assert_eq!(screen.edits(), [], "{:?}", screen.value);
        }
    }

    #[test]
    fn typed_angles_stay_until_the_rotation_is_another_one() {
        let (ty, value) = one("turn", Kind::Rotation, Kind::Rotation.new_value());
        let Some(mut screen) = Screen::new(ty, value) else {
            return;
        };
        let shown = |screen: &Screen, axis: &str| {
            let tree = screen.ctx.ui_tree().expect("recorded");
            let field = tree.find(&format!("Turn/{axis}")).expect("drawn");
            field.value.clone().expect("a number")
        };
        // As a rotation, it is 180, 60 and 180 degrees.
        screen.fill("Turn/y", "120");
        (0..30).for_each(|_| screen.frame(vec![]));
        assert_eq!(
            (&*shown(&screen, "x"), &*shown(&screen, "y")),
            ("0.0", "120.0")
        );

        // A small one is not mistaken for none.
        screen.click("Turn/reset");
        screen.fill("Turn/x", "0.5");
        screen.click("Turn/reset");
        screen.fill("Turn/y", "10");
        assert_eq!(shown(&screen, "x"), "0.0");
    }

    #[test]
    fn an_asset_goes_back_to_its_default() {
        let (mut ty, value) = one(
            "model",
            Kind::Asset("mesh".into()),
            Value::Text("a.mesh".into()),
        );
        let Shape::Struct(fields) = &mut ty.shape else {
            unreachable!("it is a struct");
        };
        fields[0].default = Value::Text("door.mesh".into());
        for only_set in [false, true] {
            let Some(mut screen) = Screen::new(ty.clone(), value.clone()) else {
                return;
            };
            screen.only_set = only_set;
            screen.click("Model/reset");
            let after = Value::Text("door.mesh".into());
            let after = (!only_set).then_some(after);
            assert_eq!(screen.value.field("model"), after.as_ref());
        }
    }

    #[test]
    fn a_case_without_its_fields_can_get_them() {
        let bare = Value::Choice("Blade".into(), vec![]);
        let value = Value::Struct(vec![("form".into(), bare)]);
        let Some(mut screen) = Screen::new(weapon(), value) else {
            return;
        };
        screen.fill("Form/Length", "3");
        let length = [field("form"), Step::Case("Blade".into()), field("length")];
        assert_eq!(screen.value.at(&length), Some(&Value::F32(3.0)));
    }

    #[test]
    fn a_case_that_nobody_knows_can_become_another() {
        let ty = weapon();
        let form = ty.fields().iter().find(|field| field.key == "form");
        let Some(Kind::Type(form)) = form.map(|form| form.kind.clone()) else {
            unreachable!("it is a choice");
        };
        // Alone, as a field, and as the item of a list.
        let list = Kind::List(Box::new(Kind::Type(form.clone())));
        let raw = Value::Raw("(type: \"Whip\")".into());
        let (field_ty, field) = one("it", Kind::Type(form.clone()), raw.clone());
        let (list_ty, items) = one("it", list, Value::List(vec![raw.clone()]));
        for (ty, value, row) in [
            (form, raw, "Type"),
            (Arc::new(field_ty), field, "It"),
            (Arc::new(list_ty), items, "It/1"),
        ] {
            let Some(mut screen) = Screen::new(ty, value) else {
                return;
            };
            screen.frame(vec![]);
            assert_eq!(screen.edits(), []);
            screen.click(row);
            screen.click(&format!("{row}/Long bow"));
            assert_eq!(screen.edits().len(), 1, "{row}");
            assert!(screen.has(&format!("{row}/Length")), "{:?}", screen.value);
        }
    }

    /// The button beside the item has the keyboard, too, if they share an id.
    #[test]
    fn a_key_for_a_field_does_not_take_out_the_item() {
        for key in ["end", "object", "new key"] {
            let part = Type::new(
                "Part",
                vec![Field::new(key, Kind::Bool, Value::Bool(false))],
            );
            let kind = Kind::Type(Arc::new(part));
            let items = Value::List(vec![kind.new_value()]);
            let (ty, value) = one("parts", Kind::List(Box::new(kind)), items);
            let Some(mut screen) = Screen::new(ty, value) else {
                return;
            };
            screen.click(&format!("Parts/1/{}", sentence(key)));
            screen.key(Key::Space);
            let on = |edit: &Edit| edit.after.clone();
            let edits: Vec<_> = screen.edits().iter().map(on).collect();
            assert_eq!(edits, [true, false].map(|on| Some(Value::Bool(on))));
        }
    }

    #[test]
    fn a_name_that_is_half_typed_goes_with_its_item() {
        let map = Kind::Map(Box::new(Kind::Bool));
        let maps = Value::List(vec![map.new_value(); 2]);
        let (ty, value) = one("maps", Kind::List(Box::new(map)), maps);
        let Some(mut screen) = Screen::new(ty, value) else {
            return;
        };
        screen.fill("Maps/1/new", "old");
        screen.click("Maps/1/remove");
        screen.click("Maps/1/add");
        let empty = |count| Value::List(vec![Value::Map(Default::default()); count]);
        assert_eq!(screen.value.field("maps"), Some(&empty(1)));
        // As long as it was before.
        screen.click("Maps/add");
        screen.click("Maps/1/add");
        assert_eq!(screen.value.field("maps"), Some(&empty(2)));

        // Another item takes nothing away.
        screen.fill("Maps/2/new", "new");
        screen.click("Maps/add");
        screen.click("Maps/2/add");
        let new = [field("maps"), Step::Index(1), Step::Key("new".into())];
        assert_eq!(screen.value.at(&new), Some(&Value::Bool(false)));
    }

    #[test]
    fn an_axis_is_dragged_right_after_another_was_typed() {
        let (ty, value) = one("it", Kind::Vector(3), Kind::Vector(3).new_value());
        let Some(mut screen) = Screen::new(ty, value) else {
            return;
        };
        screen.click("It/x");
        screen.frame(vec![Event::Text("5".into())]);
        let y = screen.ctx.widget_point("It/y").expect("drawn");
        let press = Event::PointerButton {
            pos: y,
            button: MouseButton::Primary,
            pressed: true,
            modifiers: Modifiers::empty(),
        };
        screen.frame(vec![Event::PointerMoved(y)]);
        screen.frame(vec![press]);
        for x in [10.0, 20.0] {
            screen.frame(vec![Event::PointerMoved(Pos2::new(y.x + x, y.y))]);
        }
        let now = screen.value.field("it").and_then(numbers).expect("there");
        assert!(now[0] != 0.0 && now[1] > 0.0 && now[2] == 0.0, "{now:?}");
    }

    #[test]
    fn a_changed_axis_can_have_mixed_old_values() {
        let changed = WasHere {
            words: "X 4.0".into(),
            axes: vec![(0, "4.0".into())],
            old: None,
        };
        assert_eq!(
            why_no_old(Some(&changed)),
            Some("It was not the same in all of them")
        );
        assert_eq!(why_no_old(None), Some("Not changed since Play"));
    }

    #[test]
    fn nested_fields_have_one_play_menu() {
        let item = Type::new(
            "Item",
            vec![Field::new("power", Kind::F32, Value::F32(0.0))],
        );
        let mut value = item.default_value();
        value.set("power", Value::F32(2.0));
        let item = Box::new(Kind::Type(Arc::new(item)));
        for (kind, items, path) in [
            (
                Kind::List(item.clone()),
                Value::List(vec![value.clone()]),
                "Items/1/Power",
            ),
            (
                Kind::Map(item),
                Value::Map([("a".into(), value)].into()),
                "Items/a/Power",
            ),
        ] {
            let (ty, value) = one("items", kind, items);
            let Some(mut screen) = Screen::new(ty, value) else {
                return;
            };
            screen.is_playing = true;
            screen.press(path, MouseButton::Secondary);
            let tree = screen.ctx.ui_tree().unwrap();
            let menus = tree
                .widgets
                .iter()
                .filter(|it| it.path.ends_with("context/Reset to Default"));
            assert_eq!(menus.count(), 1, "{path}");
        }
    }
}
