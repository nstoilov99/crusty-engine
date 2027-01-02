//! Editor systems and UI panels
//!
//! The runtime is crusty-gui. Legacy panel state (hierarchy,
//! inspector, mesh_editor, input_*, console, asset_browser, dock_layout,
//! profiler, viewport) still lives here and is drawn by the `*_crusty`
//! sibling modules. Retired legacy widgets/renders were removed as part of
//! the editor teardown; see the crusty modules below.

pub mod command_palette;
pub mod dialogs;
pub mod dirty_state;
pub mod icons;
pub mod layout;
pub mod services;
pub mod theme;
pub mod toasts;
pub mod widgets;

#[cfg(feature = "editor")]
mod add_list_crusty;
#[cfg(feature = "editor")]
/// Per-document layouts ticket 03: the Anim Preview dock panel's CPU half —
/// the focused graph's compiled plan on a skeleton of its own.
#[cfg(feature = "editor")]
pub mod anim_graph_preview;
/// Task 41 ticket 06: animation-graph preview data (parameter strip, live
/// state highlight), the animation counterpart of `graph_exec_viz`.
#[cfg(feature = "editor")]
pub mod anim_preview;
#[cfg(feature = "editor")]
pub mod anim_preview_crusty;
pub mod asset_browser;
#[cfg(feature = "editor")]
pub mod asset_browser_crusty;
/// The tabs of assets that need no other panel: materials.
#[cfg(feature = "editor")]
pub mod asset_docs;
#[cfg(feature = "editor")]
mod asset_field_crusty;
mod asset_toolbar_crusty;
#[cfg(feature = "editor")]
pub mod autosave;
/// Task 41.5 ticket 04: the `.blendspace` document editor — state + undo
/// stack here, drawing in `blend_space_editor_crusty`.
pub mod blend_space_editor;
#[cfg(feature = "editor")]
pub mod blend_space_editor_crusty;
/// Ticket 08: the tab's embedded 3D preview — skeleton, clock and pose.
pub mod blend_space_preview;
pub mod build_dialog;
pub mod build_window_crusty;
#[cfg(feature = "editor")]
pub mod command_palette_crusty;
pub mod commands;
#[cfg(feature = "editor")]
pub mod component_help_crusty;
#[cfg(feature = "editor")]
mod component_looks;
mod console;
pub mod console_cmd;
#[cfg(feature = "editor")]
pub mod console_crusty;
#[cfg(feature = "editor")]
pub mod crusty_window;
/// 45-A P8b: the `.curve` document editor — state + undo stack here, drawing
/// in `curve_editor_crusty`. Mirrors the `graph_editor` / `mesh_editor` split.
pub mod curve_editor;
#[cfg(feature = "editor")]
pub mod curve_editor_crusty;
#[cfg(all(feature = "editor", windows))]
pub mod desktop_sampler;
#[cfg(feature = "editor")]
pub mod dialogs_crusty;
#[cfg(feature = "editor")]
pub mod dock_crusty;
mod dock_layout;
#[cfg(feature = "editor")]
mod dock_sizes;
pub mod document;
#[cfg(feature = "editor")]
pub mod document_frame;
/// Generic doc-local undo/redo stack shared by the curve and blend space editors.
pub mod edit_stack;
pub mod editor_prefs;
#[cfg(feature = "editor")]
mod edits;
#[cfg(feature = "editor")]
pub mod field_errors;
pub mod file_menu;
#[cfg(feature = "editor")]
mod form_row_crusty;
pub mod graph_anim_chip;
pub mod graph_anim_edge;
/// Per-document layouts ticket 02: the focused graph's Details and
/// Variables dock panels, thin views over `graph_editor_crusty`'s helpers.
#[cfg(feature = "editor")]
mod graph_bone_figure;
#[cfg(feature = "editor")]
pub mod graph_dock_panels_crusty;
pub mod graph_editor;
#[cfg(feature = "editor")]
pub mod graph_editor_crusty;
/// 45-A P7 execution visualization, document-space. Editor-only by
/// construction: nothing outside the editor has a canvas to draw a pulse on,
/// and a shipped game must not carry the recorder that fills this in.
#[cfg(feature = "editor")]
pub mod graph_exec_viz;
pub mod graph_layout;
#[cfg(feature = "editor")]
mod graph_node_look;
pub mod graph_palette;
#[cfg(feature = "editor")]
pub mod graph_pickers;
pub mod graph_prefs;
#[cfg(feature = "editor")]
mod graph_problems;
pub mod graph_state_store;
mod graph_variable_crusty;
/// The 45-A P6b variables model: declarations, their edits and their undo
/// behavior. Test-only — the panel that drives them is P6c.
#[cfg(test)]
mod graph_variables_tests;
pub mod graph_wire_router;
pub mod ground_edits;
#[cfg(feature = "editor")]
pub mod hierarchy_crusty;
#[cfg(all(test, feature = "editor"))]
mod hierarchy_crusty_tests;
mod hierarchy_panel;
#[cfg(feature = "editor")]
pub mod hints;
pub mod import_dialog;
mod import_name;
#[cfg(feature = "editor")]
mod import_settings;
#[cfg(feature = "editor")]
mod input_binding;
#[cfg(feature = "editor")]
mod input_editors_crusty;
#[cfg(feature = "editor")]
mod input_errors;
mod input_labels;
#[cfg(feature = "editor")]
mod input_modifiers;
#[cfg(feature = "editor")]
mod input_names;
mod input_page;
pub use input_page::InputRename;
#[cfg(feature = "editor")]
pub mod inspector_crusty;
mod inspector_panel;
pub mod instance_look;
#[cfg(feature = "editor")]
mod instance_strip_crusty;
pub mod instances;
pub mod keymap;
#[cfg(feature = "editor")]
mod landscape_crusty;
#[cfg(feature = "editor")]
pub mod layout_menu_crusty;
pub mod local_server;
#[cfg(feature = "editor")]
pub mod main_toolbar_crusty;
pub mod make_prefab;
mod menu_bar;
#[cfg(feature = "editor")]
pub mod menu_bar_crusty;
pub mod mesh_editor;
#[cfg(feature = "editor")]
pub mod mesh_editor_crusty;
mod new_entity;
#[cfg(feature = "editor")]
mod object_values;
#[cfg(feature = "editor")]
mod object_values_crusty;
pub mod paint_edits;
#[cfg(all(test, feature = "editor"))]
mod panel_input_tests;
pub mod path_field;
#[cfg(feature = "editor")]
mod pick_list;
mod picture;
pub mod play_changes_crusty;
pub mod play_edits;
pub mod play_mode;
pub mod play_settings;
#[cfg(feature = "editor")]
pub mod plugin_manager;
pub mod prefab_apply;
mod prefs_pages;
#[cfg(feature = "editor")]
mod preview_stage;
pub mod profiler;
#[cfg(feature = "editor")]
pub mod profiler_crusty;
pub mod project_config;
mod project_pages;
#[cfg(feature = "editor")]
mod property_panel;
#[cfg(feature = "editor")]
mod read_rows;
pub mod recent_scenes;
pub mod relaunch;
mod row_layout;
#[cfg(feature = "editor")]
mod rows;
pub mod scene_pictures;
pub mod scene_tab;
pub mod scene_template;
pub mod sculpt_mode;
#[cfg(feature = "editor")]
mod search_field;
pub mod secondary_kind;
mod selection;
#[cfg(feature = "editor")]
pub mod settings_crusty;
mod settings_history;
mod settings_rows;
mod shortcuts_page;
mod snap;
#[cfg(feature = "editor")]
pub mod start_screen_crusty;
#[cfg(feature = "editor")]
pub mod status_bar_crusty;
#[cfg(feature = "editor")]
pub mod table_csv;
#[cfg(feature = "editor")]
pub mod table_editor;
#[cfg(feature = "editor")]
pub mod table_editor_crusty;
#[cfg(all(test, feature = "editor"))]
mod table_editor_crusty_tests;
#[cfg(all(test, feature = "editor"))]
mod table_editor_tests;
#[cfg(feature = "editor")]
pub mod table_samples;
#[cfg(all(test, feature = "editor"))]
mod test_screen;
#[cfg(feature = "editor")]
pub mod toasts_crusty;
#[cfg(feature = "editor")]
mod value_chip;
pub mod viewport;
#[cfg(feature = "editor")]
pub mod viewport_compass_crusty;
#[cfg(feature = "editor")]
pub mod viewport_crusty;
mod viewport_texture;
mod window_config;
pub mod world_object;

