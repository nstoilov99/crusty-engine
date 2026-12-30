//! Editor action enum and central dispatcher.
//!
//! All editor commands route through `EditorAction` → `dispatch_action`.
//! This avoids closure-vs-borrow-checker issues by keeping actions as plain data.

use crate::engine::editor::scene_tab::SceneId;
use crate::engine::editor::scene_template::SceneTemplate;
use crate::engine::editor::secondary_kind::SecondaryWindowKind;
use crate::engine::editor::theme::Density;
use crate::engine::rendering::rendering_3d::DebugView;

/// All possible editor actions. Each command palette entry, menu item, context
/// menu option, and keyboard shortcut maps to one of these variants.
///
/// Step 7 fills in the `dispatch_action` match arms for every variant.
/// Until then, unhandled variants log a warning.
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
    ResetLayoutToDefault,
    SwitchDensity(Density),
    ToggleDevShowcase,

    // --- Selection ---
    SelectAll,
    DeselectAll,
    FocusSelection,
    FindEntityByName,

    // --- Play ---
    TogglePlayMode,
    ToggleEject,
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
    RevealInAssetBrowser,

    // --- Engine ---
    ReloadAllShaders,
    OpenProjectSettings,

    // --- Graph editor (Task 40) — act on the focused graph tab ---
    GraphSaveGraph,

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
    Scene(SceneId),
    /// An asset document: the editor that holds it, and its key there.
    Document {
        kind: SecondaryWindowKind,
        key: String,
    },
}

/// Central dispatcher. Single big match; handlers have full mutable access
/// to `EditorServices` and `GameWorld`.
///
/// Step 7 fills in every match arm. Steps 3-5 route context-menu actions
/// through this immediately; until Step 7 handles them, they log a warning.
pub fn dispatch_action(
    action: EditorAction,
    _services: &mut crate::engine::editor::services::EditorServices,
    _world: &mut crate::engine::ecs::game_world::GameWorld,
) {
    // Variants will be implemented as the steps that need them land.
    // Step 7 fills in every arm and removes this catch-all.
    let _ = (_services, _world);
    log::warn!("EditorAction not yet handled: {action:?}");
}
