//! Command palette — fuzzy-search popup over editor commands.

pub mod action;

pub use action::{dispatch_action, CloseTarget, EditorAction};

#[derive(Debug, Clone)]
pub struct Command {
    pub id: String,
    pub label: String,
    pub keywords: Vec<String>,
    pub action: EditorAction,
}

impl Command {
    pub fn new(id: impl Into<String>, label: impl Into<String>, action: EditorAction) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            keywords: Vec::new(),
            action,
        }
    }

    pub fn with_keywords(mut self, keywords: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    fn matches(&self, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        let query = query.to_lowercase();
        self.label.to_lowercase().contains(&query)
            || self.id.to_lowercase().contains(&query)
            || self
                .keywords
                .iter()
                .any(|keyword| keyword.to_lowercase().contains(&query))
    }
}

#[derive(Debug, Clone)]
pub struct CommandRegistry {
    commands: Vec<Command>,
}

impl Default for CommandRegistry {
    fn default() -> Self {
        let mut registry = Self {
            commands: Vec::new(),
        };
        registry.register_defaults();
        registry
    }
}

impl CommandRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Only `commands`, in this order.
    pub fn of(commands: Vec<Command>) -> Self {
        Self { commands }
    }

    pub fn register(&mut self, command: Command) {
        if let Some(existing) = self
            .commands
            .iter_mut()
            .find(|existing| existing.id == command.id)
        {
            *existing = command;
            return;
        }
        self.commands.push(command);
        self.commands
            .sort_by(|left, right| left.label.cmp(&right.label));
    }

    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    pub fn search(&self, query: &str) -> Vec<&Command> {
        self.commands
            .iter()
            .filter(|command| command.matches(query))
            .collect()
    }

    fn register_defaults(&mut self) {
        use crate::engine::editor::scene_template::SceneTemplate;
        use crate::engine::editor::theme::Density;
        use crate::engine::rendering::rendering_3d::DebugView;

        let defaults = vec![
            Command::new(
                "file.new_scene",
                "File: New Scene",
                EditorAction::NewScene(SceneTemplate::Basic),
            )
            .with_keywords(["create", "sky", "floor"]),
            Command::new(
                "file.new_empty_scene",
                "File: New Empty Scene",
                EditorAction::NewScene(SceneTemplate::Empty),
            )
            .with_keywords(["create"]),
            Command::new(
                "file.open_scene",
                "File: Open Scene",
                EditorAction::OpenScene,
            )
            .with_keywords(["load", "scene"]),
            Command::new(
                "file.start_screen",
                "File: Start Screen",
                EditorAction::OpenStartScreen,
            )
            .with_keywords(["recent", "samples", "welcome"]),
            Command::new(
                "file.save_scene",
                "File: Save Scene",
                EditorAction::SaveScene,
            ),
            Command::new(
                "file.save_scene_as",
                "File: Save Scene As",
                EditorAction::SaveSceneAs(None),
            ),
            Command::new("file.save_all", "File: Save All", EditorAction::SaveAll)
                .with_keywords(["unsaved", "everything"]),
            Command::new("file.quit", "File: Quit", EditorAction::Quit),
            Command::new("edit.undo", "Edit: Undo", EditorAction::Undo).with_keywords(["history"]),
            Command::new("edit.redo", "Edit: Redo", EditorAction::Redo).with_keywords(["history"]),
            Command::new("edit.cut", "Edit: Cut", EditorAction::Cut),
            Command::new("edit.copy", "Edit: Copy", EditorAction::Copy),
            Command::new("edit.paste", "Edit: Paste", EditorAction::Paste),
            Command::new("edit.duplicate", "Edit: Duplicate", EditorAction::Duplicate),
            Command::new("edit.delete", "Edit: Delete", EditorAction::Delete),
            Command::new(
                "view.toggle_hierarchy",
                "View: Toggle Hierarchy",
                EditorAction::ToggleHierarchy,
            ),
            Command::new(
                "view.toggle_inspector",
                "View: Toggle Inspector",
                EditorAction::ToggleInspector,
            ),
            Command::new(
                "view.toggle_asset_browser",
                "View: Toggle Asset Browser",
                EditorAction::ToggleAssetBrowser,
            ),
            Command::new(
                "view.toggle_console",
                "View: Toggle Console",
                EditorAction::ToggleConsole,
            ),
            Command::new(
                "view.toggle_profiler",
                "View: Toggle Profiler",
                EditorAction::ToggleProfiler,
            ),
            Command::new(
                "view.toggle_bottom_panel",
                "View: Toggle Bottom Panel",
                EditorAction::ToggleBottomPanel,
            )
            .with_keywords(["drawer", "assets", "console", "profiler"]),
            Command::new(
                "view.toggle_full_size",
                "View: Toggle Full Size",
                EditorAction::ToggleFullSize,
            )
            .with_keywords(["maximize", "fullscreen", "viewport"]),
            Command::new(
                "view.reset_layout",
                "View: Reset Layout",
                EditorAction::ResetLayoutToDefault,
            ),
            Command::new(
                "view.density_compact",
                "View: Density Compact",
                EditorAction::SwitchDensity(Density::Compact),
            ),
            Command::new(
                "view.density_comfortable",
                "View: Density Comfortable",
                EditorAction::SwitchDensity(Density::Comfortable),
            ),
            Command::new(
                "view.density_spacious",
                "View: Density Spacious",
                EditorAction::SwitchDensity(Density::Spacious),
            ),
            Command::new(
                "view.widget_showcase",
                "View: Widget Showcase",
                EditorAction::ToggleDevShowcase,
            ),
            Command::new(
                "selection.select_all",
                "Selection: Select All",
                EditorAction::SelectAll,
            ),
            Command::new(
                "selection.deselect_all",
                "Selection: Deselect All",
                EditorAction::DeselectAll,
            ),
            Command::new(
                "selection.focus",
                "Selection: Focus Selection",
                EditorAction::FocusSelection,
            ),
            Command::new(
                "selection.find_entity",
                "Selection: Find Entity by Name",
                EditorAction::FindEntityByName,
            ),
            Command::new(
                "play.toggle",
                "Play: Toggle Play Mode",
                EditorAction::TogglePlayMode,
            ),
            Command::new(
                "play.toggle_eject",
                "Play: Toggle Eject",
                EditorAction::ToggleEject,
            ),
            Command::new(
                "play.step_frame",
                "Play: Step Frame",
                EditorAction::StepFrame,
            ),
            Command::new(
                "play.restart",
                "Play: Restart From Edit State",
                EditorAction::RestartFromEditState,
            ),
            Command::new(
                "render.toggle_wireframe",
                "Render: Toggle Wireframe",
                EditorAction::ToggleWireframe,
            ),
            Command::new(
                "render.toggle_grid",
                "Render: Toggle Grid",
                EditorAction::ToggleGrid,
            ),
            Command::new(
                "render.toggle_gizmos",
                "Render: Toggle Gizmos",
                EditorAction::ToggleGizmos,
            ),
            Command::new(
                "render.toggle_collision",
                "Render: Toggle Collision",
                EditorAction::ToggleCollision,
            ),
            Command::new(
                "asset.reimport_selected",
                "Asset: Reimport Selected",
                EditorAction::ReimportSelected,
            ),
            Command::new(
                "asset.show_in_explorer",
                format!(
                    "Asset: {}",
                    crate::engine::utils::file_manager::REVEAL_LABEL
                ),
                EditorAction::ShowInExplorer,
            ),
            Command::new(
                "asset.reveal_in_browser",
                "Asset: Reveal in Asset Browser",
                EditorAction::RevealInAssetBrowser,
            ),
            Command::new(
                "engine.reload_shaders",
                "Engine: Reload All Shaders",
                EditorAction::ReloadAllShaders,
            ),
            Command::new(
                "engine.open_project_settings",
                "Engine: Open Project Settings",
                EditorAction::OpenProjectSettings,
            )
            .with_keywords(["open settings", "input settings"]),
            Command::new(
                "graph.save",
                "Graph: Save Graph",
                EditorAction::GraphSaveGraph,
            )
            .with_keywords(["node"]),
        ];

        let debug_views = DebugView::ALL.map(|(view, name, label)| {
            Command::new(
                format!("render.debug_{name}"),
                format!("Render: Debug View {label}"),
                EditorAction::SwitchDebugView(view),
            )
        });

        for command in defaults.into_iter().chain(debug_views) {
            self.register(command);
        }
    }
}

/// The words of a palette, for what it is a list of.
#[derive(Debug)]
pub struct PaletteWords {
    /// Its widgets are under this name.
    pub name: &'static str,
    pub hint: &'static str,
    pub none: &'static str,
    /// What Enter does.
    pub enter: &'static str,
}

pub const COMMAND_WORDS: PaletteWords = PaletteWords {
    name: "command palette",
    hint: "Search commands\u{2026}",
    none: "No matching commands",
    enter: "run",
};

pub const SCENE_WORDS: PaletteWords = PaletteWords {
    name: "open scene",
    hint: "Open a scene\u{2026}",
    none: "No matching scenes",
    enter: "open",
};

#[derive(Debug, Default)]
pub struct CommandPalette {
    pub open: bool,
    pub(crate) query: String,
    pub(crate) selected: usize,
    /// True for the first frame after [`open`](Self::open) — the crusty
    /// panel consumes it to grab keyboard focus exactly once.
    pub(crate) just_opened: bool,
}

impl CommandPalette {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn open(&mut self) {
        self.open = true;
        self.query.clear();
        self.selected = 0;
        self.just_opened = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }
}
