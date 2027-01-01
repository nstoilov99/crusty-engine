//! Closing without losing work: what is unsaved, the question asked before
//! any of it is dropped, and the save that answers it.
//!
//! Every way to close something (the window, File ▸ Exit, a scene tab, a
//! document tab, a float window) goes through here. The dialog's answer
//! comes back as an [`EditorAction`].

use super::*;
use rust_engine::engine::assets::import::asset_label;
use rust_engine::engine::editor::scene_tab::is_same_file;
use rust_engine::engine::editor::status_bar_crusty::UnsavedItem;
use rust_engine::engine::editor::{command_palette::SaveFile, dialogs::SaveChoice};
use rust_engine::engine::editor::{dock_crusty, SaveAsConflict};
use std::collections::HashMap;

/// An open asset document: the editor that holds it, and its key there.
type Document = (SecondaryWindowKind, String);

type SaveResult = Result<(), Box<dyn std::error::Error>>;

/// A tab with a scene, or a prefab, that has unsaved edits.
pub(super) struct DirtyScene {
    pub(super) id: SceneId,
    name: String,
    /// Empty for one that has no file yet.
    pub(super) path: String,
    is_prefab: bool,
}

impl DirtyScene {
    fn kind(&self) -> &'static str {
        kind_of(self.is_prefab)
    }
}

/// Unsaved items a dialog names before it only counts the rest.
const LISTED: usize = 8;
/// What the files of the settings window are listed under.
const SETTINGS: &str = "Project Settings";

fn dirty_keys<T>(
    kind: SecondaryWindowKind,
    open: &HashMap<String, T>,
    dirty: impl Fn(&T) -> bool,
) -> impl Iterator<Item = Document> {
    let mut keys: Vec<&String> = open
        .iter()
        .filter(|(_, state)| dirty(state))
        .map(|(key, _)| key)
        .collect();
    keys.sort();
    let keys: Vec<Document> = keys.into_iter().map(|key| (kind, key.clone())).collect();
    keys.into_iter()
}

/// With its kind: a model can be open as a mesh and as an animation, each with its own changes.
fn choice_name(kind: SecondaryWindowKind, path: &str) -> String {
    let stem = std::path::Path::new(path).file_stem();
    let stem = stem.map_or(path.into(), |it| it.to_string_lossy());
    format!("{}: {stem}", kind.document_name().unwrap_or("Document"))
}

fn exit_message(unsaved: &[String]) -> String {
    listed(unsaved).collect::<Vec<_>>().join("\n")
}

/// The lines of a dialog that names `all`.
pub(super) fn listed(all: &[String]) -> impl Iterator<Item = String> + '_ {
    let more = all.len().saturating_sub(LISTED);
    let more = (more > 0).then(|| format!("and {more} more"));
    all.iter().take(LISTED).cloned().chain(more)
}

pub(super) fn is_asset_document(tab: &str) -> bool {
    asset_document_of(tab).is_some()
}

/// The document a dock tab shows; `None` for scenes and side panels.
fn asset_document_of(tab: &str) -> Option<Document> {
    dock_crusty::parse_tab(tab)?
        .to_window_kind()
        .filter(|(kind, _)| kind.document_name().is_some())
}

fn tab_of((kind, key): &Document) -> Option<EditorTab> {
    EditorTab::from_window_kind(*kind, key.clone())
}

pub(super) fn settings_files(
    settings: &settings_crusty::SettingsState,
) -> impl Iterator<Item = UnsavedItem> {
    let is_open = settings.project_open;
    settings.unsaved_files().map(move |file| UnsavedItem {
        text: format!("{SETTINGS}: {file}"),
        name: SETTINGS.to_string(),
        show: (!is_open).then_some(MenuAction::OpenProjectSettings),
    })
}

/// Whether [`settings_files`] gave it. The words of all others begin with another kind.
pub(super) fn is_settings_file(item: &UnsavedItem) -> bool {
    let kind = item.text.split_once(": ").map(|(kind, _)| kind);
    kind == Some(SETTINGS)
}

impl App {
    /// Open documents with unsaved edits.
    fn dirty_documents(&self) -> Vec<Document> {
        self.documents_to_save(false)
    }

