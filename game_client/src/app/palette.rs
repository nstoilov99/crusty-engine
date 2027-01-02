//! What the command palette offers now, and what it was chosen for.

use super::*;
use rust_engine::engine::editor::command_palette::{
    self, Chosen, Entry, PaletteWords, ALL_WORDS, ENTITY_WORDS, SCENE_WORDS,
};
use rust_engine::engine::editor::command_palette_crusty;
use rust_engine::engine::editor::menu_bar_crusty::EditMenu;
use rust_engine::engine::editor::status_bar_crusty::NOTHING_TO_SAVE;
use std::borrow::Cow;
use std::path::Path;

const STOP: &str = "Stop the game first";

/// What can be edited in a document now.
#[derive(Default)]
pub(super) struct EditState {
    pub undo_label: String,
    pub can_undo: bool,
    pub redo_label: String,
    pub can_redo: bool,
    /// Something that Cut, Copy and Duplicate take is selected: nodes of a graph.
    pub has_selection: bool,
    /// Something that Delete takes is: also a comment or a group.
    pub has_deletable: bool,
    pub has_clipboard: bool,
}

impl App {
    /// What an Undo and a Redo would do: while the game runs, of the edits that end with it.
    fn undo_and_redo(&self) -> [Option<&str>; 2] {
        if self.play_mode() != PlayMode::Edit {
            let edits = &self.editor.play.edits;
            return [edits.undo_description(), edits.redo_description()];
        }
        let history = &self.editor.scene.command_history;
        [history.undo_description(), history.redo_description()]
    }

    /// The Edit menu, for the document or the scene that has the keys.
    pub(super) fn edit_menu(&self) -> EditMenu {
        use EditorAction as Do;
        let [undo, redo] = self.undo_and_redo();
        let label = |verb: &str, what: Option<&str>| match what {
            Some(what) => format!("{verb} {what}"),
            None => verb.to_string(),
        };
        let (undo_label, redo_label) = match self.edit_target_document() {
            Some(document) => {
                let state = self.edit_state_of(&document);
                (state.undo_label, state.redo_label)
            }
            None => (label("Undo", undo), label("Redo", redo)),
        };
        let why = |action| self.why_not(&action);
        EditMenu {
            undo_label,
            redo_label,
            undo: why(Do::Undo),
            redo: why(Do::Redo),
            cut: why(Do::Cut),
            copy: why(Do::Copy),
            paste: why(Do::Paste),
            duplicate: why(Do::Duplicate),
            delete: why(Do::Delete),
            rename: self.why_not_rename(),
            select_all: why(Do::SelectAll),
            find_entity: why(Do::FindEntity),
        }
    }

