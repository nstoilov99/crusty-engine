//! What a file says that a Rust value has no place for.

use crate::value::{Name, Value};

/// One step on the way to a part of a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Field(Name),
    /// Of a choice. What is below belongs to this case only.
    Case(Name),
    /// Of a map.
    Key(String),
    /// Of a list.
    Index(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Part {
    path: Vec<Step>,
    value: Value,
    /// What a known field, or an item that keeps its place, has as long as nobody
    /// changes it.
    instead: Option<Value>,
}

/// The parts of a value that did not fit into its Rust type: fields that nobody
/// knows, and values of known fields that the type cannot hold.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Kept {
    parts: Vec<Part>,
    /// Where the reader is.
    at: Vec<Step>,
}

impl Kept {
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// Reads below `step`.
    pub fn below<T>(&mut self, step: Step, read: impl FnOnce(&mut Self) -> T) -> T {
        self.at.push(step);
        let read = read(self);
        self.at.pop();
        read
    }

    /// Notes a part below here. `instead` is what a field of that name has now.
    pub fn keep(&mut self, step: Step, value: &Value, instead: Option<Value>) {
        let mut path = self.at.clone();
        path.push(step);
        let value = value.clone();
        self.parts.push(Part {
            path,
            value,
            instead,
        });
    }

    /// Forgets what was noted since there were `before` parts.
    pub(crate) fn forget_since(&mut self, before: usize) {
        self.parts.truncate(before);
    }

    pub(crate) fn count(&self) -> usize {
        self.parts.len()
    }

    /// The field of the whole value that each part is in.
    pub fn fields(&self) -> impl Iterator<Item = &Name> {
        self.parts
            .iter()
            .filter_map(|part| match part.path.first() {
                Some(Step::Field(key)) => Some(key),
                _ => None,
            })
    }

    /// Puts the parts back into `value`, which is what the Rust value has now. A
    /// part whose place is gone stays out, and so does one whose field was changed.
    pub fn put_back(&self, value: &mut Value) {
        for part in &self.parts {
            part.put_below(&part.path, value);
        }
    }
}

impl Part {
    /// Nothing happens if there is no place for it.
    fn put_below(&self, way: &[Step], at: &mut Value) {
        match (way, at) {
            ([last], at) => self.put_at(last, at),
            // The fields of a case are those of the choice itself.
            ([Step::Case(case), way @ ..], at) => {
                if matches!(at, Value::Choice(now, _) if now == case) {
                    self.put_below(way, at);
                }
            }
            ([Step::Field(key), way @ ..], at) => {
                if let Some(field) = at.field_mut(key) {
                    self.put_below(way, field);
                }
            }
            ([Step::Key(key), way @ ..], Value::Map(map)) => {
                if let Some(entry) = map.get_mut(key) {
                    self.put_below(way, entry);
                }
            }
            ([Step::Index(index), way @ ..], Value::List(list)) => {
                if let Some(item) = list.get_mut(*index) {
                    self.put_below(way, item);
                }
            }
            _ => {}
        }
    }

    fn put_at(&self, step: &Step, at: &mut Value) {
        let new = || self.value.clone();
        let is_untouched = |now: &Value| self.instead.as_ref() == Some(now);
        match (step, at) {
            (Step::Field(key), at) => {
                let Some(fields) = at.fields_mut() else {
                    return;
                };
                match fields.iter_mut().find(|(name, _)| name == key) {
                    Some((_, now)) if is_untouched(now) => *now = new(),
                    Some(_) => {}
                    None => fields.push((key.clone(), new())),
                }
            }
            (Step::Key(key), Value::Map(map)) => {
                map.entry(key.clone()).or_insert_with(new);
            }
            (Step::Index(index), Value::List(list)) if self.instead.is_some() => {
                match list.get_mut(*index) {
                    Some(now) if is_untouched(now) => *now = new(),
                    _ => {}
                }
            }
            // Those of one list come in its order, after all parts of its items.
            (Step::Index(index), Value::List(list)) => {
                list.insert((*index).min(list.len()), new());
            }
            _ => {}
        }
    }
}