    /// Open documents that would lose something: with `mid_edit` also those
    /// in a drag or a field edit, which marks them dirty only when it ends.
    pub(super) fn documents_to_save(&self, mid_edit: bool) -> Vec<Document> {
        use SecondaryWindowKind as K;
        let scene = &self.editor.scene;
        dirty_keys(K::Mesh, &scene.mesh_editors, |d| d.dirty)
            .chain(dirty_keys(K::Graph, &scene.graph_editors, |d| {
                d.dirty || (mid_edit && d.gesture_in_flight())
            }))
            .chain(dirty_keys(K::Curve, &scene.curve_editors, |d| {
                d.dirty || (mid_edit && d.gesture_in_flight())
            }))
            .chain(dirty_keys(K::BlendSpace, &scene.blend_space_editors, |d| {
                d.dirty || (mid_edit && d.gesture_in_flight())
            }))
            // A text that is no value can wait in its cell for long, so it always counts.
            .chain(dirty_keys(K::Table, &scene.table_editors, |d| {
                d.is_dirty() || d.is_editing()
            }))
            .chain(scene.asset_docs.dirty())
            .collect()
    }

    /// Dock tabs of the documents with unsaved edits.
    pub(super) fn dirty_document_tabs(&self) -> std::collections::HashSet<String> {
        let documents = self.dirty_documents();
        let tabs = documents.iter().filter_map(tab_of);
        tabs.map(|tab| dock_crusty::tab_id(&tab)).collect()
    }

    pub(super) fn has_dirty_documents(&self) -> bool {
        !self.dirty_documents().is_empty()
    }

    /// Whether the active scene has them. While the game runs they are the ones
    /// made before Play. A drag counts before it ends.
    pub(super) fn has_unsaved_edits(&self) -> bool {
        let editing = self.play_mode() == PlayMode::Edit;
        self.editor.scene.is_dirty()
            || (editing && self.editor.viewport.gizmo_handler.is_dragging())
    }

    /// Scene and prefab tabs with unsaved edits, in the order to save them: prefabs first, which
    /// the scenes are made of. The active one of each kind is the first.
    pub(super) fn dirty_scenes(&self) -> Vec<DirtyScene> {
        let scene = &self.editor.scene;
        let of = |id, name: &str, path: &str| DirtyScene {
            id,
            name: name.to_string(),
            path: path.to_string(),
            is_prefab: is_prefab(path),
        };
        let (name, path) = (&scene.current_scene_name, &scene.current_scene_relative);
        let active = of(scene.registry.active_id, name, path);
        let active = self.has_unsaved_edits().then_some(active);
        let dormant = scene.registry.dormant.iter().filter(|d| d.dirty);
        let dormant = dormant.map(|d| of(d.id, &d.display_name, &d.relative_path));
        let mut all: Vec<_> = active.into_iter().chain(dormant).collect();
        all.sort_by_key(|scene| !scene.is_prefab);
        all
    }

    /// Everything an exit would lose.
    pub(super) fn unsaved_work(&self) -> Vec<UnsavedItem> {
        let mut unsaved: Vec<UnsavedItem> = self
            .dirty_scenes()
            .into_iter()
            .map(|scene| UnsavedItem {
                text: format!("{}: {}", scene.kind(), scene.name),
                // That of a prefab is its file, of which the tab says the name alone.
                name: match scene.is_prefab {
                    true => asset_label(&scene.name).to_string(),
                    false => scene.name.clone(),
                },
                show: Some(MenuAction::ShowTab(EditorTab::Viewport(scene.id))),
            })
            .collect();
        unsaved.extend(self.documents_to_save(true).iter().map(|document| {
            let (kind, key) = document;
            let name = kind.document_name().unwrap_or("Document");
            UnsavedItem {
                text: format!("{name}: {key}"),
                name: asset_label(key).to_string(),
                show: tab_of(document).map(MenuAction::ShowTab),
            }
        }));
        unsaved.extend(settings_files(&self.editor.ui.settings));
        unsaved
    }

    /// Bring an open tab to the front, in the window it is in.
    pub(super) fn show_tab(&mut self, tab: EditorTab) {
        let id = dock_crusty::tab_id(&tab);
        let mut windows = self.crusty_floats.values_mut();
        if let Some(float) = windows.find(|window| window.tree.contains_tab(&id)) {
            float.tree.activate_tab(&id);
            float.window.set_minimized(false);
            float.window.focus_window();
        } else {
            self.editor.ui.crusty_dock.open_tab(tab);
        }
    }

