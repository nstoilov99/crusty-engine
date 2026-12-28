//! The state of Project Settings ▸ Input, which `input_editors_crusty` draws.

use crate::engine::input::enhanced_action::InputActionSet;
use crate::engine::input::enhanced_defaults::default_action_set;
use crate::engine::input::enhanced_serialization::{default_action_set_path, save_action_set};

/// The project's input actions and mapping contexts. Like the rest of Project
/// Settings, they are used once they are saved.
pub struct InputPage {
    edited: InputActionSet,
    saved: InputActionSet,
    to_apply: bool,
}

impl InputPage {
    /// `saved` is what the project's file says.
    pub fn new(saved: InputActionSet) -> Self {
        Self {
            edited: saved.clone(),
            saved,
            to_apply: false,
        }
    }

    pub fn dirty(&self) -> bool {
        self.edited != self.saved
    }

    /// The set the rows edit.
    pub(crate) fn edited_mut(&mut self) -> &mut InputActionSet {
        &mut self.edited
    }

    /// What a search in the window can find on the page.
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        let actions = self.edited.actions.keys().map(String::as_str);
        actions.chain(self.edited.contexts.iter().map(|c| c.name.as_str()))
    }

    pub(crate) fn revert(&mut self) {
        self.edited = self.saved.clone();
    }

    pub(crate) fn reset_to_defaults(&mut self) {
        self.edited = default_action_set();
    }

    pub(crate) fn save(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        if self.dirty() {
            let path = default_action_set_path();
            save_action_set(&self.edited, &path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            self.saved = self.edited.clone();
            self.to_apply = true;
        }
        Ok(())
    }

    /// The set after a save, once: the caller gives it to the running game.
    pub fn take_saved(&mut self) -> Option<InputActionSet> {
        std::mem::take(&mut self.to_apply).then(|| self.saved.clone())
    }
}
