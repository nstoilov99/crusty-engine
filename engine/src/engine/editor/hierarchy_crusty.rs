//! Hierarchy panel rendered with crusty-gui.
//!
//! Reads/writes the [`HierarchyPanel`] state (shared row building and drop
//! validation live in `hierarchy_panel.rs`). An edit is a request to the host.

use std::collections::HashMap;
use std::ops::Range;
use std::time::Duration;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers};
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::{unique_segments, WidgetKind};
use crusty_gui::widgets::{
    context_menu_at, context_menu_opens, Button, Label, ScrollArea, TextEdit,
};
use hecs::Entity;
use uuid::Uuid;

use super::asset_browser_crusty::{carries_prefab, DragAsset};
use super::document::{is_between_parts, DropMode};
use super::hierarchy_panel::{
    shown_name, HierarchyPanel, HierarchyRequest, RowLook, VisibleRow, COL_PAD, ICON_SIZE, INDENT,
    ROW_HEIGHT, VISIBILITY_COL_WIDTH,
};
use super::icons::{own_colors, paint_icon, quiet_colors};
use super::instance_look::{Mark, Role};
use super::keymap::{Action, Context, Keymap};
use super::row_layout::{GAP, MARGIN};
use super::search_field::{search_field, SEARCH_H};
use super::Selection;
use crate::engine::assets::asset_source::with_slashes;
use crate::engine::ecs::hierarchy::{can_set_parent, children_of, Parent};
use crate::engine::ecs::resources::PlayMode;
use crate::engine::ecs::SceneView;

/// How wide the dot is that says that an instance is not as its prefab.
pub(super) const CHANGED_DOT: f32 = 6.0;

/// dnd payload carried while a hierarchy row is dragged.
struct DragEntity(Entity);

/// Borrowed hierarchy state (shared with `hierarchy_panel.rs`).
pub struct HierarchyPanelCtx<'a> {
    pub panel: &'a mut HierarchyPanel,
    pub scene: SceneView<'a>,
    /// What is at the top of the tree, in its order.
    pub roots: &'a [Entity],
    pub selection: &'a mut Selection,
    pub play_mode: PlayMode,
    /// GPU-uploaded hierarchy icon set keyed by SVG file stem
    /// (`RenderEvent::RenderThreadReady::crusty_icons`).
    pub icons: &'a HashMap<String, TextureId>,
    /// Streamed-world object (UE Landscape-style row), when streaming is
    /// active for the current scene.
    pub world_object: Option<&'a super::world_object::WorldObjectInfo>,
    /// Whether the keyboard is the scene's: the user is not working in the
    /// asset browser or in another document.
    pub has_keys: bool,
    pub keymap: &'a Keymap,
}

/// Draw the hierarchy into the dock tab's content rect (physical pixels).
pub fn hierarchy_panel(ui: &mut Ui, tab_rect: Rect, ctx: HierarchyPanelCtx) {
    let rect = tab_rect;
    // Zero item spacing: the header / separators / search stack is placed
    // at explicit offsets via add_space.
    let opts = UiOptions {
        padding: Vec2::new(0.0, 0.0),
        spacing: 0.0,
    };
    let panel_top = rect.min.y;
    ui.run_at(
        rect,
        Direction::TopDown,
        Id::new("engine_hierarchy_panel"),
        opts,
        |ui| {
            let HierarchyPanelCtx {
                panel,
                scene,
                roots,
                selection,
                play_mode,
                icons,
                world_object,
                has_keys,
                keymap,
            } = ctx;
            let read_only = play_mode != PlayMode::Edit;
            if read_only {
                panel.renaming = None;
            }

            // Escape: cancel rename / drag, else clear selection (mirrors
            // the panel top-of-frame handling).
            if ui.ctx().input.key_pressed(Key::Escape) {
                if panel.renaming.is_some() {
                    panel.renaming = None;
                } else if ui.ctx().dnd.holds::<DragEntity>() {
                    ui.ctx_mut().dnd.clear();
                } else if has_keys {
                    selection.clear();
                }
            }

            ui.add_space((panel_top + 8.0 - ui.cursor().y).max(0.0));
            render_tools(ui, panel, icons, read_only);
            ui.add_space(4.0);
            panel.follow_selection(scene, selection);
            panel.build_visible_rows(scene, roots);
            let tree = ui.available();
            render_tree(
                ui,
                panel,
                scene,
                selection,
                icons,
                read_only,
                world_object,
                keymap,
            );
            if !read_only {
                below_the_rows(ui, panel, scene, roots, keymap, tree);
            }
            if has_keys && !read_only {
                handle_keyboard_shortcuts(ui, panel, scene, selection, keymap);
            }
        },
    );
}

