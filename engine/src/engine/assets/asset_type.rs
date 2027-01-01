//! Asset type classification
//!
//! Defines the different categories of assets supported by the engine.
//! Used for filtering, icon display, and import pipeline routing.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Classification of asset types supported by the engine
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AssetType {
    /// Image textures (PNG, JPG, JPEG, TGA, BMP)
    Texture,
    /// 3D models — source formats (GLTF, GLB, OBJ, FBX)
    Model,
    /// Native preprocessed mesh (.mesh)
    Mesh,
    /// Animation clips (.anim)
    Animation,
    /// Scene files (*.scene; legacy *.scene.ron)
    Scene,
    /// Material definitions (*.material / *.matinst; legacy *.ron suffix)
    Material,
    /// Audio files (WAV, OGG, MP3)
    Audio,
    /// Shader files (GLSL, VERT, FRAG, COMP)
    Shader,
    /// Prefab entity templates (*.prefab; legacy *.prefab.ron)
    Prefab,
    /// What each key does (*.input): Project Settings ▸ Input edits it
    Input,
    /// Node graph documents (*.graph) and reusable subgraphs (*.subgraph)
    Graph,
    /// Animation state-machine graphs (*.animgraph) — Task 41. Its own type
    /// (not `Graph`) so the browser colors it with the animation family and
    /// the editor opens it with the animation node library.
    AnimGraph,
    /// Float-track curves (*.curve) — Timeline tracks today, animation
    /// channels when Task 41 grows the same asset.
    Curve,
    /// Blend spaces (*.blendspace) - Task 41.5: clips placed on one or two
    /// parameter axes; the animation family, like `.animgraph` and `.curve`.
    BlendSpace,
    /// Rows of game data (*.table), such as abilities
    Table,
    /// Unknown or unsupported file type
    #[default]
    Unknown,
}

