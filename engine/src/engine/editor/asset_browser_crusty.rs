//! Asset Browser panel rendered with crusty-gui.
//!
//! Uses [`AssetBrowserPanel`] (registry, selection, events, rename/delete/
//! drag state) from `asset_browser/`. List-view headers actually sort,
//! Enter confirms the delete dialog, Escape cancels an in-flight drag.

use crate::engine::assets::asset_source::with_slashes;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers, Shortcut};
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    group_digits, paint_chevron, show_tooltip_for, splitter_color, ChevronDirection, EmptyState,
    Label, Note, SectionTitle, Tooltip,
};
use crusty_gui::widgets::{Button, ScrollArea, Splitter, TextEdit};

use super::asset_browser::{
    AssetBrowserEvent, AssetBrowserPanel, AssetDragPayload, BrowserKind, DeleteConfirmation,
    DeleteTarget, DragPayload, Duplicate, FolderNode, RenameTarget, ViewMode,
};
use super::asset_toolbar_crusty::{asset_toolbar, FOLDERS_MIN_W};
use super::dialogs_crusty::confirm_dialog_with;
use super::hierarchy_panel::shorter_name;
use super::icons::{own_colors, paint_icon};
use super::pick_list::{found_text, line_text, name_text};
use super::scene_pictures;
use crate::engine::assets::{AssetId, AssetType};
use crate::engine::utils::file_manager::REVEAL_LABEL;

/// dnd payload carried while an asset card / row is dragged.
pub(crate) struct DragAsset {
    pub(crate) id: AssetId,
    pub(crate) asset_type: AssetType,
    pub(crate) path: PathBuf,
}

/// Whether a prefab is dragged.
pub(crate) fn carries_prefab(ui: &Ui) -> bool {
    let carried = ui.ctx().dnd.peek::<DragAsset>();
    carried.is_some_and(|it| it.asset_type == AssetType::Prefab)
}

/// dnd payload carried while a folder-tree row is dragged.
struct DragFolder {
    path: PathBuf,
    name: String,
}

/// List-view sort state, kept in crusty memory.
#[derive(Clone, Copy)]
struct ListSortState {
    col: u8, // The place of the column in LIST_COLUMNS
    asc: bool,
}

/// Which rename target the inline editor was last focused for, so focus is
/// requested exactly once per rename session.
#[derive(Clone, Copy)]
struct RenameFocusKey(u64);

/// Live text of the inline rename editor.
#[derive(Clone)]
struct RenameBuffer(String);

/// Borrowed asset-browser state.
pub struct AssetBrowserPanelCtx<'a> {
    pub panel: &'a mut AssetBrowserPanel,
    /// GPU-uploaded editor icon set keyed by file stem
    /// (`RenderEvent::RenderThreadReady::crusty_icons`).
    pub icons: &'a HashMap<String, TextureId>,
    /// Whether the keyboard is this panel's: it was the last one clicked.
    pub has_keys: bool,
}

/// Owned per-frame snapshot of one visible asset so rendering can mutate
/// the panel freely.
struct AssetRow {
    id: AssetId,
    name: String,
    label: String,
    kind: Option<BrowserKind>,
    folder_count: Option<usize>,
    asset_type: AssetType,
    size: u64,
    size_str: String,
    modified: SystemTime,
    modified_str: String,
    path: PathBuf,
    thumb: Option<TextureId>,
}

fn hash_key<T: Hash>(t: &T) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

/// Keep the edge in the same family as the icon, even for matching file stems.
pub(super) fn type_color(t: AssetType) -> Color {
    let slot = match t {
        AssetType::Texture => 7,
        AssetType::Material => 9,
        AssetType::Model => 8,
        AssetType::Mesh => 6,
        AssetType::Prefab => 5,
        AssetType::Animation => 10,
        AssetType::Scene => 2,
        AssetType::Audio => 4,
        AssetType::Shader => 3,
        AssetType::Input => 1,
        AssetType::Graph => 0,
        AssetType::Table => 11,
        AssetType::Curve => 4,
        AssetType::AnimGraph => 11,
        AssetType::BlendSpace => 8,
        AssetType::Unknown => return super::theme::neutral().bright,
    };
    super::theme::ramp()[slot].bright
}

/// The name of an asset or a folder in the UI tree: its path under the
/// content directory, which no two of them share. The root is `Content`,
/// as the breadcrumb calls it.
pub(super) fn path_name(path: &std::path::Path) -> String {
    if path.as_os_str().is_empty() {
        return "Content".to_string();
    }
    with_slashes(path)
}

fn format_date(t: SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(t)
        .format("%Y-%m-%d %H:%M")
        .to_string()
}

pub(super) fn truncate_to_width(ui: &mut Ui, text: &str, size: f32, max_w: f32) -> String {
    truncate_to_width_family(ui, text, size, max_w, crusty_gui::text::FontFamily::Ui)
}

fn truncate_to_width_family(
    ui: &mut Ui,
    text: &str,
    size: f32,
    max_w: f32,
    family: crusty_gui::text::FontFamily,
) -> String {
    ui.painter()
        .elide_family(text, size, max_w, Elide::Middle, family)
}

/// How large the pictures are now, for the tooltip of the slider: a low panel has no room for
/// the largest.
#[derive(Clone, Copy)]
pub(super) struct PictureSize(pub f32);

pub(super) fn picture_size_key() -> Id {
    Id::new("ab_picture_size")
}

/// It shows what was found in all folders, and not one of them.
pub(super) fn searches(panel: &AssetBrowserPanel) -> bool {
    !panel.search_text.is_empty() || !panel.type_filter.is_empty()
}

/// What the panel shows, files and folders: "3 files, 16 folders".
fn shown_count((files, folders): (usize, usize)) -> String {
    let some = |count: usize, one: &str| {
        let more = if count == 1 { "" } else { "s" };
        format!("{} {one}{more}", group_digits(count as u64))
    };
    match (files, folders) {
        (_, 0) => some(files, "file"),
        (0, _) => some(folders, "folder"),
        _ => format!("{}, {}", some(files, "file"), some(folders, "folder")),
    }
}

/// What a folder says beside its name.
fn folder_note(count: usize) -> String {
    match count {
        0 => "Empty".into(),
        _ => format!("({})", group_digits(count as u64)),
    }
}

fn item_count(count: usize) -> String {
    match count {
        0 => "Empty".into(),
        1 => "1 item".into(),
        _ => format!("{} items", group_digits(count as u64)),
    }
}

/// Draw the asset browser into the dock tab's content rect (physical pixels).
pub fn asset_browser_panel(ui: &mut Ui, tab_rect: Rect, ctx: AssetBrowserPanelCtx) {
    let rect = tab_rect;
    let opts = UiOptions {
        padding: Vec2::new(0.0, 0.0),
        spacing: 0.0,
    };
    ui.run_at(
        rect,
        Direction::TopDown,
        Id::new("engine_asset_browser_panel"),
        opts,
        |ui| {
            let AssetBrowserPanelCtx {
                panel,
                icons,
                has_keys,
            } = ctx;
            panel.process_rescan();
            if !has_keys
                || ui.ctx().input.pointer_pressed
                || ui.ctx().input.right_pressed
                || ui.ctx().text_focused()
            {
                ui.ctx_mut()
                    .memory
                    .data_remove::<Option<AssetId>>(Id::new("asset_keyboard_focus"));
            }

            // ── snapshot the visible assets ─────────────────────────────
            let sort_id = Id::new("ab_list_sort");
            let sort = ui
                .ctx()
                .memory
                .data_get::<ListSortState>(sort_id)
                .copied()
                .unwrap_or(ListSortState { col: 0, asc: true });
            ui.ctx_mut().memory.data_insert(sort_id, sort);

            let filter = panel.build_filter();
            let mut rows: Vec<AssetRow> = Vec::new();
            {
                let AssetBrowserPanel {
                    registry,
                    type_filter,
                    thumbnails,
                    ..
                } = &mut *panel;
                let assets = registry.query(&filter);
                for meta in assets {
                    let kind = BrowserKind::of_file(registry, meta);
                    if !type_filter.is_empty() && !type_filter.contains(&kind) {
                        continue;
                    }
                    rows.push(AssetRow {
                        id: meta.id,
                        name: meta.display_name.clone(),
                        folder_count: None,
                        label: meta.filename().to_owned(),
                        kind: Some(kind),
                        asset_type: meta.asset_type,
                        size: meta.file_size,
                        size_str: meta.formatted_size(),
                        modified: meta.last_modified,
                        modified_str: format_date(meta.last_modified),
                        path: meta.path.clone(),
                        thumb: thumbnails.crusty_texture_id(meta),
                    });
                }
            }
            if panel.view_mode == ViewMode::List {
                sort_rows(&mut rows, sort);
            }
            if !panel.search_text.is_empty() {
                let query = panel.search_text.to_lowercase();
                rows.sort_by_key(|row| !row.label.to_lowercase().contains(&query));
            }
            let visible_ids: Vec<AssetId> = rows.iter().map(|r| r.id).collect();
            let tree = panel.registry.folder_tree();
            if !filter.include_subfolders {
                let folder = panel
                    .current_folder
                    .ancestors()
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .skip(1)
                    .try_fold(&*tree, |node, path| {
                        node.children.iter().find(|f| f.path == path)
                    });
                if let Some(folder) = folder {
                    rows.splice(
                        0..0,
                        folder.children.iter().map(|f| {
                            let count = f.item_count;
                            let modified = panel
                                .registry
                                .root_path()
                                .join(&f.path)
                                .metadata()
                                .and_then(|m| m.modified())
                                .unwrap_or(SystemTime::UNIX_EPOCH);
                            AssetRow {
                                id: AssetId::from_path(&with_slashes(&f.path)),
                                name: f.name.clone(),
                                label: f.name.clone(),
                                kind: None,
                                folder_count: Some(count),
                                asset_type: AssetType::Unknown,
                                size: 0,
                                size_str: item_count(count),
                                modified,
                                modified_str: if modified == SystemTime::UNIX_EPOCH {
                                    String::new()
                                } else {
                                    format_date(modified)
                                },
                                path: f.path.clone(),
                                thumb: None,
                            }
                        }),
                    );
                }
            }
            let counts = (visible_ids.len(), rows.len() - visible_ids.len());
            let shows_folders = panel.show_folders && rect.width() >= FOLDERS_MIN_W;
            panel.forget_hidden(&visible_ids);

            let can_open_import = panel.import_path.is_none();
            if can_open_import {
                handle_keyboard(ui, panel, &visible_ids, has_keys);
            }

            // ── chrome ──────────────────────────────────────────────────
            asset_toolbar(ui, panel, icons, &shown_count(counts));
            duplicate_notice(ui, panel);

            // Its field is in the tree. Without that, nobody could end it, and it would
            // hold back every key of the panel.
            if !shows_folders && matches!(panel.renaming, Some(RenameTarget::Folder { .. })) {
                panel.renaming = None;
                ui.ctx_mut().clear_focus();
            }

            // paint the folder/grid area on the inner-panel fill
            // (surface[1]); only the toolbar keeps the tab fill.
            let content_top = ui.cursor().y;
            let panel_fill = ui.style().palette.panel;
            ui.painter().rect_filled(
                Rect::from_min_max(Pos2::new(rect.min.x, content_top), rect.max),
                0.0,
                panel_fill,
            );

            // ── content: folder tree + asset views ──────────────────────
            // Splitter takes two closures; both need &mut panel, so pass it
            // through a RefCell (the closures run strictly one after the
            // other inside `show`).
            if shows_folders {
                let cell = std::cell::RefCell::new(&mut *panel);
                ui.name_next("split");
                Splitter::horizontal("asset_browser_split")
                    // So wide that the names have their counts beside them.
                    .default_ratio((FOLDERS_W / rect.width().max(1.0)).clamp(0.1, 0.5))
                    .min_sizes(120.0, 200.0)
                    .show(
                        ui,
                        |ui| {
                            render_folder_pane(ui, &mut cell.borrow_mut(), icons, &tree);
                        },
                        |ui| {
                            let panel = &mut cell.borrow_mut();
                            render_content(ui, panel, icons, &rows, &visible_ids, true);
                        },
                    );
            } else {
                render_content(ui, panel, icons, &rows, &visible_ids, false);
            }

            render_delete_confirmation(ui, panel, icons);
            super::asset_toolbar_crusty::import_file(ui, panel, can_open_import, icons);
            sync_drag_payload(ui, panel);
        },
    );
}

