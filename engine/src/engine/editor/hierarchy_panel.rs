//! Scene hierarchy panel state.
//!
//! The old rendering fns (`show`, `show_contents`, `render_header`,
//! `render_search`, `render_tree`, `render_row`, `draw_tree_guides`,
//! `render_visibility_toggle`, `render_context_menu`, `handle_drag_drop`,
//! `draw_insertion_line`, `render_drag_ghost`, `handle_keyboard_shortcuts`)
//! were removed; the crusty analog lives in `hierarchy_crusty`.

use super::document::{id_of, DropMode};
use super::selection::Selection;
use crate::engine::animation::{AnimationPlayer, SkeletonInstance};
use crate::engine::audio::AudioEmitter;
use crate::engine::ecs::{
    hierarchy::{can_set_parent, MissingParent},
    Camera, Children, DirectionalLight, EditorVisibility, MeshRenderer, Name, Parent,
    ParticleEffect, PointLight, Sky, SpotLight,
};
use crate::engine::physics::Collider;
use game_shared::components::CharacterMovement;
use hecs::{Entity, World};
use smallvec::SmallVec;
use std::collections::HashSet;
use std::time::Instant;
use uuid::Uuid;

/// What the user asked for. The panel only draws the scene: the host does it, as a
/// command that can be undone.
#[derive(Debug, Clone, PartialEq)]
pub enum HierarchyRequest {
    Add,
    AddChild(Entity),
    Rename(Entity, String),
    Duplicate(Entity),
    Delete(Entity),
    Drop {
        source: Entity,
        target: Entity,
        mode: DropMode,
    },
}

/// One visible row in the flattened hierarchy list.
#[allow(dead_code)]
pub(crate) struct VisibleRow {
    pub(crate) entity: Entity,
    pub(crate) id: Uuid,
    pub(crate) depth: usize,
    pub(crate) name: String,
    pub(crate) has_children: bool,
    pub(crate) is_expanded: bool,
    /// File stem of the entity's icon, from `entity_icon_stem`.
    pub(crate) icon_stem: &'static str,
    /// Editor visibility flag, mirrored into the row so render code can
    /// dim the entry without re-querying. True == shown.
    pub(crate) is_visible: bool,
    /// The name of a parent that the scene does not have.
    pub(crate) missing_parent: Option<String>,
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
    pub(crate) renaming: Option<Uuid>,
    /// Text buffer for renaming
    pub(crate) rename_buffer: String,
    /// Drag source entity (only written by the crusty tree; kept for future
    /// use by shared drop-mode helpers).
    #[allow(dead_code)]
    pub(crate) drag_source: Option<Entity>,
    /// Show only matching entities when filtering
    pub(crate) filter_active: bool,
    /// The open rows, by [`row_id`].
    pub(crate) expanded: HashSet<Uuid>,
    /// Entity being hovered during drag (for auto-expand)
    pub(crate) drag_hover_entity: Option<Entity>,
    /// When drag hover started (for auto-expand delay)
    pub(crate) drag_hover_start: Option<Instant>,
    /// Taken by the host after each pass.
    pub(crate) requests: Vec<HierarchyRequest>,
    /// A click on a row answers the eyedropper of the inspector and selects
    /// nothing.
    pub picking: bool,
    pub(crate) picked: Option<Entity>,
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
            renaming: None,
            rename_buffer: String::new(),
            drag_source: None,
            filter_active: false,
            expanded: HashSet::new(),
            drag_hover_entity: None,
            drag_hover_start: None,
            requests: Vec::new(),
            picking: false,
            picked: None,
            flat_rows: Vec::new(),
            rename_needs_focus: false,
            known_selection: HashSet::new(),
            reveal: None,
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
            self.expanded.insert(row_id(world, above));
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
    pub fn selected_in_tree(&mut self, selection: &Selection) {
        self.known_selection.clear();
        self.known_selection.extend(selection.all());
        self.reveal = None;
    }

    // ─── flat-row construction ─────────────────────────────────────────

    /// Build a flat visible-row list by walking the hierarchy top-down.
    /// Respects expand/collapse and filter state.
    pub(crate) fn build_visible_rows(&mut self, world: &World, roots: &[Entity]) {
        self.flat_rows.clear();

        let last_idx = roots.len().saturating_sub(1);
        let parent_is_last: SmallVec<[bool; 16]> = SmallVec::new();
        let parent_entities: SmallVec<[Entity; 16]> = SmallVec::new();
        for (i, &root) in roots.iter().enumerate() {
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
        let id = row_id(world, entity);
        let is_expanded = self.expanded.contains(&id);
        let missing = world.get::<&MissingParent>(entity);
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
            id,
            depth,
            name,
            has_children,
            is_expanded,
            icon_stem,
            is_visible,
            missing_parent: missing.ok().map(|m| m.name.clone()),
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

    pub(crate) fn start_rename(&mut self, world: &World, entity: Entity) {
        self.renaming = Some(row_id(world, entity));
        self.rename_needs_focus = true;
        self.rename_buffer = world
            .get::<&Name>(entity)
            .map(|n| n.0.clone())
            .unwrap_or_default();
    }

    pub(crate) fn commit_rename(&mut self, world: &World, entity: Entity) {
        self.renaming = None;
        let name = std::mem::take(&mut self.rename_buffer);
        // Leaving the field without a change commits too, and edits nothing.
        let same = world.get::<&Name>(entity).is_ok_and(|old| old.0 == name);
        if !name.is_empty() && !same {
            self.requests.push(HierarchyRequest::Rename(entity, name));
        }
    }

    pub fn take_requests(&mut self) -> Vec<HierarchyRequest> {
        std::mem::take(&mut self.requests)
    }

    /// The row that was clicked since the last call while [`Self::picking`].
    pub fn take_picked(&mut self) -> Option<Entity> {
        self.picked.take()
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
}

/// What the panel knows a row by. It stays when Stop, or an undo, brings the
/// entity back as another one. What the game makes while it runs may have no id.
pub(crate) fn row_id(world: &World, entity: Entity) -> Uuid {
    id_of(world, entity).unwrap_or_else(|| Uuid::from_u64_pair(0, entity.to_bits().get()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::hierarchy::set_parent;

    /// A click in the viewport can select what is in a closed branch.
    #[test]
    fn a_selection_from_elsewhere_opens_its_parents_once() {
        let mut world = World::new();
        let [root, middle, leaf] = ["root", "middle", "leaf"].map(|n| world.spawn((Name::new(n),)));
        set_parent(&mut world, middle, root);
        set_parent(&mut world, leaf, middle);
        let mut panel = HierarchyPanel::new();
        let is_open = |panel: &HierarchyPanel, e| panel.expanded.contains(&row_id(&world, e));

        let select = |entities: &[Entity]| {
            let mut selection = Selection::new();
            entities.iter().for_each(|&e| selection.add(e));
            selection
        };
        let show = |panel: &mut HierarchyPanel, selected: &[Entity]| {
            panel.follow_selection(&world, &select(selected));
            panel.build_visible_rows(&world, &[root]);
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
        panel.expanded.insert(row_id(&world, root));
        assert_eq!(show(&mut panel, &[middle]), Some(middle));
        assert_eq!(show(&mut panel, &[]), None);
    }
}
