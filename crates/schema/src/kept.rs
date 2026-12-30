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
            part.put_back(value);
        }
    }

    /// Drops the parts that no longer go back into `value`, which is what the Rust
    /// value has after an edit: somebody chose something else.
    ///
    /// Items of a list are known by their places. An edit that removes, moves or
    /// inserts one is made on the value with the parts in it: of two equal items
    /// nobody could say here which one is left.
    pub fn settle(&mut self, value: &Value) {
        let mut merged = value.clone();
        self.parts.retain(|part| part.put_back(&mut merged));
    }

    /// Where the item `index` of a list is once the parts are back: those that
    /// nobody knows are between the others.
    pub fn place_of_item(&self, list: &[Step], index: usize) -> usize {
        let mut place = index;
        for part in self.parts.iter().filter(|part| part.instead.is_none()) {
            if let Some((Step::Index(unknown), way)) = part.path.split_last() {
                if way == list && *unknown <= place {
                    place += 1;
                }
            }
        }
        place
    }
}

impl Part {
    /// Whether there was a place for it.
    fn put_back(&self, root: &mut Value) -> bool {
        self.put_below(&self.path, root)
    }

    fn put_below(&self, way: &[Step], at: &mut Value) -> bool {
        match (way, at) {
            ([last], at) => self.put_at(last, at),
            // The fields of a case are those of the choice itself.
            ([Step::Case(case), way @ ..], at) => {
                matches!(at, Value::Choice(now, _) if now == case) && self.put_below(way, at)
            }
            ([Step::Field(key), way @ ..], at) => match at.field_mut(key) {
                Some(field) => self.put_below(way, field),
                None => false,
            },
            ([Step::Key(key), way @ ..], Value::Map(map)) => match map.get_mut(key) {
                Some(entry) => self.put_below(way, entry),
                None => false,
            },
            ([Step::Index(index), way @ ..], Value::List(list)) => match list.get_mut(*index) {
                Some(item) => self.put_below(way, item),
                None => false,
            },
            _ => false,
        }
    }

    fn put_at(&self, step: &Step, at: &mut Value) -> bool {
        match (step, at) {
            (Step::Field(key), at) => {
                let Some(fields) = at.fields_mut() else {
                    return false;
                };
                match fields.iter_mut().find(|(name, _)| name == key) {
                    Some((_, now)) if self.instead.as_ref() == Some(now) => {
                        *now = self.value.clone();
                        true
                    }
                    Some(_) => false,
                    None => {
                        fields.push((key.clone(), self.value.clone()));
                        true
                    }
                }
            }
            (Step::Key(key), Value::Map(map)) if !map.contains_key(key) => {
                map.insert(key.clone(), self.value.clone());
                true
            }
            (Step::Index(index), Value::List(list)) if self.instead.is_some() => {
                match list.get_mut(*index) {
                    Some(now) if self.instead.as_ref() == Some(now) => {
                        *now = self.value.clone();
                        true
                    }
                    _ => false,
                }
            }
            // Those of one list come in its order, after all parts of its items.
            (Step::Index(index), Value::List(list)) => {
                list.insert((*index).min(list.len()), self.value.clone());
                true
            }
            _ => false,
        }
    }
}
