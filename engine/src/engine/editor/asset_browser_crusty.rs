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
use super::icons::{own_colors, paint_icon};
use super::pick_list::{line_text, name_text};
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
    col: u8, // 0 = Name, 1 = Type, 2 = Size, 3 = Modified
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

/// Keep the filename when the search reached into its extension.
fn display_name<'a>(stem: &'a str, filename: &'a str, query: &str) -> &'a str {
    if !query.is_empty() {
        let wanted = query.to_lowercase();
        let lower = filename.to_lowercase();
        if lower.ends_with(&wanted)
            || (lower.contains(&wanted) && !stem.to_lowercase().contains(&wanted))
        {
            return filename;
        }
    }
    stem
}

/// Split a long name only on a character boundary. Keep a matching suffix together.
fn name_lines<'a>(
    name: &'a str,
    query: &str,
    mut fits: impl FnMut(&str) -> bool,
) -> (&'a str, &'a str) {
    if fits(name) {
        return (name, "");
    }
    let mut low = 0;
    let mut high = name.len();
    while low + 1 < high {
        let mid = name.ceil_char_boundary((low + high) / 2);
        if mid == high {
            break;
        }
        if fits(&name[..mid]) {
            low = mid;
        } else {
            high = mid;
        }
    }
    // Prefer a boundary between words if the second line will still fit.
    let mut split = name[..low]
        .rfind(['_', ' ', '-'])
        .map(|at| at + 1)
        .filter(|&at| fits(&name[at..]))
        .unwrap_or(low);
    if !query.is_empty() && name.to_lowercase().ends_with(&query.to_lowercase()) {
        if let Some((at, _)) = name.char_indices().rev().nth(query.chars().count() - 1) {
            if at > 0 && at < low && fits(&name[at..]) {
                split = at;
            }
        }
    }
    name.split_at(split)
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
            let asset_count = rows.len();
            panel.forget_hidden(&visible_ids);

            let can_open_import = panel.import_path.is_none();
            if can_open_import {
                handle_keyboard(ui, panel, &visible_ids, has_keys);
            }

            // ── chrome ──────────────────────────────────────────────────
            asset_toolbar(ui, panel, icons, asset_count);
            duplicate_notice(ui, panel);

            let shows_folders = panel.show_folders && rect.width() >= FOLDERS_MIN_W;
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
                    // Folder rail default width 150.0 (design system).
                    .default_ratio((150.0 / rect.width().max(1.0)).clamp(0.1, 0.5))
                    .min_sizes(120.0, 200.0)
                    .show(
                        ui,
                        |ui| {
                            render_folder_pane(ui, &mut cell.borrow_mut(), icons, &tree);
                        },
                        |ui| {
                            render_content(
                                ui,
                                &mut cell.borrow_mut(),
                                icons,
                                &rows,
                                &visible_ids,
                                shows_folders,
                            );
                        },
                    );
            } else {
                render_content(ui, panel, icons, &rows, &visible_ids, shows_folders);
            }

            render_delete_confirmation(ui, panel, icons);
            super::asset_toolbar_crusty::import_file(ui, panel, can_open_import);
            sync_drag_payload(ui, panel);
        },
    );
}

