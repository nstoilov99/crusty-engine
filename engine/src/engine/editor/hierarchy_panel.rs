//! Scene hierarchy panel state.
//!
//! The old rendering fns (`show`, `show_contents`, `render_header`,
//! `render_search`, `render_tree`, `render_row`, `draw_tree_guides`,
//! `render_visibility_toggle`, `render_context_menu`, `handle_drag_drop`,
//! `draw_insertion_line`, `render_drag_ghost`, `handle_keyboard_shortcuts`)
//! were removed; the crusty analog lives in `hierarchy_crusty`.

use super::component_looks::icon_of;
use super::document::{DropMode, SceneDocument};
use super::instance_look::Role;
use super::selection::Selection;
use crate::engine::animation::{AnimationPlayer, SkeletonInstance};
use crate::engine::audio::AudioEmitter;
use crate::engine::ecs::{
    hierarchy::{can_set_parent, children_of, MissingParent},
    Camera, Children, DirectionalLight, EditorVisibility, MeshRenderer, Name, Parent,
    ParticleEffect, PointLight, SceneView, Sky, SpotLight,
};
use crate::engine::physics::Collider;
use crate::engine::scene::instance::Instance;
use game_shared::components::CharacterMovement;
use hecs::Entity;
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
    /// These are for what is selected.
    Cut,
    Copy,
    Duplicate,
    Delete,
    Focus,
    /// Beside this one, or at the end.
    Paste(Option<Entity>),
    /// To the end of the scene, or of the prefab.
    Unparent(Entity),
    CreatePrefab(Entity),
    OpenPrefab(String),
    Unlink(Uuid),
    /// Shown in the picture, or hidden there.
    Show(Entity, bool),
    Drop {
        source: Entity,
        target: Entity,
        mode: DropMode,
    },
    /// A new instance of the prefab at `path`, at the end if no row is the target.
    DropPrefab {
        path: String,
        target: Option<(Entity, DropMode)>,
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
    pub(crate) role: Role,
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
    /// What is shown is a prefab, which has one root.
    pub in_prefab: bool,
    /// There is something to paste.
    pub can_paste: bool,
    pub(crate) picked: Option<Entity>,
    /// How far down the screen the rows of this frame go.
    pub(crate) rows_end: f32,
    /// Reusable buffer for flat visible rows (avoids per-frame allocation).
    pub(crate) flat_rows: Vec<VisibleRow>,
    /// One-shot flag: the rename editor should grab keyboard focus on its
    /// next frame. Set by `start_rename`, consumed by the crusty port.
    pub(crate) rename_needs_focus: bool,
    /// The selected entities the tree knows of, and the one whose row has yet to
    /// come into view: a filter may keep it out.
    known_selection: HashSet<Entity>,
    reveal: Option<Entity>,
    /// The row that was clicked without Shift: a click with it selects all from there on.
    anchor: Option<Entity>,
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
            in_prefab: false,
            can_paste: false,
            picked: None,
            rows_end: 0.0,
            flat_rows: Vec::new(),
            rename_needs_focus: false,
            known_selection: HashSet::new(),
            reveal: None,
            anchor: None,
        }
    }

    /// Go to what something else than the tree has selected, and open its
    /// parents. What is only taken out of the selection moves nothing. Before
    /// the rows are made.
    pub(crate) fn follow_selection(&mut self, scene: SceneView<'_>, selection: &Selection) {
        let is_new = |e: &Entity| !self.known_selection.contains(e);
        let new: Vec<Entity> = selection.all().iter().copied().filter(is_new).collect();
        let shown = match new[..] {
            [one] => Some(one),
            _ => selection.primary().filter(|e| new.contains(e)),
        };
        let waiting = self.reveal.filter(|&e| selection.is_selected(e));
        self.selected_in_tree(selection);
        self.reveal = shown.or(waiting);
        let parent = |of: Entity| scene.get::<&Parent>(of).ok().map(|p| p.0);
        // Once: the user can close them again while the row is still missing.
        let first = shown.and_then(parent);
        for above in std::iter::successors(first, |&e| parent(e)) {
            self.expanded.insert(row_id(scene, above));
        }
    }

    /// The row to scroll to, once.
    pub(crate) fn take_reveal(&mut self) -> Option<usize> {
        let entity = self.reveal?;
        let row = self.flat_rows.iter().position(|r| r.entity == entity)?;
        self.reveal = None;
        Some(row)
    }

    /// A click on the row of `entity`. With `ctrl` the others stay selected, and `shift`
    /// takes all rows from the one that was clicked before.
    pub(crate) fn click_row(
        &mut self,
        selection: &mut Selection,
        entity: Entity,
        ctrl: bool,
        shift: bool,
    ) {
        let place = |of: Entity| self.flat_rows.iter().position(|row| row.entity == of);
        let anchor = self.anchor.filter(|&it| selection.is_selected(it));
        let anchor = anchor.or(selection.primary()).filter(|_| shift);
        if let (Some(from), Some(to)) = (anchor.and_then(place), place(entity)) {
            if !ctrl {
                selection.clear();
            }
            let rows = from.min(to)..=from.max(to);
            // The one that it goes from comes first, and is the primary one.
            let add = |row: usize| selection.add(self.flat_rows[row].entity);
            match from <= to {
                true => rows.for_each(add),
                false => rows.rev().for_each(add),
            }
            self.anchor = anchor;
        } else {
            match ctrl {
                true => selection.toggle(entity),
                false => selection.select(entity),
            }
            self.anchor = Some(entity);
        }
        self.selected_in_tree(selection);
    }

    /// The tree made this selection itself: it stays where it is.
    pub fn selected_in_tree(&mut self, selection: &Selection) {
        self.known_selection.clear();
        self.known_selection.extend(selection.all());
        self.reveal = None;
    }

    /// Shows what is right below `entity`.
    pub fn expand(&mut self, scene: SceneView<'_>, entity: Entity) {
        self.expanded.insert(row_id(scene, entity));
    }

    /// Opens, or closes, `top` and all rows below it.
    pub(crate) fn expand_all(&mut self, scene: SceneView<'_>, top: &[Entity], open: bool) {
        let mut left = top.to_vec();
        while let Some(entity) = left.pop() {
            let children = children_of(scene.world(), entity);
            let id = row_id(scene, entity);
            match open && !children.is_empty() {
                true => _ = self.expanded.insert(id),
                false => _ = self.expanded.remove(&id),
            }
            left.extend(children);
        }
    }

    // ─── flat-row construction ─────────────────────────────────────────

    /// Build a flat visible-row list by walking the hierarchy top-down.
    /// Respects expand/collapse and filter state.
    pub(crate) fn build_visible_rows(&mut self, scene: SceneView<'_>, roots: &[Entity]) {
        self.flat_rows.clear();

        let last_idx = roots.len().saturating_sub(1);
        let parent_is_last: SmallVec<[bool; 16]> = SmallVec::new();
        let parent_entities: SmallVec<[Entity; 16]> = SmallVec::new();
        for (i, &root) in roots.iter().enumerate() {
            let is_last = i == last_idx;
            self.collect_rows(
                scene,
                root,
                None,
                0,
                &parent_is_last,
                &parent_entities,
                is_last,
            );
        }
    }

    /// `around`: the root of the instance that it is in.
    #[allow(clippy::too_many_arguments)]
    fn collect_rows(
        &mut self,
        scene: SceneView<'_>,
        entity: Entity,
        around: Option<Entity>,
        depth: usize,
        parent_chain_is_last: &[bool],
        parent_entity_chain: &[Entity],
        is_last_sibling: bool,
    ) {
        let name = scene
            .get::<&Name>(entity)
            .map(|n| n.0.clone())
            .unwrap_or_else(|_| format!("Entity {:?}", entity.id()));

        if self.filter_active && !self.matches_filter(&name, scene, entity) {
            return;
        }

        let children: Vec<Entity> = scene
            .get::<&Children>(entity)
            .map(|c| c.0.clone())
            .unwrap_or_default();

        let has_children = !children.is_empty();
        let id = row_id(scene, entity);
        let is_expanded = self.expanded.contains(&id);
        let missing = scene.get::<&MissingParent>(entity);
        let icon_stem = Self::entity_icon_stem(scene, entity);
        let is_visible = scene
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
            role: Role::of(scene.world(), entity, around),
            chain_is_last: chain_is_last.clone(),
            entity_chain: entity_chain.clone(),
        });

        if has_children && is_expanded {
            let is_root = scene.has::<Instance>(entity);
            let around = is_root.then_some(entity).or(around);
            let last_idx = children.len().saturating_sub(1);
            for (i, child) in children.into_iter().enumerate() {
                let child_is_last = i == last_idx;
                self.collect_rows(
                    scene,
                    child,
                    around,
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
    pub(crate) fn entity_icon_stem(scene: SceneView<'_>, entity: Entity) -> &'static str {
        if scene.has::<Camera>(entity) {
            icon_of("Camera")
        } else if scene.has::<DirectionalLight>(entity) || scene.has::<Sky>(entity) {
            icon_of("DirectionalLight")
        } else if scene.has::<PointLight>(entity) {
            icon_of("PointLight")
        } else if scene.has::<SpotLight>(entity) {
            icon_of("SpotLight")
        } else if scene.has::<CharacterMovement>(entity) {
            icon_of("CharacterMovement")
        } else if scene.has::<ParticleEffect>(entity) {
            icon_of("ParticleEffect")
        } else if scene.has::<AudioEmitter>(entity) {
            icon_of("AudioEmitter")
        } else if scene.has::<AnimationPlayer>(entity) || scene.has::<SkeletonInstance>(entity) {
            "skeleton"
        } else if scene.has::<MeshRenderer>(entity) {
            icon_of("MeshRenderer")
        } else if scene.has::<Collider>(entity) {
            icon_of("Collider")
        } else if scene.has::<Children>(entity) {
            "group"
        } else {
            "empty"
        }
    }

    pub(crate) fn matches_filter(&self, name: &str, scene: SceneView<'_>, entity: Entity) -> bool {
        let search_lower = self.search_text.to_lowercase();
        if name.to_lowercase().contains(&search_lower) {
            return true;
        }
        if let Ok(children) = scene.get::<&Children>(entity) {
            for &child in children.0.iter() {
                let child_name = scene
                    .get::<&Name>(child)
                    .map(|n| n.0.clone())
                    .unwrap_or_default();
                if self.matches_filter(&child_name, scene, child) {
                    return true;
                }
            }
        }
        false
    }

    pub(crate) fn start_rename(&mut self, scene: SceneView<'_>, entity: Entity) {
        self.renaming = Some(row_id(scene, entity));
        self.rename_needs_focus = true;
        self.rename_buffer = scene
            .get::<&Name>(entity)
            .map(|n| n.0.clone())
            .unwrap_or_default();
    }

    pub(crate) fn commit_rename(&mut self, scene: SceneView<'_>, entity: Entity) {
        self.renaming = None;
        let name = std::mem::take(&mut self.rename_buffer);
        // Leaving the field without a change commits too, and edits nothing.
        let same = scene.get::<&Name>(entity).is_ok_and(|old| old.0 == name);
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

    pub(crate) fn can_have_more_roots(&self) -> bool {
        !self.in_prefab
    }

    pub(crate) fn is_valid_drop(
        &self,
        scene: SceneView<'_>,
        source: Entity,
        target: Entity,
        mode: DropMode,
    ) -> bool {
        if source == target || SceneDocument::is_between_parts(scene.world(), target, mode) {
            return false;
        }
        match mode {
            DropMode::MakeChild => can_set_parent(scene.world(), source, target),
            DropMode::InsertAbove | DropMode::InsertBelow => match scene.get::<&Parent>(target) {
                Ok(parent) => can_set_parent(scene.world(), source, parent.0),
                Err(_) => self.can_have_more_roots(),
            },
        }
    }
}

/// What the panel knows a row by. It stays when Stop, or an undo, brings the
/// entity back as another one. What the game makes while it runs may have no id.
pub(crate) fn row_id(scene: SceneView<'_>, entity: Entity) -> Uuid {
    scene
        .id_of(entity)
        .unwrap_or_else(|| Uuid::from_u64_pair(0, entity.to_bits().get()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::hierarchy::set_parent;
    use hecs::World;

    #[test]
    fn a_click_with_shift_takes_the_rows_between() {
        let mut world = World::new();
        let rows = ["a", "b", "c", "d", "e"].map(|name| world.spawn((Name::new(name),)));
        let [a, b, c, d, e] = rows;
        let mut panel = HierarchyPanel::new();
        panel.build_visible_rows(SceneView::new(&world), &rows);
        let mut selection = Selection::new();
        let (ctrl, shift) = ((true, false), (false, true));
        let steps = [
            (c, (false, false), &[c][..]),
            // From the one that was clicked, which stays the first, also the other way.
            (e, shift, &[c, d, e]),
            (a, shift, &[c, b, a]),
            (e, ctrl, &[c, b, a, e]),
            (d, (true, true), &[c, b, a, e, d]),
            (d, shift, &[e, d]),
            // It is not selected any more, so it is from the primary one.
            (e, ctrl, &[d]),
            (b, shift, &[d, c, b]),
        ];
        for (place, (row, (ctrl, shift), expected)) in steps.into_iter().enumerate() {
            panel.click_row(&mut selection, row, ctrl, shift);
            assert_eq!(selection.all(), expected, "step {place}");
        }
        // Something else selected this.
        selection.select(a);
        panel.click_row(&mut selection, b, false, true);
        assert_eq!(selection.all(), [a, b]);
        selection.clear();
        panel.click_row(&mut selection, b, false, true);
        assert_eq!(selection.all(), [b]);
    }

    #[test]
    fn a_branch_opens_and_closes_as_a_whole() {
        let mut world = World::new();
        let rows = ["root", "middle", "leaf", "other"].map(|n| world.spawn((Name::new(n),)));
        let [root, middle, leaf, other] = rows;
        set_parent(&mut world, middle, root);
        set_parent(&mut world, leaf, middle);
        let mut panel = HierarchyPanel::new();
        let mut shown = |top: &[Entity], open| {
            panel.expand_all(SceneView::new(&world), top, open);
            panel.build_visible_rows(SceneView::new(&world), &[root, other]);
            panel.flat_rows.len()
        };
        assert_eq!(shown(&[root, other], true), 4);
        assert_eq!(shown(&[middle], false), 3);
        assert_eq!(shown(&[root], false), 2);
        // Not only the first level was closed.
        panel.expand(SceneView::new(&world), root);
        panel.build_visible_rows(SceneView::new(&world), &[root, other]);
        assert_eq!(panel.flat_rows.len(), 3);
    }

    #[test]
    fn nothing_is_dropped_beside_the_root_of_a_prefab() {
        let mut world = World::new();
        let [root, a, b] = ["root", "a", "b"].map(|n| world.spawn((Name::new(n),)));
        set_parent(&mut world, a, root);
        set_parent(&mut world, b, root);
        let mut panel = HierarchyPanel::new();
        for in_prefab in [false, true] {
            panel.in_prefab = in_prefab;
            let can = |target, mode| panel.is_valid_drop(SceneView::new(&world), a, target, mode);
            assert_eq!(can(root, DropMode::InsertAbove), !in_prefab);
            assert_eq!(can(root, DropMode::InsertBelow), !in_prefab);
            assert!(can(root, DropMode::MakeChild) && can(b, DropMode::InsertAbove));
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
        let is_open =
            |panel: &HierarchyPanel, e| panel.expanded.contains(&row_id(SceneView::new(&world), e));

        let select = |entities: &[Entity]| {
            let mut selection = Selection::new();
            entities.iter().for_each(|&e| selection.add(e));
            selection
        };
        let show = |panel: &mut HierarchyPanel, selected: &[Entity]| {
            panel.follow_selection(SceneView::new(&world), &select(selected));
            panel.build_visible_rows(SceneView::new(&world), &[root]);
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
        panel.expanded.insert(row_id(SceneView::new(&world), root));
        assert_eq!(show(&mut panel, &[middle]), Some(middle));
        assert_eq!(show(&mut panel, &[]), None);
    }
}
