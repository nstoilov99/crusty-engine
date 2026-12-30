//! Between Rust values and [`Value`]s.

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::Arc;

use glam::{Quat, Vec2, Vec3, Vec4};
use uuid::Uuid;

use crate::describe::{Kind, Type};
use crate::kept::{Kept, Step};
use crate::value::{Fields, IntType, Name, Value};

/// What a field can be.
pub trait Data: Sized {
    fn kind() -> Kind;

    fn to_value(&self) -> Value;

    /// `None` if this type cannot hold the value; what `kept` got then counts for
    /// nothing. Parts of it that do not fit are noted in `kept`, and something else
    /// stands in for them.
    fn from_value(value: &Value, kept: &mut Kept) -> Option<Self>;
}

/// A type with a description, from `#[derive(Schema)]`.
///
/// # Safety
/// `offsets` has one for each field of the description, and at that place in a
/// `Self` is a value of the type whose id the field's `type_id` is: compiled
/// scripts read and write there. (`rust_type` is a name for display and for
/// written code; two types can have one.)
pub unsafe trait Schema: Data {
    fn describe() -> &'static Arc<Type>;

    /// Where each field is in this build, in the order of the description. Empty
    /// for a choice.
    fn offsets() -> &'static [usize];

    /// Exchanges with `other` the fields that no [`Value`] has: those marked
    /// `transient` and `skip`. So one that was made from an edited value goes on
    /// where the old one was.
    fn swap_state(&mut self, other: &mut Self);

    /// What the `transient` fields have now, to look at. No [`Value`] of the component
    /// has them.
    fn live(&self) -> Fields;
}

/// Collects types that can be components.
pub trait Components {
    fn add<T: Schema + Send + Sync + 'static>(&mut self);
}

impl Data for bool {
    fn kind() -> Kind {
        Kind::Bool
    }

    fn to_value(&self) -> Value {
        Value::Bool(*self)
    }

    fn from_value(value: &Value, _: &mut Kept) -> Option<Self> {
        match value {
            Value::Bool(value) => Some(*value),
            _ => None,
        }
    }
}

/// What can be less than another one.
///
/// ```compile_fail
/// #[derive(Default, schema::Schema)]
/// struct Names {
///     #[schema(at_most = "last")]
///     first: String,
///     last: String,
/// }
/// ```
///
/// ```compile_fail
/// #[derive(Default, schema::Schema)]
/// struct Ends {
///     #[schema(at_most = "high")]
///     low: f32,
///     high: i32,
/// }
/// ```
///
/// ```
/// type Distance = f32;
///
/// #[derive(Default, schema::Schema)]
/// struct Ends {
///     #[schema(at_most = "high")]
///     low: Distance,
///     high: f32,
/// }
/// ```
pub trait Number: Data {}

/// Does not compile for others. For the derive macro.
pub fn both_numbers<T: Number>(_: PhantomData<T>, _: PhantomData<T>) {}

impl Number for f32 {}

macro_rules! whole_numbers {
    ($($rust:ty: $ty:ident),*) => {$(
        impl Number for $rust {}

        impl Data for $rust {
            fn kind() -> Kind {
                Kind::Int(IntType::$ty)
            }

            fn to_value(&self) -> Value {
                Value::Int(crate::value::Int { value: *self as i128, ty: IntType::$ty })
            }

            fn from_value(value: &Value, _: &mut Kept) -> Option<Self> {
                match value {
                    Value::Int(int) => int.value.try_into().ok(),
                    _ => None,
                }
            }
        }
    )*};
}

whole_numbers!(i8: I8, i16: I16, i32: I32, i64: I64, u8: U8, u16: U16, u32: U32, u64: U64, usize: Usize);

impl Data for f32 {
    fn kind() -> Kind {
        Kind::F32
    }

    fn to_value(&self) -> Value {
        Value::F32(*self)
    }

    fn from_value(value: &Value, _: &mut Kept) -> Option<Self> {
        match value {
            Value::F32(value) => Some(*value),
            _ => None,
        }
    }
}

impl Data for String {
    fn kind() -> Kind {
        Kind::Text
    }

    fn to_value(&self) -> Value {
        Value::Text(self.clone())
    }

    fn from_value(value: &Value, _: &mut Kept) -> Option<Self> {
        value.as_text().map(String::from)
    }
}

/// An entity. An id that is written wrong does not fit. One in capitals is written
/// in small letters again.
impl Data for Uuid {
    fn kind() -> Kind {
        Kind::Entity { with: None }
    }

    fn to_value(&self) -> Value {
        Value::Text(self.to_string())
    }

    fn from_value(value: &Value, _: &mut Kept) -> Option<Self> {
        Uuid::parse_str(value.as_text()?).ok()
    }
}

macro_rules! vectors {
    ($($rust:ty: $length:literal $kind:expr),*) => {$(
        impl Data for $rust {
            fn kind() -> Kind {
                $kind
            }

            fn to_value(&self) -> Value {
                Value::List(self.to_array().map(Value::F32).into())
            }

            fn from_value(value: &Value, kept: &mut Kept) -> Option<Self> {
                <[f32; $length]>::from_value(value, kept).map(Self::from_array)
            }
        }
    )*};
}

