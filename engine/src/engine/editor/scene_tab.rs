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
use super::{CommandHistory, Selection};
use crate::engine::collision::collision_dir_rel;
use crate::engine::ecs::game_world::GameWorld;
use glam::Vec3;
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

/// A filename without an extension for something with this name: in lower case, and with
/// underscores for spaces.
pub(super) fn filename_of(name: &str) -> String {
    let same = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let name: String = name
        .chars()
        .map(|c| if same(c) { c.to_ascii_lowercase() } else { '_' })
        .collect();
    match name.is_empty() {
        true => "untitled".into(),
        false => name,
    }
}

/// What somebody typed for a file in a certain folder, which can be in one below that. `None`
/// while it is blank or leads out of the folder.
pub(super) fn name_in_folder(typed: &str) -> Option<&str> {
    let name = typed.trim();
    let mut parts = name.split(['/', '\\']);
    let file = parts.next_back()?;
    // `..` leads out of the folder, also with the dots and spaces after it
    // that Windows drops.
    let inside = parts.all(|part| part == "." || !part.ends_with(['.', ' ']));
    (inside && !file.is_empty()).then_some(name)
}

/// Modal state for "Save As" — collecting a filename for an untitled scene.
pub struct SaveAsDialog {
    /// Editable filename (relative to `content/scenes/`, without extension).
    pub filename: String,
    /// Set to commit the save next frame.
    pub commit: Option<SaveAsCommit>,
    /// True until the first frame has put the cursor in the filename.
    pub just_opened: bool,
    /// The conflict the last commit ran into, and the filename it was for.
    conflict: Option<(SaveAsConflict, String)>,
}

impl SaveAsDialog {
    pub fn new(initial_name: &str) -> Self {
        Self {
            filename: filename_of(initial_name),
            commit: None,
            just_opened: true,
            conflict: None,
        }
    }

    /// Content-relative path of the scene file the filename stands for;
    /// `None` while it is blank, names a file outside `scenes/`, or has no
    /// collision directory of its own ([`collision_dir_rel`]).
    pub fn relative_path(&self) -> Option<String> {
        let path = format!("scenes/{}.scene", name_in_folder(&self.filename)?);
        collision_dir_rel(&path).map(|_| path)
    }

    /// The conflict to show; another filename puts it aside.
    pub fn conflict(&self) -> Option<SaveAsConflict> {
        self.conflict
            .as_ref()
            .filter(|(_, filename)| *filename == self.filename)
            .map(|(conflict, _)| *conflict)
    }

    /// Whether a `commit` that ran into `found` may write. When it may not,
    /// the dialog shows why, and offers Replace for a file that only exists.
    pub fn try_commit(&mut self, commit: SaveAsCommit, found: Option<SaveAsConflict>) -> bool {
        let agreed = commit == SaveAsCommit::Replace && found == Some(SaveAsConflict::Exists);
        self.conflict = found.map(|conflict| (conflict, self.filename.clone()));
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
    /// Where the editor looked at it from, and at what.
    pub view: [Vec3; 2],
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
    fn replacing_a_scene_takes_a_click_on_replace() {
        let exists = Some(SaveAsConflict::Exists);
        let mut dialog = SaveAsDialog::new("Main");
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
    fn a_scene_open_in_another_tab_is_never_replaced() {
        let open = Some(SaveAsConflict::OpenInAnotherTab);
        let mut dialog = SaveAsDialog::new("main");
        assert!(!dialog.try_commit(SaveAsCommit::Save, open));
        assert!(!dialog.try_commit(SaveAsCommit::Replace, open));
        assert!(dialog.try_commit(SaveAsCommit::Save, None));
    }

    #[test]
    fn a_filename_that_is_no_file_in_the_scenes_folder_has_no_path() {
        let mut dialog = SaveAsDialog::new("main");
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