    /// Exits, or asks first when there is unsaved work.
    pub fn request_exit(&mut self) {
        self.after_typing(AfterTyping::Exit);
    }

    /// Shows the list of what was changed while the game ran, if the close of `target` would
    /// lose it. The close goes on after the answer.
    fn asks_about_changes(&mut self, target: CloseTarget) -> bool {
        let closes = |id: SceneId| match &target {
            CloseTarget::Scene(closed) => *closed == id,
            _ => true,
        };
        let edits = &mut self.editor.play.edits;
        edits.finish();
        let has_edits = edits.undo_description().is_some();
        let is_playing = self.play_mode() != PlayMode::Edit;
        let of_game = is_playing && closes(self.editor.scene.registry.active_id);
        if of_game && has_edits && !self.stop_play_mode() {
            return true;
        }
        let waits = self.editor.play.changes.as_ref().filter(|it| it.waits());
        let Some(id) = waits.map(AfterPlay::scene).filter(|id| closes(*id)) else {
            return false;
        };
        self.switch_to_scene(id);
        if self.editor.scene.registry.active_id != id {
            return false;
        }
        let Some(mut after) = self.editor.play.changes.take() else {
            return false;
        };
        after.changes.look_again(&self.document());
        let asks = after.changes.can_keep() > 0;
        if asks {
            after.show();
            self.editor.play.closes = Some(target);
            self.editor.ui.crusty_dock.open_viewport_tab(id);
            self.show_main_window();
        }
        self.editor.play.changes = Some(after);
        asks
    }

    /// Goes on with the close that waited for the answer. One for later ends it.
    pub(super) fn close_after_answer(&mut self) {
        let play = &mut self.editor.play;
        if play.changes.as_ref().is_some_and(AfterPlay::is_listed) {
            return;
        }
        let target = play.closes.take();
        if play.changes.as_ref().is_some_and(AfterPlay::waits) {
            return;
        }
        match target {
            Some(CloseTarget::Scene(id)) => self.request_close_scene(id),
            Some(_) => self.request_exit(),
            None => {}
        }
    }

    fn may_exit(&mut self) -> bool {
        // The open scenes get a new name of an input only when the game has stopped.
        let waits = self.editor.ui.settings.has_input_rename();
        if waits && !self.stop_play_mode() {
            return false;
        }
        self.rename_in_open_scenes();
        if self.asks_about_changes(CloseTarget::App) {
            return false;
        }
        let unsaved = self.unsaved_work().into_iter().map(|item| item.text);
        let unsaved: Vec<String> = unsaved.collect();
        if unsaved.is_empty() {
            return true;
        }
        let mut choices = Vec::new();
        if unsaved.len() > 1 {
            choices.extend(self.dirty_scenes().into_iter().map(|scene| SaveChoice {
                file: SaveFile::Scene(scene.id),
                name: scene.name,
                path: scene.path,
                checked: true,
            }));
            choices.extend(
                self.documents_to_save(true)
                    .into_iter()
                    .map(|(kind, path)| SaveChoice {
                        name: choice_name(kind, &path),
                        file: SaveFile::Document(kind, path.clone()),
                        path,
                        checked: true,
                    }),
            );
            choices.extend(self.editor.ui.settings.unsaved_files().map(|path| {
                let (file, name) = if path == INPUT_FILE_SHOWN {
                    (SaveFile::Input, "Input")
                } else {
                    (SaveFile::Project, "Project Settings")
                };
                SaveChoice {
                    file,
                    name: name.into(),
                    path: path.into(),
                    checked: true,
                }
            }));
        }
        self.editor.services.dialogs.save_discard_cancel(
            "close_editor",
            "Save Changes?",
            exit_message(&unsaved),
            EditorAction::SaveAndClose(CloseTarget::App),
            EditorAction::DiscardAndClose(CloseTarget::App),
        );
        if let Some(dialog) = self.editor.services.dialogs.top_mut() {
            dialog.choices = choices;
        }
        self.show_main_window();
        false
    }