vectors!(
    Vec2: 2 Kind::Vector(2),
    Vec3: 3 Kind::Vector(3),
    Vec4: 4 Kind::Vector(4),
    Quat: 4 Kind::Rotation
);

impl<T: Data, const N: usize> Data for [T; N] {
    fn kind() -> Kind {
        match T::kind() {
            Kind::F32 => Kind::Vector(N),
            kind => Kind::Array(kind.into(), N),
        }
    }

    fn to_value(&self) -> Value {
        Value::List(self.iter().map(T::to_value).collect())
    }

    /// One item that does not fit is all of it.
    fn from_value(value: &Value, kept: &mut Kept) -> Option<Self> {
        let Value::List(items) = value else {
            return None;
        };
        let before = kept.count();
        let items = items.iter().map(|item| T::from_value(item, kept));
        let read = items
            .collect::<Option<Vec<T>>>()
            .and_then(|items| items.try_into().ok());
        if read.is_none() || kept.count() > before {
            kept.forget_since(before);
            return None;
        }
        read
    }
}

impl<T: Data> Data for Option<T> {
    fn kind() -> Kind {
        let kind = T::kind();
        // Neither a file nor a `Value` can tell `None` and `Some(None)` apart.
        assert!(!matches!(kind, Kind::Optional(_)), "an Option in an Option");
        Kind::Optional(kind.into())
    }

    fn to_value(&self) -> Value {
        self.as_ref().map_or(Value::None, T::to_value)
    }

    fn from_value(value: &Value, kept: &mut Kept) -> Option<Self> {
        match value {
            Value::None => Some(None),
            value => T::from_value(value, kept).map(Some),
        }
    }
}

impl<T: Data> Data for Vec<T> {
    fn kind() -> Kind {
        Kind::List(T::kind().into())
    }

    fn to_value(&self) -> Value {
        Value::List(self.iter().map(T::to_value).collect())
    }

    fn from_value(value: &Value, kept: &mut Kept) -> Option<Self> {
        let Value::List(items) = value else {
            return None;
        };
        let mut read = Vec::with_capacity(items.len());
        let mut unknown = Vec::new();
        for (place, item) in items.iter().enumerate() {
            let step = Step::Index(read.len());
            match read_below(step, item, kept) {
                Some(item) => read.push(item),
                None => match T::kind().empty().map(|v| (T::from_value(&v, kept), v)) {
                    // The place of a material says to which part of a mesh it
                    // belongs.
                    Some((Some(empty), instead)) => {
                        kept.keep(Step::Index(read.len()), item, Some(instead));
                        read.push(empty);
                    }
                    _ => unknown.push((place, item)),
                },
            }
        }
        // They go back after the parts of the others, whose places are those here.
        for (place, item) in unknown {
            kept.keep(Step::Index(place), item, None);
        }
        Some(read)
    }
}

impl<T: Data> Data for BTreeMap<String, T> {
    fn kind() -> Kind {
        Kind::Map(T::kind().into())
    }

    fn to_value(&self) -> Value {
        Value::Map(
            self.iter()
                .map(|(key, value)| (key.clone(), value.to_value()))
                .collect(),
        )
    }

    fn from_value(value: &Value, kept: &mut Kept) -> Option<Self> {
        let Value::Map(map) = value else {
            return None;
        };
        let mut read = BTreeMap::new();
        for (key, value) in map {
            match read_below(Step::Key(key.clone()), value, kept) {
                Some(value) => {
                    read.insert(key.clone(), value);
                }
                None => kept.keep(Step::Key(key.clone()), value, None),
            }
        }
        Some(read)
    }
}

/// Without the parts of one that does not fit.
fn read_below<T: Data>(step: Step, value: &Value, kept: &mut Kept) -> Option<T> {
    let before = kept.count();
    let read = kept.below(step, |kept| T::from_value(value, kept));
    if read.is_none() {
        kept.forget_since(before);
    }
    read
}

/// The field `key` of a struct, for the derive macro. `missing` makes what it is
/// if the value has none, or one that does not fit.
pub fn take<T: Data>(
    fields: &Fields,
    key: &'static str,
    kept: &mut Kept,
    missing: impl FnOnce() -> T,
) -> T {
    let step = || Step::Field(Name::Borrowed(key));
    let Some((_, value)) = fields.iter().find(|(name, _)| name == key) else {
        return missing();
    };
    read_below(step(), value, kept).unwrap_or_else(|| {
        let instead = missing();
        kept.keep(step(), value, Some(instead.to_value()));
        instead
    })
}

/// As [`take`], for a field without which the whole value makes no sense: `None` if
/// it is missing or does not fit.
pub fn take_needed<T: Data>(fields: &Fields, key: &'static str, kept: &mut Kept) -> Option<T> {
    let (_, value) = fields.iter().find(|(name, _)| name == key)?;
    read_below(Step::Field(Name::Borrowed(key)), value, kept)
}

/// Notes the fields that are none of `known`, for the derive macro.
pub fn keep_unknown(fields: &Fields, known: &[&str], kept: &mut Kept) {
    for (key, value) in fields {
        if !known.contains(&&**key) {
            kept.keep(Step::Field(key.clone()), value, None);
        }
    }
}