fn sort_rows(rows: &mut [AssetRow], sort: ListSortState) {
    rows.sort_by(|a, b| {
        let ord = match sort.col {
            1 => a.kind().cmp(b.kind()),
            2 => a.path.parent().cmp(&b.path.parent()),
            3 => a.size.cmp(&b.size),
            4 => a.modified.cmp(&b.modified),
            _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        };
        if sort.asc {
            ord
        } else {
            ord.reverse()
        }
    });
}

// ─── keyboard ───────────────────────────────────────────────────────────

fn handle_keyboard(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    visible: &[AssetId],
    has_keys: bool,
) {
    // The rename TextEdit handles Enter/Escape itself.
    if panel.renaming.is_some() {
        if ui.ctx().input.key_pressed(Key::Escape) {
            panel.renaming = None;
            panel.delete_confirmation = None;
        }
        return;
    }
    // Skip while a text field (search / console) has focus.
    if ui.ctx().memory.focused_widget.is_some() {
        return;
    }

    // Delete dialog owns the keyboard while open: Enter confirms
    // (improvement), Escape cancels.
    if panel.delete_confirmation.is_some() {
        if ui.ctx().input.key_pressed(Key::Enter) {
            confirm_delete(panel);
        } else if ui.ctx().input.key_pressed(Key::Escape) {
            panel.delete_confirmation = None;
        }
        return;
    }

    if !has_keys {
        return;
    }

    if ui.ctx().input.key_pressed(Key::Enter) {
        if let Some(id) = panel.selection.primary() {
            panel.events.push(AssetBrowserEvent::AssetOpened { id });
        }
    }

    if ui.ctx().input.key_pressed(Key::Delete) {
        if let Some(id) = panel.selection.primary() {
            if let Some(meta) = panel.registry.get(id) {
                let path = meta.path.clone();
                let target = DeleteTarget::Asset { id, path };
                let question = DeleteConfirmation::new(target, 1);
                panel.delete_confirmation = Some(question);
            }
        } else if !panel.current_folder.as_os_str().is_empty() {
            let full_path = panel.registry.root_path().join(&panel.current_folder);
            if full_path.exists() {
                let file_count = std::fs::read_dir(&full_path)
                    .map(|entries| entries.count())
                    .unwrap_or(0);
                let target = DeleteTarget::Folder {
                    path: panel.current_folder.clone(),
                    is_empty: file_count == 0,
                };
                let question = DeleteConfirmation::new(target, file_count);
                panel.delete_confirmation = Some(question);
            }
        }
    }

    if ui.ctx().input.key_pressed(Key::F(2)) {
        if let Some(id) = panel.selection.primary() {
            if let Some(meta) = panel.registry.get(id) {
                panel.renaming = Some(RenameTarget::Asset {
                    id,
                    current_name: meta.display_name.clone(),
                });
            }
        } else if !panel.current_folder.as_os_str().is_empty() {
            let folder_name = panel
                .current_folder
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if !folder_name.is_empty() {
                panel.renaming = Some(RenameTarget::Folder {
                    path: panel.current_folder.clone(),
                    current_name: folder_name,
                });
            }
        }
    }

    // Escape priority chain: drag → search → selection (the dialog case
    // returned above).
    if ui.ctx().input.key_pressed(Key::Escape) {
        if ui.ctx().dnd.holds::<DragAsset>() || ui.ctx().dnd.holds::<DragFolder>() {
            ui.ctx_mut().dnd.clear();
            panel.drag_payload = None;
        } else if !panel.search_text.is_empty() {
            panel.search_text.clear();
        } else if !panel.selection.is_empty() {
            panel.selection.clear();
            panel.events.push(AssetBrowserEvent::SelectionCleared);
        }
    }

    if ui.ctx().input.key_pressed(Key::Backspace) && !panel.current_folder.as_os_str().is_empty() {
        if let Some(parent) = panel.current_folder.parent() {
            let parent_path = parent.to_path_buf();
            panel.current_folder = parent_path.clone();
            panel
                .events
                .push(AssetBrowserEvent::FolderChanged { path: parent_path });
        }
    }

    if ui.ctx().input.key_pressed(Key::F(5)) {
        panel.request_rescan();
    }

    if visible.is_empty() {
        return;
    }

    if ui
        .ctx_mut()
        .input
        .consume_shortcut(Shortcut::ctrl(Key::Char('d')))
    {
        if let Some(id) = panel.selection.primary() {
            duplicate(ui, panel, id);
        }
    }
    if ui.ctx().input.key_pressed(Key::ArrowDown) {
        if let Some(primary) = panel.selection.primary() {
            if let Some(idx) = visible.iter().position(|&id| id == primary) {
                if idx + 1 < visible.len() {
                    panel.selection.select(visible[idx + 1]);
                }
            }
        } else {
            panel.selection.select(visible[0]);
        }
    }
    if ui.ctx().input.key_pressed(Key::ArrowUp) {
        if let Some(primary) = panel.selection.primary() {
            if let Some(idx) = visible.iter().position(|&id| id == primary) {
                if idx > 0 {
                    panel.selection.select(visible[idx - 1]);
                }
            }
        } else {
            panel.selection.select(visible[visible.len() - 1]);
        }
    }
    let keyboard = Id::new("asset_keyboard_focus");
    if ui.ctx().input.key_pressed(Key::ArrowDown) || ui.ctx().input.key_pressed(Key::ArrowUp) {
        panel.scrolls_to = panel.selection.primary();
        ui.ctx_mut().memory.data_insert(keyboard, panel.scrolls_to);
    }
    if ui
        .ctx_mut()
        .input
        .consume_shortcut(Shortcut::ctrl(Key::Char('a')))
    {
        for &id in visible {
            panel.selection.add(id);
        }
    }
}

// ─── inline rename editor ───────────────────────────────────────────────

enum RenameResult {
    Pending,
    Commit(String),
    Cancel,
}

fn rename_edit(ui: &mut Ui, rect: Rect, current_name: &str, key: u64, edit_id: Id) -> RenameResult {
    let fid = Id::new("ab_rename_focus");
    let bid = Id::new("ab_rename_buf");
    let prev = ui.ctx().memory.data_get::<RenameFocusKey>(fid);
    let request = prev.map(|k| k.0) != Some(key);
    ui.ctx_mut().memory.data_insert(fid, RenameFocusKey(key));

    let mut buf = if request {
        current_name.to_string()
    } else {
        ui.ctx()
            .memory
            .data_get::<RenameBuffer>(bid)
            .map(|b| b.0.clone())
            .unwrap_or_else(|| current_name.to_string())
    };

    let (out, _) = ui.run_at(
        rect,
        Direction::TopDown,
        edit_id,
        UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        },
        |ui| {
            ui.name_next("rename");
            TextEdit::new(&mut buf)
                .width(rect.width())
                .height(rect.height())
                .request_focus(request)
                .show_full(ui)
        },
    );
    let result = if out.submitted {
        RenameResult::Commit(buf.clone())
    } else if out.cancelled {
        RenameResult::Cancel
    } else if !out.focused && !request {
        RenameResult::Commit(buf.clone())
    } else {
        RenameResult::Pending
    };
    ui.ctx_mut().memory.data_insert(bid, RenameBuffer(buf));
    result
}

fn commit_asset_rename(panel: &mut AssetBrowserPanel, id: AssetId, new_name: String) {
    let new_name = new_name.trim().to_string();
    if let Some(meta) = panel.registry.get(id) {
        let old_name = meta.display_name.clone();
        if !new_name.is_empty() && new_name != old_name {
            panel.events.push(AssetBrowserEvent::AssetRenamed {
                id,
                old_name,
                new_name,
            });
        }
    }
    panel.renaming = None;
}

fn commit_folder_rename(panel: &mut AssetBrowserPanel, old_path: PathBuf, new_name: String) {
    let new_name = new_name.trim().to_string();
    let current = old_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if !new_name.is_empty() && new_name != current {
        let new_path = match old_path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.join(&new_name),
            _ => PathBuf::from(&new_name),
        };
        panel
            .events
            .push(AssetBrowserEvent::FolderRenamed { old_path, new_path });
    }
    panel.renaming = None;
}

// ─── folder tree pane ───────────────────────────────────────────────────

fn render_folder_pane(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    tree: &FolderNode,
) {
    ui.add_space(4.0);
    // Whole rows, and some air below the last one.
    let height = ui.available_size().y;
    let row_h = match height < LOW_TREE {
        true => LOW_FOLDER_ROW_H,
        false => FOLDER_ROW_H,
    };
    let rows = ((height - BOTTOM) / row_h).floor();
    // Another folder is open: its row comes into view, once.
    let opened = Id::new("ab_tree_folder");
    let last = ui.ctx().memory.data_get::<PathBuf>(opened);
    let is_new = last.is_some_and(|it| *it != panel.current_folder);
    let folder = panel.current_folder.clone();
    ui.ctx_mut().memory.data_insert(opened, folder);
    ui.named("folders", |ui| {
        ScrollArea::new(rows.max(1.0) * row_h)
            .rows(row_h)
            .auto_shrink(false)
            .inset(0.0)
            .spacing(0.0)
            .show(ui, |ui| {
                render_folder_node(ui, panel, icons, tree, (0, row_h), is_new);
            });
    });
}

/// Below the last row of the folders and of the files.
const BOTTOM: f32 = 4.0;
const FOLDER_ROW_H: f32 = 22.0;
/// In a low panel, where each row that is in sight counts.
const LOW_FOLDER_ROW_H: f32 = 20.0;
const LOW_TREE: f32 = 200.0;
/// How wide the tree is before somebody drags its edge.
const FOLDERS_W: f32 = 184.0;
const FOLDER_INDENT: f32 = 16.0;

