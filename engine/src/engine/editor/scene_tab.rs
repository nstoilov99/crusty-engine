//! Multi-scene tab support.
//!
//! The active scene's live state lives in the existing slots:
//! - `CoreApp.game_world` for the ECS world
//! - `SceneEditorState.{selection, command_history, hierarchy_panel, current_scene_*, active_dirty}`
//!
//! Inactive scenes are parked in [`DormantScene`] records inside [`SceneRegistry`].
//! Switching tabs is a swap dance: the active state is moved into a `DormantScene`
//! for the previously-active id, and the target id's `DormantScene` is consumed
//! back into the active slots.

use super::document::Roots;
use super::viewport::CameraPose;
use super::{CommandHistory, Selection};
use crate::engine::assets::asset_source::{self, filename_of, folder_in_content, name_in_folder};
use crate::engine::collision::collision_dir_rel;
use crate::engine::ecs::game_world::GameWorld;
use serde::{Deserialize, Serialize};

/// Stable identifier for an open scene tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SceneId(pub u32);

/// Why a scene cannot simply be written to the name in the Save As dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveAsConflict {
    /// Another scene has that file; the user may choose to replace it.
    Exists,
    /// That file is open in another tab, which would overwrite it again.
    OpenInAnotherTab,
}

/// How the Save As dialog was committed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveAsCommit {
    Save,
    /// A click on Replace: the consent to replace the file.
    Replace,
}

/// The folder of the scenes, below the content folder.
const SCENES: &str = "scenes";

fn is_for_scenes(folder: &str) -> bool {
    let rest = folder.strip_prefix(SCENES);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Modal state for "Save As" — collecting a filename for an untitled scene.
pub struct SaveAsDialog {
    /// Editable folder below the content folder: [`SCENES`] or one in it.
    pub folder: String,
    /// Editable filename in that folder, without extension.
    pub filename: String,
    /// Set to commit the save next frame.
    pub commit: Option<SaveAsCommit>,
    pub(super) replacing: Option<String>,
    pub(super) users: super::dialogs_crusty::ReplacementUsers,
    /// True until the first frame has put the cursor in the filename.
    pub just_opened: bool,
    /// The conflict the last commit ran into, and the path it was for.
    conflict: Option<(SaveAsConflict, Option<String>)>,
    /// The file that the scene has now: saving to it replaces nothing of somebody else.
    own: String,
    /// The files of the scenes behind other tabs, which no save may take.
    elsewhere: Vec<String>,
}

/// Whether two content-relative paths name one existing file, however they
/// are spelled (`./a`, or another case on Windows).
pub fn is_same_file(a: &str, b: &str) -> bool {
    let file = |path: &str| asset_source::resolve(path).canonicalize().ok();
    !a.is_empty() && (a == b || file(a).is_some_and(|a| file(b) == Some(a)))
}

impl SaveAsDialog {
    /// `beside` is the file of the scene now, in whose folder the new one goes.
    pub fn new(initial_name: &str, beside: &str) -> Self {
        let folder = beside.rsplit_once('/').map_or("", |(folder, _)| folder);
        Self {
            folder: match is_for_scenes(folder) {
                true => folder.to_string(),
                false => SCENES.to_string(),
            },
            filename: filename_of(initial_name),
            commit: None,
            replacing: None,
            users: Default::default(),
            just_opened: true,
            conflict: None,
            own: beside.to_string(),
            elsewhere: Vec::new(),
        }
    }

    /// `open` are the files of the scenes behind other tabs: the dialog refuses them while
    /// the name is typed, and does not offer to replace them first.
    pub fn with_open_elsewhere(mut self, open: Vec<String>) -> Self {
        self.elsewhere = open;
        self
    }

    /// Whether `path` is the file of a scene behind another tab.
    pub fn is_open_elsewhere(&self, path: &str) -> bool {
        self.elsewhere.iter().any(|open| is_same_file(open, path))
    }

    /// Whether a save to `path` takes the place of another scene, which `is_there` knows.
    /// The dialog says so before the click, and not only after it.
    pub fn replaces(&self, path: &str, is_there: impl Fn(&str) -> bool) -> bool {
        path != self.own && is_there(path)
    }

    /// Why there can be no scene in the folder.
    pub fn folder_problem(&self) -> Option<&'static str> {
        let folder = folder_in_content(&self.folder);
        let is_right = folder.is_some_and(|folder| is_for_scenes(&folder));
        (!is_right).then_some("Scenes have to be in Content/scenes or in a folder in it")
    }

    /// Content-relative path of the scene file the fields stand for;
    /// `None` while the name is blank, for a file outside of `scenes/`, or one that has no
    /// collision directory of its own ([`collision_dir_rel`]).
    pub fn relative_path(&self) -> Option<String> {
        let folder = folder_in_content(&self.folder).filter(|folder| is_for_scenes(folder))?;
        let path = format!("{folder}/{}.scene", name_in_folder(&self.filename)?);
        collision_dir_rel(&path).map(|_| path)
    }

    /// Keep a typed subfolder and avoid files in other tabs, including unsaved ones.
    pub(super) fn free_name(&self, exists: impl Fn(&str) -> bool) -> Option<String> {
        let folder = folder_in_content(&self.folder)?;
        let base = name_in_folder(&self.filename)?;
        let name = asset_source::free_file_name(base, "scene", |file| {
            let path = format!("{folder}/{file}");
            file == format!("{base}.scene") || exists(&path) || self.is_open_elsewhere(&path)
        });
        name.strip_suffix(".scene").map(str::to_owned)
    }

    /// The conflict to show; another path puts it aside.
    pub fn conflict(&self) -> Option<SaveAsConflict> {
        self.conflict
            .as_ref()
            .filter(|(_, path)| *path == self.relative_path())
            .map(|(conflict, _)| *conflict)
    }

    /// Whether a `commit` that ran into `found` may write. When it may not,
    /// the dialog shows why, and offers Replace for a file that only exists.
    pub fn try_commit(&mut self, commit: SaveAsCommit, found: Option<SaveAsConflict>) -> bool {
        let agreed = commit == SaveAsCommit::Replace && found == Some(SaveAsConflict::Exists);
        self.conflict = found.map(|conflict| (conflict, self.relative_path()));
        found.is_none() || agreed
    }
}

