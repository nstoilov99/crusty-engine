//! The `.table` documents that are open in the editor.

use super::*;
use game_shared::combat::{Abilities, Ability};
use game_shared::net::local::local_port;
use game_shared::table::TableRow;
use rust_engine::engine::editor::local_server::publish_data_command;
use rust_engine::engine::editor::table_samples;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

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
        let play = &self.editor.ui.settings.prefs.play;
        let server = match local_port(&play.host) {
            _ if self.data_rx.is_some() => Err("It is being published".to_string()),
            Some(port) => Ok(port),
            None => Err(format!(
                "The server of the Play settings, {}, is not on this computer",
                play.host
            )),
        };
        let mut is_wanted = false;
        for (key, table) in &mut self.editor.scene.table_editors {
            if key == Ability::PATH {
                let refused = Abilities::unpublishable(table.table());
                table.publish = Some(match (&server, refused.first()) {
                    (Err(why), _) => Err(why.clone()),
                    (_, Some(why)) => Err(format!("The server would refuse it: {why}")),
                    (Ok(_), None) => Ok(play.host.clone()),
                });
                is_wanted = std::mem::take(&mut table.wants_publish);
            }
        }
        // A script can run on any project, and its settings can name a server with people on it.
        let is_named = || {
            let args: Vec<String> = std::env::args().collect();
            let named = crate::net_config::connect_addr(&args);
            named.is_some_and(|it| it.host == play.host && it.module == play.module)
        };
        if is_wanted && self.core.output.is_headless() && !is_named() {
            let text = "Publish Data failed: a headless run publishes only to its --connect";
            self.editor.console.messages.push(LogMessage::error(text));
            return;
        }
        if let Some(port) = server.ok().filter(|_| is_wanted) {
            let command = publish_data_command(port, &play.module);
            self.data_rx = Some((crate::listen_server::run(command), abilities_file()));
            let text = format!("Publishing {} to '{}'…", Ability::PATH, play.module);
            self.editor.console.messages.push(LogMessage::info(text));
        }
    }

    /// Says how Publish to Server ended.
    pub(super) fn poll_data(&mut self) {
        let Some((rx, before)) = &self.data_rx else {
            return;
        };
        // A headless run waits for it, so that it is the same every time. One that hangs
        // fails the run, and then finds no server to publish to.
        const LONGEST: Duration = Duration::from_secs(600);
        let ended = match self.core.output.is_headless() {
            true => rx
                .recv_timeout(LONGEST)
                .map_err(|_| TryRecvError::Disconnected),
            false => rx.try_recv(),
        };
        let (printed, result) = match ended {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => (String::new(), Err("it stopped".to_string())),
            Ok(ended) => (ended.printed, ended.result),
        };
        let is_as_before = *before == abilities_file();
        self.data_rx = None;
        let (messages, toasts) = (
            &mut self.editor.console.messages,
            &mut self.editor.services.toasts,
        );
        // Some zones may have them, also if another failed.
        messages.extend(
            printed
                .lines()
                .map(|line| match line.strip_prefix("warning: ") {
                    Some(line) => LogMessage::warning(line),
                    None => LogMessage::info(line),
                }),
        );
        match result {
            Ok(()) if is_as_before => {
                toasts.success("The server has the saved abilities");
                // The tab says so beside its key, until a row changes.
                if let Some(table) = self.editor.scene.table_editors.get_mut(Ability::PATH) {
                    table.set_published();
                }
            }
            Ok(()) => {
                let text = "The abilities were saved again meanwhile: publish them once more";
                messages.push(LogMessage::warning(text));
                toasts.warning(text);
            }
            Err(why) => {
                // What to do in a terminal is another thing here.
                let why = why.replace(
                    "`cargo xtask host` starts one",
                    "Play with the mode Listen Server starts one",
                );
                let lines = why.lines();
                let lines = lines.map(|line| line.strip_prefix("error: ").unwrap_or(line));
                let why = lines.collect::<Vec<_>>().join("\n");
                messages.push(LogMessage::error(format!(
                    "Publish to Server failed: {why}"
                )));
                toasts.error("Publish to Server failed: see the console");
            }
        }
    }
}

/// The saved abilities as they are now, to see whether they change while they are published.
fn abilities_file() -> Vec<u8> {
    std::fs::read(std::path::Path::new("content").join(Ability::PATH)).unwrap_or_default()
}