fn render_folder_node(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    node: &FolderNode,
    (depth, row_h): (usize, f32),
    reveals: bool,
) {
    let is_root = node.path.as_os_str().is_empty();
    let has_children = !node.children.is_empty();
    let is_expanded = panel.folder_expanded.contains(&node.path);
    let is_selected = panel.current_folder == node.path;
    let is_renaming = matches!(
        &panel.renaming,
        Some(RenameTarget::Folder { path, .. }) if *path == node.path
    );

    let width = ui.available().width();
    let row_rect = ui.allocate(Vec2::new(width, row_h));
    if reveals && is_selected {
        ui.scroll_to(row_rect);
    }
    let clip = ui.clip_rect();
    let visible = row_rect.max.y >= clip.min.y && row_rect.min.y <= clip.max.y;

    if visible {
        let indent = depth as f32 * FOLDER_INDENT;
        let left = row_rect.min.x + 4.0;
        let center_y = row_rect.center().y;
        let row_id = Id::new("ab_folder_row").with(hash_key(&node.path));

        // Interaction rect excludes the chevron column, like the historical tree.
        let body_rect = Rect::from_min_max(
            Pos2::new(left + indent + FOLDER_INDENT, row_rect.min.y),
            row_rect.max,
        );
        if ui.ctx().recording() {
            ui.name_next(&path_name(&node.path));
        }
        let resp = ui.interact(row_id, body_rect);
        // The row holds its chevron, its rename field and its menu, to the
        // end of this block: `<path>/expand`, `<path>/context/Rename`.
        ui.record_scope(row_id, WidgetKind::TreeNode, &node.name, body_rect, |n| {
            n.checked = Some(is_selected)
        });

        let dragging_self = ui
            .ctx()
            .dnd
            .peek::<DragFolder>()
            .is_some_and(|d| d.path == node.path);

        // Drop-target highlight (assets always, folders when valid).
        let folder_drop_valid = ui
            .ctx()
            .dnd
            .peek::<DragFolder>()
            .is_some_and(|d| d.path != node.path && !node.path.starts_with(&d.path));
        let asset_hover = ui.dnd_hovering::<DragAsset>(row_rect);
        let folder_hover = folder_drop_valid && ui.dnd_hovering::<DragFolder>(row_rect);
        let style = ui.style();
        if asset_hover || folder_hover {
            // Drop-into: 1px accent border, never repaint the row fill.
            ui.painter().rect_stroke(
                row_rect,
                2.0,
                style.metrics.border,
                style.palette.accent_active,
            );
        } else if is_selected {
            ui.painter().selected_row(row_rect, 2.0, &style);
        } else if resp.hovered && !is_renaming {
            ui.painter()
                .hovered_row(row_rect, style.rounding.small, &style);
        }
        if dragging_self {
            ui.painter()
                .rect_filled(row_rect, 2.0, style.palette.window.with_alpha(0.55));
        }

        // Chevron.
        if has_children {
            let ch_rect = Rect::from_min_size(
                Pos2::new(left + indent - 4.0, row_rect.min.y),
                Vec2::splat(row_h),
            );
            ui.name_next("expand");
            let ch_resp = ui.interact(row_id.with("chevron"), ch_rect);
            if let Some(n) = ui.record(row_id.with("chevron"), WidgetKind::Toggle, "", ch_rect) {
                n.checked = Some(is_expanded);
            }
            let color = if ch_resp.hovered {
                style.palette.text
            } else {
                style.palette.text_secondary
            };
            paint_chevron(
                ui.painter().paint_mut(),
                ch_rect.center(),
                3.5,
                1.5,
                ChevronDirection::disclosure(is_expanded),
                color,
            );
            if ch_resp.hovered {
                ui.tooltip_for(ch_rect, if is_expanded { "Close" } else { "Open" });
            }
            if ch_resp.clicked {
                if is_expanded {
                    panel.folder_expanded.remove(&node.path);
                } else {
                    panel.folder_expanded.insert(node.path.clone());
                }
            }
        }

        // Folder icon.
        let icon_stem = if is_expanded && has_children {
            "folder-open"
        } else {
            "folder"
        };
        let icon_x = left + indent + FOLDER_INDENT + 2.0;
        let icon_rect = Rect::from_min_size(Pos2::new(icon_x, center_y - 8.0), Vec2::splat(16.0));
        if let Some(&tex) = icons.get(icon_stem) {
            paint_icon(ui, tex, icon_rect.center(), 16.0, own_colors(false));
        }

        // Name / rename editor.
        let label_x = icon_rect.max.x + 6.0;
        if is_renaming {
            let edit_rect = Rect::from_min_max(
                Pos2::new(label_x, row_rect.min.y + 1.0),
                Pos2::new(
                    (label_x + 100.0).min(row_rect.max.x - 2.0),
                    row_rect.max.y - 1.0,
                ),
            );
            let current_name = node.name.clone();
            match rename_edit(
                ui,
                edit_rect,
                &current_name,
                hash_key(&("folder", &node.path)),
                row_id.with("rename"),
            ) {
                RenameResult::Commit(new_name) => {
                    commit_folder_rename(panel, node.path.clone(), new_name);
                }
                RenameResult::Cancel => panel.renaming = None,
                RenameResult::Pending => {}
            }
        } else {
            let body = style.fonts.body;
            let font = if is_selected {
                FontFamily::Medium
            } else {
                FontFamily::Ui
            };
            // The bar above says how many are in the one that is open.
            let note = match is_root {
                true => String::new(),
                false => folder_note(node.item_count),
            };
            let note_w = ui.painter().measure_text(&note, body, None).x;
            let room = row_rect.max.x - label_x - 3.0;
            let text = truncate_to_width_family(ui, &node.name, body, room - note_w - 6.0, font);
            let sz = ui.painter().measure_text_family(&text, body, None, font);
            let note_x = label_x + sz.x + 6.0;
            line_text(
                ui,
                note_x,
                row_rect,
                note_w + 1.0,
                &note,
                style.palette.text_secondary,
            );
            ui.painter().text_family(
                Pos2::new(label_x, center_y - sz.y * 0.5),
                &text,
                body,
                style.palette.text,
                None,
                font,
            );
        }

        // Drag source (non-root only).
        if !is_root && !is_renaming {
            let path = node.path.clone();
            let name = node.name.clone();
            ui.dnd_drag_source(row_id, body_rect, node.name.clone(), move || DragFolder {
                path,
                name,
            });
        }

        // Drops.
        if let Some(drag) = ui.dnd_drop_target::<DragAsset>(row_rect) {
            panel.events.push(AssetBrowserEvent::AssetMoved {
                id: drag.id,
                old_path: drag.path.clone(),
                new_path: node.path.join(drag.path.file_name().unwrap_or_default()),
            });
            panel.drag_payload = None;
        }
        if folder_drop_valid {
            if let Some(drag) = ui.dnd_drop_target::<DragFolder>(row_rect) {
                panel.events.push(AssetBrowserEvent::FolderMoved {
                    old_path: drag.path.clone(),
                    new_path: node.path.join(&drag.name),
                });
                panel.drag_payload = None;
            }
        }

        // Click navigation / double-click expand toggle.
        if !is_renaming && resp.clicked {
            panel.current_folder = node.path.clone();
            panel.events.push(AssetBrowserEvent::FolderChanged {
                path: node.path.clone(),
            });
        }
        if resp.double_clicked(ui) && has_children {
            if is_expanded {
                panel.folder_expanded.remove(&node.path);
            } else {
                panel.folder_expanded.insert(node.path.clone());
            }
        }

        if resp.hovered && !ui.ctx().dnd.is_dragging() {
            ui.tooltip_for(
                body_rect,
                &format!(
                    "{} · {} assets ({} total)",
                    node.name, node.asset_count, node.total_asset_count
                ),
            );
        }

        // Context menu.
        let ctx_path = node.path.clone();
        let ctx_name = node.name.clone();
        let mut create = None;
        let mut rename = false;
        let mut reveal = false;
        let mut refresh = false;
        let mut delete = false;
        ui.context_menu_for(("ab_folder_ctx", hash_key(&node.path)), body_rect, |ui| {
            create = create_submenu(ui, icons);
            if !is_root {
                if ui.menu_item_shortcut("Rename", "F2", true) {
                    rename = true;
                }
                ui.separator();
            } else {
                ui.separator();
            }
            if ui.menu_item(REVEAL_LABEL) {
                reveal = true;
            }
            refresh = ui.menu_item_shortcut("Refresh", "F5", true);
            if !is_root {
                ui.separator();
                if ui.menu_item_danger("Delete", Some("Del"), None) {
                    delete = true;
                }
            }
        });
        if let Some(choice) = create {
            push_create_event(panel, choice, ctx_path.clone());
        }
        if rename {
            panel.renaming = Some(RenameTarget::Folder {
                path: ctx_path.clone(),
                current_name: ctx_name,
            });
        }
        if reveal {
            panel
                .events
                .push(AssetBrowserEvent::RevealFolderInExplorer {
                    path: ctx_path.clone(),
                });
        }
        if refresh {
            panel.request_rescan();
        }
        if delete {
            let full_path = panel.registry.root_path().join(&ctx_path);
            let file_count = std::fs::read_dir(&full_path)
                .map(|entries| entries.count())
                .unwrap_or(0);
            let target = DeleteTarget::Folder {
                path: ctx_path,
                is_empty: file_count == 0,
            };
            let question = DeleteConfirmation::new(target, file_count);
            panel.delete_confirmation = Some(question);
        }
        ui.end_scope();
    }

    if is_expanded {
        for child in &node.children {
            render_folder_node(ui, panel, icons, child, (depth + 1, row_h), reveals);
        }
    }
}

// ─── content: shared click handling ─────────────────────────────────────

fn handle_asset_click(ui: &Ui, panel: &mut AssetBrowserPanel, id: AssetId, visible: &[AssetId]) {
    let mods = ui.ctx().input.modifiers;
    if mods.contains(Modifiers::CTRL) {
        panel.selection.toggle(id);
    } else if mods.contains(Modifiers::SHIFT) {
        panel.selection.select_range(visible, id);
    } else {
        panel.selection.select(id);
    }
    panel.events.push(AssetBrowserEvent::AssetSelected { id });
}

pub(super) const CREATE_ENTRIES: [Option<AssetType>; 8] = [
    None,
    Some(AssetType::Scene),
    Some(AssetType::Material),
    Some(AssetType::Graph),
    Some(AssetType::AnimGraph),
    Some(AssetType::BlendSpace),
    Some(AssetType::Curve),
    Some(AssetType::Table),
];

/// Keep the same menu hit area and checkbox as other menus. Reserve the
/// first 22 pixels after its mark for the file icon.
pub(super) fn type_item(
    ui: &mut Ui,
    icons: &HashMap<String, TextureId>,
    kind: Option<BrowserKind>,
    checked: Option<&mut bool>,
) -> bool {
    let name = kind.map_or("Folder", |ty| ty.name);
    let stem = kind.map_or("folder", |ty| ty.icon);
    let at = ui.cursor();
    let style = ui.style();
    let inset = if checked.is_some() {
        style.sizes.checkbox + style.spacing.box_label_gap
    } else {
        0.0
    };
    let pos = at + Vec2::new(18.0 + inset, style.metrics.control_height * 0.5);
    ui.name_next(name);
    let hit = if let Some(value) = checked {
        ui.menu_check("", None, value)
    } else {
        ui.menu_item("")
    };
    if let Some(&icon) = icons.get(stem) {
        paint_icon(ui, icon, pos, 16.0, own_colors(false));
    }
    ui.painter().text(
        pos + Vec2::new(14.0, -style.fonts.body * 0.625),
        name,
        style.fonts.body,
        style.palette.text,
        None,
    );
    hit
}

/// `New ▸` submenu shared by the folder-tree and grid-background menus.
/// Returns the picked entry (`Some(None)` = folder) on the click frame.
fn create_submenu(ui: &mut Ui, icons: &HashMap<String, TextureId>) -> Option<Option<AssetType>> {
    let mut picked = None;
    ui.submenu_width("New", 210.0, |ui| {
        for ty in CREATE_ENTRIES {
            if type_item(ui, icons, ty.map(BrowserKind::of_type), None) {
                picked = Some(ty);
            }
        }
    });
    picked
}

pub(super) fn push_create_event(
    panel: &mut AssetBrowserPanel,
    choice: Option<AssetType>,
    parent_path: PathBuf,
) {
    panel.events.push(match choice {
        None => AssetBrowserEvent::CreateFolder { parent_path },
        Some(asset_type) => AssetBrowserEvent::CreateAsset {
            asset_type,
            parent_path,
        },
    });
}