/// The search, and the button that adds an entity.
fn render_tools(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    icons: &HashMap<String, TextureId>,
    read_only: bool,
) {
    let (at, width) = (ui.cursor(), ui.available_size().x);
    ui.allocate(Vec2::new(width, SEARCH_H));
    let after = ui.cursor();
    let end = at.x + width - MARGIN;
    let add = Rect::from_min_max(
        Pos2::new(end - SEARCH_H, at.y),
        Pos2::new(end, at.y + SEARCH_H),
    );
    ui.set_cursor(Pos2::new(at.x + MARGIN, at.y));
    let width = (add.min.x - 4.0 - at.x - MARGIN).max(40.0);
    let hint = "Search entities";
    search_field(ui, icons, "search", &mut panel.search_text, hint, width);
    panel.filter_active = !panel.search_text.is_empty();
    ui.name_next("add");
    let button = Button::new("")
        .icon(icons.get("add").copied())
        .enabled(!read_only)
        .tooltip("Add Entity")
        .at(add);
    if button.show(ui).clicked {
        panel.requests.push(HierarchyRequest::Add);
    }
    ui.set_cursor(after);
}

#[allow(clippy::too_many_arguments)]
fn render_tree(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    scene: SceneView<'_>,
    selection: &mut Selection,
    icons: &HashMap<String, TextureId>,
    read_only: bool,
    world_object: Option<&super::world_object::WorldObjectInfo>,
    keymap: &Keymap,
) {
    // The way down to the selected row, for the lines that lead to it.
    let primary = selection.primary();
    let to_selected = primary.map_or(Vec::new(), |it| panel.rows_down_to(it));

    let avail_h = ui.available_size().y;
    let mut area = ScrollArea::new(avail_h);
    if let Some(at) = panel.take_reveal() {
        let row = at + usize::from(world_object.is_some());
        let top = row as f32 * ROW_HEIGHT;
        area = area.reveal(top, top + ROW_HEIGHT);
    }
    area.auto_shrink(false)
        .keep_gutter()
        .inset(0.0)
        // Rows are contiguous so consecutive tree-guide segments meet with
        // no visible gap (item_spacing.y = 0 for the same reason).
        .spacing(0.0)
        .show(ui, |ui| {
            if let Some(info) = world_object {
                render_world_row(ui, selection, icons, &info.name, panel.picking);
            }
            if panel.flat_rows.is_empty() {
                if panel.filter_active {
                    say_nothing_found(ui, panel);
                } else if world_object.is_none() {
                    let dim = ui.style().palette.text_secondary;
                    Label::new("No entities in scene").color(dim).show(ui);
                }
                panel.rows_end = ui.cursor().y;
                return;
            }
            // A row's path is `entities/<name>`; a second entity of the
            // same name is `<name>#2`, in row order.
            let names = ui.ctx().recording().then(|| {
                let rows = panel.flat_rows.iter();
                let names: Vec<_> = rows.map(|row| shown_name(scene, row.entity)).collect();
                let paths = unique_segments(names.iter().map(String::as_str));
                names.into_iter().zip(paths).collect::<Vec<_>>()
            });
            let all = 0..panel.flat_rows.len();
            let shown = rows_in_view(ui, all.len());
            ui.named("entities", |ui| {
                let names = names.as_deref();
                leave_out(ui, panel, selection, names, all.start..shown.start);
                for row in shown.clone() {
                    let path = names.as_ref().map(|names| names[row].1.as_str());
                    let row = (row, path);
                    render_row(
                        ui,
                        panel,
                        scene,
                        selection,
                        icons,
                        read_only,
                        keymap,
                        &to_selected,
                        row,
                    );
                }
                leave_out(ui, panel, selection, names, shown.end..all.end);
            });
            panel.rows_end = ui.cursor().y;
        });
}

/// Of `count` rows that start at the cursor, those that the scroll area shows.
fn rows_in_view(ui: &Ui, count: usize) -> Range<usize> {
    let (top, clip) = (ui.cursor().y, ui.clip_rect());
    let row = |y: f32| ((y - top) / ROW_HEIGHT).max(0.0);
    // What is negative or too large is cut off.
    let end = (row(clip.max.y).ceil() as usize).min(count);
    (row(clip.min.y).floor() as usize).min(end)..end
}

/// Room for `rows`, which are out of view. In the UI tree they are: a script that asks for one
/// is told that it is scrolled away, not that it does not exist.
fn leave_out(
    ui: &mut Ui,
    panel: &HierarchyPanel,
    selection: &Selection,
    names: Option<&[(String, String)]>,
    rows: Range<usize>,
) {
    ui.allocate(Vec2::new(0.0, rows.len() as f32 * ROW_HEIGHT));
    let Some(names) = names else {
        return;
    };
    for (row, (name, path)) in panel.flat_rows[rows.clone()].iter().zip(&names[rows]) {
        ui.name_next(path);
        let id = entity_row_id(row.entity);
        if let Some(node) = ui.record_hidden(id, WidgetKind::TreeNode, name) {
            node.checked = Some(selection.is_selected(row.entity));
        }
    }
}