    /// Dialogs show in the main window only. It may be minimized, or behind
    /// the float window that led to the dialog.
    pub(super) fn show_main_window(&self) {
        if let Some(window) = self.core.output.window() {
            window.set_minimized(false);
            window.focus_window();
        }
    }

    pub(super) fn exit_if_saved(&mut self) {
        if self.may_exit() {
            self.exit_now();
        }
    }

    fn exit_now(&mut self) {
        println!("Closing...");
        self.wants_exit = true;
        if self.core.output.window().is_some() {
            return;
        }
        self.prepare_exit();
        std::process::exit(0);
    }

    /// Whether the window should close. Whoever runs it does that, so that all of its
    /// resources go in order and a run that checks something still says what it found.
    pub fn wants_exit(&self) -> bool {
        self.wants_exit
    }

    /// The dialog's Save: write what `target` would lose, then close it.
    /// Stops at the first thing that cannot be saved, with everything open.
    /// [`CloseTarget::Nothing`] is Save All.
    pub(super) fn save_and_close(&mut self, target: CloseTarget) {
        if let CloseTarget::Document { kind, key } = &target {
            match self.save_secondary_editor(*kind, key) {
                Ok(()) => self.close_document(*kind, key),
                Err(error) => self.report_save_failure(key, &error.to_string()),
            }
            return;
        }
        // The running world is not the scene; stopping brings the scene back.
        let playing = self.play_mode() != PlayMode::Edit;
        let keep_playing = playing && target == CloseTarget::Nothing;
        if playing && !keep_playing && !self.stop_play_mode() {
            return;
        }
        let previous = self.editor.scene.registry.active_id;
        if keep_playing && !self.dirty_scenes().is_empty() {
            self.push_action_unavailable("Save All", "scenes are saved after you stop play mode");
        }
        match &target {
            CloseTarget::App | CloseTarget::AppExcept(_) | CloseTarget::Nothing => {
                let skipped = match &target {
                    CloseTarget::AppExcept(files) => files.as_slice(),
                    _ => &[],
                };
                for (kind, key) in self.documents_to_save(true) {
                    if skipped.contains(&SaveFile::Document(kind, key.clone())) {
                        continue;
                    }
                    if let Err(error) = self.save_secondary_editor(kind, &key) {
                        self.report_save_failure(&key, &error.to_string());
                        return;
                    }
                }
                let result = self.save_project_settings(skipped);
                // The input file can be saved even if project.ron failed.
                self.rename_in_open_scenes();
                if let Err(error) = result {
                    self.report_save_failure("Project settings", &error.to_string());
                    return;
                }
            }
            CloseTarget::Scene(_) | CloseTarget::Document { .. } => {}
        }
        // Looked for again after each one: a save can make another one of them unsaved.
        while let Some(DirtyScene { id, name, .. }) = self.next_to_save(&target, keep_playing) {
            self.switch_to_scene(id);
            if self.editor.scene.current_scene_relative.is_empty() {
                // It needs a name first; committing the dialog comes back here.
                self.editor.ui.crusty_dock.open_viewport_tab(id);
                self.open_save_as_dialog();
                self.editor.scene.close_after_save = Some(target);
                return;
            }
            let relative = self.editor.scene.current_scene_relative.clone();
            if let Err(error) = self.write_active_scene(relative, name.clone()) {
                // The active scene is the one whose tab is in front.
                self.editor.ui.crusty_dock.open_viewport_tab(id);
                self.report_save_failure(&name, &error.to_string());
                return;
            }
        }
        self.discard_and_close(target);
        self.switch_to_open_scene(previous);
    }

    fn next_to_save(&self, target: &CloseTarget, keep_playing: bool) -> Option<DirtyScene> {
        let mut scenes = self.dirty_scenes().into_iter();
        match target {
            _ if keep_playing => None,
            CloseTarget::AppExcept(files) => {
                scenes.find(|scene| !files.contains(&SaveFile::Scene(scene.id)))
            }
            CloseTarget::Scene(id) => scenes.find(|scene| scene.id == *id),
            _ => scenes.next(),
        }
    }