/// Right-click on empty content space: create into the current folder or
/// reveal it. `rect` is empty while a row is under the pointer so the row's
/// own menu wins; an already-open menu keeps drawing regardless.
fn background_context_menu(
    ui: &mut Ui,
    icons: &HashMap<String, TextureId>,
    panel: &mut AssetBrowserPanel,
    rect: Rect,
) {
    let mut create = None;
    let mut reveal = false;
    let mut refresh = false;
    ui.context_menu_for("ab_bg_ctx", rect, |ui| {
        create = create_submenu(ui, icons);
        ui.separator();
        if ui.menu_item(REVEAL_LABEL) {
            reveal = true;
        }
        refresh = ui.menu_item_shortcut("Refresh", "F5", true);
    });
    if refresh {
        panel.request_rescan();
    }
    let folder = panel.current_folder.clone();
    if let Some(choice) = create {
        push_create_event(panel, choice, folder.clone());
    }
    if reveal {
        panel
            .events
            .push(AssetBrowserEvent::RevealFolderInExplorer { path: folder });
    }
}

fn duplicate(ui: &mut Ui, panel: &mut AssetBrowserPanel, id: AssetId) {
    let Some(asset) = panel.registry.get(id) else {
        return;
    };
    let copy = Duplicate::make(panel.registry.root_path(), &asset.path)
        .map_err(|e| format!("Couldn’t duplicate asset · {e}"));
    if let Ok(created) = &copy {
        panel.select_copy(created.path.clone());
    }
    ui.ctx_mut().memory.data_insert(Id::new("asset copy"), copy);
}

fn duplicate_notice(ui: &mut Ui, panel: &mut AssetBrowserPanel) {
    let id = Id::new("asset copy");
    let Some(mut copy) = ui
        .ctx_mut()
        .memory
        .data_remove::<Result<Duplicate, String>>(id)
    else {
        return;
    };
    let style = ui.style();
    let mut undo = false;
    let mut close = false;
    ui.row(style.metrics.control_height, |ui| {
        ui.set_spacing(4.0);
        ui.add_space(4.0);
        let message = match &copy {
            Ok(copy) => format!(
                "Created {}",
                copy.path.file_stem().unwrap_or_default().to_string_lossy()
            ),
            Err(e) => e.clone(),
        };
        let shown = truncate_to_width(
            ui,
            &message,
            style.fonts.body,
            ui.available_size().x - if copy.is_ok() { 144.0 } else { 77.0 },
        );
        let r = Label::new(shown).show(ui);
        ui.tooltip_for(r.rect, &message);
        if copy.is_ok() {
            undo = Button::new("Undo")
                .tooltip("Undo Duplicate")
                .show(ui)
                .clicked;
        }
        close = Button::new("Dismiss").ghost().show(ui).clicked;
    });
    if undo {
        if let Ok(created) = copy {
            panel.renaming = None;
            panel.request_rescan();
            match created.undo(panel.registry.root_path()) {
                Ok(()) => return,
                Err(e) => copy = Err(format!("Couldn’t undo · {e}")),
            }
        }
    }
    if !close {
        ui.ctx_mut().memory.data_insert(id, copy);
    }
}

/// Context menu shared by grid cards and list rows.
fn asset_context_menu(ui: &mut Ui, panel: &mut AssetBrowserPanel, row: &AssetRow, rect: Rect) {
    let mut open = false;
    let mut rename = false;
    let mut reveal = false;
    let mut delete = false;
    let mut events = false;
    let mut reimport = false;
    let mut variant = false;
    let mut copy = false;
    if ui.contains_pointer(rect) && ui.ctx().input.right_pressed {
        panel.selection.select(row.id);
        panel
            .events
            .push(AssetBrowserEvent::AssetSelected { id: row.id });
    }
    let is_source = row.asset_type == AssetType::Model;
    let has_clips = panel.registry.has_clips(&row.path);
    ui.context_menu_for(("ab_asset_ctx", hash_key(&row.id)), rect, |ui| {
        if ui.menu_item_shortcut("Open", "Enter", true) {
            open = true;
        }
        if has_clips && ui.menu_item("Open Animation") {
            events = true;
        }
        if row.asset_type == AssetType::Prefab && ui.menu_item("Create Prefab Variant") {
            variant = true;
        }
        if ui.menu_item_shortcut("Rename", "F2", true) {
            rename = true;
        }
        copy = ui.menu_item_shortcut("Duplicate", "Ctrl+D", true);
        if is_source && ui.menu_item("Reimport") {
            reimport = true;
        }
        reveal = ui.menu_item(REVEAL_LABEL);
        if ui.menu_item("Copy Path") {
            crusty_gui::clipboard::set_text(with_slashes(&row.path));
        }
        ui.separator();
        if ui.menu_item_danger("Delete", Some("Del"), None) {
            delete = true;
        }
    });
    if open {
        panel
            .events
            .push(AssetBrowserEvent::AssetOpened { id: row.id });
    }
    if copy {
        duplicate(ui, panel, row.id);
    }
    if events {
        let path = row.path.clone();
        panel.events.push(AssetBrowserEvent::ClipsOpened { path });
    }
    if reimport {
        let path = row.path.clone();
        panel.events.push(AssetBrowserEvent::Reimport { path });
    }
    if variant {
        let path = row.path.clone();
        panel.events.push(AssetBrowserEvent::CreateVariant { path });
    }
    if rename {
        panel.renaming = Some(RenameTarget::Asset {
            id: row.id,
            current_name: row.name.clone(),
        });
    }
    if reveal {
        panel.events.push(AssetBrowserEvent::RevealInExplorer {
            path: row.path.clone(),
        });
    }
    if delete {
        let target = DeleteTarget::Asset {
            id: row.id,
            path: row.path.clone(),
        };
        let question = DeleteConfirmation::new(target, 1);
        panel.delete_confirmation = Some(question);
    }
}

impl AssetRow {
    fn kind(&self) -> &'static str {
        self.kind.map_or("Folder", |kind| kind.name)
    }

    /// Where it is, as the path above the files says it.
    fn folder(&self) -> String {
        path_name(self.path.parent().unwrap_or(Path::new("")))
    }

    fn icon(&self) -> &'static str {
        self.kind.map_or("folder", |kind| kind.icon)
    }
}

fn asset_tooltip(ui: &mut Ui, row: &AssetRow, rect: Rect) {
    let meta = match row.folder_count {
        Some(n) => format!("Folder · {}", item_count(n)),
        None => format!("{} · {} · {}", row.kind(), row.size_str, row.modified_str),
    };
    let tip = Tooltip::new(&row.label)
        .meta(meta)
        .path(with_slashes(&row.path));
    if keyboard_focus(ui, row) {
        tip.show_focused(ui, rect);
    } else {
        tip.show_for(ui, rect);
    }
}

fn keyboard_focus(ui: &Ui, row: &AssetRow) -> bool {
    ui.ctx()
        .memory
        .data_get::<Option<AssetId>>(Id::new("asset_keyboard_focus"))
        .copied()
        .flatten()
        == Some(row.id)
}

fn folder_tile(
    ui: &mut Ui,
    icons: &HashMap<String, TextureId>,
    panel: &mut AssetBrowserPanel,
    row: &AssetRow,
    response: &crusty_gui::response::Response,
) {
    let path = &row.path;
    if response.clicked {
        panel.navigate_to_folder(path.clone());
        panel
            .events
            .push(AssetBrowserEvent::FolderChanged { path: path.clone() });
    }
    if response.hovered {
        asset_tooltip(ui, row, response.rect);
    }
    if let Some(drag) = ui.dnd_drop_target::<DragAsset>(response.rect) {
        panel.events.push(AssetBrowserEvent::AssetMoved {
            id: drag.id,
            old_path: drag.path.clone(),
            new_path: path.join(drag.path.file_name().unwrap_or_default()),
        });
        panel.drag_payload = None;
    }
    ui.context_menu_for(("ab_tile_folder", path), response.rect, |ui| {
        if ui.menu_item("Go to Folder") {
            panel.navigate_to_folder(path.clone());
        }
        if let Some(choice) = create_submenu(ui, icons) {
            push_create_event(panel, choice, path.clone());
        }
        if ui.menu_item(REVEAL_LABEL) {
            panel
                .events
                .push(AssetBrowserEvent::RevealFolderInExplorer { path: path.clone() });
        }
    });
}

fn render_content(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    rows: &[AssetRow],
    visible_ids: &[AssetId],
    has_tree: bool,
) {
    // Below the toolbar, which is in the same `Ui` while there are no folders.
    let mut content_rect = ui.available();
    content_rect.min.y = ui.cursor().y;
    if rows.is_empty() {
        let filtered = searches(panel);
        let state = if !panel.search_text.is_empty() {
            EmptyState::nothing_matches(&panel.search_text)
        } else if filtered {
            EmptyState::new("No assets of this type").button(Button::new("Clear Filters"))
        } else {
            EmptyState::new("No assets yet").button(Button::new("Import…"))
        };
        if state.show(ui, content_rect) {
            if !filtered {
                panel.import_path = Some(String::new());
            } else if !panel.search_text.is_empty() {
                panel.search_text.clear();
            } else {
                panel.type_filter.clear();
            }
        }
        background_context_menu(ui, icons, panel, content_rect);
        return;
    }

    let over_row = ui.named("items", |ui| {
        let rows = fold_folders(ui, panel, rows, visible_ids.len(), has_tree);
        match panel.view_mode {
            ViewMode::Grid => render_grid(ui, panel, icons, rows, visible_ids),
            ViewMode::List => render_list(ui, panel, icons, rows, visible_ids),
        }
    });
    let bg = if over_row { Rect::ZERO } else { content_rect };
    background_context_menu(ui, icons, panel, bg);
}

/// Above the files, where the folders leave no room for two rows of them: how many folders there
/// are, in one row that opens them. Beside the tree, which has the same folders, not even that.
/// Returns what is to be shown below it.
fn fold_folders<'a>(
    ui: &mut Ui,
    panel: &AssetBrowserPanel,
    rows: &'a [AssetRow],
    files: usize,
    has_tree: bool,
) -> &'a [AssetRow] {
    let folders = rows.len() - files;
    if folders < 2 || files == 0 {
        return rows;
    }
    let view = ui.available_size() - Vec2::new(0.0, BOTTOM);
    let (before, needs) = match panel.view_mode {
        ViewMode::Grid => {
            let longest = longest_name(ui, &rows[folders..]);
            let grid = Grid::files(view, panel.grid_item_size, longest);
            let two_rows = grid.pitch(files.min(2 * grid.columns)) - grid.gap;
            let wide = folder_width(ui, &rows[..folders]);
            let folders = grid.folders(view.x, wide).pitch(folders);
            (folders, two_rows + grid.inset)
        }
        ViewMode::List => (
            LIST_HEAD_H + folders as f32 * LIST_ROW_H,
            files.min(2) as f32 * LIST_ROW_H,
        ),
    };
    if before + needs <= view.y {
        return rows;
    }
    if has_tree {
        return &rows[folders..];
    }
    // Opened by hand, for as long as this folder is the one that is shown.
    let key = Id::new("ab_open_folders");
    let opened = ui.ctx().memory.data_get::<PathBuf>(key);
    let mut is_open = opened.is_some_and(|it| *it == panel.current_folder);
    // In the lowest dock two files have room below this row and the heads of the list.
    let height = match panel.view_mode {
        ViewMode::Grid => GRID_FOLDER_H,
        ViewMode::List => LIST_HEAD_H,
    };
    let rect = ui.allocate(Vec2::new(ui.available().width(), height));
    let says = shown_count((0, folders));
    let id = Id::new("ab_folders_group");
    ui.name_next("folders");
    let (resp, has_focus) = ui.interact_focusable(id, rect);
    if let Some(node) = ui.record(id, WidgetKind::Toggle, &says, rect) {
        node.checked = Some(is_open);
    }
    let style = ui.style();
    if resp.hovered {
        ui.painter().hovered_row(rect, style.rounding.small, &style);
    }
    if has_focus {
        ui.painter().focus_ring(rect, style.rounding.small, &style);
    }
    if resp.clicked {
        is_open = !is_open;
        let memory = &mut ui.ctx_mut().memory;
        match is_open {
            true => memory.data_insert(key, panel.current_folder.clone()),
            false => {
                memory.data_remove::<PathBuf>(key);
            }
        }
    }
    let color = style.palette.text_secondary;
    let at = Pos2::new(rect.min.x + 17.0, rect.center().y);
    let arrow = ChevronDirection::disclosure(is_open);
    paint_chevron(ui.painter().paint_mut(), at, 3.5, 1.5, arrow, color);
    line_text(ui, at.x + 14.0, rect, rect.width(), &says, color);
    match is_open {
        true => rows,
        false => &rows[folders..],
    }
}