fn entity_row_id(entity: Entity) -> Id {
    Id::new("hierarchy_row").with(entity.id() as u64)
}

/// Instead of the rows, when the search has no result.
fn say_nothing_found(ui: &mut Ui, panel: &mut HierarchyPanel) {
    let (at, style) = (ui.cursor(), ui.style());
    let room = ui.available().width() - 2.0 * MARGIN;
    let text = format!("No entities match \"{}\"", panel.search_text);
    let size = style.fonts.body;
    let shown = ui.painter().elide(&text, size, room, Elide::End);
    ui.set_cursor(Pos2::new(at.x + MARGIN, at.y + MARGIN));
    ui.name_next("nothing_found");
    Label::new(shown)
        .color(style.palette.text_secondary)
        .show(ui);
    let below = ui.cursor().y + GAP;
    ui.set_cursor(Pos2::new(at.x + MARGIN, below));
    ui.name_next("clear_search");
    if Button::new("Clear").show(ui).clicked {
        panel.search_text.clear();
    }
}

/// The rest of `tree`, where no row is.
fn below_the_rows(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    scene: SceneView<'_>,
    roots: &[Entity],
    keymap: &Keymap,
    tree: Rect,
) {
    let rows = std::mem::take(&mut panel.rows_end);
    let rest = Rect::from_min_max(Pos2::new(tree.min.x, rows.max(tree.min.y)), tree.max);
    ui.context_menu_for("hierarchy_empty_ctx", rest, |ui| {
        empty_menu(ui, panel, scene, roots, keymap);
    });
    if carries_prefab(ui) && ui.contains_pointer(rest) {
        let line = Rect::from_min_size(rest.min, Vec2::new(rest.width(), ROW_HEIGHT));
        show_drop(ui, line, Some(DropMode::InsertAbove));
        if let Some(asset) = ui.dnd_drop_target::<DragAsset>(rest) {
            let path = with_slashes(&asset.path);
            let target = None;
            let request = HierarchyRequest::DropPrefab { path, target };
            panel.requests.push(request);
        }
    }
}

/// Synthetic streamed-world row pinned above the entity tree (UE
/// Landscape-style): selectable, no chevron / rename / drag / visibility.
fn render_world_row(
    ui: &mut Ui,
    selection: &mut Selection,
    icons: &HashMap<String, TextureId>,
    name: &str,
    picking: bool,
) {
    let is_selected = selection.world_selected();
    let width = ui.available().width();
    let row_rect = ui.allocate(Vec2::new(width, ROW_HEIGHT));
    let clip = ui.clip_rect();
    if row_rect.max.y < clip.min.y || row_rect.min.y > clip.max.y {
        return;
    }

    let row_id = Id::new("hierarchy_world_row");
    ui.name_next("world");
    let resp = ui.interact(row_id, row_rect);
    if let Some(node) = ui.record(row_id, WidgetKind::TreeNode, name, row_rect) {
        node.checked = Some(is_selected);
    }
    let style = ui.style();
    if is_selected {
        ui.painter()
            .selected_row(row_rect, style.rounding.small, &style);
    } else if resp.hovered {
        ui.painter()
            .rect_filled(row_rect, style.rounding.small, style.palette.hover);
    }

    let center_y = 0.5 * (row_rect.min.y + row_rect.max.y);
    let icon_x = row_rect.min.x + INDENT + 8.0;
    let icon_rect = Rect::from_min_size(
        Pos2::new(icon_x, center_y - ICON_SIZE * 0.5),
        Vec2::splat(ICON_SIZE),
    );
    if let Some(&tex) = icons.get("terrain") {
        paint_icon(ui, tex, icon_rect.center(), ICON_SIZE, own_colors(false));
    }

    let color = if is_selected {
        style.palette.selection_text
    } else {
        style.palette.text
    };
    let size = style.fonts.body;
    let text_h = ui.painter().measure_text(name, size, None).y;
    ui.painter().text(
        Pos2::new(icon_rect.max.x + 12.0, center_y - text_h * 0.5),
        name,
        size,
        color,
        None,
    );

    if resp.clicked && !picking {
        selection.select_world();
    }
}

