//! Editor tab / editor-window kind tag.
//!
//! Formerly lived in `secondary_window.rs` (deleted along with the old
//! secondary-OS-window system). The enum survives because `EditorAction`
//! and per-editor save/dirty state key off it.

use crate::engine::assets::asset_type::AssetType;

/// Which editor slice a per-file save/close request targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecondaryWindowKind {
    Mesh,
    Graph,
    /// A `.curve` document editor (45-A P8b).
    Curve,
    /// A `.blendspace` document editor (Task 41.5).
    BlendSpace,
    /// A `.table` document editor.
    Table,
    /// A file with a viewer of its own that needs no other panel.
    Asset(AssetDocKind),
    /// A plugin-contributed panel (Task 39.8 D6), keyed by panel id.
    Plugin,
}

impl SecondaryWindowKind {
    /// What the editor calls a document of this kind; `None` for the kinds
    /// that hold no document.
    pub fn document_name(self) -> Option<&'static str> {
        match self {
            Self::Mesh => Some("Mesh"),
            Self::Graph => Some("Graph"),
            Self::Curve => Some("Curve"),
            Self::BlendSpace => Some("Blend Space"),
            Self::Table => Some("Table"),
            Self::Asset(kind) => Some(kind.name()),
            Self::Plugin => None,
        }
    }
}

/// What the tab of an asset shows.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum AssetDocKind {
    /// Of a `.material` or a `.matinst`.
    Material,
    Texture,
    Sound,
    /// The clips of an `.anim` or of a model, with their markers.
    Clip,
}

impl AssetDocKind {
    const ALL: [Self; 4] = [Self::Material, Self::Texture, Self::Sound, Self::Clip];

    /// The viewer of assets of this type.
    pub fn of_asset(asset: AssetType) -> Option<Self> {
        match asset {
            AssetType::Material => Some(Self::Material),
            AssetType::Texture => Some(Self::Texture),
            AssetType::Audio => Some(Self::Sound),
            // One with a mesh in it opens as that.
            AssetType::Animation | AssetType::Model => Some(Self::Clip),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Material => "Material",
            Self::Texture => "Texture",
            Self::Sound => "Sound",
            Self::Clip => "Animation Clip",
        }
    }

    /// Before the path in the id of its tab.
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Material => "material",
            Self::Texture => "texture",
            Self::Sound => "sound",
            Self::Clip => "clip",
        }
    }

    pub fn of_prefix(prefix: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.prefix() == prefix)
    }
}