/// Parked state for a non-active scene tab.
pub struct DormantScene {
    pub id: SceneId,
    pub relative_path: String,
    pub display_name: String,
    pub dirty: bool,
    pub world: GameWorld,
    pub selection: Selection,
    pub command_history: CommandHistory,
    pub roots: Roots,
    /// Where the editor looked at it from.
    pub view: CameraPose,
}

/// Registry of dormant scene tabs plus active id allocation.
pub struct SceneRegistry {
    pub active_id: SceneId,
    pub next_id: SceneId,
    pub dormant: Vec<DormantScene>,
}

impl SceneRegistry {
    pub fn new(initial_active_id: SceneId) -> Self {
        Self {
            active_id: initial_active_id,
            next_id: SceneId(initial_active_id.0 + 1),
            dormant: Vec::new(),
        }
    }

    /// Allocate a fresh id (does not register a scene).
    pub fn allocate_id(&mut self) -> SceneId {
        let id = self.next_id;
        self.next_id = SceneId(self.next_id.0 + 1);
        id
    }

    /// Take a dormant scene out of the registry by id.
    pub fn take_dormant(&mut self, id: SceneId) -> Option<DormantScene> {
        let pos = self.dormant.iter().position(|d| d.id == id)?;
        Some(self.dormant.remove(pos))
    }

    /// Park a dormant scene back into the registry.
    pub fn park(&mut self, dormant: DormantScene) {
        self.dormant.push(dormant);
    }

    /// The worlds of the scenes that are parked.
    pub fn dormant_worlds(&mut self) -> impl Iterator<Item = &mut GameWorld> {
        self.dormant.iter_mut().map(|scene| &mut scene.world)
    }

