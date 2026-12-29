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

    /// Puts the parts back into `value`, which is what the Rust value has now. A
    /// part whose place is gone stays out, and so does one whose field was changed.
    pub fn put_back(&self, value: &mut Value) {
        for part in &self.parts {
            part.put_back(value);
        }
    }

    /// For an edit of the Rust value, which was `before` and is `after`: parts of
    /// list items go where these went, and those that no longer go back are
    /// dropped, for somebody chose something else.
    pub fn follow(&mut self, before: &Value, after: &Value) {
        // How many items of each list came before that nobody knows.
        let mut inserted: Vec<(Vec<Step>, usize)> = Vec::new();
        let mut merged = after.clone();
        self.parts.retain_mut(|part| {
            let known_before = part.is_item().then(|| {
                let list = &part.path[..part.path.len() - 1];
                let place = inserted.iter().position(|(other, _)| other == list);
                let place = place.unwrap_or_else(|| {
                    inserted.push((list.to_vec(), 0));
                    inserted.len() - 1
                });
                let count = inserted[place].1;
                inserted[place].1 += 1;
                count
            });
            follow(&mut part.path, known_before, before, after) && part.put_back(&mut merged)
        });
    }
}

/// Changes `path` from where it leads to in `before` to where that is in `after`.
/// `others` is of a whole item that nobody knows: how many such are before it.
fn follow(path: &mut [Step], others: Option<usize>, before: &Value, after: &Value) -> bool {
    let is_last = path.len() == 1;
    let Some((step, way)) = path.split_first_mut() else {
        return true;
    };
    let below = match (step, before, after) {
        (Step::Case(case), Value::Choice(old, _), Value::Choice(new, _)) => {
            (old == case && new == case).then_some((before, after))
        }
        (Step::Field(_) | Step::Key(_), ..) if is_last => return true,
        (Step::Field(key), ..) => before.field(key).zip(after.field(key)),
        (Step::Key(key), Value::Map(old), Value::Map(new)) => old.get(key).zip(new.get(key)),
        (Step::Index(index), Value::List(old), Value::List(new)) => {
            let edit = ListEdit::of(old, new);
            if let (true, Some(others)) = (is_last, others) {
                *index = edit.gap(*index - others.min(*index)) + others;
                return true;
            }
            let Some(place) = edit.item(*index) else {
                return false;
            };
            let items = old.get(*index).zip(new.get(place));
            *index = place;
            items
        }
        _ => None,
    };
    below.is_some_and(|(before, after)| follow(way, others, before, after))
}

/// What became of the items of a list.
struct ListEdit<'a> {
    old: &'a [Value],
    new: &'a [Value],
    /// So many are the same at the start and at the end.
    start: usize,
    end: usize,
}

impl<'a> ListEdit<'a> {
    fn of(old: &'a [Value], new: &'a [Value]) -> Self {
        let same = |(old, new): &(&Value, &Value)| old == new;
        let start = old.iter().zip(new).take_while(same).count();
        let ends = old[start..].iter().rev().zip(new[start..].iter().rev());
        let end = ends.take_while(same).count();
        Self {
            old,
            new,
            start,
            end,
        }
    }

    /// Where an item is now. One that is not there as it was has been moved, or
    /// was changed at its place, or is gone.
    fn item(&self, index: usize) -> Option<usize> {
        if index < self.start {
            return Some(index);
        }
        let from_end = self.old.len().checked_sub(index)?;
        if from_end <= self.end {
            return Some(self.new.len() - from_end);
        }
        let (old, new) = (
            &self.old[self.start..self.old.len() - self.end],
            &self.new[self.start..self.new.len() - self.end],
        );
        let index = index - self.start;
        // Of several that are equal the first is the first.
        let equal = old[..index].iter().filter(|other| **other == old[index]);
        let mut places = (0..new.len()).filter(|&place| new[place] == old[index]);
        let moved = places.nth(equal.count());
        let changed = || {
            let is_new = |place: &usize| !old.contains(&new[*place]);
            (old.len() == new.len()).then_some(index).filter(is_new)
        };
        Some(self.start + moved.or_else(changed)?)
    }

    /// Where the place before the item `index` is now.
    fn gap(&self, index: usize) -> usize {
        let from_end = self.old.len().saturating_sub(index);
        if index <= self.start {
            index
        } else if from_end <= self.end {
            self.new.len() - from_end
        } else {
            index.min(self.new.len() - self.end)
        }
    }
}

impl Part {
    /// Whether it is a whole item of a list, which has nothing in its place.
    fn is_item(&self) -> bool {
        self.instead.is_none() && matches!(self.path.last(), Some(Step::Index(_)))
    }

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
