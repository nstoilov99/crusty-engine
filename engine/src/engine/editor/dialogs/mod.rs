//! Central modal dialog stack for editor workflows.

use crate::engine::editor::command_palette::EditorAction;
use crusty_gui::id::Id;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogButtons {
    Ok,
    /// Cancel, and one that says what it does.
    Does(&'static str),
    SaveDiscardCancel,
    /// For [`autosave`](crate::engine::editor::autosave): Delete is the secondary action.
    RestoreDeleteLater,
}

#[derive(Debug, Clone)]
pub struct DialogActions {
    pub primary: Option<EditorAction>,
    pub secondary: Option<EditorAction>,
    pub cancel: Option<EditorAction>,
}

impl DialogActions {
    pub fn none() -> Self {
        Self {
            primary: None,
            secondary: None,
            cancel: None,
        }
    }

    /// Of the button that does it. Cancel does nothing.
    pub fn confirm(action: EditorAction) -> Self {
        Self {
            primary: Some(action),
            ..Self::none()
        }
    }

    pub fn save_discard_cancel(save: EditorAction, discard: EditorAction) -> Self {
        Self {
            primary: Some(save),
            secondary: Some(discard),
            cancel: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SaveChoice {
    pub file: super::command_palette::SaveFile,
    pub name: String,
    pub path: String,
    pub checked: bool,
}

#[derive(Debug, Clone)]
pub struct Dialog {
    pub id: Id,
    pub title: String,
    pub message: String,
    pub buttons: DialogButtons,
    pub actions: DialogActions,
    pub choices: Vec<SaveChoice>,
}

impl Dialog {
    pub fn new(
        id_source: impl std::hash::Hash,
        title: impl Into<String>,
        message: impl Into<String>,
        buttons: DialogButtons,
        actions: DialogActions,
    ) -> Self {
        Self {
            id: Id::new(id_source),
            title: title.into(),
            message: message.into(),
            buttons,
            actions,
            choices: Vec::new(),
        }
    }
}

#[derive(Debug, Default)]
pub struct DialogStack {
    dialogs: Vec<Dialog>,
}

impl DialogStack {
    pub fn new() -> Self {
        Self::default()
    }

    /// Show `dialog` on top. Asking the same question again (a second click
    /// on a close button) replaces the first one.
    pub fn push(&mut self, dialog: Dialog) {
        self.dialogs.retain(|open| open.id != dialog.id);
        self.dialogs.push(dialog);
    }

    pub fn info(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.push(Dialog::new(
            ("info", self.dialogs.len()),
            title,
            message,
            DialogButtons::Ok,
            DialogActions::none(),
        ));
    }

    pub fn save_discard_cancel(
        &mut self,
        id_source: impl std::hash::Hash,
        title: impl Into<String>,
        message: impl Into<String>,
        save_action: EditorAction,
        discard_action: EditorAction,
    ) {
        self.push(Dialog::new(
            id_source,
            title,
            message,
            DialogButtons::SaveDiscardCancel,
            DialogActions::save_discard_cancel(save_action, discard_action),
        ));
    }

    pub fn confirm(
        &mut self,
        id_source: impl std::hash::Hash,
        title: impl Into<String>,
        message: impl Into<String>,
        buttons: DialogButtons,
        actions: DialogActions,
    ) {
        self.push(Dialog::new(id_source, title, message, buttons, actions));
    }

    pub fn is_empty(&self) -> bool {
        self.dialogs.is_empty()
    }

    pub fn len(&self) -> usize {
        self.dialogs.len()
    }

    pub fn clear(&mut self) {
        self.dialogs.clear();
    }

    /// The dialog currently on top of the stack (the one being shown).
    pub fn top(&self) -> Option<&Dialog> {
        self.dialogs.last()
    }

    pub fn top_mut(&mut self) -> Option<&mut Dialog> {
        self.dialogs.last_mut()
    }

    pub fn pop_top(&mut self) {
        self.dialogs.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking_the_same_question_twice_shows_it_once() {
        let mut stack = DialogStack::new();
        let mut ask = |id, message| {
            stack.save_discard_cancel(id, "", message, EditorAction::Undo, EditorAction::Redo)
        };
        ask("a", "first");
        ask("b", "other");
        ask("a", "second");
        assert_eq!(stack.len(), 2);
        assert_eq!(stack.top().map(|d| d.message.as_str()), Some("second"));
    }
}