/// `path`: that of the row in the UI tree, while one is being recorded.
#[allow(clippy::too_many_arguments)]
fn render_row(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    scene: SceneView<'_>,
    selection: &mut Selection,
    icons: &HashMap<String, TextureId>,
    read_only: bool,
    keymap: &Keymap,
    to_selected: &[usize],
    (row_idx, path): (usize, Option<&str>),
) {
    let row = panel.flat_rows[row_idx];
    let VisibleRow {
        entity,
        id,
        depth,
        has_children,
        is_expanded,
        ..
    } = row;
    let RowLook {
        name,
        icon_stem,
        is_visible,
        missing_parent,
        role,
    } = row.look(scene);
    let is_selected = selection.is_selected(entity);
    let is_renaming = panel.renaming == Some(id);

    let width = ui.available().width();
    let row_rect = ui.allocate(Vec2::new(width, ROW_HEIGHT));
    let row_id = entity_row_id(entity);

    if let Some(path) = path {
        ui.name_next(path);
    }
    let row_resp = ui.interact(row_id, row_rect);
    // The row holds its parts and its menu, to the end of this function:
    // `Player/expand`, `Player/visible`, `Player/context/Delete`.
    ui.record_scope(row_id, WidgetKind::TreeNode, &name, row_rect, |node| {
        node.checked = Some(is_selected)
    });
    let dragging = ui.ctx().dnd.is_dragging();

    // Selection / hover backgrounds — painted first so they sit behind the
    // row's guides, icons and text. Selected uses the preset-invariant
    // selection pair; hover stays neutral (never combined with selection).
    let style = ui.style();
    if is_selected {
        ui.painter()
            .selected_row(row_rect, style.rounding.small, &style);
    } else if row_resp.hovered && !dragging && !is_renaming {
        ui.painter()
            .rect_filled(row_rect, style.rounding.small, style.palette.hover);
    }

    // Whole-row drag source, same id as the row interact so a completed
    // drag can't double as a click. Chevron / eye presses re-claim the
    // active widget below, which disarms this source.
    if !read_only && !is_renaming {
        ui.dnd_drag_source(row_id, row_rect, name.clone(), || DragEntity(entity));
    }

    draw_tree_guides(ui, row_rect, depth, row_idx, to_selected);

    let left = row_rect.min.x;
    let indent = depth as f32 * INDENT;
    let center_y = 0.5 * (row_rect.min.y + row_rect.max.y);

    // Chevron column — always reserved so icons align across rows.
    let chevron_rect = Rect::from_min_size(
        Pos2::new(left + indent, center_y - INDENT * 0.5),
        Vec2::splat(INDENT),
    );
    if has_children {
        ui.name_next("expand");
        let ch_resp = ui.interact(row_id.with("chevron"), chevron_rect);
        let center = chevron_rect.center();
        let s = 3.5;
        let color = if ch_resp.hovered {
            style.palette.text
        } else {
            style.palette.text_secondary
        };
        let (a, m, b) = if is_expanded {
            (
                Pos2::new(center.x - s, center.y - s * 0.45),
                Pos2::new(center.x, center.y + s * 0.55),
                Pos2::new(center.x + s, center.y - s * 0.45),
            )
        } else {
            (
                Pos2::new(center.x - s * 0.45, center.y - s),
                Pos2::new(center.x + s * 0.55, center.y),
                Pos2::new(center.x - s * 0.45, center.y + s),
            )
        };
        ui.painter().line_segment(a, m, 1.5, color);
        ui.painter().line_segment(m, b, 1.5, color);

        // Tail under the chevron: only when this row is an ancestor of the
        // selection and the trunk continues below.
        let selected_depth = to_selected.len().saturating_sub(1);
        let chevron_on_path = !to_selected.is_empty()
            && depth < selected_depth
            && to_selected.get(depth).copied() == Some(row_idx);
        if is_expanded && chevron_on_path {
            let tail_top = center.y + s + 2.0;
            let tail_bottom = row_rect.max.y + 1.0;
            if tail_bottom > tail_top {
                ui.painter().line_segment(
                    Pos2::new(center.x, tail_top),
                    Pos2::new(center.x, tail_bottom),
                    1.0,
                    style.palette.stroke_strong,
                );
            }
        }

        if ch_resp.clicked {
            if is_expanded {
                panel.expanded.remove(&id);
            } else {
                panel.expanded.insert(id);
            }
        }
    }

    // Entity icon: SVG texture when uploaded, faint dot fallback otherwise.
    // x layout: chevron box + 8px item spacing.
    let tint = match is_visible {
        true if !is_selected && !row_resp.hovered => quiet_colors(),
        is_visible => own_colors(!is_visible),
    };
    let icon_x = left + indent + INDENT + 8.0;
    let icon_rect = Rect::from_min_size(
        Pos2::new(icon_x, center_y - ICON_SIZE * 0.5),
        Vec2::splat(ICON_SIZE),
    );
    let icon = role.prefab.as_ref().map_or(icon_stem, |_| "prefab");
    if let Some(&tex) = icons.get(icon) {
        paint_icon(ui, tex, icon_rect.center(), ICON_SIZE, tint);
    } else {
        ui.painter()
            .circle_filled(icon_rect.center(), ICON_SIZE * 0.18, tint);
    }

    let lost = missing_parent.map(|it| format!("Its parent \"{it}\" is not in this scene"));
    let mark = match &lost {
        Some(_) => Some(Mark::Trouble),
        // What a script made while the game runs is nothing that somebody added.
        None => role.mark().filter(|it| !(read_only && *it == Mark::Added)),
    };
    if let Some(mark) = mark {
        let x = row_rect.max.x - VISIBILITY_COL_WIDTH - ICON_SIZE * 0.5;
        let at = Pos2::new(x, center_y);
        let icon = |stem| icons.get(stem).copied();
        match mark {
            Mark::Trouble => {
                if let Some(tex) = icon("warning") {
                    paint_icon(ui, tex, at, ICON_SIZE, own_colors(!is_visible));
                }
            }
            Mark::Changed => {
                let color = style.palette.accent_active;
                ui.painter().circle_filled(at, CHANGED_DOT * 0.5, color);
            }
            Mark::Added => {
                if let Some(tex) = icon("add") {
                    paint_icon(ui, tex, at, 12.0, style.palette.text_secondary);
                }
            }
        }
        if row_resp.hovered {
            if let Some(tip) = lost.or_else(|| role.tip()) {
                ui.tooltip_for(row_rect, &tip);
            }
        }
    }

    // Label / rename editor. Label x layout: icon + 8px spacing + 4px.
    let label_x = icon_rect.max.x + 12.0;
    if is_renaming {
        let edit_right = (label_x + 108.0).min(row_rect.max.x - VISIBILITY_COL_WIDTH);
        let edit_rect = Rect::from_min_max(
            Pos2::new(label_x, row_rect.min.y),
            Pos2::new(edit_right, row_rect.max.y),
        );
        let request_focus = std::mem::take(&mut panel.rename_needs_focus);
        let (out, _) = ui.run_at(
            edit_rect,
            Direction::TopDown,
            row_id.with("rename"),
            UiOptions {
                padding: Vec2::ZERO,
                spacing: 0.0,
            },
            |ui| {
                ui.name_next("rename");
                TextEdit::new(&mut panel.rename_buffer)
                    .width(100.0)
                    .request_focus(request_focus)
                    .show_full(ui)
            },
        );
        if out.submitted {
            panel.commit_rename(scene, entity);
        } else if out.cancelled {
            panel.renaming = None;
        } else if !out.focused && !request_focus {
            panel.commit_rename(scene, entity);
        }
    } else {
        let color = if !is_visible {
            style.palette.text_disabled
        } else if is_selected {
            style.palette.selection_text
        } else if role.is_part {
            style.palette.text_secondary
        } else {
            style.palette.text
        };
        let size = style.fonts.body;
        let end = match mark {
            Some(_) => VISIBILITY_COL_WIDTH + ICON_SIZE + GAP,
            None => VISIBILITY_COL_WIDTH,
        };
        let room = row_rect.max.x - end - label_x;
        let shown = ui.painter().elide(&name, size, room, Elide::End);
        let text_h = ui.painter().measure_text(&shown, size, None).y;
        ui.painter().text(
            Pos2::new(label_x, center_y - text_h * 0.5),
            &shown,
            size,
            color,
            None,
        );
    }

    ui.name_next("visible");
    if render_visibility_toggle(ui, row_id, row_rect, is_visible, read_only, icons) {
        panel
            .requests
            .push(HierarchyRequest::Show(entity, !is_visible));
    }

    // ─── row-wide interactions ────────────────────────────────────────
    if panel.picking && row_resp.clicked {
        panel.picked = Some(entity);
    } else if !is_renaming && row_resp.clicked {
        let is_down = |key| ui.ctx().input.modifiers.contains(key);
        let (ctrl, shift) = (is_down(Modifiers::CTRL), is_down(Modifiers::SHIFT));
        panel.click_row(selection, entity, ctrl, shift);
    }
    if !read_only {
        if row_resp.double_clicked(ui) && !panel.picking {
            panel.start_rename(scene, entity);
        }
        // The menu is about what is selected, so that is what somebody points at.
        let menu_at = context_menu_opens(ui, row_rect);
        if menu_at.is_some() && !selection.is_selected(entity) {
            panel.click_row(selection, entity, false, false);
        }
        context_menu_at(ui, ("hierarchy_ctx", entity.id() as u64), menu_at, |ui| {
            row_menu(ui, panel, scene, selection, keymap, (entity, &role));
        });
        handle_drop_of_prefab(ui, panel, scene, (entity, id), row_rect);
        handle_drag_drop(
            ui,
            panel,
            scene,
            entity,
            id,
            row_rect,
            has_children,
            is_expanded,
        );
    }
    ui.end_scope();
}

