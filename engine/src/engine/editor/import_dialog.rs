//! Model import dialog state — settings/preview/action model.
//!
//! Shown when model files (FBX, OBJ, glTF) are dropped onto the editor.
//! Follows the same `Option<DialogState>` pattern as `DeleteConfirmation`.
//! The old rendering fn was removed; the crusty analog lives in
//! `dialogs_crusty::import_dialog_panel`.

use crate::engine::assets::asset_source::folder_in_content;
use crate::engine::assets::mesh_import::{MeshImportSettings, UpAxis};
use crate::engine::math::axes::FROM_Z_UP_READ_AS_Y_UP;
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

/// What is taken from the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportWhat {
    All,
    Mesh,
    Animations,
}

impl ImportWhat {
    pub const ALL: [Self; 3] = [Self::All, Self::Mesh, Self::Animations];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Mesh and animations",
            Self::Mesh => "Mesh",
            Self::Animations => "Animations",
        }
    }
}

/// The unit that the file is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileUnit {
    Metres,
    Centimetres,
    Custom,
}

impl FileUnit {
    pub const ALL: [Self; 3] = [Self::Metres, Self::Centimetres, Self::Custom];

    pub fn label(self) -> &'static str {
        match self {
            Self::Metres => "Metres",
            Self::Centimetres => "Centimetres",
            Self::Custom => "Custom",
        }
    }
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
    /// The scale is typed as a number, also if it is that of a unit.
    pub has_own_scale: bool,
    /// The folder below the content folder that they are copied to, as it is typed.
    pub target_folder: String,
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
            has_own_scale: false,
            target_folder: target_folder.to_string_lossy().replace('\\', "/"),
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

    /// The folder that they go to. `None` if it is not in the content folder.
    pub fn folder(&self) -> Option<String> {
        folder_in_content(&self.target_folder)
    }

    /// Where the current file goes, below the content folder.
    pub fn target(&self) -> Option<String> {
        let name = self.current_file_name();
        Some(match self.folder()?.as_str() {
            "" => name,
            folder => format!("{folder}/{name}"),
        })
    }

    pub fn what(&self) -> ImportWhat {
        match (
            self.settings.animation_only,
            self.settings.import_animations,
        ) {
            (true, _) => ImportWhat::Animations,
            (false, true) => ImportWhat::All,
            (false, false) => ImportWhat::Mesh,
        }
    }

    pub fn set_what(&mut self, what: ImportWhat) {
        self.settings.animation_only = what == ImportWhat::Animations;
        self.settings.import_animations = what != ImportWhat::Mesh;
    }

    pub fn unit(&self) -> FileUnit {
        match self.settings.scale {
            _ if self.has_own_scale => FileUnit::Custom,
            1.0 => FileUnit::Metres,
            0.01 => FileUnit::Centimetres,
            _ => FileUnit::Custom,
        }
    }

    pub fn set_unit(&mut self, unit: FileUnit) {
        self.has_own_scale = unit == FileUnit::Custom;
        match unit {
            FileUnit::Metres => self.settings.scale = 1.0,
            FileUnit::Centimetres => self.settings.scale = 0.01,
            FileUnit::Custom => {}
        }
    }

    /// How high the model is in the game, in metres. A wrong unit or a wrong axis shows here.
    pub fn height(&self) -> Option<f32> {
        let size = self.preview.as_ref()?.size;
        let size = match self.settings.up_axis {
            UpAxis::YUp => size,
            UpAxis::ZUp => FROM_Z_UP_READ_AS_Y_UP.abs() * size,
        };
        (size != Vec3::ZERO).then_some(size.z * self.settings.scale)
    }

    /// The unit that the file is more likely in, and why, if the model has a strange size.
    pub fn other_unit(&self) -> Option<(&'static str, FileUnit)> {
        let height = self.height()?;
        match self.unit() {
            FileUnit::Metres if height >= 50.0 => Some((
                "Very high. Is the file in centimetres?",
                FileUnit::Centimetres,
            )),
            FileUnit::Centimetres if height <= 0.05 => {
                Some(("Very small. Is the file in metres?", FileUnit::Metres))
            }
            _ => None,
        }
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
            count => Some(format!("{} {one}s", group_digits(count as u64))),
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
            size: Vec3::new(1.0, 2.0, 3.0),
        });
        let words =
            "FBX \u{b7} 2 meshes \u{b7} 1\u{2009}000\u{2009}000 triangles \u{b7} 1 material \u{b7} 1 clip";
        assert_eq!(state.contents(), words);
        assert_eq!(state.height(), Some(3.0));
        state.set_unit(FileUnit::Centimetres);
        assert_eq!(state.height(), Some(0.03));
        assert_eq!(state.other_unit().map(|it| it.1), Some(FileUnit::Metres));
        state.set_unit(FileUnit::Metres);
        assert_eq!(state.other_unit(), None);
    }

    #[test]
    fn a_typed_scale_stays_a_typed_one() {
        let mut state = ImportDialogState::new(vec!["Tree.fbx".into()], "models".into());
        assert_eq!(state.unit(), FileUnit::Metres);
        state.set_unit(FileUnit::Custom);
        assert_eq!(
            (state.unit(), state.settings.scale),
            (FileUnit::Custom, 1.0)
        );
        for what in ImportWhat::ALL {
            state.set_what(what);
            assert_eq!(state.what(), what);
        }
        assert_eq!(state.target().as_deref(), Some("models/Tree.fbx"));
        state.target_folder = "/tmp".into();
        assert_eq!(state.target(), None);
    }
}
