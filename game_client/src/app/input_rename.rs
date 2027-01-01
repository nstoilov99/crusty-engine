//! Apply the open-scene part of saved input renames through scene undo.

use super::*;

impl App {
    pub(super) fn look_for_input_users(&mut self) {
        let playing = self.play_mode() != PlayMode::Edit;
        let scene = &self.editor.scene;
        let front = (
            scene.current_scene_relative.as_str(),
            scene.current_scene_name.as_str(),
            self.core.game_world.hecs(),
        );
        let others = scene.registry.dormant.iter().map(|tab| {
            (
                tab.relative_path.as_str(),
                tab.display_name.as_str(),
                tab.world.hecs(),
            )
        });
        self.editor.ui.settings.input_users(
            &scene.components,
            &scene.files,
            &scene.asset_browser.registry,
            std::iter::once(front).chain(others),
            playing,
        );
    }

    pub(super) fn rename_in_open_scenes(&mut self) {
        let playing = self.play_mode() != PlayMode::Edit;
        if let Some(rename) = self.editor.ui.settings.take_input_rename(playing) {
            self.rename_in_tabs(rename);
        }
        let messages = self.editor.ui.settings.take_input_messages();
        self.editor.console.messages.extend(messages);
    }

    fn rename_in_tabs(&mut self, rename: rust_engine::engine::editor::InputRename) {
        if let Some(path) = &rename.scene {
            if !self.open_scene(path) {
                return;
            }
        }
        if self.play_mode() != PlayMode::Edit {
            return;
        }
        self.interrupt_edit();
        let mut errors = Vec::new();
        let mut apply = |mut doc: SceneDocument, history: &mut CommandHistory| {
            if let Some((command, entity)) = rename.command(&doc) {
                if let Err(why) = history.execute(Box::new(command), &mut doc) {
                    errors.push(format!("Couldn’t rename input in {}. {why}", doc.path));
                } else {
                    return Some(entity);
                }
            }
            None
        };
        let (doc, history, selection) = self.document_parts();
        let changed = apply(doc, history);
        if rename.scene.is_some() {
            if let Some(entity) = changed {
                selection.select(entity);
                let state = history.state();
                self.editor.ui.settings.input_repaired(&rename, state);
            }
        }
        let scene = &mut self.editor.scene;
        if rename.scene.is_none() {
            for parked in &mut scene.registry.dormant {
                let (doc, history, _) = parts_of(parked, &scene.components, &scene.files);
                apply(doc, history);
                parked.dirty =
                    parked.command_history.is_dirty() || parked.roots.has_unsaved_ground();
            }
        }
        for error in errors {
            self.editor.services.toasts.error(error.clone());
            self.editor.console.messages.push(LogMessage::error(error));
        }
    }
}
