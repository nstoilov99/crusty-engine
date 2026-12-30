//! What a field, a component or a row holds, whatever Rust type it has.

use std::borrow::Cow;
use std::collections::BTreeMap;

use crate::kept::Step;

/// A key, borrowed when it comes from a Rust type.
pub type Name = Cow<'static, str>;

/// In the order of the description, then what it does not know.
pub type Fields = Vec<(Name, Value)>;

/// Places in a value, each with what comes there, or `None` for nothing.
pub type Changes = Vec<(Vec<Step>, Option<Value>)>;

/// A tree of plain data. Vectors, colours and rotations are lists, references and
/// paths are texts: the [`Kind`](crate::Kind) says which.
#[derive(Debug, Clone)]
pub enum Value {
    Bool(bool),
    Int(Int),
    F32(f32),
    Text(String),
    List(Vec<Value>),
    Map(BTreeMap<String, Value>),
    Struct(Fields),
    /// The case and its fields.
    Choice(Name, Fields),
    /// What may be missing, and is. What is there is not marked.
    None,
    /// The source text of what this build does not know.
    Raw(Box<str>),
}

/// A whole number of a certain width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Int {
    pub value: i128,
    pub ty: IntType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntType {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    Usize,
}

impl IntType {
    pub fn min(self) -> i128 {
        match self {
            Self::I8 => i8::MIN.into(),
            Self::I16 => i16::MIN.into(),
            Self::I32 => i32::MIN.into(),
            Self::I64 => i64::MIN.into(),
            Self::U8 | Self::U16 | Self::U32 | Self::U64 | Self::Usize => 0,
        }
    }

    pub fn max(self) -> i128 {
        match self {
            Self::I8 => i8::MAX.into(),
            Self::I16 => i16::MAX.into(),
            Self::I32 => i32::MAX.into(),
            Self::I64 => i64::MAX.into(),
            Self::U8 => u8::MAX.into(),
            Self::U16 => u16::MAX.into(),
            Self::U32 => u32::MAX.into(),
            Self::U64 => u64::MAX.into(),
            Self::Usize => usize::MAX as i128,
        }
    }

    /// `None` if the number is too big or too small for it.
    pub fn of(self, value: i128) -> Option<Int> {
        (self.min()..=self.max())
            .contains(&value)
            .then_some(Int { value, ty: self })
    }
}

