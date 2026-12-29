//! Scene hierarchy panel state.
//!
//! The old rendering fns (`show`, `show_contents`, `render_header`,
//! `render_search`, `render_tree`, `render_row`, `draw_tree_guides`,
//! `render_visibility_toggle`, `render_context_menu`, `handle_drag_drop`,
//! `draw_insertion_line`, `render_drag_ghost`, `handle_keyboard_shortcuts`)
//! were removed; the crusty analog lives in `hierarchy_crusty`.

use super::selection::Selection;
use crate::engine::animation::{AnimationPlayer, SkeletonInstance};
use crate::engine::audio::AudioEmitter;
use crate::engine::ecs::{
    hierarchy::{can_set_parent, get_root_entities, remove_parent, set_parent},
    Camera, Children, DirectionalLight, EditorVisibility, EntityGuid, MeshRenderer, Name, Parent,
    ParticleEffect, PointLight, Sky, SpotLight, Transform,
};
use crate::engine::physics::Collider;
use game_shared::components::CharacterMovement;
use hecs::{Entity, World};
use smallvec::SmallVec;
use std::collections::HashSet;
use std::time::Instant;

/// Drop mode for drag-and-drop operations
/// Determined by mouse Y position within the row
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum DropMode {
    /// Insert above target (top 25% of row) - makes sibling before target
    InsertAbove,
    /// Make child of target (middle 50% of row) - makes child of target
    MakeChild,
    /// Insert below target (bottom 25% of row) - makes sibling after target
    InsertBelow,
}

/// One visible row in the flattened hierarchy list.
#[allow(dead_code)]
pub(crate) struct VisibleRow {
    pub(crate) entity: Entity,
    pub(crate) depth: usize,
    pub(crate) name: String,
    pub(crate) has_children: bool,
    pub(crate) is_expanded: bool,
    /// File stem of the entity's icon, from `entity_icon_stem`.
    pub(crate) icon_stem: &'static str,
    /// Editor visibility flag, mirrored into the row so render code can
    /// dim the entry without re-querying. True == shown.
    pub(crate) is_visible: bool,
    /// Per-ancestor (and self) "is this the last sibling at its depth?" flags.
    /// Index `d` covers the chain element at depth `d`; index `depth` is the
    /// row itself. Used to render Godot-style L / T tree connectors:
    ///   - passing column `d` (0 ≤ d < depth-1) draws a full vertical iff
    ///     `!chain_is_last[d + 1]` (the descendant we belong to has more
    ///     siblings still to come).
    ///   - parent column `depth - 1` draws an L when `chain_is_last[depth]`
    ///     is true, a T otherwise.
    pub(crate) chain_is_last: SmallVec<[bool; 16]>,
    /// Full ancestor chain — entities from root down to `self` inclusive.
    /// Length == `depth + 1`. Used to compute which guide columns at this
    /// row are on the path to the selected entity (so the whole path can be
    /// highlighted, not only the selected row's own hook).
    pub(crate) entity_chain: SmallVec<[Entity; 16]>,
}

pub(crate) const ROW_HEIGHT: f32 = 22.0;
/// Horizontal spacing used for both indentation and tree-guide column centers.
pub(crate) const INDENT: f32 = 16.0;
/// Distance from the row's content left edge to column 0's center.
pub(crate) const COL_PAD: f32 = 8.0;
/// Pixel size icons are drawn at inside the row.
pub(crate) const ICON_SIZE: f32 = 16.0;
/// Width reserved on the right edge for the visibility eye column. Keeps the
/// icon away from the panel's right resize edge so clicking it never grabs
/// the dock separator.
pub(crate) const VISIBILITY_COL_WIDTH: f32 = 22.0;