/// What can be done with the selection, where `entity` with this role is the row that was clicked.
fn row_menu(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    scene: SceneView<'_>,
    selection: &Selection,
    keymap: &Keymap,
    (entity, role): (Entity, &Role),
) {
    let key = |action| keymap.chord_label(action).unwrap_or_default();
    let parent_of = |entity| scene.get::<&Parent>(entity).ok().map(|it| it.0);
    let is_one = selection.all().len() == 1;
    // The root of a prefab stays, and stays the only one.
    let can_go = !panel.in_prefab || selection.all().iter().all(|it| parent_of(*it).is_some());
    let mut ask = None;
    if ui.menu_item_shortcut("Cut", key(Action::CUT), can_go) {
        ask = Some(HierarchyRequest::Cut);
    }
    if ui.menu_item_shortcut("Copy", key(Action::COPY), true) {
        ask = Some(HierarchyRequest::Copy);
    }
    if ui.menu_item_shortcut("Paste", key(Action::PASTE), panel.can_paste) {
        ask = Some(HierarchyRequest::Paste(Some(entity)));
    }
    if ui.menu_item_shortcut("Duplicate", key(Action::DUPLICATE), can_go) {
        ask = Some(HierarchyRequest::Duplicate);
    }
    ui.separator();
    if ui.menu_item_shortcut("Rename", key(Action::RENAME_OBJECT), is_one) {
        panel.start_rename(scene, entity);
    }
    if ui.menu_item_shortcut("Delete", key(Action::DELETE), can_go) {
        ask = Some(HierarchyRequest::Delete);
    }
    ui.separator();
    if ui.menu_item_enabled("Add Empty Child", is_one) {
        ask = Some(HierarchyRequest::AddChild(entity));
    }
    // In a prefab all stays below its root.
    let above = parent_of(entity).map(|parent| !panel.in_prefab || parent_of(parent).is_some());
    let can_leave = is_one && !role.is_part && above == Some(true);
    if ui.menu_item_enabled("Unparent", can_leave) {
        ask = Some(HierarchyRequest::Unparent(entity));
    }
    if ui.menu_item_shortcut("Focus", key(Action::FOCUS_SELECTION), true) {
        ask = Some(HierarchyRequest::Focus);
    }
    ui.separator();
    if let Some(prefab) = &role.prefab {
        // A variant opens without the prefab that it is made from.
        let is_there = !role.trouble.as_ref().is_some_and(|it| it.path() == prefab);
        if ui.menu_item_enabled("Open Prefab", is_one && is_there) {
            ask = Some(HierarchyRequest::OpenPrefab(prefab.clone()));
        }
    }
    let create = match role.prefab {
        Some(_) => "Create Prefab Variant\u{2026}",
        None => "Create Prefab\u{2026}",
    };
    ui.name_next(create.trim_end_matches('\u{2026}'));
    // Of what none can be made, the answer says why.
    if ui.menu_item_enabled(create, is_one) {
        ask = Some(HierarchyRequest::CreatePrefab(entity));
    }
    if role.prefab.is_some() && !role.is_part {
        let is_whole = role.trouble.is_none();
        let id = scene.id_of(entity).filter(|_| is_one && is_whole);
        if ui.menu_item_enabled("Unlink Prefab", id.is_some()) {
            ask = id.map(HierarchyRequest::Unlink);
        }
    }
    ui.separator();
    let has_children = |it: &Entity| !children_of(scene.world(), *it).is_empty();
    let can_open = selection.all().iter().any(has_children);
    if let Some(open) = expand_items(ui, "Children", can_open) {
        panel.expand_all(scene, selection.all(), open);
    }
    panel.requests.extend(ask);
}