fn sort_rows(rows: &mut [AssetRow], sort: ListSortState) {
    rows.sort_by(|a, b| {
        let ord = match sort.col {
            1 => a.kind().cmp(b.kind()),
            2 => a.size.cmp(&b.size),
            3 => a.modified.cmp(&b.modified),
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
    let avail_h = ui.available_size().y;
    ui.named("folders", |ui| {
        ScrollArea::new(avail_h)
            .auto_shrink(false)
            .inset(0.0)
            .spacing(0.0)
            .show(ui, |ui| {
                render_folder_node(ui, panel, icons, tree, 0);
            });
    });
}

const FOLDER_ROW_H: f32 = 22.0;
const FOLDER_INDENT: f32 = 16.0;

fn render_folder_node(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    node: &FolderNode,
    depth: usize,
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
    let row_rect = ui.allocate(Vec2::new(width, FOLDER_ROW_H));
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
                Vec2::splat(FOLDER_ROW_H),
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
                ui.tooltip_for(
                    ch_rect,
                    if is_expanded {
                        "Collapse folder"
                    } else {
                        "Expand folder"
                    },
                );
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
            let text = truncate_to_width_family(
                ui,
                &node.name,
                body,
                row_rect.max.x - label_x - 3.0,
                font,
            );
            if text != node.name {
                Tooltip::new(&node.name).show_for(ui, row_rect);
            }
            let sz = ui.painter().measure_text_family(&text, body, None, font);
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
            render_folder_node(ui, panel, icons, child, depth + 1);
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
    ui.context_menu_for("ab_bg_ctx", rect, |ui| {
        create = create_submenu(ui, icons);
        ui.separator();
        if ui.menu_item(REVEAL_LABEL) {
            reveal = true;
        }
    });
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
        if ui.menu_item("Open") {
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
    tree_open: bool,
) {
    // Below the toolbar, which is in the same `Ui` while there are no folders.
    let mut content_rect = ui.available();
    content_rect.min.y = ui.cursor().y;
    if rows.is_empty() {
        let filtered = !panel.search_text.is_empty() || !panel.type_filter.is_empty();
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

    let over_row = ui.named("items", |ui| match panel.view_mode {
        ViewMode::Grid => render_grid(ui, panel, icons, rows, visible_ids, tree_open),
        ViewMode::List => render_list(ui, panel, icons, rows, visible_ids),
    });
    let bg = if over_row { Rect::ZERO } else { content_rect };
    background_context_menu(ui, icons, panel, bg);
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

/// Folder cards and file tiles each fill complete rows. Keep their geometry
/// together so keyboard reveal uses the same offsets as painting.
struct Grid {
    columns: usize,
    size: Vec2,
    thumb: f32,
    row_pitch: f32,
}

impl Grid {
    fn new(width: f32, gap: f32, wanted: f32, compact_thumb: Option<f32>) -> Self {
        let columns = (((width + gap) / (wanted + gap)).floor() as usize).max(1);
        let w = (width + gap) / columns as f32 - gap;
        let (thumb, h) = match compact_thumb {
            Some(side) => (side, (side + 4.0).max(42.0)),
            None => (w - 2.0, w + 56.0),
        };
        Self {
            columns,
            size: Vec2::new(w, h),
            thumb,
            row_pitch: h + gap,
        }
    }

    fn folders(width: f32, gap: f32, compact: bool, tree_open: bool) -> Self {
        let mut grid = Self::new(width, gap, if compact { 130.0 } else { 164.0 }, Some(36.0));
        if tree_open {
            grid.size.y = GRID_FOLDER_H;
            grid.row_pitch = grid.size.y;
            grid.thumb = 16.0;
        }
        grid
    }

    fn offset(&self, index: usize, gap: f32) -> Vec2 {
        Vec2::new(
            (index % self.columns) as f32 * (self.size.x + gap),
            (index / self.columns) as f32 * self.row_pitch,
        )
    }

    fn pitch(&self, count: usize) -> f32 {
        count.div_ceil(self.columns) as f32 * self.row_pitch
    }
}

fn render_grid(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    rows: &[AssetRow],
    visible_ids: &[AssetId],
    tree_open: bool,
) -> bool {
    let avail_h = ui.available_size().y;
    let width = ui.available().width();
    let compact = avail_h < 196.0 || width < 270.0 || panel.grid_item_size < 80.0;
    let gap = if compact { 4.0 } else { 8.0 };
    let inset = if compact { 3.0 } else { 8.0 };
    let thumb = compact.then(|| compact_thumbnail(panel.grid_item_size));
    let wanted = thumb.map_or_else(|| tile_width(panel.grid_item_size), |side| side + 150.0);
    let count = rows.len() - visible_ids.len();
    let layout = |width: f32| {
        let room = (width - 2.0 * inset).max(1.0);
        let folders = Grid::folders(room, gap, compact, tree_open);
        let files = Grid::new(room, gap, wanted, thumb);
        let split = folders.pitch(count);
        let trailing = if tree_open && visible_ids.is_empty() {
            0.0
        } else {
            gap
        };
        let height = split + files.pitch(visible_ids.len()) + 2.0 * inset - trailing;
        (folders, files, split, height)
    };
    let mut grid = layout(width);
    let has_gutter = grid.3 > avail_h;
    if has_gutter {
        grid = layout(width - ScrollArea::GUTTER);
    }
    let (folders, files, split, height) = grid;
    let mut area = ScrollArea::new(avail_h)
        .auto_shrink(false)
        .inset(0.0)
        .spacing(0.0)
        .gutter(has_gutter);
    if let Some(place) = place_to_show(panel, visible_ids) {
        let top = inset + split + files.offset(place, gap).y;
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
                let min = origin + Vec2::new(0.0, y) + grid.offset(i, gap);
                let card = Rect::from_min_size(min, grid.size);
                if card.max.y <= clip.min.y || card.min.y >= clip.max.y {
                    record_scrolled_away(ui, row, card_id(row));
                    continue;
                }
                over_card |= ui.contains_pointer(card);
                render_grid_card(ui, panel, icons, row, card, grid.thumb, visible_ids);
            }
        }
    });
    over_card
}

fn thumbnail(ui: &mut Ui, icons: &HashMap<String, TextureId>, row: &AssetRow, thumb: Rect) {
    let style = ui.style();
    if row.folder_count.is_none() {
        ui.painter()
            .rect_filled(thumb, style.rounding.small, style.palette.window);
    }
    if let Some(texture) = row.thumb {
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
            if row.folder_count.is_some() {
                thumb.height().min(22.0)
            } else {
                (thumb.height() * 0.72).clamp(16.0, 40.0)
            },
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
    thumb_h: f32,
    visible_ids: &[AssetId],
) {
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

    if let Some(count) = row.folder_count.filter(|_| card.height() == GRID_FOLDER_H) {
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
        let count = count.to_string();
        let size = ui.painter().measure_text(&count, style.fonts.body, None);
        let at = Pos2::new(card.max.x - 6.0 - size.x, center.y - size.y * 0.5);
        ui.painter().text(
            at,
            &count,
            style.fonts.body,
            style.palette.text_secondary,
            None,
        );
        let x = center.x + 14.0;
        super::pick_list::found_text(
            ui,
            x,
            card,
            at.x - x - 6.0,
            &row.label,
            &panel.search_text,
            style.palette.text,
        );
        folder_tile(ui, icons, panel, row, &resp);
        ui.end_scope();
        return;
    }
    let style = ui.style();
    if is_selected {
        ui.painter()
            .rect_filled(card, style.rounding.small, style.palette.selection_fill);
        ui.painter().selection_line(card, &style);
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
    let thumb = Rect::from_min_size(Pos2::new(card.min.x + 1.0, y), Vec2::splat(thumb_h));
    thumbnail(ui, icons, row, thumb);
    let thickness = style.metrics.edge_accent;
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
        let name = display_name(&row.name, &row.label, query);
        let (first, rest) = if compact {
            ("", name)
        } else {
            name_lines(name, query, |s| {
                ui.painter().measure_text(s, body, None).x <= max
            })
        };
        let two_lines = !first.is_empty() && !rest.is_empty();
        let kind_y = (label_rect.center().y + if two_lines { 8.0 } else { 0.0 }).floor();
        let mut y = kind_y - if two_lines { 32.0 } else { 16.0 };
        if !first.is_empty() {
            crusty_gui::widgets::marked_text(ui, Pos2::new(x, y), first, query, body, name_color);
            y += 16.0;
        }
        if !rest.is_empty() {
            let text = truncate_to_width(ui, rest, body, max);
            crusty_gui::widgets::marked_text(ui, Pos2::new(x, y), &text, query, body, name_color);
        }
        let kind = row
            .folder_count
            .map(item_count)
            .unwrap_or_else(|| row.kind().to_owned());
        let size = style.fonts.small.max(11.0);
        ui.painter().text(
            Pos2::new(x, kind_y),
            &kind,
            size,
            style.palette.text_secondary.lerp(style.palette.text, 0.18),
            None,
        );
    }

    // Interactions.
    if row.folder_count.is_some() {
        folder_tile(ui, icons, panel, row, &resp);
    } else if !is_renaming {
        if resp.clicked {
            handle_asset_click(ui, panel, row.id, visible_ids);
        }
        if resp.double_clicked(ui) {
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
/// Drop less important columns before they squeeze out the name.
fn list_columns(width: f32, desired: f32) -> [f32; 4] {
    let modified = if width >= 564.0 { 140.0 } else { 0.0 };
    let size = if width >= 370.0 { 90.0 } else { 0.0 };
    if width < 260.0 {
        return [width, 0.0, 0.0, 0.0];
    }
    // A drag trades room with Type. Size and Modified stay at the right edge.
    let room = width - size - modified;
    let name = desired.clamp(136.0, room - 124.0);
    [name, room - name, size, modified]
}

fn render_list(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    rows: &[AssetRow],
    visible_ids: &[AssetId],
) -> bool {
    let sort_id = Id::new("ab_list_sort");
    let mut sort = ui
        .ctx()
        .memory
        .data_get::<ListSortState>(sort_id)
        .copied()
        .unwrap_or(ListSortState { col: 0, asc: true });

    // Header row.
    let header = ui.allocate(Vec2::new(ui.available().width(), 22.0));
    let body = ui.style().fonts.body;
    let text_color = ui.style().palette.text;
    let dim = ui.style().palette.text_secondary;
    let mut x = header.min.x + 8.0;
    let resize = Id::new("asset name width");
    let desired = ui
        .ctx_mut()
        .memory
        .data_get_mut::<f32>(resize)
        .copied()
        .unwrap_or(f32::INFINITY);
    let available = header.width() - 8.0 - ScrollArea::GUTTER;
    let widths = list_columns(available, desired);
    for (i, label) in ["Name", "Type", "Size", "Modified"].into_iter().enumerate() {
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
        let tx = if col >= 2 {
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
            let ax = if col >= 2 { tx - 8.0 } else { tx + sz.x + 8.0 };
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
        let center = Pos2::new(header.min.x + widths[0], header.center().y);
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
                let max = available - 124.0 - widths[2] - widths[3];
                ui.ctx_mut()
                    .memory
                    .data_insert(resize, (pointer.x - header.min.x).clamp(136.0, max));
            }
        }
    }
    ui.separator();

    let avail_h = ui.available_size().y;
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
        for row in rows {
            over_row |= render_list_row(ui, panel, icons, row, visible_ids, widths);
        }
    });
    over_row
}

/// Which of the shown ones the panel has to scroll to, in this frame only.
fn place_to_show(panel: &mut AssetBrowserPanel, visible_ids: &[AssetId]) -> Option<usize> {
    let asset = panel.scrolls_to.take()?;
    visible_ids.iter().position(|id| *id == asset)
}

fn render_list_row(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    row: &AssetRow,
    visible_ids: &[AssetId],
    widths: [f32; 4],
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
        ui.painter().selected_row(row_rect, 0.0, &style);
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
    ui.painter().line_segment(
        Pos2::new(row_rect.min.x, row_rect.max.y - 1.0),
        Pos2::new(row_rect.max.x, row_rect.max.y - 1.0),
        1.0,
        style.palette.stroke.with_alpha(0.4),
    );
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
        super::pick_list::found_text(
            ui,
            name_x,
            row_rect,
            widths[0] - 36.0,
            display_name(&row.name, &row.label, &panel.search_text),
            &panel.search_text,
            style.palette.text,
        );
    }

    // Type / Size / Modified columns.
    let mut cx = left + widths[0];
    for (i, label) in [row.kind(), &row.size_str, &row.modified_str]
        .into_iter()
        .enumerate()
    {
        let w = widths[i + 1];
        if w <= 0.0 {
            continue;
        }
        let family = if i == 0 {
            FontFamily::Ui
        } else {
            FontFamily::Mono
        };
        let text = truncate_to_width_family(ui, label, body, w - 8.0, family);
        let sz = ui.painter().measure_text_family(&text, body, None, family);
        let x = if i == 0 {
            cx + 2.0
        } else {
            cx + w - sz.x - 8.0
        };
        ui.painter().text_family(
            Pos2::new(x, center_y - sz.y * 0.5),
            &text,
            body,
            dim,
            None,
            family,
        );
        cx += w;
    }

    // Interactions.
    if row.folder_count.is_some() {
        folder_tile(ui, icons, panel, row, &resp);
    } else if !is_renaming {
        if resp.clicked {
            handle_asset_click(ui, panel, row.id, visible_ids);
        }
        if resp.double_clicked(ui) {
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
            format!("Content/{path}\n\nThis deletes the file from disk. You can’t undo it.")
        }
        DeleteTarget::Folder { .. } => format!(
            "Content/{path}\n\nThis deletes the folder and everything in it from disk ({}). You \
             can’t undo it.",
            item_count(confirmation.file_count)
        ),
    };
    let more = |ui: &mut Ui| {
        if !users.is_empty() {
            used_by(ui, users, &confirmation.pictures, icons);
        }
        if confirmation.unreadable > 0 {
            ui.add_space(8.0);
            let count = group_digits(confirmation.unreadable as u64);
            let text = format!("Couldn’t check {count} files for references.");
            Note::new(&text).warning().show(ui);
        }
    };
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
fn used_by(
    ui: &mut Ui,
    users: &[String],
    pictures: &HashMap<String, &'static str>,
    icons: &HashMap<String, TextureId>,
) {
    const USER_H: f32 = 24.0;
    const PAD: f32 = 8.0;
    /// The half of one says that there are more.
    const MOST: f32 = 5.5;
    let count = group_digits(users.len() as u64);
    let title = SectionTitle::new("Used by").note(&count);
    title.show(ui);
    let style = ui.style();
    let height = USER_H * (users.len() as f32).min(MOST);
    let slot = Rect::from_min_size(ui.cursor(), Vec2::new(ui.available_size().x, height));
    ui.painter()
        .rect_filled(slot, style.rounding.widget, style.read_ground());
    let list = ScrollArea::new(height).auto_shrink(false).inset(0.0);
    list.spacing(0.0).show(ui, |ui| {
        for user in users {
            let row = ui.allocate(Vec2::new(ui.available_size().x, USER_H));
            // An entity of an open scene, with the picture it has in the Hierarchy, or else
            // a file.
            let (icon, kind) = match AssetType::from_path(Path::new(user)) {
                AssetType::Unknown => (pictures.get(user).copied().unwrap_or("empty"), "Entity"),
                _ => (AssetType::icon_of(user), AssetType::name_of(user)),
            };
            if let Some(icon) = icons.get(icon) {
                let center = Pos2::new(row.min.x + PAD + 8.0, row.center().y);
                paint_icon(ui, *icon, center, 16.0, own_colors(false));
            }
            let dim = style.palette.text_secondary;
            let kind_w = ui.painter().measure_text(kind, style.fonts.body, None).x;
            let end = row.max.x - PAD - kind_w;
            line_text(ui, end, row, kind_w + 1.0, kind, dim);
            let left = row.min.x + PAD + 24.0;
            let room = end - PAD - left;
            name_text(ui, left, row, room, user, style.palette.text);
            ui.record_named(Id::new(("user", user)), WidgetKind::Label, user, row);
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
    fn matching_extensions_are_part_of_the_caption() {
        for query in ["table", ".table", "abilities.table", "TABLE"] {
            assert_eq!(
                display_name("abilities", "abilities.table", query),
                "abilities.table"
            );
        }
        assert_eq!(display_name("floor", "floor.FBX", ".fbx"), "floor.FBX");
        assert_eq!(display_name("floor", "floor.FBX", "flo"), "floor");
    }

    #[test]
    fn captions_use_two_lines_before_eliding_the_tail() {
        let fits = |text: &str| text.chars().count() <= 6;
        assert_eq!(name_lines("short", "", fits), ("short", ""));
        assert_eq!(name_lines("géométrie", "", fits), ("géomét", "rie"));
        assert_eq!(name_lines("walk.fbx", ".fbx", fits), ("walk", ".fbx"));
        assert_eq!(name_lines("Beta_Joint", "", fits), ("Beta_", "Joint"));
        assert_eq!(
            name_lines("a_very_long_name", "", fits),
            ("a_very", "_long_name")
        );
    }

    #[test]
    fn open_tree_leaves_the_first_files_in_view_at_720p() {
        let folders = Grid::folders(1100.0, 4.0, true, true);
        assert_eq!(folders.pitch(16), 52.0);
        assert_eq!(
            folders.offset(15, 4.0).y + folders.size.y,
            folders.pitch(16)
        );
        assert_eq!(Grid::folders(1100.0, 4.0, true, false).pitch(16), 92.0);
    }

    #[test]
    fn tile_sizes_and_kinds_stay_readable() {
        for width in [245.0, 474.0, 1096.0, 1410.0] {
            let folders = Grid::new(width, 4.0, 130.0, Some(36.0));
            let files = Grid::new(width, 4.0, 120.0, None);
            assert_eq!(folders.size.y, 42.0);
            assert_eq!(files.thumb + 2.0, files.size.x);
            for grid in [folders, files] {
                assert!((grid.offset(grid.columns - 1, 4.0).x + grid.size.x - width).abs() < 0.01);
                assert_eq!(grid.offset(grid.columns, 4.0).y, grid.pitch(1));
            }
        }
        assert_eq!(compact_thumbnail(48.0), 32.0);
        assert_eq!(compact_thumbnail(192.0), 64.0);
    }

    #[test]
    fn name_fills_the_list_and_resizes_without_detaching_metadata() {
        for width in [190.0, 260.0, 386.0, 492.0, 1440.0] {
            let auto = list_columns(width, f32::INFINITY);
            assert_eq!(auto.iter().sum::<f32>(), width);
            assert!(auto[1] == 0.0 || auto[1] == 124.0);
            let resized = list_columns(width, 420.0);
            assert_eq!(resized.iter().sum::<f32>(), width);
            assert_eq!(resized[2..], auto[2..]);
            assert_eq!(resized[0], auto[0].min(420.0));
        }
    }
}