    /// Why Edit ▸ Rename would do nothing now.
    fn why_not_rename(&self) -> Option<&'static str> {
        if self.edit_target_document().is_some() {
            return Some("Not in this editor");
        }
        let one = self.editor.scene.selection.all().len() == 1;
        (!one).then_some("Select one entity for this")
    }

    /// The name of the selected entity becomes a field in the Hierarchy.
    pub(super) fn rename_selected(&mut self) {
        let Some(entity) = self.editor.scene.selection.primary() else {
            return;
        };
        if self.why_not_rename().is_some() {
            return;
        }
        self.editor.ui.crusty_dock.open_tab(EditorTab::Hierarchy);
        let view = SceneView::new(self.core.game_world.hecs());
        self.editor.scene.hierarchy_panel.rename(view, entity);
    }

    /// What Ctrl+S saves now, as the menu and the palette call it.
    pub(super) fn save_name(&self) -> &'static str {
        match (self.edit_target_document(), self.in_prefab()) {
            (Some(_), _) => "Save",
            (None, true) => "Save Prefab",
            (None, false) => "Save Scene",
        }
    }

    /// Commands, entities and assets.
    pub(super) fn open_palette(&mut self) {
        // The key repeats while it is held.
        if self.editor.services.palette.is_open_as(&ALL_WORDS) {
            return;
        }
        self.editor.ui.start_screen = None;
        let assets = self.palette_assets(None);
        let save = self.save_offer();
        let nothing = self.unsaved_work().is_empty().then_some(NOTHING_TO_SAVE);
        let keymap = &self.editor.services.keymap;
        // As the menus have it.
        let why_not = |action: &EditorAction| match action {
            EditorAction::Menu(MenuAction::Save) => save.refused().map(|it| it.to_string().into()),
            EditorAction::SaveAll => nothing.map(Cow::from),
            _ => self.why_not(action).map(Cow::from),
        };
        let mut all = command_palette::commands(keymap, self.save_name(), why_not);
        let stop = (self.play_mode() != PlayMode::Edit).then_some(STOP);
        let registry = &self.editor.scene.asset_browser.registry;
        let world = self.core.game_world.hecs();
        all.extend(command_palette::additions(registry, world, stop));
        all.extend(self.palette_entities());
        all.extend(assets);
        self.show_palette(&ALL_WORDS, all);
    }

    pub(super) fn choose_scene(&mut self) {
        // Another program can have made one.
        self.editor.scene.asset_browser.request_rescan();
        let scenes = self.palette_assets(Some(AssetType::Scene));
        self.show_palette(&SCENE_WORDS, scenes);
    }

    pub(super) fn choose_entity(&mut self) {
        let entities = self.palette_entities();
        self.show_palette(&ENTITY_WORDS, entities);
    }

    fn show_palette(&mut self, words: &'static PaletteWords, entries: Vec<Entry>) {
        let recent = &self.editor.ui.settings.prefs.recent_choices;
        self.editor.services.palette.open(words, entries, recent);
        self.crusty_gui
            .expect_popup(command_palette_crusty::area_id());
        self.palette_scene = self.world_in_front();
    }

    /// The game has a world of its own.
    fn world_in_front(&self) -> (SceneId, bool) {
        let is_game = self.play_mode() != PlayMode::Edit;
        (self.editor.scene.registry.active_id, is_game)
    }

    /// In another world the same handle is another entity.
    pub(super) fn keep_palette_to_its_scene(&mut self) {
        let scene = self.world_in_front();
        let palette = &mut self.editor.services.palette;
        if !palette.is_open() || self.palette_scene == scene {
            return;
        }
        palette.close();
        // Its search field had the keys.
        let gui = self.crusty_gui.context_mut();
        gui.modal_dismiss(command_palette_crusty::area_id());
        gui.clear_focus();
    }

    fn palette_assets(&mut self, of: Option<AssetType>) -> Vec<Entry> {
        let is_playing = self.play_mode() != PlayMode::Edit;
        let refused = |kind| {
            let is_scene = matches!(kind, AssetType::Scene | AssetType::Prefab);
            (is_scene && is_playing).then_some(STOP)
        };
        let browser = &mut self.editor.scene.asset_browser;
        // What was asked for waits until the panel is drawn, and that can be closed.
        browser.process_rescan();
        command_palette::assets(&browser.registry, of, refused)
    }

    fn palette_entities(&self) -> Vec<Entry> {
        command_palette::entities(SceneView::new(self.core.game_world.hecs()))
    }

    pub(super) fn do_chosen(&mut self, chosen: Chosen) {
        // Another scene can have come to the front since it was drawn.
        if self.palette_scene != self.world_in_front() {
            return;
        }
        chosen.remember(&mut self.editor.ui.settings.prefs.recent_choices);
        self.handle_editor_action(chosen.action);
    }

    /// Why `action` would do nothing now.
    fn why_not(&self, action: &EditorAction) -> Option<&'static str> {
        use EditorAction as Do;
        let mode = self.play_mode();
        let is_playing = mode != PlayMode::Edit;
        if matches!(
            action,
            Do::Undo | Do::Redo | Do::Cut | Do::Copy | Do::Paste | Do::Duplicate | Do::Delete
        ) {
            return match self.edit_target_document() {
                // Then the command is for that, and not for the scene.
                Some(document) => self.why_not_in(&document, action),
                None => self.why_not_in_scene(action),
            };
        }
        match action {
            Do::NewScene(_) | Do::OpenScene | Do::SaveScene | Do::SaveSceneAs(_) if is_playing => {
                Some(STOP)
            }
            Do::Menu(MenuAction::CookCollision) if self.in_prefab() => Some("Not for a prefab"),
            Do::SaveSceneAs(_) if self.in_prefab() => Some("Not for a prefab"),
            Do::FocusSelection if self.editor.scene.selection.is_empty() => {
                Some("Select an entity first")
            }
            Do::TogglePlayMode if !is_playing && self.in_prefab() => Some("Go to a scene first"),
            Do::TogglePlayMode if !is_playing && !self.can_listen() => {
                Some("The server of the play settings is not on this PC")
            }
            Do::TogglePause | Do::ToggleEject | Do::RestartFromEditState if !is_playing => {
                Some("Start the game first")
            }
            Do::StepFrame if !is_playing => Some("Start the game and pause it first"),
            Do::StepFrame if mode != PlayMode::Paused => Some("Pause the game first"),
            Do::ToggleWireframe if !self.core.can_show_wireframe() => {
                Some("This GPU cannot draw lines")
            }
            Do::ReimportSelected | Do::ShowInExplorer => {
                let assets = self.editor.scene.asset_browser.selected_assets();
                let has_model = assets.iter().any(|it| it.asset_type == AssetType::Model);
                match action {
                    Do::ReimportSelected if !has_model => Some("Select a model first"),
                    _ if assets.is_empty() => Some("Select an asset first"),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn why_not_in(&self, document: &str, action: &EditorAction) -> Option<&'static str> {
        use EditorAction as Do;
        let can = self.edit_state_of(document);
        let is_graph = document.starts_with("graph:");
        match action {
            Do::Undo => (!can.can_undo).then_some("Nothing to undo"),
            Do::Redo => (!can.can_redo).then_some("Nothing to redo"),
            Do::Delete => (!can.has_deletable).then_some("Nothing is selected"),
            _ if !is_graph => Some("Not in this editor"),
            Do::Paste => (!can.has_clipboard).then_some("Nothing to paste"),
            _ => (!can.has_selection).then_some("Nothing is selected"),
        }
    }

    fn why_not_in_scene(&self, action: &EditorAction) -> Option<&'static str> {
        use EditorAction as Do;
        let scene = &self.editor.scene;
        let is_playing = self.play_mode() != PlayMode::Edit;
        let [undo, redo] = self.undo_and_redo();
        let root = scene.roots.order().first().filter(|_| self.in_prefab());
        let has_root = root.is_some_and(|root| scene.selection.all().contains(root));
        match action {
            // From a game that runs it takes entities out.
            Do::Delete if is_playing => {}
            // Values can be changed, but for those that a server has.
            Do::Undo | Do::Redo if self.can_change_values() => {}
            _ if is_playing => return Some(STOP),
            _ => {}
        }
        match action {
            Do::Undo => undo.is_none().then_some("Nothing to undo"),
            Do::Redo => redo.is_none().then_some("Nothing to redo"),
            Do::Paste => scene.clipboard.is_empty().then_some("Nothing to paste"),
            _ if scene.selection.is_empty() => Some("Select an entity first"),
            Do::Cut | Do::Duplicate | Do::Delete if has_root => Some("A prefab keeps its one root"),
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
        self.show_tab(EditorTab::Hierarchy);
    }

    /// One that no editor opens is shown in the asset browser.
    pub(super) fn open_asset(&mut self, path: &str) {
        let browser = &mut self.editor.scene.asset_browser;
        let Some(asset) = browser.registry.get_by_path(Path::new(path)) else {
            return;
        };
        let (id, kind) = (asset.id, asset.asset_type);
        if !browser.registry.root_path().join(path).is_file() {
            let gone = format!("Open: {path} is not there any more");
            self.editor.console.messages.push(LogMessage::warning(gone));
            browser.request_rescan();
            return;
        }
        if !command_palette::has_editor(kind, path) {
            browser.show_asset(id);
        } else {
            browser.events.push(AssetBrowserEvent::AssetOpened { id });
        }
    }
}