impl AssetType {
    /// Those that a field marked `asset = "…"` can name. None for a file that the
    /// asset browser does not know, such as a script.
    pub fn of_field(asset: &str) -> &'static [Self] {
        match asset {
            "mesh" => &[Self::Mesh, Self::Model],
            "material" => &[Self::Material],
            "texture" => &[Self::Texture],
            "audio" => &[Self::Audio],
            "graph" => &[Self::Graph],
            "animgraph" => &[Self::AnimGraph],
            _ => &[],
        }
    }

    /// Determine asset type from file extension
    pub fn from_extension(ext: &str) -> Self {
        match ext.to_lowercase().as_str() {
            // Textures
            "png" | "jpg" | "jpeg" | "tga" | "bmp" | "dds" => AssetType::Texture,
            // 3D Models (source)
            "gltf" | "glb" | "obj" | "fbx" => AssetType::Model,
            // Native mesh (preprocessed)
            "mesh" => AssetType::Mesh,
            // Animation clips
            "anim" => AssetType::Animation,
            // Audio
            "wav" | "ogg" | "mp3" | "flac" => AssetType::Audio,
            // Shaders
            "glsl" | "vert" | "frag" | "comp" | "spv" => AssetType::Shader,
            // Engine-owned RON assets: the final dot-segment is the type
            // discriminator (`foo.test.material` is still a material).
            "scene" => AssetType::Scene,
            "material" | "matinst" => AssetType::Material,
            "prefab" => AssetType::Prefab,
            "input" => AssetType::Input,
            "graph" | "subgraph" => AssetType::Graph,
            "animgraph" => AssetType::AnimGraph,
            "curve" => AssetType::Curve,
            "blendspace" => AssetType::BlendSpace,
            "table" => AssetType::Table,
            // Legacy RON files - refined by filename pattern in from_path
            "ron" => AssetType::Unknown,
            _ => AssetType::Unknown,
        }
    }

    /// Determine asset type from full path, including filename patterns
    pub fn from_path(path: &Path) -> Self {
        let filename = path.file_name().and_then(|n| n.to_str()).unwrap_or("");

        // Legacy multi-segment RON patterns (`<name>.<type>.ron`); deprecated
        // in favor of `<name>.<type>` — see the migration script in tools/.
        if filename.ends_with(".scene.ron") {
            return AssetType::Scene;
        }
        if filename.ends_with(".material.ron") || filename.ends_with(".matinst.ron") {
            return AssetType::Material;
        }
        if filename.ends_with(".prefab.ron") {
            return AssetType::Prefab;
        }
        // Fall back to extension-based detection
        path.extension()
            .and_then(|e| e.to_str())
            .map(Self::from_extension)
            .unwrap_or(AssetType::Unknown)
    }

    /// What the user reads for it, everywhere. For a file see [`name_of`](Self::name_of).
    pub fn display_name(&self) -> &'static str {
        match self {
            AssetType::Texture => "Texture",
            AssetType::Model => "Model",
            AssetType::Mesh => "Mesh",
            AssetType::Animation => "Animation Clip",
            AssetType::Scene => "Scene",
            AssetType::Material => "Material",
            AssetType::Audio => "Sound",
            AssetType::Shader => "Shader",
            AssetType::Prefab => "Prefab",
            AssetType::Input => "Input",
            AssetType::Graph => "Script Graph",
            AssetType::AnimGraph => "Animation Graph",
            AssetType::Curve => "Curve",
            AssetType::BlendSpace => "Blend Space",
            AssetType::Table => "Table",
            AssetType::Unknown => "Unknown",
        }
    }

    /// What there is of the file at `path`: as [`display_name`](Self::display_name), but a
    /// Material Instance is told from a Material.
    pub fn name_of(path: &str) -> &'static str {
        match is_material_instance(path) {
            true => "Material Instance",
            false => Self::from_path(Path::new(path)).display_name(),
        }
    }

    /// Several of it, in the middle of a sentence: `Search sounds`.
    pub fn plural(&self) -> &'static str {
        match self {
            AssetType::Texture => "textures",
            AssetType::Model | AssetType::Mesh => "meshes",
            AssetType::Animation => "animations",
            AssetType::Scene => "scenes",
            AssetType::Material => "materials",
            AssetType::Audio => "sounds",
            AssetType::Shader => "shaders",
            AssetType::Prefab => "prefabs",
            AssetType::Input => "input files",
            AssetType::Graph => "script graphs",
            AssetType::AnimGraph => "animation graphs",
            AssetType::Curve => "curves",
            AssetType::BlendSpace => "blend spaces",
            AssetType::Table => "tables",
            AssetType::Unknown => "assets",
        }
    }

    /// Its icon: a file stem in `engine/icons`. For a file see [`icon_of`](Self::icon_of).
    pub fn icon(&self) -> &'static str {
        match self {
            AssetType::Texture => "texture",
            AssetType::Model => "model",
            AssetType::Mesh => "mesh",
            AssetType::Animation => "animation",
            AssetType::Scene => "scene",
            AssetType::Material => "material",
            AssetType::Audio => "audio",
            AssetType::Shader => "shader",
            AssetType::Prefab => "prefab",
            AssetType::Input => "input-mapping",
            AssetType::Graph => "graph",
            AssetType::AnimGraph => "anim-graph",
            AssetType::Curve => "curve",
            AssetType::BlendSpace => "blend-space",
            AssetType::Table => "table",
            AssetType::Unknown => "file",
        }
    }

    /// The icon of the file at `path`, where a Material Instance has its own.
    pub fn icon_of(path: &str) -> &'static str {
        match is_material_instance(path) {
            true => "material-instance",
            false => Self::from_path(Path::new(path)).icon(),
        }
    }

    /// Get file extensions associated with this asset type
    pub fn extensions(&self) -> &'static [&'static str] {
        match self {
            AssetType::Texture => &["png", "jpg", "jpeg", "tga", "bmp", "dds"],
            AssetType::Model => &["gltf", "glb", "obj", "fbx"],
            AssetType::Mesh => &["mesh"],
            AssetType::Animation => &["anim"],
            AssetType::Scene => &["scene"],
            AssetType::Material => &["material", "matinst"],
            AssetType::Audio => &["wav", "ogg", "mp3", "flac"],
            AssetType::Shader => &["glsl", "vert", "frag", "comp", "spv"],
            AssetType::Prefab => &["prefab"],
            AssetType::Input => &["input"],
            AssetType::Graph => &["graph", "subgraph"],
            AssetType::AnimGraph => &["animgraph"],
            AssetType::Curve => &["curve"],
            AssetType::BlendSpace => &["blendspace"],
            AssetType::Table => &["table"],
            AssetType::Unknown => &[],
        }
    }

    /// Get all defined asset types (excluding Unknown)
    pub fn all() -> &'static [AssetType] {
        &[
            AssetType::Texture,
            AssetType::Model,
            AssetType::Mesh,
            AssetType::Animation,
            AssetType::Scene,
            AssetType::Material,
            AssetType::Audio,
            AssetType::Shader,
            AssetType::Prefab,
            AssetType::Input,
            AssetType::Graph,
            AssetType::AnimGraph,
            AssetType::Curve,
            AssetType::BlendSpace,
            AssetType::Table,
        ]
    }

    /// Check if this asset type can be dragged into the viewport
    pub fn is_viewport_droppable(&self) -> bool {
        matches!(self, AssetType::Model | AssetType::Mesh | AssetType::Prefab)
    }

    /// Check if this asset type has a thumbnail preview
    pub fn has_thumbnail(&self) -> bool {
        matches!(
            self,
            AssetType::Texture
                | AssetType::Model
                | AssetType::Mesh
                | AssetType::Animation
                | AssetType::Material
                | AssetType::Scene
        )
    }
}