/// An asset scrolled out of the view is not drawn, but it is in the UI
/// tree, so that a script that asks for it is told to scroll. `id` is the
/// one its card or row has when it is drawn.
fn record_scrolled_away(ui: &mut Ui, row: &AssetRow, id: Id) {
    if ui.ctx().recording() {
        ui.name_next(&path_name(&row.path));
        ui.record_hidden(id, WidgetKind::Selectable, &row.label);
    }
}

/// The `Id` of an asset's card in the grid view.
fn card_id(row: &AssetRow) -> Id {
    Id::new("ab_card").with(hash_key(&row.id))
}

/// The `Id` of an asset's row in the list view.
fn list_row_id(row: &AssetRow) -> Id {
    Id::new("ab_list_row").with(hash_key(&row.id))
}

// ─── grid view ──────────────────────────────────────────────────────────

pub(super) fn compact_thumbnail(size: f32) -> f32 {
    // At the default size two complete rows fit the 720p bottom dock.
    let pixels = if size <= 96.0 {
        32.0 + (size - 48.0) / 6.0
    } else {
        40.0 + (size - 96.0) * 0.25
    };
    pixels.round().clamp(32.0, 64.0)
}

pub(super) fn tile_width(size: f32) -> f32 {
    (size * 0.75 + 48.0).round().max(124.0)
}

const GRID_FOLDER_H: f32 = 26.0;
/// Beside the picture of a low tile: 220 px in all at the usual size.
const LOW_TILE_TEXT: f32 = 180.0;
/// The same where the names are longer, if there is room.
const LOW_TILE_TEXT_MOST: f32 = 260.0;
/// A name and what it is, with air around them.
const TILE_TEXT_H: f32 = 42.0;
/// The second line of a name.
const NAME_LINE: f32 = 16.0;
/// Beside the name in a tile with the picture above it, and in one with it beside the name.
const HIGH_PAD: f32 = 11.0;
const LOW_PAD: f32 = 13.0;
/// A folder is as wide as the longest name needs, within this.
const FOLDER_TILE_W: std::ops::RangeInclusive<f32> = 100.0..=220.0;

/// Folders are low rows in columns of their own, above the files. Their geometry is together so
/// keyboard reveal uses the same offsets as painting.
struct Grid {
    columns: usize,
    size: Vec2,
    thumb: f32,
    gap: f32,
    inset: f32,
    /// The names have two lines: the longest does not fit in one.
    two_lines: bool,
}

impl Grid {
    /// Tiles with the picture above the name. `longest`: how wide the longest name is.
    fn high(width: f32, columns: usize, longest: f32) -> Self {
        let (gap, inset) = (8.0, 8.0);
        let w = (width - 2.0 * inset + gap) / columns as f32 - gap;
        let two_lines = longest > w - HIGH_PAD;
        let more = if two_lines { NAME_LINE } else { 0.0 };
        Self {
            columns,
            size: Vec2::new(w, w + TILE_TEXT_H + more),
            thumb: w - 4.0,
            gap,
            inset,
            two_lines,
        }
    }

    /// Tiles with the picture beside the name. In a panel with room for one only, that has all
    /// of it, and a name that is still too long a second line.
    fn low(view: Vec2, wanted: f32, longest: f32) -> Self {
        let (gap, inset) = (4.0, 3.0);
        let side = compact_thumbnail(wanted).min((view.y - 10.0).max(32.0));
        let room = (view.x - 2.0 * inset).max(1.0);
        let wide = side + (longest + LOW_PAD).clamp(LOW_TILE_TEXT, LOW_TILE_TEXT_MOST);
        let fit = |wide: f32| (((room + gap) / (wide + gap)).floor() as usize).max(1);
        // Longer names do not cost the second column.
        let columns = fit(wide).max(fit(side + LOW_TILE_TEXT).min(2));
        let w = match columns {
            1 => room,
            _ => wide.min((room + gap) / columns as f32 - gap),
        };
        let two_lines = columns == 1 && longest > w - side - LOW_PAD;
        let more = if two_lines { NAME_LINE } else { 0.0 };
        Self {
            columns,
            size: Vec2::new(w, (TILE_TEXT_H + more).max(side + 4.0)),
            thumb: side,
            gap,
            inset,
            two_lines,
        }
    }

    /// The form in which a whole tile has room in `view`. `wanted`: the size that the user
    /// chose.
    fn files(view: Vec2, wanted: f32, longest: f32) -> Self {
        let low = || Self::low(view, wanted, longest);
        if view.x < 270.0 || wanted < 80.0 {
            return low();
        }
        let columns = |w: f32| (view.x - 8.0) / (w + 8.0);
        let high = Self::high(
            view.x,
            (columns(tile_width(wanted)).floor() as usize).max(1),
            longest,
        );
        let room = view.y - 2.0 * high.inset;
        if high.size.y <= room {
            return high;
        }
        let most = (room - TILE_TEXT_H - NAME_LINE).max(1.0);
        let smaller = Self::high(view.x, (columns(most).ceil() as usize).max(1), longest);
        match smaller.size.x >= 124.0 {
            true => smaller,
            false => low(),
        }
    }

    /// The folders above them in a panel of this `width`, each of which wants to be `wide`.
    fn folders(&self, width: f32, wide: f32) -> Self {
        let room = (width - 2.0 * self.inset).max(1.0);
        let wide = wide.clamp(*FOLDER_TILE_W.start(), *FOLDER_TILE_W.end());
        let columns = (((room + self.gap) / (wide + self.gap)).floor() as usize).max(1);
        let w = if columns == 1 { room } else { wide };
        Self {
            columns,
            size: Vec2::new(w, GRID_FOLDER_H),
            thumb: 16.0,
            ..*self
        }
    }

    fn is_low(&self) -> bool {
        self.size.y < self.thumb + 40.0
    }

    fn row_pitch(&self) -> f32 {
        match self.size.y == GRID_FOLDER_H {
            true => GRID_FOLDER_H,
            false => self.size.y + self.gap,
        }
    }

    fn offset(&self, index: usize) -> Vec2 {
        Vec2::new(
            (index % self.columns) as f32 * (self.size.x + self.gap),
            (index / self.columns) as f32 * self.row_pitch(),
        )
    }

    fn pitch(&self, count: usize) -> f32 {
        count.div_ceil(self.columns) as f32 * self.row_pitch()
    }
}

fn render_grid(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    rows: &[AssetRow],
    visible_ids: &[AssetId],
) -> bool {
    let view = ui.available_size() - Vec2::new(0.0, BOTTOM);
    let count = rows.len() - visible_ids.len();
    let wanted = panel.grid_item_size;
    let longest = longest_name(ui, &rows[count..]);
    let wide = folder_width(ui, &rows[..count]);
    let layout = |width: f32| {
        let files = Grid::files(Vec2::new(width, view.y), wanted, longest);
        let folders = files.folders(width, wide);
        let between = if count > 0 && count < rows.len() {
            4.0
        } else {
            0.0
        };
        let split = folders.pitch(count) + between;
        let height = split + files.pitch(visible_ids.len()) + 2.0 * files.inset;
        (folders, files, split, height)
    };
    let mut grid = layout(view.x);
    let has_gutter = grid.3 > view.y;
    if has_gutter {
        grid = layout(view.x - ScrollArea::GUTTER);
    }
    let (folders, files, split, height) = grid;
    let picture = PictureSize(files.thumb);
    ui.ctx_mut().memory.data_insert(picture_size_key(), picture);
    // Rows of one height are never cut in half.
    let row = match () {
        _ if visible_ids.is_empty() => Some(folders.row_pitch()),
        _ if count == 0 && files.is_low() => Some(files.row_pitch()),
        _ => None,
    };
    let row = row.filter(|row| has_gutter && view.y >= row + files.inset);
    let shown = row.map_or(view.y, |row| (view.y / row).floor() * row);
    let mut area = ScrollArea::new(shown)
        .auto_shrink(false)
        .inset(0.0)
        .spacing(0.0)
        .gutter(has_gutter);
    if let Some(row) = row {
        area = area.rows(row);
    }
    let inset = files.inset;
    if let Some(place) = place_to_show(panel, visible_ids) {
        let top = inset + split + files.offset(place).y;
        area = area.reveal(top - inset, top + files.size.y + inset);
    }
    let mut over_card = false;
    area.show(ui, |ui| {
        let origin = ui.cursor() + Vec2::splat(inset);
        ui.allocate(Vec2::new(ui.available().width(), height));
        let clip = ui.clip_rect();
        for (group, grid, y) in [
            (&rows[..count], folders, 0.0),
            (&rows[count..], files, split),
        ] {
            for (i, row) in group.iter().enumerate() {
                let min = origin + Vec2::new(0.0, y) + grid.offset(i);
                let card = Rect::from_min_size(min, grid.size);
                if card.max.y <= clip.min.y || card.min.y >= clip.max.y {
                    record_scrolled_away(ui, row, card_id(row));
                    continue;
                }
                over_card |= ui.contains_pointer(card);
                let beside = || names_beside(group, i);
                render_grid_card(ui, panel, icons, row, card, &grid, visible_ids, &beside);
            }
        }
    });
    over_card
}

/// The names before and after the one `at` this place, for [`shorter_name`].
fn names_beside(rows: &[AssetRow], at: usize) -> Vec<String> {
    const NEAR: usize = 30;
    let near = at.saturating_sub(NEAR)..(at + NEAR + 1).min(rows.len());
    near.filter(|it| *it != at)
        .map(|it| rows[it].name.clone())
        .collect()
}

/// A name in `room`, cut so that it is not the same as one beside it.
fn cut_name(ui: &mut Ui, name: &str, room: f32, beside: &dyn Fn() -> Vec<String>) -> String {
    let font = ui.style().fonts.body;
    let mut painter = ui.painter();
    let mut width = |text: &str| painter.measure_text(text, font, None).x;
    if width(name) <= room {
        return name.to_string();
    }
    let mut letter = [0; 4];
    shorter_name(name, &beside(), room, |it| {
        width(it.encode_utf8(&mut letter))
    })
}

/// Where the second line of a name begins: after the last space or `_` that leaves a first line
/// in `room`, or else after the last letter that does. `width` is that of a text.
fn second_line(name: &str, room: f32, mut width: impl FnMut(&str) -> f32) -> usize {
    let ends = name.char_indices().map(|(at, it)| at + it.len_utf8());
    let fits: Vec<usize> = ends
        .take_while(|end| width(&name[..*end]) <= room)
        .collect();
    let word = fits.iter().rev().find(|end| {
        let before = &name[..**end];
        before.ends_with([' ', '_', '-']) && !before.trim_end_matches([' ', '_', '-']).is_empty()
    });
    word.or(fits.last()).copied().unwrap_or(name.len())
}

/// How wide a folder is in the grid with the longest name of `rows` and the count after it.
fn folder_width(ui: &mut Ui, rows: &[AssetRow]) -> f32 {
    let most = rows.iter().filter_map(|it| it.folder_count).max();
    let note = folder_note(most.unwrap_or(0));
    let font = ui.style().fonts.body;
    let note = ui.painter().measure_text(&note, font, None).x;
    (FOLDER_NAME_X + longest_name(ui, rows) + 6.0 + note + 14.0).ceil()
}