    /// The dialog's Discard, and the last step of its Save.
    pub(super) fn discard_and_close(&mut self, target: CloseTarget) {
        match target {
            CloseTarget::Nothing => {}
            CloseTarget::App | CloseTarget::AppExcept(_) => self.exit_now(),
            CloseTarget::Scene(id) => self.close_scene(id),
            CloseTarget::Document { kind, key } => self.close_document(kind, &key),
        }
    }

    /// The open tab of the scene file at `relative`.
    pub(super) fn open_scene_on_file(&self, relative: &str) -> Option<SceneId> {
        let scene = &self.editor.scene;
        if is_same_file(&scene.current_scene_relative, relative) {
            return Some(scene.registry.active_id);
        }
        let mut dormant = scene.registry.dormant.iter();
        dormant
            .find(|d| is_same_file(&d.relative_path, relative))
            .map(|d| d.id)
    }

    /// Act on a commit of the Save As dialog: write the scene, unless the
    /// name is taken, and carry on with the close that waited for it.
    pub(super) fn poll_save_as_dialog(&mut self) {
        let Some(dialog) = self.editor.scene.save_as_dialog.as_mut() else {
            return;
        };
        let Some(commit) = dialog.commit.take() else {
            return;
        };
        let Some(relative) = dialog.relative_path() else {
            return;
        };
        let open = self.open_scene_on_file(&relative);
        let scene = &mut self.editor.scene;
        let own = open == Some(scene.registry.active_id);
        let conflict = if own {
            None
        } else if open.is_some() {
            Some(SaveAsConflict::OpenInAnotherTab)
        } else {
            let taken = asset_source::resolve(&relative).exists();
            taken.then_some(SaveAsConflict::Exists)
        };
        let Some(dialog) = scene.save_as_dialog.as_mut() else {
            return;
        };
        if !dialog.try_commit(commit, conflict) {
            return;
        }
        // The scene keeps its spelling of its own file.
        let relative = if own {
            scene.current_scene_relative.clone()
        } else {
            relative
        };
        // An untitled scene takes the filename as its name.
        let name = match scene.current_scene_name.as_str() {
            "" | "Untitled Scene" => dialog.filename.trim().to_string(),
            name => name.to_string(),
        };
        scene.save_as_dialog = None;
        self.crusty_gui.context_mut().clear_focus();
        let close = scene.close_after_save.take();
        if let Err(error) = self.write_active_scene(relative.clone(), name) {
            self.report_save_failure(&relative, &error.to_string());
        } else if let Some(target) = close {
            self.save_and_close(target);
        }
    }

    /// Close a scene tab, after asking when it has unsaved edits. The last
    /// scene tab stays.
    pub(super) fn request_close_scene(&mut self, id: SceneId) {
        if self.is_last_scene_tab(id) {
            self.warn_last_scene_tab();
            return;
        }
        if self.asks_about_changes(CloseTarget::Scene(id)) {
            return;
        }
        let dirty = self.dirty_scenes().into_iter().find(|it| it.id == id);
        let Some(scene) = dirty else {
            self.close_scene(id);
            return;
        };
        // The question is about this tab, so it is the one in front while it is asked. A
        // game that runs is not stopped for that.
        if self.play_mode() == PlayMode::Edit {
            self.switch_to_scene(id);
            self.editor.ui.crusty_dock.open_viewport_tab(id);
        }
        self.editor.services.dialogs.save_discard_cancel(
            ("close_scene", id),
            "Save Changes?",
            &scene.name,
            EditorAction::SaveAndClose(CloseTarget::Scene(id)),
            EditorAction::DiscardAndClose(CloseTarget::Scene(id)),
        );
    }

    /// Whether no scene is open without `id`. Prefabs do not count.
    fn is_last_scene_tab(&self, id: SceneId) -> bool {
        let scene = &self.editor.scene;
        let dormant = scene.registry.dormant.iter();
        let mut all = dormant
            .map(|it| (it.id, &it.relative_path))
            .chain([(scene.registry.active_id, &scene.current_scene_relative)]);
        !all.any(|(other, path)| other != id && !is_prefab(path))
    }

    fn warn_last_scene_tab(&mut self) {
        self.editor.console.messages.push(LogMessage::warning(
            "Cannot close the last scene tab".to_string(),
        ));
    }

