//! What the command palette offers now, and what it was chosen for.

use super::*;
use rust_engine::engine::editor::command_palette::{
    self, Chosen, ALL_WORDS, ENTITY_WORDS, SCENE_WORDS,
};
use std::path::Path;

impl App {
    /// Commands, entities and assets.
    pub(super) fn open_palette(&mut self) {
        self.editor.ui.start_screen = None;
        let keymap = &self.editor.services.keymap;
        let mut all = command_palette::commands(keymap, |action| self.why_not(action));
        all.extend(self.palette_entities());
        let registry = &mut self.editor.scene.asset_browser.registry;
        // A file that was just saved is not in it yet.
        let _ = registry.scan_directory();
        all.extend(command_palette::assets(registry, None));
        let recent = &self.editor.ui.settings.prefs.recent_choices;
        self.editor.services.palette.open(&ALL_WORDS, all, recent);
    }

    pub(super) fn choose_scene(&mut self) {
        let registry = &mut self.editor.scene.asset_browser.registry;
        let _ = registry.scan_directory();
        let scenes = command_palette::assets(registry, Some(AssetType::Scene));
        let recent = &self.editor.ui.settings.prefs.recent_choices;
        let palette = &mut self.editor.services.palette;
        palette.open(&SCENE_WORDS, scenes, recent);
    }

    pub(super) fn choose_entity(&mut self) {
        let entities = self.palette_entities();
        let recent = &self.editor.ui.settings.prefs.recent_choices;
        let palette = &mut self.editor.services.palette;
        palette.open(&ENTITY_WORDS, entities, recent);
    }

    fn palette_entities(&self) -> Vec<command_palette::Entry> {
        command_palette::entities(SceneView::new(self.core.game_world.hecs()))
    }

    pub(super) fn do_chosen(&mut self, chosen: Chosen) {
        chosen.remember(&mut self.editor.ui.settings.prefs.recent_choices);
        self.handle_editor_action(chosen.action);
    }

    /// Why `action` would do nothing now.
    fn why_not(&self, action: &EditorAction) -> Option<&'static str> {
        use EditorAction as Do;
        const STOP: Option<&str> = Some("stop the game first");
        let mode = self.play_mode();
        let is_playing = mode != PlayMode::Edit;
        // Then the command is for that, and not for the scene.
        let in_document = self.edit_target_document().is_some();
        let nothing = || {
            let is_empty = self.editor.scene.selection.is_empty();
            (is_empty && !in_document).then_some("nothing is selected")
        };
        match action {
            Do::NewScene(_) | Do::OpenScene | Do::SaveScene | Do::SaveSceneAs(_) if is_playing => {
                STOP
            }
            Do::SaveSceneAs(_) if self.in_prefab() => Some("a prefab is open"),
            Do::Undo | Do::Redo | Do::Paste if is_playing && !in_document => STOP,
            Do::Undo if !in_document && !self.editor.scene.command_history.can_undo() => {
                Some("nothing to undo")
            }
            Do::Redo if !in_document && !self.editor.scene.command_history.can_redo() => {
                Some("nothing to redo")
            }
            Do::Paste if !in_document && self.editor.scene.clipboard.is_empty() => {
                Some("nothing was copied")
            }
            Do::Cut | Do::Copy | Do::Duplicate if is_playing && !in_document => STOP,
            Do::Cut | Do::Copy | Do::Duplicate | Do::Delete => nothing(),
            Do::FocusSelection if self.editor.scene.selection.is_empty() => {
                Some("nothing is selected")
            }
            Do::TogglePlayMode if !is_playing && self.in_prefab() => Some("go to a scene first"),
            Do::TogglePause | Do::ToggleEject | Do::RestartFromEditState if !is_playing => {
                Some("start the game first")
            }
            Do::StepFrame if mode != PlayMode::Paused => Some("pause the game first"),
            Do::ToggleWireframe if !self.core.can_show_wireframe() => {
                Some("this GPU cannot draw lines")
            }
            Do::ReimportSelected | Do::ShowInExplorer => {
                let assets = self.editor.scene.asset_browser.selected_assets();
                let has_model = assets.iter().any(|it| it.asset_type == AssetType::Model);
                match action {
                    Do::ReimportSelected if !has_model => Some("select a model first"),
                    _ if assets.is_empty() => Some("select an asset first"),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub(super) fn show_entity(&mut self, entity: hecs::Entity) {
        if !self.core.game_world.hecs().contains(entity) {
            return;
        }
        let scene = &mut self.editor.scene;
        scene.selection.select(entity);
        scene.hierarchy_panel.show(entity);
        self.editor.ui.crusty_dock.open_tab(EditorTab::Hierarchy);
    }

    /// One that no editor opens is shown in the asset browser.
    pub(super) fn open_asset(&mut self, path: &str) {
        let browser = &mut self.editor.scene.asset_browser;
        let Some(asset) = browser.registry.get_by_path(Path::new(path)) else {
            return;
        };
        let (id, kind) = (asset.id, asset.asset_type);
        use AssetType as Is;
        if matches!(kind, Is::Texture | Is::Material | Is::Shader | Is::Unknown) {
            browser.show_asset(id);
            self.editor.ui.crusty_dock.open_tab(EditorTab::AssetBrowser);
        } else {
            browser.events.push(AssetBrowserEvent::AssetOpened { id });
        }
    }
}
