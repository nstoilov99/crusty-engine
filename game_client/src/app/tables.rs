//! The `.table` documents that are open in the editor.

use super::*;
use rust_engine::engine::editor::table_samples;

impl App {
    /// Loads a `.table` for a tab that is there already.
    pub(super) fn hydrate_table(&mut self, key: &str) -> Result<(), String> {
        let file = std::path::Path::new("content").join(key);
        let state = TableEditorState::open(&file, key, &table_samples::types())?;
        let editors = &mut self.editor.scene.table_editors;
        editors.insert(key.to_string(), state);
        Ok(())
    }

    /// Opens a `.table` by its path in the content folder, or goes to its tab.
    pub(super) fn open_table_document(&mut self, key: String) {
        let tab = format!("table:{key}");
        self.hydration_failed.remove(&tab);
        if !self.editor.scene.table_editors.contains_key(&key) {
            if let Err(error) = self.hydrate_table(&key) {
                let text = format!("Failed to open table '{key}': {error}");
                self.editor.console.messages.push(LogMessage::error(text));
                return;
            }
        } else if self.crusty_float_hosts_tab(&tab) {
            return;
        }
        self.editor.ui.crusty_dock.open_tab(EditorTab::Table(key));
    }

    /// The table whose tab in the main window has the keys.
    pub(super) fn active_table_key(&self) -> Option<String> {
        let key = self.edit_target_document()?;
        let key = key.strip_prefix("table:")?.to_string();
        let is_open = self.editor.scene.table_editors.contains_key(&key);
        is_open.then_some(key)
    }

    pub(super) fn table_edit(&mut self, key: &str, action: EditorAction) {
        let Some(table) = self.editor.scene.table_editors.get_mut(key) else {
            return;
        };
        match action {
            EditorAction::Undo => _ = table.undo(),
            EditorAction::Redo => _ = table.redo(),
            EditorAction::Delete => table.clear_marked(),
            _ => {}
        }
    }

    /// Tables that another program has written, or a save of this editor.
    pub(super) fn table_files_changed(&mut self, files: &std::collections::BTreeSet<String>) {
        let messages = &mut self.editor.console.messages;
        for (key, table) in &mut self.editor.scene.table_editors {
            let it = asset_source::content_key(key);
            let is_it = |file: &String| asset_source::content_key(file) == it;
            if !files.iter().any(is_it) {
                continue;
            }
            match table.look_at(&std::path::Path::new("content").join(key)) {
                Ok(true) => messages.push(LogMessage::info(format!("Table reloaded: {key}"))),
                // The tab asks what to do.
                Ok(false) if table.disk().is_some() => messages.push(LogMessage::warning(format!(
                    "Table '{key}' changed on disk; keeping what you have"
                ))),
                Ok(false) => {}
                Err(error) => messages.push(LogMessage::error(error)),
            }
        }
    }

    /// What the tabs of tables had to say in this frame, and which want to be saved.
    pub(super) fn after_table_panels(&mut self, saves: Vec<String>) {
        let messages = &mut self.editor.console.messages;
        for (key, table) in &mut self.editor.scene.table_editors {
            messages.extend(table.messages.drain(..).map(|message| match message {
                Ok(done) => LogMessage::info(done),
                Err(wrong) => LogMessage::warning(format!("Table '{key}': {wrong}")),
            }));
        }
        for key in saves {
            self.save_document(SecondaryWindowKind::Table, &key);
        }
    }
}
