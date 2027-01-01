//! Scene hierarchy panel state.
//!
//! The old rendering fns (`show`, `show_contents`, `render_header`,
//! `render_search`, `render_tree`, `render_row`, `draw_tree_guides`,
//! `render_visibility_toggle`, `render_context_menu`, `handle_drag_drop`,
//! `draw_insertion_line`, `render_drag_ghost`, `handle_keyboard_shortcuts`)
//! were removed; the crusty analog lives in `hierarchy_crusty`.

use super::component_looks::icon_of;
use super::document::{is_between_parts, taken_ids, DropMode, DropTarget, Roots};
use super::instance_look::Role;
use super::new_entity::NewEntity;
use super::selection::Selection;
use crate::engine::animation::{AnimationPlayer, SkeletonInstance};
use crate::engine::audio::AudioEmitter;
use crate::engine::ecs::{
    guid::object_by_id,
    hierarchy::{can_set_parent, children_of, MissingParent},
    Camera, Children, DirectionalLight, EntityGuid, MeshRenderer, Name, Parent, ParticleEffect,
    PointLight, SceneView, Sky, SpotLight,
};
use crate::engine::physics::Collider;
use crate::engine::scene::editor_data::{EditorData, Flag, Folder, OutlinerEdit};
use crate::engine::scene::instance::Instance;
use crusty_gui::id::Id;
use game_shared::components::CharacterMovement;
use hecs::Entity;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::time::Instant;
use uuid::Uuid;

/// What the user asked for. The panel only draws the scene: the host does it, as a
/// command that can be undone.
#[derive(Debug, Clone, PartialEq)]
pub enum HierarchyRequest {
    /// In front of the camera.
    Add(NewEntity),
    /// An empty one at the origin of this one, or of the scene.
    AddEmpty(Option<Entity>),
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
    /// About folders, and what is hidden or locked. The text says what it does.
    Outliner(Vec<OutlinerEdit>, String),
    /// Of what is selected, if `source` is among that.
    Drop {
        source: Entity,
        target: DropTarget,
    },
    /// A new instance of the prefab at `path`.
    DropPrefab {
        path: String,
        target: DropTarget,
    },
}

/// One row of the tree, as it is with what is open and searched for. The rest of what a row
/// shows is only read for the rows in view: [`RowLook`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct VisibleRow {
    /// None for a folder.
    pub(crate) entity: Option<Entity>,
    pub(crate) id: Uuid,
    pub(crate) depth: usize,
    /// The row that it is under.
    pub(crate) parent: Option<usize>,
    /// The root of the instance that it is in.
    around: Option<Entity>,
    pub(crate) has_children: bool,
    pub(crate) is_expanded: bool,
    /// It is open because something in it was searched for.
    pub(crate) is_on_the_way: bool,
}

/// What a row shows of its entity.
pub(crate) struct RowLook {
    pub(crate) name: String,
    /// The file stem of its icon.
    pub(crate) icon_stem: &'static str,
    /// The name of a parent that the scene does not have.
    pub(crate) missing_parent: Option<String>,
    pub(crate) role: Role,
}

impl VisibleRow {
    pub(crate) fn look(&self, scene: SceneView<'_>, editor: &EditorData) -> RowLook {
        let name = self.name(scene, editor);
        let Some(entity) = self.entity else {
            let is_open = self.is_expanded && self.has_children;
            return RowLook {
                name,
                icon_stem: if is_open { "folder-open" } else { "folder" },
                missing_parent: None,
                role: Role::default(),
            };
        };
        let missing = scene.get::<&MissingParent>(entity);
        RowLook {
            name,
            icon_stem: HierarchyPanel::entity_icon_stem(scene, entity),
            missing_parent: missing.ok().map(|it| it.name.clone()),
            role: Role::of(scene.world(), entity, self.around),
        }
    }

    pub(crate) fn name(&self, scene: SceneView<'_>, editor: &EditorData) -> String {
        match self.entity {
            Some(entity) => shown_name(scene, entity),
            None => folder_name(editor, self.id).to_string(),
        }
    }
}

pub(crate) fn folder_name(editor: &EditorData, folder: Uuid) -> &str {
    editor.folders().get(&folder).map_or("", |it| &it.name)
}

pub(crate) fn shown_name(scene: SceneView<'_>, entity: Entity) -> String {
    match scene.get::<&Name>(entity) {
        Ok(name) => name.0.clone(),
        Err(_) => format!("Entity {:?}", entity.id()),
    }
}

