//! What a type looks like: its fields, their kinds and what they mean when they
//! are missing. Made by the derive macro, or by hand while the program runs.

use std::any::TypeId;
use std::borrow::Cow;
use std::sync::Arc;

use crate::kept::Step;
use crate::node::{Is, Node};
use crate::value::{Fields, IntType, Name, Value};
use crate::write::Writer;

/// The description of a struct or a choice.
#[derive(Debug, Clone, PartialEq)]
// Two descriptions of one type are the same `Arc`; nobody compares others.
#[allow(unpredictable_function_pointer_comparisons)]
pub struct Type {
    /// Never changes: files name it.
    pub key: Name,
    /// Its path in Rust, for code that is written by a program. Empty for a type
    /// that Rust does not have.
    pub rust: Name,
    pub help: Name,
    /// Where a list of all types has it: `Physics`.
    pub group: Name,
    pub shape: Shape,
    /// Keys of older files that mean nothing now.
    pub gone: Vec<Name>,
    /// Turns any other older form into the one that is described.
    pub upgrade: Option<fn(&mut Node)>,
    /// Marks for a tool outside this crate, which gives them their meaning (ADR
    /// 0008, decision 1).
    pub flags: Vec<Name>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Struct(Vec<Field>),
    Choice(Choice),
}

/// One of several cases, each with its own fields.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// The key under which a file has the case. One without fields is a text only.
    pub tag: Name,
    /// Whether a file has a case with fields in curly brackets.
    pub braces: bool,
    pub cases: Vec<Case>,
    /// The place of the case that a new one has.
    pub default: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    pub key: Name,
    pub rust: Name,
    pub help: Name,
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    /// Never changes: files name it.
    pub key: Name,
    /// Keys that it had before.
    pub was: Vec<Name>,
    /// Its name in Rust, for code that is written by a program.
    pub rust: Name,
    /// Its type in Rust as `std::any::type_name` has it: for code that is written
    /// by a program and for display. Two types can have one name.
    pub rust_type: Name,
    /// The type at its offset in this build; `None` for one that Rust does not have.
    pub type_id: Option<TypeId>,
    pub help: Name,
    pub kind: Kind,
    /// What it is in a new one.
    pub default: Value,
    /// What a file means that leaves it out, if that is something else.
    pub missing: Option<Value>,
    pub unit: Name,
    pub range: Range,
    /// Another number of the same type that this one is never above.
    pub at_most: Option<Name>,
    /// What people read in place of the key, if that does not say it.
    pub label: Name,
    pub group: Name,
    /// Whether the whole value makes no sense without it. Then a value that has none
    /// is not given one, and does not fit.
    pub needed: bool,
    /// Whether a file leaves it out while it is what that means anyway.
    pub omit: bool,
    /// Whether it is runtime state, which no file and no [`Value`] has.
    pub transient: bool,
    /// As those of a [`Type`].
    pub flags: Vec<Name>,
}