fn is_material_instance(path: &str) -> bool {
    path.ends_with(".matinst") || path.ends_with(".matinst.ron")
}

impl std::fmt::Display for AssetType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.display_name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_from_extension() {
        assert_eq!(AssetType::from_extension("png"), AssetType::Texture);
        assert_eq!(AssetType::from_extension("PNG"), AssetType::Texture);
        assert_eq!(AssetType::from_extension("gltf"), AssetType::Model);
        assert_eq!(AssetType::from_extension("glb"), AssetType::Model);
        assert_eq!(AssetType::from_extension("mesh"), AssetType::Mesh);
        assert_eq!(AssetType::from_extension("wav"), AssetType::Audio);
        assert_eq!(AssetType::from_extension("xyz"), AssetType::Unknown);
        assert_eq!(
            AssetType::from_extension("blendspace"),
            AssetType::BlendSpace
        );
        assert_eq!(AssetType::BlendSpace.extensions(), &["blendspace"]);
    }

    #[test]
    fn a_material_instance_has_a_name_and_an_icon_of_its_own() {
        assert_eq!(AssetType::name_of("m/red.matinst"), "Material Instance");
        assert_eq!(AssetType::icon_of("m/red.matinst"), "material-instance");
        assert_eq!(AssetType::name_of("m/red.material"), "Material");
        assert_eq!(AssetType::icon_of("s/step.wav"), "audio");
    }

    #[test]
    fn test_from_path() {
        assert_eq!(
            AssetType::from_path(Path::new("assets/textures/diffuse.png")),
            AssetType::Texture
        );
        // Legacy multi-segment scheme
        assert_eq!(
            AssetType::from_path(Path::new("assets/scenes/main.scene.ron")),
            AssetType::Scene
        );
        assert_eq!(
            AssetType::from_path(Path::new("assets/materials/metal.material.ron")),
            AssetType::Material
        );
        // Single-segment scheme: final dot-segment is the discriminator
        assert_eq!(
            AssetType::from_path(Path::new("assets/scenes/main.scene")),
            AssetType::Scene
        );
        assert_eq!(
            AssetType::from_path(Path::new("assets/materials/metal.material")),
            AssetType::Material
        );
        assert_eq!(
            AssetType::from_path(Path::new("assets/materials/foo.test.material")),
            AssetType::Material
        );
        assert_eq!(
            AssetType::from_path(Path::new("assets/materials/red.matinst")),
            AssetType::Material
        );
        assert_eq!(
            AssetType::from_path(Path::new("input/default.input")),
            AssetType::Input
        );
        assert_eq!(
            AssetType::from_path(Path::new("graphs/damage.graph")),
            AssetType::Graph
        );
        assert_eq!(
            AssetType::from_path(Path::new("graphs/lib/calc.subgraph")),
            AssetType::Graph
        );
        assert_eq!(
            AssetType::from_path(Path::new("graphs/duck.animgraph")),
            AssetType::AnimGraph
        );
        // Mesh sidecars stay hidden; binary meshes classify as Mesh
        assert_eq!(
            AssetType::from_path(Path::new("models/duck.glb.import")),
            AssetType::Unknown
        );
        assert_eq!(
            AssetType::from_path(Path::new("models/duck.mesh")),
            AssetType::Mesh
        );
    }
}