    pub(super) fn close_scene(&mut self, id: SceneId) {
        // Asked again: several questions can be open, one for each tab, and
        // the answers can add up to closing them all.
        if self.is_last_scene_tab(id) {
            self.warn_last_scene_tab();
            return;
        }
        let dock = &mut self.editor.ui.crusty_dock;
        dock.remove_tab(&EditorTab::Viewport(id));
        if id == self.editor.scene.registry.active_id {
            // The dock's front tab, when it is a scene, is the one to see.
            let front = match dock
                .active_document()
                .as_deref()
                .map(dock_crusty::parse_tab)
            {
                Some(Some(EditorTab::Viewport(front))) => Some(front),
                _ => None,
            };
            if let Some(front) = front {
                dock.open_viewport_tab(front);
            }
            let first = self.editor.scene.registry.dormant.first().map(|d| d.id);
            if let Some(next) = front.or(first) {
                self.switch_to_scene(next);
            }
        }
        self.editor.scene.registry.drop_dormant(id);
        self.forget_applied(id);
    }

    /// Back to the scene that was active before a close saved another one.
    pub(super) fn switch_to_open_scene(&mut self, id: SceneId) {
        if self
            .editor
            .scene
            .registry
            .dormant
            .iter()
            .any(|d| d.id == id)
        {
            self.switch_to_scene(id);
        }
    }

    /// Close a document tab, after asking when it has unsaved edits.
    pub(super) fn request_close_document(&mut self, tab: &str) {
        let Some((kind, key)) = asset_document_of(tab) else {
            return;
        };
        if !self.documents_to_save(true).contains(&(kind, key.clone())) {
            self.close_document(kind, &key);
            return;
        }
        let target = CloseTarget::Document {
            kind,
            key: key.clone(),
        };
        // The same for a document: one sees what one is asked about.
        if let Some(asked) = tab_of(&(kind, key.clone())) {
            self.show_tab(asked);
        }
        self.editor.services.dialogs.save_discard_cancel(
            ("close_document", tab),
            "Save Changes?",
            &key,
            EditorAction::SaveAndClose(target.clone()),
            EditorAction::DiscardAndClose(target),
        );
        self.show_main_window();
    }

    /// Save an open document where it is. A mesh without edits is left
    /// alone: nothing reads it again when its file changes, so the file may be
    /// newer.
    pub(super) fn save_document(&mut self, kind: SecondaryWindowKind, key: &str) {
        if kind == SecondaryWindowKind::Mesh
            && !self.dirty_documents().contains(&(kind, key.to_string()))
        {
            return;
        }
        if let Err(error) = self.save_secondary_editor(kind, key) {
            let mesh = self.editor.scene.mesh_editors.get_mut(key);
            if let Some(data) = mesh.filter(|_| kind == SecondaryWindowKind::Mesh) {
                data.import_error = Some(error.to_string());
            }
            self.report_save_failure(key, &error.to_string());
        }
    }

    /// Close a document's tab in the main dock and in any float window, and
    /// drop its state.
    fn close_document(&mut self, kind: SecondaryWindowKind, key: &str) {
        let Some(tab) = tab_of(&(kind, key.to_string())) else {
            return;
        };
        let tab = dock_crusty::tab_id(&tab);
        self.editor.ui.crusty_dock.close_tab(&tab);
        for window in self.crusty_floats.values_mut() {
            window.tree.close_tab(&tab);
        }
        self.editor.services.dirty.clear_asset(key);
        let scene = &mut self.editor.scene;
        match kind {
            SecondaryWindowKind::Graph => {
                // The view and bookmarks go to disk before the state goes:
                // after only panning, no autosave has carried them.
                self.persist_graph_ui_state(key);
                self.editor.scene.graph_editors.remove(key);
            }
            SecondaryWindowKind::Curve => {
                scene.curve_editors.remove(key);
            }
            SecondaryWindowKind::BlendSpace => {
                scene.blend_space_editors.remove(key);
            }
            SecondaryWindowKind::Table => {
                scene.table_editors.remove(key);
            }
            SecondaryWindowKind::Asset(kind) => scene.asset_docs.close(&(kind, key.into())),
            // `prune_closed_editors` drops it after the frame.
            SecondaryWindowKind::Mesh => {
                if let Some(data) = scene.mesh_editors.get_mut(key) {
                    data.open = false;
                }
            }
            SecondaryWindowKind::Plugin => {}
        }
    }

