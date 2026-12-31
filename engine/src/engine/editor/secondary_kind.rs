//! Editor tab / editor-window kind tag.
//!
//! Formerly lived in `secondary_window.rs` (deleted along with the old
//! secondary-OS-window system). The enum survives because `EditorAction`
//! and per-editor save/dirty state key off it.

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
}

impl AssetDocKind {
    const ALL: [Self; 1] = [Self::Material];

    pub fn name(self) -> &'static str {
        match self {
            Self::Material => "Material",
        }
    }

    /// Before the path in the id of its tab.
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Material => "material",
        }
    }

    pub fn of_prefix(prefix: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.prefix() == prefix)
    }
}
