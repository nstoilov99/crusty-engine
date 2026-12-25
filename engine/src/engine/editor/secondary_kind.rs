//! Editor tab / editor-window kind tag.
//!
//! Formerly lived in `secondary_window.rs` (deleted along with the old
//! secondary-OS-window system). The enum survives because `EditorAction`
//! and per-editor save/dirty state key off it.
//!
//! The variants historically named individual secondary-window kinds; some
//! (Hierarchy, Inspector, AssetBrowser, Console, Profiler, InputSettings)
//! were only ever meaningful as OS windows and are now unused. Kept for the
//! `EditorAction` payload's stable shape.

/// Which editor slice a per-file save/close request targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecondaryWindowKind {
    Mesh,
    Graph,
    /// A `.curve` document editor (45-A P8b).
    Curve,
    /// A `.blendspace` document editor (Task 41.5).
    BlendSpace,
    Hierarchy,
    Inspector,
    AssetBrowser,
    Console,
    Profiler,
    InputSettings,
    InputAction,
    InputContext,
    /// A plugin-contributed panel (Task 39.8 D6), keyed by panel id.
    Plugin,
    #[cfg(feature = "editor-debug")]
    IconInspector,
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
            Self::InputAction => Some("Input Action"),
            Self::InputContext => Some("Mapping Context"),
            Self::Hierarchy
            | Self::Inspector
            | Self::AssetBrowser
            | Self::Console
            | Self::Profiler
            | Self::InputSettings
            | Self::Plugin => None,
            #[cfg(feature = "editor-debug")]
            Self::IconInspector => None,
        }
    }
}
