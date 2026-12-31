//! Model import dialog state — settings/preview/action model.
//!
//! Shown when model files (FBX, OBJ, glTF) are dropped onto the editor.
//! Follows the same `Option<DialogState>` pattern as `DeleteConfirmation`.
//! The old rendering fn was removed; the crusty analog lives in
//! `dialogs_crusty::import_dialog_panel`.

use crate::engine::assets::mesh_import::MeshImportSettings;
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
    /// The folder below the content folder that they are copied to.
    pub target_folder: PathBuf,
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
            target_folder,
            preview: None,
            preview_attempted: false,
        }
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
        let count = |count: usize, one: &str| match count {
            0 => None,
            1 => Some(format!("1 {one}")),
            count => Some(format!("{} {one}s", with_gaps(count))),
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

/// `1234567` as `1 234 567`.
fn with_gaps(number: usize) -> String {
    let digits = number.to_string();
    let mut shown = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            shown.push(' ');
        }
        shown.push(digit);
    }
    shown
}

/// Result from rendering the import dialog.
pub enum ImportDialogAction {
    /// No action taken (dialog still open).
    None,
    /// User cancelled the import.
    Cancel,
    /// User confirmed import for the current file.
    Import,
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
        });
        let words =
            "FBX \u{b7} 2 meshes \u{b7} 1 000 000 triangles \u{b7} 1 material \u{b7} 1 clip";
        assert_eq!(state.contents(), words);
    }
}
