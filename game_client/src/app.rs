//! Main application state and orchestration
//!
//! Split into CoreApp (engine core) and EditorApp (editor UI).
//! The App struct composes both, with EditorApp only present in editor builds.

mod asset_docs;
mod autosave;
mod background;
mod input_rename;
mod palette;
mod prefab_apply;
mod prefabs;
mod tables;
mod unsaved;

use super::{game_setup, input_handler, render_loop, world_setup};
use crate::systems::player_input::missing_names;
use crate::viewport_pick::Locked;
use background::{BackgroundWork, Job};
use game_shared::paint::PaintList;
use game_shared::terrain::Terrain;
use game_shared::world_manifest::SectorEntry;
use rust_engine::assets::asset_source::{self, AssetFiles};
use rust_engine::assets::import::{self, delete_asset, ImportFile};
use rust_engine::assets::AssetType;
use rust_engine::assets::{AssetManager, HotReloadWatcher, ReloadEvent};
use rust_engine::engine::animation::AnimationUpdateSystem;
use rust_engine::engine::audio::{AudioEngine, AudioReloadQueue, AudioSystem};
use rust_engine::engine::camera::Shot;
use rust_engine::engine::collision::{
    collision_dir_rel, scene_name, world_manifest_rel, CollisionWorld,
};
use rust_engine::engine::ecs::components::{Camera, Transform};
use rust_engine::engine::ecs::events::PlayModeChanged;
use rust_engine::engine::ecs::game_world::GameWorld;
use rust_engine::engine::ecs::hierarchy::{id_of, TransformCache, TransformPropagationSystem};
use rust_engine::engine::ecs::resources::Time;
use rust_engine::engine::ecs::resources::{EditorState, PlayMode};
use rust_engine::engine::ecs::schedule::Schedule;
use rust_engine::engine::ecs::sky::SkyClockSystem;
use rust_engine::engine::ecs::ComponentRegistry;
use rust_engine::engine::ecs::SceneView;
use rust_engine::engine::editor::build_dialog::{BuildSample, BuildState};
use rust_engine::engine::editor::command_palette::CloseTarget;
use rust_engine::engine::editor::commands::{Command as EditCommand, Done};
use rust_engine::engine::editor::dialogs::{DialogActions, DialogButtons};
use rust_engine::engine::editor::dock_crusty::{self, key_owner, KeyOwner};
use rust_engine::engine::editor::document::{Place, Roots, SceneDocument};
use rust_engine::engine::editor::graph_prefs::WireStyle;
use rust_engine::engine::editor::graph_state_store::GraphStateStore;
use rust_engine::engine::editor::ground_edits::mark_beside;
use rust_engine::engine::editor::inspector_crusty::{CookedCollision, SceneSettings};
use rust_engine::engine::editor::instance_look::{self, clicked};
use rust_engine::engine::editor::instances::{
    has_changed_prefabs, update_instances, RelinkCommand, RevertCommand, UnlinkCommand,
};
use rust_engine::engine::editor::keymap;
use rust_engine::engine::editor::local_server::host_command;
use rust_engine::engine::editor::make_prefab::NewPrefab;
use rust_engine::engine::editor::paint_edits::PaintSave;
use rust_engine::engine::editor::play_changes_crusty::{play_changes_window, ChangesAnswer};
use rust_engine::engine::editor::play_edits::{AfterPlay, PlayEdits};
#[cfg(feature = "editor")]
use rust_engine::engine::editor::play_mode::{self, PlayModeSnapshot, PlayView};
use rust_engine::engine::editor::play_settings::NetPlayMode;
use rust_engine::engine::editor::recent_scenes::remember_scene;
use rust_engine::engine::editor::scene_pictures::PictureQueue;
use rust_engine::engine::editor::scene_template::{load_prefab, load_prefab_from, SceneTemplate};
use rust_engine::engine::editor::sculpt_mode::{
    BrushInput, Ground, Landscape, MaterialRequest, SculptMode, Work, AGAIN_AFTER,
};
use rust_engine::engine::editor::settings_crusty::{self, ProjectPage};
use rust_engine::engine::editor::start_screen_crusty::{
    start_screen_panel, StartScreen, StartScreenCtx,
};
use rust_engine::engine::editor::table_editor::TableEditorState;
use rust_engine::engine::editor::table_editor_crusty::{table_editor_panel, TableEditorPanelCtx};
use rust_engine::engine::editor::viewport::CameraPose;
use rust_engine::engine::editor::viewport_crusty::{
    PictureBox, PictureClick, PicturePoint, ViewportAction,
};
use rust_engine::engine::editor::{
    AssetBrowserEvent, AssetBrowserPanel, AssetDocKind, BuildDialog, ChangeCommand, CommandHistory,
    ConsoleCommandSystem, ConsoleLog, DeleteCommand, DormantScene, EditorAction, EditorCamera,
    EditorServices, EditorTab, Edits, GizmoHandler, GpuThumbnailContext, HierarchyPanel,
    HierarchyRequest, ImportDialogAction, ImportDialogState, ImportPreview, InspectorPanel,
    InspectorRequest, InstanceEdit, LogFilter, LogMessage, MenuAction, MoveCommand, NewEntity,
    OutlinerCommand, PictureChange, Placement, ProfilerPanel, RenameTarget, SaveAsCommit,
    SaveAsDialog, SceneId, SceneRegistry, SecondaryWindowKind, Selection, Shading, SpawnCommand,
    ViewportSettings, ViewportTexture, WindowConfig,
};
#[cfg(feature = "editor")]
use rust_engine::engine::gui::crusty::{
    Color as CColor, Pos2 as CPos2, Vec2 as CVec2, DRAG_THRESHOLD,
};
use rust_engine::engine::input::host_input::HostInput;
use rust_engine::engine::input::input_file::{self, INPUT_FILE, INPUT_FILE_SHOWN};
use rust_engine::engine::input::key_convert::from_winit_keycode;
use rust_engine::engine::input::subsystem::InputSubsystem;
use rust_engine::engine::input::{gamepad::GamepadState, with_input_hidden};
use rust_engine::engine::physics::{BeforeEdit, PhysicsWorld};
use rust_engine::engine::plugins::PluginFailure;
#[cfg(feature = "editor")]
use rust_engine::engine::rendering::frame_packet::PreviewPass;
use rust_engine::engine::rendering::frame_packet::{FramePacket, RenderEvent};
use rust_engine::engine::rendering::pipeline_registry::{
    PipelineId, PipelineRegistry, RebuildResult,
};
use rust_engine::engine::rendering::render_thread::{RenderThread, RenderThreadConfig};
use rust_engine::engine::rendering::rendering_3d::DebugView;
use rust_engine::engine::rendering::rendering_3d::{
    DrawList, MaterialStore, Outline, SkinningBackend,
};
use rust_engine::engine::rendering::ResourceCounters;
use rust_engine::engine::scene::prefab::save_prefab;
use rust_engine::engine::scene::scene_serializer::{serialize_subtree, spawn_subtree};
use rust_engine::engine::scene::{
    is_prefab, load_scene, save_scene, scene_text, EntityData, LoadedScene,
};
use rust_engine::engine::utils::file_manager;
use rust_engine::engine::utils::save_together::{Saved, Saving};
use rust_engine::engine::world::paint::read_list;
use rust_engine::engine::world::streamer::{
    has_world, read_manifest, LoadedWorld, WorldLoadReport,
};
use rust_engine::engine::world::{StreamingCtx, WorldStreamer};
use rust_engine::{GameLoop, InputManager, Renderer};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::KeyCode;
use winit::window::CursorGrabMode;

const MIN_VIEWPORT_SIZE_FOR_CAMERA: u32 = 50;
const MAIN_SCENE_RELATIVE: &str = "scenes/main.scene";

/// Physical pixels per point for the editor UI in `window`: the display
/// scaling of the monitor it is on times the user's UI scale. The main window
/// and every floating window use this, so they cannot disagree. Headless has
/// no display scaling.
#[cfg(feature = "editor")]
fn editor_scale(window: Option<&Arc<winit::window::Window>>, ui_scale: f32) -> f32 {
    ui_scale * window.map_or(1.0, |w| w.scale_factor() as f32)
}

/// `text` in one line of a dialog, which has room for some of them.
#[cfg(feature = "editor")]
fn shortened(text: &str) -> String {
    const LONGEST: usize = 90;
    let text = text.replace('\n', " ");
    match text.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}\u{2026}", &text[..end]),
        None => text,
    }
}

/// As [`App::document_parts`], of a scene that is behind.
fn parts_of<'a>(
    parked: &'a mut DormantScene,
    registry: &'a rust_engine::engine::ecs::ComponentRegistry,
    files: &'a AssetFiles,
) -> (SceneDocument<'a>, &'a mut CommandHistory, &'a mut Selection) {
    // Not undone: this is what the commands of its history write through.
    let doc = SceneDocument {
        world: parked.world.hecs_mut(),
        roots: &mut parked.roots,
        registry,
        files,
        path: &parked.relative_path,
    };
    (doc, &mut parked.command_history, &mut parked.selection)
}

type LoadResult = Result<LoadedScene, Box<dyn std::error::Error>>;

/// What a tab with a world in it is called.
fn kind_of(is_prefab: bool) -> &'static str {
    match is_prefab {
        true => "Prefab",
        false => "Scene",
    }
}

/// Saved editor state for restoring after play mode ends.
pub(crate) struct PrePlayCameraState {
    pose: CameraPose,
    fov: f32,
    near: f32,
    far: f32,
    debug_view: DebugView,
}

/// Core engine state: renderer, ECS, physics, assets, input.
/// Contains zero references to editor or gui types.
#[allow(dead_code)]
pub struct CoreApp {
    /// The window, or the headless target and capture.
    pub output: crate::headless::Output,
    pub renderer: Renderer,
    pub asset_manager: Arc<AssetManager>,
    pub hot_reload: HotReloadWatcher,
    pub reload_rx: Receiver<ReloadEvent>,
    pub game_world: GameWorld,
    pub schedule: Schedule,
    /// The built plugin set — kept beside `game_world` because it owns the
    /// `on_world_loaded` callbacks that run at every content moment, and the
    /// per-plugin records the Plugin Manager reads.
    pub plugin_set: rust_engine::engine::plugins::PluginSet,
    /// What the render thread draws with. A changed shader is rebuilt here.
    pub pipelines: Arc<PipelineRegistry>,
    pub skinning: SkinningBackend,
    pub game_loop: GameLoop,
    pub current_debug_view: DebugView,
    draw_list: DrawList,
    plankton_emitter_buffer:
        Vec<rust_engine::engine::rendering::frame_packet::PlanktonEmitterFrameData>,
    frame_number: u64,
    pub render_thread: Option<RenderThread>,
    /// Every material that entities name, and the table made of them.
    pub materials: MaterialStore,
    pub debug_draw_buffer: rust_engine::engine::debug_draw::DebugDrawBuffer,
    /// Cached collision-wireframe GPU lines, keyed by (collision generation,
    /// chunks toggle, grid toggle). Rebuilt only when the key changes — the
    /// full-world wireframe is millions of vertices and must not be
    /// regenerated per frame.
    pub collision_debug_cache: Option<CollisionDebugCache>,
    /// M4 world streamer: cell/chunk streaming for scenes with a world
    /// manifest. Lives on CoreApp (not as a world resource) so streaming can
    /// borrow the CollisionWorld resource mutably alongside the hecs world.
    pub world_streamer: WorldStreamer,
    /// Headless, `--offset`: how far each scene is moved that comes from a file or a
    /// template. A moved one cannot be saved.
    pub offset: glam::Vec2,
}

pub struct CollisionDebugCache {
    key: (SceneId, u64, bool, bool),
    lines: Option<(
        vulkano::buffer::Subbuffer<[rust_engine::engine::debug_draw::DebugLineVertex]>,
        u32,
    )>,
}

/// Viewport rendering, camera, gizmo, and interaction state.
pub struct ViewportState {
    /// Placeholder viewport texture, kept alongside the field-initialization
    /// path. The render thread renders into its own `ViewportTexture` and
    /// hands the crusty renderer a texture id via `RenderThreadReady`.
    #[allow(dead_code)]
    pub texture: ViewportTexture,
    pub size: (u32, u32),
    pub pending_sync: bool,
    pub camera: EditorCamera,
    pub gizmo_handler: GizmoHandler,
    pub grid_visible: bool,
    pub hovered: bool,
    pub rect: rust_engine::engine::editor::dock_crusty::Rect,
    pub cursor_locked: bool,
    pub drag_start_cursor_pos: Option<(f32, f32)>,
    pub settings: ViewportSettings,
    pub sculpt: SculptMode,
    /// How long the brush has been held still, in seconds.
    pub held_still: f32,
    pub pick_models: crate::viewport_pick::ReadModels,
    /// Another window has the keys and the mouse.
    pub is_away: bool,
}

/// Console log, filter, command system.
pub struct ConsoleState {
    pub messages: ConsoleLog,
    pub log_filter: LogFilter,
    pub command_system: ConsoleCommandSystem,
    pub input: String,
}

/// What became of the values from the last game that somebody wants to keep.
#[cfg(feature = "editor")]
enum Kept {
    Values,
    /// The scene has them, or no place for them.
    Nothing,
    Failed,
}

/// Scene editing panels and undo history.
///
/// The fields `hierarchy_panel`, `selection`, `command_history`, `current_scene_*`,
/// and `active_dirty` describe the *active* scene. Inactive scene state lives in
/// [`registry.dormant`](SceneRegistry).
pub struct SceneEditorState {
    pub hierarchy_panel: HierarchyPanel,
    pub inspector_panel: InspectorPanel,
    pub selection: Selection,
    /// With the world, what a [`SceneDocument`] is made of.
    pub roots: Roots,
    pub command_history: CommandHistory,
    pub asset_browser: AssetBrowserPanel,
    pub current_scene_relative: String,
    pub pictures: PictureQueue,
    cooked_collision: CookStatusCache,
    pub current_scene_name: String,
    /// Where the prefabs are.
    pub files: AssetFiles,
    /// Whether the active scene has unsaved changes.
    pub active_dirty: bool,
    /// Multi-scene registry (active id + dormant tabs).
    pub registry: SceneRegistry,
    /// Model import dialog state (shown when model files are dropped).
    pub import_dialog: Option<ImportDialogState>,
    /// Open mesh editors keyed by content-relative mesh path.
    pub mesh_editors:
        std::collections::HashMap<String, rust_engine::engine::editor::mesh_editor::MeshEditorData>,
    /// Open node graph editors keyed by content-relative graph path.
    pub graph_editors: std::collections::HashMap<
        String,
        rust_engine::engine::editor::graph_editor::GraphEditorState,
    >,
    /// Open `.curve` editors keyed by content-relative curve path (45-A P8b).
    pub curve_editors: std::collections::HashMap<
        String,
        rust_engine::engine::editor::curve_editor::CurveEditorState,
    >,
    /// Open `.blendspace` editors keyed by content-relative path (Task 41.5).
    pub blend_space_editors: std::collections::HashMap<
        String,
        rust_engine::engine::editor::blend_space_editor::BlendSpaceEditorState,
    >,
    /// Open `.table` editors keyed by content-relative path.
    pub table_editors: std::collections::HashMap<String, TableEditorState>,
    /// Open viewers of single assets, such as materials.
    asset_docs: asset_docs::AssetDocs,
    /// What the project has for a graph node to name.
    pub graph_lists: rust_engine::engine::editor::graph_pickers::GraphLists,
    /// The Anim Preview panel's machines, keyed by `.animgraph` path
    /// (per-document layouts ticket 03). An entry lives while the panel
    /// draws it — the focused graph's — and goes when it stops.
    pub anim_previews: std::collections::HashMap<
        String,
        rust_engine::engine::editor::anim_graph_preview::AnimGraphPreview,
    >,
    /// Node type registry (Task 40) — feeds graph load/validate; shared by
    /// every open graph editor.
    pub node_registry: std::sync::Arc<rust_engine::engine::node_graph::NodeRegistry>,
    /// Every component that a scene can have, those of plugins too.
    pub components: std::sync::Arc<rust_engine::engine::ecs::ComponentRegistry>,
    /// The animation node library (Task 41): its own registry, selected by
    /// file extension — a script palette never offers a State and an
    /// animation palette never offers a Print, with no filter to maintain.
    pub anim_node_registry: std::sync::Arc<rust_engine::engine::node_graph::NodeRegistry>,
    /// Shared graph editor clipboard (copy/paste across open graphs).
    pub graph_clipboard: Option<rust_engine::engine::editor::graph_editor::GraphFragment>,
    /// Active "Save As" dialog state (shown when saving an untitled scene).
    pub save_as_dialog: Option<SaveAsDialog>,
    /// The question for the name of a prefab that is to be made.
    pub new_prefab: Option<NewPrefab>,
    /// What was applied to prefabs that are not saved yet.
    applied: Vec<prefab_apply::Waiting>,
    /// The close that waits for the Save As dialog: an untitled scene needs
    /// a name before it can be saved.
    pub close_after_save: Option<CloseTarget>,
    /// Entity clipboard: serialized subtrees from Copy/Cut.
    pub clipboard: Vec<Vec<EntityData>>,
}

impl SceneEditorState {
    /// Whether the active scene has something that its files do not have. An undo can lead back
    /// to what was saved and another program can have changed the ground since.
    fn is_dirty(&self) -> bool {
        self.command_history.is_dirty() || self.roots.has_unsaved_ground()
    }
}

/// What became of the files of a scene that was saved.
enum Written {
    All,
    /// They are saved, and get into their places when somebody reads them.
    Later,
    /// The unsaved ground still is, and why.
    WithoutGround(String),
}

/// That of the files that a world was read from. An error is why it was not used.
#[cfg(feature = "editor")]
fn paint_list_of(world: &LoadedWorld) -> Result<Option<PaintList>, String> {
    match &world.paint {
        Some(paint) => Ok(Some(paint.list().clone())),
        None => read_list(&world.name, &world.manifest),
    }
}

/// What waits until each window has taken what somebody types in it: see
/// [`App::after_typing`].
#[cfg(feature = "editor")]
enum AfterTyping {
    Save(SaveTarget),
    SaveAndClose(CloseTarget),
    Exit,
    /// A field in a panel that is hidden takes nothing any more.
    ToggleBottomPanel,
    ToggleFullSize,
    /// Of the main window.
    CloseTab(String),
}

/// What a save writes.
#[cfg(feature = "editor")]
#[derive(Clone)]
enum SaveTarget {
    Scene(SceneId),
    Document(SecondaryWindowKind, String),
    ProjectSettings,
}

/// Whether the active scene's file has its collision cooked, kept between
/// frames because the check reads the scene's meshes. Whatever changes the
/// file or its cook must call [`invalidate`](Self::invalidate): a save, a
/// cook, an asset browser event and a hot reload do.
#[derive(Default)]
struct CookStatusCache(Option<CookStatus>);

struct CookStatus {
    /// The scene file the answer is for.
    file: String,
    /// Whether a build, which cooks too, was running when the answer was
    /// found: when that changes, so may the answer.
    during_build: bool,
    state: CookedCollision,
}

impl CookStatusCache {
    /// The answer for `file`, which `is_cooked` gives again when the file or
    /// `during_build` differs from the kept one.
    fn get_or_check(
        &mut self,
        file: &str,
        during_build: bool,
        is_cooked: impl FnOnce() -> bool,
    ) -> CookedCollision {
        match &self.0 {
            Some(kept) if kept.file == file && kept.during_build == during_build => kept.state,
            _ => {
                let state = match is_cooked() {
                    true => CookedCollision::Current,
                    false => CookedCollision::Missing,
                };
                self.0 = Some(CookStatus {
                    file: file.to_string(),
                    during_build,
                    state,
                });
                state
            }
        }
    }

    fn invalidate(&mut self) {
        self.0 = None;
    }
}

impl SceneEditorState {
    /// The registry a graph document authored at `key` validates and lists
    /// its palette against — the animation library for `.animgraph`, the
    /// script registry for everything else.
    pub fn graph_registry(
        &self,
        key: &str,
    ) -> &std::sync::Arc<rust_engine::engine::node_graph::NodeRegistry> {
        if key.ends_with(".animgraph") {
            &self.anim_node_registry
        } else {
            &self.node_registry
        }
    }
}

/// What loading the scene at `path` had to say, for the console.
fn scene_messages(path: &str, messages: Vec<String>) -> impl Iterator<Item = LogMessage> + '_ {
    let line = move |message| LogMessage::warning(format!("{path}: {message}"));
    messages.into_iter().map(line)
}

/// The two per-frame document resolvers the graph canvas reads: `.graph`
/// documents for subgraph interfaces, `.curve` documents for Timeline track
/// pins (45-A D3/P8b). Returned together because they are rebuilt together and
/// every panel that takes one takes the other.
#[cfg(feature = "editor")]
pub struct GraphResolverDocs {
    pub docs: std::collections::BTreeMap<String, rust_engine::engine::node_graph::GraphDoc>,
    pub curves:
        std::collections::BTreeMap<String, rust_engine::engine::node_graph::curve_asset::CurveDoc>,
}

/// General editor UI state: dock, profiler, overlays.
pub struct EditorUIState {
    /// Crusty dock layout — drives the editor panel layout.
    pub crusty_dock: rust_engine::engine::editor::dock_crusty::CrustyDockLayout,
    /// Open while the user names a layout.
    pub save_layout_dialog:
        Option<rust_engine::engine::editor::layout_menu_crusty::SaveLayoutDialog>,
    /// While it shows.
    pub start_screen: Option<StartScreen>,
    pub show_stat_fps: bool,
    pub show_profiler: bool,
    pub profiler_panel: ProfilerPanel,
    /// Editor Preferences + Project Settings windows (M10 P7).
    pub settings: settings_crusty::SettingsState,
}

/// Play-mode snapshots and build dialog.
pub struct PlayModeState {
    pub snapshot: Option<PlayModeSnapshot>,
    pub pre_play_camera: Option<PrePlayCameraState>,
    pub build_dialog: BuildDialog,
    /// When true, cursor is temporarily released during play mode (F1 toggle).
    pub cursor_released: bool,
    /// The game runs, but the camera, the mouse and the keys are the
    /// editor's (F8).
    pub ejected: bool,
    /// The keys were for the editor in the last frame, such as for a text field.
    pub had_keys: bool,
    /// The paused game is to go on for one frame.
    pub steps: bool,
    /// Taken out of the game for that frame.
    pub sound: Option<AudioEngine>,
    /// Set once the server's `world_scene` was compared against the open
    /// scene this play session (M9.6: PIE keeps the open scene, warns on
    /// mismatch instead of swapping it).
    pub net_scene_warned: bool,
    /// What is changed in the Inspector while the game runs.
    pub edits: PlayEdits,
    /// The game that runs is joined to a server, which has the values.
    pub is_online: bool,
    /// After Stop, what was changed in that scene, until it is kept or let go.
    pub changes: Option<AfterPlay>,
}

/// Editor-specific state, decomposed into semantic sub-structures.
pub struct EditorApp {
    pub services: EditorServices,
    pub viewport: ViewportState,
    pub console: ConsoleState,
    pub scene: SceneEditorState,
    pub ui: EditorUIState,
    pub play: PlayModeState,
    background: BackgroundWork,
    pub mesh_preview_renderer:
        Option<rust_engine::engine::editor::mesh_editor::MeshPreviewRenderer>,
}

/// Moves an asset of the content folder, by its paths in it.
fn move_asset(
    from: &std::path::Path,
    to: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let files = AssetFiles::game();
    import::move_asset(&files, &from.to_string_lossy(), &to.to_string_lossy())
}

/// Shows what went wrong while loading, on the console, unless it did in the last
/// frame too: what cannot be loaded is tried again.
fn report_new(errors: Vec<String>, last: &mut Vec<String>, console: &mut ConsoleState) {
    for error in errors.iter().filter(|e| !last.contains(e)) {
        eprintln!("{error}");
        console.messages.push(LogMessage::error(error.clone()));
    }
    *last = errors;
}

/// Main application combining CoreApp and EditorApp.
pub struct App {
    pub core: CoreApp,
    pub editor: EditorApp,
    /// VSync mode last written to `window_config.ron`.
    vsync_saved: rust_engine::engine::utils::window_config::VSyncMode,
    /// Present mode active since startup — a differing saved mode needs restart.
    vsync_active: rust_engine::engine::utils::window_config::VSyncMode,
    /// What was wrong with the materials in the last frame, and with the meshes.
    material_errors: Vec<String>,
    mesh_errors: Vec<String>,
    /// The meshes that could not be loaded, each with its error, and the revision of
    /// the asset list then. They are tried again when that is another.
    failed_meshes: (u64, std::collections::BTreeMap<String, String>),
    outdoor_light: render_loop::OutdoorLight,
    local_lights: render_loop::LocalLightGather,
    /// Net session (M5); `Some` when launched with `--connect`.
    net: Option<crate::net::NetSession>,
    /// M9.6 P4: pending listen-server launcher (spacetime start + publish
    /// off-thread); yields once, then the editor connects as a client.
    listen_server_rx: Option<std::sync::mpsc::Receiver<crate::listen_server::Ended>>,
    /// Publish to Server of the table editor, while it runs, and the file at its start.
    data_rx: Option<(
        std::sync::mpsc::Receiver<crate::listen_server::Ended>,
        Vec<u8>,
    )>,
    /// M9.6 P5: extra client child processes (Number of Players > 1),
    /// killed on play-exit.
    play_clients: Vec<std::process::Child>,
    /// Main-thread half of the crusty-gui integration — the editor's sole UI.
    #[cfg(feature = "editor")]
    pub crusty_gui: rust_engine::engine::gui::crusty::CrustyGui,
    /// Editor icon textures uploaded by the render thread at startup
    /// (SVG stem → crusty TextureId).
    #[cfg(feature = "editor")]
    pub crusty_icons:
        std::collections::HashMap<String, rust_engine::engine::gui::crusty::TextureId>,
    /// Crusty texture id for the viewport render target (registered by the
    /// render thread at startup; survives resizes).
    #[cfg(feature = "editor")]
    pub crusty_viewport_texture: Option<rust_engine::engine::gui::crusty::TextureId>,
    /// Menu action picked in the crusty menu bar. The crusty layout runs
    /// *after* this frame's `menu_action` match, so the action is stored here
    /// and applied at the start of the next frame's match.
    #[cfg(feature = "editor")]
    crusty_menu_action: MenuAction,
    /// A tab torn off the crusty dock, following the cursor as an in-window
    /// ghost until re-docked or dropped (spawning a float window).
    #[cfg(feature = "editor")]
    crusty_dock_drag: Option<String>,
    /// The panel of the main window that somebody types in.
    #[cfg(feature = "editor")]
    dock_typing_in: Option<String>,
    /// Subject of the open tab context menu (right-clicked dock tab).
    #[cfg(feature = "editor")]
    crusty_tab_ctx: Option<String>,
    /// Tab id of the focused *document* (viewport, graph, curve, …) in the
    /// main dock. Unlike `DockState::focused_tab` it survives clicks on side
    /// panels, so Details/Variables/Preview and edit routing keep their
    /// document; the active layout profile follows it (doc-layouts spec).
    #[cfg(feature = "editor")]
    focused_document: Option<String>,
    /// What the palette was opened over, and whether that was a game.
    #[cfg(feature = "editor")]
    palette_scene: (SceneId, bool),
    /// Tabs dropped outside any dock target — main.rs turns these into OS
    /// windows next `about_to_wait` (window creation needs ActiveEventLoop).
    #[cfg(feature = "editor")]
    pending_crusty_floats: Vec<rust_engine::engine::editor::crusty_window::CrustyWindowRequest>,
    /// What a headless run did that it cannot do, for the script that drove
    /// it there ([`replay::Host::take_script_error`](crate::replay::Host)).
    /// Only the dock sets it, and this whole module is editor-only.
    script_error: Option<String>,
    /// `--smoke`: the run that is watching this window, if one is.
    smoke: Option<crate::smoke::Smoke>,
    /// A dock layout can name per-file editor tabs whose documents nothing has
    /// opened — on startup it always does, since the layout is restored from
    /// disk while the state maps start empty. Set here and whenever tabs are
    /// adopted; cleared once a scan finds nothing missing.
    pending_hydration: bool,
    #[cfg(feature = "editor")]
    after_typing: Vec<AfterTyping>,
    /// See [`App::wants_exit`].
    #[cfg(feature = "editor")]
    wants_exit: bool,
    /// None in a run that makes no copies of unsaved work.
    autosave: Option<autosave::AutosaveState>,
    /// Tab ids whose document could not be loaded, so the scan does not retry
    /// them every frame. Cleared per-key when the user opens the asset again.
    hydration_failed: std::collections::HashSet<String>,
    /// Live torn-off panel windows, keyed by winit window id.
    #[cfg(feature = "editor")]
    crusty_floats: std::collections::HashMap<
        winit::window::WindowId,
        rust_engine::engine::editor::crusty_window::CrustyFloatWindow,
    >,
    /// The user's UI scale that the main window draws at, which the float
    /// windows follow. Behind the setting while its slider is dragged.
    #[cfg(feature = "editor")]
    applied_ui_scale: f32,
    /// Mesh-preview render targets registered with the render thread's
    /// crusty renderer, keyed by mesh editor key. `id` is None while the
    /// registration round-trips via `RenderEvent::CrustyNativeRegistered`.
    #[cfg(feature = "editor")]
    crusty_mesh_textures: std::collections::HashMap<String, CrustyMeshTexture>,
    /// Blend space tab preview targets, keyed by the tab's content-relative
    /// path (ticket 08) — the mesh-preview registration, one asset kind over.
    #[cfg(feature = "editor")]
    crusty_blend_textures: std::collections::HashMap<String, CrustyMeshTexture>,
    /// The Anim Preview panel's target (ticket 03): one registration,
    /// `anim_preview`, re-pointed whenever the focused graph's target
    /// changes and dropped when no preview holds one.
    #[cfg(feature = "editor")]
    crusty_anim_texture: Option<CrustyMeshTexture>,
    /// Previews for mesh tabs docked in the main crusty dock — sent to
    /// the render thread in the frame packet (executed before the GUI pass).
    #[cfg(feature = "editor")]
    pub crusty_docked_previews: Vec<(String, PreviewPass)>,
    /// Previews for mesh tabs hosted in crusty float windows — chained
    /// into each float's own submission in `crusty_float_frames`.
    #[cfg(feature = "editor")]
    pub crusty_float_previews: Vec<(String, PreviewPass)>,
}

/// A mesh-preview texture registered (or pending) with the render thread's
/// crusty renderer. The `view` pointer detects render-target recreation on
/// resize so the id can be re-pointed via `crusty_native_updates`.
#[cfg(feature = "editor")]
struct CrustyMeshTexture {
    id: Option<rust_engine::engine::gui::crusty::TextureId>,
    view: std::sync::Arc<vulkano::image::view::ImageView>,
}

/// The Anim Preview panel's tab id — also its preview's key and native texture
/// name (one panel, one target).
#[cfg(feature = "editor")]
const ANIM_PREVIEW_TAB: &str = "anim_preview";

/// One skinned preview's GPU-facing pieces, borrowed field-wise from a
/// blend space tab's or the Anim Preview panel's evaluator.
#[cfg(feature = "editor")]
struct SkinnedPreviewTarget<'a> {
    /// The mesh the evaluator resolved to (`None` = nothing to draw).
    mesh: &'a Option<String>,
    /// The render target, recreated when `mesh` differs from `gpu_mesh`.
    gpu: &'a mut Option<rust_engine::engine::editor::mesh_editor::MeshPreviewState>,
    gpu_mesh: &'a mut Option<String>,
    skeleton: Option<&'a rust_engine::engine::animation::components::SkeletonInstance>,
    /// Log prefix.
    what: &'a str,
}

/// Record one skinned preview pass: (re)create the target for a new mesh,
/// follow the pane's size, upload this frame's palette, draw. `None` when
/// there is nothing to draw yet (no mesh, empty pane, mesh not on the GPU).
#[cfg(feature = "editor")]
fn record_skinned_preview(
    renderer: &rust_engine::engine::editor::mesh_editor::MeshPreviewRenderer,
    meshes: &rust_engine::engine::rendering::rendering_3d::MeshManager,
    queue: &std::sync::Arc<vulkano::device::Queue>,
    cb_alloc: &std::sync::Arc<vulkano::command_buffer::allocator::StandardCommandBufferAllocator>,
    target: SkinnedPreviewTarget,
) -> Option<PreviewPass> {
    use rust_engine::engine::editor::mesh_editor::MeshPreviewState;
    let SkinnedPreviewTarget {
        mesh,
        gpu,
        gpu_mesh,
        skeleton,
        what,
    } = target;
    // A new (or first) mesh gets a fresh target; the old one is dropped and
    // its registration re-pointed by the packet build.
    if *gpu_mesh != *mesh {
        *gpu = None;
        *gpu_mesh = mesh.clone();
        if let Some(mesh) = mesh {
            match MeshPreviewState::new(renderer, meshes, mesh) {
                Ok(state) => {
                    if let Err(e) = state.texture.clear(queue.clone(), cb_alloc.clone()) {
                        eprintln!("{what} clear failed: {e}");
                    }
                    *gpu = Some(state);
                }
                Err(e) => eprintln!("Failed to create {what}: {e}"),
            }
        }
    }
    let gpu = gpu.as_mut()?;
    let (pw, ph) = gpu.size;
    if pw == 0 || ph == 0 || gpu.mesh_indices.is_empty() {
        return None;
    }
    if pw != gpu.texture.width() || ph != gpu.texture.height() {
        if let Ok(true) = gpu.resize(renderer, pw, ph) {
            if let Err(e) = gpu.texture.clear(queue.clone(), cb_alloc.clone()) {
                eprintln!("{what} clear failed: {e}");
            }
        }
    }
    let gpu_meshes: Vec<_> = gpu
        .mesh_indices
        .iter()
        .filter_map(|&idx| meshes.get(idx))
        .map(|mesh| mesh.geometry.clone())
        .collect();
    if gpu_meshes.is_empty() {
        return None;
    }
    let palette = skeleton
        .filter(|s| !s.palette.is_empty())
        .map(|s| s.palette.as_slice());
    let vp = gpu.compute_view_projection(pw as f32 / ph.max(1) as f32);
    match renderer.render(&gpu.framebuffer, pw, ph, gpu_meshes, vp, palette) {
        Ok(preview) => Some(preview),
        Err(e) => {
            eprintln!("{what} render error: {e}");
            None
        }
    }
}

impl CoreApp {
    /// Not every GPU has a pipeline that draws meshes as lines.
    fn can_show_wireframe(&self) -> bool {
        self.pipelines
            .try_get(PipelineId::GeometryWireframe)
            .is_some()
    }

    /// Confine and hide the cursor. Nothing to do without a window.
    fn capture_cursor(&self) {
        let Some(window) = self.output.window() else {
            return;
        };
        if window.set_cursor_grab(CursorGrabMode::Confined).is_err() {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
        }
        window.set_cursor_visible(false);
    }

    fn release_cursor(&self) {
        let Some(window) = self.output.window() else {
            return;
        };
        let _ = window.set_cursor_grab(CursorGrabMode::None);
        window.set_cursor_visible(true);
    }
}

impl App {
    /// Started headless, frames go to an offscreen target on a fixed time
    /// step, and there is no file watcher, gamepad, audio device or network session. The caller
    /// has already switched user files off (`utils::user_files::ignore`), so
    /// layout, preferences and key map are the built-in ones.
    pub fn new(
        start: crate::headless::Start<'_>,
        mut plugin_set: rust_engine::engine::plugins::PluginSet,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        println!("Rust Game Engine - Starting up...");

        let headless = start.headless();
        let args: Vec<String> = std::env::args().collect();
        let window_config = rust_engine::engine::utils::WindowConfig::load_or_default();
        let project_config =
            rust_engine::engine::editor::project_config::ProjectConfig::load_or_default();
        // `main` has checked that it exists, but for a relaunch: the scene may
        // have another name by then.
        let asked_for =
            crate::bench::arg_value(&args, "--scene").filter(|scene| asset_source::exists(scene));
        let startup_scene = asked_for
            .clone()
            .unwrap_or_else(|| project_config.startup_scene().to_string());
        let validate = crate::headless::validate_requested(&args);
        let present_preference = window_config.vsync.as_present_preference();
        if headless.is_none() {
            println!(
                "VSync = {:?} (present mode = {:?})",
                window_config.vsync, present_preference
            );
        }
        let renderer = start.renderer(present_preference, validate)?;
        let output_size = start.size();

        #[cfg(feature = "editor")]
        let crusty_gui = {
            let mut gui = rust_engine::engine::gui::crusty::CrustyGui::new(
                renderer.gpu.device.clone(),
                renderer.gpu.memory_allocator.clone(),
                [output_size[0] as f32, output_size[1] as f32],
            );
            if headless.is_some() {
                gui.use_bundled_fonts_only();
            }
            gui
        };

        let (asset_manager, hot_reload, reload_rx) =
            game_setup::setup_asset_system(&renderer, headless.is_none())?;

        game_setup::add_primitives(&asset_manager)?;

        // Registries-then-content (39.8 D4): the world starts empty, every
        // registry is built and every plugin has registered before any scene
        // content exists. Scene load happens further down, after
        // `schedule.validate()`.
        // Headless opens no audio device and no gamepad.
        let input = input_file::load_or_new();
        let no_input = input.as_ref().err().cloned();
        let mut game_world = world_setup::editor_world(
            &project_config.physics(),
            headless.is_none(),
            &asset_manager,
            input.clone().unwrap_or_default(),
        );

        let skinning = SkinningBackend::new(renderer.gpu.memory_allocator.clone())?;

        let viewport_texture = ViewportTexture::new(
            renderer.gpu.device.clone(),
            renderer.gpu.memory_allocator.clone(),
            800,
            600,
        )?;

        let mut profiler_panel = ProfilerPanel::new();
        profiler_panel.register_sink();

        let mut schedule = Schedule::new();
        schedule.add_system_described(
            SkyClockSystem,
            SkyClockSystem::stage(),
            SkyClockSystem::descriptor(),
        );
        schedule.add_system_described(
            AnimationUpdateSystem,
            AnimationUpdateSystem::stage(),
            AnimationUpdateSystem::descriptor(),
        );
        // Task 41: `.animgraph` state machines. Ordered after the single-clip
        // player because both write skeletons (the graph wins on entities
        // that carry both — the system skip lives engine-side).
        {
            use rust_engine::engine::animation::graph::AnimGraphSystem;
            // Task 41.5 P6: foot placement feeds IK targets from ground
            // raycasts — serial, immediately before the graph system.
            schedule.add_system_described(
                rust_engine::engine::animation::FootPlacementSystem,
                rust_engine::engine::animation::FootPlacementSystem::stage(),
                rust_engine::engine::animation::FootPlacementSystem::descriptor(),
            );
            schedule.add_system_described(
                AnimGraphSystem::new(Box::new(AssetFiles::game())),
                AnimGraphSystem::stage(),
                AnimGraphSystem::descriptor(),
            );
        }
        // `PhysicsStepSystem` is registered by `RapierPhysicsPlugin` inside
        // `build_all` below (39.8 D7) — it lands in the same stage, in the
        // same relative position, with the same descriptor and criteria.
        //
        // Registration is staged per plugin and committed only on success, so
        // a failing plugin registers nothing. The editor surfaces the failure
        // and boots anyway (the Plugin Manager shows it); only a shipped game
        // treats it as fatal.
        let (node_registry, components) = world_setup::build_plugins(
            &mut game_world,
            &mut plugin_set,
            &mut schedule,
            Some(&project_config.plugins),
        );
        // The console does not exist yet, so plugin diagnostics are collected
        // here and seeded into it below. P6 turns this data into the Plugin
        // Manager's Failed / Enabled-with-warnings rows; it has to flow now.
        let mut plugin_diagnostics: Vec<LogMessage> = {
            let mut out = Vec::new();
            for failure in plugin_set.failures() {
                let line = format!(
                    "plugin '{}' failed during {}: {}",
                    failure.id,
                    failure.phase.label(),
                    failure.error
                );
                eprintln!("{line}");
                out.push(LogMessage::error(line));
            }
            for record in plugin_set.records() {
                for warning in &record.warnings {
                    let line = format!("plugin '{}': {warning}", record.manifest.id);
                    eprintln!("{line}");
                    out.push(LogMessage::warning(line));
                }
            }
            for id in plugin_set.orphans() {
                out.push(LogMessage::warning(format!(
                    "project.ron lists plugin '{id}', which is not in this build"
                )));
            }
            out
        };

        schedule.add_system_described(
            TransformPropagationSystem,
            TransformPropagationSystem::stage(),
            TransformPropagationSystem::descriptor(),
        );
        schedule.add_system_described(
            AudioSystem::new(),
            AudioSystem::stage(),
            AudioSystem::descriptor(),
        );

        let validation_errors = schedule.validate();
        if !validation_errors.is_empty() {
            // No logger is installed in game_client — log::error! is
            // invisible. Put the errors where the user can see them.
            for err in &validation_errors {
                eprintln!("Schedule validation error: {err}");
            }
            panic!(
                "Schedule validation failed with {} error(s):\n{}",
                validation_errors.len(),
                validation_errors
                    .iter()
                    .map(|e| format!("  - {e}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
        }
        schedule.print_access_report();

        // === Content ===
        // Everything above is registration; the world is empty until here, so
        // plugin-registered systems, resources and node types are all in place
        // before any scene entity exists (39.8 D4).
        // Not undone: the scene is loaded here.
        let world = game_world.hecs_mut();
        let loaded_scene = game_setup::load_or_create_scene(&components, world, &startup_scene)?;

        let scene_loaded = loaded_scene.is_some();
        let (loaded_name, roots) = loaded_scene
            .map(|scene| {
                let warnings = scene_messages(&startup_scene, scene.messages);
                plugin_diagnostics.extend(warnings);
                (Some(scene.name), Roots::with(scene.roots, scene.editor))
            })
            .unwrap_or_default();
        if !scene_loaded {
            // Not undone: the same.
            game_setup::spawn_physics_test_objects(game_world.hecs_mut());
        }

        let offset = headless.map_or(glam::Vec2::ZERO, |o| o.offset);
        // Not undone: a headless run is moved before anybody sees it.
        crate::world_setup::move_scene(game_world.hecs_mut(), offset);
        let mut camera = EditorCamera::new(800.0, 600.0);
        camera.move_by(offset.extend(0.0));

        // The first content moment. Its callback failures arrive *after* the
        // diagnostics block above ran, so they are appended here — otherwise
        // the console would never mention them and the only trace would be
        // stderr (no logger is installed in `game_client`).
        {
            let failures =
                crate::world_population::after_world_populated(&mut game_world, &mut plugin_set);
            crate::world_population::report_failures(&failures);
            for failure in &failures {
                plugin_diagnostics.push(LogMessage::error(crate::world_population::describe(
                    failure,
                )));
            }
        }

        let render_thread = RenderThread::spawn(RenderThreadConfig {
            gpu_context: renderer.gpu.clone(),
            render_mode: rust_engine::engine::rendering::frame_packet::RenderMode::Editor,
            initial_dimensions: [800, 600],
            palette_sync: skinning.sync().clone(),
            output: start.render_output(&renderer)?,
            viewport_dimensions: Some([800, 600]),
            #[cfg(feature = "editor")]
            crusty_text: Some(crusty_gui.text_handle()),
        });

        let (material_layout, pipelines, crusty_icons, crusty_viewport_texture) =
            match render_thread.wait_for_ready(std::time::Duration::from_secs(10)) {
                Ok(RenderEvent::RenderThreadReady {
                    material_layout,
                    pipelines,
                    crusty_icons,
                    crusty_viewport_texture,
                    ..
                }) => {
                    log::info!("editor: render thread ready");
                    (
                        material_layout,
                        pipelines,
                        crusty_icons,
                        crusty_viewport_texture,
                    )
                }
                Ok(RenderEvent::RenderError { message }) => {
                    return Err(format!("render thread init failed: {}", message).into());
                }
                Ok(_) => {
                    return Err("render thread sent another event before it was ready".into());
                }
                Err(e) => {
                    return Err(format!("render thread did not become ready: {}", e).into());
                }
            };

        let materials = MaterialStore::new(renderer.gpu.clone(), material_layout)?;
        let core = CoreApp {
            output: start.into_output(&renderer),
            renderer,
            asset_manager,
            hot_reload,
            reload_rx,
            game_world,
            schedule,
            plugin_set,
            pipelines,
            skinning,
            game_loop: GameLoop::new(),
            current_debug_view: headless.map_or(DebugView::None, |o| o.debug_view),
            draw_list: DrawList::default(),
            plankton_emitter_buffer: Vec::with_capacity(32),
            frame_number: 0,
            render_thread: Some(render_thread),
            materials,
            debug_draw_buffer: rust_engine::engine::debug_draw::DebugDrawBuffer::new(),
            collision_debug_cache: None,
            world_streamer: {
                let mut s = WorldStreamer::default();
                s.config.r_load = project_config.stream_r_load;
                s.config.r_unload = project_config.stream_r_unload;
                s.config.budget_ms = project_config.stream_budget_ms;
                s.config.max_in_flight = project_config.stream_max_in_flight;
                s.synchronous = headless.is_some();
                s.offset = offset;
                s
            },
            offset,
        };

        let gpu_ctx = GpuThumbnailContext {
            device: core.renderer.gpu.device.clone(),
            queue: core.renderer.gpu.queue.clone(),
            memory_allocator: core.renderer.gpu.memory_allocator.clone(),
            command_buffer_allocator: core.renderer.gpu.command_buffer_allocator.clone(),
            descriptor_set_allocator: core.renderer.gpu.descriptor_set_allocator.clone(),
        };
        let mut asset_browser =
            AssetBrowserPanel::new(std::path::PathBuf::from("content"), Some(gpu_ctx));
        asset_browser.thumbnails.synchronous = headless.is_some();

        let crusty_dock =
            rust_engine::engine::editor::dock_crusty::CrustyDockLayout::load_or_default();
        let (mut editor_prefs, prefs_existed) =
            rust_engine::engine::editor::editor_prefs::EditorPrefs::load();
        if !prefs_existed {
            // First run: adopt the play settings previously persisted in the
            // dock layout (their pre-M10 home).
            editor_prefs.play = crusty_dock.play_settings.clone();
        }
        let settings_state = settings_crusty::SettingsState::new(
            editor_prefs,
            project_config.clone(),
            input,
            window_config.vsync,
        );
        let scene_display_name = if let Some(name) = loaded_name {
            name
        } else if startup_scene == MAIN_SCENE_RELATIVE {
            "Main Scene".to_string()
        } else {
            std::path::Path::new(&startup_scene)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| startup_scene.clone())
        };

        let mut services = EditorServices::new();
        services.load_keymap();
        let mut pictures = PictureQueue::default();
        pictures.opened(&startup_scene);
        let editor = EditorApp {
            services,
            viewport: ViewportState {
                texture: viewport_texture,
                size: (800, 600),
                pending_sync: false,
                camera,
                gizmo_handler: GizmoHandler::new(),
                grid_visible: true,
                hovered: false,
                // ZERO stands in for "not yet laid out"; the viewport panel
                // overwrites this on its first frame.
                rect: rust_engine::engine::editor::dock_crusty::Rect::ZERO,
                cursor_locked: false,
                drag_start_cursor_pos: None,
                settings: ViewportSettings::default(),
                sculpt: SculptMode::default(),
                held_still: 0.0,
                pick_models: Default::default(),
                is_away: false,
            },
            console: ConsoleState {
                messages: {
                    let mut log = ConsoleLog::new();
                    log.push(LogMessage::info("Engine ready"));
                    log.push(LogMessage::info("Scene loaded").with_source(&startup_scene));
                    for message in plugin_diagnostics {
                        log.push(message);
                    }
                    if let Some(why) = no_input {
                        log.push(LogMessage::error(why));
                    }
                    log
                },
                log_filter: LogFilter::default(),
                command_system: ConsoleCommandSystem::new(),
                input: String::new(),
            },
            scene: SceneEditorState {
                hierarchy_panel: HierarchyPanel::new(),
                inspector_panel: InspectorPanel::new(),
                selection: Selection::new(),
                roots,
                command_history: CommandHistory::new(100),
                asset_browser,
                current_scene_relative: startup_scene.clone(),
                pictures,
                cooked_collision: CookStatusCache::default(),
                current_scene_name: scene_display_name,
                files: AssetFiles::game(),
                active_dirty: false,
                registry: SceneRegistry::new(SceneId(0)),
                import_dialog: None,
                mesh_editors: std::collections::HashMap::new(),
                graph_editors: std::collections::HashMap::new(),
                curve_editors: std::collections::HashMap::new(),
                blend_space_editors: std::collections::HashMap::new(),
                table_editors: std::collections::HashMap::new(),
                asset_docs: Default::default(),
                graph_lists: Default::default(),
                anim_previews: std::collections::HashMap::new(),
                node_registry,
                components,
                anim_node_registry: std::sync::Arc::new(
                    rust_engine::engine::animation::graph::anim_node_registry(),
                ),
                graph_clipboard: None,
                save_as_dialog: None,
                new_prefab: None,
                applied: Vec::new(),
                close_after_save: None,
                clipboard: Vec::new(),
            },
            ui: EditorUIState {
                crusty_dock,
                save_layout_dialog: None,
                start_screen: None,
                show_stat_fps: false,
                show_profiler: false,
                profiler_panel,
                settings: settings_state,
            },
            play: PlayModeState {
                had_keys: false,
                snapshot: None,
                pre_play_camera: None,
                build_dialog: {
                    let mut bd = BuildDialog::new(crate::packager::PACKAGER);
                    bd.settings.target = project_config.build_target;
                    bd.settings.output_dir = project_config.build_output_dir.clone();
                    bd.settings.server_uri = project_config.net_host.clone();
                    bd.settings.module = project_config.net_module.clone();
                    if headless.is_some() {
                        bd.forbid(
                            "This editor runs without a window and builds nothing. Build in the \
                             normal editor.",
                        );
                    } else {
                        rust_engine::engine::editor::path_field::allow_dialogs();
                    }
                    bd
                },
                cursor_released: false,
                ejected: false,
                steps: false,
                sound: None,
                net_scene_warned: false,
                edits: PlayEdits::default(),
                is_online: false,
                changes: None,
            },
            background: BackgroundWork::default(),
            mesh_preview_renderer:
                match rust_engine::engine::editor::mesh_editor::MeshPreviewRenderer::new(
                    core.renderer.gpu.device.clone(),
                    core.renderer.gpu.queue.clone(),
                    core.renderer.gpu.memory_allocator.clone(),
                    core.renderer.gpu.command_buffer_allocator.clone(),
                    core.renderer.gpu.descriptor_set_allocator.clone(),
                ) {
                    Ok(r) => Some(r),
                    Err(e) => {
                        eprintln!("Failed to create MeshPreviewRenderer: {}", e);
                        None
                    }
                },
        };

        let mut app = Self {
            core,
            editor,
            vsync_saved: window_config.vsync,
            vsync_active: window_config.vsync,
            // M9.6 P3: in the editor a net session exists only between
            // play-enter and play-exit; `--connect` pre-fills the play
            // settings below instead of connecting at startup.
            material_errors: Vec::new(),
            mesh_errors: Vec::new(),
            failed_meshes: Default::default(),
            outdoor_light: Default::default(),
            local_lights: Default::default(),
            net: None,
            listen_server_rx: None,
            data_rx: None,
            play_clients: Vec::new(),
            #[cfg(feature = "editor")]
            crusty_gui,
            #[cfg(feature = "editor")]
            crusty_icons,
            #[cfg(feature = "editor")]
            crusty_viewport_texture,
            #[cfg(feature = "editor")]
            crusty_menu_action: MenuAction::None,
            #[cfg(feature = "editor")]
            crusty_dock_drag: None,
            #[cfg(feature = "editor")]
            dock_typing_in: None,
            #[cfg(feature = "editor")]
            crusty_tab_ctx: None,
            #[cfg(feature = "editor")]
            focused_document: None,
            #[cfg(feature = "editor")]
            palette_scene: (SceneId(0), false),
            #[cfg(feature = "editor")]
            pending_crusty_floats: Vec::new(),
            script_error: None,
            smoke: crate::smoke::Smoke::from_args(&args),
            // The layout was just restored from disk; its per-file tabs have
            // no documents behind them yet.
            pending_hydration: true,
            #[cfg(feature = "editor")]
            after_typing: Vec::new(),
            #[cfg(feature = "editor")]
            wants_exit: false,
            autosave: autosave::AutosaveState::new(
                headless.is_some(),
                headless.and_then(|it| it.autosave.filter(|_| it.offset == glam::Vec2::ZERO)),
            ),
            hydration_failed: std::collections::HashSet::new(),
            #[cfg(feature = "editor")]
            crusty_floats: std::collections::HashMap::new(),
            #[cfg(feature = "editor")]
            applied_ui_scale: 1.0,
            #[cfg(feature = "editor")]
            crusty_mesh_textures: std::collections::HashMap::new(),
            #[cfg(feature = "editor")]
            crusty_blend_textures: std::collections::HashMap::new(),
            #[cfg(feature = "editor")]
            crusty_anim_texture: None,
            #[cfg(feature = "editor")]
            crusty_docked_previews: Vec::new(),
            #[cfg(feature = "editor")]
            crusty_float_previews: Vec::new(),
        };
        if scene_loaded {
            app.open_collision(&startup_scene);
        }
        if let Some(addr) = crate::net_config::connect_addr(&args) {
            let ps = &mut app.editor.ui.settings.prefs.play;
            ps.mode = NetPlayMode::Client;
            ps.host = addr.host;
            ps.module = addr.module;
        }
        app.apply_editor_prefs(true);
        // Not over what a script or another process started the editor for.
        let by_hand = headless.is_none()
            && asked_for.is_none()
            && app.smoke.is_none()
            && rust_engine::engine::editor::relaunch::parse_wait_parent(&args).is_none();
        let is_asked = app.offer_left_work();
        if by_hand && !is_asked && app.editor.ui.settings.prefs.show_start_screen {
            app.open_start_screen();
        }
        Ok(app)
    }

    /// `--smoke`: a frame was run, and rendered or failed with `frame`'s
    /// error. True when the run is over and the event loop should end.
    pub fn smoke_step(
        &mut self,
        window: &winit::window::Window,
        frame: Result<(), String>,
    ) -> bool {
        let thread = self.core.render_thread.as_ref();
        let run = self.smoke.as_mut();
        run.is_some_and(|run| run.step(window, frame, thread))
    }

    /// `--smoke`: how the run went, once the event loop has ended. It
    /// stops the render thread. `None` without `--smoke`.
    pub fn smoke_finish(
        &mut self,
        window: &winit::window::Window,
    ) -> Option<Result<String, String>> {
        let thread = self.core.render_thread.as_mut();
        let run = self.smoke.as_ref();
        run.map(|run| run.finish(window, thread))
    }

    pub fn print_controls(&self) {
        game_setup::print_controls();
    }

    /// Finish what runs in the background and write the layout.
    pub fn prepare_exit(&mut self) {
        // Of what the user did not want to save. Something else that ends it is no such answer.
        if self.wants_exit || self.unsaved_work().is_empty() {
            self.drop_copies();
        }
        self.finish_background();
        // Nothing to remember without a window (headless).
        let Some(window) = self.core.output.window().cloned() else {
            return;
        };
        // Also what changed in this frame.
        self.apply_editor_prefs(false);
        self.editor.ui.settings.save_prefs();
        // Fold torn-off float windows back into the tree so their panels
        // reappear docked on next launch (float positions aren't persisted).
        #[cfg(feature = "editor")]
        for fw in self.crusty_floats.values() {
            let mut tabs = Vec::new();
            fw.tree.collect_tabs(&mut tabs);
            for tab in tabs {
                self.editor.ui.crusty_dock.redock(tab);
            }
        }
        #[cfg(feature = "editor")]
        if let Err(e) = self.editor.ui.crusty_dock.save_to_default() {
            eprintln!("Warning: Failed to save layout on exit: {}", e);
        }

        let size = window.inner_size();
        let position = window.outer_position().unwrap_or_default();
        let is_fullscreen = window.fullscreen().is_some();
        let is_maximized = window.is_maximized();

        // Preserve non-window fields (like vsync) by loading existing config first.
        let mut window_config = WindowConfig::load_or_default();
        window_config.width = size.width;
        window_config.height = size.height;
        window_config.x = position.x;
        window_config.y = position.y;
        window_config.maximized = is_maximized;
        window_config.fullscreen = is_fullscreen;

        if let Err(e) = window_config.save_to_default() {
            eprintln!("Warning: Failed to save window config on exit: {}", e);
        }
    }

    /// Diff `settings.prefs` against the last-applied snapshot and push
    /// changes into live editor state. Per-field guards keep session-only
    /// edits (toolbar snap toggles, console chips, G-key grid) from being
    /// stomped by unrelated pref fields.
    fn apply_editor_prefs(&mut self, force: bool) {
        let old = self.editor.ui.settings.prefs_applied.clone();
        let prefs = &mut self.editor.ui.settings.prefs;
        let profiler = &mut self.editor.ui.profiler_panel.state;
        // The profiler's own window edits the live settings. A preferences
        // reset or a new session takes precedence over that local copy.
        if force || prefs.profiler != old.profiler {
            profiler.settings = prefs.profiler.clone();
            profiler.resize_history(prefs.profiler.history_capacity);
        } else if profiler.settings != prefs.profiler {
            prefs.profiler = profiler.settings.clone();
        }
        let new = prefs.clone();
        if !force && new == old {
            return;
        }

        if force
            || new.theme_preset != old.theme_preset
            || new.popover_translucent != old.popover_translucent
        {
            let mut theme = new.theme_preset.theme();
            if !new.popover_translucent {
                theme.metrics.popover_alpha = 1.0;
            }
            self.editor.services.theme = std::sync::Arc::new(theme);
            self.crusty_gui.apply_theme(&self.editor.services.theme);
            for fw in self.crusty_floats.values_mut() {
                fw.gui.apply_theme(&self.editor.services.theme);
            }
        }

        let vp = &mut self.editor.viewport;
        if force || new.camera_speed != old.camera_speed {
            vp.settings.camera_speed = new.camera_speed;
        }
        if force || new.camera_speed_scalar != old.camera_speed_scalar {
            vp.settings.camera_speed_scalar = new.camera_speed_scalar;
        }
        if force || new.mouse_sensitivity != old.mouse_sensitivity {
            vp.settings.mouse_sensitivity = new.mouse_sensitivity;
            vp.camera.mouse_sensitivity = new.mouse_sensitivity;
        }
        if force || new.invert_y != old.invert_y {
            vp.camera.invert_y = new.invert_y;
        }
        if force || new.fov_deg != old.fov_deg {
            vp.camera.fov = new.fov_deg.to_radians();
        }
        if force || new.grid_visible != old.grid_visible {
            vp.grid_visible = new.grid_visible;
            vp.settings.grid_visible = new.grid_visible;
        }
        if force || new.gizmo_size != old.gizmo_size {
            vp.gizmo_handler.gizmo_size = new.gizmo_size;
        }
        if force || new.grid_snap_enabled != old.grid_snap_enabled {
            vp.settings.grid_snap_enabled = new.grid_snap_enabled;
        }
        if force || new.rotation_snap_enabled != old.rotation_snap_enabled {
            vp.settings.rotation_snap_enabled = new.rotation_snap_enabled;
        }
        if force || new.scale_snap_enabled != old.scale_snap_enabled {
            vp.settings.scale_snap_enabled = new.scale_snap_enabled;
        }
        if force || new.snap_translate != old.snap_translate {
            vp.settings.snap_translate = new.snap_translate;
        }
        if force || new.snap_rotate != old.snap_rotate {
            vp.settings.snap_rotate = new.snap_rotate;
        }
        if force || new.snap_scale != old.snap_scale {
            vp.settings.snap_scale = new.snap_scale;
        }

        if force || new.undo_limit != old.undo_limit {
            let scene = &mut self.editor.scene;
            let parked = scene.registry.dormant.iter_mut();
            for history in parked
                .map(|scene| &mut scene.command_history)
                .chain([&mut scene.command_history])
            {
                history.set_max_history(new.undo_limit);
            }
        }
        if force || new.thumbnail_size != old.thumbnail_size {
            self.editor.scene.asset_browser.grid_item_size = new.thumbnail_size;
        }
        if force || new.console_max_lines != old.console_max_lines {
            self.editor
                .console
                .messages
                .set_max_messages(new.console_max_lines);
        }
        if force || new.console_show_info != old.console_show_info {
            self.editor.console.log_filter.show_info = new.console_show_info;
        }
        if force || new.console_show_warning != old.console_show_warning {
            self.editor.console.log_filter.show_warning = new.console_show_warning;
        }
        if force || new.console_show_error != old.console_show_error {
            self.editor.console.log_filter.show_error = new.console_show_error;
        }

        let s = &mut self.editor.ui.settings;
        if !force && new != old {
            s.mark_prefs_dirty();
        }
        s.prefs_applied = new;
    }

    /// Write every open graph's view + bookmarks to the user-local sidecar,
    /// on the same debounce as the prefs autosave. Doing it here rather than
    /// on tab close also covers an editor exit that never closes tabs.
    fn flush_graph_ui_state(&mut self) {
        if !self.editor.ui.settings.prefs_saving() {
            return;
        }
        let root = std::path::Path::new("content");
        let mut store = GraphStateStore::load(root);
        for (rel, st) in self.editor.scene.graph_editors.iter() {
            store.store(
                rel,
                // The file's view is the pipeline root's (Task 41.7 D6): a
                // tab closed inside the machine scope must not reopen the
                // root at the machine's pan.
                st.pipeline_view(),
                &st.bookmarks,
                stored_watches(st),
                stored_breakpoints(st),
            );
        }
        if let Err(e) = store.save() {
            eprintln!("Warning: failed to save graph UI state: {e}");
        }
    }

    /// Persist a VSync change to `window_config.ron`. The swapchain present
    /// mode is fixed at startup, so flag a restart when it now differs.
    fn persist_vsync_change(&mut self) {
        let s = &mut self.editor.ui.settings;
        if s.vsync == self.vsync_saved {
            return;
        }
        let mut wc = WindowConfig::load_or_default();
        wc.vsync = s.vsync;
        if let Err(e) = wc.save_to_default() {
            eprintln!("Failed to save window config: {e}");
        }
        self.vsync_saved = s.vsync;
        s.restart_pending = s.vsync != self.vsync_active;
    }

    /// Load a mesh document into `mesh_editors`. Pure file I/O — the preview
    /// render target is created later from `preview_dirty`, so this needs no
    /// GPU resources and can run on the first frame.
    ///
    /// Shared by the asset-browser double-click and the restored-tab
    /// hydration pass, so the two can never drift.
    #[cfg(feature = "editor")]
    pub fn open_mesh_document(&mut self, relative: &str) -> Result<(), String> {
        if self.editor.scene.mesh_editors.contains_key(relative) {
            return Ok(());
        }
        let files = AssetFiles::game();
        if !files.exists(relative) {
            return Err("file missing".to_string());
        }
        let import = ImportFile::read(&files, relative).map_err(|e| e.to_string())?;
        self.editor.scene.mesh_editors.insert(
            relative.to_string(),
            rust_engine::engine::editor::mesh_editor::MeshEditorData::new(
                relative.to_string(),
                import,
            ),
        );
        Ok(())
    }

    /// Open a mesh file as a dock tab (default behavior).
    pub fn open_mesh_as_tab(&mut self, mesh_key: String) {
        let tab = EditorTab::MeshEditor(mesh_key);
        self.editor.ui.crusty_dock.open_tab(tab);
    }

    /// Open a node graph file as a dock tab (default behavior).
    pub fn open_graph_as_tab(&mut self, graph_key: String) {
        let tab = EditorTab::GraphEditor(graph_key);
        self.editor.ui.crusty_dock.open_tab(tab);
    }

    /// Open a `.curve` file as a dock tab (45-A P8b).
    pub fn open_curve_as_tab(&mut self, curve_key: String) {
        let tab = EditorTab::CurveEditor(curve_key);
        self.editor.ui.crusty_dock.open_tab(tab);
    }

    /// Open a `.blendspace` file as a dock tab (Task 41.5).
    pub fn open_blend_space_as_tab(&mut self, key: String) {
        self.editor
            .ui
            .crusty_dock
            .open_tab(EditorTab::BlendSpace(key));
    }

    pub fn begin_frame(&mut self) {
        puffin::GlobalProfiler::lock().new_frame();
        #[cfg(feature = "tracy")]
        tracy_client::Client::running().map(|c| c.frame_mark());
        if let Some(gp) = self.core.game_world.resource_mut::<GamepadState>() {
            gp.update();
        }
        self.core.game_world.begin_frame();
    }

    pub fn end_frame(&mut self) {
        if let Some(im) = self.core.game_world.resource_mut::<InputManager>() {
            im.clear_transient_state();
        }
    }

    fn push_action_unavailable(&mut self, action: &str, reason: &str) {
        self.editor
            .console
            .messages
            .push(LogMessage::warning(format!("{action}: {reason}")));
        self.editor
            .services
            .toasts
            .warning(format!("{action}: {reason}"));
    }

    /// Saves the mesh documents whose Save was clicked.
    fn save_mesh_documents(&mut self) {
        let mut clicked = Vec::new();
        for (key, data) in &mut self.editor.scene.mesh_editors {
            if std::mem::take(&mut data.save_requested) {
                clicked.push(key.clone());
            }
        }
        for key in clicked {
            if let Err(e) = self.save_secondary_editor(SecondaryWindowKind::Mesh, &key) {
                let text = format!("Could not save '{key}': {e}");
                if let Some(data) = self.editor.scene.mesh_editors.get_mut(&key) {
                    data.import_error = Some(e.to_string());
                }
                self.editor.console.messages.push(LogMessage::error(text));
            }
        }
    }

    fn save_secondary_editor(
        &mut self,
        kind: SecondaryWindowKind,
        key: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        match kind {
            SecondaryWindowKind::Mesh => {
                if let Some(data) = self.editor.scene.mesh_editors.get_mut(key) {
                    if data.save()? {
                        self.reimport(&[key.into()]);
                    }
                }
            }
            SecondaryWindowKind::Graph => {
                self.save_graph_editor(key)?;
            }
            SecondaryWindowKind::Curve => {
                self.save_curve_editor(key)?;
            }
            SecondaryWindowKind::BlendSpace => {
                self.save_blend_space_editor(key)?;
            }
            SecondaryWindowKind::Table => {
                if let Some(table) = self.editor.scene.table_editors.get_mut(key) {
                    table.save(&std::path::Path::new("content").join(key))?;
                }
            }
            SecondaryWindowKind::Asset(kind) => {
                self.save_asset_document(&(kind, key.to_string()))?;
            }
            _ if self.editor.services.dirty.is_asset_dirty(key) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    format!("no save handler is registered for '{key}'"),
                )
                .into());
            }
            _ => {}
        }
        self.editor.services.dirty.clear_asset(key);
        Ok(())
    }

    fn handle_editor_action(&mut self, action: EditorAction) {
        // Route document edit actions to the focused graph tab, if any
        // (Task 40 P5 edit-target focus routing). Docked graphs only — a graph
        // in a float window handles its own keyboard.
        #[cfg(feature = "editor")]
        if matches!(
            action,
            EditorAction::Undo
                | EditorAction::Redo
                | EditorAction::Cut
                | EditorAction::Copy
                | EditorAction::Paste
                | EditorAction::Duplicate
                | EditorAction::Delete
        ) {
            if let Some(key) = self.active_graph_key() {
                self.graph_edit(&key, action);
                return;
            }
            // The curve editor claims the same focus routing (45-A P8b) — it
            // just answers fewer verbs: there is no curve clipboard.
            if let Some(key) = self.active_curve_key() {
                if matches!(
                    action,
                    EditorAction::Undo | EditorAction::Redo | EditorAction::Delete
                ) {
                    self.curve_edit(&key, action);
                    return;
                }
            }
            if let Some(key) = self.active_blend_space_key() {
                if matches!(
                    action,
                    EditorAction::Undo | EditorAction::Redo | EditorAction::Delete
                ) {
                    self.blend_space_edit(&key, action);
                    return;
                }
            }
            if let Some(key) = self.active_table_key() {
                self.table_edit(&key, action);
                return;
            }
            if let Some(key) = self
                .edit_target_document()
                .as_deref()
                .and_then(|id| id.strip_prefix("mesh:"))
            {
                if let Some(mesh) = self.editor.scene.mesh_editors.get_mut(key) {
                    match action {
                        EditorAction::Undo => mesh.undo(),
                        EditorAction::Redo => mesh.redo(),
                        _ => {}
                    }
                }
                return;
            }
            if let Some(doc) = self.active_asset_document() {
                doc.edit(action);
                return;
            }
            // Nor is the scene behind another document what the user means.
            if self.edit_target_document().is_some() {
                return;
            }
            // As Escape does. It may have done nothing yet, and what was before it stays.
            if matches!(action, EditorAction::Undo) && self.has_stroke() {
                self.cancel_stroke();
                return;
            }
            self.interrupt_edit();
        }
        match action {
            EditorAction::NewScene(template) => {
                let _ = self.create_new_scene(template);
            }
            EditorAction::OpenScene => {
                self.choose_scene();
            }
            EditorAction::OpenSceneFile(path) => {
                self.open_scene(&path);
            }
            EditorAction::OpenStartScreen => self.open_start_screen(),
            EditorAction::SaveScene => self.save_active_scene(),
            EditorAction::SaveAll => self.save_all(),
            EditorAction::SaveSceneAs(path) => {
                self.open_save_as_dialog();
                let name = path.as_deref().and_then(|p| p.file_stem()?.to_str());
                if let (Some(name), Some(dialog)) = (name, &mut self.editor.scene.save_as_dialog) {
                    dialog.filename = name.to_string();
                    dialog.commit = Some(SaveAsCommit::Save);
                }
            }
            EditorAction::Quit => self.request_exit(),
            EditorAction::UnlinkPrefab(scene, root, known) => {
                if scene != self.editor.scene.registry.active_id {
                    self.push_action_unavailable("Unlink Prefab", "another scene is in front now");
                } else if self.play_mode() == PlayMode::Edit {
                    self.unlink(root, &known);
                }
            }
            EditorAction::Undo => self.step_history("Undo", CommandHistory::undo, PlayEdits::undo),
            EditorAction::Redo => self.step_history("Redo", CommandHistory::redo, PlayEdits::redo),
            EditorAction::Cut => {
                if self.play_mode() == PlayMode::Edit {
                    self.cut_selection();
                }
            }
            EditorAction::Copy => {
                if self.play_mode() == PlayMode::Edit {
                    self.copy_selection();
                }
            }
            EditorAction::Paste => {
                if self.play_mode() == PlayMode::Edit {
                    let beside = self.editor.scene.selection.primary();
                    self.paste_clipboard(beside);
                }
            }
            EditorAction::Duplicate => {
                if self.play_mode() == PlayMode::Edit {
                    self.duplicate_selection();
                }
            }
            EditorAction::Delete => {
                if self.play_mode() == PlayMode::Edit {
                    let frame = self.crusty_gui.context().frame_index();
                    let layers = self.editor.scene.roots.paint().materials().len();
                    let sculpt = &mut self.editor.viewport.sculpt;
                    if sculpt.takes_delete(frame) {
                        let layer = sculpt.selected(layers);
                        sculpt.asked = Some(MaterialRequest::Remove { layer });
                        return;
                    }
                    self.delete_selection();
                    return;
                }
                // The game's own, some without an id. Stop brings the scene back.
                for entity in self.selected_subtrees() {
                    self.document().remove(entity);
                }
                self.drop_dead_selection();
            }
            EditorAction::ToggleHierarchy => self
                .editor
                .ui
                .crusty_dock
                .toggle_panel(EditorTab::Hierarchy),
            EditorAction::ToggleInspector => self
                .editor
                .ui
                .crusty_dock
                .toggle_panel(EditorTab::Inspector),
            EditorAction::ToggleAssetBrowser => self
                .editor
                .ui
                .crusty_dock
                .toggle_panel(EditorTab::AssetBrowser),
            EditorAction::ToggleConsole => {
                self.editor.ui.crusty_dock.toggle_panel(EditorTab::Console)
            }
            EditorAction::ToggleProfiler => {
                self.editor.ui.crusty_dock.toggle_panel(EditorTab::Profiler)
            }
            EditorAction::ToggleBottomPanel => {
                self.editor.ui.crusty_dock.toggle_bottom_panel();
            }
            EditorAction::ToggleFullSize => {
                let document = self.focused_document.as_deref();
                self.editor.ui.crusty_dock.toggle_full_size(document);
            }
            EditorAction::ToggleSculpting => match self.can_sculpt() {
                Ok(()) => self.editor.viewport.sculpt.toggle(),
                Err(why) => self.push_action_unavailable("Sculpt Ground", why),
            },
            EditorAction::ResetAllLayouts => {
                let document = self.focused_document.as_deref();
                self.editor.ui.crusty_dock.reset_all(document);
                self.layout_changed();
                let done = LogMessage::info("All layouts reset to default".to_string());
                self.editor.console.messages.push(done);
            }
            EditorAction::ResetLayoutToDefault => {
                let document = self.focused_document.as_deref();
                self.editor.ui.crusty_dock.reset(document);
                self.layout_changed();
                self.editor
                    .console
                    .messages
                    .push(LogMessage::info("Layout reset to default".to_string()));
            }
            EditorAction::SwitchDensity(density) => {
                // Density writes the same pref field the Appearance slider
                // does, so the two can never disagree.
                self.editor.ui.settings.prefs.ui_scale = density.ui_scale();
                self.apply_editor_prefs(false);
            }
            EditorAction::Menu(action) => self.handle_menu_action(action),
            EditorAction::SelectAll => {
                let world = self.core.game_world.hecs();
                self.editor.scene.selection.select_all(world);
            }
            EditorAction::DeselectAll => self.editor.scene.selection.clear(),
            EditorAction::FocusSelection => {
                let world = self.core.game_world.hecs();
                let selected = self.editor.scene.selection.all();
                let places = self.core.game_world.resource::<TransformCache>();
                let bounds = places.and_then(|places| {
                    crate::viewport_pick::bounds_below(
                        world,
                        &self.core.asset_manager,
                        places,
                        selected,
                    )
                });
                if let Some(bounds) = bounds {
                    let radius = bounds.half_extents().length();
                    self.editor
                        .viewport
                        .camera
                        .focus_on(bounds.center(), radius);
                    self.core.game_world.camera_cut();
                }
            }
            EditorAction::FindEntity => self.choose_entity(),
            EditorAction::ShowEntity(entity) => self.show_entity(entity),
            EditorAction::TogglePlayMode => match self.play_mode() {
                PlayMode::Edit => self.enter_play_mode(),
                PlayMode::Playing | PlayMode::Paused => {
                    self.stop_play_mode();
                }
            },
            EditorAction::TogglePause => match self.play_mode() {
                PlayMode::Playing => self.pause_play_mode(),
                PlayMode::Paused => self.resume_play_mode(),
                PlayMode::Edit => {}
            },
            EditorAction::ToggleEject => self.toggle_eject(),
            EditorAction::StepFrame => self.editor.play.steps = true,
            EditorAction::RestartFromEditState => {
                if self.stop_play_mode() {
                    self.enter_play_mode();
                }
            }
            EditorAction::SwitchDebugView(view) => {
                self.core.current_debug_view = view;
            }
            EditorAction::ToggleWireframe if !self.core.can_show_wireframe() => {
                self.editor.console.messages.push(LogMessage::warning(
                    "Wireframe: this GPU's driver cannot draw meshes as lines",
                ));
            }
            EditorAction::ToggleWireframe => {
                let shading = &mut self.editor.viewport.settings.shading;
                *shading = match shading {
                    Shading::Lit => Shading::Wireframe,
                    Shading::Wireframe => Shading::Lit,
                };
            }
            EditorAction::ToggleGrid => {
                self.editor.viewport.grid_visible = !self.editor.viewport.grid_visible;
                self.editor.viewport.settings.grid_visible = self.editor.viewport.grid_visible;
            }
            EditorAction::ToggleCollision => {
                let shown = &mut self.editor.viewport.settings.collision_visible;
                *shown = !*shown;
            }
            EditorAction::ToggleGizmos => {
                let settings = &mut self.editor.viewport.settings;
                settings.gizmos_visible = !settings.gizmos_visible;
            }
            EditorAction::ReimportSelected => {
                let selected = self.editor.scene.asset_browser.selected_assets();
                let sources = selected.iter().filter(|a| a.asset_type == AssetType::Model);
                let sources: Vec<std::path::PathBuf> =
                    sources.map(|source| source.path.clone()).collect();
                if sources.is_empty() {
                    self.push_action_unavailable("Reimport", "select a model first");
                }
                self.reimport(&sources);
            }
            EditorAction::ShowInExplorer => {
                if let Some(asset) = self.editor.scene.asset_browser.selected_assets().first() {
                    let path = self
                        .editor
                        .scene
                        .asset_browser
                        .registry
                        .root_path()
                        .join(&asset.path);
                    file_manager::reveal(&path);
                } else {
                    self.push_action_unavailable(
                        file_manager::REVEAL_LABEL,
                        "select an asset first",
                    );
                }
            }
            EditorAction::OpenAsset(path) => self.open_asset(&path),
            EditorAction::ReloadAllShaders => self.rebuild_all_shaders(),
            EditorAction::OpenProjectSettings => self.editor.ui.settings.open_project_window(),
            // The question is in the main window only. Somebody may type in another one
            // meanwhile.
            EditorAction::SaveAndClose(target) => {
                self.after_typing(AfterTyping::SaveAndClose(target));
            }
            EditorAction::DiscardAndClose(target) => self.discard_and_close(target),
            EditorAction::RestoreLeftWork => self.restore_left_work(),
            EditorAction::DeleteLeftWork => self.delete_left_work(),
            EditorAction::KeepLeftWork => self.keep_left_work(),
        }
    }

    fn handle_menu_action(&mut self, action: MenuAction) {
        match action {
            MenuAction::None => {}
            MenuAction::NewScene(template) => {
                let _ = self.create_new_scene(template);
            }
            MenuAction::OpenScene => self.handle_editor_action(EditorAction::OpenScene),
            MenuAction::OpenSceneFile(path) => {
                self.handle_editor_action(EditorAction::OpenSceneFile(path));
            }
            MenuAction::OpenSample(sample) => {
                let opened = self.open_scene(sample.scene);
                if let (true, Some(graph)) = (opened, sample.graph) {
                    self.open_graph_document(graph.to_string());
                }
            }
            MenuAction::OpenStartScreen => {
                self.handle_editor_action(EditorAction::OpenStartScreen);
            }
            // Not undone: a list of what was open, kept with the preferences.
            MenuAction::ClearRecentScenes => {
                self.editor.ui.settings.prefs.recent_scenes.clear();
            }
            MenuAction::StopBuild => self.editor.play.build_dialog.stop_build(),
            MenuAction::OpenComponentHelp => self.editor.scene.inspector_panel.help.open(),
            MenuAction::SaveScene => self.save_active_scene(),
            MenuAction::SaveSceneAs => self.open_save_as_dialog(),
            MenuAction::Save => self.save_focused(),
            MenuAction::SaveAll => self.save_all(),
            MenuAction::ShowTab(tab) => self.show_tab(tab),
            MenuAction::AddEntity(what) => {
                let at = Placement::in_view(&self.editor.viewport.camera);
                self.add_entity(&what, at);
            }
            MenuAction::OpenCommandPalette => self.open_palette(),
            MenuAction::CookCollision => self.cook_scene_collision(),
            MenuAction::Exit => self.request_exit(),
            MenuAction::Undo => self.handle_editor_action(EditorAction::Undo),
            MenuAction::Redo => self.handle_editor_action(EditorAction::Redo),
            MenuAction::Cut => self.handle_editor_action(EditorAction::Cut),
            MenuAction::Copy => self.handle_editor_action(EditorAction::Copy),
            MenuAction::Paste => self.handle_editor_action(EditorAction::Paste),
            MenuAction::Duplicate => self.handle_editor_action(EditorAction::Duplicate),
            MenuAction::Delete => self.handle_editor_action(EditorAction::Delete),
            MenuAction::Rename => self.rename_selected(),
            MenuAction::SelectAll => self.handle_editor_action(EditorAction::SelectAll),
            MenuAction::FindEntity => self.handle_editor_action(EditorAction::FindEntity),
            MenuAction::OpenEditorPreferences => {
                self.editor.ui.settings.prefs_open = true;
            }
            MenuAction::OpenProjectSettings => self.editor.ui.settings.open_project_window(),
            MenuAction::OpenKeyboardShortcuts => self.editor.ui.settings.open_shortcuts(),
            MenuAction::OpenPlugins => {
                self.editor.ui.settings.open_project(ProjectPage::Plugins);
            }
            MenuAction::ResetLayout => {
                let document = self.focused_document.as_deref();
                self.editor.ui.crusty_dock.reset(document);
                self.layout_changed();
                println!("Layout reset to default");
            }
            MenuAction::ResetAllLayouts => self.editor.services.dialogs.confirm(
                "reset all layouts",
                "Reset All Layouts?",
                "Restore the default panel positions for the whole editor? Named layouts will be kept.\n\nThis cannot be undone."
                    .to_string(),
                DialogButtons::Does("Reset All Layouts"),
                DialogActions::confirm(EditorAction::ResetAllLayouts),
            ),
            MenuAction::ChooseLayout(layout) => {
                let document = self.focused_document.as_deref();
                self.editor.ui.crusty_dock.choose_layout(layout, document);
                self.layout_changed();
            }
            MenuAction::SaveLayoutAs => {
                use rust_engine::engine::editor::layout_menu_crusty::SaveLayoutDialog;
                let ui = &mut self.editor.ui;
                let current = ui.crusty_dock.current_layout();
                ui.save_layout_dialog = Some(SaveLayoutDialog::new(&current));
            }
            MenuAction::DeleteLayout(name) => {
                let document = self.focused_document.as_deref();
                self.editor.ui.crusty_dock.delete_layout(&name, document);
                self.layout_changed();
            }
            MenuAction::Play => self.enter_play_mode(),
            MenuAction::Pause => self.pause_play_mode(),
            MenuAction::Resume => self.resume_play_mode(),
            MenuAction::Stop => {
                self.stop_play_mode();
            }
            MenuAction::ToggleEject => self.toggle_eject(),
            MenuAction::RebuildShaders => self.rebuild_all_shaders(),
            MenuAction::ToggleCollisionGridDraw => {
                let shown = &mut self.editor.viewport.settings.collision_grid_visible;
                *shown = !*shown;
            }
        }
    }

    /// One console warning per play session when the server simulates a
    /// different scene than the one open in the editor (M9.6: PIE keeps the
    /// open scene; prediction collision may diverge, server stays
    /// authoritative).
    fn warn_on_net_scene_mismatch(&mut self) {
        if self.editor.play.net_scene_warned {
            return;
        }
        let Some(server_scene) = self.net.as_ref().and_then(|n| n.world_scene()) else {
            return;
        };
        if server_scene != self.editor.scene.current_scene_relative {
            self.editor
                .console
                .messages
                .push(LogMessage::warning(format!(
                    "Server world is '{server_scene}' but the open scene is '{}' — \
                 playing on the open scene; movement collision may diverge",
                    self.editor.scene.current_scene_relative
                )));
        }
        self.editor.play.net_scene_warned = true;
    }

    /// M9.6 P5: Number of Players — N−1 extra clients as child processes,
    /// each on its own identity slot (`--net-id editor_p<i>`, the M9.5
    /// same-machine lesson). Prefers the packaged exe; falls back to
    /// `cargo run --release`. Killed on play-exit.
    fn spawn_extra_clients(&mut self, host: &str, module: &str) {
        let count = self.editor.ui.settings.prefs.play.player_count;
        for i in 1..count {
            let exe = std::path::Path::new("build/export/game.exe");
            let mut cmd = if exe.exists() {
                let mut c = std::process::Command::new(exe);
                c.current_dir("build/export");
                c
            } else {
                let mut c = std::process::Command::new("cargo");
                // It reads the project's folder, as this editor does.
                c.args(["run", "--release", "-p", "game_client"]);
                c.args(["--features", "asset-disk", "--"]);
                c
            };
            cmd.args([
                "--connect",
                host,
                module,
                "--net-id",
                &format!("editor_p{i}"),
            ]);
            match cmd.spawn() {
                Ok(child) => {
                    self.editor.console.messages.push(LogMessage::info(format!(
                        "Players: launched extra client {} of {count} (editor_p{i})",
                        i + 1
                    )));
                    self.play_clients.push(child);
                }
                Err(e) => self.editor.console.messages.push(LogMessage::error(format!(
                    "Players: failed to launch extra client {}: {e}",
                    i + 1
                ))),
            }
        }
    }

    /// Joins this server while the game plays, if the editor has the collision for it.
    fn join_server(&mut self, host: &str, module: &str) {
        match crate::net::NetSession::connect_to(host.into(), module.into()) {
            Ok(net) => {
                self.net = Some(net);
                // They would not get further than this one.
                self.spawn_extra_clients(host, module);
            }
            Err(e) => {
                self.net = None;
                let message = LogMessage::error(format!("Play: {e}"));
                self.editor.console.messages.push(message);
            }
        }
    }

    /// M9.6 P4: once the off-thread launcher reports the local server up
    /// and published, join it as a client (play continues meanwhile).
    fn poll_listen_server_launcher(&mut self) {
        let Some(rx) = self.listen_server_rx.take() else {
            return;
        };
        match rx.try_recv().map(|ended| ended.result) {
            Ok(Ok(())) => {
                let ps = &self.editor.ui.settings.prefs.play;
                let (host, module) = (ps.host.clone(), ps.module.clone());
                self.editor.console.messages.push(LogMessage::info(format!(
                    "The server is up. Joining {module} at {host}"
                )));
                self.join_server(&host, &module);
            }
            Ok(Err(e)) => {
                self.editor
                    .console
                    .messages
                    .push(LogMessage::error(format!("The server did not start: {e}")));
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.listen_server_rx = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
        }
    }

    /// Whether what is typed is for a part of the editor, such as a text field.
    fn editor_has_keys(&self) -> bool {
        self.editor.ui.settings.is_listening()
            || self.crusty_gui.context().text_focused()
            || self.editor.services.palette.is_open()
    }

    /// A key that is still held when they are the game's again was for the editor, and is none
    /// of the game. Once the editor is laid out, which can end that: what is pressed from then
    /// on is for the game.
    fn release_typed_keys(&mut self) {
        let has_keys = self.editor_has_keys();
        let had_keys = std::mem::replace(&mut self.editor.play.had_keys, has_keys);
        if had_keys && !has_keys && !self.camera_is_the_editors() {
            if let Some(input) = self.core.game_world.resource_mut::<InputManager>() {
                input.release_all();
            }
        }
    }

    pub fn update(&mut self) {
        rust_engine::profile_function!();

        self.keep_copies();
        self.poll_data();
        self.process_hot_reload();
        // Ejected, the keys and the mouse move the editor's camera, and the
        // game must not move with it. Nor by what the Input page listens to.
        let steps = std::mem::take(&mut self.editor.play.steps);
        let steps = steps && self.play_mode() == PlayMode::Paused;
        let has_keys = self.editor_has_keys();
        let hide_input = steps || self.editor.play.ejected || has_keys;
        let mut delta_time = self.core.game_loop.tick();
        if steps {
            // As long as a step of the physics, which moves nothing in less.
            delta_time = self.run_paused_game(true);
        }
        with_input_hidden(hide_input, &mut self.core.game_world, |world| {
            world_setup::start_frame(world, delta_time)
        });

        // M9.6 P3: net runs while playing OR paused (freezing the pump
        // under pause would time the connection out), never in edit mode.
        let play_mode = self
            .core
            .game_world
            .resource::<EditorState>()
            .map(|s| s.play_mode)
            .unwrap_or(PlayMode::Edit);
        if play_mode != PlayMode::Edit {
            self.poll_listen_server_launcher();
            if let Some(net) = &mut self.net {
                if let Some(why) = net.update(&mut self.core.game_world) {
                    let message = LogMessage::error(format!("Play: disconnected: {why}"));
                    self.editor.console.messages.push(message);
                }
            }
            self.warn_on_net_scene_mismatch();
        }
        self.update_world_streaming();
        self.resolve_mesh_paths();
        self.resolve_materials();
        self.save_mesh_documents();

        // Task 41.5 P4: the previous frame's viewport camera feeds animation
        // significance bucketing (`camera_3d` mirrors the
        // viewport camera during render; absent ⇒ machines run at full rate).
        {
            use rust_engine::engine::animation::graph::AnimViewInfo;
            let cam = &self.core.renderer.camera_3d;
            self.core.game_world.resources_mut().insert(AnimViewInfo {
                camera_pos: cam.position,
                frustum: cam.relative_frustum(),
            });
        }

        with_input_hidden(hide_input, &mut self.core.game_world, |world| {
            world.run_schedule(&mut self.core.schedule)
        });
        if steps {
            self.run_paused_game(false);
        }

        // Graph `Print` output, and the runner's own refusals, reach the
        // Console here. There is no logger in this binary, so the runner parks
        // its lines in a bounded sink and this is the one place that empties
        // it — immediately after the schedule, so a print and the frame that
        // produced it land together.
        #[cfg(feature = "graph-scripting")]
        {
            use rust_engine::engine::scripting::log_sink;
            let console = &mut self.editor.console.messages;
            if let Some(sink) = self
                .core
                .game_world
                .resources_mut()
                .get_mut::<log_sink::GraphLogSink>()
            {
                log_sink::drain_into_console(sink, console);
            }
        }

        // Update debug draw persistent line lifetimes
        self.core.debug_draw_buffer.update(delta_time);
    }

    /// Open the scene or the prefab at `relative`, or bring its tab to the front.
    /// `false` when it could not be opened, which the user was told.
    fn open_scene(&mut self, relative: &str) -> bool {
        // A link can spell it in another way than the browser.
        let relative = &*asset_source::clean(relative);
        let is_prefab = is_prefab(relative);
        if self.play_mode() != PlayMode::Edit {
            let action = format!("Open {}", kind_of(is_prefab));
            self.push_action_unavailable(&action, "stop play mode first");
            return false;
        }
        // A scene that is already open gets no second tab, its own comes to
        // the front.
        let open = self.open_scene_on_file(relative);
        let is_new = open.is_none();
        let opened = || self.open_prefab_behind(relative);
        if let Some(open) = open.or_else(|| is_prefab.then(opened)?) {
            self.editor.ui.crusty_dock.open_viewport_tab(open);
            self.switch_to_scene(open);
            let scene = &mut self.editor.scene;
            if let (true, Some(root)) = (is_new, scene.roots.order().first()) {
                let view = SceneView::new(self.core.game_world.hecs());
                scene.hierarchy_panel.expand(view, *root);
            }
        } else if is_prefab || !self.open_scene_in_new_tab(relative) {
            return false;
        }
        if is_prefab {
            return true;
        }
        let name = &self.editor.scene.current_scene_name;
        remember_scene(
            &mut self.editor.ui.settings.prefs.recent_scenes,
            relative,
            name,
        );
        self.editor.scene.pictures.opened(relative);
        true
    }

    fn open_start_screen(&mut self) {
        let settings = &mut self.editor.ui.settings;
        let recent = &mut settings.prefs.recent_scenes;
        let scene = &self.editor.scene;
        let open = scene.current_scene_relative.as_str();
        let screen = StartScreen::new(recent, open, asset_source::exists);
        self.editor.ui.start_screen = Some(screen);
    }

    /// Opens the scene at `relative` in a new tab in front. The user is told if it cannot be.
    fn open_scene_in_new_tab(&mut self, relative: &str) -> bool {
        let opened = self.open_in_new_tab(relative, |registry, world| {
            load_scene(registry, world, relative)
        });
        self.say_could_not_open(relative, opened).is_some()
    }

    fn say_could_not_open<T>(&mut self, relative: &str, opened: Result<T, String>) -> Option<T> {
        let error = match opened {
            Ok(opened) => return Some(opened),
            Err(error) => error,
        };
        let text = format!("Failed to load '{relative}': {error}");
        eprintln!("{text}");
        self.editor.console.messages.push(LogMessage::error(text));
        let dialogs = &mut self.editor.services.dialogs;
        dialogs.info("Could Not Open", format!("{relative}\n\n{error}"));
        None
    }

    /// Park the active scene and open what `load` puts in the world in a fresh tab, as the one
    /// at `relative`. A scene that does not load opens no tab: an empty one with its path would
    /// write nothing over the file on the next save.
    // Not undone: a new tab.
    fn open_in_new_tab(
        &mut self,
        relative: &str,
        load: impl FnOnce(&ComponentRegistry, &mut hecs::World) -> LoadResult,
    ) -> Result<(), String> {
        let mut world = self.fresh_scene_world();
        let loaded = load(&self.editor.scene.components, world.hecs_mut());
        let loaded = loaded.map_err(|error| error.to_string())?;
        let (scene_name, roots) = self.tell_opened(relative, loaded);

        // Not undone: the same.
        crate::world_setup::move_scene(world.hecs_mut(), self.core.offset);

        let Some(parked) = self.park_active_scene() else {
            return Err("the game in front could not be stopped".into());
        };
        self.editor.scene.registry.park(parked);
        let new_id = self.editor.scene.registry.allocate_id();

        self.populate_opened(&mut world);
        self.core.game_world = world;
        self.editor.scene.registry.active_id = new_id;
        self.editor.scene.current_scene_relative = relative.to_string();
        self.editor.scene.current_scene_name = scene_name.clone();
        self.editor.scene.active_dirty = false;
        self.editor.scene.selection.clear();
        self.editor.scene.command_history.clear();
        self.editor.scene.roots = roots;
        self.editor.ui.crusty_dock.open_viewport_tab(new_id);

        self.open_collision(relative);
        Ok(())
    }

    /// The name and the roots of what was `loaded`. The user is told what it says.
    fn tell_opened(&mut self, relative: &str, loaded: LoadedScene) -> (String, Roots) {
        let console = &mut self.editor.console.messages;
        console.extend(scene_messages(relative, loaded.messages));
        let kind = kind_of(is_prefab(relative)).to_lowercase();
        let text = format!("Loaded {kind}: {}", loaded.name);
        println!("{text}");
        console.push(LogMessage::info(text));
        (loaded.name, Roots::with(loaded.roots, loaded.editor))
    }

    /// What the `world` of a scene that was just read has beside its entities.
    fn populate_opened(&mut self, world: &mut GameWorld) {
        // Content moment. Before P2 this path registered no physics
        // bodies at all, so a scene opened in a new tab had an empty
        // Rapier world until play mode happened to rebuild it.
        let failures =
            crate::world_population::after_world_populated(world, &mut self.core.plugin_set);
        self.tell_population(&failures);
        world.resources_mut().remove::<TransformCache>();
        let mut cache = TransformCache::new();
        // Not undone: it follows from the scene.
        cache.propagate(world.hecs_mut());
        world.resources_mut().insert(cache);
        self.forget_failed_meshes();
        // Not undone: what is on the GPU for a file that the scene names.
        let errors = crate::asset_resolve::resolve_mesh_paths(
            world.hecs_mut(),
            &self.core.asset_manager,
            &mut self.failed_meshes.1,
        );
        report_new(errors, &mut self.mesh_errors, &mut self.editor.console);
    }

    /// Opens the prefab at `relative` in a new tab behind the one in front, with its root
    /// selected and all of it in the picture.
    fn open_prefab_behind(&mut self, relative: &str) -> Option<SceneId> {
        let files = self.editor.scene.files.clone();
        let opened = self.open_prefab_from(relative, |registry, world| {
            load_prefab(registry, world, &files, relative)
        });
        self.say_could_not_open(relative, opened)
    }

    /// The same with what `load` puts in the world.
    // Not undone: a new tab.
    fn open_prefab_from(
        &mut self,
        relative: &str,
        load: impl FnOnce(&ComponentRegistry, &mut hecs::World) -> LoadResult,
    ) -> Result<SceneId, String> {
        let mut world = self.fresh_scene_world();
        let loaded = load(&self.editor.scene.components, world.hecs_mut());
        let loaded = loaded.map_err(|error| error.to_string())?;
        let (display_name, roots) = self.tell_opened(relative, loaded);

        self.populate_opened(&mut world);

        let mut selection = Selection::new();
        if let Some(root) = roots.order().first() {
            selection.select(*root);
        }
        let mut camera = EditorCamera::new(1.0, 1.0);
        camera.fov = self.editor.viewport.camera.fov;
        let [eye, target] = SceneTemplate::VIEW;
        camera.look_at(eye, target);
        let (places, assets) = (world.resource::<TransformCache>(), &self.core.asset_manager);
        let bounds =
            places.and_then(|it| crate::viewport_pick::bounds_of(world.hecs(), assets, it));
        if let Some(bounds) = bounds {
            camera.focus_on(bounds.center(), bounds.half_extents().length());
        }

        let limit = self.editor.ui.settings.prefs.undo_limit;
        let registry = &mut self.editor.scene.registry;
        let (id, front) = (registry.allocate_id(), registry.active_id);
        registry.park(DormantScene {
            id,
            relative_path: relative.into(),
            display_name,
            dirty: false,
            world,
            selection,
            command_history: CommandHistory::new(limit),
            roots,
            view: camera.pose(),
        });
        let dock = &mut self.editor.ui.crusty_dock;
        dock.open_viewport_tab(id);
        dock.open_viewport_tab(front);
        Ok(id)
    }

    /// Whether a prefab is in front, and not a scene.
    fn in_prefab(&self) -> bool {
        is_prefab(&self.editor.scene.current_scene_relative)
    }

    /// Whether `action`, which is for a scene, cannot be done now. The user is told.
    fn refused_in_prefab(&mut self, action: &str) -> bool {
        let in_prefab = self.in_prefab();
        if in_prefab {
            self.push_action_unavailable(action, "a prefab is open, go to a scene first");
        }
        in_prefab
    }

    /// Post-population hooks for every editor content moment (39.8 ruling
    /// §5.5): re-register physics bodies, then run each plugin's
    /// `on_world_loaded`. Editor policy on failure is surface-and-continue.
    fn run_world_population_hooks(&mut self) {
        let failures = crate::world_population::after_world_populated(
            &mut self.core.game_world,
            &mut self.core.plugin_set,
        );
        self.tell_population(&failures);
    }

    fn tell_population(&mut self, failures: &[PluginFailure]) {
        crate::world_population::report_failures(failures);
        for failure in failures {
            self.editor.console.messages.push(LogMessage::error(
                crate::world_population::describe(failure),
            ));
        }
    }

    /// A file that could not be read is tried again when any file changed.
    fn forget_failed_meshes(&mut self) {
        let revision = self.editor.scene.asset_browser.registry.revision();
        if self.failed_meshes.0 != revision {
            self.failed_meshes = (revision, Default::default());
        }
    }

    /// Resolve `mesh_path` to `mesh_index` for all MeshRenderer components.
    fn resolve_mesh_paths(&mut self) {
        self.forget_failed_meshes();
        // Not undone: what is on the GPU for a file that the scene names.
        let errors = crate::asset_resolve::resolve_mesh_paths(
            self.core.game_world.hecs_mut(),
            &self.core.asset_manager,
            &mut self.failed_meshes.1,
        );
        report_new(errors, &mut self.mesh_errors, &mut self.editor.console);
    }

    /// The active scene, when it is as its file has it.
    fn scene_as_saved(&self) -> Option<String> {
        let as_saved = self.play_mode() == PlayMode::Edit && !self.has_unsaved_edits();
        as_saved.then(|| self.editor.scene.current_scene_relative.clone())
    }

    /// Load the materials that entities name, so `prepare_mesh_data` finds them.
    fn resolve_materials(&mut self) {
        // Has the new textures until the materials have them.
        let cooked = self.core.asset_manager.textures.finished();
        for texture in &cooked {
            match &texture.result {
                Ok(_) => {
                    self.core.materials.file_changed(&texture.path);
                    self.asset_files_changed(&texture.path);
                }
                Err(error) => {
                    let error = format!("Failed to cook '{}': {error}", texture.path);
                    eprintln!("{error}");
                    self.editor.console.messages.push(LogMessage::error(error));
                }
            }
        }
        // The open mesh editors show materials that no entity has yet.
        let meshes = self.editor.scene.mesh_editors.values();
        let slots = meshes.flat_map(|it| &it.changes.slots);
        let previews = slots.map(|slot| slot.material_path.as_str());
        let streamer = &self.core.world_streamer;
        let ground = streamer.prop_materials().chain(streamer.paint_materials());
        let errors = crate::asset_resolve::resolve_materials(
            self.core.game_world.hecs(),
            ground.chain(previews),
            &self.core.asset_manager,
            &mut self.core.materials,
        );
        report_new(errors, &mut self.material_errors, &mut self.editor.console);
    }

    fn process_hot_reload(&mut self) {
        let mut changed_shaders = std::collections::BTreeSet::new();
        let mut changed_materials = std::collections::BTreeSet::new();
        let mut changed_files = std::collections::BTreeSet::new();
        let mut prefabs_changed = false;
        while let Ok(event) = self.core.reload_rx.try_recv() {
            match event {
                // What an import has to do with is looked at once that is done, not
                // while the file is still written.
                ReloadEvent::FileChanged { path } => {
                    if !self.look_at_sources_after(&path) {
                        self.editor.scene.cooked_collision.invalidate();
                    }
                    // Of a folder that got another name there is no more than that.
                    let file = std::path::Path::new(&path);
                    prefabs_changed |= file.extension().is_none()
                        || AssetType::from_path(file) == AssetType::Prefab;
                    changed_files.insert(path);
                }
                ReloadEvent::AudioChanged { path } => {
                    self.core.asset_manager.audio.evict(&path);
                    self.asset_files_changed(&path);
                    // Push into AudioReloadQueue — AudioSystem drains it each frame
                    for world in self.open_worlds() {
                        if let Some(queue) = world.resource_mut::<AudioReloadQueue>() {
                            queue.0.push(path.clone());
                        }
                    }
                    println!("Audio auto-reload queued: {}", path);
                }
                // `resolve_materials` loads what shows the file again, in this
                // frame. A texture that has to be cooked first is `finished` later.
                ReloadEvent::TextureChanged { path } | ReloadEvent::MaterialChanged { path } => {
                    let file = asset_source::content_key(&path);
                    self.core.asset_manager.textures.picture_changed(&file);
                    self.asset_files_changed(&file);
                    if self.core.materials.file_changed(&file) {
                        changed_materials.insert(file);
                    }
                }
                ReloadEvent::ImportFileChanged { path } => self.content_changed(&path),
                ReloadEvent::GraphChanged { path } => {
                    #[cfg(feature = "editor")]
                    self.on_graph_changed(&path);
                    #[cfg(not(feature = "editor"))]
                    let _ = path;
                }
                ReloadEvent::CurveChanged { path } => {
                    #[cfg(feature = "editor")]
                    self.on_curve_changed(&path);
                    #[cfg(not(feature = "editor"))]
                    let _ = path;
                }
                ReloadEvent::BlendSpaceChanged { path } => {
                    // Task 41.5: a state compiles the space into its plan, so
                    // the space *and* every plan drop (wholesale, like a
                    // nested `.animgraph`); live machines re-arm on the bump.
                    // The editor tab's save path (later ticket) calls the
                    // same helper. Hosts' anchored refusals read from disk
                    // too, so they recompute now.
                    let key = asset_source::to_content_relative(&path);
                    #[cfg(feature = "editor")]
                    if self.blend_space_save_echo(&key) {
                        continue;
                    }
                    self.content_changed(&key);
                    #[cfg(feature = "editor")]
                    {
                        self.refresh_anim_graph_hosts(&key);
                        self.reload_blend_space_editor(&key);
                    }
                }
                ReloadEvent::ShaderChanged { path } => {
                    changed_shaders.insert(path);
                }
            }
        }
        if changed_files.contains(INPUT_FILE) {
            self.input_file_changed();
        }
        #[cfg(feature = "editor")]
        self.table_files_changed(&changed_files);
        if prefabs_changed {
            #[cfg(feature = "editor")]
            self.update_instances();
        }
        self.use_clips_of(changed_files);
        for file in changed_materials {
            println!("Material changed: {file}");
            self.editor
                .console
                .messages
                .push(LogMessage::info(format!("Material changed: {file}")));
        }
        if !changed_shaders.is_empty() {
            self.rebuild_shaders(|pipelines, device| {
                let paths = changed_shaders.iter().map(|path| path.as_ref());
                pipelines.rebuild_for_shaders(paths, device)
            });
        }
    }

    /// Takes over the keys of a file that another program has written.
    fn input_file_changed(&mut self) {
        let settings = &mut self.editor.ui.settings;
        let broken = settings.broken_input().map(str::to_string);
        let kept = settings.input_file_changed(input_file::load_or_new());
        let why = settings.broken_input().map(str::to_string);
        let messages = &mut self.editor.console.messages;
        if kept {
            messages.push(LogMessage::warning(format!(
                "{INPUT_FILE_SHOWN} changed on disk; keeping your unsaved edits"
            )));
        }
        if let Some(why) = why.filter(|why| broken.as_ref() != Some(why)) {
            messages.push(LogMessage::error(why));
        }
    }

    /// What the window reports. Input is converted and handled in
    /// [`handle_input`](Self::handle_input); the rest is handled here.
    pub fn handle_window_event(&mut self, event: &WindowEvent, _event_loop: &ActiveEventLoop) {
        #[cfg(feature = "editor")]
        {
            self.crusty_gui.handle_file_event(event);
        }
        if let Some(input) = HostInput::from_window_event(event) {
            self.handle_input(&input);
        }
    }

    /// Whether the Input page waits for this press, which then does nothing else, also not
    /// while the key repeats.
    #[cfg(feature = "editor")]
    fn is_heard_by_listen(&mut self, input: &HostInput) -> bool {
        let settings = &mut self.editor.ui.settings;
        match input {
            HostInput::Key {
                physical,
                pressed,
                repeat,
                ..
            } => settings.hear_key(physical.and_then(from_winit_keycode), *pressed, *repeat),
            // Its dialog has a button of its own.
            HostInput::MouseButton { pressed: true, .. } if settings.is_listening() => {
                self.crusty_gui.handle_input(input);
                true
            }
            _ => false,
        }
    }

    /// Input from the window or from a replay: the UI first, then the
    /// hotkeys that act at once, then the `InputManager` the frame reads.
    pub fn handle_input(&mut self, input: &HostInput) {
        #[cfg(feature = "editor")]
        if self.is_heard_by_listen(input) {
            return;
        }
        // Before the UI sees it: a graph has another use for F8, and while
        // the game runs this one goes first, as F5 and F6 do.
        #[cfg(feature = "editor")]
        if let HostInput::Key {
            physical: Some(KeyCode::F8),
            pressed: true,
            repeat,
            ..
        } = input
        {
            if self.play_mode() != PlayMode::Edit {
                if !repeat {
                    self.toggle_eject();
                }
                return;
            }
        }
        // While the game has the mouse, its hidden pointer is still somewhere
        // over the editor, and must not click there.
        #[cfg(feature = "editor")]
        {
            let clicks = matches!(
                input,
                HostInput::MouseButton { pressed: true, .. } | HostInput::Wheel(_)
            );
            if !(clicks && self.game_has_mouse()) {
                self.crusty_gui.handle_input(input);
            }
        }

        match input {
            HostInput::Key {
                physical, pressed, ..
            } => {
                let mut keycode = *physical;

                if *pressed {
                    if keycode == Some(KeyCode::F12) {
                        self.editor.ui.show_profiler = !self.editor.ui.show_profiler;
                        println!(
                            "Profiler: {}",
                            if self.editor.ui.show_profiler {
                                "ON"
                            } else {
                                "OFF"
                            }
                        );
                    }

                    // Not from behind a dialog or a palette.
                    if self.dialog_has_keys() {
                        keycode = None;
                    }

                    if keycode == Some(KeyCode::F5) {
                        match self.play_mode() {
                            PlayMode::Edit => self.enter_play_mode(),
                            PlayMode::Playing | PlayMode::Paused => {
                                self.stop_play_mode();
                            }
                        }
                    }

                    if keycode == Some(KeyCode::F6) {
                        match self.play_mode() {
                            PlayMode::Playing => self.pause_play_mode(),
                            PlayMode::Paused => self.resume_play_mode(),
                            PlayMode::Edit => {}
                        }
                    }

                    // F1: toggle cursor capture during play mode
                    if keycode == Some(KeyCode::F1)
                        && self.play_mode() == PlayMode::Playing
                        && !self.editor.play.ejected
                    {
                        self.give_mouse_to_game(self.editor.play.cursor_released);
                    }
                }
            }
            HostInput::Focused(true) => self.editor.viewport.is_away = false,
            HostInput::Focused(false) => {
                self.end_camera_drag();
                self.end_stroke();
                self.editor.viewport.is_away = true;
                // The next click may be in a float window, and select something else. The
                // field of a dialog keeps the keyboard: it is the only one there.
                if !self.dialog_has_keys() {
                    self.crusty_gui.leave_text();
                }
                // Release play-mode cursor on unfocus
                if self.game_has_mouse() {
                    self.give_mouse_to_game(false);
                }
            }
            _ => {}
        }
        // Last: the hotkeys above read the keys that were held before
        // this one.
        if let Some(im) = self.core.game_world.resource_mut::<InputManager>() {
            im.handle_host_input(input);
        }
    }

    /// Build the previews of all active mesh editors.
    ///
    /// Must be called **before** the secondary-window render loop so each
    /// preview can be chained with its window's acquire → UI → present chain.
    /// This keeps the preview render and the UI sample in the **same**
    /// Vulkan submission, eliminating cross-submission layout/memory issues.
    pub fn build_mesh_previews(&mut self) -> Vec<(String, PreviewPass)> {
        use rust_engine::engine::editor::mesh_editor::MeshView;
        if self.editor.scene.mesh_editors.is_empty() {
            return Vec::new();
        }
        if let Some(renderer) = &self.editor.mesh_preview_renderer {
            self.editor
                .scene
                .asset_docs
                .ensure_renderer(renderer, &self.core.renderer.gpu);
        }
        let materials = &self.core.materials;
        let renderer = &self.editor.scene.asset_docs.renderer;
        let mut highlight = materials.fallback().clone();
        let color = rust_engine::engine::editor::theme::Palette::invariant_selection().outline;
        highlight.base_color_factor = [color.r, color.g, color.b, 1.0];
        highlight.emissive_factor = [color.r * 0.4, color.g * 0.4, color.b * 0.4];
        // Pre-load meshes that haven't been imported yet.
        {
            let paths_to_load: Vec<String> = {
                let meshes = self.core.asset_manager.meshes.read();
                self.editor
                    .scene
                    .mesh_editors
                    .values()
                    .filter(|data| data.preview.is_none())
                    .filter(|data| !meshes.is_pinned(&data.mesh_path))
                    .filter(|data| !self.failed_meshes.1.contains_key(&data.mesh_path))
                    .map(|data| data.mesh_path.clone())
                    .collect()
            };
            for path in paths_to_load {
                match self.core.asset_manager.load_model_gpu(&path) {
                    Ok((indices, _)) => {
                        log::info!(
                            "Pre-loaded mesh '{}' for preview ({} submeshes)",
                            path,
                            indices.len()
                        );
                    }
                    Err(e) => {
                        let error = format!("Failed to load mesh '{path}': {e}");
                        self.failed_meshes.1.insert(path, error);
                    }
                }
            }
        }

        let mut result = Vec::new();
        {
            let meshes = self.core.asset_manager.meshes.read();
            for (key, data) in self.editor.scene.mesh_editors.iter_mut() {
                // Lazy-init preview state
                if data.preview.is_none() {
                    if let Some(ref renderer) = self.editor.mesh_preview_renderer {
                        match rust_engine::engine::editor::mesh_editor::MeshPreviewState::new(
                            renderer,
                            &meshes,
                            &data.mesh_path,
                        ) {
                            Ok(mut state) => {
                                if let Ok(model) =
                                    self.core.asset_manager.models.peek_or_read(&data.mesh_path)
                                {
                                    state.set_bind_pose(&model);
                                }
                                // Initialize the image layout (General) before any
                                // GUI pass can sample it — a fresh image is in
                                // Undefined layout, which is a validation panic.
                                if let Err(e) = state.texture.clear(
                                    self.core.renderer.gpu.queue.clone(),
                                    self.core.renderer.gpu.command_buffer_allocator.clone(),
                                ) {
                                    eprintln!("Mesh preview clear failed: {}", e);
                                }
                                data.preview = Some(state);
                            }
                            Err(e) => {
                                eprintln!("Failed to create mesh preview: {}", e);
                            }
                        }
                    }
                }

                if let Some(ref mut preview) = data.preview {
                    let (pw, ph) = preview.size;
                    // Resize if needed
                    if pw > 0
                        && ph > 0
                        && (pw != preview.texture.width() || ph != preview.texture.height())
                    {
                        if let Some(ref renderer) = self.editor.mesh_preview_renderer {
                            if let Ok(true) = preview.resize(renderer, pw, ph) {
                                data.preview_dirty = true;
                                // Same layout-init as at creation: the resized
                                // image must never be sampled while Undefined.
                                if let Err(e) = preview.texture.clear(
                                    self.core.renderer.gpu.queue.clone(),
                                    self.core.renderer.gpu.command_buffer_allocator.clone(),
                                ) {
                                    eprintln!("Mesh preview clear failed: {}", e);
                                }
                            }
                        }
                    }

                    // Always render the preview when we have mesh data and a
                    // valid size.  The preview must be in the submission chain every
                    // frame (matching the main viewport pattern) so vulkano's
                    // AutoCommandBufferBuilder in the UI pass correctly tracks
                    // the image layout transition and inserts a proper barrier
                    // with memory-visibility flags.  Rendering only when dirty
                    // leaves frames without a preview, and the UI builder
                    // then inserts an Undefined→ShaderReadOnlyOptimal barrier
                    // that can discard content (white square).
                    if !preview.mesh_indices.is_empty()
                        && preview.bind.is_some()
                        && pw > 0
                        && ph > 0
                    {
                        if let Some(renderer) = renderer {
                            let slot = |i| {
                                if data.highlight == Some(i) {
                                    return &highlight;
                                }
                                match data
                                    .changes
                                    .slots
                                    .get(i)
                                    .filter(|_| data.view != MeshView::Clay)
                                {
                                    Some(slot) => materials.preview(&slot.material_path),
                                    None => materials.fallback(),
                                }
                            };
                            match renderer.render_slots(
                                preview,
                                &meshes,
                                data.view == MeshView::Wireframe,
                                slot,
                            ) {
                                Ok(Some(preview)) => {
                                    result.push((key.clone(), preview));
                                    data.preview_dirty = false;
                                }
                                Ok(None) => {}
                                Err(e) => log::warn!("Mesh preview render error: {e}"),
                            }
                        }
                    }
                }
            }
        }
        result
    }

    /// Build the blend space tabs' previews (ticket 08):
    /// `build_mesh_previews` for the other embedded viewport. Keys are
    /// the tab ids (`blendspace:<path>`), so `main.rs` routes each preview
    /// to the window hosting the tab. The pose was evaluated on the main thread by
    /// the panel; here it becomes a fresh palette set and a recorded pass.
    pub fn build_blend_space_previews(&mut self) -> Vec<(String, PreviewPass)> {
        let Some(renderer) = self.editor.mesh_preview_renderer.as_ref() else {
            return Vec::new();
        };
        let editors = &mut self.editor.scene.blend_space_editors;
        let meshes: Vec<String> = editors
            .values()
            .filter_map(|s| s.preview.mesh.clone())
            .collect();
        Self::load_preview_meshes(&self.core.asset_manager, &meshes, "Blend space preview");
        let queue = self.core.renderer.gpu.queue.clone();
        let cb_alloc = self.core.renderer.gpu.command_buffer_allocator.clone();
        let meshes = self.core.asset_manager.meshes.read();
        let mut result = Vec::new();
        for (key, st) in editors.iter_mut() {
            let pv = &mut st.preview;
            let target = SkinnedPreviewTarget {
                mesh: &pv.mesh,
                gpu: &mut pv.gpu,
                gpu_mesh: &mut pv.gpu_mesh,
                skeleton: pv.skeleton.as_ref(),
                what: "Blend space preview",
            };
            if let Some(preview) =
                record_skinned_preview(renderer, &meshes, &queue, &cb_alloc, target)
            {
                result.push((format!("blendspace:{key}"), preview));
            }
        }
        result
    }

    /// The Anim Preview panel's preview (doc-layouts ticket 03), keyed by
    /// the panel's tab id so `main.rs` routes it like a blend space tab's.
    /// Runs first in the frame: it prunes the previews the panel did not
    /// draw last frame, so what remains is the one the panel shows — the
    /// one preview under the one key, and the one target the packet build
    /// and the float pass register. (A second entry only ever exists between
    /// the panel's draw and this prune.)
    pub fn build_anim_previews(&mut self) -> Vec<(String, PreviewPass)> {
        self.prune_anim_previews();
        let Some(renderer) = self.editor.mesh_preview_renderer.as_ref() else {
            return Vec::new();
        };
        let previews = &mut self.editor.scene.anim_previews;
        let meshes: Vec<String> = previews.values().filter_map(|p| p.mesh.clone()).collect();
        Self::load_preview_meshes(&self.core.asset_manager, &meshes, "Anim preview");
        let queue = self.core.renderer.gpu.queue.clone();
        let cb_alloc = self.core.renderer.gpu.command_buffer_allocator.clone();
        let meshes = self.core.asset_manager.meshes.read();
        let mut result = Vec::new();
        for pv in previews.values_mut() {
            let target = SkinnedPreviewTarget {
                mesh: &pv.mesh,
                gpu: &mut pv.gpu,
                gpu_mesh: &mut pv.gpu_mesh,
                skeleton: pv.skeleton.as_ref(),
                what: "Anim preview",
            };
            if let Some(preview) =
                record_skinned_preview(renderer, &meshes, &queue, &cb_alloc, target)
            {
                result.push((ANIM_PREVIEW_TAB.to_string(), preview));
                break;
            }
        }
        result
    }

    /// Upload the meshes the previews resolved to but the GPU has not seen.
    fn load_preview_meshes(
        assets: &rust_engine::engine::assets::AssetManager,
        wanted: &[String],
        what: &str,
    ) {
        let to_load: Vec<&String> = {
            let meshes = assets.meshes.read();
            wanted.iter().filter(|p| !meshes.is_pinned(p)).collect()
        };
        for path in to_load {
            if let Err(e) = assets.load_model_gpu(path) {
                eprintln!("{what}: failed to load mesh '{path}': {e}");
            }
        }
    }

    pub fn render(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        rust_engine::profile_function!();

        // Poll render thread events
        if let Some(ref rt) = self.core.render_thread {
            for event in rt.poll_events() {
                match event {
                    rust_engine::engine::rendering::frame_packet::RenderEvent::SwapchainRecreated { dimensions } => {
                        log::info!("editor: swapchain recreated to {}x{}", dimensions[0], dimensions[1]);
                        self.editor.viewport.pending_sync = true;
                        if let Some(smoke) = &mut self.smoke {
                            smoke.swapchain_recreated(dimensions);
                        }
                    }
                    rust_engine::engine::rendering::frame_packet::RenderEvent::RenderError { message } => {
                        // Surface on the terminal and in the editor console —
                        // no logger is installed, so log:: alone is invisible.
                        eprintln!("editor: render thread error: {}", message);
                        self.editor.console.messages.push(LogMessage::error(format!(
                            "Render thread error: {}",
                            message
                        )));
                    }
                    rust_engine::engine::rendering::frame_packet::RenderEvent::CrustyTexturesRegistered(regs) => {
                        self.editor
                            .scene
                            .asset_browser
                            .thumbnails
                            .apply_crusty_registered(regs);
                    }
                    rust_engine::engine::rendering::frame_packet::RenderEvent::ViewportPicture(picture, pixels) => {
                        let scene = &mut self.editor.scene;
                        scene.pictures.arrived(&picture);
                        let thumbnails = &mut scene.asset_browser.thumbnails;
                        thumbnails.save_scene_picture(picture, pixels);
                    }
                    rust_engine::engine::rendering::frame_packet::RenderEvent::CrustyNativeRegistered(regs) => {
                        for (key, tid) in regs {
                            if let Some(k) = key.strip_prefix("mesh_preview:") {
                                if let Some(entry) = self.crusty_mesh_textures.get_mut(k) {
                                    entry.id = Some(tid);
                                }
                            } else if let Some(k) = key.strip_prefix("bs_preview:") {
                                if let Some(entry) = self.crusty_blend_textures.get_mut(k) {
                                    entry.id = Some(tid);
                                }
                            } else if key.starts_with(asset_docs::PICTURE) {
                                self.editor.scene.asset_docs.picture_has_id(&key, tid);
                            } else if key == ANIM_PREVIEW_TAB {
                                if let Some(entry) = self.crusty_anim_texture.as_mut() {
                                    entry.id = Some(tid);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        let mut shot = Shot {
            cut: self.core.game_world.camera_cut_id(),
            camera: None,
        };
        if !self.camera_is_the_editors() {
            shot.camera = self.sync_camera_from_ecs();
        }

        self.core.renderer.camera_3d.position = self.editor.viewport.camera.position();
        self.core.renderer.camera_3d.direction = self.editor.viewport.camera.direction;
        self.core.renderer.camera_3d.up = self.editor.viewport.camera.up;
        self.core.renderer.camera_3d.fov = self.editor.viewport.camera.fov;
        self.core.renderer.camera_3d.near = self.editor.viewport.camera.near;
        self.core.renderer.camera_3d.far = self.editor.viewport.camera.far;
        self.core.renderer.camera_3d.aspect_ratio = self.editor.viewport.camera.aspect_ratio;

        let is_editing = self.play_mode() == PlayMode::Edit;
        if is_editing {
            // Of a scene that was just opened: else what is hidden is in one picture.
            self.document().apply_flags();
        }
        let transform_cache = self
            .core
            .game_world
            .resource::<TransformCache>()
            .expect("TransformCache resource missing");
        // Also while the game stands still or runs beside the editor: the panels show it.
        let has_outline = self.play_mode() != PlayMode::Playing || self.editor.play.ejected;
        let outlined = if has_outline {
            let world = self.core.game_world.hecs();
            self.editor.scene.selection.outlined(world)
        } else {
            Default::default()
        };
        let paint = (self.core.world_streamer).frame_paint(&self.core.materials);
        let prepared = render_loop::prepare_mesh_data(
            self.core.game_world.hecs(),
            &self.core.asset_manager,
            transform_cache,
            &mut self.core.skinning,
            self.core.frame_number,
            &self.core.materials,
            &mut self.core.draw_list,
            self.core.output.checks(self.core.frame_number),
            false,
            &outlined,
            paint.as_ref(),
        )?;
        let (light_data, sky) = self.outdoor_light.prepare(self.core.game_world.hecs());
        // Here and not after the interface: what that adds has no transform yet.
        let (local_lights, warning) = self.local_lights.gather(
            self.core.game_world.hecs(),
            transform_cache,
            self.editor.viewport.camera.position(),
        );
        if let Some(message) = warning {
            self.editor
                .console
                .messages
                .push(LogMessage::warning(message));
        }

        {
            let tc = self
                .core
                .game_world
                .resource::<TransformCache>()
                .expect("TransformCache resource missing");
            let dt = self.core.game_loop.delta();
            render_loop::prepare_plankton_data(
                self.core.game_world.hecs(),
                &mut self.core.plankton_emitter_buffer,
                tc,
                dt,
            );
        }

        if self.editor.viewport.pending_sync {
            let (vp_width, vp_height) = self.editor.viewport.size;
            if vp_width > 0 && vp_height > 0 {
                self.editor
                    .viewport
                    .camera
                    .set_viewport_size(vp_width as f32, vp_height as f32);
                self.core
                    .renderer
                    .camera_3d
                    .set_viewport_size(vp_width as f32, vp_height as f32);
            }
            self.editor.viewport.pending_sync = false;
        }

        // Update camera for current viewport size (render thread handles the actual texture resize)
        let (vp_width, vp_height) = self.editor.viewport.size;
        if vp_width > 0 && vp_height > 0 {
            self.editor
                .viewport
                .camera
                .set_viewport_size(vp_width as f32, vp_height as f32);
            self.core
                .renderer
                .camera_3d
                .set_viewport_size(vp_width as f32, vp_height as f32);
        }

        // What the viewport's View menu shows.
        let shows = &self.editor.viewport.settings;
        let world = self.core.game_world.hecs();
        let lines = &mut self.core.debug_draw_buffer;

        // Plugin debug overlays (39.8 D7): the collider wireframes come from
        // `RapierPhysicsPlugin`, so with it disabled nothing is drawn and this
        // path never mentions physics.
        let options = rust_engine::engine::debug_draw::DebugDrawOptions {
            gizmos: shows.gizmos_visible,
            collision: shows.collision_visible,
        };
        if shows.gizmos_visible || shows.collision_visible {
            self.core.plugin_set.run_debug_draw(world, options, lines);
        }
        if shows.gizmos_visible {
            use rust_engine::engine::{animation, audio, ecs};
            let tc = self
                .core
                .game_world
                .resource::<TransformCache>()
                .expect("TransformCache resource missing");
            // Bones and IK effectors, for skeletons with debug_draw_visible.
            animation::debug_draw::submit_skeleton_debug_draws(world, lines, tc);
            animation::debug_draw::submit_ik_debug_draws(world, lines, tc);
            if !is_editing {
                audio::debug_draw::submit_audio_debug_draws(world, lines);
            }
            ecs::plankton_debug_draw::submit_plankton_debug_draws(world, lines);
        }

        // Cooked collision: chunk wireframe / grid overlay.
        if let Some(collision) = self.core.game_world.resource::<CollisionWorld>() {
            // Collision wireframes are static and huge (millions of lines for
            // a large world) — cache the uploaded GPU buffer and rebuild only
            // when the chunk contents or toggles change.
            let key = (
                self.editor.scene.registry.active_id,
                collision.generation(),
                shows.collision_visible,
                shows.collision_grid_visible,
            );
            if self.core.collision_debug_cache.as_ref().map(|c| c.key) != Some(key) {
                let mut lines = rust_engine::engine::debug_draw::DebugDrawBuffer::new();
                collision.submit_debug_draws(
                    shows.collision_visible,
                    shows.collision_grid_visible,
                    &mut lines,
                );
                let (depth_lines, _) = lines.drain();
                self.core.collision_debug_cache = Some(CollisionDebugCache {
                    key,
                    lines: render_loop::upload_debug_lines(&depth_lines, &self.core.renderer),
                });
            }
        }

        let debug_draw_data = {
            let mut data = render_loop::prepare_debug_draw_data(
                &mut self.core.debug_draw_buffer,
                &self.core.renderer,
            );
            if let Some((buf, count)) = self
                .core
                .collision_debug_cache
                .as_ref()
                .and_then(|c| c.lines.clone())
            {
                data.static_depth_buffer = Some(buf);
                data.static_depth_vertex_count = count;
            }
            data
        };

        let window_size = self.core.output.size();
        let (vp_w, vp_h) = self.editor.viewport.size;
        let mut packet = FramePacket::build_editor(
            prepared.meshes,
            self.core.materials.table().clone(),
            light_data,
            self.editor.viewport.camera.view(),
            self.editor.viewport.grid_visible && is_editing,
            debug_draw_data,
            [window_size.width, window_size.height],
            Some([vp_w, vp_h]),
            self.core.frame_number,
            std::mem::take(&mut self.core.plankton_emitter_buffer),
        );
        packet.sky = sky;
        let drawn_scene = self.scene_as_saved();
        packet.palette = Some(prepared.palette);
        packet.cull_check = prepared.cull_check;
        let streamer = &self.core.world_streamer;
        packet.paint = paint;
        packet.props =
            streamer.frame_props(self.core.draw_list.forced_level, &self.core.materials)?;
        packet.local_lights = local_lights;
        if self.editor.viewport.settings.shading == Shading::Wireframe {
            packet.show_wireframe();
        }
        packet.post_processing.render_scale_percent = match &self.smoke {
            Some(smoke) => smoke.render_scale_percent(),
            None => self.editor.viewport.settings.render_scale_percent,
        };
        packet.debug_view = self.core.current_debug_view;
        packet.outline = self.selection_outline(prepared.outline);
        self.core.frame_number += 1;

        let physics_ref = self
            .core
            .game_world
            .resource::<PhysicsWorld>()
            .expect("PhysicsWorld resource missing");
        self.editor.ui.profiler_panel.set_runtime_counters(
            None,
            ResourceCounters::collect(
                self.core.game_world.hecs(),
                &self.core.asset_manager,
                physics_ref,
            ),
        );

        let current_play_mode = self.play_mode();

        let game_has_mouse = self.game_has_mouse();
        let in_graph = self.active_graph_key().is_some();
        let play_view = self.play_view();
        let in_prefab = self.in_prefab();
        let scene = &mut self.editor.scene;
        scene.hierarchy_panel.in_prefab = in_prefab;
        scene.hierarchy_panel.can_paste = !scene.clipboard.is_empty();
        self.look_for_prefabs();
        self.look_for_input_users();
        self.look_for_uses();
        let can_show_wireframe = self.core.can_show_wireframe();

        // Derive dirty flag from the active command history each frame so it stays in sync.
        // Done BEFORE we take the mutable borrow of command_history below.
        self.editor.scene.active_dirty = self.editor.scene.is_dirty();
        let active_dirty = self.editor.scene.active_dirty;
        let editor_dirty = self.dirty_document_tabs();
        let active_scene_id = self.editor.scene.registry.active_id;
        let current_scene_name = self.editor.scene.current_scene_name.clone();
        let debug_toggles = rust_engine::engine::editor::menu_bar_crusty::DebugToggles {
            collision_grid: self.editor.viewport.settings.collision_grid_visible,
        };
        let save_row = self.save_name();
        let scene_in_front = self.edit_target_document().is_none();
        let mut save_reimports = false;
        let (save_name, save_unsaved, save_blocked) = match self.save_target(self.key_owner()) {
            SaveTarget::Document(kind, key) => {
                let tab = self.edit_target_document().unwrap_or_default();
                let unsaved = editor_dirty.contains(&tab);
                let scene = &mut self.editor.scene;
                save_reimports = kind == SecondaryWindowKind::Mesh
                    && scene
                        .mesh_editors
                        .get(&key)
                        .is_some_and(|it| it.reimports_on_save());
                let blocked = match kind {
                    SecondaryWindowKind::BlendSpace => scene
                        .blend_space_editors
                        .get(&key)
                        .and_then(|it| it.save_blocked()),
                    SecondaryWindowKind::Table => {
                        scene.table_editors.get_mut(&key).and_then(|it| {
                            (!it.mistakes().is_empty()
                                || it.open_cell().is_some_and(|c| c.wrong.is_some()))
                            .then(|| "Fix the highlighted table values".to_string())
                        })
                    }
                    _ => None,
                };
                (key, unsaved, blocked)
            }
            _ => (
                current_scene_name.clone(),
                active_dirty,
                (self.play_mode() != PlayMode::Edit).then(|| {
                    rust_engine::engine::editor::status_bar_crusty::STOP_TO_SAVE.to_string()
                }),
            ),
        };

        // Compute layout rects for the crusty pass, in points.
        use rust_engine::engine::editor::dock_crusty::{Pos2 as CPos2, Rect as CRect};
        use rust_engine::engine::editor::menu_bar_crusty;
        let ui_scale = self.editor.ui.settings.prefs.ui_scale;
        let size = self.core.output.size();
        self.crusty_gui
            .set_screen_size(size.width as f32, size.height as f32);
        if self
            .crusty_gui
            .request_scale(editor_scale(self.core.output.window(), ui_scale))
        {
            self.applied_ui_scale = ui_scale;
        }
        let crusty_screen_rect = self.crusty_gui.screen_rect();
        let CPos2 {
            x: screen_w,
            y: screen_h,
        } = crusty_screen_rect.max;
        let crusty_menu_bar_rect =
            CRect::from_min_max(CPos2::ZERO, CPos2::new(screen_w, menu_bar_crusty::HEIGHT));
        if self.editor.scene.asset_browser.take_wants_to_show() {
            self.show_tab(EditorTab::AssetBrowser);
        }
        // The document tabs, over everything that belongs to the open one.
        // Not while a tab is carried: the strip it left empty keeps its place,
        // which would go to a document docked beside it.
        if self.crusty_dock_drag.is_none() {
            self.editor.ui.crusty_dock.settle();
        }
        let crusty_strip_rect = CRect::from_min_max(
            CPos2::new(0.0, crusty_menu_bar_rect.max.y),
            CPos2::new(
                screen_w,
                crusty_menu_bar_rect.max.y + self.editor.ui.crusty_dock.strip_height(),
            ),
        );
        let crusty_status_bar_rect = CRect::from_min_max(
            CPos2::new(0.0, screen_h - 28.0),
            CPos2::new(screen_w, screen_h),
        );
        let dock_h = crusty_status_bar_rect.min.y - crusty_strip_rect.max.y;
        let window = crusty_screen_rect.size();
        self.editor.ui.crusty_dock.fit(window, dock_h);

        let is_hovering_files = self.crusty_gui.is_hovering_external_files();

        if self.editor.ui.settings.take_project_saved() {
            self.apply_project_settings();
        }

        self.poll_background();

        // Detect tab switch: if the dock's currently-focused viewport tab is
        // not the active scene id, perform a swap.
        let focused_scene = self.editor.ui.crusty_dock.focused_viewport_id();
        if let Some(focused_scene_id) = focused_scene {
            if focused_scene_id != self.editor.scene.registry.active_id {
                self.switch_to_scene(focused_scene_id);
            }
        }

        // Menu and toolbar actions are recorded after this runs (the crusty layout is at the
        // end of the frame), so apply last frame's.
        let action = std::mem::replace(&mut self.crusty_menu_action, MenuAction::None);
        self.handle_menu_action(action);

        // Process OS file drops (files dragged from Windows Explorer / file manager)
        let dropped_files = self.crusty_gui.take_dropped_files();
        if !dropped_files.is_empty() {
            self.import_dropped_files(dropped_files);
        }

        // Process asset browser events
        let asset_events: Vec<_> = self.editor.scene.asset_browser.events.drain().collect();
        for event in asset_events {
            self.editor.scene.cooked_collision.invalidate();
            match event {
                AssetBrowserEvent::ClipsOpened { path } => {
                    let path = asset_source::with_slashes(&path);
                    self.open_asset_document(AssetDocKind::Clip, path);
                }
                AssetBrowserEvent::AssetOpened { id } => {
                    // Extract metadata fields before mutating self
                    let meta_info = self
                        .editor
                        .scene
                        .asset_browser
                        .registry
                        .get(id)
                        .map(|m| (m.asset_type, m.path.clone()));
                    if let Some((asset_type, meta_path)) = meta_info {
                        let registry = &self.editor.scene.asset_browser.registry;
                        let opens_as_mesh = match (asset_type, registry.has_mesh(&meta_path)) {
                            (AssetType::Model, Some(has_mesh)) => has_mesh,
                            // The job that looks at the sources was not there yet.
                            (AssetType::Model, None) => {
                                let files = AssetFiles::game();
                                match import::contents(&files, &meta_path.to_string_lossy()) {
                                    Ok(in_it) => in_it.has_mesh,
                                    Err(e) => {
                                        let error = LogMessage::error(format!("Cannot open {e}"));
                                        self.editor.console.messages.push(error);
                                        continue;
                                    }
                                }
                            }
                            _ => asset_type == AssetType::Mesh,
                        };
                        if matches!(asset_type, AssetType::Scene | AssetType::Prefab) {
                            self.open_scene(&asset_source::with_slashes(&meta_path));
                        } else if opens_as_mesh {
                            // Open mesh editor tab
                            let relative =
                                asset_source::to_content_relative(&meta_path.to_string_lossy());
                            self.hydration_failed.remove(&format!("mesh:{relative}"));
                            if !self.editor.scene.mesh_editors.contains_key(&relative) {
                                if let Err(e) = self.open_mesh_document(&relative) {
                                    self.editor.console.messages.push(LogMessage::error(format!(
                                        "Failed to open mesh '{relative}': {e}"
                                    )));
                                    continue;
                                }
                                self.open_mesh_as_tab(relative);
                            } else {
                                // Already open: surface the docked tab. A tab
                                // living in a float OS window stays there.
                                #[cfg(feature = "editor")]
                                let in_float =
                                    self.crusty_float_hosts_tab(&format!("mesh:{relative}"));
                                #[cfg(not(feature = "editor"))]
                                let in_float = false;
                                if !in_float {
                                    self.open_mesh_as_tab(relative);
                                }
                            }
                        } else if asset_type == AssetType::Graph
                            || asset_type == AssetType::AnimGraph
                        {
                            // Open node graph editor tab (Task 40 P4/P6;
                            // `.animgraph` rides the same path with its own
                            // node library, Task 41).
                            let relative =
                                asset_source::to_content_relative(&meta_path.to_string_lossy());
                            #[cfg(feature = "editor")]
                            self.open_graph_document(relative);
                            #[cfg(not(feature = "editor"))]
                            let _ = relative;
                        } else if asset_type == AssetType::Curve {
                            // Open the `.curve` editor tab (45-A P8b).
                            let relative =
                                asset_source::to_content_relative(&meta_path.to_string_lossy());
                            #[cfg(feature = "editor")]
                            self.open_curve_document(relative);
                            #[cfg(not(feature = "editor"))]
                            let _ = relative;
                        } else if asset_type == AssetType::BlendSpace {
                            // Open the `.blendspace` editor tab (Task 41.5).
                            let relative =
                                asset_source::to_content_relative(&meta_path.to_string_lossy());
                            #[cfg(feature = "editor")]
                            self.open_blend_space_document(relative);
                            #[cfg(not(feature = "editor"))]
                            let _ = relative;
                        } else if let Some(kind) = AssetDocKind::of_asset(asset_type) {
                            let path = asset_source::with_slashes(&meta_path);
                            self.open_asset_document(kind, path);
                        } else if asset_type == AssetType::Table {
                            #[cfg(feature = "editor")]
                            self.open_table_document(asset_source::with_slashes(&meta_path));
                        } else if asset_source::to_content_relative(&meta_path.to_string_lossy())
                            == INPUT_FILE
                        {
                            self.editor.ui.settings.open_project(ProjectPage::Input);
                        }
                    }
                }
                AssetBrowserEvent::CreateVariant { path } => self.create_variant(&path),
                AssetBrowserEvent::Reimport { path } => {
                    self.reimport(&[path]);
                }
                AssetBrowserEvent::RevealInExplorer { path } => {
                    let full_path = self
                        .editor
                        .scene
                        .asset_browser
                        .registry
                        .root_path()
                        .join(&path);
                    file_manager::reveal(&full_path);
                }
                AssetBrowserEvent::OpenInSystem { path } => {
                    let root = self.editor.scene.asset_browser.registry.root_path();
                    file_manager::open(&root.join(path));
                }
                AssetBrowserEvent::AssetDeleted { id, path } => {
                    let files = AssetFiles::game();
                    match import::delete_asset(&files, &path.to_string_lossy()) {
                        Ok(()) => {
                            self.editor
                                .console
                                .messages
                                .push(LogMessage::info(format!("Deleted: {}", path.display())));
                            if self.editor.scene.asset_browser.selection.is_selected(id) {
                                self.editor.scene.asset_browser.selection.remove(id);
                            }
                            self.editor.scene.asset_browser.request_rescan();
                        }
                        Err(e) => {
                            self.editor.console.messages.push(LogMessage::error(format!(
                                "Failed to delete {}: {}",
                                path.display(),
                                e
                            )));
                            eprintln!("Failed to delete file: {}", e);
                        }
                    }
                }
                AssetBrowserEvent::AssetRenamed {
                    id,
                    old_name,
                    new_name,
                } => {
                    if let Some(metadata) = self.editor.scene.asset_browser.registry.get(id) {
                        let old_path = metadata.path.clone();
                        let extension = old_path
                            .extension()
                            .map(|e| format!(".{}", e.to_string_lossy()))
                            .unwrap_or_default();
                        let new_path = old_path.with_file_name(format!("{new_name}{extension}"));

                        if new_name.is_empty() || new_name.trim().is_empty() {
                            self.editor.console.messages.push(LogMessage::error(
                                "Cannot rename: name cannot be empty".to_string(),
                            ));
                        } else if new_name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
                        {
                            self.editor.console.messages.push(LogMessage::error(
                                "Cannot rename: name contains invalid characters".to_string(),
                            ));
                        } else {
                            match move_asset(&old_path, &new_path) {
                                Ok(()) => {
                                    self.editor.console.messages.push(LogMessage::info(format!(
                                        "Renamed '{}' to '{}'",
                                        old_name, new_name
                                    )));
                                    self.editor.scene.asset_browser.request_rescan();
                                    let renamed = [&old_path, &new_path];
                                    self.use_clips_of(
                                        renamed.map(|p| asset_source::with_slashes(p)),
                                    );
                                    self.tell_users_of(&old_path, &new_path);
                                }
                                Err(e) => {
                                    self.editor.console.messages.push(LogMessage::error(format!(
                                        "Failed to rename '{}': {}",
                                        old_name, e
                                    )));
                                    eprintln!("Failed to rename file: {}", e);
                                }
                            }
                        }
                    }
                }
                AssetBrowserEvent::CreateFolder { parent_path } => {
                    let full_parent = self
                        .editor
                        .scene
                        .asset_browser
                        .registry
                        .root_path()
                        .join(&parent_path);
                    let base_name = "New Folder";
                    let mut new_name = base_name.to_string();
                    let mut counter = 1;
                    while full_parent.join(&new_name).exists() {
                        new_name = format!("{} {}", base_name, counter);
                        counter += 1;
                    }
                    let new_folder_path = full_parent.join(&new_name);
                    match std::fs::create_dir(&new_folder_path) {
                        Ok(()) => {
                            self.editor
                                .console
                                .messages
                                .push(LogMessage::info(format!("Created folder: {}", new_name)));
                            if !parent_path.as_os_str().is_empty() {
                                self.editor
                                    .scene
                                    .asset_browser
                                    .folder_expanded
                                    .insert(parent_path.clone());
                            }
                            self.editor.scene.asset_browser.request_rescan();
                            let relative_new_folder_path = parent_path.join(&new_name);
                            self.editor.scene.asset_browser.renaming = Some(RenameTarget::Folder {
                                path: relative_new_folder_path,
                                current_name: new_name.clone(),
                            });
                        }
                        Err(e) => {
                            self.editor
                                .console
                                .messages
                                .push(LogMessage::error(format!("Failed to create folder: {}", e)));
                            eprintln!("Failed to create folder: {}", e);
                        }
                    }
                }
                AssetBrowserEvent::FolderDeleted { path } => {
                    let full_path = self
                        .editor
                        .scene
                        .asset_browser
                        .registry
                        .root_path()
                        .join(&path);
                    let result = std::fs::remove_dir(&full_path)
                        .or_else(|_| std::fs::remove_dir_all(&full_path));
                    match result {
                        Ok(()) => {
                            self.editor.console.messages.push(LogMessage::info(format!(
                                "Deleted folder: {}",
                                path.display()
                            )));
                            if self.editor.scene.asset_browser.current_folder == path
                                || self
                                    .editor
                                    .scene
                                    .asset_browser
                                    .current_folder
                                    .starts_with(&path)
                            {
                                if let Some(parent) = path.parent() {
                                    self.editor.scene.asset_browser.current_folder =
                                        parent.to_path_buf();
                                } else {
                                    self.editor.scene.asset_browser.current_folder =
                                        std::path::PathBuf::new();
                                }
                            }
                        }
                        Err(e) => {
                            self.editor
                                .console
                                .messages
                                .push(LogMessage::error(format!("Failed to delete folder: {}", e)));
                            eprintln!("Failed to delete folder: {}", e);
                        }
                    }
                    // One that failed may have deleted some of it.
                    self.editor.scene.asset_browser.request_rescan();
                }
                AssetBrowserEvent::RevealFolderInExplorer { path } => {
                    let full_path = self
                        .editor
                        .scene
                        .asset_browser
                        .registry
                        .root_path()
                        .join(&path);
                    file_manager::reveal(&full_path);
                }
                AssetBrowserEvent::AssetMoved {
                    id: _,
                    old_path,
                    new_path,
                } => match move_asset(&old_path, &new_path) {
                    Ok(()) => {
                        self.editor.console.messages.push(LogMessage::info(format!(
                            "Moved '{}' to '{}'",
                            old_path
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| old_path.display().to_string()),
                            new_path
                                .parent()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| "root".to_string())
                        )));
                        self.editor.scene.asset_browser.request_rescan();
                        self.tell_users_of(&old_path, &new_path);
                        let moved = [&old_path, &new_path];
                        self.use_clips_of(moved.map(|p| asset_source::with_slashes(p)));
                    }
                    Err(e) => {
                        self.editor
                            .console
                            .messages
                            .push(LogMessage::error(format!("Failed to move file: {}", e)));
                        eprintln!("Failed to move file: {}", e);
                    }
                },
                AssetBrowserEvent::FolderMoved { old_path, new_path } => {
                    let full_old_path = self
                        .editor
                        .scene
                        .asset_browser
                        .registry
                        .root_path()
                        .join(&old_path);
                    let mut full_new_path = self
                        .editor
                        .scene
                        .asset_browser
                        .registry
                        .root_path()
                        .join(&new_path);
                    let mut final_new_path = new_path.clone();
                    let mut was_renamed = false;

                    if full_new_path.exists() {
                        let base_name = new_path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        let parent = new_path.parent().unwrap_or(std::path::Path::new(""));

                        let mut counter = 1;
                        loop {
                            let new_name = format!("{} ({})", base_name, counter);
                            let candidate = parent.join(&new_name);
                            let full_candidate = self
                                .editor
                                .scene
                                .asset_browser
                                .registry
                                .root_path()
                                .join(&candidate);
                            if !full_candidate.exists() {
                                final_new_path = candidate;
                                full_new_path = full_candidate;
                                was_renamed = true;
                                break;
                            }
                            counter += 1;
                            if counter > 100 {
                                self.editor.console.messages.push(LogMessage::error(format!(
                                    "Cannot move: too many folders named '{}' in target location",
                                    base_name
                                )));
                                continue;
                            }
                        }
                    }

                    match std::fs::rename(&full_old_path, &full_new_path) {
                        Ok(()) => {
                            let original_name = old_path
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| old_path.display().to_string());
                            let target_dir = final_new_path
                                .parent()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| "root".to_string());

                            if was_renamed {
                                let new_name = final_new_path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_string())
                                    .unwrap_or_default();
                                self.editor.console.messages.push(LogMessage::info(format!(
                                    "Moved folder '{}' to '{}' (renamed to '{}')",
                                    original_name, target_dir, new_name
                                )));
                            } else {
                                self.editor.console.messages.push(LogMessage::info(format!(
                                    "Moved folder '{}' to '{}'",
                                    original_name, target_dir
                                )));
                            }

                            if self
                                .editor
                                .scene
                                .asset_browser
                                .current_folder
                                .starts_with(&old_path)
                            {
                                if let Ok(relative) = self
                                    .editor
                                    .scene
                                    .asset_browser
                                    .current_folder
                                    .strip_prefix(&old_path)
                                {
                                    self.editor.scene.asset_browser.current_folder =
                                        final_new_path.join(relative);
                                } else {
                                    self.editor.scene.asset_browser.current_folder =
                                        final_new_path.clone();
                                }
                            }
                            self.editor.scene.asset_browser.request_rescan();
                            self.tell_users_of(&old_path, &final_new_path);
                        }
                        Err(e) => {
                            self.editor
                                .console
                                .messages
                                .push(LogMessage::error(format!("Failed to move folder: {}", e)));
                            eprintln!("Failed to move folder: {}", e);
                        }
                    }
                }
                AssetBrowserEvent::FolderRenamed { old_path, new_path } => {
                    let full_old_path = self
                        .editor
                        .scene
                        .asset_browser
                        .registry
                        .root_path()
                        .join(&old_path);
                    let full_new_path = self
                        .editor
                        .scene
                        .asset_browser
                        .registry
                        .root_path()
                        .join(&new_path);

                    let new_name = new_path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();

                    if new_name.is_empty() || new_name.trim().is_empty() {
                        self.editor.console.messages.push(LogMessage::error(
                            "Cannot rename: folder name cannot be empty".to_string(),
                        ));
                    } else if new_name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
                        self.editor.console.messages.push(LogMessage::error(
                            "Cannot rename: folder name contains invalid characters".to_string(),
                        ));
                    } else if full_new_path.exists() && full_new_path != full_old_path {
                        self.editor.console.messages.push(LogMessage::error(format!(
                            "Cannot rename: folder '{}' already exists",
                            new_name
                        )));
                    } else {
                        match std::fs::rename(&full_old_path, &full_new_path) {
                            Ok(()) => {
                                let old_name = old_path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_string())
                                    .unwrap_or_else(|| old_path.display().to_string());
                                self.editor.console.messages.push(LogMessage::info(format!(
                                    "Renamed folder '{}' to '{}'",
                                    old_name, new_name
                                )));
                                if self.editor.scene.asset_browser.current_folder == old_path
                                    || self
                                        .editor
                                        .scene
                                        .asset_browser
                                        .current_folder
                                        .starts_with(&old_path)
                                {
                                    if let Ok(relative) = self
                                        .editor
                                        .scene
                                        .asset_browser
                                        .current_folder
                                        .strip_prefix(&old_path)
                                    {
                                        self.editor.scene.asset_browser.current_folder =
                                            new_path.join(relative);
                                    } else {
                                        self.editor.scene.asset_browser.current_folder =
                                            new_path.clone();
                                    }
                                }
                                self.editor.scene.asset_browser.request_rescan();
                                self.tell_users_of(&old_path, &new_path);
                            }
                            Err(e) => {
                                self.editor.console.messages.push(LogMessage::error(format!(
                                    "Failed to rename folder: {}",
                                    e
                                )));
                                eprintln!("Failed to rename folder: {}", e);
                            }
                        }
                    }
                }
                AssetBrowserEvent::ImportFile { path, name } => {
                    self.import_files(vec![path], name.as_deref())
                }
                AssetBrowserEvent::CreateAsset {
                    asset_type,
                    parent_path,
                } => {
                    let full_parent = self
                        .editor
                        .scene
                        .asset_browser
                        .registry
                        .root_path()
                        .join(&parent_path);

                    // Create ▸ menu (blend space ticket 03): write the
                    // template, then the rescan selects the new row and
                    // enters inline rename — nothing auto-opens.
                    use rust_engine::engine::editor::asset_browser::templates;
                    match templates::create_asset_file(&full_parent, asset_type) {
                        Ok(Some(file_name)) => {
                            self.editor.console.messages.push(LogMessage::info(format!(
                                "Created {}: {}",
                                asset_type.display_name().to_lowercase(),
                                file_name.display()
                            )));
                            self.editor
                                .scene
                                .asset_browser
                                .select_and_rename_after_rescan(parent_path.join(file_name));
                        }
                        Ok(None) => {}
                        Err(e) => {
                            self.editor.console.messages.push(LogMessage::error(format!(
                                "Failed to create {}: {e}",
                                asset_type.display_name().to_lowercase()
                            )));
                        }
                    }
                }
                _ => {}
            }
        }

        // crusty-gui layout pass — the editor's sole UI. Runs before
        // `handle_frame_input` so its wants_* flags can gate game input
        // (camera, hotkeys) for the same frame.
        let mut crusty_close_tab: Option<String> = None;
        let mut crusty_ctx_close: Vec<String> = Vec::new();
        let mut crusty_docked = false;
        let mut layout_saved = false;
        let (mut toggles_bottom_panel, mut toggles_full_size) = (false, false);
        let mut crusty_float_drag: Option<(winit::window::WindowId, bool)> = None;
        let mut crusty_dialog_actions = Vec::new();
        let (mut opens_palette, mut chosen) = (false, None);
        let mut crusty_import_action = ImportDialogAction::None;
        // Graph-file descend (subgraph node, nested `.animgraph` state) in a
        // docked graph this frame (P6 / ticket 09); declared out here so it
        // outlives the layout block and can be applied once the panel borrows
        // are released.
        let mut graph_open_request: Option<
            rust_engine::engine::editor::graph_editor::GraphOpenRequest,
        > = None;
        let mut viewport_action = ViewportAction::default();
        let mut changes_answer = None;
        let mut viewport_tab = None;
        // Set by a graph toolbar's "Clear trace"; applied after the UI, where
        // the world is reachable (GS-3).
        let mut graph_clear_trace: Option<String> = None;
        // Which instance each graph tab is debugging, what it armed, and what
        // it asked the debugger for (GS-4). Applied after the UI for the same
        // reason "Clear trace" is: it writes to the running instances.
        let mut graph_debug: Vec<GraphDebugPlan> = Vec::new();
        // Toolbar quick-switch: the panel reports a style pick, the host
        // writes it into the same pref the Preferences window edits, so it
        // shows the overridden dot there and rides the debounced autosave.
        let mut graph_style_request: Option<WireStyle> = None;
        // Curve tabs that asked to be saved this frame (toolbar button or the
        // float window's own Ctrl+S). Saving reaches the plan/curve caches, so
        // it has to happen outside the panel borrows.
        let mut curve_save_requests: Vec<String> = Vec::new();
        let mut blend_space_save_requests: Vec<String> = Vec::new();
        let mut table_save_requests: Vec<String> = Vec::new();
        let crusty_result = {
            use rust_engine::engine::editor::asset_browser_crusty::{
                asset_browser_panel, AssetBrowserPanelCtx,
            };
            use rust_engine::engine::editor::blend_space_editor_crusty::{
                blend_space_editor_panel, BlendSpaceEditorPanelCtx,
            };
            use rust_engine::engine::editor::console_crusty::{console_panel, ConsolePanelCtx};
            use rust_engine::engine::editor::curve_editor_crusty::{
                curve_editor_panel, CurveEditorPanelCtx,
            };
            use rust_engine::engine::editor::dock_crusty;
            use rust_engine::engine::editor::graph_editor_crusty::{
                graph_editor_panel, GraphEditorPanelCtx,
            };
            use rust_engine::engine::editor::hierarchy_crusty::{
                hierarchy_panel, HierarchyPanelCtx,
            };
            use rust_engine::engine::editor::inspector_crusty::{
                inspector_panel, InspectorPanelCtx,
            };
            use rust_engine::engine::editor::main_toolbar_crusty::{main_toolbar, MainToolbarCtx};
            use rust_engine::engine::editor::menu_bar_crusty::{menu_bar_panel, MenuBarCtx};
            use rust_engine::engine::editor::mesh_editor_crusty::{
                mesh_editor_panel, MeshEditorPanelCtx,
            };
            use rust_engine::engine::editor::profiler_crusty::profiler_panel;
            use rust_engine::engine::editor::status_bar_crusty::{
                status_bar_panel, SaveTarget, StatusBarCtx,
            };
            use rust_engine::engine::editor::toasts_crusty::toasts_panel;
            use rust_engine::engine::editor::viewport_crusty::{viewport_panel, ViewportPanelCtx};
            // A tab dragged out of a float window: the OS window follows the
            // cursor; feed its position into the main dock as an external
            // drag so the compass/drop-zones light up for re-docking.
            let mut float_ext: Option<dock_crusty::ExternalDrag> = None;
            if let Some(Ok(main_origin)) = self.core.output.window().map(|w| w.inner_position()) {
                for (id, fw) in &self.crusty_floats {
                    if let (Some(drag), Some(screen)) = (&fw.drag_out, fw.drag_screen_pos()) {
                        float_ext = Some(dock_crusty::ExternalDrag {
                            tab_id: drag.tab.clone(),
                            pointer: self.crusty_gui.to_points(dock_crusty::Pos2::new(
                                screen.x - main_origin.x as f32,
                                screen.y - main_origin.y as f32,
                            )),
                            // The two windows can have different scales.
                            grab: self
                                .crusty_gui
                                .size_to_points(fw.gui.size_to_pixels(drag.grab)),
                            released: fw.released,
                            force: false,
                            ghost: false,
                        });
                        crusty_float_drag = Some((*id, fw.released));
                        break;
                    }
                }
            }
            for fw in self.crusty_floats.values_mut() {
                fw.released = false;
            }
            // P6: refresh subgraph cross-asset validation + build the resolver
            // for the canvas panels; list `.subgraph` assets for the create
            // menu. Both must precede the `&mut self.editor` panel bindings.
            // Restored tabs get their documents before anything reads them —
            // and before `revalidate_graph_refs`, so a hydrated subgraph host
            // shows its cross-asset errors on this frame rather than the next.
            self.hydrate_restored_tabs();
            let GraphResolverDocs {
                docs: graph_resolver_docs,
                curves: graph_curve_docs,
            } = self.revalidate_graph_refs();
            let subgraph_assets: Vec<String> = {
                let filter = rust_engine::engine::editor::AssetFilter {
                    asset_types: Some(vec![AssetType::Graph]),
                    include_subfolders: true,
                    ..Default::default()
                };
                self.editor
                    .scene
                    .asset_browser
                    .registry
                    .query(&filter)
                    .into_iter()
                    .filter(|m| m.path.extension().and_then(|e| e.to_str()) == Some("subgraph"))
                    .map(|m| asset_source::to_content_relative(&m.path.to_string_lossy()))
                    .collect()
            };
            // P9: graph canvas zoom limits from EditorPrefs.
            let graph_prefs = self.editor.ui.settings.prefs.graph;
            // Graph selection outline: preset-invariant except for Graphite's
            // achromatic carve-out, so it must come from the live theme.
            let graph_sel_outline = self.editor.services.theme.palette.selection.outline;
            self.keep_palette_to_its_scene();
            self.keep_sculpting_to_its_world();
            let can_sculpt = self.can_sculpt().is_ok();
            let edit = self.edit_menu();
            let key_owner = self.key_owner();
            // The graph side panels (Details, Variables) show the focused
            // graph document (per-document layouts ticket 02).
            let focused_graph_key = self.focused_graph_key();
            let cooked_collision = self.cooked_collision();
            let mut unsaved = self.unsaved_work();
            let running_task = self.running_task();
            let build = &self.editor.play.build_dialog;
            let builds = build.running().is_some();
            let stops_build = builds && !build.is_stopping();
            let waiting = self.waiting_in_front();
            let console = &mut self.editor.console;
            let fps = self.core.game_loop.fps();
            let delta_ms = self.core.game_loop.delta_ms();
            let streaming_overlay = if self.core.world_streamer.is_active() {
                let st = &self.core.world_streamer;
                Some(
                    rust_engine::engine::editor::viewport_crusty::StreamingOverlay {
                        cells: st.shown_cells().count(),
                        chunks: st.resident_chunk_count(),
                        in_flight: st.in_flight_count(),
                        ready: st.ready_queue_depth(),
                        worst_ms: st.worst_frame_ms(),
                    },
                )
            } else {
                None
            };
            let net_status = self.net.as_ref().map(|n| n.status_line());
            let world_object_info =
                rust_engine::engine::editor::world_object::WorldObjectInfo::from_streamer(
                    &self.core.world_streamer,
                    self.core.output.is_headless(),
                );
            // What a console command, a plugin or the game made is in the tree, too.
            // Not undone: the list of the roots, which no edit made.
            let mut doc = SceneDocument {
                world: self.core.game_world.hecs_mut(),
                roots: &mut self.editor.scene.roots,
                registry: &self.editor.scene.components,
                files: &self.editor.scene.files,
                path: &self.editor.scene.current_scene_relative,
            };
            match current_play_mode {
                PlayMode::Edit => doc.sync(),
                _ => doc.roots.sync(doc.world),
            }
            // Not undone: panels get a view of the scene. Only the previews below write, into
            // graphs that run.
            let (world, world_resources) = self.core.game_world.world_and_resources_mut();
            let scene_view = SceneView::new(world);
            let show_stat_fps = &mut self.editor.ui.show_stat_fps;
            let vp = &mut self.editor.viewport;
            let roots = &mut self.editor.scene.roots;
            let components = &self.editor.scene.components;
            let crusty_viewport_texture = self.crusty_viewport_texture;
            let hierarchy = &mut self.editor.scene.hierarchy_panel;
            let inspector = &mut self.editor.scene.inspector_panel;
            inspector.drive_eyedropper();
            hierarchy.picking = inspector.object_pick.is_some();
            let asset_browser = &mut self.editor.scene.asset_browser;
            let mesh_assets = asset_browser.registry.mesh_names();
            let profiler = &mut self.editor.ui.profiler_panel;
            let sel = &mut self.editor.scene.selection;
            let mesh_editors = &mut self.editor.scene.mesh_editors;
            let graph_editors = &mut self.editor.scene.graph_editors;
            let graph_lists = &mut self.editor.scene.graph_lists;
            let settings = &self.editor.ui.settings;
            let is_read = settings.broken_input().is_none();
            let actions = is_read.then(|| settings.saved_input());
            let (icons, registry) = (&self.crusty_icons, &asset_browser.registry);
            if graph_lists.give(graph_editors, icons, registry, actions) {
                let previews = self.editor.scene.anim_previews.values_mut();
                previews.for_each(|preview| preview.look_again());
            }
            let curve_editors = &mut self.editor.scene.curve_editors;
            let blend_space_editors = &mut self.editor.scene.blend_space_editors;
            let table_editors = &mut self.editor.scene.table_editors;
            let asset_docs = &mut self.editor.scene.asset_docs;
            let anim_panel = &mut self.editor.scene.anim_previews;
            let graph_registry = &self.editor.scene.node_registry;
            let anim_graph_registry = &self.editor.scene.anim_node_registry;
            // A frame-local snapshot: the preferences page edits the live
            // keymap mutably in the same block, and the graph panel only
            // reads. A rebind therefore takes effect next frame, which is
            // also the behaviour you want — the chord that committed the
            // rebind must not immediately fire its new action.
            let graph_keymap_snapshot = self.editor.services.keymap.clone();
            // Editor camera position, snapshotted for the GS-3 instance picker
            // (its distance column).
            let graph_camera = vp.camera.position().to_array();
            let graph_keymap = &graph_keymap_snapshot;
            let graph_clipboard = &mut self.editor.scene.graph_clipboard;
            // 45-A P7: bind each open graph tab to a running instance of it.
            // The rule itself lives in the engine
            // (`scripting::trace::viz_for_selection` — the selected entity
            // that runs this graph); resolved once per frame here rather than
            // once per tab draw, because the selection is the same for all of
            // them. Empty in edit mode, with nothing selected, or in a build
            // without the interpreter — and empty draws nothing.
            // Where the person asking "which Duck is that" is standing.
            let graph_camera_pos = graph_camera;
            // GS-4 rides along: each tab's armed marks resolve against the
            // instance it is bound to (so the canvas can flag the ones that
            // resolve to nothing), and the debugger command it raised last
            // frame travels out to be delivered after the UI, where the world
            // is reachable mutably.
            let graph_debug_tabs: Vec<GraphDebugTab> = graph_editors
                .iter_mut()
                .map(|(k, st)| GraphDebugTab {
                    path: k.clone(),
                    bind: st.exec_bind,
                    armed: st.armed_breakpoints(),
                    request: st.debug_request.take(),
                })
                .collect();
            let graph_exec = {
                let picked: Vec<hecs::Entity> = sel.all().to_vec();
                graph_exec_bindings(&*world, &*world_resources, &picked, &graph_debug_tabs)
            };
            graph_debug.extend(graph_debug_plan(&graph_debug_tabs, &graph_exec));
            // Every instance of every open graph, for the LIVE chip's picker
            // (GS-3). Present even when nothing is bound — "N RUNNING" is a
            // state, not an absence.
            let graph_instances = graph_instance_lists(
                &*world,
                &*world_resources,
                graph_camera_pos,
                graph_editors.keys(),
            );
            // Task 41 ticket 06: animation preview — candidates and the bound
            // preview per open `.animgraph` tab, the LIVE chip's binding rule.
            let anim_tabs: Vec<(String, Option<u64>)> = graph_editors
                .iter()
                .filter(|(k, _)| k.ends_with(".animgraph"))
                .map(|(k, st)| (k.clone(), st.anim_bind))
                .collect();
            let anim_instances =
                anim_instance_lists(&*world, graph_camera_pos, anim_tabs.iter().map(|(k, _)| k));
            let picked_bits: Vec<u64> = sel.all().iter().map(|e| e.to_bits().get()).collect();
            let mut anim_previews =
                anim_preview_bindings(&*world, &picked_bits, &anim_tabs, &anim_instances);
            fold_anim_panel_previews(&*world, anim_panel, &mut anim_previews);
            let anim_texture = self.crusty_anim_texture.as_ref().and_then(|e| e.id);
            let graph_focused_tab = self.editor.ui.crusty_dock.state.focused_tab.clone();
            let mesh_textures = &self.crusty_mesh_textures;
            let blend_textures = &self.crusty_blend_textures;
            let icons = &self.crusty_icons;
            // Both driven by the *active* runtime plugin set (39.8 §5.8/D7),
            // never by a pending manifest edit.
            let physics_inactive = !self
                .core
                .plugin_set
                .is_active(rust_engine::engine::plugins::PHYSICS_RAPIER_ID);
            let scripting_inactive = !self
                .core
                .plugin_set
                .is_active(rust_engine::engine::plugins::GRAPH_SCRIPTING_ID);
            let claw_inactive = !rust_engine::engine::scripting::claw_runs(world_resources);
            let gameplay_disabled = !self
                .core
                .plugin_set
                .is_active(crate::plugin::GAME_CLIENT_ID);
            // Owned snapshot: the manager needs to read the plugin set while
            // the settings window holds its plugin *pages* mutably.
            let plugin_model =
                rust_engine::engine::editor::plugin_manager::PluginManagerModel::build(
                    &self.core.plugin_set,
                    &self.editor.ui.settings.project,
                );
            let plugin_panel_entries = self.core.plugin_set.panel_menu_entries();
            let plugin_panel_titles: std::collections::HashMap<String, String> =
                plugin_panel_entries.iter().cloned().collect();
            let (titles, dirty_tabs) = dock_crusty::tab_titles(
                &self.editor.ui.crusty_dock.tree,
                dock_crusty::TabTitlesCtx {
                    active_id: active_scene_id,
                    active_name: &current_scene_name,
                    active_dirty,
                    dormant: &self.editor.scene.registry.dormant,
                    extra: self.crusty_dock_drag.as_deref(),
                    editor_dirty: &editor_dirty,
                    plugin_titles: &plugin_panel_titles,
                },
            );
            let prefab_tabs: Vec<_> = (self.editor.scene.registry.dormant.iter())
                .filter(|it| is_prefab(&it.relative_path))
                .map(|it| it.id)
                .chain(in_prefab.then_some(active_scene_id))
                .map(|id| dock_crusty::tab_id(&EditorTab::Viewport(id)))
                .collect();
            let scene_settings = SceneSettings {
                name: &current_scene_name,
                file: &self.editor.scene.current_scene_relative,
                gravity_z: self.editor.ui.settings.project.gravity_z,
                collision: cooked_collision,
            };
            let theme = self.editor.services.theme.clone();
            // D9: resolve the export's feature set from the live plugin
            // manifests + the edited project manifest, every frame the dialog
            // could be opened, so a toggle is reflected before the build runs.
            {
                let manifests = self.core.plugin_set.manifests();
                let entries = &self.editor.ui.settings.project.plugins;
                let features = rust_engine::engine::plugins::export_features(&manifests, entries);
                let listed = rust_engine::engine::plugins::exported_plugins(&manifests, entries);
                // …and the dirty flag alongside it: `features` above comes from
                // the *edited* config, so an unsaved toggle must block the
                // build rather than silently ship.
                let dirty = self.editor.ui.settings.project_dirty();
                let bd = &mut self.editor.play.build_dialog;
                bd.wait_for = self.editor.background.unfinished();
                bd.settings.features = features;
                bd.settings.exported_plugins = listed;
                let scene = &self.editor.ui.settings.project.default_scene;
                bd.settings.scene.clone_from(scene);
                bd.settings.project_dirty = dirty;
            }
            let plugin_set = &mut self.core.plugin_set;
            let crusty_dock = &mut self.editor.ui.crusty_dock;
            let dock_drag = &mut self.crusty_dock_drag;
            let dock_typing_in = &mut self.dock_typing_in;
            let tab_ctx_target = &mut self.crusty_tab_ctx;
            let pending_floats = &mut self.pending_crusty_floats;
            let script_error = &mut self.script_error;
            let headless = self.core.output.is_headless();
            let build_dialog = &mut self.editor.play.build_dialog;
            let settings = &mut self.editor.ui.settings;
            let settings_keymap = &mut self.editor.services.keymap;
            let toasts = &mut self.editor.services.toasts;
            let dialog_stack = &mut self.editor.services.dialogs;
            let palette = &mut self.editor.services.palette;
            let import_dialog = &mut self.editor.scene.import_dialog;
            let save_as_dialog = &mut self.editor.scene.save_as_dialog;
            let new_prefab = &mut self.editor.scene.new_prefab;
            let save_layout_dialog = &mut self.editor.ui.save_layout_dialog;
            let start_screen = &mut self.editor.ui.start_screen;
            let mut save_layout_answer = None;
            let bottom_panel_key = settings_keymap.chord_label(keymap::Action::TOGGLE_BOTTOM_PANEL);
            let full_size_key = settings_keymap.chord_label(keymap::Action::TOGGLE_FULL_SIZE);
            let save_key = settings_keymap.chord_label(keymap::Action::SAVE);
            let focus_key = settings_keymap.chord_label(keymap::Action::FOCUS_SELECTION);
            let full_size = crusty_dock.is_full_size();
            let focused_document = self.focused_document.clone();
            let graph_in_front =
                (focused_document.as_deref()).is_some_and(|it| it.starts_with("graph:"));
            let mut save_as_cancel = false;
            let mut new_prefab_cancel = false;
            let play_is_online = self.editor.play.is_online;
            let changes = &mut self.editor.play.changes;
            let now = rust_engine::engine::utils::clock::now();
            let state = self.editor.scene.command_history.state();
            changes.take_if(|it| it.is_over(now, state));
            // Its own scene can be in the back.
            let play_changes = changes.as_ref().filter(|it| it.is_in(active_scene_id));
            let mut crusty_menu_action = MenuAction::None;
            let crusty_result = self.crusty_gui.layout(|ui| {
                ui.ctx_mut().icons = rust_engine::engine::editor::icons::of_widgets(icons);
                use rust_engine::engine::gui::crusty::{Key as CKey, Modifiers as CMods};
                let mut key_state = keymap::HostKeyState {
                    // While the game has the mouse, it has the keys too.
                    game_has_keys: game_has_mouse,
                    dragging_tab: dock_drag.is_some() || crusty_dock.state.is_dragging_tab(),
                    capturing_shortcut: settings.is_capturing_shortcut(),
                    palette_open: palette.is_open(),
                };
                let keys_are_free = keymap::global_keys_free(ui.ctx(), &key_state);
                // The help would be in the way of a game that runs.
                key_state.game_has_keys = current_play_mode == PlayMode::Playing;
                let help_key_is_free = keymap::help_key_free(ui.ctx(), &key_state, settings_keymap);
                // Before the panels: Escape clears the selection in one of them.
                inspector.escape_object_pick(ui);
                let sculpts = vp.sculpt.is_on() && !ui.ctx().modal_any_open();
                // A graph has the key for itself, but for a stroke that goes on.
                let has_stroke =
                    roots.ground().is_sculpting() || roots.paint().painting().is_some();
                let is_free = keys_are_free && (!in_graph || has_stroke);
                if sculpts && is_free && ui.ctx_mut().input.consume_key(CKey::Escape) {
                    // The stroke first, then the mode.
                    match has_stroke {
                        true => {
                            roots.ground_mut().cancel_stroke();
                            roots.paint_mut().cancel_stroke();
                        }
                        false => vp.sculpt.turn_off(),
                    }
                }
                let has_scene_keys = keys_are_free && key_owner == KeyOwner::Scene;
                let drags = vp.gizmo_handler.is_dragging() || ui.ctx().dnd.is_dragging();
                let waits = play_changes.is_some_and(AfterPlay::waits);
                let can_discard = waits && has_scene_keys && !drags;
                if can_discard && ui.ctx_mut().input.consume_key(CKey::Escape) {
                    changes_answer = Some(ChangesAnswer::Discard);
                }
                // Panels read some keys by themselves.
                let keys_taken = ui.ctx().modal_window_open()
                    || palette.is_open()
                    || dock_drag.is_some()
                    || crusty_dock.state.is_dragging_tab();
                // Global palette hotkey — Ctrl+Shift+P opens the command palette,
                // in place of the start screen or another palette.
                {
                    let input = &ui.ctx().input;
                    if input.modifiers.contains(CMods::CTRL | CMods::SHIFT)
                        && input.key_pressed(CKey::Char('p'))
                    {
                        opens_palette = true;
                    }
                }
                let mut toggled = keys_are_free
                    && settings_keymap
                        .take_press(&mut ui.ctx_mut().input, keymap::Action::TOGGLE_BOTTOM_PANEL);
                let typing_in = dock_typing_in.take();
                let is_typed_in = |tab: &String| typing_in.as_ref() == Some(tab);
                if toggled
                    && crusty_dock.is_bottom_panel_showing()
                    && crusty_dock.bottom_tabs().iter().any(is_typed_in)
                {
                    (toggled, toggles_bottom_panel) = (false, true);
                }
                if toggled {
                    crusty_dock.toggle_bottom_panel();
                }
                let (menu_action, free) = menu_bar_panel(
                    ui,
                    crusty_menu_bar_rect,
                    MenuBarCtx {
                        dock_state: crusty_dock,
                        edit,
                        build_dialog,
                        console_messages: &mut console.messages,
                        icons,
                        recent_scenes: &settings.prefs.recent_scenes,
                        debug: debug_toggles,
                        in_prefab,
                        plugin_panels: &plugin_panel_entries,
                        keymap: graph_keymap,
                        bottom_panel_key: bottom_panel_key.clone(),
                        full_size_key: full_size_key.clone(),
                        focused_document: focused_document.as_deref(),
                        graph_in_front,
                        save_name: save_row,
                        any_unsaved: !unsaved.is_empty(),
                        save_blocked: match save_unsaved
                            || (scene_in_front && settings.project_dirty())
                        {
                            true => save_blocked.as_deref(),
                            false => Some("Nothing to save"),
                        },
                    },
                );
                crusty_menu_action = menu_action;
                let toolbar_action = main_toolbar(
                    ui,
                    free,
                    MainToolbarCtx {
                        play: play_view,
                        in_prefab,
                        icons,
                        theme: &theme,
                        play_settings: &mut settings.prefs.play,
                        gameplay_disabled,
                        scene_in_front,
                        scene_name: &current_scene_name,
                    },
                );
                // The document tabs are the next row, and are drawn with the dock: Tab goes
                // to them from here.
                let strip_tab_place = ui.ctx().memory.tab_place();
                if toolbar_action != MenuAction::None {
                    crusty_menu_action = toolbar_action;
                }
                // Dock: everything between the document tabs and the status bar.
                let dock_rect = CRect::from_min_max(
                    CPos2::new(crusty_screen_rect.min.x, crusty_strip_rect.max.y),
                    CPos2::new(crusty_screen_rect.max.x, crusty_status_bar_rect.min.y),
                );
                let ext = float_ext.take().or_else(|| {
                    dock_drag
                        .as_ref()
                        .map(|tab| dock_crusty::ghost_drag(ui, tab))
                });
                let drag_released = ext.as_ref().is_some_and(|e| e.ghost && e.released);
                let drop_pos = ext.as_ref().filter(|e| e.ghost).map(|e| e.pointer);
                let dock_hidden_tabs = dock_crusty::hidden_tabs(&crusty_dock.tree);
                let carried = dock_drag.as_deref();
                let tab_icons =
                    dock_crusty::tab_icons(&crusty_dock.tree, carried, &prefab_tabs, icons);
                let vars_docked = crusty_dock.is_tab_open(&EditorTab::GraphVariables);
                let mut inspector_rect = None;
                let resp =
                    dock_crusty::DockArea::new(&mut crusty_dock.tree, &mut crusty_dock.state)
                        .titles(&titles)
                        .icons(&tab_icons)
                        .show_close_buttons(true)
                        .min_tab_width(dock_crusty::MIN_TAB_W)
                        .tab_bar_height(dock_crusty::TAB_BAR_H)
                        .strip(crusty_strip_rect)
                        .strip_tab_place(strip_tab_place)
                        .menu_tab(tab_ctx_target.as_deref())
                        .work_tab(focused_document.as_deref())
                        .can_join(&dock_crusty::can_join)
                        .dirty_tabs(&dirty_tabs, ui.style().palette.accent_active)
                        .min_panel_width(&dock_crusty::min_panel_width)
                        .external_drag(ext)
                        .show_in(ui, dock_rect, |ui, tab| {
                            let rect = ui.clip_rect();
                            let hinted = dock_crusty::hinted_panel(
                                graph_focused_tab.as_deref(),
                                focused_document.as_deref(),
                            );
                            rust_engine::engine::editor::hints::begin_panel(
                                ui,
                                hinted == Some(tab),
                            );
                            match dock_crusty::parse_tab(tab) {
                                Some(EditorTab::Console) => console_panel(
                                    ui,
                                    rect,
                                    ConsolePanelCtx {
                                        icons,
                                        assets: &mut *asset_browser,
                                        messages: &mut console.messages,
                                        filter: &mut console.log_filter,
                                        command_system: &mut console.command_system,
                                        input: &mut console.input,
                                        scene: scene_view,
                                        show_stat_fps: &mut *show_stat_fps,
                                    },
                                ),
                                Some(EditorTab::Hierarchy) => hierarchy_panel(
                                    ui,
                                    rect,
                                    HierarchyPanelCtx {
                                        panel: hierarchy,
                                        scene: scene_view,
                                        roots: &*roots,
                                        selection: sel,
                                        play_mode: current_play_mode,
                                        icons,
                                        world_object: world_object_info.as_ref(),
                                        has_keys: !keys_taken && key_owner == KeyOwner::Scene,
                                        keymap: graph_keymap,
                                        assets: &asset_browser.registry,
                                    },
                                ),
                                Some(EditorTab::Inspector) => {
                                    inspector_rect = Some(rect);
                                    inspector_panel(
                                        ui,
                                        rect,
                                        InspectorPanelCtx {
                                            panel: inspector,
                                            scene: scene_view,
                                            registry: components,
                                            selection: &*sel,
                                            play_mode: current_play_mode,
                                            is_online: play_is_online,
                                            asset_browser: &mut *asset_browser,
                                            icons,
                                            keymap: graph_keymap,
                                            graph_editors: &*graph_editors,
                                            world_object: world_object_info.as_ref(),
                                            landscape: can_sculpt.then(|| Landscape {
                                                mode: &mut vp.sculpt,
                                                paint: roots.paint(),
                                            }),
                                            physics_inactive,
                                            scripting_inactive,
                                            claw_inactive,
                                            settings: scene_settings,
                                            input: settings.saved_input(),
                                            waiting: &waiting,
                                            in_game: &self.editor.play.edits,
                                        },
                                    )
                                }
                                Some(EditorTab::AssetBrowser) => asset_browser_panel(
                                    ui,
                                    rect,
                                    AssetBrowserPanelCtx {
                                        panel: &mut *asset_browser,
                                        icons,
                                        has_keys: !keys_taken && key_owner == KeyOwner::Assets,
                                    },
                                ),
                                Some(EditorTab::Profiler) => {
                                    profiler_panel(ui, rect, profiler, icons)
                                }
                                Some(EditorTab::Viewport(id)) if id == active_scene_id => {
                                    viewport_tab = Some(tab.to_string());
                                    viewport_action = viewport_panel(
                                        ui,
                                        rect,
                                        ViewportPanelCtx {
                                            texture: crusty_viewport_texture,
                                            viewport_size: &mut vp.size,
                                            viewport_rect: &mut vp.rect,
                                            viewport_hovered: &mut vp.hovered,
                                            game_has_mouse,
                                            settings: &mut vp.settings,
                                            gizmo: &mut vp.gizmo_handler,
                                            grid_visible: &mut vp.grid_visible,
                                            camera: &vp.camera,
                                            selection: &*sel,
                                            scene: scene_view,
                                            play: play_view,
                                            // The list has the same answers.
                                            changes: play_changes.filter(|it| !it.is_listed()),
                                            icons,
                                            strip_hidden: dock_hidden_tabs.contains(tab),
                                            can_show_wireframe,
                                            full_size,
                                            full_size_key: full_size_key.as_deref(),
                                            focus_key: focus_key.as_deref(),
                                            picks: inspector.object_pick.as_ref(),
                                            ground: can_sculpt.then(|| Ground {
                                                mode: &mut vp.sculpt,
                                                edits: roots.ground(),
                                                paint: roots.paint(),
                                            }),
                                            show_stat_fps: *show_stat_fps,
                                            fps,
                                            delta_ms,
                                            streaming: streaming_overlay,
                                            net_status: net_status.clone(),
                                        },
                                    );
                                    settings.back_to_input(
                                        ui,
                                        rect,
                                        scene_settings.file,
                                        self.editor.scene.command_history.state(),
                                    );
                                }
                                Some(EditorTab::Viewport(_)) => {
                                    dock_crusty::placeholder_panel(ui, "Activating scene...")
                                }
                                Some(EditorTab::MeshEditor(key)) => {
                                    match mesh_editors.get_mut(&key) {
                                        Some(data) => mesh_editor_panel(
                                            ui,
                                            rect,
                                            MeshEditorPanelCtx {
                                                data,
                                                texture: mesh_textures.get(&key).and_then(|e| e.id),
                                                asset_browser: &mut *asset_browser,
                                                icons,
                                                focused: graph_focused_tab.as_deref() == Some(tab),
                                                float_thumbs: None,
                                            },
                                        ),
                                        None => dock_crusty::missing_document_panel(
                                            ui, "Mesh", &key, None,
                                        ),
                                    }
                                }
                                Some(EditorTab::GraphEditor(key)) => {
                                    match graph_editors.get_mut(&key) {
                                        Some(state) => dock_crusty::to_the_edges(ui, rect, |ui| {
                                            graph_editor_panel(
                                                ui,
                                                GraphEditorPanelCtx {
                                                    state,
                                                    registry: if key.ends_with(".animgraph") {
                                                        anim_graph_registry
                                                    } else {
                                                        graph_registry
                                                    },
                                                    keymap: graph_keymap,
                                                    clipboard: graph_clipboard,
                                                    resolver: &graph_resolver_docs,
                                                    curves: &graph_curve_docs,
                                                    subgraph_assets: &subgraph_assets,
                                                    open_subgraph: &mut graph_open_request,
                                                    selection_outline: graph_sel_outline,
                                                    wire_prefs: graph_prefs.wires,
                                                    wire_style_request: &mut graph_style_request,
                                                    zoom_min: graph_prefs.zoom_min,
                                                    zoom_max: graph_prefs.zoom_max,
                                                    focused: graph_focused_tab.as_deref()
                                                        == Some(tab),
                                                    // Docked: keyboard editing runs
                                                    // through the main menu/winit path.
                                                    handle_shortcuts: false,
                                                    exec: graph_exec
                                                        .iter()
                                                        .find(|(k, _)| *k == key)
                                                        .map(|(_, v)| v),
                                                    exec_instances: graph_instances
                                                        .get(&key)
                                                        .map(Vec::as_slice)
                                                        .unwrap_or(&[]),
                                                    exec_clear: &mut graph_clear_trace,
                                                    anim: anim_previews
                                                        .iter()
                                                        .find(|(k, _)| *k == key)
                                                        .map(|(_, v)| v),
                                                    anim_instances: anim_instances
                                                        .get(&key)
                                                        .map(Vec::as_slice)
                                                        .unwrap_or(&[]),
                                                    // The list is with the document in work.
                                                    vars_docked: vars_docked
                                                        || focused_document.as_deref() != Some(tab),
                                                },
                                            )
                                        }),
                                        None => dock_crusty::missing_document_panel(
                                            ui, "Graph", &key, None,
                                        ),
                                    }
                                }
                                Some(EditorTab::CurveEditor(key)) => {
                                    match curve_editors.get_mut(&key) {
                                        Some(state) => {
                                            if curve_editor_panel(
                                                ui,
                                                rect,
                                                CurveEditorPanelCtx {
                                                    icons,
                                                    assets: &mut *asset_browser,
                                                    state,
                                                    selection_outline: graph_sel_outline,
                                                    focused: graph_focused_tab.as_deref()
                                                        == Some(tab),
                                                    // Docked: the menu/winit
                                                    // path owns the keyboard.
                                                    handle_shortcuts: false,
                                                },
                                            )
                                            .save_requested
                                            {
                                                curve_save_requests.push(key.clone());
                                            }
                                        }
                                        None => dock_crusty::missing_document_panel(
                                            ui, "Curve", &key, None,
                                        ),
                                    }
                                }
                                Some(EditorTab::BlendSpace(key)) => {
                                    match blend_space_editors.get_mut(&key) {
                                        Some(state) => {
                                            if blend_space_editor_panel(
                                                ui,
                                                rect,
                                                BlendSpaceEditorPanelCtx {
                                                    graphs: graph_editors,
                                                    state,
                                                    assets: &mut *asset_browser,
                                                    icons,
                                                    float_thumbs: None,
                                                    mesh_assets: &mesh_assets,
                                                    texture: blend_textures
                                                        .get(&key)
                                                        .and_then(|e| e.id),
                                                    selection_outline: graph_sel_outline,
                                                    focused: graph_focused_tab.as_deref()
                                                        == Some(tab),
                                                    handle_shortcuts: false,
                                                },
                                            )
                                            .save_requested
                                            {
                                                blend_space_save_requests.push(key.clone());
                                            }
                                        }
                                        None => dock_crusty::missing_document_panel(
                                            ui,
                                            "Blend Space",
                                            &key,
                                            None,
                                        ),
                                    }
                                }
                                Some(EditorTab::Table(key)) => match table_editors.get_mut(&key) {
                                    Some(state) => {
                                        let ctx = TableEditorPanelCtx {
                                            state,
                                            icons,
                                            assets: &mut *asset_browser,
                                            focused: graph_focused_tab.as_deref() == Some(tab),
                                            handle_shortcuts: false,
                                        };
                                        if table_editor_panel(ui, rect, ctx) {
                                            table_save_requests.push(key);
                                        }
                                    }
                                    None => {
                                        dock_crusty::missing_document_panel(ui, "Table", &key, None)
                                    }
                                },
                                Some(EditorTab::Asset(kind, key)) => {
                                    let about = asset_docs::AssetTab {
                                        tab,
                                        key: (kind, key),
                                        assets: &mut *asset_browser,
                                        inspector: &mut *inspector,
                                        icons,
                                        focused: graph_focused_tab.as_deref() == Some(tab),
                                        float: None,
                                    };
                                    asset_docs.show(ui, rect, about);
                                }
                                Some(EditorTab::Plugin(id)) => match plugin_set.panel_mut(&id) {
                                    Some(entry) => entry.draw(
                                        ui,
                                        rect,
                                        scene_view,
                                        components,
                                        &mut *world_resources,
                                        current_play_mode,
                                    ),
                                    // Plugin disabled, failed, or not in this
                                    // build: keep the tab, say why.
                                    None => dock_crusty::missing_document_panel(
                                        ui,
                                        "Plugin panel",
                                        &id,
                                        Some("no enabled plugin registers this panel"),
                                    ),
                                },
                                // Bodies land in doc-layouts tickets 02–03.
                                Some(EditorTab::GraphDetails) => {
                                    use rust_engine::engine::editor::graph_dock_panels_crusty::{
                                        graph_details_panel, GraphDetailsPanelCtx,
                                    };
                                    let focused = focused_graph_key
                                        .as_deref()
                                        .and_then(|k| graph_editors.get_mut(k).map(|s| (k, s)));
                                    match focused {
                                        Some((key, state)) => graph_details_panel(
                                            ui,
                                            rect,
                                            GraphDetailsPanelCtx {
                                                state,
                                                registry: if key.ends_with(".animgraph") {
                                                    anim_graph_registry
                                                } else {
                                                    graph_registry
                                                },
                                                resolver: &graph_resolver_docs,
                                                curves: &graph_curve_docs,
                                                mesh_assets: &mesh_assets,
                                                auto_mesh: anim_panel
                                                    .get(key)
                                                    .and_then(|p| p.mesh.as_deref()),
                                                anim: anim_previews
                                                    .iter()
                                                    .find(|(k, _)| k == key)
                                                    .map(|(_, v)| v),
                                            },
                                        ),
                                        None => {
                                            dock_crusty::placeholder_panel(ui, "No graph focused")
                                        }
                                    }
                                }
                                Some(EditorTab::GraphVariables) => {
                                    use rust_engine::engine::editor::graph_dock_panels_crusty::{
                                        graph_variables_panel, GraphVariablesPanelCtx,
                                    };
                                    let focused = focused_graph_key
                                        .as_deref()
                                        .and_then(|k| graph_editors.get_mut(k).map(|s| (k, s)));
                                    match focused {
                                        Some((key, state)) => graph_variables_panel(
                                            ui,
                                            rect,
                                            GraphVariablesPanelCtx {
                                                state,
                                                registry: if key.ends_with(".animgraph") {
                                                    anim_graph_registry
                                                } else {
                                                    graph_registry
                                                },
                                            },
                                        ),
                                        None => {
                                            dock_crusty::placeholder_panel(ui, "No graph focused")
                                        }
                                    }
                                }
                                Some(EditorTab::AnimPreview) => anim_preview_body(
                                    ui,
                                    rect,
                                    focused_graph_key.as_deref(),
                                    graph_editors,
                                    anim_panel,
                                    &mesh_assets,
                                    (anim_texture, icons),
                                ),
                                _ => dock_crusty::placeholder_panel(
                                    ui,
                                    "This panel is not yet ported to crusty-gui.",
                                ),
                            }
                        });

                *dock_typing_in = resp.typing_in.clone();
                // "+" new-scene button after the document tabs (same deferred
                // path as the crusty menu's New Scene).
                if let Some(slot) = resp.tab_bar_slots.iter().find(|s| s.strip) {
                    if dock_crusty::new_tab_button(ui, slot) {
                        crusty_menu_action = MenuAction::NewScene(SceneTemplate::Basic);
                    }
                }

                // Button at the right end of every tab bar: hides that leaf's
                // strip (the corner triangle restores it).
                for slot in &resp.tab_bar_slots {
                    // The strip without tabs has none to hide.
                    let Some(anchor) = &slot.anchor else {
                        continue;
                    };
                    if crusty_dock.bottom_tabs().contains(anchor) {
                        let key = bottom_panel_key.as_deref();
                        if dock_crusty::hide_panel_button(ui, slot, key) {
                            crusty_dock.toggle_bottom_panel();
                        }
                    } else if dock_crusty::hide_tabs_button(ui, slot) {
                        crusty_dock.tree.set_tabs_hidden(anchor, true);
                    }
                }

                // Right-click tab menu: Hide Tabs + the close family.
                let tab_menu = dock_crusty::tab_context_menu(
                    ui,
                    resp.tab_right_clicked.clone(),
                    tab_ctx_target,
                    &crusty_dock.tree,
                    &titles,
                );
                if let Some(tab) = &tab_menu.hide_tabs {
                    crusty_dock.tree.set_tabs_hidden(tab, true);
                }
                crusty_ctx_close = tab_menu.close;

                // Tear-off: carry the tab as a cursor ghost until it re-docks;
                // dropped on no dock target → spawn an OS float window there.
                if let Some(det) = resp.detached {
                    *dock_drag = Some(det.tab);
                } else if resp.docked {
                    *dock_drag = None;
                } else if drag_released {
                    if let Some(tab) = dock_drag.take() {
                        if dock_crusty::is_scene_id(&tab) {
                            // Viewports render only in the main window.
                            crusty_dock.redock(tab);
                        } else if headless {
                            // A float is an OS window, and there is none to
                            // make: say so, where the next step would only
                            // find the tab's widgets gone.
                            *script_error = Some(format!(
                                "tab '{tab}' was dropped outside every dock target; \
                                 a headless run has no float windows"
                            ));
                            crusty_dock.redock(tab);
                        } else {
                            pending_floats.push(
                                rust_engine::engine::editor::crusty_window::CrustyWindowRequest {
                                    tab,
                                    main_local: drop_pos
                                        .unwrap_or(dock_crusty::Pos2::new(120.0, 120.0)),
                                },
                            );
                        }
                    }
                }
                crusty_docked = resp.docked;
                crusty_close_tab = resp.close_requested;

                // Last so they draw above the panels (menus/tooltips live in
                // the overlay list and stay on top regardless).
                toasts_panel(ui, crusty_screen_rect, toasts, &theme);

                use rust_engine::engine::editor::{command_palette_crusty, dialogs_crusty};
                chosen = command_palette_crusty::command_palette_panel(ui, palette, icons);
                let at_startup = &mut settings.prefs.show_start_screen;
                let thumbnails = &mut asset_browser.thumbnails;
                let folder = std::env::current_dir().unwrap_or_default();
                let start = StartScreenCtx {
                    icons,
                    project: (&settings.project_saved.name, &folder.to_string_lossy()),
                    picture: &mut |scene| thumbnails.scene_picture(scene),
                    at_startup,
                };
                match start_screen_panel(ui, start_screen, start) {
                    MenuAction::None => {}
                    chosen => crusty_menu_action = chosen,
                }
                if let Some(state) = import_dialog.as_mut() {
                    crusty_import_action = dialogs_crusty::import_dialog_panel(ui, state, icons);
                }
                if let Some(dlg) = save_as_dialog.as_mut() {
                    save_as_cancel = dialogs_crusty::save_as_dialog_panel(ui, dlg, icons);
                }
                if let Some(dialog) = new_prefab.as_mut() {
                    new_prefab_cancel = dialogs_crusty::new_prefab_panel(ui, dialog);
                }
                if let Some(changes) = play_changes {
                    let shown = changes.is_listed().then_some(&changes.changes);
                    let answer = shown.and_then(|changes| {
                        play_changes_window(ui, changes, scene_view, components, icons)
                    });
                    changes_answer = changes_answer.or(answer).or(viewport_action.changes);
                }
                if let Some(asked) = viewport_action.play.take() {
                    crusty_menu_action = asked;
                }
                if let Some(dialog) = save_layout_dialog.as_mut() {
                    use rust_engine::engine::editor::layout_menu_crusty::save_layout_panel;
                    save_layout_answer = save_layout_panel(ui, dialog, crusty_dock);
                }
                // After the other dialogs, so that a question about closing the
                // editor is not hidden behind the one that is open.
                crusty_dialog_actions.extend(dialogs_crusty::dialog_stack_panel(ui, dialog_stack));
                {
                    use rust_engine::engine::editor::component_help_crusty;
                    let place = component_help_crusty::HelpPlace {
                        area: dock_rect,
                        inspector: inspector_rect,
                    };
                    let asks_shortcuts = component_help_crusty::component_help_window(
                        ui,
                        &mut inspector.help,
                        components,
                        icons,
                        place,
                        // The one of the entity whose values the Inspector shows.
                        |ty| {
                            let entity = sel.primary()?;
                            let value = ty.read(world, entity)?;
                            let name = world
                                .get::<&rust_engine::engine::ecs::components::Name>(entity)
                                .ok();
                            Some((value, name.map_or(String::new(), |it| it.0.clone())))
                        },
                    );
                    if asks_shortcuts {
                        crusty_menu_action = MenuAction::OpenKeyboardShortcuts;
                    }
                }
                {
                    use rust_engine::engine::editor::build_window_crusty::build_window;
                    build_window(ui, build_dialog, settings, asset_browser, icons);
                    settings_crusty::editor_prefs_window(ui, settings, settings_keymap, icons);
                    let ctx = settings_crusty::ProjectCtx {
                        plugin_pages: plugin_set.settings_pages_mut(),
                        plugins: &plugin_model,
                        keymap: settings_keymap,
                        assets: &mut *asset_browser,
                        icons,
                    };
                    settings_crusty::project_settings_window(ui, settings, ctx);
                }
                // Project Settings can change both files in the window above.
                unsaved.retain(|item| !unsaved::is_settings_file(item));
                unsaved.extend(unsaved::settings_files(settings));
                let saves_settings =
                    settings.project_open || (scene_in_front && settings.project_dirty());
                let files = settings.unsaved_files().collect::<Vec<_>>().join(", ");
                let name = match (settings.project_open, saves_settings) {
                    (true, _) if files.is_empty() => "Project Settings".to_string(),
                    (true, _) => files,
                    (_, true) => format!("{save_name} and {files}"),
                    _ => save_name.clone(),
                };
                let dirty = if settings.project_open {
                    settings.project_dirty()
                } else {
                    save_unsaved || saves_settings
                };
                let blocked = if settings.project_open {
                    settings.save_blocked()
                } else {
                    save_blocked
                        .clone()
                        .or_else(|| saves_settings.then(|| settings.save_blocked()).flatten())
                };
                // After the panels, so that Tab reaches it after them.
                let status_action = status_bar_panel(
                    ui,
                    crusty_status_bar_rect,
                    StatusBarCtx {
                        dock_state: crusty_dock,
                        theme: &theme,
                        messages: &console.messages,
                        log_filter: &mut console.log_filter,
                        task: running_task.as_deref(),
                        builds,
                        stops_build,
                        unsaved: &unsaved,
                        bottom_panel_key: bottom_panel_key.as_deref(),
                        play: play_view,
                        settings_open: settings.project_open,
                        save: SaveTarget {
                            name: &name,
                            unsaved: dirty,
                            blocked: blocked.as_deref(),
                            key: save_key.as_deref(),
                            reimports: save_reimports && !settings.project_open,
                        },
                    },
                );
                if status_action != MenuAction::None {
                    crusty_menu_action = status_action;
                }

                if is_hovering_files {
                    dialogs_crusty::file_drop_overlay(ui, crusty_screen_rect);
                }
                if viewport_action.toggle_full_size {
                    let tab = viewport_tab.as_deref().or(focused_document.as_deref());
                    crusty_dock.toggle_full_size(tab);
                }
                // After the panels: the Inspector says what is below the pointer.
                let asks_help = settings_keymap.asks_help(ui.ctx_mut(), help_key_is_free);
                inspector.after_help_key(asks_help);
                // After the panels: F11 also resumes a paused graph, and the
                // graph that has the focus or the pointer goes first.
                let pressed = keys_are_free
                    && settings_keymap
                        .take_press(&mut ui.ctx_mut().input, keymap::Action::TOGGLE_FULL_SIZE);
                if pressed && graph_editors.values().all(|g| g.debug_request.is_none()) {
                    toggles_full_size = ui.ctx().text_focused();
                    if !toggles_full_size {
                        crusty_dock.toggle_full_size(focused_document.as_deref());
                    }
                }
                let hidden = toggled && !crusty_dock.is_bottom_panel_showing();
                if hidden || crusty_dock.is_full_size() != full_size {
                    // A field in a hidden panel must not keep the keyboard.
                    ui.ctx_mut().drop_absent_focus();
                }
            });
            if let Some(answer) = save_layout_answer {
                use rust_engine::engine::editor::layout_menu_crusty::SaveLayoutAnswer;
                *save_layout_dialog = None;
                self.crusty_gui.context_mut().clear_focus();
                if let SaveLayoutAnswer::Save(name) = answer {
                    layout_saved = crusty_dock.save_layout_as(&name).is_ok();
                }
            }
            if new_prefab_cancel {
                *new_prefab = None;
                self.crusty_gui.context_mut().clear_focus();
            }
            if save_as_cancel {
                *save_as_dialog = None;
                self.crusty_gui.context_mut().clear_focus();
                self.editor.scene.close_after_save = None;
            }
            // Ticket 06: land the preview strips' parameter edits on their
            // bound runtimes — after the UI, when the world is reachable
            // again. Runtime-only writes; next frame's tick reads them.
            apply_anim_param_edits(&mut *world, graph_editors, &anim_previews, anim_panel);
            drive_blend_space_previews(
                &mut *world,
                &*world_resources,
                &picked_bits,
                blend_space_editors,
            );
            self.crusty_menu_action = crusty_menu_action;
            crusty_result
        };

        if let Some(axis) = viewport_action.look_from {
            self.editor.viewport.camera.look_from(axis);
            self.core.game_world.camera_cut();
        }
        if viewport_action.frame_selection {
            self.handle_editor_action(EditorAction::FocusSelection);
        }
        self.move_entities(&viewport_action.moved);
        if let Some((prefab, at)) = viewport_action.dropped.take() {
            let at = self.place_at(at);
            self.add_entity(&NewEntity::Prefab(prefab), at);
        }
        self.take_panel_edits();
        if let Some(answer) = changes_answer {
            self.answer_changes(answer);
        }
        self.release_typed_keys();
        if layout_saved {
            self.write_layout();
        }

        // Subgraph node double-clicked in a docked graph → open its doc (P6).
        if let Some(style) = graph_style_request {
            self.editor.ui.settings.prefs.graph.wires.style = style;
        }
        match graph_open_request {
            // Ticket 06: a state's blend space descends into its own tab
            // kind — no breadcrumb chain for it (spec: out of scope).
            Some(req) if req.path.ends_with(".blendspace") => {
                self.open_blend_space_document(req.path);
            }
            Some(req) => {
                self.open_graph_document(req.path.clone());
                // A descent seeds the opened tab's breadcrumb chain; a plain
                // jump (empty chain) leaves the target's session nav alone.
                if !req.back.is_empty() {
                    if let Some(st) = self.editor.scene.graph_editors.get_mut(&req.path) {
                        st.nav_back = req.back;
                    }
                }
            }
            None => {}
        }
        let mut graphs = self.editor.scene.graph_editors.values_mut();
        if let Some(link) = graphs.find_map(|it| it.asks_input_settings.take()) {
            self.editor.ui.settings.open_input(link);
        }
        // A variable was chosen: it is edited in Details, wherever that is.
        let graphs = self.editor.scene.graph_editors.values_mut();
        let asks_details = graphs.fold(false, |asks, it| {
            asks | std::mem::take(&mut it.vars.asks_details)
        });
        if asks_details {
            self.show_graph_details();
        }
        // "Clear trace" (GS-3): the taken-path tint and the pulse history are
        // one session's statement, and the recorder that owns them lives on
        // the instance — so the panel names the graph and the host does it.
        if let Some(key) = graph_clear_trace.take() {
            self.clear_graph_traces(&key);
        }
        // GS-4: the bound instance gets this tab's breakpoints; every other
        // instance of the same graph gets an empty set, every frame.
        if !graph_debug.is_empty() {
            self.apply_graph_debug(&graph_debug);
        }
        for key in curve_save_requests {
            self.save_document(SecondaryWindowKind::Curve, &key);
        }
        for key in blend_space_save_requests {
            self.save_document(SecondaryWindowKind::BlendSpace, &key);
        }
        self.after_table_panels(table_save_requests);
        self.play_sounds();

        // Commit (or veto) a crusty dock tab-close request.
        if let Some(tab) = crusty_close_tab.take() {
            self.handle_crusty_tab_close(&tab);
        }
        for tab in std::mem::take(&mut crusty_ctx_close) {
            self.handle_crusty_tab_close(&tab);
        }
        // Not while a tab is carried: the carried document is out of the
        // tree, and a profile picked without it would swap the tree it is
        // about to be dropped into.
        if self.crusty_dock_drag.is_none() {
            self.sync_layout_profile();
        }

        // Resolve a cross-window drag from a float window: docked into the
        // main tree → drop the tab from the float (an emptied window closes
        // next frame); released anywhere else → the window stays put.
        if let Some((id, released)) = crusty_float_drag {
            if let Some(fw) = self.crusty_floats.get_mut(&id) {
                if crusty_docked {
                    if let Some(drag) = fw.drag_out.take() {
                        fw.tree.close_tab(&drag.tab);
                    }
                } else if released {
                    fw.drag_out = None;
                }
            }
        }

        self.handle_import_dialog_action(crusty_import_action);
        self.rename_in_open_scenes();
        for action in crusty_dialog_actions {
            self.handle_editor_action(action);
        }
        if let Some(chosen) = chosen {
            self.do_chosen(chosen);
        }
        if opens_palette {
            self.open_palette();
        }
        for (is_pressed, next) in [
            (toggles_bottom_panel, AfterTyping::ToggleBottomPanel),
            (toggles_full_size, AfterTyping::ToggleFullSize),
        ] {
            if is_pressed {
                self.after_typing(next);
            }
        }

        match self.editor.scene.inspector_panel.take_request() {
            None => {}
            Some(InspectorRequest::Select(entity)) => self.editor.scene.selection.select(entity),
            Some(InspectorRequest::CookCollision) => self.cook_scene_collision(),
            Some(InspectorRequest::OpenPhysicsSettings) => {
                self.editor.ui.settings.open_project(ProjectPage::World)
            }
            Some(InspectorRequest::OpenInputSettings(link)) => {
                self.editor.ui.settings.open_input(link)
            }
        }
        // Before the camera, which leaves the mouse to a stroke.
        self.sculpt(viewport_action.brush.take());
        self.change_ground_materials();
        self.handle_frame_input(&crusty_result);
        // Now the camera knows how far the mouse went, in pixels; the panel
        // measured in points.
        let slack = self
            .crusty_gui
            .size_to_pixels(CVec2::splat(DRAG_THRESHOLD))
            .x;
        let has_dragged = self.editor.viewport.camera.has_dragged(slack);
        let click = viewport_action.click.filter(|_| !has_dragged);
        self.click_on_scene(click, viewport_action.picks_at);
        if let Some(PictureBox { area, adds }) = viewport_action.boxed {
            self.select_in_box(area, adds);
        }

        // Live-apply + debounced autosave of editor preferences (M10 P7).
        self.apply_editor_prefs(false);
        self.editor.ui.settings.flush_prefs();
        // Rebinding autosaves on the same debounce as every other preference.
        let keymap = self.editor.services.keymap.clone();
        self.editor.ui.settings.flush_keymap(&keymap);
        self.flush_graph_ui_state();
        self.persist_vsync_change();

        // Attach crusty layout data to frame packet and send to render thread
        let mut packet = packet;
        {
            packet.crusty_paint = Some(crusty_result.paint);
            let thumbnails = &mut self.editor.scene.asset_browser.thumbnails;
            packet.crusty_texture_uploads = thumbnails.poll_crusty();
            packet
                .crusty_native_removals
                .extend(thumbnails.take_replaced());

            // Mesh-preview render targets: register new ones with the render
            // thread's crusty renderer, re-point ids after a resize recreated
            // the target, and drop entries for closed editors.
            let mesh_editors = &self.editor.scene.mesh_editors;
            self.crusty_mesh_textures.retain(|k, entry| {
                if mesh_editors.contains_key(k) {
                    return true;
                }
                if let Some(id) = entry.id {
                    packet.crusty_native_removals.push(id);
                }
                false
            });
            for (key, data) in mesh_editors.iter() {
                let Some(ref preview) = data.preview else {
                    continue;
                };
                if preview.mesh_indices.is_empty() {
                    continue;
                }
                // Only (re)bind a view in a frame whose packet also carries
                // this key's preview: a freshly created/resized target is in
                // Undefined layout, and the render thread sampling it without
                // the preview chained in the same submission is a validation
                // panic (e.g. while the preview is routed to a float window
                // during a tab tear-off).
                let has_preview = self.crusty_docked_previews.iter().any(|(k, _)| k == key);
                if !has_preview {
                    continue;
                }
                let view = preview.texture.image_view();
                match self.crusty_mesh_textures.entry(key.clone()) {
                    std::collections::hash_map::Entry::Vacant(e) => {
                        packet
                            .crusty_native_registrations
                            .push((format!("mesh_preview:{key}"), view.clone()));
                        e.insert(CrustyMeshTexture { id: None, view });
                    }
                    std::collections::hash_map::Entry::Occupied(mut e) => {
                        let entry = e.get_mut();
                        if !std::sync::Arc::ptr_eq(&entry.view, &view) {
                            if let Some(id) = entry.id {
                                packet.crusty_native_updates.push((id, view.clone()));
                                entry.view = view;
                            }
                        }
                    }
                }
            }
            // Blend space previews: the same registration dance, keyed by
            // the tab's path and the `bs_preview:` name.
            let bs_editors = &self.editor.scene.blend_space_editors;
            self.crusty_blend_textures.retain(|k, entry| {
                if bs_editors.contains_key(k) {
                    return true;
                }
                if let Some(id) = entry.id {
                    packet.crusty_native_removals.push(id);
                }
                false
            });
            for (key, st) in bs_editors.iter() {
                let Some(ref gpu) = st.preview.gpu else {
                    continue;
                };
                if gpu.mesh_indices.is_empty() {
                    continue;
                }
                let tab = format!("blendspace:{key}");
                if !self.crusty_docked_previews.iter().any(|(k, _)| *k == tab) {
                    continue;
                }
                let view = gpu.texture.image_view();
                match self.crusty_blend_textures.entry(key.clone()) {
                    std::collections::hash_map::Entry::Vacant(e) => {
                        packet
                            .crusty_native_registrations
                            .push((format!("bs_preview:{key}"), view.clone()));
                        e.insert(CrustyMeshTexture { id: None, view });
                    }
                    std::collections::hash_map::Entry::Occupied(mut e) => {
                        let entry = e.get_mut();
                        if !std::sync::Arc::ptr_eq(&entry.view, &view) {
                            if let Some(id) = entry.id {
                                packet.crusty_native_updates.push((id, view.clone()));
                                entry.view = view;
                            }
                        }
                    }
                }
            }
            let previews = &self.crusty_docked_previews;
            self.editor.scene.asset_docs.register(&mut packet, previews);
            // The Anim Preview panel (ticket 03): one registration for the
            // focused graph's target; re-pointed when that target changes
            // (another graph took the focus, the mesh changed), dropped when
            // no preview holds one or the panel left the main dock (a float
            // window registers the target in its own registry).
            let anim_docked = self
                .editor
                .ui
                .crusty_dock
                .tree
                .contains_tab(ANIM_PREVIEW_TAB);
            let anim_view = self
                .editor
                .scene
                .anim_previews
                .values()
                .find_map(|pv| pv.gpu.as_ref().filter(|g| !g.mesh_indices.is_empty()))
                .filter(|_| anim_docked)
                .map(|g| g.texture.image_view());
            let anim_has_preview = self
                .crusty_docked_previews
                .iter()
                .any(|(k, _)| k == ANIM_PREVIEW_TAB);
            match (anim_view, self.crusty_anim_texture.as_mut()) {
                (Some(view), None) if anim_has_preview => {
                    packet
                        .crusty_native_registrations
                        .push((ANIM_PREVIEW_TAB.to_string(), view.clone()));
                    self.crusty_anim_texture = Some(CrustyMeshTexture { id: None, view });
                }
                (Some(view), Some(entry)) if anim_has_preview => {
                    if !std::sync::Arc::ptr_eq(&entry.view, &view) {
                        if let Some(id) = entry.id {
                            packet.crusty_native_updates.push((id, view.clone()));
                            entry.view = view;
                        }
                    }
                }
                (None, Some(entry)) => {
                    if let Some(id) = entry.id {
                        packet.crusty_native_removals.push(id);
                    }
                    self.crusty_anim_texture = None;
                }
                _ => {}
            }
            packet.crusty_previews = std::mem::take(&mut self.crusty_docked_previews)
                .into_iter()
                .map(|(_, preview)| preview)
                .collect();
        }

        // CRITICAL: re-sync the viewport dimensions and the camera with the size
        // the UI layout just produced (it ran *after* the initial packet build above
        // and updated `viewport.size` to the current available rect). Without this,
        // the 3D scene is rendered at the previous frame's size while the UI paints
        // the texture into the new-size rect, producing visible scaling artifacts
        // on every resize step (banding/blocky stripes on meshes and shadows during
        // fast drag).
        let (vp_w_now, vp_h_now) = self.editor.viewport.size;
        if vp_w_now > 0 && vp_h_now > 0 {
            self.editor
                .viewport
                .camera
                .set_viewport_size(vp_w_now as f32, vp_h_now as f32);
            self.core
                .renderer
                .camera_3d
                .set_viewport_size(vp_w_now as f32, vp_h_now as f32);
            packet.viewport_dimensions = Some([vp_w_now, vp_h_now]);
            packet.camera = self.editor.viewport.camera.view();
        }
        // The interface can cut too (Frame Selection, Play, Stop). Then the
        // camera is from after the cut and the meshes are from before it, so
        // the next frame starts again as well.
        packet.shot = Shot {
            cut: self.core.game_world.camera_cut_id(),
            ..shot
        };
        if packet.shot != shot {
            self.core.game_world.camera_cut();
        }
        // The interface can bring another scene to the front too. Then the
        // camera is of that one and the meshes are not.
        let shown = drawn_scene.filter(|drawn| self.scene_as_saved().as_ref() == Some(drawn));
        let loading = self.core.world_streamer.is_loading();
        let pictures = &mut self.editor.scene.pictures;
        packet.viewport_picture = pictures.next(shown.as_deref(), loading);
        // The start screen shows the scene, not what was selected in it.
        if packet.viewport_picture.is_some() {
            packet.outline = Default::default();
        }

        let frame_number = packet.frame_number;
        if let Some(ref rt) = self.core.render_thread {
            if let Err(e) = rt.send(packet) {
                log::error!("editor: failed to send frame packet: {}", e);
            }
            self.core.output.record_finished(rt, frame_number, None)?;
        }

        Ok(())
    }

    /// The line around what is selected: the colour of a selected node in a
    /// graph, and paler for all but the primary object.
    fn selection_outline(&self, instances: Outline) -> Outline {
        let color = self.editor.services.theme.palette.selection.outline;
        let paler = color.lerp(CColor::WHITE, 0.25);
        Outline {
            first_color: [color.r, color.g, color.b],
            others_color: [paler.r, paler.g, paler.b],
            scale: self.crusty_gui.size_to_pixels(CVec2::splat(1.0)).x,
            ..instances
        }
    }

    /// Select what is drawn where the viewport was clicked; next to
    /// everything, nothing.
    #[cfg(feature = "editor")]
    fn select_at(&mut self, click: PictureClick) {
        use rust_engine::engine::world::StreamedGround;

        let hit = self.entity_pointed(click.on, Locked::Skip);
        let world = self.core.game_world.hecs();
        let selection = &mut self.editor.scene.selection;
        match hit {
            // Part of the streamed world, which is one thing in the editor.
            Some(entity) if world.get::<&StreamedGround>(entity).is_ok() => {
                selection.select_world()
            }
            Some(entity) => {
                let entity = clicked(world, entity, selection, click.toggle);
                match click.toggle {
                    true => selection.toggle(entity),
                    false => selection.select(entity),
                }
            }
            None if click.toggle => {}
            None => selection.clear(),
        }
    }

    #[cfg(feature = "editor")]
    fn select_in_box(&mut self, area: [glam::Vec2; 2], adds: bool) {
        let Some(transforms) = self.core.game_world.resource::<TransformCache>() else {
            return;
        };
        let (world, assets) = (self.core.game_world.hecs(), &self.core.asset_manager);
        let camera = self.editor.viewport.camera.view();
        let found = crate::viewport_pick::entities_in(area, &camera, world, assets, transforms);
        let selection = &mut self.editor.scene.selection;
        if !adds {
            selection.clear();
        }
        found.into_iter().for_each(|entity| selection.add(entity));
    }

    /// On what is drawn at this place of the viewport, or on the ground.
    fn place_at(&self, at: glam::Vec2) -> Placement {
        let ray = self.editor.viewport.camera.ray_through(at);
        let hit = self.entity_at(at, Locked::Hit);
        self.editor.viewport.pick_models.clear();
        match hit {
            Some((_, distance)) => {
                Placement::Point((ray.origin + (ray.direction * distance).as_dvec3()).as_vec3())
            }
            None => Placement::InView {
                eye: ray.origin.as_vec3(),
                forward: ray.direction,
            },
        }
    }

    /// The entity that is drawn at this place of the viewport, and how far along the ray.
    fn entity_at(&self, at: glam::Vec2, locked: Locked) -> Option<(hecs::Entity, f32)> {
        let transforms = self.core.game_world.resource::<TransformCache>()?;
        let world = self.core.game_world.hecs();
        let viewport = &self.editor.viewport;
        let ray = viewport.camera.ray_through(at);
        let assets = &self.core.asset_manager;
        let ground = self.core.world_streamer.world();
        let read = &viewport.pick_models;
        crate::viewport_pick::entity_on(ray, world, assets, transforms, read, locked, ground)
    }

    /// The entity whose mark is there, or else the one that is drawn there.
    fn entity_pointed(&self, on: PicturePoint, locked: Locked) -> Option<hecs::Entity> {
        on.mark.or_else(|| Some(self.entity_at(on.at, locked)?.0))
    }

    /// A click on the picture of the scene selects. While the eyedropper of the
    /// inspector is out, it is the answer instead, as is one in the hierarchy.
    /// `at` is where the pointer is then.
    fn click_on_scene(&mut self, click: Option<PictureClick>, at: Option<PicturePoint>) {
        use rust_engine::engine::ecs::components::name_of;
        use rust_engine::engine::world::StreamedGround;

        let scene = &mut self.editor.scene;
        let row = scene.hierarchy_panel.take_picked();
        let world = self.core.game_world.hecs();
        let inspector = &mut scene.inspector_panel;
        inspector.check_shown(&scene.components, world, &scene.selection);
        if inspector.object_pick.is_none() {
            if let Some(click) = click {
                self.select_at(click);
            }
            self.editor.viewport.pick_models.clear();
            return;
        }
        if let Some(target) = row.or_else(|| self.entity_pointed(click?.on, Locked::Hit)) {
            let world = self.core.game_world.hecs();
            let scene = &mut self.editor.scene;
            let inspector = &mut scene.inspector_panel;
            inspector.answer_object_pick(&scene.components, SceneView::new(world), target);
            // The inspector looks again only in the next frame.
            self.take_panel_edits();
        }
        let world = self.core.game_world.hecs();
        let object = at
            .and_then(|at| self.entity_pointed(at, Locked::Hit))
            .filter(|e| world.get::<&StreamedGround>(*e).is_err());
        let name = object.map(|e| name_of(world, e));
        if let Some(pick) = &mut self.editor.scene.inspector_panel.object_pick {
            pick.under_pointer = name;
        }
    }

    /// A Z-up world position as the window's pixel it is drawn at, through
    /// the editor camera.
    fn world_to_viewport(&self, world: [f32; 3]) -> Result<[f32; 2], String> {
        let viewport = &self.editor.viewport;
        let rect = viewport.rect;
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return Err("no viewport panel is showing".into());
        }
        rust_engine::engine::camera::world_to_screen(
            &viewport.camera.view(),
            world.into(),
            [rect.min.x, rect.min.y, rect.width(), rect.height()],
        )
        .map(|[x, y]| self.crusty_gui.to_pixels(CPos2::new(x, y)).into())
        .map_err(|why| why.to_string())
    }

    /// Headless: write `counters.json` and stop the render thread.
    pub fn finish_headless(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        self.finish_background();
        self.core.render_thread = None;
        self.core.output.finish()
    }

    /// The world of a scene that is opened or new, with all that the one from
    /// the start has.
    fn fresh_scene_world(&self) -> GameWorld {
        let mut world = world_setup::editor_world(
            &self.editor.ui.settings.project_saved.physics(),
            !self.core.output.is_headless(),
            &self.core.asset_manager,
            self.editor.ui.settings.saved_input().clone(),
        );
        let scene = &self.editor.scene;
        let (nodes, components) = (&scene.node_registry, &scene.components);
        world_setup::add_plugins(&mut world, &self.core.plugin_set, nodes, components);
        world
    }

    /// The worlds of all open scenes.
    fn open_worlds(&mut self) -> impl Iterator<Item = &mut GameWorld> {
        let parked = self.editor.scene.registry.dormant_worlds();
        parked.chain([&mut self.core.game_world])
    }

    /// A content file changed, here or on disk: no open scene keeps what it
    /// had cached of it.
    fn content_changed(&mut self, relative: &str) {
        for world in self.open_worlds() {
            world_setup::content_changed(world, relative);
        }
    }

    /// Move the currently-active scene's state into a [`DormantScene`] record
    /// (preserving its id) and return it. Nothing when its game cannot be
    /// [stopped](Self::stop_play_mode): the scene stays where it is.
    fn park_active_scene(&mut self) -> Option<DormantScene> {
        self.interrupt_edit();
        // The play session, and the snapshot that ends it, are this scene's.
        if !self.stop_play_mode() {
            // A click may have brought another tab to the front.
            let id = self.editor.scene.registry.active_id;
            self.editor.ui.crusty_dock.open_viewport_tab(id);
            return None;
        }
        // The world does not hear of a key that goes up from now on.
        if let Some(input) = self.core.game_world.resource_mut::<InputManager>() {
            input.release_all();
        }
        // Save As is about the scene that was active when it opened.
        self.editor.scene.save_as_dialog = None;
        self.editor.scene.close_after_save = None;
        self.editor.scene.new_prefab = None;
        // Streamed content is runtime state, not scene content: tear it down
        // before the world is swapped out so nothing leaks into the parked
        // world (mesh refcounts, StreamedGround entities).
        self.flush_streaming();
        self.core.world_streamer.clear();
        let id = self.editor.scene.registry.active_id;
        let mut parked_world = GameWorld::new(); // placeholder; will be swapped out
        std::mem::swap(&mut parked_world, &mut self.core.game_world);
        let mut parked_selection = Selection::new();
        std::mem::swap(&mut parked_selection, &mut self.editor.scene.selection);
        let limit = self.editor.ui.settings.prefs.undo_limit;
        let mut parked_history = CommandHistory::new(limit);
        std::mem::swap(&mut parked_history, &mut self.editor.scene.command_history);
        let parked_roots = std::mem::take(&mut self.editor.scene.roots);
        // After Play, which gives the editor its camera back.
        let view = self.editor.viewport.camera.pose();
        Some(DormantScene {
            id,
            view,
            relative_path: std::mem::take(&mut self.editor.scene.current_scene_relative),
            display_name: std::mem::take(&mut self.editor.scene.current_scene_name),
            dirty: parked_history.is_dirty() || parked_roots.has_unsaved_ground(),
            world: parked_world,
            selection: parked_selection,
            command_history: parked_history,
            roots: parked_roots,
        })
    }

    /// Restore a [`DormantScene`] into the live active slots, replacing the current
    /// active scene contents (which should have been parked first).
    fn restore_dormant_scene(&mut self, mut dormant: DormantScene) {
        self.editor.scene.registry.active_id = dormant.id;
        self.editor.scene.current_scene_relative = std::mem::take(&mut dormant.relative_path);
        self.editor.scene.current_scene_name = std::mem::take(&mut dormant.display_name);
        self.editor.scene.active_dirty = dormant.dirty;
        std::mem::swap(&mut dormant.world, &mut self.core.game_world);
        std::mem::swap(&mut dormant.selection, &mut self.editor.scene.selection);
        std::mem::swap(
            &mut dormant.command_history,
            &mut self.editor.scene.command_history,
        );
        self.editor.scene.roots = dormant.roots;
        self.editor.viewport.camera.set_pose(dormant.view);

        // Re-arm streaming (streamed content was flushed at park time).
        // Manifest-less scenes keep their parked CollisionWorld as-is.
        let relative = self.editor.scene.current_scene_relative.clone();
        if !relative.is_empty() && !is_prefab(&relative) {
            self.load_streamed_world(&relative);
        }
    }

    /// Create a scene from `template` as a fresh tab and make it active.
    /// Returns the new scene id (and pushes a viewport tab into the dock).
    fn create_new_scene(&mut self, template: SceneTemplate) -> Option<SceneId> {
        if self.play_mode() != PlayMode::Edit {
            self.editor.console.messages.push(LogMessage::warning(
                "Stop play mode before creating a new scene".to_string(),
            ));
            return None;
        }

        // Park the current active state into the registry.
        let parked = self.park_active_scene()?;
        self.editor.scene.registry.park(parked);
        let new_id = self.editor.scene.registry.allocate_id();

        // Place a fresh world and reset editor state for the new scene.
        self.core.game_world = self.fresh_scene_world();
        self.editor.scene.registry.active_id = new_id;
        self.editor.scene.current_scene_relative = String::new();
        self.editor.scene.current_scene_name = "Untitled Scene".to_string();
        self.editor.scene.active_dirty = false;
        self.editor.scene.selection.clear();
        self.editor.scene.command_history.clear();

        // What it starts with is the scene, not a change to it.
        self.editor.scene.roots = Roots::default();
        let mut doc = self.document();
        for subtree in template.entities() {
            if let Some(entity) = spawn_subtree(doc.registry, doc.world, &subtree) {
                let end = doc.end_of(None);
                doc.put(entity, &end);
            }
        }
        // Not undone: a new scene, as one that is opened.
        crate::world_setup::move_scene(self.core.game_world.hecs_mut(), self.core.offset);
        let [eye, target] = SceneTemplate::VIEW;
        self.editor.viewport.camera.look_at(eye, target);
        self.editor
            .viewport
            .camera
            .move_by(self.core.offset.extend(0.0));
        self.run_world_population_hooks();

        // Push a new viewport tab into the existing viewport leaf and focus it.
        self.editor.ui.crusty_dock.open_viewport_tab(new_id);

        self.editor
            .console
            .messages
            .push(LogMessage::info("New scene created".to_string()));
        Some(new_id)
    }

    /// Switch the active scene to `target_id`. No-op if it is already active.
    fn switch_to_scene(&mut self, target_id: SceneId) {
        if self.editor.scene.registry.active_id == target_id {
            return;
        }
        let registry = &self.editor.scene.registry;
        if !registry.dormant.iter().any(|scene| scene.id == target_id) {
            log::warn!("switch_to_scene: {} is not parked", target_id.0);
            return;
        }
        let Some(parked) = self.park_active_scene() else {
            return;
        };
        let registry = &mut self.editor.scene.registry;
        let target = registry.take_dormant(target_id);
        registry.park(parked);
        let Some(target) = target else {
            return;
        };
        self.restore_dormant_scene(target);
    }

    /// Handle a crusty dock ×-close click. The tree is not mutated yet —
    /// this is the veto point: the last scene tab is refused, and unsaved
    /// work is asked about first.
    #[cfg(feature = "editor")]
    fn handle_crusty_tab_close(&mut self, tab: &str) {
        use rust_engine::engine::editor::dock_crusty::is_scene_id;
        if is_scene_id(tab) || unsaved::is_asset_document(tab) {
            self.after_typing(AfterTyping::CloseTab(tab.to_string()));
        } else {
            self.editor.ui.crusty_dock.close_tab(tab);
        }
    }

    /// Keep `focused_document` and the active layout profile in step with
    /// the dock, after the dock frame and its tab closes have landed.
    ///
    /// A click on a document tab makes it the focused document; a click on
    /// a side panel changes nothing; a focused document that left the tree
    /// (closed, torn off) yields to the strip's front tab. The profile then
    /// follows the focused document's kind — swapping the surrounding
    /// panels when the kind changes (doc-layouts spec).
    #[cfg(feature = "editor")]
    fn sync_layout_profile(&mut self) {
        use rust_engine::engine::editor::dock_crusty::{self, is_document_id};
        let dock = &self.editor.ui.crusty_dock;
        // A tab closed this frame can still be the dock's focused tab (its
        // cleanup ran before the close landed); membership is the test.
        let focused = dock
            .state
            .focused_tab
            .as_deref()
            .filter(|t| is_document_id(t) && dock.tree.contains_tab(t));
        let doc = match focused {
            Some(t) => Some(t.to_string()),
            None => self
                .focused_document
                .clone()
                .filter(|d| dock.tree.contains_tab(d))
                .or_else(|| dock.active_document()),
        };
        self.focused_document = doc.clone();
        let Some(tab) = doc.as_deref().and_then(dock_crusty::parse_tab) else {
            return;
        };
        let domain = match &tab {
            EditorTab::GraphEditor(key) => {
                self.editor.scene.graph_editors.get(key).map(|st| st.domain)
            }
            _ => None,
        };
        let Some(profile) = dock_crusty::profile_of(&tab, domain) else {
            return;
        };
        if profile != dock.active {
            if let Some(doc) = doc {
                self.editor.ui.crusty_dock.swap_profile(profile, &doc);
            }
        }
    }

    /// Those of every panel that has some.
    #[cfg(feature = "editor")]
    fn panel_edits(&mut self) -> impl Iterator<Item = &mut Edits> {
        let plugins = self.core.plugin_set.panels_mut();
        let plugins = plugins.map(|panel| &mut panel.edits);
        plugins.chain([&mut self.editor.scene.inspector_panel.edits])
    }

    /// Does what the Inspector and the Hierarchy were asked for. Call this right after
    /// they are drawn, in the main window or a float window, before anything closes or
    /// switches scenes: a click on a tab ends a field edit in the same frame.
    #[cfg(feature = "editor")]
    fn take_panel_edits(&mut self) {
        let can_edit = self.play_mode() == PlayMode::Edit;
        if !can_edit && self.can_change_values() {
            let (steps, pictures) = self.editor.scene.inspector_panel.edits.take();
            for step in steps {
                self.edit_game(step);
            }
            for (entity, change) in pictures {
                self.change_picture(entity, change);
            }
        }
        let edits: Vec<_> = self.panel_edits().map(Edits::take).collect();
        for (commands, pictures) in edits {
            for edit in commands.into_iter().filter(|_| can_edit) {
                self.edit(edit);
            }
            for (entity, change) in pictures {
                self.change_picture(entity, change);
            }
        }
        let edit = self.editor.scene.inspector_panel.take_instance_edit();
        if let Some(edit) = edit.filter(|_| can_edit) {
            self.edit_instance(edit);
        }
        for request in self.editor.scene.hierarchy_panel.take_requests() {
            if can_edit {
                self.hierarchy_request(request);
            }
        }
    }

    #[cfg(feature = "editor")]
    fn edit_instance(&mut self, edit: InstanceEdit) {
        match edit {
            InstanceEdit::Revert(root, all) => self.run_command(RevertCommand::new(root, all)),
            InstanceEdit::Relink(root, to) => self.run_command(RelinkCommand::new(root, to)),
            InstanceEdit::Open(prefab) => {
                self.open_scene(&prefab);
            }
            InstanceEdit::Apply(root, all) => self.apply_to_prefab(root, &all),
            InstanceEdit::Save(root) => self.save_applied(root),
            InstanceEdit::Unlink(root) => self.unlink(root, &[]),
        }
    }

    /// Asks first if changes are lost that the user does not know of. `known`: those that
    /// they were asked about. The prefab can change while the question is open.
    #[cfg(feature = "editor")]
    fn unlink(&mut self, root: uuid::Uuid, known: &[String]) {
        let doc = self.document();
        let lost = doc.find(root).map(|entity| {
            let scene = SceneView::new(doc.world);
            instance_look::lost_when_unlinked(doc.registry, scene, entity)
        });
        let lost = lost.unwrap_or_default();
        if lost == known {
            self.run_command(UnlinkCommand::new(root));
            return;
        }
        let mut lines = vec![
            "The prefab has no place for these any more,".to_string(),
            "and plain entities do not keep them:".to_string(),
            String::new(),
        ];
        let short: Vec<_> = lost.iter().map(|line| shortened(line)).collect();
        lines.extend(unsaved::listed(&short));
        let scene = self.editor.scene.registry.active_id;
        self.editor.services.dialogs.confirm(
            ("unlink", scene.0, root),
            "Unlink Prefab?",
            lines.join("\n"),
            DialogButtons::Does("Unlink"),
            DialogActions::confirm(EditorAction::UnlinkPrefab(scene, root, lost)),
        );
        self.show_main_window();
    }

    /// A step of the drag of a gizmo.
    #[cfg(feature = "editor")]
    fn move_entities(&mut self, moved: &[(hecs::Entity, Transform)]) {
        let world = self.core.game_world.hecs();
        let has_id = |(entity, _): &&(hecs::Entity, Transform)| id_of(world, *entity).is_some();
        let (in_file, others): (Vec<_>, Vec<_>) = moved.iter().partition(has_id);
        let step = ChangeCommand::transforms(SceneView::new(world), &in_file);
        // Of what is in no file there is no edit.
        for (entity, to) in others {
            self.change_picture(entity, PictureChange::Moved(to));
        }
        if let Some(step) = step {
            self.edit(step);
        }
    }

    /// A step of an edit that goes on.
    #[cfg(feature = "editor")]
    fn edit(&mut self, step: ChangeCommand) {
        let what = step.description().to_string();
        let (mut doc, history, _) = self.document_parts();
        if let Err(error) = history.edit(step, &mut doc) {
            self.after_edit(&what, Err(error));
        }
    }

    /// Whether the Inspector is there to change values, also those of a game that runs.
    fn can_change_values(&self) -> bool {
        self.play_mode() == PlayMode::Edit || !self.editor.play.is_online
    }

    /// The world of the game that runs, with the edits that end with it.
    fn game_parts(&mut self) -> (SceneDocument<'_>, &mut PlayEdits) {
        let scene = &mut self.editor.scene;
        // Not undone: Stop brings the scene back whole, and these edits have a history of their own.
        let doc = SceneDocument {
            world: self.core.game_world.hecs_mut(),
            roots: &mut scene.roots,
            registry: &scene.components,
            files: &scene.files,
            path: &scene.current_scene_relative,
        };
        (doc, &mut self.editor.play.edits)
    }

    /// As [`edit`](Self::edit), in the game that runs.
    fn edit_game(&mut self, step: ChangeCommand) {
        let what = step.description().to_string();
        let bodies = step.bodies();
        if let Err(error) = self.with_bodies(bodies, |doc, edits| edits.edit(step, doc)) {
            self.after_edit(&what, Err(error));
        }
    }

    /// Changes the game that runs. Physics makes the bodies of these objects, and what is
    /// below them, again.
    fn with_bodies<T>(
        &mut self,
        bodies: std::collections::HashSet<uuid::Uuid>,
        change: impl FnOnce(&mut SceneDocument, &mut PlayEdits) -> T,
    ) -> T {
        let (mut doc, edits) = self.game_parts();
        let moved = match bodies.is_empty() {
            true => Default::default(),
            false => doc.find_all(&bodies),
        };
        let before = BeforeEdit::of(doc.world, moved.into_values().collect());
        let result = change(&mut doc, edits);
        // Not undone: Stop brings the scene back, and with it the bodies.
        let (world, resources) = self.core.game_world.world_and_resources_mut();
        if let Some(physics) = resources.get_mut::<PhysicsWorld>() {
            before.make_bodies(physics, world);
        }
        result
    }

    /// What becomes of the values that were changed while the game ran.
    fn answer_changes(&mut self, answer: ChangesAnswer) {
        let Some(mut after) = self.editor.play.changes.take() else {
            return;
        };
        match answer {
            ChangesAnswer::Keep => {
                match self.keep_changes(&mut after) {
                    Kept::Nothing => return,
                    Kept::Values => {
                        let state = self.editor.scene.command_history.state();
                        after.keep(rust_engine::engine::utils::clock::now(), state);
                    }
                    // For another try.
                    Kept::Failed => after.close(),
                }
            }
            ChangesAnswer::Show => {
                // The scene may be another one than at Stop.
                after.changes.look_again(&self.document());
                after.show();
            }
            ChangesAnswer::Check { row, is_kept } => {
                after.changes.set_kept(row, is_kept, &self.document());
            }
            ChangesAnswer::CheckAll(is_kept) => {
                after.changes.set_all_kept(is_kept, &self.document());
            }
            ChangesAnswer::Close => after.close(),
            ChangesAnswer::Discard => after.discard(rust_engine::engine::utils::clock::now()),
            ChangesAnswer::BringBack => {
                // What Keep did is the last edit, or the chip with this answer is gone.
                if after.kept().is_some() {
                    self.step_history("Undo", CommandHistory::undo, PlayEdits::undo);
                }
                after.bring_back(&self.document());
            }
        }
        self.editor.play.changes = Some(after);
    }

    /// Puts those that have their check into the scene.
    fn keep_changes(&mut self, after: &mut AfterPlay) -> Kept {
        self.interrupt_edit();
        let command = after.changes.keep(&self.document());
        let left_out = after.changes.left_out();
        let Some(command) = command else {
            let text = "Nothing to keep: the scene has these values";
            let text = left_out.unwrap_or_else(|| text.to_string());
            self.editor.services.toasts.info(text);
            return Kept::Nothing;
        };
        if !self.try_command(command) {
            return Kept::Failed;
        }
        if let Some(text) = left_out {
            self.editor.services.toasts.info(text);
        }
        Kept::Values
    }

    #[cfg(feature = "editor")]
    fn change_picture(&mut self, entity: hecs::Entity, change: PictureChange) {
        // Not undone: no file has it.
        change.make(self.core.game_world.hecs_mut(), entity);
    }

    #[cfg(feature = "editor")]
    fn hierarchy_request(&mut self, request: HierarchyRequest) {
        match request {
            HierarchyRequest::Add(what) => {
                let at = Placement::in_view(&self.editor.viewport.camera);
                self.add_entity(&what, at);
            }
            HierarchyRequest::AddEmpty(parent) => self.add_empty(parent),
            HierarchyRequest::Rename(entity, name) => {
                if let Some(id) = id_of(self.core.game_world.hecs(), entity) {
                    self.run_command(ChangeCommand::rename(id, name));
                }
            }
            HierarchyRequest::Cut => self.cut_selection(),
            HierarchyRequest::Copy => self.copy_selection(),
            HierarchyRequest::Paste(beside) => self.paste_clipboard(beside),
            HierarchyRequest::Duplicate => self.duplicate_selection(),
            HierarchyRequest::Delete => self.delete_selection(),
            HierarchyRequest::Focus => self.handle_editor_action(EditorAction::FocusSelection),
            HierarchyRequest::Unparent(entity) => {
                let end = self.document().end_of(None);
                if let Some(id) = id_of(self.core.game_world.hecs(), entity) {
                    self.run_command(MoveCommand::new(id, end));
                }
            }
            HierarchyRequest::CreatePrefab(entity) => self.ask_for_prefab(entity),
            HierarchyRequest::OpenPrefab(prefab) => {
                self.open_scene(&prefab);
            }
            HierarchyRequest::Unlink(root) => self.unlink(root, &[]),
            HierarchyRequest::DropPrefab { path, target } => {
                let doc = self.document();
                if let Some(place) = doc.new_place(target) {
                    self.add_at(&NewEntity::Prefab(path), Placement::Origin, place);
                }
            }
            HierarchyRequest::Outliner(changes, what) => {
                self.run_command(OutlinerCommand::new(changes, what));
            }
            HierarchyRequest::Drop { source, target } => {
                let (doc, _, selection) = self.document_parts();
                let sources = match selection.is_selected(source) {
                    true => doc.topmost(|it| selection.is_selected(it)),
                    false => vec![source],
                };
                let moves = doc.drop_places(&sources, target);
                if !moves.is_empty() {
                    self.run_command(MoveCommand::all(moves));
                }
            }
        }
    }

    /// Whether a dialog, or a palette, is over the main window: a key is for
    /// it, and not for what is behind it.
    #[cfg(feature = "editor")]
    fn dialog_has_keys(&self) -> bool {
        let services = &self.editor.services;
        services.palette.is_open() || self.crusty_gui.context().modal_window_open()
    }

    /// Who gets the keys of the main window.
    #[cfg(feature = "editor")]
    fn key_owner(&self) -> KeyOwner {
        let dock = &self.editor.ui.crusty_dock;
        // Either can name a tab that closed this frame.
        let docked = |tab: &&str| dock.tree.contains_tab(tab);
        key_owner(
            dock.state.focused_tab.as_deref().filter(docked),
            self.focused_document.as_deref().filter(docked),
        )
    }

    /// The document that owns Edit actions and the Edit menu, `None` when that
    /// is the scene. The asset browser has no Edit actions of its own, so the
    /// scene keeps them (Undo) while it has the keys.
    #[cfg(feature = "editor")]
    fn edit_target_document(&self) -> Option<String> {
        match self.key_owner() {
            KeyOwner::Document(id) => Some(id),
            KeyOwner::Scene | KeyOwner::Assets => None,
        }
    }

    /// What can be edited in `document`, which owns Edit actions.
    #[cfg(feature = "editor")]
    fn edit_state_of(&self, document: &str) -> palette::EditState {
        let label = |verb: &str, what: Option<String>| match what {
            Some(what) => format!("{verb} {what}"),
            None => verb.to_string(),
        };
        let scene = &self.editor.scene;
        let (kind, key) = document.split_once(':').unwrap_or((document, ""));
        macro_rules! menu {
            ($stack:expr) => {
                palette::EditState {
                    undo_label: label("Undo", $stack.undo_description().map(|it| it.to_string())),
                    can_undo: $stack.can_undo(),
                    redo_label: label("Redo", $stack.redo_description().map(|it| it.to_string())),
                    can_redo: $stack.can_redo(),
                    ..palette::EditState::default()
                }
            };
        }
        let menu = match kind {
            "graph" => scene.graph_editors.get(key).map(|it| palette::EditState {
                has_selection: !it.selection.is_empty(),
                has_deletable: !it.selection.is_empty()
                    || it.sel_comment.is_some()
                    || it.sel_group.is_some(),
                has_clipboard: scene.graph_clipboard.is_some(),
                ..menu!(it.stack)
            }),
            // The others have no clipboard.
            "mesh" => scene.mesh_editors.get(key).map(|it| menu!(it.stack)),
            "curve" => scene.curve_editors.get(key).map(|it| palette::EditState {
                has_deletable: it.has_selection(),
                ..menu!(it.stack)
            }),
            "blendspace" => scene
                .blend_space_editors
                .get(key)
                .map(|it| palette::EditState {
                    has_deletable: it.selection.is_some(),
                    ..menu!(it.stack)
                }),
            "table" => scene.table_editors.get(key).map(|it| palette::EditState {
                has_deletable: it.can_clear(),
                ..menu!(it.stack())
            }),
            _ => scene.asset_docs.edit_state(document),
        };
        // One without a history: that of the scene is not for it.
        menu.unwrap_or_default()
    }

    /// Content-relative key of the graph the Details / Variables panels show:
    /// the focused graph document, whichever side panel holds dock focus
    /// (spec ruling: clicking a panel never loses the document — dragging a
    /// clip from Assets into a Details row depends on it). Edit routing asks
    /// the stricter question, `active_graph_key`.
    #[cfg(feature = "editor")]
    fn focused_graph_key(&self) -> Option<String> {
        let dock = &self.editor.ui.crusty_dock;
        let key = self
            .focused_document
            .as_deref()
            .filter(|d| dock.tree.contains_tab(d))?
            .strip_prefix("graph:")?;
        self.editor
            .scene
            .graph_editors
            .contains_key(key)
            .then(|| key.to_string())
    }

    /// Keep the Anim Preview panel's machines in step with the panel
    /// (doc-layouts ticket 03): an entry lives while the panel draws it.
    /// A preview nobody drew last frame — the panel closed, the focus moved
    /// to another graph, or its graph tab closed — goes, render target and
    /// all; the next draw starts it fresh at ENTRY. Runs once per frame,
    /// first (`build_anim_previews`), after the last frame's `shown`
    /// flags landed and before anything records or registers a target.
    #[cfg(feature = "editor")]
    fn prune_anim_previews(&mut self) {
        let editors = &self.editor.scene.graph_editors;
        self.editor
            .scene
            .anim_previews
            .retain(|k, pv| std::mem::take(&mut pv.shown) && editors.contains_key(k));
    }

    /// Content-relative key of the graph that owns Edit actions
    /// (`edit_target_document`), if any. `None` when that document isn't a
    /// graph, or the graph is torn off into a float window (that window owns
    /// its keyboard editing). Drives edit-action focus routing (Task 40 P5).
    #[cfg(feature = "editor")]
    fn active_graph_key(&self) -> Option<String> {
        let ft = self.edit_target_document()?;
        let key = ft.strip_prefix("graph:")?.to_string();
        self.editor
            .scene
            .graph_editors
            .contains_key(&key)
            .then_some(key)
    }

    /// Apply a document edit action to the graph editor `key`.
    #[cfg(feature = "editor")]
    fn graph_edit(&mut self, key: &str, action: EditorAction) {
        let scene = &mut self.editor.scene;
        let Some(st) = scene.graph_editors.get_mut(key) else {
            return;
        };
        // Disjoint field borrows on purpose — a helper call would borrow the
        // whole scene across `st`.
        let reg = if key.ends_with(".animgraph") {
            &scene.anim_node_registry
        } else {
            &scene.node_registry
        };
        let clip = &mut scene.graph_clipboard;
        // Never act across a half-finished gesture: undo/redo/save would
        // otherwise skip an untracked mutation, or mark a save cursor over
        // content the file does not have. `undo`/`redo` abandon a live
        // gesture themselves; everything else here wants it committed.
        if !matches!(action, EditorAction::Undo | EditorAction::Redo) && st.gesture_in_flight() {
            st.flush_prop_edit(reg);
            st.cancel_interactions();
        }
        match action {
            EditorAction::Undo => st.undo(reg),
            EditorAction::Redo => st.redo(reg),
            EditorAction::Delete => st.delete_selection(reg),
            EditorAction::Copy => st.copy_selection(clip),
            EditorAction::Cut => {
                st.copy_selection(clip);
                st.delete_selection(reg);
            }
            // Menu-driven paste has no cursor to land on, so it falls back
            // to the fragment's own offset.
            EditorAction::Paste => st.paste_clipboard(clip, None, reg),
            EditorAction::Duplicate => st.duplicate_selection(reg),
            _ => {}
        }
    }

    /// Save the graph editor `key` to disk.
    #[cfg(feature = "editor")]
    fn save_graph_editor(&mut self, key: &str) -> Result<(), Box<dyn std::error::Error>> {
        // A save is also a natural point to remember where the author is
        // looking, and costs nothing next to the file write.
        self.persist_graph_ui_state(key);
        if let Some(st) = self.editor.scene.graph_editors.get_mut(key) {
            // A save cursor must describe committed content, so any live
            // gesture is settled before the write.
            if st.gesture_in_flight() {
                let reg = if key.ends_with(".animgraph") {
                    &self.editor.scene.anim_node_registry
                } else {
                    &self.editor.scene.node_registry
                };
                st.flush_prop_edit(reg);
                st.cancel_interactions();
            }
            let abs = std::path::Path::new("content").join(&st.path);
            st.save(&abs)?;
        } else {
            return Ok(());
        }
        // The write is what makes the cached plan stale, so invalidation
        // belongs *here* and not in the watcher handler — whose echo guard
        // returns before it precisely because this save is not an external
        // edit. Missing this meant play mode kept executing the plan the file
        // no longer contains, across restarts, for the rest of the session.
        //
        // Same shape as `save_curve_editor` (P8b): write, then invalidate.
        self.content_changed(key);
        if key.ends_with(".animgraph") {
            // Ticket 09: another open `.animgraph` may nest the one just
            // saved — its anchored refusals compile against the file on
            // disk, so they are recomputed now rather than on its next edit.
            let key = key.to_string();
            self.refresh_anim_graph_hosts(&key);
        }
        Ok(())
    }

    /// Recompute the domain-compiler refusals of every open `.animgraph` tab
    /// other than `changed_key` — a nested reference (ticket 09) makes a
    /// host's compile depend on files it does not own, and those refusals
    /// read from disk, so a save/reload of any `.animgraph` is the moment
    /// they can change.
    #[cfg(feature = "editor")]
    fn refresh_anim_graph_hosts(&mut self, changed_key: &str) {
        self.editor.scene.graph_lists.forget_skeletons();
        for st in self.editor.scene.graph_editors.values_mut() {
            if st.domain.is_animation() && st.path != changed_key {
                st.refresh_domain_errors();
            }
        }
    }

    /// Write one graph's view + bookmarks to the user-local sidecar.
    #[cfg(feature = "editor")]
    fn persist_graph_ui_state(&mut self, key: &str) {
        let Some(st) = self.editor.scene.graph_editors.get(key) else {
            return;
        };
        let root = std::path::Path::new("content");
        let mut store = GraphStateStore::load(root);
        store.store(
            key,
            st.view,
            &st.bookmarks,
            stored_watches(st),
            stored_breakpoints(st),
        );
        if let Err(e) = store.save() {
            eprintln!("Warning: failed to save graph UI state: {e}");
        }
    }

    /// Open the documents behind per-file editor tabs that a restored layout
    /// (or an adopted float window) put on screen without them.
    ///
    /// Every open path here is CPU-only — graph and input editors are plain
    /// file loads, and a mesh editor's GPU preview is built later from its
    /// `preview_dirty` flag — so this needs no render-thread gate and can run
    /// on the first frame. Runs only while `pending_hydration` is set, and
    /// clears the flag as soon as a scan finds nothing missing, so the steady
    /// state costs one boolean test per frame.
    #[cfg(feature = "editor")]
    fn hydrate_restored_tabs(&mut self) {
        use rust_engine::engine::editor::dock_crusty::{collect_tabs, parse_tab};

        if !self.pending_hydration {
            return;
        }
        let mut ids: Vec<String> = Vec::new();
        collect_tabs(&self.editor.ui.crusty_dock.tree, &mut ids);
        for fw in self.crusty_floats.values() {
            collect_tabs(&fw.tree, &mut ids);
        }

        let mut hydrated = 0usize;
        let mut still_missing = false;
        for id in ids {
            if self.hydration_failed.contains(&id) {
                continue;
            }
            let Some(tab) = parse_tab(&id) else { continue };
            let outcome = match &tab {
                EditorTab::GraphEditor(key) => {
                    if self.editor.scene.graph_editors.contains_key(key) {
                        continue;
                    }
                    Some(("Graph", key.clone(), self.hydrate_graph(key)))
                }
                EditorTab::CurveEditor(key) => {
                    if self.editor.scene.curve_editors.contains_key(key) {
                        continue;
                    }
                    Some(("Curve", key.clone(), self.hydrate_curve(key)))
                }
                EditorTab::BlendSpace(key) => {
                    if self.editor.scene.blend_space_editors.contains_key(key) {
                        continue;
                    }
                    Some(("Blend Space", key.clone(), self.hydrate_blend_space(key)))
                }
                EditorTab::Table(key) => {
                    if self.editor.scene.table_editors.contains_key(key) {
                        continue;
                    }
                    Some(("Table", key.clone(), self.hydrate_table(key)))
                }
                EditorTab::Asset(kind, key) => {
                    let doc = (*kind, key.clone());
                    if self.editor.scene.asset_docs.open.contains_key(&doc) {
                        continue;
                    }
                    Some((kind.name(), key.clone(), self.hydrate_asset(&doc)))
                }
                EditorTab::MeshEditor(key) => {
                    if self.editor.scene.mesh_editors.contains_key(key) {
                        continue;
                    }
                    let r = self.open_mesh_document(key);
                    Some(("Mesh", key.clone(), r))
                }
                _ => None,
            };
            let Some((what, key, result)) = outcome else {
                continue;
            };
            match result {
                Ok(()) => {
                    hydrated += 1;
                }
                Err(e) => {
                    // One message, then never again: a dead tab must not
                    // reopen the same error on every frame.
                    self.hydration_failed.insert(id);
                    self.editor.console.messages.push(LogMessage::error(format!(
                        "{what} not loaded — {key} ({e})"
                    )));
                    still_missing = true;
                }
            }
        }
        if hydrated > 0 {
            // `println!`, not `log::` — no logger is installed in this binary,
            // and a silent hydration is exactly the failure this pass exists
            // to make visible.
            println!("editor: hydrated {hydrated} restored editor tab(s)");
        }
        // Nothing left to do until something adds tabs again. Failures are
        // recorded, so they do not count as outstanding work.
        let _ = still_missing;
        self.pending_hydration = false;
    }

    /// Load a graph document for a restored tab, without touching the dock
    /// (the tab is already there). Keeps the sidecar view/bookmark restore.
    #[cfg(feature = "editor")]
    fn hydrate_graph(&mut self, key: &str) -> Result<(), String> {
        let abs = std::path::Path::new("content").join(key);
        if !abs.exists() {
            return Err("file missing".to_string());
        }
        let mut state = rust_engine::engine::editor::graph_editor::GraphEditorState::open(
            &abs,
            key,
            self.editor.scene.graph_registry(key),
        )?;
        restore_graph_ui_state(&mut state, key);
        self.editor
            .scene
            .graph_editors
            .insert(key.to_string(), state);
        Ok(())
    }

    /// Load a `.curve` for a restored tab, without touching the dock. A file
    /// that has gone missing fails loudly here — the Task 40 lesson: a
    /// restored tab must degrade visibly, not into a blank document that
    /// looks like data loss.
    #[cfg(feature = "editor")]
    fn hydrate_curve(&mut self, key: &str) -> Result<(), String> {
        let abs = std::path::Path::new("content").join(key);
        if !abs.exists() {
            return Err("file missing".to_string());
        }
        let state = rust_engine::engine::editor::curve_editor::CurveEditorState::open(&abs, key)?;
        self.editor
            .scene
            .curve_editors
            .insert(key.to_string(), state);
        Ok(())
    }

    /// Load a `.blendspace` for a restored tab, without touching the dock:
    /// `hydrate_curve`, one asset kind over.
    #[cfg(feature = "editor")]
    fn hydrate_blend_space(&mut self, key: &str) -> Result<(), String> {
        let abs = std::path::Path::new("content").join(key);
        if !abs.exists() {
            return Err("file missing".to_string());
        }
        let state = rust_engine::engine::editor::blend_space_editor::BlendSpaceEditorState::open(
            &abs, key,
        )?;
        self.editor
            .scene
            .blend_space_editors
            .insert(key.to_string(), state);
        Ok(())
    }

    /// Open a graph document by content-relative key: focus it if already
    /// open (unless it lives in a float window), else load it from the content
    /// root and open a tab. Shared by the asset browser and subgraph
    /// double-click navigation (P6).
    #[cfg(feature = "editor")]
    fn open_graph_document(&mut self, relative: String) {
        // An explicit open is the user saying "try again" — drop any failure
        // recorded by the hydration pass.
        self.hydration_failed.remove(&format!("graph:{relative}"));
        if !self.editor.scene.graph_editors.contains_key(&relative) {
            let abs = std::path::Path::new("content").join(&relative);
            match rust_engine::engine::editor::graph_editor::GraphEditorState::open(
                &abs,
                &relative,
                self.editor.scene.graph_registry(&relative),
            ) {
                Ok(mut state) => {
                    restore_graph_ui_state(&mut state, &relative);
                    self.editor
                        .scene
                        .graph_editors
                        .insert(relative.clone(), state);
                    self.open_graph_as_tab(relative);
                }
                Err(e) => {
                    self.editor.console.messages.push(LogMessage::error(format!(
                        "Failed to open graph '{relative}': {e}"
                    )));
                }
            }
        } else {
            let in_float = self.crusty_float_hosts_tab(&format!("graph:{relative}"));
            if !in_float {
                self.open_graph_as_tab(relative);
            }
        }
    }

    /// Open a `.curve` by content-relative key: focus it if already open
    /// (unless it lives in a float window), else load it and open a tab.
    #[cfg(feature = "editor")]
    fn open_curve_document(&mut self, relative: String) {
        self.hydration_failed.remove(&format!("curve:{relative}"));
        if !self.editor.scene.curve_editors.contains_key(&relative) {
            match self.hydrate_curve(&relative) {
                Ok(()) => self.open_curve_as_tab(relative),
                Err(e) => self.editor.console.messages.push(LogMessage::error(format!(
                    "Failed to open curve '{relative}': {e}"
                ))),
            }
        } else if !self.crusty_float_hosts_tab(&format!("curve:{relative}")) {
            self.open_curve_as_tab(relative);
        }
    }

    /// Open a `.blendspace` by content-relative key: focus it if already
    /// open (unless it lives in a float window), else load it and open a tab.
    /// Ticket 06 routes the animation graph state descend here too.
    #[cfg(feature = "editor")]
    pub fn open_blend_space_document(&mut self, relative: String) {
        self.hydration_failed
            .remove(&format!("blendspace:{relative}"));
        if !self
            .editor
            .scene
            .blend_space_editors
            .contains_key(&relative)
        {
            match self.hydrate_blend_space(&relative) {
                Ok(()) => self.open_blend_space_as_tab(relative),
                Err(e) => self.editor.console.messages.push(LogMessage::error(format!(
                    "Failed to open blend space '{relative}': {e}"
                ))),
            }
        } else if !self.crusty_float_hosts_tab(&format!("blendspace:{relative}")) {
            self.open_blend_space_as_tab(relative);
        }
    }

    /// Content-relative key of the focused *main-dock* blend space tab, if
    /// any (the `active_curve_key` rule).
    #[cfg(feature = "editor")]
    fn active_blend_space_key(&self) -> Option<String> {
        let ft = self.edit_target_document()?;
        let key = ft.strip_prefix("blendspace:")?.to_string();
        self.editor
            .scene
            .blend_space_editors
            .contains_key(&key)
            .then_some(key)
    }

    #[cfg(feature = "editor")]
    fn blend_space_edit(&mut self, key: &str, action: EditorAction) {
        let Some(st) = self.editor.scene.blend_space_editors.get_mut(key) else {
            return;
        };
        match action {
            EditorAction::Undo => st.undo(),
            EditorAction::Redo => st.redo(),
            EditorAction::Delete => st.delete_selection(),
            _ => {}
        }
    }

    /// Save a blend space editor: write, then the ticket 02 invalidation pair:
    /// drop the cached space + every animation plan (a state compiles the
    /// space into its plan) and recompute the open `.animgraph` hosts'
    /// anchored refusals, exactly what the `BlendSpaceChanged` reload arm does.
    #[cfg(feature = "editor")]
    fn save_blend_space_editor(&mut self, key: &str) -> Result<(), Box<dyn std::error::Error>> {
        let Some(st) = self.editor.scene.blend_space_editors.get_mut(key) else {
            return Ok(());
        };
        st.save(&std::path::Path::new("content").join(&st.path))?;
        self.content_changed(key);
        self.refresh_anim_graph_hosts(key);
        Ok(())
    }

    /// The watcher echo of this editor's own `.blendspace` save: one event
    /// per save, consumed by clearing the stamp (the curve editor's guard).
    #[cfg(feature = "editor")]
    fn blend_space_save_echo(&mut self, key: &str) -> bool {
        let Some(st) = self.editor.scene.blend_space_editors.get_mut(key) else {
            return false;
        };
        let own = st.last_saved_at.is_some_and(|t| {
            rust_engine::engine::utils::clock::elapsed(t) < std::time::Duration::from_secs(1)
        });
        if own {
            st.last_saved_at = None;
        }
        own
    }

    /// An external `.blendspace` write: reload the open doc if clean (view
    /// kept), warn if dirty.
    #[cfg(feature = "editor")]
    fn reload_blend_space_editor(&mut self, key: &str) {
        use rust_engine::engine::editor::blend_space_editor::BlendSpaceEditorState;
        let Some(st) = self.editor.scene.blend_space_editors.get_mut(key) else {
            return;
        };
        if st.dirty {
            self.editor
                .console
                .messages
                .push(LogMessage::warning(format!(
                    "Blend space '{key}' changed on disk; keeping your unsaved edits"
                )));
            return;
        }
        let abs = std::path::Path::new("content").join(key);
        match BlendSpaceEditorState::open(&abs, key) {
            Ok(fresh) => {
                *st = fresh;
                self.editor
                    .console
                    .messages
                    .push(LogMessage::info(format!("Blend space reloaded: {key}")));
            }
            Err(e) => self.editor.console.messages.push(LogMessage::error(format!(
                "Failed to reload blend space '{key}': {e}"
            ))),
        }
    }

    /// Content-relative key of the focused *main-dock* curve tab, if any. The
    /// `active_graph_key` rule, verbatim: a tab torn off into a float window
    /// owns its own keyboard, so it does not answer here.
    #[cfg(feature = "editor")]
    fn active_curve_key(&self) -> Option<String> {
        let ft = self.edit_target_document()?;
        let key = ft.strip_prefix("curve:")?.to_string();
        self.editor
            .scene
            .curve_editors
            .contains_key(&key)
            .then_some(key)
    }

    /// Apply a document edit action to the curve editor `key`.
    #[cfg(feature = "editor")]
    fn curve_edit(&mut self, key: &str, action: EditorAction) {
        let Some(st) = self.editor.scene.curve_editors.get_mut(key) else {
            return;
        };
        match action {
            EditorAction::Undo => st.undo(),
            EditorAction::Redo => st.redo(),
            EditorAction::Delete => {
                // A half-finished drag would otherwise leave the stack
                // describing a key that is no longer where it was recorded.
                st.cancel_gestures();
                st.delete_selection();
            }
            _ => {}
        }
    }

    /// Write one open `.curve` to disk and make every consumer re-read it.
    ///
    /// Three caches, one write. The editor's own resolver map is rebuilt from
    /// the open document every frame, so Timeline pins in open graphs already
    /// track the edit; the runtime's `CurveCache` and the compiled
    /// `GraphPlanCache` are keyed by path and have to be told. The plan cache
    /// is cleared wholesale rather than per-graph: a track added or removed
    /// changes the pin list of every Timeline that names this curve, and the
    /// cache does not track that reference tree (the same reasoning
    /// `invalidate` gives for subgraphs).
    #[cfg(feature = "editor")]
    fn save_curve_editor(&mut self, key: &str) -> Result<(), Box<dyn std::error::Error>> {
        let Some(st) = self.editor.scene.curve_editors.get_mut(key) else {
            return Ok(());
        };
        // `save` settles its own in-flight gesture, so there is nothing to do
        // here but name the file.
        st.save(&std::path::Path::new("content").join(&st.path))?;
        self.content_changed(key);
        Ok(())
    }

    /// Rebuild the subgraph resolver from open docs + disk and refresh every
    /// open graph's cross-asset (`ref_errors`) validation. Returns the
    /// resolver doc map so callers can hand it to the canvas panels. Runs each
    /// frame (cheap for a handful of open graphs) and after a subgraph reload.
    #[cfg(feature = "editor")]
    fn revalidate_graph_refs(&mut self) -> GraphResolverDocs {
        use rust_engine::engine::editor::graph_editor::{build_curve_docs, build_resolver_docs};
        use rust_engine::engine::node_graph::{validate_curves, validate_refs, DocDescriptors};
        let root = std::path::Path::new("content");
        let scene = &mut self.editor.scene;
        let docs = build_resolver_docs(
            scene
                .graph_editors
                .iter()
                .map(|(k, s)| (k.as_str(), &s.doc)),
            root,
        );
        // 45-A P8b: the `.curve` half of the same question. Open curve tabs
        // win over disk, so a track added in the curve editor grows the
        // Timeline's pin immediately — the rule subgraphs already follow.
        let curves = build_curve_docs(
            scene
                .curve_editors
                .iter()
                .map(|(k, s)| (k.as_str(), &s.doc)),
            &docs,
            root,
        );
        let script_reg = std::sync::Arc::clone(&scene.node_registry);
        let anim_reg = std::sync::Arc::clone(&scene.anim_node_registry);
        for st in scene.graph_editors.values_mut() {
            // The document's own library (Task 41): an `.animgraph` resolves
            // and validates against the animation registry.
            let reg = if st.domain.is_animation() {
                &anim_reg
            } else {
                &script_reg
            };
            st.ref_errors = validate_refs(&st.doc, &st.path, reg, &docs);
            // A dangling `.curve` is cross-asset too, so it belongs to this
            // pass and not to the doc-local `errors` recomputed on every
            // keystroke. Same rule the compiler applies, shared code.
            st.ref_errors.extend(validate_curves(
                &DocDescriptors::new(&st.doc, reg).with_curves(&curves),
            ));
        }
        GraphResolverDocs { docs, curves }
    }

    /// Hot-reload handler for a `.graph`/`.subgraph` write (P6): normalize the
    /// watcher path, suppress our own save echo, reload a clean open doc (warn
    /// if dirty), then refresh every host that references the changed subgraph.
    #[cfg(feature = "editor")]
    fn on_graph_changed(&mut self, abs_path: &str) {
        use rust_engine::engine::editor::graph_editor::GraphEditorState;
        use rust_engine::engine::node_graph::referencing_hosts;
        let key = asset_source::to_content_relative(abs_path);
        let is_anim = key.ends_with(".animgraph");

        // Suppress the watcher echo of our own just-completed save: consume
        // exactly one event per save (clear the stamp), so a genuine external
        // write that arrives later — even within the same second — still
        // reloads instead of being swallowed by a time window.
        let own_echo = self
            .editor
            .scene
            .graph_editors
            .get(&key)
            .and_then(|s| s.last_saved_at)
            .is_some_and(|t| {
                rust_engine::engine::utils::clock::elapsed(t) < std::time::Duration::from_secs(1)
            });
        if own_echo {
            if let Some(st) = self.editor.scene.graph_editors.get_mut(&key) {
                st.last_saved_at = None;
            }
            return;
        }

        // Drop the compiled plan (Task 45-A P5). Deliberately *after* the
        // echo check: our own save produced the document the cache already
        // holds, so re-compiling it would be work for nothing.
        //
        // Invalidation also bumps a generation counter, so any *running*
        // instance restarts on its next tick and re-fires BeginPlay. Editing a
        // graph while playing is a stated non-goal (D9); restarting is the
        // simplest behavior that is never subtly wrong. An `.animgraph` write
        // (Task 41) drops the animation plan cache the same way — live
        // machines restart against the new document on their next tick.
        self.content_changed(&key);
        if is_anim {
            // Ticket 09: hosts nesting the changed graph recompile their
            // anchored refusals against the new file.
            self.refresh_anim_graph_hosts(&key);
        }

        // Reload the changed doc if it's open and clean; warn if dirty. The
        // registry Arc is cloned up front: the helper borrows the scene the
        // `get_mut` is already holding.
        let reload_reg = std::sync::Arc::clone(self.editor.scene.graph_registry(&key));
        if let Some(st) = self.editor.scene.graph_editors.get_mut(&key) {
            if st.dirty {
                self.editor
                    .console
                    .messages
                    .push(LogMessage::warning(format!(
                        "Graph '{key}' changed on disk; keeping your unsaved edits"
                    )));
            } else {
                let abs = std::path::Path::new("content").join(&key);
                match GraphEditorState::open(&abs, &key, &reload_reg) {
                    Ok(mut fresh) => {
                        // Preserve the view and any selection whose ids survive.
                        fresh.view = st.view;
                        fresh.selection = st
                            .selection
                            .iter()
                            .copied()
                            .filter(|id| fresh.doc.node(*id).is_some())
                            .collect();
                        *st = fresh;
                        self.editor
                            .console
                            .messages
                            .push(LogMessage::info(format!("Graph reloaded: {key}")));
                    }
                    Err(e) => self.editor.console.messages.push(LogMessage::error(format!(
                        "Failed to reload graph '{key}': {e}"
                    ))),
                }
            }
        }

        // Refresh hosts referencing the changed subgraph (derived pins + errors).
        let hosts = referencing_hosts(
            self.editor
                .scene
                .graph_editors
                .iter()
                .map(|(k, s)| (k.as_str(), &s.doc)),
            &key,
        );
        let _ = self.revalidate_graph_refs();
        if !hosts.is_empty() {
            self.editor.console.messages.push(LogMessage::info(format!(
                "Subgraph '{key}' changed; refreshed {} host graph(s)",
                hosts.len()
            )));
        }
    }

    /// Hot-reload handler for a `.curve` write (45-A P8b): the `.graph`
    /// handler's shape, one asset kind over.
    ///
    /// Editing a curve changes what a Timeline's pins *are*, so the plan cache
    /// goes wholesale — the same reasoning `save_curve_state` gives. The
    /// editor's own resolver needs nothing: it is rebuilt from disk plus open
    /// tabs every frame.
    #[cfg(feature = "editor")]
    fn on_curve_changed(&mut self, abs_path: &str) {
        use rust_engine::engine::editor::curve_editor::CurveEditorState;
        let key = asset_source::to_content_relative(abs_path);

        // Suppress the watcher echo of our own save: one event per save,
        // consumed by clearing the stamp, so a genuine external write that
        // lands later still reloads.
        let own_echo = self
            .editor
            .scene
            .curve_editors
            .get(&key)
            .and_then(|s| s.last_saved_at)
            .is_some_and(|t| {
                rust_engine::engine::utils::clock::elapsed(t) < std::time::Duration::from_secs(1)
            });
        if own_echo {
            if let Some(st) = self.editor.scene.curve_editors.get_mut(&key) {
                st.last_saved_at = None;
            }
            return;
        }

        self.content_changed(&key);

        // Reload the changed doc if it is open and clean; warn if dirty. The
        // view is preserved — a reload must not throw away where you were
        // looking.
        if let Some(st) = self.editor.scene.curve_editors.get_mut(&key) {
            if st.dirty {
                self.editor
                    .console
                    .messages
                    .push(LogMessage::warning(format!(
                        "Curve '{key}' changed on disk; keeping your unsaved edits"
                    )));
                return;
            }
            let abs = std::path::Path::new("content").join(&key);
            match CurveEditorState::open(&abs, &key) {
                Ok(mut fresh) => {
                    fresh.view = st.view;
                    fresh.frame_pending = false;
                    fresh.selected_track = st
                        .selected_track
                        .min(fresh.doc.tracks.len().saturating_sub(1));
                    *st = fresh;
                    self.editor
                        .console
                        .messages
                        .push(LogMessage::info(format!("Curve reloaded: {key}")));
                }
                Err(e) => self.editor.console.messages.push(LogMessage::error(format!(
                    "Failed to reload curve '{key}': {e}"
                ))),
            }
        }
    }

    /// Route a winit event to a torn-off float window. Returns true if the
    /// window id belongs to a float (event consumed).
    #[cfg(feature = "editor")]
    pub fn crusty_float_event(
        &mut self,
        id: winit::window::WindowId,
        event: &winit::event::WindowEvent,
    ) -> bool {
        let Some(fw) = self.crusty_floats.get_mut(&id) else {
            return false;
        };
        fw.handle_event(event);
        true
    }

    /// Whether any crusty float window hosts the given dock tab id.
    #[cfg(feature = "editor")]
    pub fn crusty_float_hosts_tab(&self, tab: &str) -> bool {
        self.crusty_floats
            .values()
            .any(|fw| fw.tree.contains_tab(tab))
    }

    /// Create OS windows for tabs dropped outside the dock. Window creation
    /// needs the event loop, so main.rs calls this from `about_to_wait`.
    #[cfg(feature = "editor")]
    pub fn crusty_spawn_floats(&mut self, event_loop: &winit::event_loop::ActiveEventLoop) {
        use rust_engine::engine::editor::crusty_window::{float_window_attrs, CrustyFloatWindow};
        if self.pending_crusty_floats.is_empty() {
            return;
        }
        // Floats are OS windows; a headless editor has none to anchor them to.
        let Some(window) = self.core.output.window() else {
            self.pending_crusty_floats.clear();
            return;
        };
        let main_origin = window.inner_position().unwrap_or_default();
        let device = self.core.renderer.gpu.device.clone();
        let queue = self.core.renderer.gpu.queue.clone();
        let memory_allocator = self.core.renderer.gpu.memory_allocator.clone();
        let command_buffer_allocator = self.core.renderer.gpu.command_buffer_allocator.clone();
        for req in std::mem::take(&mut self.pending_crusty_floats) {
            let (mut title, w, h) = float_window_attrs(&req.tab);
            // A plugin panel's real title lives in the plugin set, not in the
            // tab enum — without this the OS window would say the panel id.
            if let Some(id) = req.tab.strip_prefix("plugin:") {
                if let Some(entry) = self.core.plugin_set.panel_mut(id) {
                    title = entry.title.clone();
                }
            }
            // Tab strip roughly under the cursor, where the ghost card was.
            let CPos2 { x, y } = self
                .crusty_gui
                .to_pixels(req.main_local - CVec2::new(60.0, 14.0));
            let pos = winit::dpi::PhysicalPosition::new(
                main_origin.x + x as i32,
                main_origin.y + y as i32,
            );
            let CVec2 { x: w, y: h } = self
                .crusty_gui
                .size_to_pixels(CVec2::new(w as f32, h as f32));
            // Borderless: the dock tab bar doubles as the title bar
            // (Unreal-style); move/resize/caption buttons are hand-rolled
            // in CrustyFloatWindow.
            let attrs = winit::window::Window::default_attributes()
                .with_title(title)
                .with_decorations(false)
                .with_inner_size(winit::dpi::PhysicalSize::new(w, h))
                .with_position(pos);
            let win = match event_loop.create_window(attrs) {
                Ok(w) => Arc::new(w),
                Err(e) => {
                    eprintln!("Failed to create float window: {e}");
                    self.editor.ui.crusty_dock.redock(req.tab);
                    // A tab re-entering the dock re-arms the scan; its
                    // document normally survives the round trip, but this
                    // costs one boolean and closes the gap either way.
                    self.pending_hydration = true;
                    continue;
                }
            };
            match CrustyFloatWindow::new(
                win.clone(),
                device.clone(),
                queue.clone(),
                memory_allocator.clone(),
                command_buffer_allocator.clone(),
                req.tab.clone(),
            ) {
                Ok(mut fw) => {
                    fw.gui.apply_theme(&self.editor.services.theme);
                    self.crusty_floats.insert(win.id(), fw);
                }
                Err(e) => {
                    eprintln!("Failed to init float window: {e}");
                    self.editor.ui.crusty_dock.redock(req.tab);
                    self.pending_hydration = true;
                }
            }
        }
    }

    /// Layout + render every float window (main thread, each with its own
    /// renderer). Emptied or user-closed windows re-dock their tabs into the
    /// main tree so a panel is never lost.
    #[cfg(feature = "editor")]
    pub fn crusty_float_frames(&mut self) {
        // A click may select something else than what the main window still has an edit for.
        if self.crusty_gui.is_leaving_text() {
            let floats = self.crusty_floats.values_mut();
            floats.for_each(|float| float.gui.hold_input());
        }
        self.draw_floats();
    }

    #[cfg(feature = "editor")]
    fn draw_floats(&mut self) {
        if self.crusty_floats.is_empty() {
            return;
        }
        use rust_engine::engine::editor::asset_browser_crusty::{
            asset_browser_panel, AssetBrowserPanelCtx,
        };
        use rust_engine::engine::editor::console_crusty::{console_panel, ConsolePanelCtx};
        use rust_engine::engine::editor::dock_crusty;
        use rust_engine::engine::editor::graph_editor_crusty::{
            graph_editor_panel, GraphEditorPanelCtx,
        };
        use rust_engine::engine::editor::hierarchy_crusty::{hierarchy_panel, HierarchyPanelCtx};
        use rust_engine::engine::editor::inspector_crusty::{inspector_panel, InspectorPanelCtx};
        use rust_engine::engine::editor::mesh_editor_crusty::{
            mesh_editor_panel, MeshEditorPanelCtx,
        };
        use rust_engine::engine::editor::profiler_crusty::profiler_panel;

        let device = self.core.renderer.gpu.device.clone();
        let queue = self.core.renderer.gpu.queue.clone();
        let memory_allocator = self.core.renderer.gpu.memory_allocator.clone();
        let command_buffer_allocator = self.core.renderer.gpu.command_buffer_allocator.clone();
        let play_mode = self.play_mode();
        let active_scene_id = self.editor.scene.registry.active_id;
        let scene_name = self.editor.scene.current_scene_name.clone();
        // A floated Details/Variables panel follows the main dock's focused
        // graph, same as a docked one (ticket 02).
        let focused_graph_key = self.focused_graph_key();
        let cooked_collision = self.cooked_collision();
        let waiting = self.waiting_in_front();
        // Not the setting: it changes on every frame of a slider drag, and each
        // change means a new glyph atlas and all text shaped again.
        let ui_scale = self.applied_ui_scale;
        // As in the main window, whose dialogs and palette have the keys of all windows.
        let key_state = keymap::HostKeyState {
            game_has_keys: play_mode == PlayMode::Playing,
            dragging_tab: false,
            capturing_shortcut: self.editor.ui.settings.is_capturing_shortcut(),
            palette_open: self.editor.services.palette.is_open()
                || self.crusty_gui.context().modal_window_open(),
        };
        let mut shows_help = false;
        let can_sculpt = self.can_sculpt().is_ok();

        let Self {
            crusty_floats,
            crusty_float_previews,
            editor,
            core,
            ..
        } = self;
        let mut float_previews = std::mem::take(crusty_float_previews);
        let world_object_info =
            rust_engine::engine::editor::world_object::WorldObjectInfo::from_streamer(
                &core.world_streamer,
                core.output.is_headless(),
            );
        let scene_settings = SceneSettings {
            name: &editor.scene.current_scene_name,
            file: &editor.scene.current_scene_relative,
            gravity_z: editor.ui.settings.project.gravity_z,
            collision: cooked_collision,
        };
        let saved_input = editor.ui.settings.saved_input();
        // Not undone: panels get a view of the scene.
        let (world, world_resources) = core.game_world.world_and_resources_mut();
        let scene_view = SceneView::new(world);
        let float_claw_inactive = !rust_engine::engine::scripting::claw_runs(world_resources);
        let plugin_set = &mut core.plugin_set;
        let float_scripting_inactive =
            !plugin_set.is_active(rust_engine::engine::plugins::GRAPH_SCRIPTING_ID);
        let float_physics_inactive =
            !plugin_set.is_active(rust_engine::engine::plugins::PHYSICS_RAPIER_ID);
        let plugin_panel_titles: std::collections::HashMap<String, String> =
            plugin_set.panel_menu_entries().into_iter().collect();
        let console = &mut editor.console;
        let show_stat_fps = &mut editor.ui.show_stat_fps;
        let hierarchy = &mut editor.scene.hierarchy_panel;
        let inspector = &mut editor.scene.inspector_panel;
        let asset_browser = &mut editor.scene.asset_browser;
        let profiler = &mut editor.ui.profiler_panel;
        let sel = &mut editor.scene.selection;
        let dormant = &editor.scene.registry.dormant;
        let mesh_editors = &mut editor.scene.mesh_editors;
        let graph_editors = &mut editor.scene.graph_editors;
        let graph_registry = &editor.scene.node_registry;
        let components = &editor.scene.components;
        let anim_graph_registry = &editor.scene.anim_node_registry;
        let graph_keymap = &editor.services.keymap;
        let graph_clipboard = &mut editor.scene.graph_clipboard;
        let curve_editors = &mut editor.scene.curve_editors;
        let blend_space_editors = &mut editor.scene.blend_space_editors;
        let table_editors = &mut editor.scene.table_editors;
        let asset_docs = &mut editor.scene.asset_docs;
        let anim_panel = &mut editor.scene.anim_previews;
        let mesh_assets = asset_browser.registry.mesh_names();
        // P6: subgraph resolver + `.subgraph` asset list for float graph panels.
        let graph_resolver_docs = rust_engine::engine::editor::graph_editor::build_resolver_docs(
            graph_editors.iter().map(|(k, s)| (k.as_str(), &s.doc)),
            std::path::Path::new("content"),
        );
        // 45-A P8b: and the `.curve` resolver, on the same rule.
        let graph_curve_docs = rust_engine::engine::editor::graph_editor::build_curve_docs(
            curve_editors.iter().map(|(k, s)| (k.as_str(), &s.doc)),
            &graph_resolver_docs,
            std::path::Path::new("content"),
        );
        let subgraph_assets: Vec<String> = {
            let filter = rust_engine::engine::editor::AssetFilter {
                asset_types: Some(vec![AssetType::Graph]),
                include_subfolders: true,
                ..Default::default()
            };
            asset_browser
                .registry
                .query(&filter)
                .into_iter()
                .filter(|m| m.path.extension().and_then(|e| e.to_str()) == Some("subgraph"))
                .map(|m| asset_source::to_content_relative(&m.path.to_string_lossy()))
                .collect()
        };
        let graph_prefs = editor.ui.settings.prefs.graph;
        let graph_sel_outline = editor.services.theme.palette.selection.outline;
        let graph_camera = editor.viewport.camera.position().to_array();
        // 45-A P7 execution binding, same rule as the docked path.
        let graph_camera_pos = graph_camera;
        let graph_debug_tabs: Vec<GraphDebugTab> = graph_editors
            .iter_mut()
            .map(|(k, st)| GraphDebugTab {
                path: k.clone(),
                bind: st.exec_bind,
                armed: st.armed_breakpoints(),
                request: st.debug_request.take(),
            })
            .collect();
        let graph_exec = {
            let picked: Vec<hecs::Entity> = sel.all().to_vec();
            graph_exec_bindings(&*world, &*world_resources, &picked, &graph_debug_tabs)
        };
        let graph_debug = graph_debug_plan(&graph_debug_tabs, &graph_exec);
        let graph_instances = graph_instance_lists(
            &*world,
            &*world_resources,
            graph_camera_pos,
            graph_editors.keys(),
        );
        // Ticket 06 preview bindings, same rule as the docked path.
        let anim_tabs: Vec<(String, Option<u64>)> = graph_editors
            .iter()
            .filter(|(k, _)| k.ends_with(".animgraph"))
            .map(|(k, st)| (k.clone(), st.anim_bind))
            .collect();
        let anim_instances =
            anim_instance_lists(&*world, graph_camera_pos, anim_tabs.iter().map(|(k, _)| k));
        let picked_bits: Vec<u64> = sel.all().iter().map(|e| e.to_bits().get()).collect();
        let mut anim_previews =
            anim_preview_bindings(&*world, &picked_bits, &anim_tabs, &anim_instances);
        fold_anim_panel_previews(&*world, anim_panel, &mut anim_previews);
        let mut graph_clear_trace: Option<String> = None;
        let mut graph_open_requests: Vec<
            rust_engine::engine::editor::graph_editor::GraphOpenRequest,
        > = Vec::new();
        let mut graph_style_request: Option<WireStyle> = None;
        // Curve tabs in float windows that asked to save (their own Ctrl+S or
        // the toolbar). Applied after the window loop, like the graph opens.
        let mut float_curve_saves: Vec<String> = Vec::new();
        let mut float_blend_space_saves: Vec<String> = Vec::new();
        let mut float_table_saves: Vec<String> = Vec::new();
        // Blend spaces descended into from a float `.animgraph` (ticket 06):
        // their own tab kind, opened after the borrows below end.
        let mut float_blend_space_opens: Vec<String> = Vec::new();

        let was_asked = inspector.help.is_asked();
        for fw in crusty_floats.values_mut() {
            fw.gui
                .request_scale(editor_scale(Some(&fw.window), ui_scale));
            let mut tabs = Vec::new();
            fw.tree.collect_tabs(&mut tabs);

            // Mesh + blend space previews hosted here: drop stale textures,
            // register this window's registry-local ids, claim this window's
            // previews. Mesh previews key by mesh path, blend space
            // previews by their full tab id (`blendspace:<path>`).
            fw.prune_mesh_textures(|k| tabs.iter().any(|t| t == &format!("mesh:{k}") || t == k));
            let mut previews = Vec::new();
            let mut preview_keys = Vec::new();
            float_previews.retain(|(k, preview)| {
                if tabs.iter().any(|t| t == &format!("mesh:{k}") || t == k) {
                    previews.push(preview.clone());
                    preview_keys.push(k.clone());
                    false
                } else {
                    true
                }
            });
            let mut mesh_tex = std::collections::HashMap::new();
            for tab in &tabs {
                if let Some(key) = tab.strip_prefix("mesh:") {
                    if let Some(preview) = mesh_editors.get(key).and_then(|d| d.preview.as_ref()) {
                        if !preview.mesh_indices.is_empty() {
                            let has_preview = preview_keys.iter().any(|k| k == key);
                            if let Some(id) = fw.ensure_mesh_texture(
                                key,
                                preview.texture.image_view(),
                                has_preview,
                            ) {
                                mesh_tex.insert(key.to_string(), id);
                            }
                        }
                    }
                } else if let Some(key) = tab.strip_prefix("blendspace:") {
                    let gpu = blend_space_editors
                        .get(key)
                        .and_then(|s| s.preview.gpu.as_ref());
                    if let Some(gpu) = gpu.filter(|g| !g.mesh_indices.is_empty()) {
                        let has_preview = preview_keys.iter().any(|k| k == tab);
                        if let Some(id) =
                            fw.ensure_mesh_texture(tab, gpu.texture.image_view(), has_preview)
                        {
                            mesh_tex.insert(tab.clone(), id);
                        }
                    }
                } else if let Some((view, is_drawn)) = asset_docs.picture(tab) {
                    let has_preview = !is_drawn || preview_keys.contains(tab);
                    if let Some(id) = fw.ensure_mesh_texture(tab, view, has_preview) {
                        mesh_tex.insert(tab.clone(), id);
                    }
                } else if tab == ANIM_PREVIEW_TAB {
                    // The Anim Preview panel floated here (ticket 03): the
                    // focused graph's target, under the panel's own tab id.
                    let gpu = anim_panel
                        .values()
                        .find_map(|pv| pv.gpu.as_ref().filter(|g| !g.mesh_indices.is_empty()));
                    if let Some(gpu) = gpu {
                        let has_preview = preview_keys.iter().any(|k| k == tab);
                        if let Some(id) =
                            fw.ensure_mesh_texture(tab, gpu.texture.image_view(), has_preview)
                        {
                            mesh_tex.insert(tab.clone(), id);
                        }
                    }
                }
            }

            // Material thumbnails: upload the shared cache's retained pixels
            // into this window's own registry (ids are registry-local).
            if tabs.iter().any(|t| t.starts_with("mesh:")) {
                for (aid, (rgba, w, h)) in asset_browser.thumbnails.crusty_rgba_iter() {
                    fw.register_thumb(
                        queue.clone(),
                        memory_allocator.clone(),
                        command_buffer_allocator.clone(),
                        aid,
                        rgba,
                        *w,
                        *h,
                    );
                }
            }

            let carries_tab = fw.drag_out.is_some() || fw.state.is_dragging_tab();
            // Float windows don't render dirty dots (DockArea here has no
            // `.dirty_tabs`), so an empty set suffices.
            let float_editor_dirty = std::collections::HashSet::new();
            let (titles, _) = dock_crusty::tab_titles(
                &fw.tree,
                dock_crusty::TabTitlesCtx {
                    active_id: active_scene_id,
                    active_name: &scene_name,
                    active_dirty: false,
                    dormant,
                    extra: None,
                    editor_dirty: &float_editor_dirty,
                    plugin_titles: &plugin_panel_titles,
                },
            );
            // Graph-file descend in this float → queued for the host to open.
            let mut float_open_request: Option<
                rust_engine::engine::editor::graph_editor::GraphOpenRequest,
            > = None;
            // A float window has the keyboard to itself and holds one panel, so
            // that panel has the keys, unless its tab is being carried.
            let res = fw.frame(
                device.clone(),
                queue.clone(),
                &titles,
                previews,
                |ui, tab, icons, thumbs| {
                    inspector.escape_object_pick(ui);
                    let rect = ui.clip_rect();
                    match dock_crusty::parse_tab(tab) {
                        Some(EditorTab::Console) => console_panel(
                            ui,
                            rect,
                            ConsolePanelCtx {
                                icons,
                                assets: &mut *asset_browser,
                                messages: &mut console.messages,
                                filter: &mut console.log_filter,
                                command_system: &mut console.command_system,
                                input: &mut console.input,
                                scene: scene_view,
                                show_stat_fps: &mut *show_stat_fps,
                            },
                        ),
                        Some(EditorTab::Hierarchy) => hierarchy_panel(
                            ui,
                            rect,
                            HierarchyPanelCtx {
                                panel: hierarchy,
                                scene: scene_view,
                                roots: &editor.scene.roots,
                                selection: sel,
                                play_mode,
                                icons,
                                world_object: world_object_info.as_ref(),
                                has_keys: !carries_tab,
                                keymap: graph_keymap,
                                assets: &asset_browser.registry,
                            },
                        ),
                        Some(EditorTab::Inspector) => inspector_panel(
                            ui,
                            rect,
                            InspectorPanelCtx {
                                panel: inspector,
                                scene: scene_view,
                                registry: components,
                                selection: &*sel,
                                play_mode,
                                is_online: editor.play.is_online,
                                asset_browser: &mut *asset_browser,
                                icons,
                                keymap: graph_keymap,
                                graph_editors: &*graph_editors,
                                world_object: world_object_info.as_ref(),
                                landscape: can_sculpt.then(|| Landscape {
                                    mode: &mut editor.viewport.sculpt,
                                    paint: editor.scene.roots.paint(),
                                }),
                                physics_inactive: float_physics_inactive,
                                scripting_inactive: float_scripting_inactive,
                                claw_inactive: float_claw_inactive,
                                settings: scene_settings,
                                input: saved_input,
                                waiting: &waiting,
                                in_game: &editor.play.edits,
                            },
                        ),
                        Some(EditorTab::AssetBrowser) => asset_browser_panel(
                            ui,
                            rect,
                            AssetBrowserPanelCtx {
                                panel: &mut *asset_browser,
                                icons,
                                has_keys: !carries_tab,
                            },
                        ),
                        Some(EditorTab::Profiler) => profiler_panel(ui, rect, profiler, icons),
                        Some(EditorTab::MeshEditor(key)) => match mesh_editors.get_mut(&key) {
                            Some(data) => mesh_editor_panel(
                                ui,
                                rect,
                                MeshEditorPanelCtx {
                                    data,
                                    texture: mesh_tex.get(&key).copied(),
                                    asset_browser: &mut *asset_browser,
                                    icons,
                                    focused: !carries_tab,
                                    float_thumbs: Some(thumbs),
                                },
                            ),
                            None => dock_crusty::missing_document_panel(ui, "Mesh", &key, None),
                        },
                        Some(EditorTab::GraphEditor(key)) => match graph_editors.get_mut(&key) {
                            Some(state) => graph_editor_panel(
                                ui,
                                GraphEditorPanelCtx {
                                    state,
                                    registry: if key.ends_with(".animgraph") {
                                        anim_graph_registry
                                    } else {
                                        graph_registry
                                    },
                                    keymap: graph_keymap,
                                    clipboard: graph_clipboard,
                                    resolver: &graph_resolver_docs,
                                    curves: &graph_curve_docs,
                                    subgraph_assets: &subgraph_assets,
                                    open_subgraph: &mut float_open_request,
                                    selection_outline: graph_sel_outline,
                                    wire_prefs: graph_prefs.wires,
                                    wire_style_request: &mut graph_style_request,
                                    zoom_min: graph_prefs.zoom_min,
                                    zoom_max: graph_prefs.zoom_max,
                                    // A float window is a dedicated surface;
                                    // keys only arrive when it's OS-focused, so
                                    // the panel owns keyboard editing here.
                                    focused: !carries_tab,
                                    handle_shortcuts: true,
                                    exec: graph_exec
                                        .iter()
                                        .find(|(k, _)| *k == key)
                                        .map(|(_, v)| v),
                                    exec_instances: graph_instances
                                        .get(&key)
                                        .map(Vec::as_slice)
                                        .unwrap_or(&[]),
                                    exec_clear: &mut graph_clear_trace,
                                    anim: anim_previews
                                        .iter()
                                        .find(|(k, _)| *k == key)
                                        .map(|(_, v)| v),
                                    anim_instances: anim_instances
                                        .get(&key)
                                        .map(Vec::as_slice)
                                        .unwrap_or(&[]),
                                    // A float window has no dock around it.
                                    vars_docked: false,
                                },
                            ),
                            None => dock_crusty::missing_document_panel(ui, "Graph", &key, None),
                        },
                        Some(EditorTab::CurveEditor(key)) => match curve_editors.get_mut(&key) {
                            Some(state) => {
                                if rust_engine::engine::editor::curve_editor_crusty::
                                    curve_editor_panel(
                                        ui,
                                        rect,
                                        rust_engine::engine::editor::curve_editor_crusty::
                                            CurveEditorPanelCtx {
                                                icons,
                                                assets: &mut *asset_browser,
                                                state,
                                                selection_outline: graph_sel_outline,
                                                // A float window is a dedicated
                                                // surface: keys only arrive when
                                                // it is OS-focused, so the panel
                                                // owns its keyboard here.
                                                focused: !carries_tab,
                                                handle_shortcuts: true,
                                            },
                                    )
                                    .save_requested
                                {
                                    float_curve_saves.push(key.clone());
                                }
                            }
                            None => dock_crusty::missing_document_panel(ui, "Curve", &key, None),
                        },
                        Some(EditorTab::BlendSpace(key)) => {
                            match blend_space_editors.get_mut(&key) {
                                Some(state) => {
                                    if rust_engine::engine::editor::blend_space_editor_crusty::
                                        blend_space_editor_panel(
                                            ui,
                                            rect,
                                            rust_engine::engine::editor::blend_space_editor_crusty::
                                                BlendSpaceEditorPanelCtx {
                                                    graphs: graph_editors,
                                                    state,
                                                    assets: &mut *asset_browser,
                                                    icons,
                                                    float_thumbs: Some(thumbs),
                                                    mesh_assets: &mesh_assets,
                                                    texture: mesh_tex.get(tab).copied(),
                                                    selection_outline: graph_sel_outline,
                                                    focused: !carries_tab,
                                                    handle_shortcuts: true,
                                                },
                                        )
                                        .save_requested
                                    {
                                        float_blend_space_saves.push(key.clone());
                                    }
                                }
                                None => dock_crusty::missing_document_panel(
                                    ui, "Blend Space", &key, None,
                                ),
                            }
                        }
                        Some(EditorTab::Table(key)) => match table_editors.get_mut(&key) {
                            Some(state) => {
                                let ctx = TableEditorPanelCtx {
                                    state,
                                    icons,
                                    assets: &mut *asset_browser,
                                    focused: !carries_tab,
                                    handle_shortcuts: true,
                                };
                                if table_editor_panel(ui, rect, ctx) {
                                    float_table_saves.push(key);
                                }
                            }
                            None => dock_crusty::missing_document_panel(ui, "Table", &key, None),
                        },
                        Some(EditorTab::Asset(kind, key)) => {
                            let about = asset_docs::AssetTab {
                                tab,
                                key: (kind, key),
                                assets: &mut *asset_browser,
                                inspector: &mut *inspector,
                                icons,
                                focused: !carries_tab,
                                float: Some(&mesh_tex),
                            };
                            asset_docs.show(ui, rect, about);
                        }
                        Some(EditorTab::Plugin(id)) => match plugin_set.panel_mut(&id) {
                            Some(entry) => entry.draw(
                                ui,
                                rect,
                                scene_view,
                                components,
                                &mut *world_resources,
                                play_mode,
                            ),
                            None => dock_crusty::missing_document_panel(
                                ui,
                                "Plugin panel",
                                &id,
                                Some("no enabled plugin registers this panel"),
                            ),
                        },
                        Some(EditorTab::GraphDetails) => {
                            use rust_engine::engine::editor::graph_dock_panels_crusty::{
                                graph_details_panel, GraphDetailsPanelCtx,
                            };
                            let focused = focused_graph_key
                                .as_deref()
                                .and_then(|k| graph_editors.get_mut(k).map(|s| (k, s)));
                            match focused {
                                Some((key, state)) => graph_details_panel(
                                    ui,
                                    rect,
                                    GraphDetailsPanelCtx {
                                        state,
                                        registry: if key.ends_with(".animgraph") {
                                            anim_graph_registry
                                        } else {
                                            graph_registry
                                        },
                                        resolver: &graph_resolver_docs,
                                        curves: &graph_curve_docs,
                                        mesh_assets: &mesh_assets,
                                        auto_mesh: anim_panel
                                            .get(key)
                                            .and_then(|p| p.mesh.as_deref()),
                                        anim: anim_previews
                                            .iter()
                                            .find(|(k, _)| k == key)
                                            .map(|(_, v)| v),
                                    },
                                ),
                                None => dock_crusty::placeholder_panel(ui, "No graph focused"),
                            }
                        }
                        Some(EditorTab::GraphVariables) => {
                            use rust_engine::engine::editor::graph_dock_panels_crusty::{
                                graph_variables_panel, GraphVariablesPanelCtx,
                            };
                            let focused = focused_graph_key
                                .as_deref()
                                .and_then(|k| graph_editors.get_mut(k).map(|s| (k, s)));
                            match focused {
                                Some((key, state)) => graph_variables_panel(
                                    ui,
                                    rect,
                                    GraphVariablesPanelCtx {
                                        state,
                                        registry: if key.ends_with(".animgraph") {
                                            anim_graph_registry
                                        } else {
                                            graph_registry
                                        },
                                    },
                                ),
                                None => dock_crusty::placeholder_panel(ui, "No graph focused"),
                            }
                        }
                        Some(EditorTab::AnimPreview) => anim_preview_body(
                            ui,
                            rect,
                            focused_graph_key.as_deref(),
                            graph_editors,
                            anim_panel,
                            &mesh_assets,
                            (mesh_tex.get(tab).copied(), icons),
                        ),
                        _ => dock_crusty::placeholder_panel(
                            ui,
                            "This panel is not yet ported to crusty-gui.",
                        ),
                    }
                },
            );
            if let Err(e) = res {
                eprintln!("crusty float window frame failed: {e}");
            }
            let context = fw.gui.context_mut();
            let key_state = keymap::HostKeyState {
                dragging_tab: carries_tab,
                ..key_state
            };
            let is_free = fw.is_drawn && keymap::help_key_free(context, &key_state, graph_keymap);
            let asks_help = graph_keymap.asks_help(context, is_free);
            shows_help |= inspector.after_help_key(asks_help);
            if let Some(req) = float_open_request {
                if req.path.ends_with(".blendspace") {
                    float_blend_space_opens.push(req.path);
                } else {
                    graph_open_requests.push(req);
                }
            }
        }

        // Open any subgraphs double-clicked in float windows, as main-dock
        // tabs. Uses the existing `graph_editors`/`graph_registry` bindings so
        // it doesn't re-borrow `editor.scene` fields already held.
        if let Some(style) = graph_style_request {
            editor.ui.settings.prefs.graph.wires.style = style;
        }
        // Also what the menu of a component opened.
        shows_help |= inspector.help.is_asked() && !was_asked;
        for req in graph_open_requests {
            let relative = req.path;
            if !graph_editors.contains_key(&relative) {
                let abs = std::path::Path::new("content").join(&relative);
                // The document's own library, exactly as the docked open
                // path picks it — an `.animgraph` authors against the
                // animation registry wherever it was opened from.
                let reg = if relative.ends_with(".animgraph") {
                    anim_graph_registry
                } else {
                    graph_registry
                };
                match rust_engine::engine::editor::graph_editor::GraphEditorState::open(
                    &abs, &relative, reg,
                ) {
                    Ok(mut state) => {
                        restore_graph_ui_state(&mut state, &relative);
                        graph_editors.insert(relative.clone(), state);
                    }
                    Err(e) => {
                        editor.console.messages.push(LogMessage::error(format!(
                            "Failed to open graph '{relative}': {e}"
                        )));
                        continue;
                    }
                }
            }
            if let Some(st) = graph_editors.get_mut(&relative) {
                if !req.back.is_empty() {
                    st.nav_back = req.back;
                }
            }
            editor
                .ui
                .crusty_dock
                .open_tab(EditorTab::GraphEditor(relative));
        }

        // Ticket 06, float-window path: same edit delivery as the docked one
        // — done here because the world is mutably reachable again.
        // Not undone: graphs that run.
        apply_anim_param_edits(
            core.game_world.hecs_mut(),
            graph_editors,
            &anim_previews,
            anim_panel,
        );
        {
            // Not undone: the same.
            let (world, resources) = core.game_world.world_and_resources_mut();
            drive_blend_space_previews(world, &*resources, &picked_bits, blend_space_editors);
        }

        // GS-4, float-window path: same delivery as the docked one — the bound
        // instance gets this tab's breakpoints, everyone else gets an empty
        // set — done here because the world is mutably reachable again.
        // Not undone: breakpoints of graphs that run.
        for tab in &graph_debug {
            rust_engine::engine::scripting::trace::arm_debug(
                core.game_world.hecs_mut(),
                &tab.path,
                tab.instance,
                &tab.armed,
                tab.request,
            );
        }

        // The help is in the main window, which can be behind this one.
        if shows_help {
            self.show_main_window();
        }

        self.take_panel_edits();

        // The destructured borrows above are done; blend spaces descended
        // into from a float `.animgraph` open as main-dock tabs now.
        for relative in float_blend_space_opens {
            self.open_blend_space_document(relative);
        }
        for key in float_curve_saves {
            self.save_document(SecondaryWindowKind::Curve, &key);
        }
        for key in float_blend_space_saves {
            self.save_document(SecondaryWindowKind::BlendSpace, &key);
        }
        self.after_table_panels(float_table_saves);
        self.save_by_key_in_floats();
        self.close_requested_floats();
    }

    /// Ctrl+S in a float window. The panels of graphs, curves and blend spaces have it
    /// themselves there.
    fn save_by_key_in_floats(&mut self) {
        use rust_engine::engine::editor::crusty_window::CrustyFloatWindow;
        use rust_engine::engine::editor::keymap::{Action, Chord, Context};
        use rust_engine::engine::gui::crusty::Modifiers;
        use SecondaryWindowKind as K;
        let keymap = &self.editor.services.keymap;
        let is_pressed = |float: &&CrustyFloatWindow| {
            let context = float.gui.context();
            let pressed = keymap.pressed(&context.input, Context::Global);
            let letter = |mods: Modifiers| !mods.intersects(Modifiers::CTRL | Modifiers::ALT);
            let is_save = |(chord, action): &(Chord, Action)| {
                *action == Action::SAVE && !(context.text_focused() && letter(chord.mods))
            };
            // One that was not drawn still has the keys of its last frame.
            let carries_tab = float.drag_out.is_some() || float.state.is_dragging_tab();
            float.is_drawn && !carries_tab && pressed.iter().any(is_save)
        };
        // The one that the panels beside a graph show.
        let graph = self.focused_graph_key().map(|key| format!("graph:{key}"));
        let target = |float: &CrustyFloatWindow| {
            let mut tabs = Vec::new();
            float.tree.collect_tabs(&mut tabs);
            let focused = float.state.focused_tab.as_ref();
            // Before any click it is the one that is there.
            let tab = focused.filter(|tab| tabs.contains(tab)).or(tabs.first())?;
            let kind = dock_crusty::parse_tab(tab).and_then(|tab| tab.to_window_kind());
            if let Some((K::Graph | K::Curve | K::BlendSpace, _)) = kind {
                return None;
            }
            let document = match dock_crusty::is_document_id(tab) {
                true => Some(&**tab),
                false => graph.as_deref(),
            };
            Some(self.save_target(dock_crusty::key_owner(Some(tab), document)))
        };
        let floats = self.crusty_floats.values().filter(is_pressed);
        let targets: Vec<_> = floats.filter_map(target).collect();
        for target in targets {
            self.after_typing(AfterTyping::Save(target));
        }
    }

    /// What Ctrl+S and the Save button write when `owner` has the keys.
    fn save_target(&self, owner: KeyOwner) -> SaveTarget {
        let document = match owner {
            KeyOwner::Document(id) => dock_crusty::parse_tab(&id),
            KeyOwner::Scene | KeyOwner::Assets => None,
        };
        match document.and_then(|tab| tab.to_window_kind()) {
            // The panel of a plugin has nothing that is saved.
            None | Some((SecondaryWindowKind::Plugin, _)) => {
                SaveTarget::Scene(self.editor.scene.registry.active_id)
            }
            Some((kind, key)) => SaveTarget::Document(kind, key),
        }
    }

    /// The Save button and its key.
    fn save_focused(&mut self) {
        let target = self.save_target(self.key_owner());
        self.after_typing(AfterTyping::Save(target));
    }

    fn save(&mut self, target: SaveTarget) {
        match target {
            SaveTarget::Document(kind, key) => self.save_document(kind, &key),
            SaveTarget::Scene(id) if id == self.editor.scene.registry.active_id => {
                self.save_active_scene();
            }
            // A click on another one was as quick as the key.
            SaveTarget::Scene(_) => {
                self.push_action_unavailable("Save Scene", "another scene is open now");
            }
            // The footer of the dialog shows an error.
            SaveTarget::ProjectSettings => {
                let _ = self.editor.ui.settings.save_project();
            }
        }
    }

    fn save_active_scene(&mut self) {
        if self.play_mode() != PlayMode::Edit {
            self.push_action_unavailable("Save Scene", "stop play mode first");
            return;
        }

        // Untitled scene: open the Save As dialog instead of saving silently.
        if self.editor.scene.current_scene_relative.is_empty() {
            self.open_save_as_dialog();
            return;
        }

        let relative = self.editor.scene.current_scene_relative.clone();
        let name = self.editor.scene.current_scene_name.clone();
        if let Err(error) = self.write_active_scene(relative.clone(), name) {
            self.report_save_failure(&relative, &error.to_string());
        }

        // Project settings ride along with Ctrl+S.
        if self.editor.ui.settings.project_dirty() {
            match self.editor.ui.settings.save_project() {
                Ok(()) => {
                    self.editor
                        .console
                        .messages
                        .push(LogMessage::info("Saved project settings".to_string()));
                }
                Err(e) => self.editor.console.messages.push(LogMessage::error(format!(
                    "Failed to save project settings: {e}"
                ))),
            }
        }
    }

    /// Handle a Relaunch Now click from the Plugin Manager (39.8 §5.6).
    ///
    /// Order matters: save first (through the atomic-write paths), then spawn
    /// the replacement, then ask the loop to exit. The child parks on our
    /// process handle until we are actually gone, so it never reads a config
    /// we are still holding.
    ///
    /// Returns `true` when the caller should exit the event loop.
    #[must_use]
    pub fn take_relaunch_request(&mut self) -> bool {
        if !std::mem::take(&mut self.editor.ui.settings.plugins.relaunch_requested) {
            return false;
        }

        // A relaunch is a process exit, so anything that would lose work or be
        // cut off refuses it outright. Project settings are saved below (they
        // are the thing being relaunched *for*); scenes are not — silently
        // auto-saving someone's edits is worse than refusing.
        //
        // The manifest edit stays pending, so the manager's banner is still
        // there once the user has dealt with the reason.
        let mut refusals: Vec<&str> = Vec::new();
        if self.play_mode() != PlayMode::Edit {
            // Exiting mid-play would drop the edit-world snapshot taken on
            // enter, i.e. every edit made before pressing Play.
            refusals.push("Stop play mode before relaunching");
        }
        let scene = &self.editor.scene;
        if scene.active_dirty || scene.is_dirty() || scene.registry.dormant.iter().any(|d| d.dirty)
        {
            refusals.push("Save scenes before relaunching");
        }
        if self.has_dirty_documents() {
            refusals.push("Save open assets before relaunching");
        }
        if matches!(
            self.editor.play.build_dialog.state,
            BuildState::Building | BuildState::Packing
        ) {
            refusals.push("Wait for the build to finish before relaunching");
        }
        if !refusals.is_empty() {
            for reason in refusals {
                self.editor
                    .console
                    .messages
                    .push(LogMessage::error(format!("Relaunch cancelled — {reason}")));
            }
            return false;
        }

        // Unsaved-changes check runs first, exactly like the normal close
        // path — a restart must not be a way to lose work.
        if self.editor.ui.settings.project_dirty() {
            if let Err(e) = self.editor.ui.settings.save_project() {
                self.editor.console.messages.push(LogMessage::error(format!(
                    "Relaunch cancelled — could not save project settings: {e}"
                )));
                return false;
            }
        }
        self.prepare_exit();

        match rust_engine::engine::editor::relaunch::spawn_replacement() {
            Ok(pid) => {
                println!("relaunching editor: child pid {pid}");
                true
            }
            Err(e) => {
                self.editor
                    .console
                    .messages
                    .push(LogMessage::error(format!("Relaunch failed: {e}")));
                false
            }
        }
    }

    /// Push saved project settings into live engine state: physics constants
    /// and input actions of all open scenes, and streaming budgets.
    /// Scene/build fields apply on next launch.
    fn apply_project_settings(&mut self) {
        let settings = &self.editor.ui.settings;
        let pc = settings.project_saved.clone();
        let input = settings.saved_input().clone();
        for world in self.open_worlds() {
            if let Some(physics) = world.resource_mut::<PhysicsWorld>() {
                pc.physics().apply(physics);
            }
            if let Some(subsystem) = world.resource_mut::<InputSubsystem>() {
                subsystem.set_action_set(input.clone());
            }
        }
        if let Some(window) = self.core.output.window() {
            window.set_title(&pc.name);
        }
        let cfg = &mut self.core.world_streamer.config;
        cfg.r_load = pc.stream_r_load;
        cfg.r_unload = pc.stream_r_unload;
        cfg.budget_ms = pc.stream_budget_ms;
        cfg.max_in_flight = pc.stream_max_in_flight;
        self.warn_of_missing_input();
    }

    /// Says which names the game asks for that the project's input does not have.
    fn warn_of_missing_input(&mut self) {
        let world = &self.core.game_world;
        let Some(input) = world.resource::<InputSubsystem>() else {
            return;
        };
        let online = self.editor.ui.settings.prefs.play.mode != NetPlayMode::Standalone;
        let wished = online.then(crate::net::wished_actions);
        for name in missing_names(world.hecs(), input, wished.into_iter().flatten()) {
            self.editor.console.messages.push(LogMessage::warning(format!(
                "The game asks for {name}, which Project Settings ▸ Input does not have, so no key does it"
            )));
        }
    }

    /// Runs `f` with a `StreamingCtx` assembled from engine parts. The
    /// `CollisionWorld` resource is temporarily removed (PhysicsWorld
    /// pattern) so it can be borrowed alongside the hecs world.
    fn with_streaming_ctx<R>(
        &mut self,
        f: impl FnOnce(&mut WorldStreamer, &mut StreamingCtx<'_>) -> R,
    ) -> R {
        let mut collision = self
            .core
            .game_world
            .resources_mut()
            .remove::<CollisionWorld>()
            .unwrap_or_default();
        let geometry = self.core.renderer.gpu.geometry.clone();
        let result = {
            let mut meshes = self.core.asset_manager.meshes.write();
            // Not undone: what streams in is no part of the scene.
            let mut ctx = StreamingCtx {
                world: self.core.game_world.hecs_mut(),
                meshes: &mut meshes,
                geometry: &geometry,
                collision: &mut collision,
            };
            f(&mut self.core.world_streamer, &mut ctx)
        };
        self.core.game_world.resources_mut().insert(collision);
        result
    }

    /// Per-frame world streaming around the camera.
    /// Inert for scenes without a world manifest.
    fn update_world_streaming(&mut self) {
        if !self.core.world_streamer.is_active() {
            return;
        }
        if let Some(heights) = self.editor.scene.roots.ground_mut().take_new() {
            self.core.world_streamer.set_heights(heights);
        }
        let paint = self.editor.scene.roots.paint_mut();
        if let Some((materials, sectors)) = paint.take_new() {
            if paint.is_painted() || self.core.world_streamer.has_paint() {
                self.core.world_streamer.set_paint(materials, sectors);
            }
        }
        // The eyedropper may be out, and has the ground of before. The new one comes below.
        if self.core.world_streamer.is_changing() {
            self.editor.viewport.pick_models.clear();
        }
        // Ejected, the collision stays under the player, wherever the editor flies.
        let game = self.editor.play.ejected.then(|| self.game_camera());
        let center = match game.flatten() {
            Some((_, place)) => place.w_axis.truncate(),
            None => self.editor.viewport.camera.position(),
        };
        let views = crate::render_loop::streaming_views(
            self.core.game_world.hecs(),
            &self.editor.viewport.camera.view(),
            self.editor.viewport.size.1 as f32,
            &Default::default(),
        );
        let output =
            self.with_streaming_ctx(|streamer, ctx| streamer.update_streaming(center, &views, ctx));
        if self.play_mode() != PlayMode::Edit {
            if let Some(physics) = self.core.game_world.resource_mut::<PhysicsWorld>() {
                self.core.world_streamer.lay_ground(physics);
            }
        }
        if let Some(event) = output.zone_changed {
            self.editor.console.messages.push(LogMessage::info(format!(
                "Zone changed: {:?} -> {:?}",
                event.previous, event.current
            )));
            self.core.game_world.send_event(event);
        }
    }

    /// Tears down all streamed content. Must run before scene swaps, tab
    /// parking, and play-mode snapshot restore (those clear/replace the hecs
    /// world, which would leak mesh refcounts and dangle entity ids).
    fn flush_streaming(&mut self) {
        if !self.core.world_streamer.is_active() {
            return;
        }
        self.with_streaming_ctx(|streamer, ctx| streamer.flush(ctx));
    }

    /// Cooks the collision of a scene that was just opened, if it changed since the last
    /// time, and loads it. A headless run waits for it.
    fn open_collision(&mut self, scene: &str) {
        let has_name = collision_dir_rel(scene).is_some();
        let headless = self.core.output.is_headless();
        let streams = world_manifest_rel(scene).is_some_and(|path| asset_source::exists(&path));
        if !has_name || (streams && !headless) {
            // What it draws does not have to wait.
            self.init_streaming_for_scene(scene);
        }
        if has_name {
            self.start_job(Job::Cook {
                scene: scene.to_string(),
                asked: false,
            });
        }
        if headless {
            self.finish_cooks();
        }
    }

    /// That a scene has no ground is only right if it has no world.
    fn warn_of_unread_world(&mut self, scene_relative: &str, report: &WorldLoadReport) {
        let unread = report.disabled.as_ref();
        if let Some(reason) = unread.filter(|_| has_world(scene_relative)) {
            let text = format!("The world of {scene_relative} could not be loaded: {reason}");
            self.editor.services.toasts.error(text.clone());
            self.editor.console.messages.push(LogMessage::error(text));
        }
    }

    /// Reads the world of the scene in front, which takes over its heights.
    fn load_streamed_world(&mut self, scene_relative: &str) -> WorldLoadReport {
        self.end_stroke();
        let report = self.core.world_streamer.load_for_scene(scene_relative);
        self.warn_of_unread_world(scene_relative, &report);
        if let Some(world) = self.core.world_streamer.world() {
            let (heights, sectors) = (world.ground.heights().clone(), &world.manifest.sectors);
            let paint = paint_list_of(world);
            self.ground_was_read(&heights, &sectors.clone(), paint);
            if let Some(collision) = self.core.game_world.resource_mut::<CollisionWorld>() {
                collision.begin_streaming(scene_relative);
            }
        }
        report
    }

    /// The files of the ground of the scene in front have these heights and this list of paint.
    /// What is not saved stays.
    fn ground_was_read(
        &mut self,
        heights: &Terrain,
        sectors: &[SectorEntry],
        paint: Result<Option<PaintList>, String>,
    ) {
        let list = paint.as_ref().map(Option::as_ref).map_err(String::clone);
        let roots = &self.editor.scene.roots;
        let has_other_paint = list
            .as_ref()
            .is_ok_and(|it| roots.paint().is_other_than(*it));
        if roots.ground().is_other_than(heights) || has_other_paint {
            // A stroke would take what another program did for its own.
            self.end_stroke();
        }
        let scene = &mut self.editor.scene;
        let mut told = scene.roots.ground_mut().loaded(heights, sectors);
        let (paint, path) = (scene.roots.paint_mut(), &scene.current_scene_relative);
        told.extend(paint.loaded(path, list, heights, sectors));
        self.tell_of_ground(told);
    }

    fn tell_of_ground<'a>(&mut self, told: impl IntoIterator<Item = &'a str>) {
        let scene = &self.editor.scene.current_scene_relative;
        for what in told {
            let text = format!("The ground of {scene} {what}");
            self.editor.services.toasts.warning(text.clone());
            self.editor.console.messages.push(LogMessage::warning(text));
        }
    }

    /// Whether the ground of the scene in front can be changed now, or why not.
    fn can_sculpt(&self) -> Result<(), &'static str> {
        if self.play_mode() != PlayMode::Edit {
            return Err("stop the game first");
        }
        if self.core.offset != glam::Vec2::ZERO {
            return Err("--offset has moved the scene");
        }
        let heights = self.editor.scene.roots.ground().heights();
        let has_ground = heights.sectors().next().is_some();
        has_ground.then_some(()).ok_or("this scene has no ground")
    }

    /// The Landscape mode is on while the world is selected, whose tools the inspector shows.
    fn keep_sculpting_to_its_world(&mut self) {
        let can_sculpt = self.can_sculpt().is_ok();
        let (mode, selection) = (
            &mut self.editor.viewport.sculpt,
            &mut self.editor.scene.selection,
        );
        if mode.take_new() && can_sculpt {
            selection.select_world();
        }
        if mode.is_on() && !(can_sculpt && selection.world_selected()) {
            mode.turn_off();
        }
        if !mode.is_on() {
            self.end_stroke();
        }
    }

    /// What the mouse did with the brush in this frame.
    fn sculpt(&mut self, input: Option<BrushInput>) {
        // A press can be on its way still when the window loses the mouse, and its release goes
        // to another one.
        let Some(input) = input.filter(|_| !self.editor.viewport.is_away) else {
            self.end_stroke();
            return;
        };
        if let Some(work) = input.begins {
            self.interrupt_edit();
            if let Err(reason) = self.begin_stroke(work) {
                return self.tell_of_no_stroke(work, &reason);
            }
            self.editor.viewport.held_still = 0.0;
        }
        if let Err(reason) = self.go_on_with_stroke(&input) {
            let text = format!("Paint Ground: {reason}");
            self.editor.services.toasts.warning(text);
        }
        if input.ends {
            self.end_stroke();
        }
    }

    fn begin_stroke(&mut self, work: Work) -> Result<(), String> {
        match work {
            Work::Sculpt(sculpt) => {
                self.look_for_the_same_ground();
                let ground = self.editor.scene.roots.ground_mut();
                ground.check_free()?;
                ground.begin_stroke(sculpt);
            }
            Work::Paint(painting) => {
                let paint = self.editor.scene.roots.paint_mut();
                paint.check()?;
                paint.begin_stroke(painting);
            }
        }
        Ok(())
    }

    fn tell_of_no_stroke(&mut self, work: Work, reason: &str) {
        let what = match work {
            Work::Sculpt(_) => "Sculpt",
            Work::Paint(_) => "Paint",
        };
        let text = format!("{what} Ground: {reason}");
        self.editor.services.toasts.warning(text);
    }

    /// An error is why paint cannot be put there. The stroke is over then.
    fn go_on_with_stroke(&mut self, input: &BrushInput) -> Result<(), String> {
        let still = &mut self.editor.viewport.held_still;
        *still += self.core.game_loop.delta();
        let roots = &mut self.editor.scene.roots;
        for place in &input.places {
            // Only one of the two has a stroke.
            let sculpts = roots.ground_mut().move_stroke(*place);
            if roots.paint_mut().move_stroke(*place)? || sculpts {
                *still = 0.0;
            }
        }
        // A click is one, however long its frame took.
        while !input.ends && *still >= AGAIN_AFTER {
            *still -= AGAIN_AFTER;
            roots.ground_mut().press_again();
            roots.paint_mut().press_again()?;
        }
        Ok(())
    }

    fn has_stroke(&self) -> bool {
        let roots = &self.editor.scene.roots;
        roots.ground().is_sculpting() || roots.paint().painting().is_some()
    }

    /// The ground is as before it.
    fn cancel_stroke(&mut self) {
        let roots = &mut self.editor.scene.roots;
        roots.ground_mut().cancel_stroke();
        roots.paint_mut().cancel_stroke();
    }

    /// What somebody did in the list of the materials that the ground is painted with.
    fn change_ground_materials(&mut self) {
        let asked = self.editor.viewport.sculpt.asked.take();
        if !matches!(asked, None | Some(MaterialRequest::Resize { .. })) {
            // A size that was typed before it is a step of its own.
            self.end_resize();
        }
        let refused = match asked {
            Some(MaterialRequest::Resize { layer, metres }) => {
                self.editor.scene.roots.paint_mut().resize(layer, metres);
                None
            }
            Some(MaterialRequest::Use { layer, material }) => {
                let paint = self.editor.scene.roots.paint();
                match paint.with_material(layer, &material) {
                    Ok(command) => {
                        self.run_command(command);
                        None
                    }
                    Err(reason) => Some(reason),
                }
            }
            Some(MaterialRequest::Remove { layer }) => {
                let paint = self.editor.scene.roots.paint();
                match paint.without_material(layer) {
                    Ok(command) => {
                        if self.try_command(command) {
                            self.editor.viewport.sculpt.was_removed(layer);
                        }
                        None
                    }
                    Err(reason) => Some(reason),
                }
            }
            // One step of the history for all of a drag.
            None if !self.crusty_gui.pointer_is_down() => {
                self.end_resize();
                None
            }
            None => None,
        };
        if let Some(reason) = refused {
            let text = format!("Ground Material: {reason}");
            self.editor.services.toasts.warning(text);
        }
    }

    fn look_for_the_same_ground(&mut self) {
        let other = self.scene_with_the_same_ground();
        self.editor.scene.roots.ground_mut().set_taken_by(other);
    }

    /// Another open scene that has unsaved ground in the files of this one.
    fn scene_with_the_same_ground(&self) -> Option<String> {
        let content_key = asset_source::content_key;
        let own = &self.core.world_streamer.world()?.manifest.sectors;
        let own: std::collections::HashSet<_> =
            own.iter().map(|it| content_key(&it.heights)).collect();
        let mut others = self.editor.scene.registry.dormant.iter();
        let other = others.find(|other| {
            other.roots.ground().is_unsaved()
                && read_manifest(&other.relative_path).is_ok_and(|it| {
                    let mut files = it.sectors.iter().map(|it| content_key(&it.heights));
                    files.any(|file| own.contains(&file))
                })
        })?;
        Some(other.display_name.clone())
    }

    /// Makes a step of the history of a stroke of the brush that still goes on.
    fn end_stroke(&mut self) {
        if let Some(command) = self.editor.scene.roots.ground_mut().end_stroke() {
            self.run_command(command);
        }
        if let Some(command) = self.editor.scene.roots.paint_mut().end_stroke() {
            self.run_command(command);
        }
    }

    /// The same of the size of a ground material that somebody still drags.
    fn end_resize(&mut self) {
        if let Some(command) = self.editor.scene.roots.paint_mut().end_resize() {
            self.run_command(command);
        }
    }

    /// Sets up world streaming for a newly active scene, falling back to the
    /// monolithic collision load for manifest-less scenes.
    fn init_streaming_for_scene(&mut self, scene_relative: &str) {
        let report = self.load_streamed_world(scene_relative);
        for warning in &report.warnings {
            self.editor.console.messages.push(
                LogMessage::warning(format!("Streaming: {warning}")).with_source(scene_relative),
            );
        }
        if let Some(reason) = &report.disabled {
            // Most scenes have no streamed world, and that is nothing to tell.
            if !reason.starts_with("no world manifest") {
                let message = format!("The world is not streamed: {reason}");
                let message = LogMessage::info(message).with_source(scene_relative);
                self.editor.console.messages.push(message);
            }
            self.reload_collision_world(scene_relative);
            return;
        }
        let world = self.core.world_streamer.world().expect("just loaded");
        self.editor.console.messages.push(
            LogMessage::info(format!(
                "Streaming “{}” ({}, {})",
                world.name,
                counted(world.manifest.cells.len(), "cell"),
                counted(world.cooked_chunks.len(), "collision part")
            ))
            .with_source(scene_relative),
        );
    }

    /// Reload the `CollisionWorld` of an open scene from its cooked chunks,
    /// reporting the outcome to the editor console. The scene may be behind
    /// another tab; one that streams loads its own when it comes to the front.
    fn reload_collision_world(&mut self, scene_relative: &str) {
        use rust_engine::engine::world::streamer::load_world;
        let scene = &mut self.editor.scene;
        let world = if scene.current_scene_relative == scene_relative {
            &mut self.core.game_world
        } else {
            let mut parked = scene.registry.dormant.iter_mut();
            match parked.find(|parked| parked.relative_path == scene_relative) {
                Some(_) if load_world(scene_relative).0.is_some() => return,
                Some(parked) => &mut parked.world,
                None => return,
            }
        };
        let Some(collision) = world.resource_mut::<CollisionWorld>() else {
            return;
        };
        let report = collision.load_for_scene(scene_relative);
        if let Some(reason) = &report.disabled {
            self.editor.console.messages.push(
                LogMessage::warning(format!("Collision: {reason}")).with_source(scene_relative),
            );
        } else {
            let parts = counted(report.loaded, "part");
            let skipped = match report.skipped {
                0 => String::new(),
                n => format!(", {n} skipped"),
            };
            self.editor.console.messages.push(
                LogMessage::info(format!(
                    "Collision loaded ({parts}{skipped}, {:.1} ms)",
                    report.elapsed_ms
                ))
                .with_source(scene_relative),
            );
        }
        for warning in &report.warnings {
            self.editor.console.messages.push(
                LogMessage::warning(format!("Collision: {warning}")).with_source(scene_relative),
            );
        }
    }

    /// The active scene has a file, and no edits the file does not have.
    fn scene_is_as_saved(&self) -> bool {
        let scene = &self.editor.scene;
        !scene.current_scene_relative.is_empty()
            && !scene.active_dirty
            && !scene.is_dirty()
            && asset_source::exists(&scene.current_scene_relative)
    }

    /// Whether the active scene's collision is cooked from its file, for the
    /// Inspector with nothing selected.
    ///
    /// The answer is kept in a [`CookStatusCache`] while the Inspector shows
    /// it; an edit or a selection drops it.
    fn cooked_collision(&mut self) -> CookedCollision {
        // On a large world the check takes 60 ms, after each undo that leads to what is saved.
        let selection = &self.editor.scene.selection;
        let is_shown = selection.is_empty() && !selection.world_selected() && !self.in_prefab();
        if !is_shown || !self.scene_is_as_saved() {
            self.editor.scene.cooked_collision.invalidate();
            return CookedCollision::Unsaved;
        }
        let file = &self.editor.scene.current_scene_relative;
        if self.editor.background.is_cooking(file) {
            return CookedCollision::Cooking;
        }
        let building = matches!(
            self.editor.play.build_dialog.state,
            BuildState::Building | BuildState::Packing
        );
        let (scene, work) = (&mut self.editor.scene, &self.editor.background);
        let file = &scene.current_scene_relative;
        scene
            .cooked_collision
            .get_or_check(file, building, || work.has_cooked(file))
    }

    /// Cook the active scene's static collision, because somebody asked for it.
    fn cook_scene_collision(&mut self) {
        if self.play_mode() != PlayMode::Edit {
            self.editor.console.messages.push(LogMessage::warning(
                "Build Collision: exit play mode first".to_string(),
            ));
            return;
        }
        if self.refused_in_prefab("Build Collision") {
            return;
        }
        // The cook is filed under the hash of the scene's file, so it has to be
        // of what the file holds.
        if !self.scene_is_as_saved() {
            self.editor.console.messages.push(LogMessage::warning(
                "Build Collision: save the scene, which also cooks it".to_string(),
            ));
            return;
        }

        // From the file and not from this world: another program may have
        // changed the file since it was opened.
        let scene = self.editor.scene.current_scene_relative.clone();
        self.editor.scene.cooked_collision.invalidate();
        self.start_job(Job::Cook { scene, asked: true });
    }

    /// After another layout: a panel that is in a window of its own stays there
    /// and is not docked as well.
    #[cfg(feature = "editor")]
    fn layout_changed(&mut self) {
        let mut floating = Vec::new();
        for window in self.crusty_floats.values() {
            window.tree.collect_tabs(&mut floating);
        }
        for tab in floating {
            self.editor.ui.crusty_dock.close_tab(&tab);
        }
        self.write_layout();
    }

    /// Bring the Details panel of graphs to the front, or open it. One in a window of its
    /// own is there already.
    #[cfg(feature = "editor")]
    fn show_graph_details(&mut self) {
        let tab = EditorTab::GraphDetails;
        let id = dock_crusty::tab_id(&tab);
        let mut windows = self.crusty_floats.values();
        let dock = &mut self.editor.ui.crusty_dock;
        if !dock.is_tab_showing(&tab) && !windows.any(|it| it.tree.contains_tab(&id)) {
            dock.open_tab(tab);
        }
    }

    /// Write the layout file, so that a choice in the layout menu is there
    /// after a crash too.
    #[cfg(feature = "editor")]
    fn write_layout(&mut self) {
        if let Err(error) = self.editor.ui.crusty_dock.save_to_default() {
            let text = format!("The layout was not saved: {error}");
            self.editor.console.messages.push(LogMessage::error(text));
        }
    }

    fn open_save_as_dialog(&mut self) {
        if self.play_mode() != PlayMode::Edit {
            self.push_action_unavailable("Save Scene As", "stop play mode first");
        } else if has_world(&self.editor.scene.current_scene_relative) {
            // Its ground and its cells are listed for the path that it has.
            self.push_action_unavailable("Save Scene As", "a streamed world stays in its file");
        } else if !self.refused_in_prefab("Save Scene As")
            && self.editor.scene.save_as_dialog.is_none()
        {
            let scene = &mut self.editor.scene;
            let dormant = scene.registry.dormant.iter();
            let open = dormant.map(|it| it.relative_path.clone()).collect();
            let dialog =
                SaveAsDialog::new(&scene.current_scene_name, &scene.current_scene_relative);
            scene.save_as_dialog = Some(dialog.with_open_elsewhere(open));
        }
    }

    /// Makes a step of the history of a drag or a text field that is still going on, as
    /// something else happens to the scene now. Whoever holds the mouse or types does not
    /// go on with it.
    fn interrupt_edit(&mut self) {
        self.editor.viewport.gizmo_handler.cancel_drag();
        self.end_stroke();
        self.end_resize();
        self.editor.scene.inspector_panel.forget_input();
        self.panel_edits().for_each(Edits::let_go);
        self.commit_edit();
    }

    fn commit_edit(&mut self) {
        self.editor.scene.command_history.finish();
        self.editor.play.edits.finish();
        self.tell_edits();
    }

    /// Ends the edit that nobody goes on with. Once in each frame, after all windows.
    pub fn end_edits(&mut self) {
        // Each has to be asked, also after one that is.
        let held = self
            .panel_edits()
            .filter_map(|edits| edits.take_held().then_some(()));
        let is_held = held.count() > 0;
        let gizmo = &mut self.editor.viewport.gizmo_handler;
        // Each drag is an edit of its own, whatever goes on in the panel.
        if gizmo.take_released() || !(is_held || gizmo.is_dragging()) {
            self.commit_edit();
        }
    }

    /// Does `next`, but first what somebody types in any window goes where it belongs. The
    /// field takes it when its window is drawn the next time.
    fn after_typing(&mut self, next: AfterTyping) {
        self.crusty_floats
            .values_mut()
            .for_each(|float| float.gui.leave_text());
        match next {
            // The window itself was asked, after all that was typed.
            AfterTyping::Exit => self.crusty_gui.leave_text(),
            // A click that came after the key is for another field.
            _ => self.crusty_gui.context_mut().leave_text_first(),
        }
        // With the main window minimized, none is drawn.
        if let Some(window) = self.core.output.window() {
            let size = window.inner_size();
            if self.is_leaving_text() && (size.width == 0 || size.height == 0) {
                window.set_minimized(false);
            }
        }
        self.after_typing.push(next);
        self.go_on_after_typing();
    }

    /// Whether a window is still to be drawn before what was typed there is taken.
    fn is_leaving_text(&self) -> bool {
        self.floats_leave_text() || self.crusty_gui.is_leaving_text()
    }

    fn floats_leave_text(&self) -> bool {
        let mut floats = self.crusty_floats.values();
        floats.any(|float| float.gui.is_leaving_text())
    }

    /// Call this between two frames. The float windows that the user has left take what was
    /// typed there, before a click in the main window selects something else. Then what
    /// waited for that is done.
    pub fn settle_typing(&mut self) {
        let dialog = self.editor.scene.save_as_dialog.as_ref();
        let saves_as = dialog.is_some_and(|dialog| dialog.commit.is_some());
        let new_prefab = self.editor.scene.new_prefab.as_ref();
        let makes_prefab = new_prefab.is_some_and(|dialog| dialog.commit);
        if saves_as || makes_prefab {
            // The main window has the dialog.
            let floats = self.crusty_floats.values_mut();
            floats.for_each(|float| float.gui.leave_text());
        }
        // A frame for each click that one of them has yet to draw. Nobody makes so many
        // between two frames: this only ends it if one cannot draw.
        const MOST_FRAMES: usize = 1000;
        for _ in 0..MOST_FRAMES {
            if !self.floats_leave_text() || self.wants_exit() {
                break;
            }
            self.draw_floats();
        }
        if self.wants_exit() {
            return;
        }
        if saves_as {
            self.poll_save_as_dialog();
        }
        if makes_prefab {
            self.poll_new_prefab();
        }
        self.go_on_after_typing();
    }

    /// Does what waited, if all windows were drawn since.
    fn go_on_after_typing(&mut self) {
        if self.is_leaving_text() {
            return;
        }
        for next in std::mem::take(&mut self.after_typing) {
            // Nothing comes after the last answer.
            if self.wants_exit() {
                return;
            }
            match next {
                AfterTyping::SaveAndClose(target) => self.save_and_close(target),
                AfterTyping::Save(target) => self.save(target),
                AfterTyping::Exit => self.exit_if_saved(),
                AfterTyping::ToggleBottomPanel => {
                    self.editor.ui.crusty_dock.toggle_bottom_panel();
                }
                AfterTyping::ToggleFullSize => {
                    let document = self.focused_document.as_deref();
                    self.editor.ui.crusty_dock.toggle_full_size(document);
                }
                AfterTyping::CloseTab(tab) => match dock_crusty::parse_tab(&tab) {
                    Some(EditorTab::Viewport(id)) => self.request_close_scene(id),
                    _ => self.request_close_document(&tab),
                },
            }
        }
    }

    fn save_all(&mut self) {
        self.after_typing(AfterTyping::SaveAndClose(CloseTarget::Nothing));
    }

    /// Ctrl+S: what the user works in, or the settings behind a dialog. The other dialogs
    /// have nothing to save, and go on.
    fn save_by_key(&mut self) {
        if !self.dialog_has_keys() {
            self.save_focused();
        } else if self.editor.ui.settings.project_open {
            self.after_typing(AfterTyping::Save(SaveTarget::ProjectSettings));
        }
    }

    /// Says in the console what edits did that ended.
    fn tell_edits(&mut self) {
        let ended = self.editor.scene.command_history.take_ended();
        let in_game = self.editor.play.edits.take_ended();
        let ended = ended.into_iter().chain(in_game);
        let messages = &mut self.editor.console.messages;
        messages.extend(ended.map(LogMessage::info));
    }

    /// Write the active scene to `relative`, which becomes its file, and
    /// mark it saved.
    fn write_active_scene(
        &mut self,
        relative: String,
        name: String,
    ) -> Result<(), Box<dyn std::error::Error>> {
        // While the game runs, the world is the game's and not the scene.
        if self.play_mode() != PlayMode::Edit || self.editor.play.snapshot.is_some() {
            return Err("the scene is in play mode".into());
        }
        self.interrupt_edit();
        if is_prefab(&relative) {
            return self.write_active_prefab(&relative);
        }
        if self.core.offset != glam::Vec2::ZERO {
            return Err("--offset has moved the scene".into());
        }
        let has_ground = self.editor.scene.roots.ground().heights().sectors().next();
        if has_ground.is_some() && relative != self.editor.scene.current_scene_relative {
            return Err("a streamed world stays in its file".into());
        }
        let written = self.write_scene_files(&relative, &name)?;
        self.editor.scene.current_scene_relative = relative.clone();
        self.editor.scene.current_scene_name = name;
        self.editor.scene.active_dirty = false;
        self.editor.scene.command_history.mark_saved();
        let browser = &mut self.editor.scene.asset_browser;
        let is_known = browser
            .registry
            .get_by_path(std::path::Path::new(&relative));
        if is_known.is_none() {
            browser.request_rescan();
        }
        self.editor
            .console
            .messages
            .push(LogMessage::info(format!("Saved scene: {relative}")));
        let name = &self.editor.scene.current_scene_name;
        remember_scene(
            &mut self.editor.ui.settings.prefs.recent_scenes,
            &relative,
            name,
        );
        self.editor.scene.pictures.saved(&relative);
        self.editor.scene.cooked_collision.invalidate();
        match &written {
            // The cook puts the files in their places, and the scene may not be in its own yet.
            Written::Later => self.start_job(Job::Cook {
                scene: relative,
                asked: true,
            }),
            _ if self.editor.background.has_cooked(&relative) => {}
            _ => self.cook_scene_collision(),
        }
        match written {
            Written::WithoutGround(why) => {
                Err(format!("The entities are saved, but not the ground: {why}").into())
            }
            _ => Ok(()),
        }
    }

    /// The files of the ground that is not saved, laid over what is on disk now. Those of the
    /// paint are among them.
    fn ground_to_save(
        &mut self,
        scene_relative: &str,
    ) -> Result<(Vec<(String, Vec<u8>)>, Option<PaintSave>), String> {
        let manifest = read_manifest(scene_relative)?;
        let sectors = &manifest.sectors;
        let roots = &mut self.editor.scene.roots;
        let edits = roots.ground_mut();
        let mut told = edits.read_again(sectors, asset_source::read_bytes)?;
        let mut files = edits.files_to_save(sectors)?;
        let heights = edits.heights().clone();
        let paint = roots.paint_mut();
        let mut save = None;
        if paint.is_unsaved() {
            let name = scene_name(scene_relative).ok_or("the scene has no name")?;
            let list = read_list(&name, &manifest)?;
            // The first list is drawn in place of the materials that all sectors have now.
            let ground = match list {
                Some(_) => heights,
                None => {
                    let read = |path: &str| {
                        let bytes = asset_source::read_bytes(path);
                        bytes.map_err(|e| format!("{path}: {e}"))
                    };
                    let (ground, missing) = Terrain::read(sectors, read);
                    match missing.into_iter().next() {
                        Some(why) => return Err(why),
                        None => ground,
                    }
                }
            };
            told.extend(paint.read_again(Ok(list.as_ref()), &ground, sectors)?);
            save = paint.files_to_save(sectors)?;
        }
        if let (Some(save), Some(sector)) = (&mut save, sectors.first()) {
            files.append(&mut save.files);
            let mark = (mark_beside(&sector.heights), Vec::new());
            if !files.contains(&mark) {
                files.push(mark);
            }
        }
        self.tell_of_ground(told);
        Ok((files, save))
    }

    /// The scene, and with it the sectors of its world that are not as in their files.
    fn write_scene_files(
        &mut self,
        relative: &str,
        name: &str,
    ) -> Result<Written, Box<dyn std::error::Error>> {
        let (mut ground, mut paint, mut without) = (Vec::new(), None, None);
        let mut saving = None;
        let is_ground_unsaved = self.editor.scene.roots.has_unsaved_ground();
        if is_ground_unsaved {
            let content = asset_source::content_root_path();
            // From here on no other editor and no cook saves, and what one saved before is seen.
            saving = Some(Saving::start(&content.ok_or("a package is not written")?)?);
            match self.ground_to_save(relative) {
                Ok(files) => (ground, paint) = files,
                Err(error) => without = Some(error),
            }
        }
        let scene = &self.editor.scene;
        let (order, editor) = (scene.roots.order(), scene.roots.editor());
        let world = self.core.game_world.hecs();
        let path = asset_source::resolve(relative);
        // If it has them, somebody else may have changed them there since.
        let has_ground =
            is_ground_unsaved || scene.roots.ground().heights().sectors().next().is_some();
        let has_objects = has_ground && scene.command_history.has_saved_objects() && path.exists();
        let saving = saving.filter(|_| !ground.is_empty());
        let saved = if let Some(mut saving) = saving {
            if !has_objects {
                let text = scene_text(&scene.components, world, name, order, editor);
                let relative = asset_source::with_slashes(relative.as_ref());
                ground.push((relative, text.into_bytes()));
            }
            let saved = saving.save(&ground)?;
            let roots = &mut self.editor.scene.roots;
            roots.ground_mut().mark_saved();
            if let Some(paint) = paint {
                roots.paint_mut().mark_saved(&paint);
                // Until all files are in their places, the list from before may still name them.
                let gone = paint
                    .gone
                    .iter()
                    .filter(|_| matches!(saved, Saved::InPlace));
                for gone in gone {
                    // Nothing reads it any more, so it does no harm if it stays.
                    let _ = std::fs::remove_file(asset_source::resolve(gone));
                }
            }
            saved
        } else {
            // Or a save that was cut short would come over this one.
            let _saves = asset_source::finish_saves()?;
            if !has_objects {
                let path = path.to_string_lossy();
                save_scene(&scene.components, world, &path, name, order, editor)?;
            }
            Saved::InPlace
        };
        println!("Scene saved to {}", path.display());
        if let Saved::Later(error) = saved {
            let text = format!(
                "The save is kept, but not all files are in their places yet. They get there when \
                 the scene is opened again: {error}"
            );
            self.editor.services.toasts.warning(text.clone());
            self.editor.console.messages.push(LogMessage::warning(text));
            return Ok(Written::Later);
        }
        Ok(without.map_or(Written::All, Written::WithoutGround))
    }

    fn write_active_prefab(&mut self, relative: &str) -> Result<(), Box<dyn std::error::Error>> {
        let scene = &mut self.editor.scene;
        let world = self.core.game_world.hecs();
        let (roots, editor) = (scene.roots.order(), scene.roots.editor());
        save_prefab(
            &scene.components,
            world,
            &scene.files,
            relative,
            roots,
            editor,
        )?;
        println!("Prefab saved to {relative}");
        scene.active_dirty = false;
        scene.command_history.mark_saved();
        let text = format!("Saved prefab: {relative}");
        self.editor.console.messages.push(LogMessage::info(text));
        self.update_instances();
        self.end_applied(self.editor.scene.registry.active_id);
        Ok(())
    }

    /// Import files dropped from the OS file manager into the current asset browser folder.
    fn import_dropped_files(&mut self, files: Vec<std::path::PathBuf>) {
        self.import_files(files, None);
    }

    /// `name`: what the copy of the one file is called, if the user chose that.
    fn import_files(&mut self, files: Vec<std::path::PathBuf>, name: Option<&str>) {
        // Split files into model files (go through import dialog) and other files (direct copy)
        let mut model_files = Vec::new();
        let mut other_files = Vec::new();

        for file in files {
            if import::is_source(&file.to_string_lossy()) && file.is_file() {
                model_files.push(file);
            } else {
                other_files.push(file);
            }
        }

        // Model files → open import dialog with settings
        if !model_files.is_empty() {
            let target_folder = self.editor.scene.asset_browser.current_folder.clone();
            self.editor.scene.import_dialog =
                Some(ImportDialogState::new(model_files, target_folder));
        }

        // Non-model files → import directly (existing behavior)
        if other_files.is_empty() {
            return;
        }

        let assets_root = self
            .editor
            .scene
            .asset_browser
            .registry
            .root_path()
            .to_path_buf();

        let relative_folder = self.editor.scene.asset_browser.current_folder.clone();
        let target_dir = assets_root.join(&relative_folder);

        if let Err(e) = std::fs::create_dir_all(&target_dir) {
            self.editor.console.messages.push(LogMessage::error(format!(
                "Cannot create target directory: {}",
                e
            )));
            return;
        }

        use rust_engine::engine::editor::asset_browser::{copy_destination, COPY_EXTENSIONS};

        let files = other_files;

        let mut imported_count = 0;
        let mut skipped_count = 0;

        for source_path in &files {
            // Validate that the file exists and is a file (not directory)
            if !source_path.is_file() {
                self.editor
                    .console
                    .messages
                    .push(LogMessage::warning(format!(
                        "Skipped '{}': not a file",
                        source_path.display()
                    )));
                skipped_count += 1;
                continue;
            }

            // Check file extension against supported types
            let ext = source_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();

            if !COPY_EXTENSIONS.contains(&ext.as_str()) {
                self.editor
                    .console
                    .messages
                    .push(LogMessage::warning(format!(
                        "Skipped '{}': unsupported file type (.{})",
                        source_path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default(),
                        ext
                    )));
                skipped_count += 1;
                continue;
            }

            let file_name = match source_path.file_name() {
                Some(name) => name.to_owned(),
                None => {
                    skipped_count += 1;
                    continue;
                }
            };

            let named = name.map(|name| target_dir.join(name));
            let named = named.filter(|path| !path.exists());
            let Some(dest_path) = named.or_else(|| copy_destination(source_path, &target_dir))
            else {
                self.editor.console.messages.push(LogMessage::error(format!(
                    "Cannot import '{}': too many duplicates",
                    file_name.to_string_lossy()
                )));
                skipped_count += 1;
                continue;
            };

            // A file can appear between choosing a free name and writing it.
            let copy = || -> std::io::Result<u64> {
                let mut source = std::fs::File::open(source_path)?;
                let mut dest = std::fs::File::create_new(&dest_path)?;
                std::io::copy(&mut source, &mut dest).inspect_err(|_| {
                    drop(dest);
                    let _ = std::fs::remove_file(&dest_path);
                })
            };
            match copy() {
                Ok(bytes) => {
                    let display_name = dest_path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let size_kb = bytes as f64 / 1024.0;
                    self.editor.console.messages.push(LogMessage::info(format!(
                        "Imported '{}' ({:.1} KB)",
                        display_name, size_kb
                    )));
                    imported_count += 1;

                    // Also copy companion files for certain formats:
                    // OBJ → .mtl (material library)
                    if ext == "obj" {
                        if let Some(mtl_path) = source_path.parent().map(|p| {
                            let stem = source_path.file_stem().unwrap_or_default();
                            p.join(format!("{}.mtl", stem.to_string_lossy()))
                        }) {
                            if mtl_path.is_file() {
                                let mtl_dest =
                                    target_dir.join(mtl_path.file_name().unwrap_or_default());
                                if let Err(e) = std::fs::copy(&mtl_path, &mtl_dest) {
                                    self.editor.console.messages.push(LogMessage::warning(
                                        format!("Could not copy companion .mtl file: {}", e),
                                    ));
                                } else {
                                    self.editor.console.messages.push(LogMessage::info(format!(
                                        "Imported companion '{}'",
                                        mtl_path.file_name().unwrap_or_default().to_string_lossy()
                                    )));
                                }
                            }
                        }
                    }
                }
                Err(e) => {
                    self.editor.console.messages.push(LogMessage::error(format!(
                        "Failed to import '{}': {}",
                        file_name.to_string_lossy(),
                        e
                    )));
                    skipped_count += 1;
                }
            }
        }

        // Trigger rescan so the asset browser picks up new files
        if imported_count > 0 {
            self.editor.scene.asset_browser.request_rescan();
            println!(
                "Imported {} file(s) into '{}'",
                imported_count,
                if relative_folder.as_os_str().is_empty() {
                    "assets/".to_string()
                } else {
                    relative_folder.display().to_string()
                }
            );
        }

        if skipped_count > 0 {
            println!("Skipped {} file(s) during import", skipped_count);
        }
    }

    /// Apply the import dialog's per-frame result: import, cancel, or lazily
    /// populate the preview stats while it is open.
    fn handle_import_dialog_action(&mut self, action: ImportDialogAction) {
        match action {
            ImportDialogAction::Import(name) => {
                if let Some(dialog) = self.editor.scene.import_dialog.take() {
                    self.execute_model_import(dialog, name);
                }
            }
            ImportDialogAction::Cancel => {
                self.editor.scene.import_dialog = None;
            }
            ImportDialogAction::None => {
                if let Some(ref mut dialog) = self.editor.scene.import_dialog {
                    if !dialog.preview_attempted {
                        dialog.preview_attempted = true;
                        if let Some(source) = dialog.current_file().cloned() {
                            // Attempt a quick parse to get stats
                            match rust_engine::assets::load_model(&source) {
                                Ok(model) => {
                                    let total_verts: u32 =
                                        model.meshes.iter().map(|m| m.vertices.len() as u32).sum();
                                    let total_idx: u32 =
                                        model.meshes.iter().map(|m| m.indices.len() as u32).sum();
                                    let bounds = model
                                        .meshes
                                        .iter()
                                        .map(|mesh| (mesh.aabb_min, mesh.aabb_max))
                                        .reduce(|(a, b), (min, max)| (a.min(min), b.max(max)));
                                    dialog.preview = Some(ImportPreview {
                                        mesh_count: model.meshes.len(),
                                        total_vertices: total_verts,
                                        total_indices: total_idx,
                                        material_count: model.materials.len(),
                                        bone_count: model.bones.len(),
                                        animation_count: model.animations.len(),
                                        size: bounds.map_or(glam::Vec3::ZERO, |(a, b)| b - a),
                                    });
                                }
                                Err(e) => {
                                    eprintln!("Preview parse failed: {}", e);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn rebuild_all_shaders(&mut self) {
        self.rebuild_shaders(PipelineRegistry::rebuild_all);
    }

    /// Rebuilds pipelines and says in the console how it went. The render
    /// thread draws its next frame with those that worked.
    fn rebuild_shaders(
        &mut self,
        rebuild: impl FnOnce(&PipelineRegistry, &Arc<vulkano::device::Device>) -> Vec<RebuildResult>,
    ) {
        let results = rebuild(&self.core.pipelines, &self.core.renderer.gpu.device);
        for RebuildResult { id, outcome } in results {
            self.editor.console.messages.push(match outcome {
                Ok(()) => LogMessage::info(format!("Rebuilt pipeline {id:?}")),
                Err(e) => LogMessage::error(format!("Pipeline {id:?} rebuild failed: {e}")),
            });
        }
    }

    // === Play Mode Management ===

    /// To host a game runs a server on this PC; the settings may name another one.
    fn can_listen(&self) -> bool {
        let play = &self.editor.ui.settings.prefs.play;
        play.mode != NetPlayMode::ListenServer
            || game_shared::net::local::local_port(&play.host).is_some()
    }

    pub fn enter_play_mode(&mut self) {
        let current_mode = self
            .core
            .game_world
            .resource::<EditorState>()
            .map(|s| s.play_mode)
            .unwrap_or(PlayMode::Edit);
        if current_mode != PlayMode::Edit {
            log::warn!(
                "enter_play_mode called but not in Edit mode (current: {:?})",
                current_mode
            );
            return;
        }
        if self.refused_in_prefab("Play") {
            return;
        }
        self.editor.ui.start_screen = None;

        // M9.6 P4: a listen server is by definition local — refuse before
        // any play state changes: to join a server is for the others.
        if !self.can_listen() {
            let host = &self.editor.ui.settings.prefs.play.host;
            self.editor.console.messages.push(LogMessage::error(format!(
                "Host a Game runs the server on this computer, and '{host}' is another one. \
                 Choose Join a Server for that"
            )));
            return;
        }

        let online = self.editor.ui.settings.prefs.play.mode != NetPlayMode::Standalone;
        if online && self.editor.scene.roots.ground().is_unsaved() {
            let why = "save the scene first, as the server has the ground of its files";
            self.push_action_unavailable("Play", why);
            return;
        }

        self.finish_cooks();
        self.core.game_world.reset_transients(true);

        self.interrupt_edit();
        let name = self.editor.scene.current_scene_name.clone();
        let (mut doc, _, selection) = self.document_parts();
        let snapshot = PlayModeSnapshot::take(&mut doc, &name, selection);
        self.editor.play.snapshot = Some(snapshot);
        self.editor.scene.command_history.set_recording(false);
        let play = &mut self.editor.play;
        play.is_online = online;
        play.edits = PlayEdits::default();
        // Nobody kept them.
        play.changes = None;

        if let Some(state) = self.core.game_world.resource_mut::<EditorState>() {
            state.play_mode = PlayMode::Playing;
        }
        if let Some(input) = self.core.game_world.resource_mut::<InputSubsystem>() {
            input.add_context("gameplay");
        }
        self.warn_of_missing_input();

        // Resync Rapier with transforms edited in edit mode. Not a world
        // population moment (nothing was loaded), so it does not run the
        // plugin callbacks — but it *is* body registration, so it is gated on
        // the physics plugin actually running. Disabled means no handle is
        // created anywhere, play mode included (D7).
        if self
            .core
            .plugin_set
            .is_active(rust_engine::engine::plugins::PHYSICS_RAPIER_ID)
        {
            let mut pw = self
                .core
                .game_world
                .resources_mut()
                .remove::<PhysicsWorld>()
                .unwrap_or_default();
            // Not undone: bodies follow from the scene.
            play_mode::rebuild_physics(&mut pw, self.core.game_world.hecs_mut());
            self.core.game_world.resources_mut().insert(pw);
        }

        if let Some(time) = self.core.game_world.resource_mut::<Time>() {
            time.paused = false;
        }

        self.editor.play.pre_play_camera = Some(PrePlayCameraState {
            pose: self.editor.viewport.camera.pose(),
            fov: self.editor.viewport.camera.fov,
            near: self.editor.viewport.camera.near,
            far: self.editor.viewport.camera.far,
            debug_view: self.core.current_debug_view,
        });

        self.core.current_debug_view = DebugView::None;

        // The camera jumps to the game's; the frame being built would otherwise
        // take the picture before it for its last one.
        self.sync_camera_from_ecs();
        self.core.game_world.camera_cut();

        // Mapping context activation is handled by PlayerInputSystem
        // (reads from the PlayerInput component's mapping_context field)

        // Capture cursor for mouse look during gameplay
        self.give_mouse_to_game(true);

        self.core.game_world.send_event(PlayModeChanged {
            previous: PlayMode::Edit,
            current: PlayMode::Playing,
        });

        // M9.6 P3/P4: the net session lives from play-enter to play-exit;
        // re-entering play reconnects fresh (M9.5 rejoin path).
        let ps = &self.editor.ui.settings.prefs.play;
        match ps.mode {
            NetPlayMode::Client => {
                let (host, module) = (ps.host.clone(), ps.module.clone());
                self.editor
                    .console
                    .messages
                    .push(LogMessage::info(format!("Joining {module} at {host}")));
                self.join_server(&host, &module);
                self.editor.play.net_scene_warned = false;
            }
            NetPlayMode::ListenServer => {
                self.editor.console.messages.push(LogMessage::info(format!(
                    "Starting a server on this computer, with '{}'…",
                    ps.module
                )));
                self.listen_server_rx = game_shared::net::local::local_port(&ps.host)
                    .map(|port| crate::listen_server::run(host_command(port, &ps.module)));
                self.editor.play.net_scene_warned = false;
            }
            NetPlayMode::Standalone => {}
        }

        log::info!("Entered play mode");
    }

    /// Ends the game and brings the scene back. False when that is not possible:
    /// then the game is paused, and what the scene was is kept for another try.
    pub fn stop_play_mode(&mut self) -> bool {
        let previous_mode = self
            .core
            .game_world
            .resource::<EditorState>()
            .map(|s| s.play_mode)
            .unwrap_or(PlayMode::Edit);
        if previous_mode == PlayMode::Edit {
            return true;
        }
        let scene = match self
            .editor
            .play
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.read(&self.editor.scene.components, &self.editor.scene.files))
        {
            Some(Ok(scene)) => scene,
            failed => {
                let why = match failed {
                    Some(Err(error)) => error,
                    _ => "it is not there".to_string(),
                };
                let text = format!(
                    "Could not stop the game: the scene from before Play did not load ({why}). It is kept: try again."
                );
                self.editor.services.toasts.error(text.clone());
                self.editor.console.messages.push(LogMessage::error(text));
                self.pause_play_mode();
                return false;
            }
        };

        // What is half typed was for the game, and the same objects are there after it.
        self.interrupt_edit();

        let missing = scene.missing.iter();
        let missing = missing.map(|why| LogMessage::warning(why.clone()));
        self.editor.console.messages.extend(missing);

        // What was asked of the game must not reach the scene.
        self.interrupt_edit();
        self.panel_edits().for_each(|edits| drop(edits.take()));

        if let Some(state) = self.core.game_world.resource_mut::<EditorState>() {
            state.play_mode = PlayMode::Edit;
        }
        if let Some(time) = self.core.game_world.resource_mut::<Time>() {
            time.paused = false;
        }

        // M9.6 P3: clean disconnect, then drop the session before the
        // snapshot restore clears the world (net proxies die with it;
        // server-side cleanup is the proven M5 disconnect path). P4: an
        // unfinished listen-server launch is abandoned — the spawned
        // SpacetimeDB deliberately outlives play (reuse-don't-stop).
        self.listen_server_rx = None;
        if let Some(mut net) = self.net.take() {
            net.disconnect();
        }
        // M9.6 P5: kill is the harshest disconnect — M9.5 proved server
        // cleanup handles it within seconds.
        let extra = self.play_clients.len();
        for mut child in self.play_clients.drain(..) {
            let _ = child.kill();
        }
        if extra > 0 {
            self.editor.console.messages.push(LogMessage::info(format!(
                "Players: stopped {extra} extra client(s)"
            )));
        }

        // Remove all gameplay mapping contexts (pushed by PlayerInputSystem)
        if let Some(subsystem) = self.core.game_world.resource_mut::<InputSubsystem>() {
            let to_remove: Vec<String> = subsystem
                .active_contexts()
                .iter()
                .filter(|c| c.as_str() != "global")
                .cloned()
                .collect();
            for ctx in to_remove {
                subsystem.remove_context(&ctx);
            }
        }

        self.give_mouse_to_game(false);
        self.editor.play.ejected = false;

        self.core.game_world.reset_transients(false);

        // Snapshot restore clears the whole hecs world — streamed cells must
        // be torn down first (else dangling entity ids + mesh refcount leaks).
        // Streaming refills automatically next frame; the manifest stays loaded.
        self.flush_streaming();

        if let Some(snapshot) = self.editor.play.snapshot.take() {
            let (mut doc, _, selection) = self.document_parts();
            snapshot.restore(scene, &mut doc, selection);
            let (doc, edits) = self.game_parts();
            let changes = std::mem::take(edits).changed(&doc);
            let changes = Some(changes).filter(|changes| !changes.is_empty());
            let id = self.editor.scene.registry.active_id;
            self.editor.play.changes = changes.map(|changes| AfterPlay::new(id, changes));
            // The same objects as before Play: the tree stays as it is.
            let scene = &mut self.editor.scene;
            scene.hierarchy_panel.selected_in_tree(&scene.selection);
            // That was on an entity of the game.
            self.editor.viewport.gizmo_handler.cancel_drag();
            self.editor.scene.command_history.set_recording(true);
            // Content moment: the restored world's physics handles are
            // stale and plugins need their world-loaded hooks.
            self.run_world_population_hooks();
            if let Some(tc) = self.core.game_world.resource_mut::<TransformCache>() {
                tc.request_full_propagation();
            }
        }

        if let Some(saved) = self.editor.play.pre_play_camera.take() {
            self.editor.viewport.camera.set_pose(saved.pose);
            self.editor.viewport.camera.fov = saved.fov;
            self.editor.viewport.camera.near = saved.near;
            self.editor.viewport.camera.far = saved.far;
            self.core.current_debug_view = saved.debug_view;
            self.core.game_world.camera_cut();
        }

        self.core.game_world.send_event(PlayModeChanged {
            previous: previous_mode,
            current: PlayMode::Edit,
        });

        log::info!("Stopped play mode, scene restored");
        true
    }

    pub fn pause_play_mode(&mut self) {
        let current_mode = self
            .core
            .game_world
            .resource::<EditorState>()
            .map(|s| s.play_mode)
            .unwrap_or(PlayMode::Edit);
        if current_mode != PlayMode::Playing {
            log::warn!(
                "pause_play_mode called but not Playing (current: {:?})",
                current_mode
            );
            return;
        }

        if let Some(state) = self.core.game_world.resource_mut::<EditorState>() {
            state.play_mode = PlayMode::Paused;
        }
        if let Some(time) = self.core.game_world.resource_mut::<Time>() {
            time.paused = true;
        }
        if !self.editor.play.ejected {
            self.give_mouse_to_game(false);
        }

        self.core.game_world.send_event(PlayModeChanged {
            previous: PlayMode::Playing,
            current: PlayMode::Paused,
        });

        log::info!("Play mode paused");
    }

    /// Lets it go on for the frame, or stops it again, without anybody being told. Returns the
    /// time that a step of the physics takes.
    fn run_paused_game(&mut self, runs: bool) -> f32 {
        let world = &mut self.core.game_world;
        // Silent: each step would start a sound anew, and end it.
        let resources = world.resources_mut();
        if runs {
            self.editor.play.sound = resources.remove::<AudioEngine>();
        } else if let Some(sound) = self.editor.play.sound.take() {
            resources.insert(sound);
        }
        if let Some(state) = world.resource_mut::<EditorState>() {
            state.play_mode = match runs {
                true => PlayMode::Playing,
                false => PlayMode::Paused,
            };
        }
        if let Some(time) = world.resource_mut::<Time>() {
            time.paused = !runs;
        }
        let physics = world.resource::<PhysicsWorld>();
        physics.map_or(1.0 / 60.0, |physics| physics.fixed_dt())
    }

    pub fn resume_play_mode(&mut self) {
        let current_mode = self
            .core
            .game_world
            .resource::<EditorState>()
            .map(|s| s.play_mode)
            .unwrap_or(PlayMode::Edit);
        if current_mode != PlayMode::Paused {
            log::warn!(
                "resume_play_mode called but not Paused (current: {:?})",
                current_mode
            );
            return;
        }

        if let Some(state) = self.core.game_world.resource_mut::<EditorState>() {
            state.play_mode = PlayMode::Playing;
        }
        if let Some(time) = self.core.game_world.resource_mut::<Time>() {
            time.paused = false;
        }
        // Ejected, the editor has it already, and may be flying right now.
        if !self.editor.play.ejected {
            self.give_mouse_to_game(true);
        }

        self.core.game_world.send_event(PlayModeChanged {
            previous: PlayMode::Paused,
            current: PlayMode::Playing,
        });

        log::info!("Play mode resumed");
    }

    /// Leave the game's camera and input while it runs, to fly around as in
    /// edit mode, or go back to them. The camera starts where the game's is.
    fn toggle_eject(&mut self) {
        if self.play_mode() == PlayMode::Edit {
            self.push_action_unavailable("Eject", "start play mode first");
            return;
        }
        let ejected = !self.editor.play.ejected;
        self.editor.play.ejected = ejected;
        let resources = self.core.game_world.resources_mut();
        if ejected {
            // Or a smoothed walk goes on for a while.
            if let Some(subsystem) = resources.get_mut::<InputSubsystem>() {
                subsystem.reset_modifiers();
            }
        } else if let Some(input) = resources.get_mut::<InputManager>() {
            // A key still held from flying is not a press for the game.
            input.release_all();
        }
        if !ejected {
            // From wherever the editor's camera flew to.
            self.core.game_world.camera_cut();
        }
        self.give_mouse_to_game(!ejected && self.play_mode() == PlayMode::Playing);
    }

    /// The viewport's camera is the editor's, and not the running game's.
    fn camera_is_the_editors(&self) -> bool {
        self.play_view().camera_is_the_editors()
    }

    fn play_view(&self) -> PlayView {
        PlayView {
            mode: self.play_mode(),
            ejected: self.editor.play.ejected,
        }
    }

    /// Hide and hold the pointer for the game's mouse look, or give it back to
    /// the editor.
    fn give_mouse_to_game(&mut self, to_game: bool) {
        // Or the end of the drag would take the mouse from the game again.
        self.end_camera_drag();
        if to_game {
            // Or the game would not hear the keys, which go into the field.
            self.crusty_gui.context_mut().leave_text_first();
            self.core.capture_cursor();
        } else {
            self.core.release_cursor();
        }
        if let Some(im) = self.core.game_world.resource_mut::<InputManager>() {
            im.set_use_raw_mouse(to_game);
        }
        self.editor.play.cursor_released = !to_game;
    }

    fn end_camera_drag(&mut self) {
        self.editor.viewport.camera.reset_active_drag();
        if self.editor.viewport.cursor_locked {
            self.core.release_cursor();
            self.editor.viewport.cursor_locked = false;
            if let Some(im) = self.core.game_world.resource_mut::<InputManager>() {
                im.set_use_raw_mouse(false);
            }
            self.editor.viewport.drag_start_cursor_pos = None;
        }
    }

    /// The game runs and has not let go of the mouse (F1).
    fn game_has_mouse(&self) -> bool {
        self.play_mode() == PlayMode::Playing && !self.editor.play.cursor_released
    }

    pub fn play_mode(&self) -> PlayMode {
        self.core
            .game_world
            .resource::<EditorState>()
            .map(|s| s.play_mode)
            .unwrap_or(PlayMode::Edit)
    }

    /// The game's active camera and where it is in the world.
    fn game_camera(&self) -> Option<(hecs::Entity, glam::Mat4)> {
        let world = &self.core.game_world;
        let entity = rust_engine::engine::camera::active_camera(world.hecs())?;
        let cache = world
            .resource::<TransformCache>()
            .expect("TransformCache resource missing");
        Some((entity, cache.get_world(entity)))
    }

    /// Syncs the editor camera from the first active ECS Camera entity,
    /// matching the standalone build's behavior exactly, and returns that entity.
    fn sync_camera_from_ecs(&mut self) -> Option<hecs::Entity> {
        let (vp_w, vp_h) = self.editor.viewport.size;
        let (entity, world_mat) = self.game_camera()?;
        let world = self.core.game_world.hecs();
        let camera = world.get::<&Camera>(entity).ok()?;

        let pos = world_mat.w_axis.truncate();
        let forward = world_mat.x_axis.truncate();

        let pose = CameraPose::of_scene_camera(pos, forward);
        self.editor.viewport.camera.set_pose(pose);
        self.editor.viewport.camera.fov = camera.fov.to_radians();
        self.editor.viewport.camera.near = camera.near;
        self.editor.viewport.camera.far = camera.far;
        self.editor
            .viewport
            .camera
            .set_viewport_size(vp_w as f32, vp_h as f32);
        Some(entity)
    }

    /// The active scene, to edit it.
    fn document(&mut self) -> SceneDocument<'_> {
        self.document_parts().0
    }

    /// The active scene with its undo history and what is selected in it.
    fn document_parts(&mut self) -> (SceneDocument<'_>, &mut CommandHistory, &mut Selection) {
        let scene = &mut self.editor.scene;
        // Not undone: this is what the commands of the history write through.
        let doc = SceneDocument {
            world: self.core.game_world.hecs_mut(),
            roots: &mut scene.roots,
            registry: &scene.components,
            files: &scene.files,
            path: &scene.current_scene_relative,
        };
        (doc, &mut scene.command_history, &mut scene.selection)
    }

    /// Does `command`, and puts it on the undo history. Says so in the console, or
    /// why it could not be done.
    fn run_command(&mut self, command: impl EditCommand + 'static) {
        self.try_command(command);
    }

    /// As [`run_command`](Self::run_command). Returns whether it was done.
    fn try_command(&mut self, command: impl EditCommand + 'static) -> bool {
        let (mut doc, history, _) = self.document_parts();
        let what = command.description().to_string();
        let done = history.execute(Box::new(command), &mut doc);
        let is_done = done.is_ok();
        self.tell_edits();
        self.after_edit(&what, done.map(|done| (done.description, done.new)));
        is_done
    }

    /// Ctrl+Z and Ctrl+Y of the scene, or of the values that were changed in the game that runs.
    fn step_history(
        &mut self,
        verb: &str,
        step: fn(&mut CommandHistory, &mut SceneDocument) -> Result<Option<Done>, String>,
        in_game: fn(&mut PlayEdits, &mut SceneDocument) -> Result<Option<Done>, String>,
    ) {
        if !self.can_change_values() {
            return;
        }
        let done = if self.play_mode() == PlayMode::Edit {
            self.look_for_the_same_ground();
            let (mut doc, history, _) = self.document_parts();
            step(history, &mut doc)
        } else {
            let (doc, edits) = self.game_parts();
            let bodies = match verb {
                "Redo" => edits.redo_bodies(&doc),
                _ => edits.undo_bodies(&doc),
            };
            self.with_bodies(bodies, |doc, edits| in_game(edits, doc))
        };
        match done {
            Ok(None) => {}
            Ok(Some(done)) => {
                let text = format!("{verb}: {}", done.description);
                self.after_edit(verb, Ok((text, done.new)));
            }
            Err(error) => self.after_edit(verb, Err(error)),
        }
    }

    /// Selects what an edit brought into the scene, and tells how it went.
    fn after_edit(&mut self, what: &str, done: Result<(String, Vec<uuid::Uuid>), String>) {
        let (text, new) = match done {
            Ok(done) => done,
            Err(error) => {
                let text = format!("{what} could not be done: {error}");
                self.editor.services.toasts.error(text.clone());
                self.editor.console.messages.push(LogMessage::error(text));
                return;
            }
        };
        self.drop_dead_selection();
        if !new.is_empty() {
            let doc = self.document();
            let entities: Vec<_> = new.into_iter().filter_map(|id| doc.find(id)).collect();
            self.editor.scene.selection.clear();
            for entity in entities {
                self.editor.scene.selection.add(entity);
            }
        }
        self.editor.console.messages.push(LogMessage::info(text));
    }

    /// A prefab has changed on disk: its instances in all open scenes are built again. Those
    /// of a scene that plays are when it stops.
    fn update_instances(&mut self) {
        let scene = &mut self.editor.scene;
        let mut results = Vec::new();
        for parked in &mut scene.registry.dormant {
            let (mut doc, _, selection) = parts_of(parked, &scene.components, &scene.files);
            let updated = update_instances(&mut doc, selection);
            results.push((parked.display_name.clone(), updated));
        }
        if self.play_mode() == PlayMode::Edit && has_changed_prefabs(&self.document()) {
            self.interrupt_edit();
            let (mut doc, _, selection) = self.document_parts();
            let updated = update_instances(&mut doc, selection);
            let scene = &mut self.editor.scene;
            scene.hierarchy_panel.selected_in_tree(&scene.selection);
            results.push((scene.current_scene_name.clone(), updated));
        }
        let console = &mut self.editor.console.messages;
        for (name, updated) in results {
            if updated.is_new {
                console.push(LogMessage::info(format!("Updated the prefabs in {name}")));
            }
            let warning = |it| LogMessage::warning(format!("{name}: {it}"));
            console.extend(updated.messages.into_iter().map(warning));
            if let Some(error) = updated.error {
                let error = format!("Some prefabs in {name} stay as they were: {error}");
                console.push(LogMessage::error(error));
            }
        }
    }

    fn drop_dead_selection(&mut self) {
        let world = self.core.game_world.hecs();
        let selection = &mut self.editor.scene.selection;
        let dead = |entity: &hecs::Entity| !world.contains(*entity);
        let dead: Vec<_> = selection.all().iter().copied().filter(dead).collect();
        for entity in dead {
            selection.remove(entity);
        }
    }

    /// The selected entities that are not under another selected one, in the order
    /// of the tree.
    fn selected_subtrees(&mut self) -> Vec<hecs::Entity> {
        let (doc, _, selection) = self.document_parts();
        doc.topmost(|entity| selection.is_selected(entity))
    }

    fn copy_selection(&mut self) {
        let roots = self.selected_subtrees();
        let text = match roots.len() {
            0 => return,
            1 => "Copied 1 entity".to_string(),
            count => format!("Copied {count} entities"),
        };
        self.editor.scene.clipboard = self.subtrees_of(&roots);
        self.editor.console.messages.push(LogMessage::info(text));
    }

    /// One that is refused leaves the clipboard as it was.
    fn cut_selection(&mut self) {
        let roots = self.selected_subtrees();
        if roots.is_empty() {
            return;
        }
        let cut = self.subtrees_of(&roots);
        let command = DeleteCommand::new(&self.document(), &roots, "Cut");
        if self.try_command(command) {
            self.editor.scene.clipboard = cut;
        }
    }

    fn subtrees_of(&self, roots: &[hecs::Entity]) -> Vec<Vec<EntityData>> {
        let world = self.core.game_world.hecs();
        let registry = &self.editor.scene.components;
        let subtree = |&root: &hecs::Entity| serialize_subtree(registry, world, root);
        roots.iter().map(subtree).collect()
    }

    /// Delete the selected subtrees as one undoable action.
    fn delete_selection(&mut self) {
        let roots = self.selected_subtrees();
        if !roots.is_empty() {
            let command = DeleteCommand::new(&self.document(), &roots, "Delete");
            self.run_command(command);
        }
    }

    /// A copy of each of the selected subtrees, right after it.
    fn duplicate_selection(&mut self) {
        let roots = self.selected_subtrees();
        let subtrees = self.subtrees_of(&roots);
        let doc = self.document();
        let places = roots.iter().map(|root| doc.after(*root)).collect();
        self.spawn("Duplicate", &subtrees, places);
    }

    fn spawn(&mut self, verb: &str, subtrees: &[Vec<EntityData>], places: Vec<Place>) {
        if !subtrees.is_empty() {
            let command = SpawnCommand::new(&self.document(), verb, subtrees, places);
            self.run_command(command);
        }
    }

    /// Paste the entity clipboard as siblings of `beside` (at the end of the scene, or of a
    /// prefab, without one), and select the result.
    fn paste_clipboard(&mut self, beside: Option<hecs::Entity>) {
        use rust_engine::engine::ecs::hierarchy::Parent;
        let subtrees = self.editor.scene.clipboard.clone();
        let world = self.core.game_world.hecs();
        let parent = beside.and_then(|e| world.get::<&Parent>(e).ok().map(|p| p.0));
        let end = self.document().end_of(parent);
        let places = vec![end; subtrees.len()];
        self.spawn("Paste", &subtrees, places);
    }

    /// Add an entry of the Add list to the scene, or a prefab that was dropped there.
    fn add_entity(&mut self, what: &NewEntity, at: Placement) {
        if self.play_mode() != PlayMode::Edit {
            self.push_action_unavailable("Add", "stop play mode first");
            return;
        }
        let end = self.document().end_of(None);
        self.add_at(what, at, end);
        // A graph may be in front: show the scene, and give it the
        // keys, so that Ctrl+Z takes the entity back.
        let scene = self.editor.scene.registry.active_id;
        self.editor.ui.crusty_dock.open_viewport_tab(scene);
    }

    /// An empty object at the origin of `parent`, or of the world.
    fn add_empty(&mut self, parent: Option<hecs::Entity>) {
        let end = self.document().end_of(parent);
        self.add_at(&NewEntity::Empty, Placement::Origin, end);
    }

    /// `place` is where it goes in the tree, and `at` in the picture.
    fn add_at(&mut self, what: &NewEntity, at: Placement, place: Place) {
        let doc = self.document();
        let (below, taken) = (doc.prefab_root(), doc.taken_ids());
        let registry = &self.editor.scene.components;
        let mut messages = Vec::new();
        let world = self.core.game_world.hecs();
        let built = what.build(registry, world, &taken, at, below, &mut messages);
        let warnings = messages.into_iter().map(LogMessage::warning);
        self.editor.console.messages.extend(warnings);
        match built {
            Ok(data) => self.run_command(SpawnCommand::of_new("Add", data, place)),
            Err(error) => {
                let message = format!("Could not add {}: {error}", what.label());
                self.editor
                    .console
                    .messages
                    .push(LogMessage::error(message.clone()));
                self.editor.services.toasts.error(message);
            }
        }
    }

    /// The host's shortcuts, after the panels had their turn with the keys. They
    /// are for what the user is working in.
    fn handle_shortcuts(&mut self, typing: bool) {
        use rust_engine::engine::editor::keymap::{Action, Context};
        use rust_engine::engine::gui::crusty::Modifiers;
        if self.game_has_mouse() || self.editor.ui.settings.is_capturing_shortcut() {
            return;
        }
        // A tab that is carried is no document, and would leave the keys to the
        // scene. One of a scene that was just clicked is not there yet.
        let dock = &self.editor.ui.crusty_dock;
        let active = self.editor.scene.registry.active_id;
        if self.crusty_dock_drag.is_some()
            || dock.state.is_dragging_tab()
            || dock.focused_viewport_id().is_some_and(|id| id != active)
        {
            return;
        }
        // Until it ends, the scene is in no state that has a number.
        if self.play_mode() == PlayMode::Edit && self.editor.viewport.gizmo_handler.is_dragging() {
            return;
        }
        let gui = self.crusty_gui.context();
        let viewport = &self.editor.viewport;
        let sculpts = viewport.sculpt.is_on() && viewport.hovered;
        // A graph and the brush have shortcuts of their own, which go before the general ones.
        let context = match self.active_graph_key() {
            Some(_) => Context::Canvas,
            None if sculpts && !typing && !gui.modal_any_open() => Context::Sculpting,
            None => Context::Global,
        };
        let viewport = &mut self.editor.viewport;
        if context == Context::Sculpting {
            let keymap = &self.editor.services.keymap;
            for action in keymap.dispatch(&gui.input, Context::Sculpting) {
                viewport.sculpt.act(action);
            }
        }
        let input = &gui.input;
        let pressed = self.editor.services.keymap.pressed(input, context);
        for (chord, action) in pressed {
            let letter = !chord.mods.intersects(Modifiers::CTRL | Modifiers::ALT);
            let dialog = self.dialog_has_keys();
            let menu = self.crusty_gui.context().modal_any_open();
            // These act on a selection, and the asset browser has its own.
            let assets = self.key_owner() == KeyOwner::Assets;
            let file = match action {
                Action::NEW_SCENE => Some(MenuAction::NewScene(SceneTemplate::Basic)),
                Action::OPEN_SCENE => Some(MenuAction::OpenScene),
                Action::SAVE_SCENE_AS => Some(MenuAction::SaveSceneAs),
                Action::PREFERENCES => Some(MenuAction::OpenEditorPreferences),
                _ => None,
            };
            if let Some(file) = file {
                // As Save: a key that is also a letter is for the text.
                if !(typing && letter) && !dialog && !menu {
                    self.handle_menu_action(file);
                }
                continue;
            }
            let edit = match action {
                // The user may have given it a key that is also a letter.
                Action::SAVE if typing && letter => continue,
                Action::SAVE => {
                    self.save_by_key();
                    continue;
                }
                Action::UNDO => EditorAction::Undo,
                Action::REDO => EditorAction::Redo,
                _ if assets => continue,
                Action::CUT => EditorAction::Cut,
                Action::COPY => EditorAction::Copy,
                Action::PASTE => EditorAction::Paste,
                Action::DUPLICATE => EditorAction::Duplicate,
                Action::DELETE | Action::DELETE_SELECTION => EditorAction::Delete,
                Action::FOCUS_SELECTION if self.key_owner() == KeyOwner::Scene => {
                    EditorAction::FocusSelection
                }
                Action::SELECT_ALL if self.key_owner() == KeyOwner::Scene => {
                    EditorAction::SelectAll
                }
                _ => continue,
            };
            // Buttons and checkboxes keep Tab focus. They have no text
            // history of their own, so Ctrl+Z still belongs to the document.
            let gui = self.crusty_gui.context();
            let history = matches!(edit, EditorAction::Undo | EditorAction::Redo)
                && !letter
                && !gui.text_was_focused()
                && !gui.text_focused()
                && self.edit_target_document().is_some();
            let is_step = matches!(edit, EditorAction::Undo | EditorAction::Redo);
            let can_edit = self.play_mode() == PlayMode::Edit || is_step;
            if (!typing || history) && !dialog && !menu && can_edit {
                self.handle_editor_action(edit);
            }
        }
    }

    fn handle_frame_input(
        &mut self,
        gui_result: &rust_engine::engine::gui::crusty::CrustyLayoutResult,
    ) {
        // A field that let go of the keyboard in this frame had the keys, too.
        let typing = gui_result.wants_keyboard || self.crusty_gui.context().text_focused();
        self.handle_shortcuts(typing);
        // Temporarily remove InputManager to avoid borrow conflicts with game_world
        let Some(mut input_manager) = self
            .core
            .game_world
            .resources_mut()
            .remove::<InputManager>()
        else {
            return;
        };

        // A drag that Play cut short ends only after Stop.
        let gizmo_active = self.play_mode() == PlayMode::Edit
            && (self.editor.viewport.gizmo_handler.is_dragging() || self.has_stroke());
        let delta_time = self.core.game_loop.delta();

        let camera_is_ours = self.camera_is_the_editors();

        self.editor.viewport.camera.mouse_sensitivity =
            self.editor.viewport.settings.mouse_sensitivity;

        let (vp_w, vp_h) = self.editor.viewport.size;
        let viewport_usable =
            vp_w >= MIN_VIEWPORT_SIZE_FOR_CAMERA && vp_h >= MIN_VIEWPORT_SIZE_FOR_CAMERA;

        if !camera_is_ours || (!viewport_usable && self.editor.viewport.camera.is_active_drag()) {
            self.editor.viewport.camera.reset_active_drag();
        }

        if camera_is_ours {
            let viewport_available = (self.editor.viewport.hovered
                || self.editor.viewport.camera.is_active_drag())
                && !gui_result.owns_pointer
                && viewport_usable;

            self.editor.viewport.camera.update(
                &input_manager,
                delta_time,
                viewport_available,
                gizmo_active,
                &self.editor.viewport.settings,
                self.editor.viewport.sculpt.is_on(),
            );

            if (self.editor.viewport.camera.fly_speed_multiplier - 1.0).abs() > 0.001 {
                let new_speed = (self.editor.viewport.settings.camera_speed
                    * self.editor.viewport.camera.fly_speed_multiplier)
                    .clamp(0.03, 8.0);
                self.editor.viewport.settings.camera_speed = new_speed;
                self.editor.viewport.camera.fly_speed_multiplier = 1.0;
            }
        }

        let camera = &self.editor.viewport.camera;
        let camera_dragging = camera_is_ours && camera.is_active_drag() && !camera.drags_box();
        if camera_dragging && !self.editor.viewport.cursor_locked {
            self.editor.viewport.drag_start_cursor_pos = Some(input_manager.mouse_position());
            self.core.capture_cursor();
            self.editor.viewport.cursor_locked = true;
            input_manager.set_use_raw_mouse(true);
        } else if !camera_dragging && self.editor.viewport.cursor_locked {
            let start = self.editor.viewport.drag_start_cursor_pos.take();
            if let Some(window) = self.core.output.window() {
                let _ = window.set_cursor_grab(CursorGrabMode::None);
                if let Some((x, y)) = start {
                    let pos = winit::dpi::PhysicalPosition::new(x as f64, y as f64);
                    let _ = window.set_cursor_position(pos);
                }
                window.set_cursor_visible(true);
            }
            self.editor.viewport.cursor_locked = false;
            input_manager.set_use_raw_mouse(false);
        }

        // Other panels have number keys of their own, such as the curve editor.
        if !gui_result.wants_keyboard
            && self.play_mode() == PlayMode::Edit
            && self.editor.viewport.hovered
        {
            input_handler::handle_debug_views(&input_manager, &mut self.core.current_debug_view);
        }

        // Re-insert InputManager into resources
        self.core.game_world.resources_mut().insert(input_manager);
    }
}

/// `1 part`, `4 parts`.
fn counted(count: usize, one: &str) -> String {
    let more = if count == 1 { "" } else { "s" };
    format!("{count} {one}{more}")
}

/// Bind open graph tabs to running instances (45-A P7).
///
/// One call per frame for all tabs: the hierarchy selection is the same for
/// every one of them, and the rule ("the selected entity that runs this
/// graph") lives in `scripting::trace::viz_for_selection`. Returns only the
/// tabs that are bound, so an unbound tab is an absent entry rather than an
/// empty one — the panel's `exec: None` path draws nothing at all.
///
/// A build without the interpreter has nothing to bind and says so here, once,
/// instead of `cfg`-ing every call site.
fn graph_exec_bindings(
    world: &hecs::World,
    resources: &rust_engine::engine::ecs::resources::Resources,
    selected: &[hecs::Entity],
    binds: &[GraphDebugTab],
) -> Vec<(
    String,
    rust_engine::engine::editor::graph_exec_viz::GraphExecViz,
)> {
    #[cfg(not(feature = "graph-scripting"))]
    {
        let _ = (world, resources, selected, binds);
        Vec::new()
    }
    #[cfg(feature = "graph-scripting")]
    {
        // The same clock the runner stamps its trace with, so "how long ago"
        // means the same thing on both sides of the seam.
        let now = resources
            .get::<rust_engine::engine::ecs::resources::Time>()
            .map(|t| t.total)
            .unwrap_or(0.0);
        binds
            .iter()
            .filter_map(|tab| {
                let k = tab.path.as_str();
                // An explicit pick wins; a stale one (the entity is gone, or
                // no longer runs this graph) falls back to the selection rule
                // rather than blanking the canvas.
                let viz = tab
                    .bind
                    .and_then(|bits| {
                        rust_engine::engine::scripting::trace::viz_for_entity(
                            world, bits, k, now, &tab.armed,
                        )
                    })
                    .or_else(|| {
                        rust_engine::engine::scripting::trace::viz_for_selection(
                            world,
                            selected.iter().copied(),
                            k,
                            now,
                            &tab.armed,
                        )
                    })?;
                Some((k.to_string(), viz))
            })
            .collect()
    }
}

/// One graph tab's debug state, as the host reads it before drawing (GS-4).
#[cfg(feature = "editor")]
struct GraphDebugTab {
    path: String,
    /// The instance explicitly picked in the LIVE chip, if any.
    bind: Option<u64>,
    /// Armed document nodes — disabled marks never leave the editor.
    armed: Vec<u64>,
    /// What the banner or a shortcut asked for last frame.
    request: Option<rust_engine::engine::editor::graph_exec_viz::DebugRequest>,
}

/// What the host will write into the running instances after the UI (GS-4):
/// the graph, the one instance that gets its breakpoints, and any command.
#[cfg(feature = "editor")]
struct GraphDebugPlan {
    path: String,
    /// `None` = nothing bound, which arms nothing anywhere.
    instance: Option<u64>,
    armed: Vec<u64>,
    request: Option<rust_engine::engine::editor::graph_exec_viz::DebugRequest>,
}

/// Pair each tab with the instance its canvas is actually showing.
///
/// The binding rule already ran (an explicit pick, else the selected entity);
/// reusing its answer is what guarantees the breakpoints go to the instance
/// whose execution the person is looking at, rather than to a second one the
/// arming code picked by its own rule.
#[cfg(feature = "editor")]
fn graph_debug_plan(
    tabs: &[GraphDebugTab],
    exec: &[(
        String,
        rust_engine::engine::editor::graph_exec_viz::GraphExecViz,
    )],
) -> Vec<GraphDebugPlan> {
    tabs.iter()
        .map(|t| GraphDebugPlan {
            path: t.path.clone(),
            instance: exec
                .iter()
                .find(|(k, _)| *k == t.path)
                .map(|(_, v)| v.instance_id),
            armed: t.armed.clone(),
            request: t.request,
        })
        .collect()
}

/// Every instance running each open graph, for the LIVE chip's picker (GS-3).
///
/// Distances are measured from the editor camera, which is where the person
/// asking "which Duck is that" is standing.
#[cfg(feature = "editor")]
fn graph_instance_lists<'a>(
    world: &hecs::World,
    resources: &rust_engine::engine::ecs::resources::Resources,
    camera: [f32; 3],
    keys: impl IntoIterator<Item = &'a String>,
) -> std::collections::HashMap<String, Vec<rust_engine::engine::editor::graph_exec_viz::ExecInstance>>
{
    #[cfg(not(feature = "graph-scripting"))]
    {
        let _ = (world, resources, camera, keys);
        Default::default()
    }
    #[cfg(feature = "graph-scripting")]
    {
        let now = resources
            .get::<rust_engine::engine::ecs::resources::Time>()
            .map(|t| t.total)
            .unwrap_or(0.0);
        keys.into_iter()
            .map(|k| {
                (
                    k.clone(),
                    rust_engine::engine::scripting::trace::instances_for(
                        world,
                        k,
                        Some(camera),
                        now,
                    ),
                )
            })
            .filter(|(_, v)| !v.is_empty())
            .collect()
    }
}

/// Every entity an open `.animgraph` could preview on (Task 41 ticket 06):
/// armed runtimes of that graph, nearest the editor camera first — minus the
/// net rigs whose parameters `anim_bridge` derives every frame. A preview
/// strip driving those would fight gameplay on every write, so bridge-owned
/// rigs are not preview targets at all; scene-authored graph entities are.
#[cfg(feature = "editor")]
fn anim_instance_lists<'a>(
    world: &hecs::World,
    camera: [f32; 3],
    keys: impl IntoIterator<Item = &'a String>,
) -> std::collections::HashMap<String, Vec<rust_engine::engine::editor::graph_exec_viz::ExecInstance>>
{
    let excluded: Vec<u64> = world
        .query::<&crate::anim_bridge::CharacterRig>()
        .iter()
        .map(|(e, _)| e.to_bits().get())
        .collect();
    keys.into_iter()
        .map(|k| {
            (
                k.clone(),
                rust_engine::engine::editor::anim_preview::anim_instances_for(
                    world,
                    k,
                    Some(camera),
                    &excluded,
                ),
            )
        })
        .filter(|(_, v)| !v.is_empty())
        .collect()
}

/// The bound preview per `.animgraph` tab (ticket 06): the explicit pick
/// while it is still a candidate, else the first selected entity running
/// this graph — the LIVE chip's binding ladder, resolved in the engine.
#[cfg(feature = "editor")]
fn anim_preview_bindings(
    world: &hecs::World,
    selected: &[u64],
    tabs: &[(String, Option<u64>)],
    instances: &std::collections::HashMap<
        String,
        Vec<rust_engine::engine::editor::graph_exec_viz::ExecInstance>,
    >,
) -> Vec<(
    String,
    rust_engine::engine::editor::anim_preview::AnimPreview,
)> {
    use rust_engine::engine::editor::anim_preview::{anim_preview_for, resolve_anim_bind};
    tabs.iter()
        .filter_map(|(k, bind)| {
            let cands = instances.get(k).map(Vec::as_slice).unwrap_or(&[]);
            let bound = resolve_anim_bind(*bind, selected, cands)?;
            Some((k.clone(), anim_preview_for(world, bound)?))
        })
        .collect()
}

/// Fold the Anim Preview panel's machines into the strips' bindings
/// (doc-layouts ticket 03, the parameter-ownership ruling). A graph whose
/// strip is bound to a world entity keeps that binding — the strip drives
/// the entity — and the panel *mirrors* the runtime read-only this frame.
/// One with no entity bound previews on the panel's own machine: its
/// snapshot joins the list under [`PANEL_INSTANCE_ID`], so the strip shows
/// and drives it like any bound instance.
#[cfg(feature = "editor")]
fn fold_anim_panel_previews(
    world: &hecs::World,
    panel: &mut std::collections::HashMap<
        String,
        rust_engine::engine::editor::anim_graph_preview::AnimGraphPreview,
    >,
    previews: &mut Vec<(
        String,
        rust_engine::engine::editor::anim_preview::AnimPreview,
    )>,
) {
    use rust_engine::engine::animation::graph::AnimGraphRuntime;
    use rust_engine::engine::editor::anim_graph_preview::Mirror;
    for (key, pv) in panel.iter_mut() {
        match previews.iter().find(|(k, _)| k == key) {
            Some((_, bound)) => {
                pv.mirror = hecs::Entity::from_bits(bound.instance_id)
                    .and_then(|e| world.get::<&AnimGraphRuntime>(e).ok())
                    .filter(|rt| rt.disabled.is_none())
                    .map(|rt| Mirror::of_runtime(bound.instance.clone(), &rt));
            }
            None => {
                pv.mirror = None;
                previews.push((key.clone(), pv.snapshot()));
            }
        }
    }
}

/// The Anim Preview panel body (ticket 03), shared by the docked and float
/// paths: tick the focused animation graph's machine against its document
/// revision, then draw the pane. Not an animation graph, or none focused:
/// an empty-state line, like the other graph side panels.
#[cfg(feature = "editor")]
fn anim_preview_body(
    ui: &mut rust_engine::engine::gui::crusty::Ui,
    rect: rust_engine::engine::editor::dock_crusty::Rect,
    focused_graph_key: Option<&str>,
    graph_editors: &mut std::collections::HashMap<
        String,
        rust_engine::engine::editor::graph_editor::GraphEditorState,
    >,
    panel: &mut std::collections::HashMap<
        String,
        rust_engine::engine::editor::anim_graph_preview::AnimGraphPreview,
    >,
    mesh_assets: &[String],
    (texture, icons): (
        Option<rust_engine::engine::gui::crusty::TextureId>,
        &std::collections::HashMap<String, rust_engine::engine::gui::crusty::TextureId>,
    ),
) {
    use rust_engine::engine::editor::anim_preview_crusty::{
        anim_preview_panel, AnimPreviewPanelCtx,
    };
    use rust_engine::engine::editor::dock_crusty;
    let focused = focused_graph_key.and_then(|k| graph_editors.get_mut(k).map(|s| (k, s)));
    match focused {
        Some((key, state)) if state.domain.is_animation() => {
            let pv = panel.entry(key.to_string()).or_default();
            pv.tick(&state.doc, &state.path, state.revision, mesh_assets);
            let go_to = anim_preview_panel(
                ui,
                rect,
                AnimPreviewPanelCtx {
                    preview: pv,
                    icons,
                    key,
                    texture,
                },
            );
            state.locate_request = go_to.or(state.locate_request);
        }
        Some(_) => dock_crusty::placeholder_panel(ui, "Not an animation graph"),
        None => dock_crusty::placeholder_panel(ui, "No graph focused"),
    }
}

/// Land the preview strips' parameter edits on their bound runtimes (ticket
/// 06) — or, for a graph previewing on the Anim Preview panel, on the
/// panel's own blackboard (ticket 03). Edits drain whether or not the
/// binding still exists — a write with nowhere to go is dropped, never
/// queued against a future binding.
///
/// Not undone: a graph that runs is no part of the scene.
#[cfg(feature = "editor")]
fn apply_anim_param_edits(
    world: &mut hecs::World,
    graph_editors: &mut std::collections::HashMap<
        String,
        rust_engine::engine::editor::graph_editor::GraphEditorState,
    >,
    previews: &[(
        String,
        rust_engine::engine::editor::anim_preview::AnimPreview,
    )],
    panel: &mut std::collections::HashMap<
        String,
        rust_engine::engine::editor::anim_graph_preview::AnimGraphPreview,
    >,
) {
    use rust_engine::engine::animation::graph::AnimGraphRuntime;
    use rust_engine::engine::editor::anim_preview::PANEL_INSTANCE_ID;
    for (key, st) in graph_editors.iter_mut() {
        if st.anim_edits.is_empty() {
            continue;
        }
        let edits = std::mem::take(&mut st.anim_edits);
        let Some((_, p)) = previews.iter().find(|(k, _)| k == key) else {
            continue;
        };
        if p.instance_id == PANEL_INSTANCE_ID {
            if let Some(pv) = panel.get_mut(key) {
                for e in &edits {
                    pv.apply(e);
                }
            }
            continue;
        }
        let Some(entity) = hecs::Entity::from_bits(p.instance_id) else {
            continue;
        };
        if let Ok(mut rt) = world.get::<&mut AnimGraphRuntime>(entity) {
            for e in &edits {
                e.apply(&mut rt.params);
            }
        }
    }
}

/// Drive the viewport from every shown blend space tab's preview point
/// (Task 41.5 ticket 05). Binding: the first selected entity with an
/// animation runtime, else the first runtime whose plan blends through this
/// `.blendspace`. Parameters only — `SetFloat` per live axis, every frame
/// the point is set (ADR 0002: never states). The tab's `shown` flag is
/// consumed here so a tab hidden behind another stops driving.
///
/// Not undone: a graph that runs is no part of the scene.
#[cfg(feature = "editor")]
fn drive_blend_space_previews(
    world: &mut hecs::World,
    resources: &rust_engine::engine::ecs::resources::Resources,
    selected: &[u64],
    editors: &mut std::collections::HashMap<
        String,
        rust_engine::engine::editor::blend_space_editor::BlendSpaceEditorState,
    >,
) {
    use rust_engine::engine::animation::graph::{AnimGraphRuntime, BlendSpaceCache};
    use rust_engine::engine::ecs::components::Name;
    use rust_engine::engine::editor::anim_preview::{plan_references_space, AnimParamEdit};
    use rust_engine::engine::editor::blend_space_editor::resolve_blend_space_bind;
    for st in editors.values_mut() {
        // A tab this pass did not draw keeps whatever the pass that drew it
        // decided (docked and float passes both land here every frame).
        if !std::mem::take(&mut st.shown) {
            continue;
        }
        let Some(point) = st.preview_point else {
            st.preview_bound = None;
            continue;
        };
        let space = resources
            .get::<BlendSpaceCache>()
            .and_then(|c| c.peek(&st.path))
            .and_then(Result::ok);
        let runtimes: Vec<(u64, bool)> = world
            .query::<&AnimGraphRuntime>()
            .iter()
            .map(|(e, rt)| {
                (
                    e.to_bits().get(),
                    space
                        .as_ref()
                        .is_some_and(|sp| plan_references_space(&rt.plan, sp)),
                )
            })
            .collect();
        let bound = resolve_blend_space_bind(selected, &runtimes).and_then(hecs::Entity::from_bits);
        st.preview_bound = bound.map(|e| {
            world
                .get::<&Name>(e)
                .map(|n| n.0.clone())
                .unwrap_or_default()
        });
        let Some(entity) = bound else { continue };
        if let Ok(mut rt) = world.get::<&mut AnimGraphRuntime>(entity) {
            for (k, axis) in st.doc.active_axes().iter().enumerate() {
                AnimParamEdit::SetFloat(axis.param_name().to_string(), point[k])
                    .apply(&mut rt.params);
            }
        }
    }
}

/// Forget every recorded session for the instances running `graph_path`.
///
/// Every instance, not just the bound one: the button is next to a chip that
/// names one entity, but the trace it clears is what the *canvas* shows, and
/// switching instances immediately afterwards should not resurrect the tint
/// the user just dismissed.
#[cfg(all(feature = "editor", feature = "graph-scripting"))]
impl App {
    /// Deliver each graph tab's breakpoints and debugger command to the
    /// instance it is bound to (GS-4).
    ///
    /// Runs after the UI for the same reason "Clear trace" does: it writes to
    /// live instances, and the panel borrows are gone by here. One frame of
    /// latency, on both the arm and the command — a person pressing Resume
    /// cannot perceive it, and the alternative is threading `&mut World`
    /// through the layout pass.
    ///
    /// Not undone: breakpoints of graphs that run.
    fn apply_graph_debug(&mut self, plan: &[GraphDebugPlan]) {
        use rust_engine::engine::scripting::trace::arm_debug;
        for tab in plan {
            arm_debug(
                self.core.game_world.hecs_mut(),
                &tab.path,
                tab.instance,
                &tab.armed,
                tab.request,
            );
        }
    }

    // Not undone: what a graph that runs has noted.
    fn clear_graph_traces(&mut self, graph_path: &str) {
        use rust_engine::engine::scripting::{normalize_graph_path, runner::GraphRuntime};
        let want = normalize_graph_path(graph_path);
        for (_, rt) in self
            .core
            .game_world
            .hecs_mut()
            .query_mut::<&mut GraphRuntime>()
        {
            if normalize_graph_path(&rt.graph) == want {
                rt.trace.clear();
            }
        }
    }
}

#[cfg(all(feature = "editor", not(feature = "graph-scripting")))]
impl App {
    fn clear_graph_traces(&mut self, _graph_path: &str) {}
    fn apply_graph_debug(&mut self, _plan: &[GraphDebugPlan]) {}
}

/// A tab's watches in the shape the sidecar stores (GS-3).
#[cfg(feature = "editor")]
fn stored_watches(
    state: &rust_engine::engine::editor::graph_editor::GraphEditorState,
) -> Vec<rust_engine::engine::editor::graph_state_store::StoredWatch> {
    use rust_engine::engine::editor::graph_state_store::StoredWatch;
    state
        .watches
        .iter()
        .map(|w| StoredWatch {
            node: w.node,
            pin: w.pin.clone(),
            output: w.output,
            last: w.last.clone(),
        })
        .collect()
}

/// A tab's breakpoints in the shape the sidecar stores (GS-4).
#[cfg(feature = "editor")]
fn stored_breakpoints(
    state: &rust_engine::engine::editor::graph_editor::GraphEditorState,
) -> Vec<rust_engine::engine::editor::graph_state_store::StoredBreakpoint> {
    use rust_engine::engine::editor::graph_state_store::StoredBreakpoint;
    state
        .breakpoints
        .iter()
        .map(|(node, enabled)| StoredBreakpoint {
            node: *node,
            enabled: *enabled,
        })
        .collect()
}

/// Restore a graph's remembered pan/zoom and bookmarks from the user-local
/// sidecar. With no entry the tab frames its own content on the first draw —
/// landing on an empty corner of a graph you have never opened is a worse
/// default than seeing all of it.
fn restore_graph_ui_state(
    state: &mut rust_engine::engine::editor::graph_editor::GraphEditorState,
    relative: &str,
) {
    use rust_engine::engine::editor::graph_editor::Watch;
    let store = GraphStateStore::load(std::path::Path::new("content"));
    state.bookmarks = store.bookmarks_for(relative);
    // Watches come back with their last value and *no* freshness: a restored
    // chip is residue from a previous session, and pretending it just updated
    // would be the one lie the staleness tag exists to prevent.
    state.watches = store
        .watches_for(relative)
        .into_iter()
        .map(|w| Watch {
            last: w.last,
            ..Watch::new(w.node, &w.pin, w.output)
        })
        .collect();
    // Breakpoints come back exactly as they were left, armed or disabled
    // (GS-4). A mark whose node has since been deleted is dropped rather than
    // kept as an id nothing draws.
    state.breakpoints = store
        .breakpoints_for(relative)
        .into_iter()
        .filter(|b| state.doc.node(b.node).is_some())
        .map(|b| (b.node, b.enabled))
        .collect();
    match store.view_for(relative) {
        Some(v) => state.view = v,
        None => state.frame_all_on_open = true,
    }
}

impl crate::replay::Host for App {
    fn input(&mut self, input: &HostInput) {
        self.handle_input(input);
    }

    fn world_point(&self, world: [f32; 3]) -> Result<[f32; 2], String> {
        self.world_to_viewport(world)
    }

    fn counter(&self, name: &str) -> Option<u64> {
        self.core.output.counter(name)
    }

    fn gui(&self) -> Option<&crate::replay::Gui> {
        Some(&self.crusty_gui)
    }

    fn gui_mut(&mut self) -> Option<&mut crate::replay::Gui> {
        Some(&mut self.crusty_gui)
    }

    fn take_script_error(&mut self) -> Option<String> {
        self.script_error.take()
    }

    /// Onto the queue a window's file drop goes to, which `render` drains.
    fn drop_file(&mut self, path: &std::path::Path) -> Result<(), String> {
        let dropped = WindowEvent::DroppedFile(path.to_path_buf());
        self.crusty_gui.handle_file_event(&dropped);
        Ok(())
    }

    fn file_changed(&mut self, path: &std::path::Path) -> Result<(), String> {
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        self.core.hot_reload.file_changed(&path.to_string_lossy());
        Ok(())
    }

    #[cfg(feature = "editor")]
    fn show_build(&mut self, sample: BuildSample) -> Result<(), String> {
        self.editor.play.build_dialog.show_sample(sample)
    }
}
