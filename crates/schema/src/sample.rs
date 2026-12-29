//! Values for tests: every kind and every case, not only the usual ones.

use std::sync::Arc;

use crate::describe::{Field, Kind, Shape, Type};
use crate::value::{Fields, Int, Value};

/// The same numbers for the same seed, on every machine.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// SplitMix64.
    fn roll(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, end: usize) -> usize {
        (self.roll() % end as u64) as usize
    }

    /// Any finite one, among them the smallest, the biggest and `-0.0`.
    fn f32(&mut self) -> f32 {
        let known = [
            0.0,
            -0.0,
            1.0,
            -1.5,
            f32::MAX,
            f32::MIN_POSITIVE,
            0.1,
            1e-45,
        ];
        match self.below(2) {
            0 => known[self.below(known.len())],
            _ => Some(f32::from_bits(self.roll() as u32))
                .filter(|f| f.is_finite())
                .unwrap_or(2.5),
        }
    }

    fn text(&mut self) -> String {
        let parts = [
            "a", "\"", "\\", "\n", "é", "🦀", "//", "\u{0}", " ", "'", "\u{301}",
        ];
        (0..self.below(6))
            .map(|_| parts[self.below(parts.len())])
            .collect()
    }

    /// One in the form that files have: with `/`, and without `..`.
    fn path(&mut self) -> String {
        let parts = ["a", "Ä b", "c.d", "\"e\""];
        let folders = (0..self.below(3)).map(|_| parts[self.below(parts.len())]);
        folders.collect::<Vec<_>>().join("/")
    }

    pub fn value(&mut self, kind: &Kind) -> Value {
        let numbers =
            |dice: &mut Self, n| Value::List((0..n).map(|_| Value::F32(dice.f32())).collect());
        match kind {
            Kind::Bool => Value::Bool(self.below(2) == 1),
            Kind::Int(ty) => {
                let any = ty.min() + self.roll() as i128 % (ty.max() - ty.min() + 1);
                let value = [ty.min(), ty.max(), any][self.below(3)];
                Value::Int(Int { value, ty: *ty })
            }
            Kind::F32 | Kind::Angle(_) => Value::F32(self.f32()),
            Kind::Text => Value::Text(self.text()),
            Kind::Asset(_) => Value::Text(self.path()),
            Kind::Entity { .. } => {
                let id = uuid::Uuid::from_u64_pair(self.roll(), self.roll());
                Value::Text(id.to_string())
            }
            Kind::Vector(n) | Kind::Color(n) => numbers(self, *n),
            Kind::Rotation => numbers(self, 4),
            Kind::Optional(kind) => match self.below(3) {
                0 => Value::None,
                _ => self.value(kind),
            },
            Kind::List(kind) => {
                let length = self.below(4);
                Value::List((0..length).map(|_| self.value(kind)).collect())
            }
            Kind::Array(kind, n) => Value::List((0..*n).map(|_| self.value(kind)).collect()),
            Kind::Map(kind) => {
                let length = self.below(4);
                Value::Map(
                    (0..length)
                        .map(|_| (self.text(), self.value(kind)))
                        .collect(),
                )
            }
            Kind::Struct(ty) | Kind::Choice(ty) => {
                let case = self.below(ty.cases().len().max(1));
                self.of_type(ty, case)
            }
        }
    }

    /// A struct, or a choice in the case with this place.
    pub fn of_type(&mut self, ty: &Arc<Type>, case: usize) -> Value {
        match &ty.shape {
            Shape::Struct(fields) => Value::Struct(self.fields(fields)),
            Shape::Choice(choice) => {
                let case = &choice.cases[case];
                Value::Choice(case.key.clone(), self.fields(&case.fields))
            }
        }
    }

    fn fields(&mut self, fields: &[Field]) -> Fields {
        let saved = fields.iter().filter(|field| !field.transient);
        saved
            .map(|field| (field.key.clone(), self.value(&field.kind)))
            .collect()
    }
}