/// Limits for an edit. Reading does not apply them, but a table is refused that has a
/// number outside of them.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Range {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Bool,
    Int(IntType),
    F32,
    Text,
    /// So many numbers.
    Vector(usize),
    /// Red, green and blue from 0 to 1, or more for light. With 4, opacity too.
    Color(usize),
    /// A quaternion: x, y, z, w.
    Rotation,
    Angle(Angle),
    /// The path of a file in the content folder, and what kind of file: `mesh`.
    Asset(Name),
    /// Another entity by its id, and the component that it must have.
    Entity {
        with: Option<Name>,
    },
    /// It may be missing. Not twice around the same.
    Optional(Box<Kind>),
    List(Box<Kind>),
    /// A list that is always this long.
    Array(Box<Kind>, usize),
    /// Values by name.
    Map(Box<Kind>),
    /// A struct, or a choice whose cases have fields.
    Type(Arc<Type>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Angle {
    Degrees,
    Radians,
}

impl Field {
    /// One that no Rust type has.
    pub fn new(key: impl Into<Name>, kind: Kind, default: Value) -> Self {
        Self {
            key: key.into(),
            was: Vec::new(),
            rust: "".into(),
            rust_type: "".into(),
            type_id: None,
            help: "".into(),
            kind,
            default,
            missing: None,
            unit: "".into(),
            range: Range::default(),
            at_most: None,
            label: "".into(),
            group: "".into(),
            needed: false,
            omit: false,
            transient: false,
            flags: Vec::new(),
        }
    }

    /// What a file means that does not have it.
    pub fn when_missing(&self) -> &Value {
        self.missing.as_ref().unwrap_or(&self.default)
    }

    pub fn is_called(&self, key: &str) -> bool {
        self.key == key || self.was.iter().any(|was| was == key)
    }

    /// One that has no effect yet: the editor does not show it.
    pub fn is_flagged_hidden(&self) -> bool {
        self.flags.iter().any(|flag| flag == "hidden")
    }
}

impl Type {
    /// A struct that no Rust type has.
    pub fn new(key: impl Into<Name>, fields: Vec<Field>) -> Self {
        Self {
            key: key.into(),
            rust: "".into(),
            help: "".into(),
            group: "".into(),
            shape: Shape::Struct(fields),
            gone: Vec::new(),
            upgrade: None,
            flags: Vec::new(),
        }
    }

    /// Those of a struct.
    pub fn fields(&self) -> &[Field] {
        match &self.shape {
            Shape::Struct(fields) => fields,
            Shape::Choice(_) => &[],
        }
    }

    /// Those of a choice.
    pub fn cases(&self) -> &[Case] {
        match &self.shape {
            Shape::Struct(_) => &[],
            Shape::Choice(choice) => &choice.cases,
        }
    }

    pub fn case(&self, key: &str) -> Option<&Case> {
        self.cases().iter().find(|case| case.key == key)
    }

    /// Reads a struct. `tag` is a key that belongs to whoever holds it: the type
    /// of a component.
    pub fn read(&self, node: &Node, tag: &str) -> Value {
        let mut newer;
        let node = match self.upgrade {
            Some(upgrade) => {
                newer = node.clone();
                upgrade(&mut newer);
                &newer
            }
            None => node,
        };
        match &self.shape {
            Shape::Struct(fields) => match &node.is {
                Is::Fields { fields: found, .. } => {
                    Value::Struct(read_fields(fields, found, &self.gone, tag))
                }
                // `()`
                Is::Items { items, .. } if items.is_empty() => {
                    Value::Struct(read_fields(fields, &[], &self.gone, tag))
                }
                _ => raw(node),
            },
            Shape::Choice(choice) => {
                let empty = &[][..];
                let (case, found) = match &node.is {
                    Is::Text(case) => (&**case, empty),
                    Is::Name(case) => (*case, empty),
                    Is::Items {
                        name: Some(case),
                        items,
                    } if items.is_empty() => (*case, empty),
                    Is::Fields { name, fields } => {
                        let tagged = node.field(&choice.tag).and_then(Node::as_text);
                        match tagged.or(*name) {
                            Some(case) => (case, &fields[..]),
                            None => return raw(node),
                        }
                    }
                    _ => return raw(node),
                };
                match self.case(case) {
                    Some(case) => {
                        let fields = read_fields(&case.fields, found, &self.gone, &choice.tag);
                        Value::Choice(case.key.clone(), fields)
                    }
                    None => raw(node),
                }
            }
        }
    }
}

/// Whether a file can have `text` where a value goes, and stays whole.
fn is_one_value(text: &str) -> bool {
    Node::parse(text).is_ok_and(|node| node.text == text)
}

/// Whether `value` can be where nobody knows what belongs there.
fn is_kept(value: &Value) -> bool {
    matches!(value, Value::Raw(text) if is_one_value(text))
}

/// The source text of `node`, as of what this build does not know.
pub fn raw(node: &Node) -> Value {
    match &node.is {
        // From an `upgrade`, so it is nowhere in the file.
        Is::Text(text) if node.text.is_empty() => {
            let mut writer = Writer::new();
            writer.text(text);
            Value::Raw(writer.finish().into())
        }
        _ => Value::Raw(node.text.into()),
    }
}

fn read_fields(known: &[Field], found: &[(Cow<str>, Node)], gone: &[Name], tag: &str) -> Fields {
    let mut fields = Fields::with_capacity(known.len());
    let mut used = vec![false; found.len()];
    for field in known.iter().filter(|field| !field.transient) {
        let named = |key: &str| found.iter().position(|(name, _)| name == key);
        let by_old_name = || field.was.iter().find_map(|was| named(was));
        let value = match named(&field.key).or_else(by_old_name) {
            Some(at) => {
                used[at] = true;
                field.kind.read(&found[at].1)
            }
            None if field.needed => continue,
            None => field.when_missing().clone(),
        };
        fields.push((field.key.clone(), value));
    }
    // Also one under a former key beside the current one: nobody read it.
    for ((key, node), used) in found.iter().zip(used) {
        let is_tag = !tag.is_empty() && key == tag;
        if !used && !is_tag && !gone.iter().any(|gone| gone == key) {
            fields.push((key.to_string().into(), raw(node)));
        }
    }
    fields
}

impl Kind {
    /// What stands in for an item of a list that nobody knows, so that the others
    /// keep their places. `None` if such an item is left out instead.
    pub(crate) fn empty(&self) -> Option<Value> {
        let zeros = |length: usize| Value::List(vec![Value::F32(0.0); length]);
        Some(match self {
            Self::Bool => Value::Bool(false),
            Self::Int(ty) => Value::Int(ty.of(0)?),
            Self::F32 | Self::Angle(_) => Value::F32(0.0),
            Self::Text | Self::Asset(_) | Self::Entity { .. } => Value::Text(String::new()),
            Self::Vector(length) | Self::Color(length) => zeros(*length),
            Self::Optional(_) => Value::None,
            Self::List(_) => Value::List(Vec::new()),
            Self::Map(_) => Value::Map(Default::default()),
            Self::Rotation | Self::Array(..) | Self::Type(_) => return None,
        })
    }

    /// The value of a new one, such as one that is added to a list.
    pub fn new_value(&self) -> Value {
        match self {
            Self::Type(ty) => ty.default_value(),
            Self::Array(kind, length) => Value::List(vec![kind.new_value(); *length]),
            Self::Rotation => Value::List([0.0, 0.0, 0.0, 1.0].map(Value::F32).into()),
            kind => kind.empty().unwrap_or(Value::None),
        }
    }

    /// Whether `value` is one of this kind, so that it can be written. The text of what
    /// nobody knows can be anywhere in it, if it is one value.
    pub fn is_of(&self, value: &Value) -> bool {
        let all = |items: &[Value], kind: &Kind| items.iter().all(|item| kind.is_of(item));
        match (self, value) {
            (_, Value::Raw(text)) => is_one_value(text),
            (Self::Optional(kind), value) => *value == Value::None || kind.is_of(value),
            (Self::Bool, Value::Bool(_)) | (Self::F32 | Self::Angle(_), Value::F32(_)) => true,
            (Self::Int(ty), Value::Int(int)) => ty.of(int.value).as_ref() == Some(int),
            (Self::Text | Self::Asset(_) | Self::Entity { .. }, Value::Text(_)) => true,
            (Self::Vector(length) | Self::Color(length), Value::List(items)) => {
                items.len() == *length && all(items, &Self::F32)
            }
            (Self::Rotation, Value::List(items)) => items.len() == 4 && all(items, &Self::F32),
            (Self::Array(kind, length), Value::List(items)) => {
                items.len() == *length && all(items, kind)
            }
            (Self::List(kind), Value::List(items)) => all(items, kind),
            (Self::Map(kind), Value::Map(map)) => map.values().all(|item| kind.is_of(item)),
            (Self::Type(ty), value) => ty.is_of(value),
            _ => false,
        }
    }

    /// What `node` says, or its text where it says something else.
    pub fn read(&self, node: &Node) -> Value {
        let read = match self {
            Self::Optional(_) if matches!(node.is, Is::Name("None")) => Some(Value::None),
            Self::Optional(kind) => kind.read_known(node.unwrapped()),
            kind => kind.read_known(node.unwrapped()),
        };
        read.unwrap_or_else(|| raw(node))
    }

    fn read_known(&self, node: &Node) -> Option<Value> {
        let items = |length: Option<usize>| match &node.is {
            Is::Items { name: None, items } if length.is_none_or(|n| n == items.len()) => {
                Some(items)
            }
            _ => None,
        };
        let numbers = |length| {
            let numbers = items(Some(length))?
                .iter()
                .map(|n| n.as_f32().map(Value::F32));
            Some(Value::List(numbers.collect::<Option<_>>()?))
        };
        let read_all = |kind: &Kind, items: &[Node]| {
            Value::List(items.iter().map(|item| kind.read(item)).collect())
        };
        match self {
            Self::Bool => node.as_bool().map(Value::Bool),
            Self::Int(ty) => ty.of(node.as_int()?).map(Value::Int),
            Self::F32 | Self::Angle(_) => node.as_f32().map(Value::F32),
            Self::Text | Self::Asset(_) | Self::Entity { .. } => {
                node.as_text().map(|text| Value::Text(text.into()))
            }
            Self::Vector(length) | Self::Color(length) => numbers(*length),
            Self::Rotation => numbers(4),
            // Not in another one.
            Self::Optional(_) => None,
            Self::List(kind) => Some(read_all(kind, items(None)?)),
            Self::Array(kind, length) => Some(read_all(kind, items(Some(*length))?)),
            Self::Map(kind) => match &node.is {
                Is::Fields { name: None, fields } => {
                    let read =
                        |(key, node): &(Cow<str>, Node)| (String::from(&**key), kind.read(node));
                    Some(Value::Map(fields.iter().map(read).collect()))
                }
                _ => None,
            },
            Self::Type(ty) => match ty.read(node, "") {
                Value::Raw(_) => None,
                value => Some(value),
            },
        }
    }

    /// Calls `each` with every reference to an entity in `value`.
    pub fn entities(&self, value: &mut Value, each: &mut dyn FnMut(&mut String)) {
        match (self, value) {
            (Self::Entity { .. }, Value::Text(id)) => each(id),
            (Self::Optional(kind), value) => kind.entities(value, each),
            (Self::List(kind) | Self::Array(kind, _), Value::List(items)) => {
                items.iter_mut().for_each(|item| kind.entities(item, each));
            }
            (Self::Map(kind), Value::Map(map)) => {
                map.values_mut()
                    .for_each(|value| kind.entities(value, each));
            }
            (Self::Type(ty), value) => ty.entities(value, each),
            _ => {}
        }
    }

    /// The same with another kind where a single value is: the text of a list of
    /// optional texts.
    fn with_leaf(self, leaf: &dyn Fn(Kind) -> Kind) -> Kind {
        match self {
            Self::Optional(kind) => Self::Optional(kind.with_leaf(leaf).into()),
            Self::List(kind) => Self::List(kind.with_leaf(leaf).into()),
            Self::Array(kind, length) => Self::Array(kind.with_leaf(leaf).into(), length),
            Self::Map(kind) => Self::Map(kind.with_leaf(leaf).into()),
            kind => leaf(kind),
        }
    }
}

/// For the marks of the derive macro. One that does not fit the Rust type is a
/// mistake in the program, which the first look at the description finds.
impl Kind {
    pub fn into_color(self) -> Kind {
        self.with_leaf(&|kind| match kind {
            Self::Vector(length @ (3 | 4)) => Self::Color(length),
            kind => panic!("no colour: {kind:?}"),
        })
    }

    pub fn into_degrees(self) -> Kind {
        self.into_angle(Angle::Degrees)
    }

    pub fn into_radians(self) -> Kind {
        self.into_angle(Angle::Radians)
    }

    fn into_angle(self, angle: Angle) -> Kind {
        self.with_leaf(&|kind| match kind {
            Self::F32 => Self::Angle(angle),
            kind => panic!("no angle: {kind:?}"),
        })
    }

    pub fn into_asset(self, asset: &'static str) -> Kind {
        self.with_leaf(&|kind| match kind {
            Self::Text => Self::Asset(asset.into()),
            kind => panic!("no path of a file: {kind:?}"),
        })
    }

    pub fn into_entity(self, with: Option<&'static str>) -> Kind {
        self.with_leaf(&|kind| match kind {
            Self::Text | Self::Entity { .. } => Self::Entity {
                with: with.map(Name::from),
            },
            kind => panic!("no id of an entity: {kind:?}"),
        })
    }
}

impl Type {
    /// See [`Kind::is_of`].
    pub fn is_of(&self, value: &Value) -> bool {
        let (known, tag, fields) = match (&self.shape, value) {
            (Shape::Struct(known), Value::Struct(fields)) => (known, None, fields),
            (Shape::Choice(choice), Value::Choice(case, fields)) => match self.case(case) {
                Some(case) => (&case.fields, Some(&choice.tag), fields),
                None => return false,
            },
            (_, value) => return is_kept(value),
        };
        fields.iter().enumerate().all(|(place, (key, value))| {
            // A file has each key once.
            if Some(key) == tag || fields[..place].iter().any(|(other, _)| other == key) {
                return false;
            }
            let field = known.iter().find(|field| field.key == *key);
            field.map_or_else(|| is_kept(value), |it| it.kind.is_of(value))
        })
    }

    /// The fields of what is at `path` in a value of this type: those of a struct, or
    /// of the case that the path ends with.
    pub fn fields_at(&self, path: &[Step]) -> &[Field] {
        fn type_in(kind: &Kind) -> Option<&Type> {
            match kind {
                Kind::Type(ty) => Some(ty),
                Kind::Optional(kind) => type_in(kind),
                Kind::List(kind) | Kind::Array(kind, _) | Kind::Map(kind) => type_in(kind),
                _ => None,
            }
        }
        let mut fields = self.fields();
        let mut ty = Some(self);
        for step in path {
            match step {
                Step::Field(key) => {
                    let field = fields.iter().find(|field| field.key == *key);
                    ty = field.and_then(|field| type_in(&field.kind));
                    fields = ty.map_or(&[], Type::fields);
                }
                Step::Case(key) => {
                    let case = ty.and_then(|ty| ty.case(key));
                    fields = case.map_or(&[], |case| &case.fields);
                }
                Step::Key(_) | Step::Index(_) => {}
            }
        }
        fields
    }

    /// The kind of what is at `path` in a value of this type. `None` for the type itself,
    /// and for what it does not know.
    pub fn kind_at(&self, path: &[Step]) -> Option<&Kind> {
        let (last, above) = path.split_last()?;
        match last {
            Step::Field(key) => {
                let mut fields = self.fields_at(above).iter();
                fields.find(|field| field.key == *key).map(|it| &it.kind)
            }
            Step::Case(_) => self.kind_at(above),
            Step::Key(_) | Step::Index(_) => {
                let mut kind = self.kind_at(above)?;
                if let Kind::Optional(inner) = kind {
                    kind = inner;
                }
                match kind {
                    Kind::Map(item) | Kind::List(item) | Kind::Array(item, _) => Some(item),
                    _ => None,
                }
            }
        }
    }

    /// Has the fields in `path` be called as they are today, as [`read`](Self::read) does
    /// with those of a value.
    pub fn update(&self, path: &mut [Step]) {
        for at in 0..path.len() {
            let (above, rest) = path.split_at_mut(at);
            if let Step::Field(key) = &mut rest[0] {
                let mut fields = self.fields_at(above).iter();
                if let Some(field) = fields.find(|field| field.is_called(key)) {
                    *key = field.key.clone();
                }
            }
        }
    }

    /// Calls `each` with every reference to an entity in `value`.
    pub fn entities(&self, value: &mut Value, each: &mut dyn FnMut(&mut String)) {
        let known = match (&self.shape, &*value) {
            (Shape::Struct(fields), _) => fields,
            (Shape::Choice(_), Value::Choice(case, _)) => match self.case(case) {
                Some(case) => &case.fields,
                None => return,
            },
            _ => return,
        };
        for field in known {
            if let Some(value) = value.field_mut(&field.key) {
                field.kind.entities(value, each);
            }
        }
    }

    /// The value of a new one.
    pub fn default_value(&self) -> Value {
        let new = |fields: &[Field]| {
            let saved = fields.iter().filter(|field| !field.transient);
            saved
                .map(|field| (field.key.clone(), field.default.clone()))
                .collect()
        };
        match &self.shape {
            Shape::Struct(fields) => Value::Struct(new(fields)),
            Shape::Choice(choice) => match choice.cases.get(choice.default) {
                Some(case) => Value::Choice(case.key.clone(), new(&case.fields)),
                None => Value::None,
            },
        }
    }
}