pub use asset_browser::{
    AssetBrowserEvent, AssetBrowserPanel, AssetDragPayload, AssetEventQueue, AssetFilter,
    AssetRegistry, AssetSelection, FolderNode, GpuThumbnailContext, RenameTarget, ScanResult,
    SortCriteria, ThumbnailCache, ViewMode,
};
pub use build_dialog::BuildDialog;
pub use command_palette::{CommandPalette, EditorAction};
pub use commands::*;
pub use console::{ConsoleLog, LogFilter, LogLevel, LogMessage};
pub use console_cmd::ConsoleCommandSystem;
pub use dialogs::{Dialog, DialogActions, DialogButtons, DialogStack};
pub use dirty_state::{normalize_asset_key, DirtyAsset, DirtyState};
pub use dock_layout::*;
#[cfg(feature = "editor")]
pub use edits::{Edits, Targets};
pub use hierarchy_panel::*;
pub use import_dialog::{ImportDialogAction, ImportDialogState, ImportPreview};
pub use inspector_panel::*;
#[cfg(feature = "editor")]
pub use instance_strip_crusty::InstanceEdit;
pub use menu_bar::*;
pub use new_entity::{NewEntity, Placement};
#[cfg(feature = "editor")]
pub use object_values::ObjectPick;
pub use picture::{PictureChange, Playback};
pub use profiler::ProfilerPanel;
pub use scene_tab::{
    DormantScene, SaveAsCommit, SaveAsConflict, SaveAsDialog, SceneId, SceneRegistry,
};
pub use secondary_kind::{AssetDocKind, SecondaryWindowKind};
pub use selection::*;
pub use services::EditorServices;
pub use toasts::{Toast, ToastKind, ToastStack};
pub use viewport::*;
pub use viewport_texture::*;
pub use window_config::*;
pub use world_object::WorldObjectInfo;
