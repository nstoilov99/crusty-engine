//! Editor menu-bar and toolbar action enum.
//!
//! The old menu-bar rendering fns were removed; the crusty analog lives in
//! `menu_bar_crusty`. This file now only exports the `MenuAction` enum shared
//! between both paths.

#[cfg(feature = "editor")]
use super::dock_crusty::LayoutName;
use super::new_entity::NewEntity;
use super::scene_template::SceneTemplate;
#[cfg(feature = "editor")]
use super::start_screen_crusty::Sample;
#[cfg(feature = "editor")]
use super::EditorTab;

/// Actions that can be triggered from the menu bar and the main toolbar
#[derive(Debug, Clone, PartialEq)]
pub enum MenuAction {
    /// No action
    None,
    /// Create a scene that starts with this
    NewScene(SceneTemplate),
    /// Choose a scene of the project to open
    OpenScene,
    /// Open the scene at this content-relative path
    OpenSceneFile(String),
    /// Open a sample's scene, and its graph
    #[cfg(feature = "editor")]
    OpenSample(&'static Sample),
    /// Show the start screen
    OpenStartScreen,
    /// Forget the scenes of Open Recent
    ClearRecentScenes,
    /// End the build that runs
    StopBuild,
    /// Show what the components are for
    OpenComponentHelp,
    /// Save the current scene
    SaveScene,
    /// Ask for a name and save the current scene under it
    SaveSceneAs,
    /// Save what Ctrl+S saves: the focused document, else the scene
    Save,
    /// Save everything that is unsaved
    SaveAll,
    /// Bring this open tab to the front
    #[cfg(feature = "editor")]
    ShowTab(EditorTab),
    /// Add an entity to the scene, in front of the camera
    AddEntity(NewEntity),
    /// Open the command palette
    OpenCommandPalette,
    /// Open the command palette with these words in its search
    SearchCommands(String),
    /// Cook the current scene's static collision
    CookCollision,
    /// Exit the application
    Exit,
    /// Undo the last action
    Undo,
    /// Redo the last undone action
    Redo,
    /// Cut the selected entity subtree to the entity clipboard
    Cut,
    /// Copy the selected entity subtree to the entity clipboard
    Copy,
    /// Paste the entity clipboard as sibling of the selection
    Paste,
    /// Duplicate the selected entity
    Duplicate,
    /// Delete the selected entity
    Delete,
    /// Give the selected entity another name, in the Hierarchy
    Rename,
    /// Select every entity of the scene
    SelectAll,
    /// Choose an entity by its name
    FindEntity,
    /// Open the Editor Preferences window (user-local settings)
    OpenEditorPreferences,
    /// Open the Project Settings window (project.ron)
    OpenProjectSettings,
    /// Open Editor Preferences at the Keyboard Shortcuts category.
    OpenKeyboardShortcuts,
    /// Open Project Settings at the Plugin Manager (39.8 P6b).
    OpenPlugins,
    /// Reset the active layout profile to its default
    ResetLayout,
    /// Reset every layout profile to its default
    ResetAllLayouts,
    /// Lay the side panels out as this layout
    #[cfg(feature = "editor")]
    ChooseLayout(LayoutName),
    /// Ask for a name and keep the panels as they are under it
    SaveLayoutAs,
    /// Forget a layout the user saved
    DeleteLayout(String),
    /// Enter play mode (Edit -> Playing)
    Play,
    /// Pause play mode (Playing -> Paused)
    Pause,
    /// Resume play mode (Paused -> Playing)
    Resume,
    /// Stop play mode and restore snapshot (Playing|Paused -> Edit)
    Stop,
    /// Leave the game's camera and input while it runs, or go back to them
    ToggleEject,
    /// Rebuild all registered shader pipelines from source.
    RebuildShaders,
}
