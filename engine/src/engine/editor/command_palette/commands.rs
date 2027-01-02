//! What the command palette can do, whatever is open.

use super::EditorAction;
use crate::engine::editor::keymap::{Action, Keymap};
use crate::engine::editor::menu_bar::MenuAction;
use crate::engine::editor::scene_template::SceneTemplate;
use crate::engine::editor::theme::Density;
use crate::engine::rendering::rendering_3d::DebugView;
use crate::engine::utils::file_manager::REVEAL_LABEL;

pub(super) struct Command {
    /// The user's list of recent ones has it: never give a command that shipped another one.
    pub id: String,
    pub group: &'static str,
    pub name: String,
    /// More words that find it.
    pub keywords: &'static str,
    pub keys: Keys,
    pub action: EditorAction,
}

/// What does the same.
#[derive(Clone, Copy)]
pub(super) enum Keys {
    None,
    Fixed(&'static str),
    Map(Action),
}

impl Keys {
    pub fn label(self, keymap: &Keymap) -> String {
        match self {
            Self::None => String::new(),
            Self::Fixed(keys) => keys.into(),
            Self::Map(action) => keymap.chord_label(action).unwrap_or_default(),
        }
    }
}

/// The keys of [`DebugView::ALL`] in the viewport, in its order.
const VIEW_KEYS: [&str; DebugView::ALL.len()] = ["0", "2", "3", "4", "5", "6", "7", "8", "9", "1"];

/// In the order that they are listed in before anybody types: the menus from left to right, then
/// what has its place elsewhere. Those of one group are one after the other.
/// `save` is what Ctrl+S saves now: "Save Scene", or the document in front.
pub(super) fn commands(save: &str) -> Vec<Command> {
    use EditorAction as Do;
    let command = |id: &str, group, name: &str, keywords, keys, action| Command {
        id: id.into(),
        group,
        name: name.into(),
        keywords,
        keys,
        action,
    };
    let (none, fixed, map) = (Keys::None, Keys::Fixed, Keys::Map);
    let menu = Do::Menu;
    #[rustfmt::skip]
    let mut all = vec![
        command("file.new_scene", "File", "New Basic Scene", "create sky floor", map(Action::NEW_SCENE), Do::NewScene(SceneTemplate::Basic)),
        command("file.new_empty_scene", "File", "New Empty Scene", "create", none, Do::NewScene(SceneTemplate::Empty)),
        command("file.open_scene", "File", "Open Scene\u{2026}", "load", map(Action::OPEN_SCENE), Do::OpenScene),
        command("file.start_screen", "File", "Start Screen", "recent samples welcome", none, Do::OpenStartScreen),
        command("file.save", "File", save, "document scene prefab", map(Action::SAVE), menu(MenuAction::Save)),
        command("file.save_scene_as", "File", "Save Scene As\u{2026}", "", map(Action::SAVE_SCENE_AS), Do::SaveSceneAs(None)),
        command("file.save_all", "File", "Save All", "unsaved everything", map(Action::SAVE_ALL), Do::SaveAll),
        command("engine.open_project_settings", "File", "Project Settings\u{2026}", "open input physics", none, Do::OpenProjectSettings),
        command("file.quit", "File", "Exit", "quit close", none, Do::Quit),
        command("edit.undo", "Edit", "Undo", "history", map(Action::UNDO), Do::Undo),
        command("edit.redo", "Edit", "Redo", "history", map(Action::REDO), Do::Redo),
        command("edit.cut", "Edit", "Cut", "", map(Action::CUT), Do::Cut),
        command("edit.copy", "Edit", "Copy", "", map(Action::COPY), Do::Copy),
        command("edit.paste", "Edit", "Paste", "", map(Action::PASTE), Do::Paste),
        command("edit.duplicate", "Edit", "Duplicate", "copy", map(Action::DUPLICATE), Do::Duplicate),
        command("edit.delete", "Edit", "Delete", "remove", map(Action::DELETE), Do::Delete),
        command("selection.select_all", "Edit", "Select All", "", map(Action::SELECT_ALL), Do::SelectAll),
        command("selection.deselect_all", "Edit", "Deselect All", "clear none", none, Do::DeselectAll),
        command("selection.find_entity", "Edit", "Find Entity\u{2026}", "search object", none, Do::FindEntity),
        command("edit.preferences", "Edit", "Editor Preferences\u{2026}", "settings options theme", map(Action::PREFERENCES), menu(MenuAction::OpenEditorPreferences)),
        command("edit.shortcuts", "Edit", "Keyboard Shortcuts\u{2026}", "keys keymap settings", none, menu(MenuAction::OpenKeyboardShortcuts)),
        command("edit.plugins", "Edit", "Plugins\u{2026}", "settings", none, menu(MenuAction::OpenPlugins)),
        command("selection.focus", "View", "Frame Selection", "focus camera", map(Action::FOCUS_SELECTION), Do::FocusSelection),
        command("view.toggle_hierarchy", "View", "Toggle Hierarchy", "panel entities outliner", none, Do::ToggleHierarchy),
        command("view.toggle_inspector", "View", "Toggle Inspector", "panel details", none, Do::ToggleInspector),
        command("view.toggle_asset_browser", "View", "Toggle Assets", "panel content browser files", none, Do::ToggleAssetBrowser),
        command("view.toggle_console", "View", "Toggle Console", "panel log", none, Do::ToggleConsole),
        command("view.toggle_profiler", "View", "Toggle Profiler", "panel fps", none, Do::ToggleProfiler),
        command("view.graph_outline", "View", "Show Graph Outline", "variables panel events timelines states", none, menu(MenuAction::ShowTab(crate::engine::editor::EditorTab::GraphVariables))),
        command("view.toggle_bottom_panel", "View", "Toggle Bottom Panel", "drawer assets console profiler", map(Action::TOGGLE_BOTTOM_PANEL), Do::ToggleBottomPanel),
        command("view.toggle_full_size", "View", "Toggle Full Size", "maximize fullscreen viewport", map(Action::TOGGLE_FULL_SIZE), Do::ToggleFullSize),
        command("view.reset_layout", "View", "Reset This Layout", "panels default", none, Do::ResetLayoutToDefault),
        command("view.density_compact", "View", "Density: Compact", "scale size", none, Do::SwitchDensity(Density::Compact)),
        command("view.density_comfortable", "View", "Density: Comfortable", "scale size", none, Do::SwitchDensity(Density::Comfortable)),
        command("view.density_spacious", "View", "Density: Spacious", "scale size", none, Do::SwitchDensity(Density::Spacious)),
        command("render.toggle_grid", "View", "Toggle Grid", "render floor", none, Do::ToggleGrid),
        command("render.toggle_gizmos", "View", "Toggle Gizmos", "render handles", none, Do::ToggleGizmos),
        command("render.toggle_collision", "View", "Toggle Collision", "render colliders shapes", none, Do::ToggleCollision),
        command("render.toggle_wireframe", "View", "Toggle Wireframe", "render lines shading", none, Do::ToggleWireframe),
    ];
    let views = DebugView::ALL.iter().zip(VIEW_KEYS);
    all.extend(views.map(|((view, name, label), keys)| Command {
        id: format!("render.debug_{name}"),
        group: "View",
        name: format!("Debug View: {label}"),
        keywords: "render",
        keys: Keys::Fixed(keys),
        action: Do::SwitchDebugView(*view),
    }));
    #[rustfmt::skip]
    all.extend([
        command("play.toggle", "Play", "Play or Stop", "game run toggle", fixed("F5"), Do::TogglePlayMode),
        command("play.pause", "Play", "Pause or Resume", "game continue toggle", fixed("F6"), Do::TogglePause),
        command("play.step_frame", "Play", "Step Frame", "game pause next", none, Do::StepFrame),
        command("play.toggle_eject", "Play", "Eject or Return", "game fly camera toggle", fixed("F8"), Do::ToggleEject),
        command("play.restart", "Play", "Restart Game", "again edit state", none, Do::RestartFromEditState),
        command("tools.sculpt", "Tools", "Sculpt Ground", "landscape terrain brush raise lower smooth flatten hills paint material erase", none, Do::ToggleSculpting),
        command("asset.reimport_selected", "Assets", "Reimport Selected", "import again", none, Do::ReimportSelected),
        command("asset.show_in_explorer", "Assets", REVEAL_LABEL, "folder", none, Do::ShowInExplorer),
        command("debug.build_collision", "Debug", "Build Collision", "cook physics", none, menu(MenuAction::CookCollision)),
        command("engine.reload_shaders", "Debug", "Rebuild All Shaders", "reload", none, Do::ReloadAllShaders),
        command("help.component", "Help", "Component Help", "documentation manual fields", map(Action::COMPONENT_HELP), menu(MenuAction::OpenComponentHelp)),
    ]);
    all
}