/// Where the name of a folder begins in the grid, after its picture.
const FOLDER_NAME_X: f32 = 28.0;

/// The same small picture as in the grid also in the list; below this it is a smudge.
const LEAST_PICTURE: f32 = 20.0;

fn thumbnail(ui: &mut Ui, icons: &HashMap<String, TextureId>, row: &AssetRow, thumb: Rect) {
    let style = ui.style();
    let picture = row.thumb.filter(|_| thumb.width() >= LEAST_PICTURE);
    if row.folder_count.is_none() {
        // A tile with a sign alone is no hole beside the pictures.
        let ground = match picture {
            None if thumb.width() > LEAST_PICTURE => style.palette.elevated,
            _ => style.palette.window,
        };
        ui.painter()
            .rect_filled(thumb, style.rounding.small, ground);
    }
    if let Some(texture) = picture {
        if row.asset_type == AssetType::Texture {
            let step = if thumb.width() < 48.0 { 4.0 } else { 8.0 };
            let mut y = thumb.min.y;
            let mut odd = false;
            while y < thumb.max.y {
                let mut x = thumb.min.x + if odd { step } else { 0.0 };
                while x < thumb.max.x {
                    let tile =
                        Rect::from_min_size(Pos2::new(x, y), Vec2::splat(step)).intersect(thumb);
                    ui.painter().rect_filled(tile, 0.0, style.palette.header);
                    x += 2.0 * step;
                }
                y += step;
                odd = !odd;
            }
        }
        let cut = if row.asset_type == AssetType::Scene {
            scene_pictures::SQUARE_CUT
        } else {
            0.0
        };
        ui.ctx_mut().paint.push(PaintCmd::Image {
            rect: thumb,
            uv_min: Pos2::new(cut, 0.0),
            uv_max: Pos2::new(1.0 - cut, 1.0),
            tint: Color::WHITE,
            texture,
        });
    } else if let Some(&tex) = icons.get(row.icon()) {
        paint_icon(
            ui,
            tex,
            thumb.center(),
            (thumb.height() * 0.72).clamp(16.0, 48.0),
            own_colors(false),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_grid_card(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    row: &AssetRow,
    card: Rect,
    grid: &Grid,
    visible_ids: &[AssetId],
    beside: &dyn Fn() -> Vec<String>,
) {
    let thumb_h = grid.thumb;
    let is_selected = panel.selection.is_selected(row.id);
    let is_renaming = matches!(
        &panel.renaming,
        Some(RenameTarget::Asset { id, .. }) if *id == row.id
    );
    let card_id = card_id(row);
    if ui.ctx().recording() {
        ui.name_next(&path_name(&row.path));
    }
    let resp = ui.interact(card_id, card);
    // The card holds its rename field and its menu, to the end of this
    // function.
    ui.record_scope(card_id, WidgetKind::Selectable, &row.label, card, |n| {
        n.checked = Some(is_selected)
    });

    if let Some(count) = row.folder_count {
        let style = ui.style();
        if resp.hovered {
            ui.painter().hovered_row(card, style.rounding.small, &style);
        }
        let center = Pos2::new(card.min.x + 14.0, card.center().y);
        thumbnail(
            ui,
            icons,
            row,
            Rect::from_center_size(center, Vec2::splat(thumb_h)),
        );
        // The count stands with its name: beside the next folder it would seem to be of that.
        let count = folder_note(count);
        let font = style.fonts.body;
        let count_w = ui.painter().measure_text(&count, font, None).x;
        let x = card.min.x + FOLDER_NAME_X;
        let room = (card.max.x - 6.0 - x).max(0.0);
        let name = truncate_to_width(ui, &row.label, font, room - count_w - 6.0);
        let name_w = ui.painter().measure_text(&name, font, None).x;
        line_text(ui, x, card, room, &name, style.palette.text);
        let color = style.palette.text_secondary;
        line_text(ui, x + name_w + 6.0, card, count_w + 1.0, &count, color);
        folder_tile(ui, icons, panel, row, &resp);
        ui.end_scope();
        return;
    }
    let style = ui.style();
    if is_selected {
        ui.painter()
            .rect_filled(card, style.rounding.small, style.palette.selection_fill);
    } else {
        ui.painter()
            .rect_filled(card, style.rounding.small, style.palette.header);
        if resp.hovered {
            ui.painter().hovered_row(card, style.rounding.small, &style);
        }
    }
    if keyboard_focus(ui, row) {
        ui.painter()
            .rect_stroke(card, style.rounding.small, 1.0, style.palette.focus_ring);
    }

    let compact = card.height() < thumb_h + 40.0;
    let y = if compact {
        (card.center().y - thumb_h * 0.5).floor()
    } else {
        card.min.y + 1.0
    };
    let thickness = style.metrics.edge_accent;
    let thumb = Rect::from_min_size(Pos2::new(card.min.x + thickness, y), Vec2::splat(thumb_h));
    thumbnail(ui, icons, row, thumb);
    if is_selected {
        // At the left, as in every list. The line of the kind is under the picture.
        let mark = Rect::from_min_size(card.min, Vec2::new(thickness, card.height()));
        ui.painter()
            .rect_filled(mark, 0.0, style.palette.accent_active);
    }
    let edge = Rect::from_min_size(
        Pos2::new(thumb.min.x, thumb.max.y),
        Vec2::new(thumb.width(), thickness),
    );
    if let Some(kind) = row.kind {
        ui.painter().rect_filled(edge, 0.0, type_color(kind.ty));
    }
    let start = if compact {
        Pos2::new(edge.max.x + 6.0, card.min.y)
    } else {
        Pos2::new(card.min.x + 6.0, edge.max.y)
    };
    let label_rect = Rect::from_min_max(start, Pos2::new(card.max.x - 5.0, card.max.y));
    if is_renaming {
        match rename_edit(
            ui,
            label_rect,
            &row.name,
            hash_key(&("asset", row.id)),
            card_id.with("rename"),
        ) {
            RenameResult::Commit(new_name) => commit_asset_rename(panel, row.id, new_name),
            RenameResult::Cancel => panel.renaming = None,
            RenameResult::Pending => {}
        }
    } else {
        let name_color = style.palette.text;
        let body = style.fonts.body;
        let x = label_rect.min.x;
        let max = label_rect.max.x - x;
        let query = &panel.search_text;
        let mut first = row.name.as_str();
        let mut second = None;
        if grid.two_lines && ui.painter().measure_text(first, body, None).x > max {
            let mut painter = ui.painter();
            let at = second_line(first, max, |it| painter.measure_text(it, body, None).x);
            second = Some(painter.elide(&first[at..], body, max, Elide::Middle));
            first = first[..at].trim_end();
        }
        let first = match second {
            Some(_) => first.to_owned(),
            None => cut_name(ui, first, max, beside),
        };
        // Under a picture all names start on one line, and so does what they are. Beside a
        // picture the words stand in its middle.
        let lines = 1.0 + if second.is_some() { 1.0 } else { 0.0 };
        let y = if compact {
            (label_rect.center().y - (lines + 1.0) * 0.5 * NAME_LINE).floor()
        } else {
            label_rect.min.y + 4.0
        };
        let kind_y = match compact {
            true => y + lines * NAME_LINE,
            false => y + if grid.two_lines { 2.0 } else { 1.0 } * NAME_LINE,
        };
        let marked = crusty_gui::widgets::marked_text;
        marked(ui, Pos2::new(x, y), &first, query, body, name_color);
        if let Some(second) = second {
            let at = Pos2::new(x, y + NAME_LINE);
            marked(ui, at, &second, query, body, name_color);
        }
        let size = style.fonts.small.max(11.0);
        let mut kind = row.kind().to_string();
        if searches(panel) {
            // What is found is from any folder. The tooltip has the whole path.
            let folder = row.folder();
            let last = folder.rsplit('/').next().unwrap_or(&folder);
            kind = ui
                .painter()
                .elide(&format!("{kind} · {last}"), size, max, Elide::End);
        }
        ui.painter().text(
            Pos2::new(x, kind_y),
            &kind,
            size,
            style.palette.text_secondary.lerp(style.palette.text, 0.18),
            None,
        );
    }

    // Interactions.
    if !is_renaming {
        let was_selected = panel.selection.is_selected(row.id);
        if resp.clicked {
            handle_asset_click(ui, panel, row.id, visible_ids);
        }
        // The first click selected it. Of a double click on a folder, the second one lands on
        // what stands there now, which nobody meant to open.
        if resp.double_clicked(ui) && was_selected {
            panel
                .events
                .push(AssetBrowserEvent::AssetOpened { id: row.id });
        }
        ui.dnd_drag_source(card_id, card, row.name.clone(), || DragAsset {
            id: row.id,
            asset_type: row.asset_type,
            path: row.path.clone(),
        });
        if (resp.hovered || keyboard_focus(ui, row)) && !ui.ctx().dnd.is_dragging() {
            asset_tooltip(ui, row, card);
        }
        asset_context_menu(ui, panel, row, card);
    }
    ui.end_scope();
}

// ─── list view ──────────────────────────────────────────────────────────

const LIST_ROW_H: f32 = 24.0;
const LIST_COLUMNS: [&str; 5] = ["Name", "Type", "Folder", "Size", "Modified"];
const LIST_HEAD_H: f32 = 22.0;
const NAME_MIN_W: f32 = 136.0;
const TYPE_W: f32 = 132.0;
const SIZE_W: f32 = 80.0;
const MODIFIED_W: f32 = 148.0;
const FOLDER_W: std::ops::RangeInclusive<f32> = 120.0..=260.0;

/// The columns stand beside each other, and what is left of `width` is after the last one: far
/// from its name a type is of no row. The least important ones go before they squeeze out the
/// name. `name`: what that needs, or the width that the user gave it. `of_many`: the rows are
/// from several folders, so that each one says from which.
fn list_columns(width: f32, name: ListName, of_many: bool) -> [f32; 5] {
    if width < 260.0 {
        return [width, 0.0, 0.0, 0.0, 0.0];
    }
    let modified = if width >= 564.0 { MODIFIED_W } else { 0.0 };
    let size = if width >= 370.0 { SIZE_W } else { 0.0 };
    let room = width - TYPE_W - size - modified;
    let least_folder = match of_many && room >= 240.0 + FOLDER_W.start() {
        true => *FOLDER_W.start(),
        false => 0.0,
    };
    let most = (room - least_folder).max(NAME_MIN_W.min(room));
    let name = match name {
        ListName::Dragged(wanted) => wanted,
        // A panel at the side has nothing better to do with its room.
        ListName::Longest(longest) => longest.min((width * 0.4).max(240.0)),
    };
    let name = name.clamp(NAME_MIN_W.min(most), most);
    let folder = match least_folder > 0.0 {
        true => (room - name).min(*FOLDER_W.end()),
        false => 0.0,
    };
    [name, TYPE_W.min(width - name), folder, size, modified]
}

/// What the width of the names goes by.
#[derive(Clone, Copy)]
enum ListName {
    /// The longest of them, with its icon.
    Longest(f32),
    Dragged(f32),
}

/// How wide the longest name of `rows` is in the list. Of names as long as the longest or
/// nearly, a few are enough to know.
fn longest_name(ui: &mut Ui, rows: &[AssetRow]) -> f32 {
    let font = ui.style().fonts.body;
    let names = rows.iter().map(|it| it.name.as_str());
    let most = names.clone().map(str::len).max().unwrap_or(0);
    let long = names.filter(|it| it.len() + 3 >= most).take(24);
    long.map(|it| ui.painter().measure_text(it, font, None).x)
        .fold(0.0, f32::max)
        .ceil()
}

fn render_list(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    rows: &[AssetRow],
    visible_ids: &[AssetId],
) -> bool {
    // The line below the heads is close to them: three rows have room in the low dock.
    ui.set_spacing(0.0);
    let sort_id = Id::new("ab_list_sort");
    let mut sort = ui
        .ctx()
        .memory
        .data_get::<ListSortState>(sort_id)
        .copied()
        .unwrap_or(ListSortState { col: 0, asc: true });

    // Header row.
    let header = ui.allocate(Vec2::new(ui.available().width(), LIST_HEAD_H));
    let body = ui.style().fonts.body;
    let text_color = ui.style().palette.text;
    let dim = ui.style().palette.text_secondary;
    let mut x = header.min.x + 8.0;
    let resize = Id::new("asset name width");
    let desired = ui.ctx_mut().memory.data_get_mut::<f32>(resize).copied();
    let desired = match desired {
        Some(wanted) => ListName::Dragged(wanted),
        // With its icon, and a gap after it.
        None => ListName::Longest(longest_name(ui, rows) + 56.0),
    };
    let available = header.width() - 8.0 - ScrollArea::GUTTER;
    let of_many = searches(panel);
    let widths = list_columns(available, desired, of_many);
    for (i, label) in LIST_COLUMNS.into_iter().enumerate() {
        let col = i as u8;
        let w = widths[i];
        if w <= 0.0 {
            continue;
        }
        let cell = Rect::from_min_max(Pos2::new(x, header.min.y), Pos2::new(x + w, header.max.y));
        let header_id = Id::new("ab_list_header").with(col);
        ui.name_next(&format!("sort by {label}"));
        let (resp, focused) = ui.interact_focusable(header_id, cell);
        if focused {
            let focus = ui.style().palette.focus_ring;
            ui.painter().rect_stroke(cell, 0.0, 1.0, focus);
        }
        ui.record(header_id, WidgetKind::Column, label, cell);
        if resp.hovered {
            let style = ui.style();
            ui.painter().hovered_row(cell, style.rounding.small, &style);
        }
        let is_sorted = sort.col == col;
        let color = if is_sorted { text_color } else { dim };
        let font = FontFamily::Medium;
        let sz = ui.painter().measure_text_family(label, body, None, font);
        let tx = if col >= 3 {
            cell.max.x - 8.0 - sz.x
        } else {
            x + 2.0
        };
        ui.painter().text_family(
            Pos2::new(tx, cell.center().y - sz.y * 0.5),
            label,
            body,
            color,
            None,
            font,
        );
        if is_sorted {
            let dir = if sort.asc {
                ChevronDirection::Up
            } else {
                ChevronDirection::Down
            };
            let ax = if col >= 3 { tx - 8.0 } else { tx + sz.x + 8.0 };
            paint_chevron(
                ui.painter().paint_mut(),
                Pos2::new(ax, cell.center().y),
                3.5,
                1.5,
                dir,
                color,
            );
            ui.painter().line_segment(
                Pos2::new(tx, cell.max.y - 2.0),
                Pos2::new(tx + sz.x, cell.max.y - 2.0),
                1.0,
                color,
            );
        }
        if resp.clicked {
            if sort.col == col {
                sort.asc = !sort.asc;
            } else {
                sort = ListSortState { col, asc: true };
            }
            ui.ctx_mut().memory.data_insert(sort_id, sort);
        }
        x += w;
    }
    if widths[1] > 0.0 {
        let center = Pos2::new(header.min.x + 8.0 + widths[0] - 4.0, header.center().y);
        let handle = Rect::from_center_size(center, Vec2::splat(22.0));
        ui.name_next("resize name");
        let hit = ui.interact(resize, handle);
        if hit.hovered || hit.pressed {
            ui.ctx_mut()
                .set_cursor_icon(crusty_gui::context::CursorIcon::ResizeEw);
            ui.tooltip_for(handle, "Drag to resize Name · Double-click to reset");
        }
        let color = splitter_color(ui.ctx_mut(), resize, hit.hovered, hit.pressed);
        ui.painter().line_segment(
            center - Vec2::new(0.0, 7.0),
            center + Vec2::new(0.0, 7.0),
            1.0,
            color,
        );
        if hit.double_clicked(ui) {
            ui.ctx_mut().memory.data_remove::<f32>(resize);
        } else if hit.pressed {
            if let Some(pointer) = ui.ctx().input.pointer_pos {
                let wanted = pointer.x - header.min.x - 8.0;
                let name = list_columns(available, ListName::Dragged(wanted), of_many)[0];
                ui.ctx_mut().memory.data_insert(resize, name);
            }
        }
    }
    ui.separator();

    let avail_h = ui.available_size().y - BOTTOM;
    let mut over_row = false;
    let height = if avail_h >= LIST_ROW_H {
        (avail_h / LIST_ROW_H).floor() * LIST_ROW_H
    } else {
        avail_h
    };
    let mut area = ScrollArea::new(height)
        .rows(LIST_ROW_H)
        .auto_shrink(false)
        .inset(0.0)
        .keep_gutter()
        .spacing(0.0);
    if let Some(place) = place_to_show(panel, visible_ids) {
        let top = (place + rows.len() - visible_ids.len()) as f32 * LIST_ROW_H;
        area = area.reveal(top, top + LIST_ROW_H);
    }
    area.show(ui, |ui| {
        for (i, row) in rows.iter().enumerate() {
            let next = rows.get(i + 1);
            let joins = next.is_some_and(|it| panel.selection.is_selected(it.id));
            let beside = || names_beside(rows, i);
            over_row |= render_list_row(ui, panel, icons, row, visible_ids, widths, joins, &beside);
        }
    });
    over_row
}

/// Which of the shown ones the panel has to scroll to, in this frame only.
fn place_to_show(panel: &mut AssetBrowserPanel, visible_ids: &[AssetId]) -> Option<usize> {
    let asset = panel.scrolls_to.take()?;
    visible_ids.iter().position(|id| *id == asset)
}

#[allow(clippy::too_many_arguments)]
fn render_list_row(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    row: &AssetRow,
    visible_ids: &[AssetId],
    widths: [f32; 5],
    next_is_selected: bool,
    beside: &dyn Fn() -> Vec<String>,
) -> bool {
    let width = ui.available().width();
    let row_rect = ui.allocate(Vec2::new(width, LIST_ROW_H));
    let clip = ui.clip_rect();
    if row_rect.max.y < clip.min.y || row_rect.min.y > clip.max.y {
        record_scrolled_away(ui, row, list_row_id(row));
        return false;
    }
    let over_row = ui.contains_pointer(row_rect);

    let is_selected = panel.selection.is_selected(row.id);
    let is_renaming = matches!(
        &panel.renaming,
        Some(RenameTarget::Asset { id, .. }) if *id == row.id
    );
    let row_id = list_row_id(row);
    if ui.ctx().recording() {
        ui.name_next(&path_name(&row.path));
    }
    let resp = ui.interact(row_id, row_rect);
    ui.record_scope(row_id, WidgetKind::Selectable, &row.label, row_rect, |n| {
        n.checked = Some(is_selected)
    });

    let style = ui.style();
    if is_selected {
        // Two that are selected are two rows, not one block.
        let mut fill = row_rect;
        fill.max.y -= if next_is_selected { 1.0 } else { 0.0 };
        ui.painter().selected_row(fill, 0.0, &style);
    } else if resp.hovered && !is_renaming {
        ui.painter().hovered_row(row_rect, 0.0, &style);
    }

    if keyboard_focus(ui, row) {
        ui.painter().rect_stroke(
            row_rect,
            style.rounding.small,
            1.0,
            style.palette.focus_ring,
        );
    }
    let center_y = row_rect.center().y;
    let left = row_rect.min.x + 8.0;

    let icon_rect = Rect::from_min_size(Pos2::new(left, center_y - 11.0), Vec2::splat(20.0));
    thumbnail(ui, icons, row, icon_rect);
    if let Some(kind) = row.kind {
        let edge = Rect::from_min_size(
            Pos2::new(icon_rect.min.x, icon_rect.max.y),
            Vec2::new(icon_rect.width(), style.metrics.edge_accent),
        );
        ui.painter().rect_filled(edge, 0.0, type_color(kind.ty));
    }
    let body = ui.style().fonts.body;

    let dim = ui.style().palette.text_secondary;

    // Name (or rename editor).
    let name_x = left + 28.0;
    if is_renaming {
        let edit_rect = Rect::from_min_max(
            Pos2::new(name_x, row_rect.min.y + 2.0),
            Pos2::new(left + widths[0] - 4.0, row_rect.max.y - 2.0),
        );
        match rename_edit(
            ui,
            edit_rect,
            &row.name,
            hash_key(&("asset", row.id)),
            row_id.with("rename"),
        ) {
            RenameResult::Commit(new_name) => commit_asset_rename(panel, row.id, new_name),
            RenameResult::Cancel => panel.renaming = None,
            RenameResult::Pending => {}
        }
    } else {
        let room = widths[0] - 36.0;
        let name = cut_name(ui, &row.name, room, beside);
        let (search, color) = (&panel.search_text, style.palette.text);
        found_text(ui, name_x, row_rect, room + 1.0, &name, search, color);
    }

    // The other columns.
    let folder = row.folder();
    let mut cx = left + widths[0];
    for (i, label) in [row.kind(), &folder, &row.size_str, &row.modified_str]
        .into_iter()
        .enumerate()
    {
        let w = widths[i + 1];
        if w <= 0.0 {
            continue;
        }
        let is_text = i < 2;
        let family = if is_text {
            FontFamily::Ui
        } else {
            FontFamily::Mono
        };
        let text = truncate_to_width_family(ui, label, body, w - 8.0, family);
        let sz = ui.painter().measure_text_family(&text, body, None, family);
        let x = if is_text {
            cx + 2.0
        } else {
            cx + w - sz.x - 8.0
        };
        // What it is stands out from where and when.
        let color = if i == 0 { style.palette.text } else { dim };
        ui.painter().text_family(
            Pos2::new(x, center_y - sz.y * 0.5),
            &text,
            body,
            color,
            None,
            family,
        );
        cx += w;
    }

    // Interactions.
    if row.folder_count.is_some() {
        folder_tile(ui, icons, panel, row, &resp);
    } else if !is_renaming {
        let was_selected = panel.selection.is_selected(row.id);
        if resp.clicked {
            handle_asset_click(ui, panel, row.id, visible_ids);
        }
        // The first click selected it. Of a double click on a folder, the second one lands on
        // what stands there now, which nobody meant to open.
        if resp.double_clicked(ui) && was_selected {
            panel
                .events
                .push(AssetBrowserEvent::AssetOpened { id: row.id });
        }
        ui.dnd_drag_source(row_id, row_rect, row.name.clone(), || DragAsset {
            id: row.id,
            asset_type: row.asset_type,
            path: row.path.clone(),
        });
        if (resp.hovered || keyboard_focus(ui, row)) && !ui.ctx().dnd.is_dragging() {
            asset_tooltip(ui, row, row_rect);
        }
        asset_context_menu(ui, panel, row, row_rect);
    }
    ui.end_scope();
    over_row
}

// ─── delete confirmation ────────────────────────────────────────────────

fn confirm_delete(panel: &mut AssetBrowserPanel) {
    if panel.delete_confirmation.as_ref().is_none_or(|q| !q.shown) {
        return;
    }
    if let Some(confirmation) = panel.delete_confirmation.take() {
        match confirmation.target {
            DeleteTarget::Asset { id, path } => {
                panel
                    .events
                    .push(AssetBrowserEvent::AssetDeleted { id, path });
            }
            DeleteTarget::Folder { path, .. } => {
                panel.events.push(AssetBrowserEvent::FolderDeleted { path });
            }
        }
    }
}

fn render_delete_confirmation(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
) {
    let Some(confirmation) = panel.delete_confirmation.clone() else {
        return;
    };
    let Some(users) = &confirmation.users else {
        return;
    };
    let path = confirmation.path();
    let name = path.rsplit(['/', '\\']).next().unwrap_or(&path);
    // The title has the name of the file, but a script does not need it.
    let (title, called) = match &confirmation.target {
        DeleteTarget::Asset { .. } => (format!("Delete {name}?"), "Delete Asset"),
        DeleteTarget::Folder { .. } => (format!("Delete the folder {name}?"), "Delete Folder"),
    };

    let message = match &confirmation.target {
        DeleteTarget::Asset { .. } => {
            format!("Content/{path}\n\nThis deletes the file from disk. This cannot be undone.")
        }
        DeleteTarget::Folder { .. } => format!(
            "Content/{path}\n\nThis deletes the folder and everything in it from disk ({}). This cannot be undone.",
            item_count(confirmation.file_count)
        ),
    };
    let more = |ui: &mut Ui| asset_users(ui, users, icons);
    ui.name_next(called);
    let texts = [title.as_str(), &message, "Delete Permanently"];
    match confirm_dialog_with(ui, texts, icons, more) {
        Some(true) => confirm_delete(panel),
        Some(false) => panel.delete_confirmation = None,
        None => {
            if let Some(q) = &mut panel.delete_confirmation {
                q.shown = true;
            }
        }
    }
}

/// All that will miss what is deleted. The list scrolls, so that nothing is left out.
pub(super) fn used_by(
    ui: &mut Ui,
    users: &[String],
    pictures: &HashMap<String, &'static str>,
    icons: &HashMap<String, TextureId>,
) {
    let entities = users
        .iter()
        .filter(|name| pictures.contains_key(*name))
        .count();
    let files = users.len() - entities;
    let file_count = if files == 1 {
        "1 file".to_owned()
    } else {
        format!("{} files", group_digits(files as u64))
    };
    let entity_count = if entities == 1 {
        "1 entity".to_owned()
    } else {
        format!("{} entities", group_digits(entities as u64))
    };
    let title = match (files, entities) {
        (1, 0) => "1 file uses this".to_owned(),
        (0, 1) => "1 entity uses this".to_owned(),
        (_, 0) => format!("{file_count} use this"),
        (0, _) => format!("{entity_count} use this"),
        _ => format!("{file_count} and {entity_count} use this"),
    };
    SectionTitle::new(&title).show(ui);
    let rows: Vec<_> = users
        .iter()
        .map(|name| (name.as_str(), pictures.get(name).copied()))
        .collect();
    user_list(ui, &rows, icons);
}

/// Replacement and deletion have the same count and the same list.
pub(super) fn asset_users(
    ui: &mut Ui,
    uses: &super::asset_browser::AssetUses,
    icons: &HashMap<String, TextureId>,
) {
    let rows = uses.rows();
    if !rows.is_empty() {
        SectionTitle::new(&uses.heading()).show(ui);
        user_list(ui, &rows, icons);
    }
    if uses.unreadable > 0 {
        ui.add_space(8.0);
        let count = group_digits(uses.unreadable as u64);
        Note::new(&format!("Couldn’t check {count} files for references."))
            .warning()
            .show(ui);
    }
}

fn user_list(ui: &mut Ui, users: &[(&str, Option<&str>)], icons: &HashMap<String, TextureId>) {
    const USER_H: f32 = 24.0;
    const PAD: f32 = 8.0;
    let room = (ui.ctx().screen_rect().height() - 280.0) / USER_H;
    let most = room.floor().clamp(1.0, 10.0);
    let style = ui.style();
    let height = USER_H * (users.len() as f32).min(most);
    let slot = Rect::from_min_size(ui.cursor(), Vec2::new(ui.available_size().x, height));
    ui.painter()
        .rect_filled(slot, style.rounding.widget, style.read_ground());
    let list = ScrollArea::new(height)
        .auto_shrink(false)
        .inset(0.0)
        .rows(USER_H);
    list.spacing(0.0).show(ui, |ui| {
        for (i, &(user, entity)) in users.iter().enumerate() {
            let row = ui.allocate(Vec2::new(ui.available_size().x, USER_H));
            // An entity of an open scene, with the picture it has in the Hierarchy, or else
            // a file.
            let (icon, kind) = match entity {
                Some(icon) => (icon, "Entity"),
                None if user == "Untitled" => ("scene", "Scene"),
                None => (AssetType::icon_of(user), AssetType::name_of(user)),
            };
            let indent = if entity.is_some() { 24.0 } else { 0.0 };
            if let Some(icon) = icons.get(icon) {
                let center = Pos2::new(row.min.x + indent + PAD + 8.0, row.center().y);
                paint_icon(ui, *icon, center, 16.0, own_colors(false));
            }
            let dim = style.palette.text_secondary;
            let kind_w = ui.painter().measure_text(kind, style.fonts.body, None).x;
            let end = row.max.x - PAD - kind_w;
            line_text(ui, end, row, kind_w + 1.0, kind, dim);
            let left = row.min.x + indent + PAD + 24.0;
            let room = end - PAD - left;
            let shown = if entity.is_some() {
                user.to_owned()
            } else {
                super::row_layout::cut_path(ui, user, style.fonts.body, room)
            };
            name_text(ui, left, row, room, &shown, style.palette.text);
            ui.record_named(Id::new(("user", i, user)), WidgetKind::Label, user, row);
            let is_cut = ui.painter().measure_text(user, style.fonts.body, None).x > room;
            if is_cut && ui.contains_pointer(row) {
                show_tooltip_for(ui, row, user);
            }
        }
    });
}

// ─── drag payload sync ──────────────────────────────────────────────────

/// Mirror the crusty dnd state into `panel.drag_payload` so external
/// consumers (viewport drop) see the same state.
fn sync_drag_payload(ui: &Ui, panel: &mut AssetBrowserPanel) {
    if let Some(d) = ui.ctx().dnd.peek::<DragAsset>() {
        panel.drag_payload = Some(DragPayload::Asset(AssetDragPayload {
            asset_id: d.id,
            asset_type: d.asset_type,
            path: d.path.clone(),
        }));
    } else if let Some(f) = ui.ctx().dnd.peek::<DragFolder>() {
        panel.drag_payload = Some(DragPayload::Folder {
            path: f.path.clone(),
            name: f.name.clone(),
        });
    } else if !ui.ctx().dnd.is_dragging() {
        panel.drag_payload = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn modified_shows_the_local_date_and_minute() {
        use chrono::TimeZone;
        let local = chrono::Local
            .with_ymd_and_hms(2024, 2, 29, 14, 5, 58)
            .single()
            .expect("leap day");
        assert_eq!(format_date(local.into()), "2024-02-29 14:05");
    }

    #[test]
    fn the_count_names_files_and_folders() {
        assert_eq!(shown_count((3, 16)), "3 files, 16 folders");
        assert_eq!(shown_count((1, 0)), "1 file");
        assert_eq!(shown_count((0, 1)), "1 folder");
        assert_eq!(shown_count((0, 0)), "0 files");
    }

    #[test]
    fn a_whole_tile_always_has_room() {
        for width in [200.0, 480.0, 1110.0, 1440.0] {
            for height in [60.0, 102.0, 210.0, 260.0, 700.0] {
                for wanted in [48.0, 96.0, 192.0] {
                    let grid = Grid::files(Vec2::new(width, height), wanted, 200.0);
                    assert!(
                        grid.size.y + 2.0 * grid.inset <= height.max(TILE_TEXT_H + NAME_LINE + 6.0)
                    );
                    let end = grid.offset(grid.columns - 1).x + grid.size.x;
                    assert!(end + 2.0 * grid.inset <= width + 0.01);
                    assert_eq!(grid.offset(grid.columns).y, grid.pitch(1));
                }
            }
        }
        assert_eq!(compact_thumbnail(48.0), 32.0);
        assert_eq!(compact_thumbnail(192.0), 64.0);
    }

    #[test]
    fn a_long_name_breaks_between_its_words() {
        let split = |name: &str, letters: f32| {
            let at = second_line(name, letters, |it| it.chars().count() as f32);
            let (first, second) = name.split_at(at);
            [first.to_owned(), second.to_owned()]
        };
        let name = "Defeated_Beta_HighLimbsGeoSG3";
        assert_eq!(split(name, 17.0), ["Defeated_Beta_", "HighLimbsGeoSG3"]);
        assert_eq!(split("one two three", 9.0), ["one two ", "three"]);
        // No word ends there.
        assert_eq!(split("LocomotionDemo", 8.0), ["Locomoti", "onDemo"]);
        assert_eq!(split("_LocomotionDemo", 8.0), ["_Locomot", "ionDemo"]);
    }

    #[test]
    fn low_tiles_are_as_wide_in_every_panel() {
        let view = |width: f32| Vec2::new(width, 102.0);
        for width in [480.0, 1110.0, 1400.0] {
            let grid = Grid::low(Vec2::new(width, 102.0), 96.0, 90.0);
            assert_eq!(grid.size, Vec2::new(220.0, 44.0));
            assert!(!grid.two_lines);
            // Longer names get more, to a limit.
            let long = |longest: f32| {
                let grid = Grid::low(view(width), 96.0, longest);
                (grid.columns.min(2), grid.size.x)
            };
            let most: f32 = if width < 500.0 { 235.0 } else { 300.0 };
            assert_eq!(long(200.0), (2, most.min(253.0)));
            assert_eq!(long(900.0), (2, most));
            // Folders are as wide as their names, to a limit.
            let folders = grid.folders(width, 133.4);
            assert_eq!(folders.size, Vec2::new(133.4, GRID_FOLDER_H));
            assert_eq!(grid.folders(width, 900.0).size.x, *FOLDER_TILE_W.end());
            let end = folders.offset(folders.columns - 1).x + folders.size.x;
            assert!(end + 2.0 * folders.inset <= width);
        }
        // A panel at the side has one column, and all of its width; a long name two lines.
        let side = Grid::low(Vec2::new(200.0, 300.0), 96.0, 90.0);
        assert_eq!((side.columns, side.size.x), (1, 194.0));
        assert!(!side.two_lines);
        let long = Grid::low(Vec2::new(200.0, 300.0), 96.0, 200.0);
        assert_eq!((long.two_lines, long.size.y), (true, 58.0));
        assert!(long.is_low());
    }

    #[test]
    fn the_columns_of_the_list_stand_beside_each_other() {
        let long = ListName::Longest(400.0);
        for width in [190.0, 260.0, 386.0, 492.0, 780.0, 1440.0] {
            for of_many in [false, true] {
                let auto = list_columns(width, long, of_many);
                assert!(auto.iter().sum::<f32>() <= width + 0.01);
                assert!(auto[0] >= 128.0);
                let dragged = list_columns(width, ListName::Dragged(200.0), of_many);
                assert!(dragged.iter().sum::<f32>() <= width + 0.01);
                assert_eq!(dragged[3..], auto[3..]);
                // One folder is open: its name in each row would say nothing.
                assert!(of_many || auto[2] == 0.0);
            }
        }
        // A short name leaves no gap before its type, a long one has two fifths at most.
        assert_eq!(
            list_columns(1440.0, ListName::Longest(180.0), false)[0],
            180.0
        );
        assert_eq!(list_columns(780.0, long, false)[0], 312.0);
        assert_eq!(
            list_columns(1440.0, ListName::Dragged(600.0), true)[0],
            600.0
        );
        assert_eq!(list_columns(1440.0, long, true)[2], *FOLDER_W.end());
        assert_eq!(list_columns(492.0, long, true)[2], 0.0);
    }
}