fn expand_items(ui: &mut Ui, what: &str, can: bool) -> Option<bool> {
    let mut item = |verb| ui.menu_item_enabled(format!("{verb} {what}"), can);
    let open = item("Expand").then_some(true);
    let close = item("Collapse").then_some(false);
    open.or(close)
}

/// Where there is no row.
fn empty_menu(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    scene: SceneView<'_>,
    roots: &[Entity],
    keymap: &Keymap,
) {
    if ui.menu_item("Add Entity") {
        panel.requests.push(HierarchyRequest::Add);
    }
    let key = keymap.chord_label(Action::PASTE).unwrap_or_default();
    if ui.menu_item_shortcut("Paste", key, panel.can_paste) {
        panel.requests.push(HierarchyRequest::Paste(None));
    }
    ui.separator();
    if let Some(open) = expand_items(ui, "All", !roots.is_empty()) {
        panel.expand_all(scene, roots, open);
    }
}

/// A prefab from the asset browser, on the row of an entity.
fn handle_drop_of_prefab(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    scene: SceneView<'_>,
    (entity, id): (Entity, Uuid),
    row: Rect,
) {
    if !carries_prefab(ui) || !ui.contains_pointer(row) {
        return;
    }
    let at = ui.ctx().input.pointer_pos.unwrap_or(row.center());
    let mode = panel.calculate_drop_mode(at.y, row.min.y, row.max.y);
    let is_root = scene.get::<&Parent>(entity).is_err();
    let is_valid = (mode == DropMode::MakeChild || !is_root || panel.can_have_more_roots())
        && !is_between_parts(scene.world(), entity, mode);
    show_drop(ui, row, is_valid.then_some(mode));
    if !is_valid {
        return;
    }
    if let Some(asset) = ui.dnd_drop_target::<DragAsset>(row) {
        if mode == DropMode::MakeChild {
            panel.expanded.insert(id);
        }
        panel.requests.push(HierarchyRequest::DropPrefab {
            path: with_slashes(&asset.path),
            target: Some((entity, mode)),
        });
    }
}

