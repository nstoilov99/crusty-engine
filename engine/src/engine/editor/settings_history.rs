//! Undo for a settings window. A setting is one of many small values that all rows change
//! in their own way, so a step keeps all of them, from before and from after it.

use super::edit_stack::{EditStack, ReversibleEdit};

struct Step<T> {
    before: T,
    after: T,
}

impl<T: Clone> ReversibleEdit for Step<T> {
    type Doc = T;

    fn apply(&self, doc: &mut T) {
        *doc = self.after.clone();
    }

    fn revert(&self, doc: &mut T) {
        *doc = self.before.clone();
    }

    fn description(&self) -> String {
        "Change Setting".into()
    }
}

pub(super) struct SettingsHistory<T> {
    steps: EditStack<Step<T>>,
    /// The settings after the last step.
    last: Option<T>,
    /// A drag or a text goes on, which is one step in the end.
    goes_on: bool,
}

impl<T> Default for SettingsHistory<T> {
    fn default() -> Self {
        Self {
            steps: EditStack::new(),
            last: None,
            goes_on: false,
        }
    }
}

impl<T: Clone + PartialEq> SettingsHistory<T> {
    /// Before the rows. What changed since the last frame, something else changed: the steps
    /// would take that back, too.
    pub fn begin(&mut self, now: &T) {
        if !self.goes_on && self.last.as_ref() != Some(now) {
            self.steps = EditStack::new();
            self.last = Some(now.clone());
        }
    }

    /// After the rows.
    pub fn follow(&mut self, now: &T, goes_on: bool) {
        let Some(last) = &mut self.last else {
            return;
        };
        let is_changed = last != now;
        self.goes_on = is_changed && goes_on;
        if is_changed && !goes_on {
            let before = std::mem::replace(last, now.clone());
            let after = now.clone();
            self.steps.record(Step { before, after });
        }
    }

    /// Only the latest complete edit can be offered as a specific undo.
    pub fn previous(&mut self) -> Option<&T> {
        if self.goes_on {
            return None;
        }
        self.steps.last_unsaved().map(|step| &step.before)
    }

    pub fn can_undo(&self) -> bool {
        self.goes_on || self.steps.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        !self.goes_on && self.steps.can_redo()
    }

    /// One step back, or forth again. `None` if there is none.
    pub fn step(&mut self, back: bool) -> Option<T> {
        let mut now = self.last.clone()?;
        match back {
            true => self.steps.undo(&mut now)?,
            false => self.steps.redo(&mut now)?,
        };
        self.last = Some(now.clone());
        Some(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_is_one_step() {
        let mut history = SettingsHistory::default();
        history.begin(&1);
        history.follow(&2, true);
        history.begin(&2);
        history.follow(&3, true);
        history.begin(&3);
        history.follow(&3, false);
        assert_eq!(history.step(true), Some(1));
        assert_eq!(history.step(true), None);
        assert_eq!(history.step(false), Some(3));
    }

    #[test]
    fn a_change_from_elsewhere_ends_it() {
        let mut history = SettingsHistory::default();
        history.begin(&1);
        history.follow(&2, false);
        assert!(history.can_undo());
        history.begin(&5);
        assert!(!history.can_undo());
        assert_eq!(history.step(true), None);
    }
}