/// Scene Hierarchy Panel state
pub struct HierarchyPanel {
    /// Search/filter text
    pub(crate) search_text: String,
    /// Entity being renamed (if any)
    pub(crate) renaming_entity: Option<Entity>,
    /// Text buffer for renaming
    pub(crate) rename_buffer: String,
    /// Drag source entity (only written by the crusty tree; kept for future
    /// use by shared drop-mode helpers).
    #[allow(dead_code)]
    pub(crate) drag_source: Option<Entity>,
    /// Show only matching entities when filtering
    pub(crate) filter_active: bool,
    /// Expanded state for entities (by entity id)
    pub(crate) expanded: HashSet<u64>,
    /// Explicit ordering of root entities
    root_order: Vec<Entity>,
    /// Entity being hovered during drag (for auto-expand)
    pub(crate) drag_hover_entity: Option<Entity>,
    /// When drag hover started (for auto-expand delay)
    pub(crate) drag_hover_start: Option<Instant>,
    /// Set by the context menu's Delete, taken by the host.
    delete_request: Option<Entity>,
    /// A click on a row answers the eyedropper of the inspector and selects
    /// nothing.
    pub picking: bool,
    pub(crate) picked: Option<Entity>,
    /// Whether the panel changed something a scene file holds.
    edited_scene: bool,
    /// Reusable buffer for flat visible rows (avoids per-frame allocation).
    pub(crate) flat_rows: Vec<VisibleRow>,
    /// One-shot flag: the rename editor should grab keyboard focus on its
    /// next frame. Set by `start_rename`, consumed by the crusty port.
    pub(crate) rename_needs_focus: bool,
    /// The selected entities the tree knows of, and the one whose row has yet to
    /// come into view: a filter may keep it out.
    known_selection: HashSet<Entity>,
    reveal: Option<Entity>,
}

impl Default for HierarchyPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl HierarchyPanel {
    pub fn new() -> Self {
        Self {
            search_text: String::new(),
            renaming_entity: None,
            rename_buffer: String::new(),
            drag_source: None,
            filter_active: false,
            expanded: HashSet::new(),
            root_order: Vec::new(),
            drag_hover_entity: None,
            drag_hover_start: None,
            delete_request: None,
            picking: false,
            picked: None,
            edited_scene: false,
            flat_rows: Vec::new(),
            rename_needs_focus: false,
            known_selection: HashSet::new(),
            reveal: None,
        }
    }

    /// Get the current root entity ordering (for scene serialization)
    pub fn root_order(&self) -> &[Entity] {
        &self.root_order
    }

    /// Set the root entity ordering (after scene loading)
    pub fn set_root_order(&mut self, order: Vec<Entity>) {
        self.root_order = order;
    }

    /// Sync `root_order` with the world's actual root entities.
    pub fn sync_root_order(&mut self, world: &World) {
        let current_roots: HashSet<Entity> = get_root_entities(world).into_iter().collect();
        self.root_order.retain(|e| current_roots.contains(e));
        for root in current_roots {
            if !self.root_order.contains(&root) {
                self.root_order.push(root);
            }
        }
    }

    pub(crate) fn move_root(&mut self, entity: Entity, new_index: usize) {
        if let Some(current) = self.root_order.iter().position(|&e| e == entity) {
            self.root_order.remove(current);
            let clamped = new_index.min(self.root_order.len());
            self.root_order.insert(clamped, entity);
        }
    }

    /// Go to what something else than the tree has selected, and open its
    /// parents. What is only taken out of the selection moves nothing. Before
    /// the rows are made.
    pub(crate) fn follow_selection(&mut self, world: &World, selection: &Selection) {
        let is_new = |e: &Entity| !self.known_selection.contains(e);
        let new: Vec<Entity> = selection.all().copied().filter(is_new).collect();
        let shown = match new[..] {
            [one] => Some(one),
            _ => selection.primary().filter(|e| new.contains(e)),
        };
        let waiting = self.reveal.filter(|&e| selection.is_selected(e));
        self.selected_in_tree(selection);
        self.reveal = shown.or(waiting);
        let parent = |of: Entity| world.get::<&Parent>(of).ok().map(|p| p.0);
        // Once: the user can close them again while the row is still missing.
        let first = shown.and_then(parent);
        for above in std::iter::successors(first, |&e| parent(e)) {
            self.expanded.insert(above.id() as u64);
        }
    }

