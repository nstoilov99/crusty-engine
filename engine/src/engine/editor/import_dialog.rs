//! Model import dialog state — settings/preview/action model.
//!
//! Shown when model files (FBX, OBJ, glTF) are dropped onto the editor.
//! Follows the same `Option<DialogState>` pattern as `DeleteConfirmation`.
//! The old rendering fn was removed; the crusty analog lives in
//! `dialogs_crusty::import_dialog_panel`.

use crate::engine::assets::asset_source::{folder_in_content, folder_shown};
use crate::engine::assets::mesh_import::MeshImportSettings;
use crusty_gui::widgets::group_digits;
use glam::Vec3;
use std::path::PathBuf;

/// Preview information extracted from the source model.
#[derive(Debug, Clone)]
pub struct ImportPreview {
    pub mesh_count: usize,
    pub total_vertices: u32,
    pub total_indices: u32,
    pub material_count: usize,
    pub bone_count: usize,
    pub animation_count: usize,
    /// How long, wide and high it is as the file has it, if Y is up in it.
    pub size: Vec3,
}

/// State for the model import dialog.
#[derive(Debug, Clone)]
pub struct ImportDialogState {
    /// Source files being imported.
    pub source_files: Vec<PathBuf>,
    /// Index of the file currently being configured.
    pub current_file_index: usize,
    /// Import settings (shared for all files in batch, user can adjust).
    pub settings: MeshImportSettings,
    /// The folder below the content folder that they are copied to, as it is typed.
    pub target_folder: String,
    /// What the one file is called there, without its ending, if that is not the usual name.
    pub name: Option<String>,
    pub(crate) replace: super::import_name::ReplacePrompt,
    /// Preview info (populated lazily on first render).
    pub preview: Option<ImportPreview>,
    /// Whether preview loading has been attempted.
    pub preview_attempted: bool,
}

impl ImportDialogState {
    /// Create a new import dialog for the given source files.
    pub fn new(source_files: Vec<PathBuf>, target_folder: PathBuf) -> Self {
        Self {
            source_files,
            current_file_index: 0,
            settings: MeshImportSettings::default(),
            target_folder: folder_shown(&target_folder.to_string_lossy()),
            name: None,
            replace: Default::default(),
            preview: None,
            preview_attempted: false,
        }
    }

    /// Only the confirmation button submits an import while a replacement is pending.
    pub fn take_replacement(&mut self) -> Option<crate::engine::assets::import::Replacement> {
        self.replace.pending.take()
    }

    /// Get the current source file being configured.
    pub fn current_file(&self) -> Option<&PathBuf> {
        self.source_files.get(self.current_file_index)
    }

    /// Get the display name of the current file.
    pub fn current_file_name(&self) -> String {
        self.current_file()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Unknown".to_string())
    }

    /// The folder that they go to. `None` if it is not in the content folder.
    pub fn folder(&self) -> Option<String> {
        folder_in_content(&self.target_folder)
    }

    /// Where a file with this name goes, below the content folder.
    pub fn target(&self, name: &str) -> Option<String> {
        Some(match self.folder()?.as_str() {
            "" => name.to_string(),
            folder => format!("{folder}/{name}"),
        })
    }

    fn format_name(&self) -> &'static str {
        let extension = self.current_file().and_then(|file| file.extension());
        let extension = extension.unwrap_or_default().to_ascii_lowercase();
        match extension.to_str() {
            Some("gltf" | "glb") => "glTF",
            Some("obj") => "OBJ",
            Some("fbx") => "FBX",
            _ => "Unknown format",
        }
    }

    /// What is in the file, in one line.
    pub fn contents(&self) -> String {
        let Some(preview) = &self.preview else {
            return self.format_name().to_string();
        };
        // In a line of words the groups of a number have a comma: the thin space of the
        // tables is one pixel wide in this face, and "49112" is what one reads.
        let grouped = |count: usize| group_digits(count as u64).replace('\u{2009}', ",");
        let count = |count: usize, one: &str| match count {
            0 => None,
            1 => Some(format!("1 {one}")),
            count => Some(format!("{} {one}s", grouped(count))),
        };
        let parts = [
            Some(self.format_name().to_string()),
            count(preview.mesh_count, "mesh").map(|it| it.replace("meshs", "meshes")),
            count(preview.total_indices as usize / 3, "triangle"),
            count(preview.material_count, "material"),
            count(preview.bone_count, "bone"),
            count(preview.animation_count, "clip"),
        ];
        let parts: Vec<String> = parts.into_iter().flatten().collect();
        parts.join(" \u{b7} ")
    }
}

/// Result from rendering the import dialog.
pub enum ImportDialogAction {
    /// No action taken (dialog still open).
    None,
    /// User cancelled the import.
    Cancel,
    /// The user wants the files. One that is alone gets this name.
    Import(Option<String>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_is_in_the_file() {
        let mut state = ImportDialogState::new(vec!["a/Tree.FBX".into()], PathBuf::new());
        assert_eq!(state.contents(), "FBX");
        state.preview = Some(ImportPreview {
            mesh_count: 2,
            total_vertices: 9,
            total_indices: 3_000_000,
            material_count: 1,
            bone_count: 0,
            animation_count: 1,
            size: Vec3::new(1.0, 2.0, 3.0),
        });
        let words =
            "FBX \u{b7} 2 meshes \u{b7} 1,000,000 triangles \u{b7} 1 material \u{b7} 1 clip";
        assert_eq!(state.contents(), words);
    }

    #[test]
    fn a_file_goes_into_the_content_folder_alone() {
        let mut state = ImportDialogState::new(vec!["Tree.fbx".into()], "models".into());
        assert_eq!(state.target("Tree.fbx").as_deref(), Some("models/Tree.fbx"));
        state.target_folder = "/tmp".into();
        assert_eq!(state.target("Tree.fbx"), None);
    }
}
