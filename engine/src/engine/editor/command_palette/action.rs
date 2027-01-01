//! What a dialog, a key or the command palette asks the editor to do, as plain data: the panels
//! are drawn while the editor is borrowed, so it acts after them.

use crate::engine::editor::menu_bar::MenuAction;
use crate::engine::editor::scene_tab::SceneId;
use crate::engine::editor::scene_template::SceneTemplate;
use crate::engine::editor::secondary_kind::SecondaryWindowKind;
use crate::engine::editor::theme::Density;
use crate::engine::rendering::rendering_3d::DebugView;

/// All that the editor's `handle_editor_action` does.
#[derive(Clone, Debug)]
pub enum EditorAction {
    // --- File ---
    NewScene(SceneTemplate),
    /// Ask which one.
    OpenScene,
    /// Content-relative.
    OpenSceneFile(String),
    OpenStartScreen,
    SaveScene,
    SaveAll,
    SaveSceneAs(Option<std::path::PathBuf>),
    Quit,

    // --- Edit ---
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Duplicate,
    Delete,
    /// Makes plain entities of the instance with this id in this scene, which loses these
    /// changes.
    UnlinkPrefab(SceneId, uuid::Uuid, Vec<String>),

    // --- View ---
    ToggleHierarchy,
    ToggleInspector,
    ToggleAssetBrowser,
    ToggleConsole,
    ToggleProfiler,
    ToggleBottomPanel,
    ToggleFullSize,
    /// The Landscape mode of the viewport.
    ToggleSculpting,
    ResetLayoutToDefault,
    /// After the question: every kind of document.
    ResetAllLayouts,
    SwitchDensity(Density),
    /// What is in the menu bar only.
    Menu(MenuAction),

    // --- Selection ---
    SelectAll,
    DeselectAll,
    FocusSelection,
    /// Ask which one.
    FindEntity,
    /// Select it, and go to it in the hierarchy.
    ShowEntity(hecs::Entity),

    // --- Play ---
    TogglePlayMode,
    TogglePause,
    ToggleEject,
    /// One frame of a game that is paused.
    StepFrame,
    RestartFromEditState,

    // --- Render ---
    SwitchDebugView(DebugView),
    ToggleWireframe,
    ToggleGrid,
    ToggleGizmos,
    ToggleCollision,

    // --- Asset ---
    ReimportSelected,
    ShowInExplorer,
    /// As a double-click in the asset browser does. Content-relative.
    OpenAsset(String),

    // --- Engine ---
    ReloadAllShaders,
    OpenProjectSettings,

    // --- Editor window lifecycle ---
    SaveAndClose(CloseTarget),
    DiscardAndClose(CloseTarget),

    // --- What an editor left that crashed: open it, delete it, or ask again at the next start ---
    RestoreLeftWork,
    DeleteLeftWork,
    KeepLeftWork,
}

/// What a "save changes?" dialog is about to close.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseTarget {
    /// Nothing: everything is saved and stays open.
    Nothing,
    /// The whole application.
    App,
    /// Save all except the files explicitly unchecked, even across a Save As prompt.
    AppExcept(Vec<SaveFile>),
    Scene(SceneId),
    /// An asset document: the editor that holds it, and its key there.
    Document {
        kind: SecondaryWindowKind,
        key: String,
    },
}

/// Stable across tab switches, name changes and a Save As while exiting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveFile {
    Scene(SceneId),
    Document(SecondaryWindowKind, String),
    Project,
    Input,
}