/// A 2px accent line between two rows, a 1px accent border to drop into one, and never the
/// fill of a row. `None`: it cannot be dropped here.
fn show_drop(ui: &mut Ui, row: Rect, mode: Option<DropMode>) {
    let style = ui.style();
    let (round, edge) = (style.rounding.small, style.metrics.border);
    match mode {
        Some(DropMode::InsertAbove) => draw_insertion_line(ui, row.min.y, row),
        Some(DropMode::InsertBelow) => draw_insertion_line(ui, row.max.y, row),
        Some(DropMode::MakeChild) => {
            let accent = style.palette.accent_active;
            ui.painter().rect_stroke(row, round, edge, accent);
            let plus_size = 14.0;
            let sz = ui.painter().measure_text("+", plus_size, None);
            let center = Pos2::new(row.max.x - 16.0, row.center().y);
            let at = Pos2::new(center.x - sz.x * 0.5, center.y - sz.y * 0.5);
            ui.painter().text(at, "+", plus_size, accent, None);
        }
        None => {
            let danger = style.palette.danger;
            ui.painter().rect_stroke(row, round, edge, danger);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_drag_drop(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    scene: SceneView<'_>,
    entity: Entity,
    id: Uuid,
    row_rect: Rect,
    has_children: bool,
    is_expanded: bool,
) {
    let source = ui.ctx().dnd.peek::<DragEntity>().map(|d| d.0);
    let Some(source) = source else {
        return;
    };
    if source == entity {
        return;
    }

    let is_hovered = ui.contains_pointer(row_rect);
    if is_hovered {
        let mouse_y = ui.ctx().input.pointer_pos.map(|p| p.y).unwrap_or(0.0);
        let mode = panel.calculate_drop_mode(mouse_y, row_rect.min.y, row_rect.max.y);
        let is_valid = panel.is_valid_drop(scene, source, entity, mode);

        show_drop(ui, row_rect, is_valid.then_some(mode));
        if is_valid {
            if let Some(DragEntity(source)) = ui.dnd_drop_target::<DragEntity>(row_rect) {
                panel.requests.push(HierarchyRequest::Drop {
                    source,
                    target: entity,
                    mode,
                });
                if mode == DropMode::MakeChild {
                    panel.expanded.insert(id);
                }
            }
        }

        if source != entity && can_set_parent(scene.world(), source, entity) {
            // Auto-expand a collapsed branch after hovering it for 500ms.
            if has_children && !is_expanded {
                if panel.drag_hover_entity != Some(entity) {
                    panel.drag_hover_entity = Some(entity);
                    panel.drag_hover_start = Some(crate::engine::utils::clock::now());
                } else if let Some(start) = panel.drag_hover_start {
                    if crate::engine::utils::clock::elapsed(start) > Duration::from_millis(500) {
                        panel.expanded.insert(id);
                        panel.drag_hover_entity = None;
                        panel.drag_hover_start = None;
                    }
                }
            }
        }
    } else if panel.drag_hover_entity == Some(entity) {
        panel.drag_hover_entity = None;
        panel.drag_hover_start = None;
    }
}

fn draw_insertion_line(ui: &mut Ui, line_y: f32, rect: Rect) {
    let accent = ui.style().palette.accent_active;
    ui.painter().line_segment(
        Pos2::new(rect.min.x, line_y),
        Pos2::new(rect.max.x, line_y),
        2.0,
        accent,
    );
    let arrow_left = rect.min.x - 8.0;
    let arrow_size = 5.0;
    ui.painter().convex_polygon_filled(
        vec![
            Pos2::new(arrow_left, line_y - arrow_size),
            Pos2::new(arrow_left + arrow_size * 1.5, line_y),
            Pos2::new(arrow_left, line_y + arrow_size),
        ],
        accent,
    );
}

/// Whether it was clicked.
fn render_visibility_toggle(
    ui: &mut Ui,
    row_id: Id,
    row_rect: Rect,
    is_visible: bool,
    read_only: bool,
    icons: &HashMap<String, TextureId>,
) -> bool {
    let center_y = 0.5 * (row_rect.min.y + row_rect.max.y);
    let eye_rect = Rect::from_center_size(
        Pos2::new(row_rect.max.x - VISIBILITY_COL_WIDTH * 0.5, center_y),
        Vec2::new(VISIBILITY_COL_WIDTH, ROW_HEIGHT - 2.0),
    );
    // While nothing can be edited, a click there is one on the row.
    let resp = (!read_only).then(|| ui.interact(row_id.with("eye"), eye_rect));
    if let Some(node) = ui.record(row_id.with("eye"), WidgetKind::Toggle, "", eye_rect) {
        node.checked = Some(is_visible);
        node.enabled = !read_only;
    }

    // The same eye in each row says nothing: it is there to click, and where it is shut.
    if is_visible && (read_only || !ui.contains_pointer(row_rect)) {
        return false;
    }
    let is_hovered = resp.as_ref().is_some_and(|resp| resp.hovered);
    let palette = ui.style().palette;
    let tint = match is_hovered || !is_visible {
        true => palette.text,
        false => palette.text_secondary,
    };

    let icon_rect = Rect::from_center_size(eye_rect.center(), Vec2::splat(ICON_SIZE));
    let stem = if is_visible { "visible" } else { "hidden" };
    if let Some(&tex) = icons.get(stem) {
        paint_icon(ui, tex, icon_rect.center(), ICON_SIZE, tint);
    } else {
        let glyph = if is_visible { "\u{25C9}" } else { "\u{25CB}" };
        let sz = ui.painter().measure_text(glyph, ICON_SIZE, None);
        let c = icon_rect.center();
        ui.painter().text(
            Pos2::new(c.x - sz.x * 0.5, c.y - sz.y * 0.5),
            glyph,
            ICON_SIZE,
            tint,
            None,
        );
    }

    if is_hovered {
        ui.tooltip_for(
            eye_rect,
            if is_visible {
                "Hide in editor"
            } else {
                "Show in editor"
            },
        );
    }

    resp.is_some_and(|resp| resp.clicked)
}

/// Draw the Godot-style guide path leading to the selected entity — a port
/// of `HierarchyPanel::draw_tree_guides` (see that function for the trunk
/// index-range scheme).
fn draw_tree_guides(
    ui: &mut Ui,
    row_rect: Rect,
    depth: usize,
    row_idx: usize,
    to_selected: &[usize],
) {
    if depth == 0 || to_selected.is_empty() {
        return;
    }

    let row_top = row_rect.min.y - 1.0;
    let row_bottom = row_rect.max.y + 1.0;
    let row_middle = 0.5 * (row_rect.min.y + row_rect.max.y);
    let left = row_rect.min.x;

    let stroke_color = ui.style().palette.stroke_strong;
    let selected_depth = to_selected.len().saturating_sub(1);

    let trunk_top = |c: usize| -> bool {
        c < selected_depth && to_selected[c] < row_idx && row_idx <= to_selected[c + 1]
    };
    let trunk_bottom = |c: usize| -> bool {
        c < selected_depth && to_selected[c] <= row_idx && row_idx < to_selected[c + 1]
    };

    for c in 0..depth.saturating_sub(1) {
        if trunk_top(c) && trunk_bottom(c) {
            let x = left + COL_PAD + c as f32 * INDENT;
            ui.painter().line_segment(
                Pos2::new(x, row_top),
                Pos2::new(x, row_bottom),
                1.0,
                stroke_color,
            );
        }
    }

    let parent_col = depth - 1;
    let x_parent = left + COL_PAD + parent_col as f32 * INDENT;
    let x_hook_end = left + depth as f32 * INDENT;

    if trunk_top(parent_col) {
        ui.painter().line_segment(
            Pos2::new(x_parent, row_top),
            Pos2::new(x_parent, row_middle),
            1.0,
            stroke_color,
        );
    }

    let hook_lit = depth <= selected_depth && to_selected.get(depth).copied() == Some(row_idx);
    if hook_lit {
        ui.painter().line_segment(
            Pos2::new(x_parent, row_middle),
            Pos2::new(x_hook_end, row_middle),
            1.0,
            stroke_color,
        );
    }

    if trunk_bottom(parent_col) {
        ui.painter().line_segment(
            Pos2::new(x_parent, row_middle),
            Pos2::new(x_parent, row_bottom),
            1.0,
            stroke_color,
        );
    }
}

fn handle_keyboard_shortcuts(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    scene: SceneView<'_>,
    selection: &Selection,
    keymap: &Keymap,
) {
    // Don't fire while any text field (search / rename / console) has focus.
    if ui.ctx().memory.focused_widget.is_some() {
        return;
    }
    // The other ones are the host's, which reads the same presses after this pass.
    let pressed = keymap.pressed(&ui.ctx().input, Context::Global);
    if (pressed.iter()).any(|(_, action)| *action == Action::RENAME_OBJECT) {
        if let Some(entity) = selection.primary() {
            panel.start_rename(scene, entity);
        }
    }
}