    /// The row to scroll to, once.
    pub(crate) fn take_reveal(&mut self) -> Option<usize> {
        let entity = self.reveal?;
        let row = self.flat_rows.iter().position(|r| r.entity == entity)?;
        self.reveal = None;
        Some(row)
    }

    /// The tree made this selection itself: it stays where it is.
    pub(crate) fn selected_in_tree(&mut self, selection: &Selection) {
        self.known_selection.clear();
        self.known_selection.extend(selection.all());
        self.reveal = None;
    }

    // ─── flat-row construction ─────────────────────────────────────────

    /// Build a flat visible-row list by walking the hierarchy top-down.
    /// Respects expand/collapse and filter state.
    pub(crate) fn build_visible_rows(&mut self, world: &World) {
        self.flat_rows.clear();

        let roots: Vec<Entity> = self.root_order.clone();
        let last_idx = roots.len().saturating_sub(1);
        let parent_is_last: SmallVec<[bool; 16]> = SmallVec::new();
        let parent_entities: SmallVec<[Entity; 16]> = SmallVec::new();
        for (i, root) in roots.into_iter().enumerate() {
            let is_last = i == last_idx;
            self.collect_rows(world, root, 0, &parent_is_last, &parent_entities, is_last);
        }
    }

    fn collect_rows(
        &mut self,
        world: &World,
        entity: Entity,
        depth: usize,
        parent_chain_is_last: &[bool],
        parent_entity_chain: &[Entity],
        is_last_sibling: bool,
    ) {
        let name = world
            .get::<&Name>(entity)
            .map(|n| n.0.clone())
            .unwrap_or_else(|_| format!("Entity {:?}", entity.id()));

        if self.filter_active && !self.matches_filter(&name, world, entity) {
            return;
        }

        let children: Vec<Entity> = world
            .get::<&Children>(entity)
            .map(|c| c.0.clone())
            .unwrap_or_default();

        let has_children = !children.is_empty();
        let entity_id = entity.id() as u64;
        let is_expanded = self.expanded.contains(&entity_id);
        let icon_stem = Self::entity_icon_stem(world, entity);
        let is_visible = world
            .get::<&EditorVisibility>(entity)
            .map(|v| v.visible)
            .unwrap_or(true);

        // Build this row's chain: parent chain + self's last-sibling flag.
        let mut chain_is_last: SmallVec<[bool; 16]> =
            SmallVec::with_capacity(parent_chain_is_last.len() + 1);
        chain_is_last.extend_from_slice(parent_chain_is_last);
        chain_is_last.push(is_last_sibling);

        // And the entity chain: parent entities + self.
        let mut entity_chain: SmallVec<[Entity; 16]> =
            SmallVec::with_capacity(parent_entity_chain.len() + 1);
        entity_chain.extend_from_slice(parent_entity_chain);
        entity_chain.push(entity);

        self.flat_rows.push(VisibleRow {
            entity,
            depth,
            name,
            has_children,
            is_expanded,
            icon_stem,
            is_visible,
            chain_is_last: chain_is_last.clone(),
            entity_chain: entity_chain.clone(),
        });

        if has_children && is_expanded {
            let last_idx = children.len().saturating_sub(1);
            for (i, child) in children.into_iter().enumerate() {
                let child_is_last = i == last_idx;
                self.collect_rows(
                    world,
                    child,
                    depth + 1,
                    &chain_is_last,
                    &entity_chain,
                    child_is_last,
                );
            }
        }
    }
    /// The icon of an entity: its file stem in `engine/icons`. The most
    /// telling component wins.
    pub(crate) fn entity_icon_stem(world: &World, entity: Entity) -> &'static str {
        let Ok(e) = world.entity(entity) else {
            return "empty";
        };
        if e.has::<Camera>() {
            "camera"
        } else if e.has::<DirectionalLight>() || e.has::<Sky>() {
            "directional-light"
        } else if e.has::<PointLight>() {
            "point-light"
        } else if e.has::<SpotLight>() {
            "light"
        } else if e.has::<CharacterMovement>() {
            "character"
        } else if e.has::<ParticleEffect>() {
            "particles"
        } else if e.has::<AudioEmitter>() {
            "audio"
        } else if e.has::<AnimationPlayer>() || e.has::<SkeletonInstance>() {
            "skeleton"
        } else if e.has::<MeshRenderer>() {
            "mesh"
        } else if e.has::<Collider>() {
            "collider"
        } else if e.has::<Children>() {
            "group"
        } else {
            "empty"
        }
    }

    /// Set (or insert) the `EditorVisibility` component.
    pub(crate) fn set_visibility(world: &mut World, entity: Entity, new_visible: bool) {
        // Scope the mutable component borrow so it's dropped before
        // `insert_one` (which needs a mutable borrow of the world itself).
        let updated = {
            if let Ok(mut existing) = world.get::<&mut EditorVisibility>(entity) {
                existing.visible = new_visible;
                true
            } else {
                false
            }
        };
        if !updated {
            let _ = world.insert_one(
                entity,
                EditorVisibility {
                    visible: new_visible,
                },
            );
        }
    }

    pub(crate) fn matches_filter(&self, name: &str, world: &World, entity: Entity) -> bool {
        let search_lower = self.search_text.to_lowercase();
        if name.to_lowercase().contains(&search_lower) {
            return true;
        }
        if let Ok(children) = world.get::<&Children>(entity) {
            for &child in children.0.iter() {
                let child_name = world
                    .get::<&Name>(child)
                    .map(|n| n.0.clone())
                    .unwrap_or_default();
                if self.matches_filter(&child_name, world, child) {
                    return true;
                }
            }
        }
        false
    }

    pub(crate) fn create_empty_entity(&mut self, world: &mut World) {
        self.edited_scene = true;
        let count = world.iter().count();
        world.spawn((
            Transform::default(),
            Name::new(format!("Entity {}", count)),
            EntityGuid::new(),
        ));
    }

    pub(crate) fn add_child(&mut self, world: &mut World, parent: Entity) {
        self.edited_scene = true;
        let child = world.spawn((
            Transform::default(),
            Name::new("New Child"),
            EntityGuid::new(),
        ));
        set_parent(world, child, parent);
        self.expanded.insert(parent.id() as u64);
    }

    pub(crate) fn start_rename(&mut self, world: &World, entity: Entity) {
        self.renaming_entity = Some(entity);
        self.rename_needs_focus = true;
        self.rename_buffer = world
            .get::<&Name>(entity)
            .map(|n| n.0.clone())
            .unwrap_or_default();
    }

    pub(crate) fn commit_rename(&mut self, world: &mut World, entity: Entity) {
        self.renaming_entity = None;
        let old = world.get::<&Name>(entity).map(|n| n.0.clone()).ok();
        // Leaving the field without a change commits too, and edits nothing.
        if self.rename_buffer.is_empty() || old.as_ref() == Some(&self.rename_buffer) {
            return;
        }
        let name = Name::new(self.rename_buffer.clone());
        self.edited_scene |= world.insert_one(entity, name).is_ok();
    }

    pub fn duplicate_entity(&mut self, world: &mut World, entity: Entity) {
        self.edited_scene = true;
        let name = world
            .get::<&Name>(entity)
            .map(|n| format!("{} (Copy)", n.0))
            .unwrap_or_else(|_| "Entity (Copy)".to_string());
        let transform = world
            .get::<&Transform>(entity)
            .map(|t| *t)
            .unwrap_or_default();
        world.spawn((transform, Name::new(name), EntityGuid::new()));
    }

    /// Ask the host to delete `entity` and its children. The panel does
    /// not despawn: only the host's delete goes on the undo history.
    pub(crate) fn request_delete(&mut self, entity: Entity) {
        self.delete_request = Some(entity);
    }

    /// Whether the panel changed the scene since the last call. The host then
    /// marks it unsaved.
    pub fn take_edited_scene(&mut self) -> bool {
        std::mem::take(&mut self.edited_scene)
    }

    /// The row that was clicked since the last call while [`Self::picking`].
    pub fn take_picked(&mut self) -> Option<Entity> {
        self.picked.take()
    }

    /// The entity whose deletion was asked for since the last call.
    pub fn take_delete_request(&mut self) -> Option<Entity> {
        self.delete_request.take()
    }

    /// Classify a pointer y against a row spanning `top..bottom`. Takes raw
    /// coordinates so the crusty port can share it.
    pub(crate) fn calculate_drop_mode(&self, mouse_y: f32, top: f32, bottom: f32) -> DropMode {
        let row_height = bottom - top;
        let top_zone = top + row_height * 0.25;
        let bottom_zone = bottom - row_height * 0.25;

        if mouse_y < top_zone {
            DropMode::InsertAbove
        } else if mouse_y > bottom_zone {
            DropMode::InsertBelow
        } else {
            DropMode::MakeChild
        }
    }

    pub(crate) fn is_valid_drop(
        &self,
        world: &World,
        source: Entity,
        target: Entity,
        mode: DropMode,
    ) -> bool {
        if source == target {
            return false;
        }
        match mode {
            DropMode::MakeChild => can_set_parent(world, source, target),
            DropMode::InsertAbove | DropMode::InsertBelow => {
                if let Ok(parent) = world.get::<&Parent>(target) {
                    can_set_parent(world, source, parent.0)
                } else {
                    true
                }
            }
        }
    }

    pub(crate) fn perform_drop(
        &mut self,
        world: &mut World,
        source: Entity,
        target: Entity,
        drop_mode: DropMode,
    ) {
        let old_place = self.place_of(world, source);
        match drop_mode {
            DropMode::MakeChild => {
                set_parent(world, source, target);
                self.expanded.insert(target.id() as u64);
            }
            DropMode::InsertAbove | DropMode::InsertBelow => {
                let drop_above = drop_mode == DropMode::InsertAbove;
                self.perform_sibling_drop(world, source, target, drop_above);
            }
        }
        // A drop next to where the entity already is moves nothing.
        self.edited_scene |= self.place_of(world, source) != old_place;
    }

    /// The parent of `entity`, and its position among its siblings.
    fn place_of(&self, world: &World, entity: Entity) -> (Option<Entity>, Option<usize>) {
        let Ok(parent) = world.get::<&Parent>(entity).map(|parent| parent.0) else {
            return (None, self.root_order.iter().position(|&e| e == entity));
        };
        let children = world.get::<&Children>(parent);
        let index = children.ok().and_then(|c| c.index_of(entity));
        (Some(parent), index)
    }

    pub(crate) fn perform_sibling_drop(
        &mut self,
        world: &mut World,
        source: Entity,
        target: Entity,
        drop_above: bool,
    ) {
        let source_parent = world.get::<&Parent>(source).ok().map(|p| p.0);
        let target_parent = world.get::<&Parent>(target).ok().map(|p| p.0);

        if source_parent == target_parent {
            if let Some(parent) = source_parent {
                if let Ok(mut children) = world.get::<&mut Children>(parent) {
                    if let Some(target_idx) = children.index_of(target) {
                        let source_idx = children.index_of(source);
                        let mut insert_idx = if drop_above {
                            target_idx
                        } else {
                            target_idx + 1
                        };
                        if let Some(src_idx) = source_idx {
                            if src_idx < target_idx {
                                insert_idx = insert_idx.saturating_sub(1);
                            }
                        }
                        children.move_to_index(source, insert_idx);
                    }
                }
            } else if let Some(target_idx) = self.root_order.iter().position(|&e| e == target) {
                let source_idx = self.root_order.iter().position(|&e| e == source);
                let mut insert_idx = if drop_above {
                    target_idx
                } else {
                    target_idx + 1
                };
                if let Some(src_idx) = source_idx {
                    if src_idx < target_idx {
                        insert_idx = insert_idx.saturating_sub(1);
                    }
                }
                self.move_root(source, insert_idx);
            }
        } else if let Some(parent) = target_parent {
            set_parent(world, source, parent);
            if let Ok(mut children) = world.get::<&mut Children>(parent) {
                if let Some(target_idx) = children.index_of(target) {
                    let insert_idx = if drop_above {
                        target_idx
                    } else {
                        target_idx + 1
                    };
                    children.move_to_index(source, insert_idx);
                }
            }
        } else {
            remove_parent(world, source);
            if !self.root_order.contains(&source) {
                self.root_order.push(source);
            }
            if let Some(target_idx) = self.root_order.iter().position(|&e| e == target) {
                let insert_idx = if drop_above {
                    target_idx
                } else {
                    target_idx + 1
                };
                self.move_root(source, insert_idx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_drop_that_moves_something_is_an_edit() {
        let mut world = World::new();
        let [a, b, first, second] =
            ["a", "b", "first", "second"].map(|name| world.spawn((Name::new(name),)));
        set_parent(&mut world, first, b);
        set_parent(&mut world, second, b);
        let mut panel = HierarchyPanel::new();
        panel.sync_root_order(&world);
        panel.root_order = vec![a, b];

        for (source, target, mode, edits) in [
            (a, b, DropMode::InsertAbove, false),
            (b, a, DropMode::InsertBelow, false),
            (first, second, DropMode::InsertAbove, false),
            (second, b, DropMode::MakeChild, false),
            (a, b, DropMode::InsertBelow, true),
            (first, second, DropMode::InsertBelow, true),
            (first, a, DropMode::MakeChild, true),
            (second, a, DropMode::InsertAbove, true),
        ] {
            panel.perform_drop(&mut world, source, target, mode);
            assert_eq!(panel.take_edited_scene(), edits, "{source:?} on {target:?}");
        }
    }

    /// A click in the viewport can select what is in a closed branch.
    #[test]
    fn a_selection_from_elsewhere_opens_its_parents_once() {
        let mut world = World::new();
        let [root, middle, leaf] = ["root", "middle", "leaf"].map(|n| world.spawn((Name::new(n),)));
        set_parent(&mut world, middle, root);
        set_parent(&mut world, leaf, middle);
        let mut panel = HierarchyPanel::new();
        let is_open = |panel: &HierarchyPanel, e: Entity| panel.expanded.contains(&(e.id() as u64));

        let select = |entities: &[Entity]| {
            let mut selection = Selection::new();
            entities.iter().for_each(|&e| selection.add(e));
            selection
        };
        let show = |panel: &mut HierarchyPanel, selected: &[Entity]| {
            panel.sync_root_order(&world);
            panel.follow_selection(&world, &select(selected));
            panel.build_visible_rows(&world);
            let row = panel.take_reveal()?;
            Some(panel.flat_rows[row].entity)
        };
        assert_eq!(show(&mut panel, &[leaf]), Some(leaf));
        assert!(is_open(&panel, root) && is_open(&panel, middle));
        assert!(!is_open(&panel, leaf));

        panel.expanded.clear();
        assert_eq!(show(&mut panel, &[leaf]), None);
        assert!(!is_open(&panel, root), "it can be closed again");

        panel.selected_in_tree(&select(&[root]));
        assert_eq!(show(&mut panel, &[root]), None);
        assert_eq!(show(&mut panel, &[root, leaf]), Some(leaf), "with Ctrl");
        panel.expanded.clear();
        assert_eq!(show(&mut panel, &[leaf]), None, "one was taken out");
        assert_eq!(show(&mut panel, &[leaf, root, middle]), None, "all");

        panel.search_text = "root".into();
        panel.filter_active = true;
        show(&mut panel, &[]);
        assert_eq!(show(&mut panel, &[middle]), None, "filtered out");
        assert!(is_open(&panel, root));
        panel.expanded.clear();
        assert_eq!(show(&mut panel, &[middle]), None);
        assert!(!is_open(&panel, root), "it can be closed while it waits");
        panel.filter_active = false;
        panel.expanded.insert(root.id() as u64);
        assert_eq!(show(&mut panel, &[middle]), Some(middle));
        assert_eq!(show(&mut panel, &[]), None);
    }
}
