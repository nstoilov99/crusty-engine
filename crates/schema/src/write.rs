//! Values as RON, in the form that our files have.

use std::fmt::Write;

use crate::describe::{Field, Kind, Shape, Type};
use crate::node::{is_name, is_plain_name};
use crate::value::{Fields, Value};

/// Writes RON with four spaces for each level, one field or item in a line.
#[derive(Debug, Default)]
pub struct Writer {
    out: String,
    level: usize,
}

impl Writer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn finish(self) -> String {
        self.out
    }

    /// Opens a bracket whose content stands in lines of its own.
    pub fn open(&mut self, bracket: char) {
        self.out.push(bracket);
        self.level += 1;
    }

    /// Closes it. An empty one has no lines.
    pub fn close(&mut self, bracket: char) {
        self.level -= 1;
        if self.out.ends_with(",") {
            self.new_line();
        }
        self.out.push(bracket);
    }

    /// Starts an item of a list. [`end_line`](Self::end_line) follows its value.
    pub fn item(&mut self) {
        self.new_line();
    }

    /// Starts a field of a struct. [`end_line`](Self::end_line) follows its value.
    pub fn field(&mut self, key: &str) {
        self.new_line();
        if !is_plain_name(key) {
            self.out.push_str("r#");
        }
        self.out.push_str(key);
        self.out.push_str(": ");
    }

    /// Starts an entry of a map, as [`field`](Self::field) does with a field.
    pub fn entry(&mut self, key: &str) {
        self.new_line();
        self.text(key);
        self.out.push_str(": ");
    }

    pub fn end_line(&mut self) {
        self.out.push(',');
    }

    fn new_line(&mut self) {
        self.out.push('\n');
        for _ in 0..self.level {
            self.out.push_str("    ");
        }
    }

    pub fn text(&mut self, text: &str) {
        self.out.push('"');
        self.out.extend(text.chars().flat_map(char::escape_debug));
        self.out.push('"');
    }

    /// As it is, such as the name of a choice.
    pub fn name(&mut self, name: &str) {
        self.out.push_str(name);
    }

    /// `Name("text")`, or `Name` alone.
    pub fn call(&mut self, name: &str, text: Option<&str>) {
        self.name(name);
        if let Some(text) = text {
            self.out.push('(');
            self.text(text);
            self.out.push(')');
        }
    }

    /// `[a, b]` in one line.
    pub fn list<T>(&mut self, items: &[T], write: impl Fn(&mut Self, &T)) {
        self.out.push('[');
        for (place, item) in items.iter().enumerate() {
            if place > 0 {
                self.out.push_str(", ");
            }
            write(self, item);
        }
        self.out.push(']');
    }

    pub fn number(&mut self, number: impl std::fmt::Display) {
        // Writing into a String cannot fail.
        let _ = write!(self.out, "{number}");
    }

    /// What `write` writes, as an optional value that is there.
    pub fn some(&mut self, write: impl FnOnce(&mut Self)) {
        self.out.push_str("Some(");
        write(self);
        self.out.push(')');
    }

    fn f32(&mut self, number: f32) {
        self.number(number);
        if number.fract() == 0.0 {
            self.out.push_str(".0");
        }
    }

    /// `value`, whose kind this is. `tag` is a field of the holder's that comes
    /// first: the type of a component.
    pub fn component(&mut self, ty: &Type, value: &Value, tag: (&str, &str)) {
        match value.fields() {
            Some(fields) => self.fields(known_fields(ty, value), fields, Some(tag), false),
            // One that nobody knows has its type in its text.
            None => self.value(&Kind::Text, value),
        }
    }

    pub fn value(&mut self, kind: &Kind, value: &Value) {
        match (kind, value) {
            (_, Value::Raw(text)) => self.out.push_str(text),
            (_, Value::None) => self.out.push_str("None"),
            (Kind::Optional(kind), value) => self.some(|writer| writer.value(kind, value)),
            (_, Value::Bool(value)) => self.number(value),
            (_, Value::Int(value)) => self.number(value.value),
            (_, Value::F32(value)) => self.f32(*value),
            (_, Value::Text(text)) => self.text(text),
            (Kind::List(kind), Value::List(items)) => {
                self.open('[');
                for item in items {
                    self.item();
                    self.value(kind, item);
                    self.end_line();
                }
                self.close(']');
            }
            (kind, Value::List(items)) => {
                let one = match kind {
                    Kind::Array(kind, _) => kind,
                    _ => &Kind::F32,
                };
                self.out.push('(');
                for (place, item) in items.iter().enumerate() {
                    if place > 0 {
                        self.out.push_str(", ");
                    }
                    self.value(one, item);
                }
                self.out.push(')');
            }
            (kind, Value::Map(map)) => {
                let one = match kind {
                    Kind::Map(kind) => kind,
                    _ => kind,
                };
                self.open('{');
                for (key, value) in map {
                    self.entry(key);
                    self.value(one, value);
                    self.end_line();
                }
                self.close('}');
            }
            (Kind::Type(ty), Value::Struct(fields)) => {
                self.fields(known_fields(ty, value), fields, None, false);
            }
            (Kind::Type(ty), Value::Choice(case, fields)) => {
                let Shape::Choice(choice) = &ty.shape else {
                    return self.text(case);
                };
                if fields.is_empty() {
                    return self.text(case);
                }
                let known = known_fields(ty, value);
                self.fields(known, fields, Some((&choice.tag, case)), choice.braces);
            }
            // Written as nothing, its data would be lost.
            (kind, Value::Struct(_) | Value::Choice(..)) => {
                panic!("a value with fields is written as {kind:?}")
            }
        }
    }
}

impl Writer {
    fn fields(
        &mut self,
        known: &[Field],
        fields: &Fields,
        tag: Option<(&str, &str)>,
        braces: bool,
    ) {
        // Such a key was in curly brackets.
        let keys = fields.iter().map(|(key, _)| &**key);
        let braces = braces || !keys.chain(tag.map(|(key, _)| key)).all(is_name);
        self.open(if braces { '{' } else { '(' });
        if let Some((key, value)) = tag {
            self.key(key, braces);
            self.text(value);
            self.end_line();
        }
        for (key, value) in fields {
            let field = known.iter().find(|field| field.key == *key);
            // One under a former key would be read in its place.
            let is_missing = |field: &Field| {
                let mut keys = fields.iter().map(|(key, _)| key);
                value == field.when_missing() && !keys.any(|key| field.was.contains(key))
            };
            if field.is_some_and(|field| field.omit && is_missing(field)) {
                continue;
            }
            self.key(key, braces);
            // What nobody knows is a source text and needs no kind.
            self.value(field.map_or(&Kind::Text, |field| &field.kind), value);
            self.end_line();
        }
        self.close(if braces { '}' } else { ')' });
    }

    fn key(&mut self, key: &str, braces: bool) {
        match braces {
            true => self.entry(key),
            false => self.field(key),
        }
    }
}

/// Of a struct, or of the case that `value` has.
fn known_fields<'a>(ty: &'a Type, value: &Value) -> &'a [Field] {
    match value {
        Value::Choice(case, _) => ty.case(case).map_or(&[], |case| &case.fields),
        _ => ty.fields(),
    }
}