    /// Drop a dormant scene without restoring it (used when closing a non-active tab).
    pub fn drop_dormant(&mut self, id: SceneId) -> bool {
        let pos = self.dormant.iter().position(|d| d.id == id);
        if let Some(p) = pos {
            self.dormant.remove(p);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_a_free_scene_beside_the_taken_one() {
        let mut dialog = SaveAsDialog::new("Main", "")
            .with_open_elsewhere(vec!["scenes/sub/main_2.scene".into()]);
        dialog.filename = "sub/main".into();
        assert_eq!(
            dialog
                .free_name(|file| file == "scenes/sub/main_1.scene")
                .as_deref(),
            Some("sub/main_3")
        );
    }

    #[test]
    fn replacing_a_scene_takes_a_click_on_replace() {
        let exists = Some(SaveAsConflict::Exists);
        let mut dialog = SaveAsDialog::new("Main", "");
        assert_eq!(dialog.relative_path().as_deref(), Some("scenes/main.scene"));
        assert!(!dialog.try_commit(SaveAsCommit::Save, exists));
        assert_eq!(dialog.conflict(), exists);

        dialog.filename = "other".to_string();
        assert_eq!(dialog.conflict(), None, "each name is asked about");
        assert!(!dialog.try_commit(SaveAsCommit::Save, exists));
        assert!(
            !dialog.try_commit(SaveAsCommit::Save, exists),
            "saving again is no consent"
        );
        assert!(dialog.try_commit(SaveAsCommit::Replace, exists));
    }

    #[test]
    fn a_new_scene_goes_beside_the_old_one() {
        let mut dialog = SaveAsDialog::new("Hall", "scenes/castle/Tower.scene");
        assert_eq!(
            dialog.relative_path().as_deref(),
            Some("scenes/castle/hall.scene")
        );
        for elsewhere in ["models", "..", "/tmp", "scenes_old", ""] {
            dialog.folder = elsewhere.to_string();
            assert_eq!(dialog.relative_path(), None, "{elsewhere:?}");
            assert!(dialog.folder_problem().is_some(), "{elsewhere:?}");
        }
        dialog.folder = "scenes/".to_string();
        assert_eq!(dialog.relative_path().as_deref(), Some("scenes/hall.scene"));
    }

    #[test]
    fn a_scene_open_in_another_tab_is_never_replaced() {
        let open = Some(SaveAsConflict::OpenInAnotherTab);
        let mut dialog = SaveAsDialog::new("main", "scenes/main.scene");
        assert!(!dialog.try_commit(SaveAsCommit::Save, open));
        assert!(!dialog.try_commit(SaveAsCommit::Replace, open));
        assert!(dialog.try_commit(SaveAsCommit::Save, None));
    }

    #[test]
    fn a_save_over_its_own_file_replaces_nothing() {
        let dialog = SaveAsDialog::new("main", "scenes/main.scene");
        let is_there = |path: &str| path != "scenes/new.scene";
        assert!(!dialog.replaces("scenes/main.scene", is_there));
        assert!(dialog.replaces("scenes/castle.scene", is_there));
        assert!(!dialog.replaces("scenes/new.scene", is_there));
    }

    #[test]
    fn a_scene_behind_another_tab_is_known_before_the_click() {
        let open = vec!["scenes/demo.scene".to_string()];
        let dialog = SaveAsDialog::new("main", "scenes/main.scene").with_open_elsewhere(open);
        assert!(dialog.is_open_elsewhere("scenes/demo.scene"));
        assert!(!dialog.is_open_elsewhere("scenes/main.scene"));
    }

    #[test]
    fn a_filename_that_is_no_file_in_the_scenes_folder_has_no_path() {
        let mut dialog = SaveAsDialog::new("main", "scenes/main.scene");
        for bad in [
            "  ",
            ".",
            "..",
            "demo.",
            "sub/",
            "../demo",
            "..\\demo",
            "sub/../demo",
            "sub./demo",
            ".. /demo",
        ] {
            dialog.filename = bad.to_string();
            assert_eq!(dialog.relative_path(), None, "{bad:?}");
        }
        dialog.filename = "sub/a.b".to_string();
        assert_eq!(
            dialog.relative_path().as_deref(),
            Some("scenes/sub/a.b.scene")
        );
    }
}