pub(crate) const ROW_HEIGHT: f32 = 22.0;
/// Horizontal spacing used for both indentation and tree-guide column centers.
pub(crate) const INDENT: f32 = 16.0;
/// Distance from the row's content left edge to column 0's center: where the arrow is that
/// opens a row. Away from the edge of the panel, which is for the line between two panels.
pub(crate) const COL_PAD: f32 = 14.0;
/// From the left edge of a row to its icon. Without the column of the arrow where no row can
/// be opened.
pub(crate) fn icon_x(has_arrows: bool) -> f32 {
    match has_arrows {
        true => 24.0,
        false => 24.0 - INDENT,
    }
}
/// From the icon of a row to its name.
pub(crate) const ICON_GAP: f32 = 8.0;
/// Pixel size icons are drawn at inside the row.
pub(crate) const ICON_SIZE: f32 = 16.0;
/// Of each of the two columns at the right edge: the lock and the eye. Keeps their icons away from
/// the edge itself, where a click would grab the line between two panels.
pub(crate) const FLAG_WIDTH: f32 = 22.0;

/// `name` with one cut to fit in `room`, such that it is not what one of `beside` would be called,
/// too. `width`: of one letter. One that begins as another does is cut there, as `…0_down_1`:
/// what they share says nothing. Another one is cut in the middle, and its last word or number
/// stays whole where it can.
pub(crate) fn shorter_name(
    name: &str,
    beside: &[String],
    room: f32,
    mut width: impl FnMut(char) -> f32,
) -> String {
    let letters: Vec<char> = name.chars().collect();
    let widths: Vec<f32> = letters.iter().map(|it| width(*it)).collect();
    if widths.iter().sum::<f32>() <= room {
        return name.to_string();
    }
    let first_word = letters.iter().take_while(|it| !is_gap(**it)).count();
    let starts_alike = first_word < letters.len()
        && beside.iter().any(|it| {
            let same = it.chars().zip(&letters).take_while(|(a, b)| a == *b);
            it != name && same.count() > first_word
        });
    let others: Vec<Vec<char>> = beside
        .iter()
        .filter(|it| *it != name)
        // One that is shown whole is never mistaken for one that is cut.
        .filter(|it| it.chars().map(&mut width).sum::<f32>() > room)
        .map(|it| it.chars().collect())
        .collect();
    let others: Vec<Other> = others.iter().map(|it| Other::new(&letters, it)).collect();
    let room = room - width('…');
    let is_taken = |(head, tail)| others.iter().any(|it| it.is_same(head, tail));
    let end = starts_alike.then(|| (0, last_words(&letters, &widths, room)));
    let end = end.filter(|(_, tail)| *tail > 0);
    let (head, tail) = match end {
        Some(end) if !is_taken(end) => end,
        // Where no cut tells them apart, whole words at least can be read.
        end => match one_cut(&letters, &widths, &others, room) {
            cut if is_taken(cut) => end.unwrap_or(cut),
            cut => cut,
        },
    };
    let text = |letters: &[char]| letters.iter().collect::<String>();
    let end = letters.len() - tail;
    format!("{}…{}", text(&letters[..head]), text(&letters[end..]))
}

/// How wide one letter is. A single one is measured in whole px, which is too much for a word.
pub(crate) fn letter_width(letter: char, wide: impl FnOnce(&str) -> f32) -> f32 {
    const MANY: usize = 8;
    wide(&letter.to_string().repeat(MANY)) / MANY as f32
}

/// A name beside the one that is cut, and how many letters both start and end with.
struct Other<'a> {
    letters: &'a [char],
    head: usize,
    tail: usize,
}

impl<'a> Other<'a> {
    fn new(name: &[char], letters: &'a [char]) -> Self {
        let same = |(a, b): &(&char, &char)| a == b;
        let head = name.iter().zip(letters).take_while(same).count();
        let tail = name.iter().rev().zip(letters.iter().rev());
        let tail = tail.take_while(same).count();
        Self {
            letters,
            head,
            tail,
        }
    }

    /// Whether it would read the same with only so many letters left at its ends.
    fn is_same(&self, head: usize, tail: usize) -> bool {
        head <= self.head && tail <= self.tail && head + tail < self.letters.len()
    }
}

/// Between the words of a name.
fn is_gap(letter: char) -> bool {
    matches!(letter, ' ' | '_' | '-' | '.')
}