/// Two numbers are equal if they have the same bits: `0.0` is not `-0.0`. Files
/// have one NaN only, so all of them are equal.
impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Int(a), Self::Int(b)) => a == b,
            (Self::F32(a), Self::F32(b)) => {
                a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
            }
            (Self::Text(a), Self::Text(b)) => a == b,
            (Self::List(a), Self::List(b)) => a == b,
            (Self::Map(a), Self::Map(b)) => a == b,
            (Self::Struct(a), Self::Struct(b)) => a == b,
            (Self::Choice(a, x), Self::Choice(b, y)) => a == b && x == y,
            (Self::None, Self::None) => true,
            (Self::Raw(a), Self::Raw(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for Value {}

impl Value {
    /// The fields of a struct or of a choice's case.
    pub fn fields(&self) -> Option<&Fields> {
        match self {
            Self::Struct(fields) | Self::Choice(_, fields) => Some(fields),
            _ => None,
        }
    }

    pub fn fields_mut(&mut self) -> Option<&mut Fields> {
        match self {
            Self::Struct(fields) | Self::Choice(_, fields) => Some(fields),
            _ => None,
        }
    }

    pub fn field(&self, key: &str) -> Option<&Value> {
        self.fields()?
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    pub fn field_mut(&mut self, key: &str) -> Option<&mut Value> {
        self.fields_mut()?
            .iter_mut()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    /// Gives it `value` as the field `key`.
    pub fn set(&mut self, key: impl Into<Name>, value: Value) {
        let key = key.into();
        if let Some(fields) = self.fields_mut() {
            match fields.iter_mut().find(|(name, _)| *name == key) {
                Some((_, old)) => *old = value,
                None => fields.push((key, value)),
            }
        }
    }

    /// What is at `path`. `None` also if the choice on the way has another case now.
    pub fn at(&self, path: &[Step]) -> Option<&Value> {
        let Some((step, path)) = path.split_first() else {
            return Some(self);
        };
        match (step, self) {
            (Step::Case(case), Self::Choice(now, _)) if now == case => self.at(path),
            (Step::Field(key), _) => self.field(key)?.at(path),
            (Step::Key(key), Self::Map(map)) => map.get(key)?.at(path),
            (Step::Index(index), Self::List(list)) => list.get(*index)?.at(path),
            _ => None,
        }
    }

    /// Puts `new` at `path`, or takes away the field or the entry that is there.
    /// Returns whether there was a place for it. Nothing can be taken away twice, which
    /// is no error. A new field comes last. An item of a list has to be there, and
    /// stays: the list itself changes when it gets longer or shorter.
    pub fn put(&mut self, path: &[Step], new: Option<Value>) -> bool {
        let Some((step, below)) = path.split_first() else {
            return match new {
                Some(new) => {
                    *self = new;
                    true
                }
                None => false,
            };
        };
        let place = match (step, &mut *self) {
            (Step::Case(case), Self::Choice(now, _)) => {
                return now == case && !below.is_empty() && self.put(below, new);
            }
            (Step::Field(key), Self::Struct(fields) | Self::Choice(_, fields)) => {
                let at = fields.iter().position(|(name, _)| name == key);
                match (at, new) {
                    (at, None) if below.is_empty() => {
                        at.map(|at| fields.remove(at));
                        return true;
                    }
                    (None, Some(new)) if below.is_empty() => {
                        fields.push((key.clone(), new));
                        return true;
                    }
                    (at, new) => (at.map(|at| &mut fields[at].1), new),
                }
            }
            (Step::Key(key), Self::Map(map)) => match new {
                None if below.is_empty() => {
                    map.remove(key);
                    return true;
                }
                Some(new) if below.is_empty() => {
                    map.insert(key.clone(), new);
                    return true;
                }
                new => (map.get_mut(key), new),
            },
            (Step::Index(index), Self::List(list)) => (list.get_mut(*index), new),
            _ => return false,
        };
        let (Some(place), new) = place else {
            return false;
        };
        place.put(below, new)
    }

    /// What to [`put`](Self::put) into this one, one after another, to make it `other`:
    /// as little as there is to say. A list is one part.
    pub fn changes_to(&self, other: &Self) -> Changes {
        let mut changes = Vec::new();
        self.add_changes(other, &mut Vec::new(), &mut changes);
        changes
    }

    fn add_changes(&self, other: &Self, at: &mut Vec<Step>, changes: &mut Changes) {
        if self == other {
            return;
        }
        match (self, other) {
            (Self::Map(old), Self::Map(new)) => {
                let gone = old.keys().filter(|key| !new.contains_key(*key));
                for key in gone.chain(new.keys()) {
                    let step = Step::Key(key.clone());
                    add_change(step, old.get(key), new.get(key), at, changes);
                }
            }
            (Self::Struct(old), Self::Struct(new)) => field_changes(old, new, at, changes),
            (Self::Choice(case, old), Self::Choice(now, new)) if case == now => {
                at.push(Step::Case(case.clone()));
                field_changes(old, new, at, changes);
                at.pop();
            }
            _ => changes.push((at.clone(), Some(other.clone()))),
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }
}

/// What to do at `step` below `at`, to have `new` there and not `old`.
fn add_change(
    step: Step,
    old: Option<&Value>,
    new: Option<&Value>,
    at: &mut Vec<Step>,
    changes: &mut Changes,
) {
    at.push(step);
    match (old, new) {
        (Some(old), Some(new)) => old.add_changes(new, at, changes),
        (None, None) => {}
        (_, new) => changes.push((at.clone(), new.cloned())),
    }
    at.pop();
}

fn field_changes(old: &Fields, new: &Fields, at: &mut Vec<Step>, changes: &mut Changes) {
    fn find<'a>(fields: &'a Fields, key: &Name) -> Option<&'a Value> {
        let field = fields.iter().find(|(name, _)| name == key);
        field.map(|(_, value)| value)
    }
    let mut add = |key: &Name, old, new| {
        add_change(Step::Field(key.clone()), old, new, at, changes);
    };
    for (key, value) in old.iter().filter(|(key, _)| find(new, key).is_none()) {
        add(key, Some(value), None);
    }
    // A field that comes is the last one then. If that is not its place, those that are
    // after it go, too, and come again behind it.
    let stay = old.iter().filter(|(key, _)| find(new, key).is_some());
    let come = new.iter().filter(|(key, _)| find(old, key).is_none());
    let mut order = stay.chain(come).zip(new);
    let in_order = order.position(|((key, _), (at, _))| key != at);
    let (in_order, others) = new.split_at(in_order.unwrap_or(new.len()));
    for (key, value) in in_order {
        add(key, find(old, key), Some(value));
    }
    for (key, _) in others {
        add(key, find(old, key), None);
    }
    for (key, value) in others {
        add(key, None, Some(value));
    }
}