    /// Close the tabs and float windows whose × was clicked. A window's documents close
    /// with them, a dirty one asks first and keeps its window, and side
    /// panels go back to the main dock.
    pub(super) fn close_requested_floats(&mut self) {
        let tabs: Vec<String> = self
            .crusty_floats
            .values_mut()
            .filter_map(|window| window.close_tab.take())
            .collect();
        for tab in tabs {
            if is_asset_document(&tab) {
                self.request_close_document(&tab);
            } else {
                for window in self.crusty_floats.values_mut() {
                    window.tree.close_tab(&tab);
                }
            }
        }
        let closing: Vec<_> = self
            .crusty_floats
            .iter()
            .filter(|(_, window)| window.close_requested && !window.gui.is_leaving_text())
            .map(|(id, _)| *id)
            .collect();
        for id in closing {
            let Some(window) = self.crusty_floats.get_mut(&id) else {
                continue;
            };
            window.close_requested = false;
            let mut tabs = Vec::new();
            window.tree.collect_tabs(&mut tabs);
            let unsaved = self.documents_to_save(true);
            let is_unsaved =
                |tab: &&String| asset_document_of(tab).is_some_and(|d| unsaved.contains(&d));
            if let Some(tab) = tabs.iter().find(is_unsaved) {
                self.request_close_document(tab);
                continue;
            }
            self.crusty_floats.remove(&id);
            for tab in tabs {
                if is_asset_document(&tab) {
                    self.request_close_document(&tab);
                } else {
                    self.editor.ui.crusty_dock.redock(tab);
                }
            }
        }
        // A window whose last tab closed or was docked goes too.
        self.crusty_floats.retain(|_, window| {
            let mut tabs = Vec::new();
            window.tree.collect_tabs(&mut tabs);
            !tabs.is_empty()
        });
    }

    fn save_project_settings(&mut self, skipped: &[SaveFile]) -> SaveResult {
        if self.editor.ui.settings.project_dirty() {
            self.editor.ui.settings.save_files(
                !skipped.contains(&SaveFile::Project),
                !skipped.contains(&SaveFile::Input),
            )?;
        }
        Ok(())
    }

    /// A failed save must not pass unseen: the Console may be hidden.
    pub(super) fn report_save_failure(&mut self, what: &str, error: &str) {
        self.editor.console.messages.push(LogMessage::error(format!(
            "Failed to save '{what}': {error}"
        )));
        self.editor.services.dialogs.info(
            "Could Not Save",
            format!("{what}\n\n{error}\n\nIt is still open, with your changes."),
        );
        self.show_main_window();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_document_tab_maps_to_its_document_and_back() {
        for kind in ["mesh", "graph", "curve", "blendspace", "table"] {
            let tab = format!("{kind}:folder/name.ext");
            let document = asset_document_of(&tab).expect("a document");
            assert_eq!(document.1, "folder/name.ext");
            assert_eq!(tab_of(&document), dock_crusty::parse_tab(&tab));
        }
        for tab in ["viewport:0", "hierarchy", "console", "plugin:x"] {
            assert_eq!(asset_document_of(tab), None, "{tab}");
        }
    }

    #[test]
    fn two_documents_of_one_file_have_different_names_in_the_list() {
        let name = |kind| choice_name(kind, "models/duck.glb");
        assert_eq!(name(SecondaryWindowKind::Mesh), "Mesh: duck");
        let clip = SecondaryWindowKind::Asset(AssetDocKind::Clip);
        assert_eq!(name(clip), "Animation Clip: duck");
    }

    #[test]
    fn a_long_list_of_unsaved_work_is_cut_and_counted() {
        let few = vec!["Scene: a".to_string(), "b.graph".to_string()];
        assert_eq!(exit_message(&few), "Scene: a\nb.graph");
        assert_eq!(exit_message(&few[..1]), "Scene: a");
        assert_eq!(
            exit_message(&["Scene: Map: east".into()]),
            "Scene: Map: east"
        );
        let many: Vec<String> = (0..LISTED + 3).map(|n| n.to_string()).collect();
        let message = exit_message(&many);
        assert!(message.ends_with("\n7\nand 3 more"), "{message}");
    }
}