/// How many letters of its end fit, from the start of a word on.
fn last_words(letters: &[char], widths: &[f32], room: f32) -> usize {
    let (mut wide, mut fits) = (0.0, 0);
    for (at, width) in widths.iter().enumerate().skip(1).rev() {
        wide += width;
        if wide > room {
            break;
        }
        if is_gap(letters[at - 1]) && !is_gap(letters[at]) {
            fits = letters.len() - at;
        }
    }
    fits
}

/// How many letters stay at the start and at the end.
fn one_cut(letters: &[char], widths: &[f32], others: &[Other], room: f32) -> (usize, usize) {
    let count = letters.len();
    let last_word = letters.iter().rev().take_while(|it| !is_gap(**it)).count();
    let mut best = ((Reverse(usize::MAX), false, f32::MIN), 1, 0);
    let mut start_width = 0.0;
    for head in 1..count {
        start_width += widths[head - 1];
        if start_width > room && head > 1 {
            break;
        }
        // "Ramp…Landing", without the space before the cut.
        if is_gap(letters[head - 1]) {
            continue;
        }
        let mut wide = start_width;
        for tail in 0..count - head {
            if tail > 0 {
                wide += widths[count - tail];
            }
            if tail > 0 && wide > room {
                break;
            }
            if tail > 0 && is_gap(letters[count - tail]) {
                continue;
            }
            let same = others.iter().filter(|it| it.is_same(head, tail)).count();
            // A whole word is worth some letters, and so is a start that can be read.
            let at_word = [is_gap(letters[head]), is_gap(letters[count - tail - 1])];
            let whole = at_word.into_iter().filter(|it| *it).count() as f32;
            let short = 3usize.saturating_sub(head) + 2usize.saturating_sub(tail);
            let worth = (head + tail) as f32 + 2.5 * whole - 2.0 * short as f32;
            let good = (Reverse(same), tail >= last_word, worth);
            if good > best.0 {
                best = (good, head, tail);
            }
        }
    }
    (best.1, best.2)
}

/// Where a key leads from a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Up,
    Down,
    First,
    Last,
    /// Opens it, or goes to the first one in it.
    In,
    /// Closes it, or goes to the one that it is in.
    Out,
}

/// Scene Hierarchy Panel state
pub struct HierarchyPanel {
    /// Search/filter text
    pub(crate) search_text: String,
    /// The row being renamed (if any)
    pub(crate) renaming: Option<Uuid>,
    /// Text buffer for renaming
    pub(crate) rename_buffer: String,
    /// Show only matching entities when filtering
    pub(crate) filter_active: bool,
    /// How many entities the search found, and how many there are.
    pub(crate) found: Option<(usize, usize)>,
    /// How many there are, also in rows that are closed.
    pub(crate) entities: usize,
    /// The open rows, by [`row_id`].
    pub(crate) expanded: HashSet<Uuid>,
    /// The row being hovered during drag (for auto-expand)
    pub(crate) drag_hover: Option<Uuid>,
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
    /// The search field, for the keyboard.
    pub(crate) search_id: Option<Id>,
    /// The row that the arrow keys go on from: a folder can be one, which is never selected.
    pub(crate) cursor: Option<Uuid>,
    /// The user clicked in the panel last, and nowhere else: the arrow keys are for it.
    pub(crate) was_clicked: bool,
    /// Somebody goes through the rows with the keys: the row that they are at has a ring.
    pub(crate) walks: bool,
    /// A row has an arrow, or had one before the search.
    pub(crate) has_arrows: bool,
    /// One-shot flag: the rename editor should grab keyboard focus on its
    /// next frame. Set by `start_rename`, consumed by the crusty port.
    pub(crate) rename_needs_focus: bool,
    /// The selected entities the tree knows of, and the one whose row has yet to
    /// come into view: a filter may keep it out.
    known_selection: HashSet<Entity>,
    reveal: Option<Entity>,
    /// The row that a key went to, which has yet to come into view.
    reveal_row: Option<Uuid>,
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
            filter_active: false,
            found: None,
            entities: 0,
            expanded: HashSet::new(),
            drag_hover: None,
            drag_hover_start: None,
            requests: Vec::new(),
            picking: false,
            in_prefab: false,
            can_paste: false,
            picked: None,
            rows_end: 0.0,
            flat_rows: Vec::new(),
            search_id: None,
            cursor: None,
            was_clicked: false,
            walks: false,
            has_arrows: false,
            rename_needs_focus: false,
            known_selection: HashSet::new(),
            reveal: None,
            reveal_row: None,
            anchor: None,
        }
    }

    /// Go to what something else than the tree has selected, and open its
    /// parents. What is only taken out of the selection moves nothing. Before
    /// the rows are made.
    pub(crate) fn follow_selection(
        &mut self,
        scene: SceneView<'_>,
        editor: &EditorData,
        selection: &Selection,
    ) {
        let is_new = |e: &Entity| !self.known_selection.contains(e);
        let new: Vec<Entity> = selection.all().iter().copied().filter(is_new).collect();
        let shown = match new[..] {
            [one] => Some(one),
            _ => selection.primary().filter(|e| new.contains(e)),
        };
        if !new.is_empty() {
            self.cursor = None;
        }
        let waiting = self.reveal.filter(|&e| selection.is_selected(e));
        self.selected_in_tree(selection);
        self.reveal = shown.or(waiting);
        // Once: the user can close them again while the row is still missing.
        if let Some(shown) = shown {
            self.open_way_to(scene, editor, shown);
        }
    }

    /// Goes to `entity`, which is selected, also if the search is for something else.
    pub fn show(&mut self, entity: Entity) {
        self.search_text.clear();
        self.filter_active = false;
        self.known_selection.remove(&entity);
    }

    fn open_way_to(&mut self, scene: SceneView<'_>, editor: &EditorData, entity: Entity) {
        let parent = |of: Entity| scene.get::<&Parent>(of).ok().map(|p| p.0);
        let mut top = entity;
        while let Some(above) = parent(top) {
            self.expanded.insert(row_id(scene, above));
            top = above;
        }
        let folder = editor.folder_of(row_id(scene, top));
        self.expanded.extend(editor.way_up(folder));
    }

    /// Has the rows list the one that is about to be renamed, whatever is closed or searched
    /// for. One that is not listed later on is renamed no more. After the rows are made.
    pub(crate) fn follow_rename(&mut self, scene: SceneView<'_>, roots: &Roots) {
        let Some(id) = self.renaming.filter(|_| self.renamed_row().is_none()) else {
            return;
        };
        if self.rename_needs_focus {
            let editor = roots.editor();
            if let Some(folder) = editor.folders().get(&id) {
                self.expanded.extend(editor.way_up(folder.parent));
            } else if let Some(entity) = object_by_id(scene.world(), &EntityGuid(id)) {
                self.open_way_to(scene, editor, entity);
            }
            self.search_text.clear();
            self.filter_active = false;
            self.build_visible_rows(scene, roots);
        }
        if self.renamed_row().is_none() {
            self.renaming = None;
        }
    }

    pub(crate) fn renamed_row(&self) -> Option<usize> {
        let id = self.renaming?;
        self.flat_rows.iter().position(|row| row.id == id)
    }

    pub(crate) fn row_of(&self, entity: Entity) -> Option<usize> {
        let is_it = |row: &VisibleRow| row.entity == Some(entity);
        self.flat_rows.iter().position(is_it)
    }

    /// The row to scroll to, once. One that is to be renamed until it has the keyboard.
    pub(crate) fn take_reveal(&mut self) -> Option<usize> {
        if let Some(row) = self.renamed_row().filter(|_| self.rename_needs_focus) {
            return Some(row);
        }
        if let Some(id) = self.reveal_row.take() {
            return self.flat_rows.iter().position(|row| row.id == id);
        }
        let entity = self.reveal?;
        let row = self.row_of(entity)?;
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
        let place = |of: Entity| self.row_of(of);
        let anchor = self.anchor.filter(|&it| selection.is_selected(it));
        let anchor = anchor.or(selection.primary()).filter(|_| shift);
        if let (Some(from), Some(to)) = (anchor.and_then(place), place(entity)) {
            if !ctrl {
                selection.clear();
            }
            let rows = from.min(to)..=from.max(to);
            // The one that it goes from comes first, and is the primary one.
            let add = |row: usize| {
                if let Some(entity) = self.flat_rows[row].entity {
                    selection.add(entity);
                }
            };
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
        self.cursor = self.row_of(entity).map(|row| self.flat_rows[row].id);
        self.selected_in_tree(selection);
    }

    /// The row that the arrow keys go on from.
    pub(crate) fn row_at(&self, selection: &Selection) -> Option<usize> {
        let cursor = self.cursor;
        let at = self.flat_rows.iter().position(|row| Some(row.id) == cursor);
        let is_there = |row: &usize| {
            let entity = self.flat_rows[*row].entity;
            entity.is_none_or(|it| selection.is_selected(it))
        };
        at.filter(is_there)
            .or_else(|| self.row_of(selection.primary()?))
    }

    /// Goes to a row, which comes into view. `shift` selects all on the way to it.
    pub(crate) fn go_to(&mut self, selection: &mut Selection, row: usize, shift: bool) {
        let Some(&VisibleRow { entity, id, .. }) = self.flat_rows.get(row) else {
            return;
        };
        match entity {
            Some(entity) => self.click_row(selection, entity, false, shift),
            // A folder is never selected, and Delete must not take what was.
            None if !shift => {
                selection.clear();
                self.selected_in_tree(selection);
            }
            None => {}
        }
        self.cursor = Some(id);
        self.reveal_row = Some(id);
    }

    /// What a key does in the tree: [`Self::go_to`] another row, or open and close this one.
    pub(crate) fn walk(&mut self, selection: &mut Selection, step: Step, shift: bool) {
        let last = self.flat_rows.len().saturating_sub(1);
        let Some(at) = self.row_at(selection) else {
            let row = match step {
                Step::Up | Step::Last => last,
                _ => 0,
            };
            return self.go_to(selection, row, false);
        };
        let row = self.flat_rows[at];
        let next = match step {
            Step::Up => at.checked_sub(1),
            Step::Down => Some(at + 1).filter(|it| *it <= last),
            Step::First => Some(0),
            Step::Last => Some(last),
            Step::In if !row.has_children => None,
            Step::In if row.is_expanded => Some(at + 1),
            Step::In => {
                self.expanded.insert(row.id);
                None
            }
            // What the search holds open stays so.
            Step::Out if row.is_expanded && row.has_children && !row.is_on_the_way => {
                self.expanded.remove(&row.id);
                None
            }
            Step::Out => row.parent,
        };
        if let Some(next) = next {
            self.go_to(
                selection,
                next,
                shift && matches!(step, Step::Up | Step::Down),
            );
        }
    }

    /// The first row that has what is searched for in its name, and not only below it.
    pub(crate) fn first_found(&self, scene: SceneView<'_>, editor: &EditorData) -> Option<usize> {
        let wanted = self.search_text.to_lowercase();
        let is_it = |row: &VisibleRow| row.name(scene, editor).to_lowercase().contains(&wanted);
        self.flat_rows.iter().position(is_it)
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

    /// Lists the rows from the top down: what is open, and what the search finds. The folders
    /// come first, by their names.
    pub(crate) fn build_visible_rows(&mut self, scene: SceneView<'_>, roots: &Roots) {
        self.flat_rows.clear();
        let editor = roots.editor();
        let mut inside: HashMap<Option<Uuid>, Inside> = HashMap::new();
        for (id, folder) in editor.folders() {
            inside.entry(folder.parent).or_default().folders.push(*id);
        }
        for all in inside.values_mut() {
            let name = |id: &Uuid| folder_name(editor, *id).to_lowercase();
            all.folders.sort_by_cached_key(|id| (name(id), *id));
        }
        for &root in roots.order() {
            let folder = scene.id_of(root).and_then(|id| editor.folder_of(id));
            inside.entry(folder).or_default().roots.push(root);
        }
        let found = self.filter_active.then(|| {
            let mut found = Found {
                wanted: self.search_text.to_lowercase(),
                ..Found::default()
            };
            found.look_in_folder(scene, editor, &inside, None);
            found
        });
        self.found = found.as_ref().map(|found| (found.matches, found.entities));
        self.entities = match &found {
            Some(found) => found.entities,
            None => {
                let roots = roots.order().iter();
                roots.map(|root| count_below(scene, *root)).sum()
            }
        };
        self.collect_folder(scene, found.as_ref(), &inside, None, None);
    }

    /// The rows of what is in `folder`, which has the row `parent`.
    fn collect_folder(
        &mut self,
        scene: SceneView<'_>,
        found: Option<&Found>,
        inside: &HashMap<Option<Uuid>, Inside>,
        folder: Option<Uuid>,
        parent: Option<usize>,
    ) {
        let Some(all) = inside.get(&folder) else {
            return;
        };
        for &id in &all.folders {
            if found.is_some_and(|found| !found.shown_folders.contains(&id)) {
                continue;
            }
            let is_on_the_way = found.is_some_and(|found| found.above_folders.contains(&id));
            let is_expanded = is_on_the_way || self.expanded.contains(&id);
            let row = self.flat_rows.len();
            self.flat_rows.push(VisibleRow {
                entity: None,
                id,
                depth: parent.map_or(0, |it| self.flat_rows[it].depth + 1),
                parent,
                around: None,
                // The search lists nothing below a row that only matches itself: no arrow.
                has_children: match found {
                    Some(_) => is_on_the_way,
                    None => inside.contains_key(&Some(id)),
                },
                is_expanded,
                is_on_the_way,
            });
            if is_expanded {
                self.collect_folder(scene, found, inside, Some(id), Some(row));
            }
        }
        for &root in &all.roots {
            self.collect_rows(scene, found, root, parent, None);
        }
    }

    /// `around`: the root of the instance that it is in.
    fn collect_rows(
        &mut self,
        scene: SceneView<'_>,
        found: Option<&Found>,
        entity: Entity,
        parent: Option<usize>,
        around: Option<Entity>,
    ) {
        if found.is_some_and(|found| !found.shown.contains(&entity)) {
            return;
        }
        let children = scene.get::<&Children>(entity).ok();
        let children = children.as_ref().map_or(&[][..], |it| &it.0[..]);
        let id = row_id(scene, entity);
        // The way to what the search found is open.
        let is_on_the_way = found.is_some_and(|found| found.above.contains(&entity));
        let is_expanded = is_on_the_way || self.expanded.contains(&id);
        let row = self.flat_rows.len();
        self.flat_rows.push(VisibleRow {
            entity: Some(entity),
            id,
            depth: parent.map_or(0, |it| self.flat_rows[it].depth + 1),
            parent,
            around,
            has_children: match found {
                Some(_) => is_on_the_way,
                None => !children.is_empty(),
            },
            is_expanded,
            is_on_the_way,
        });
        if is_expanded && !children.is_empty() {
            let around = match scene.has::<Instance>(entity) {
                true => Some(entity),
                false => around,
            };
            for &child in children {
                self.collect_rows(scene, found, child, Some(row), around);
            }
        }
    }

    /// The rows from the top of the tree down to that of `entity`.
    pub(crate) fn rows_down_to(&self, entity: Entity) -> Vec<usize> {
        let mut rows: Vec<_> = self.way_up(self.row_of(entity)).collect();
        rows.reverse();
        rows
    }

    /// `row`, the one that it is under, and so on.
    fn way_up(&self, row: Option<usize>) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(row, |&row| self.flat_rows[row].parent)
    }

    /// The row whose mark `row` has: itself, or the nearest one that it is under.
    pub(crate) fn flag_of(&self, editor: &EditorData, flag: Flag, row: usize) -> Option<usize> {
        let mut way = self.way_up(Some(row));
        way.find(|&row| editor.has(flag, self.flat_rows[row].id))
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

    /// The name of `entity` becomes a field, as the key on its row does.
    pub fn rename(&mut self, scene: SceneView<'_>, entity: Entity) {
        self.start_rename(row_id(scene, entity), shown_name(scene, entity));
    }

    /// Of the row with this [`id`](VisibleRow::id).
    pub(crate) fn start_rename(&mut self, id: Uuid, name: String) {
        self.renaming = Some(id);
        self.rename_needs_focus = true;
        self.rename_buffer = name;
    }

    pub(crate) fn commit_rename(
        &mut self,
        scene: SceneView<'_>,
        editor: &EditorData,
        row: &VisibleRow,
    ) {
        self.renaming = None;
        let name = std::mem::take(&mut self.rename_buffer);
        // Leaving the field without a change commits too, and edits nothing.
        if name.is_empty() || row.name(scene, editor) == name {
            return;
        }
        self.requests.extend(match row.entity {
            Some(entity) => Some(HierarchyRequest::Rename(entity, name)),
            None => editor.folders().get(&row.id).map(|old| {
                let what = format!("Rename {} to {name}", old.name);
                let parent = old.parent;
                let folder = Folder { name, parent };
                HierarchyRequest::Outliner(vec![OutlinerEdit::Folder(row.id, Some(folder))], what)
            }),
        });
    }

    /// Asks for a new folder in `parent`, with `roots` in it, and for its name.
    pub(crate) fn add_folder(
        &mut self,
        scene: SceneView<'_>,
        editor: &EditorData,
        parent: Option<Uuid>,
        roots: &[Uuid],
    ) {
        let mut name = "New Folder".to_string();
        let mut number = 2;
        while editor.folders().values().any(|it| it.name == name) {
            name = format!("New Folder {number}");
            number += 1;
        }
        let mut taken = taken_ids(scene.world(), editor);
        let id = EntityGuid::fresh(&mut taken).0;
        self.start_rename(id, name.clone());
        self.expanded.extend(parent);
        // What goes into it stays in sight.
        self.expanded.insert(id);
        let folder = Folder { name, parent };
        let mut changes = vec![OutlinerEdit::Folder(id, Some(folder))];
        changes.extend(
            roots
                .iter()
                .map(|root| OutlinerEdit::Inside(*root, Some(id))),
        );
        let request = HierarchyRequest::Outliner(changes, "New Folder".into());
        self.requests.push(request);
    }

    /// Asks to take `folder` away. What is in it goes to where it was.
    pub(crate) fn delete_folder(&mut self, scene: SceneView<'_>, roots: &Roots, folder: Uuid) {
        let editor = roots.editor();
        let Some(old) = editor.folders().get(&folder) else {
            return;
        };
        let ids = roots.order().iter().filter_map(|it| scene.id_of(*it));
        let ids = ids.filter(|id| editor.folder_of(*id) == Some(folder));
        let mut changes: Vec<_> = ids.map(|id| OutlinerEdit::Inside(id, old.parent)).collect();
        for (id, inner) in editor.folders() {
            if inner.parent == Some(folder) {
                let (name, parent) = (inner.name.clone(), old.parent);
                changes.push(OutlinerEdit::Folder(*id, Some(Folder { name, parent })));
            }
        }
        changes.extend(
            [Flag::Hidden, Flag::Locked].map(|flag| OutlinerEdit::Flag(flag, folder, false)),
        );
        changes.push(OutlinerEdit::Folder(folder, None));
        let what = format!("Remove Folder {}", old.name);
        self.requests
            .push(HierarchyRequest::Outliner(changes, what));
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

    /// Whether these can leave their place: the root of a prefab stays, and stays the only one.
    pub(crate) fn can_go(&self, scene: SceneView<'_>, entities: &[Entity]) -> bool {
        let has_parent = |it: &Entity| scene.has::<Parent>(*it);
        !self.in_prefab || entities.iter().all(has_parent)
    }

    pub(crate) fn can_have_more_roots(&self) -> bool {
        !self.in_prefab
    }

    /// Whether all of `sources` can go to a row.
    pub(crate) fn is_valid_drop(
        &self,
        scene: SceneView<'_>,
        sources: &[Entity],
        target: Entity,
        mode: DropMode,
    ) -> bool {
        if sources.contains(&target) || is_between_parts(scene.world(), target, mode) {
            return false;
        }
        let parent = match mode {
            DropMode::MakeChild => Some(target),
            _ => scene.get::<&Parent>(target).ok().map(|it| it.0),
        };
        let Some(parent) = parent else {
            return self.can_have_more_roots();
        };
        let mut sources = sources.iter();
        sources.all(|it| can_set_parent(scene.world(), *it, parent))
    }
}

/// What a folder has in it.
#[derive(Default)]
struct Inside {
    folders: Vec<Uuid>,
    roots: Vec<Entity>,
}

/// `entity` and all below it.
fn count_below(scene: SceneView<'_>, entity: Entity) -> usize {
    let children = scene.get::<&Children>(entity);
    let below = |all: hecs::Ref<'_, Children>| all.0.iter().map(|it| count_below(scene, *it)).sum();
    1 + children.map_or(0, below)
}

/// What a search finds.
#[derive(Default)]
struct Found {
    /// In small letters.
    wanted: String,
    /// What has it in its name, and all above that.
    shown: HashSet<Entity>,
    /// Those with one of `shown` below them.
    above: HashSet<Entity>,
    /// The same of folders.
    shown_folders: HashSet<Uuid>,
    above_folders: HashSet<Uuid>,
    /// How many entities have it in their names, and how many were asked.
    matches: usize,
    entities: usize,
}

impl Found {
    /// Whether it is in what `folder` has in it.
    fn look_in_folder(
        &mut self,
        scene: SceneView<'_>,
        editor: &EditorData,
        inside: &HashMap<Option<Uuid>, Inside>,
        folder: Option<Uuid>,
    ) -> bool {
        let Some(all) = inside.get(&folder) else {
            return false;
        };
        let mut is_below = false;
        for &id in &all.folders {
            let is_inside = self.look_in_folder(scene, editor, inside, Some(id));
            if is_inside {
                self.above_folders.insert(id);
            }
            let name = folder_name(editor, id).to_lowercase();
            if is_inside || name.contains(&self.wanted) {
                self.shown_folders.insert(id);
                is_below = true;
            }
        }
        for &root in &all.roots {
            is_below |= self.look_in(scene, root);
        }
        is_below
    }

    /// Whether it is in `entity`, or below it.
    fn look_in(&mut self, scene: SceneView<'_>, entity: Entity) -> bool {
        let mut is_below = false;
        if let Ok(children) = scene.get::<&Children>(entity) {
            for &child in &children.0 {
                is_below |= self.look_in(scene, child);
            }
        }
        if is_below {
            self.above.insert(entity);
        }
        let is_match = shown_name(scene, entity)
            .to_lowercase()
            .contains(&self.wanted);
        self.entities += 1;
        self.matches += usize::from(is_match);
        let is_shown = is_below || is_match;
        if is_shown {
            self.shown.insert(entity);
        }
        is_shown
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
        panel.build_visible_rows(SceneView::new(&world), &Roots::new(rows.to_vec()));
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
    fn the_keys_walk_over_the_rows_that_are_drawn() {
        let mut world = World::new();
        let rows = ["root", "middle", "leaf", "other"].map(|n| world.spawn((Name::new(n),)));
        let [root, middle, leaf, other] = rows;
        set_parent(&mut world, middle, root);
        set_parent(&mut world, leaf, middle);
        let street = Uuid::from_u128(1);
        let mut editor = EditorData::default();
        let (name, parent) = ("Street".to_string(), None);
        editor.set(OutlinerEdit::Folder(street, Some(Folder { name, parent })));
        let roots = Roots::with(vec![root, other], editor);
        let mut panel = HierarchyPanel::new();
        let mut selection = Selection::new();
        // The folder is the first row, and nothing is selected there.
        let steps = [
            (Step::Down, &[][..]),
            (Step::Down, &[root]),
            (Step::In, &[root]),
            (Step::Down, &[middle]),
            (Step::In, &[middle]),
            (Step::In, &[leaf]),
            (Step::In, &[leaf]),
            (Step::Down, &[other]),
            (Step::Down, &[other]),
            (Step::Up, &[leaf]),
            (Step::Out, &[middle]),
            (Step::Out, &[middle]),
            (Step::Down, &[other]),
            (Step::First, &[]),
            (Step::Last, &[other]),
            (Step::Out, &[other]),
        ];
        for (place, (step, expected)) in steps.into_iter().enumerate() {
            panel.build_visible_rows(SceneView::new(&world), &roots);
            panel.walk(&mut selection, step, false);
            assert_eq!(selection.all(), expected, "step {place}");
        }
        panel.build_visible_rows(SceneView::new(&world), &roots);
        assert_eq!(panel.take_reveal(), panel.row_of(other));
        panel.walk(&mut selection, Step::Up, true);
        assert_eq!(selection.all(), [other, middle], "with Shift");
        panel.walk(&mut selection, Step::Up, true);
        assert_eq!(selection.all(), [other, middle, root]);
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
            panel.build_visible_rows(SceneView::new(&world), &Roots::new(vec![root, other]));
            panel.flat_rows.len()
        };
        assert_eq!(shown(&[root, other], true), 4);
        assert_eq!(shown(&[middle], false), 3);
        assert_eq!(shown(&[root], false), 2);
        // Not only the first level was closed.
        panel.expand(SceneView::new(&world), root);
        panel.build_visible_rows(SceneView::new(&world), &Roots::new(vec![root, other]));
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
            let can =
                |target, mode| panel.is_valid_drop(SceneView::new(&world), &[a], target, mode);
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
            panel.follow_selection(
                SceneView::new(&world),
                &EditorData::default(),
                &select(selected),
            );
            panel.build_visible_rows(SceneView::new(&world), &Roots::new(vec![root]));
            let row = panel.take_reveal()?;
            panel.flat_rows[row].entity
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
