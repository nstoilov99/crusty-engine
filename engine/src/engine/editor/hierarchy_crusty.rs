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
use crusty_gui::response::Response;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::{unique_segments, WidgetKind};
use crusty_gui::widgets::{
    context_menu_at, context_menu_opens, group_digits, list_stop_interact, marked_text_family,
    Button, EmptyState, Popup, ScrollArea, TextEdit, Tooltip,
};
use hecs::Entity;
use uuid::Uuid;

use super::add_list_crusty::{self, add_list};
use super::asset_browser::AssetRegistry;
use super::asset_browser_crusty::{carries_prefab, DragAsset};
use super::component_looks::icon_of;
use super::document::{is_between_parts, label, DropMode, DropTarget, Roots};
use super::hierarchy_panel::{
    folder_name, icon_x, letter_width, row_id, shorter_name, shown_name, HierarchyPanel,
    HierarchyRequest, RowLook, Step, VisibleRow, COL_PAD, FLAG_WIDTH, ICON_GAP, ICON_SIZE, INDENT,
    ROW_HEIGHT,
};
use super::hints::{leave_field_hints, leave_hints};
use super::icons::{own_colors, paint_icon};
use super::instance_look::{Mark, Role};
use super::keymap::{Action, Context, Keymap};
use super::pick_list;
use super::row_layout::MARGIN;
use super::search_field::{search_field, SEARCH_H};
use super::Selection;
use crate::engine::assets::asset_source::with_slashes;
use crate::engine::ecs::hierarchy::{children_of, parent_of, Parent};
use crate::engine::ecs::resources::PlayMode;
use crate::engine::ecs::SceneView;
use crate::engine::scene::editor_data::{EditorData, Flag, Folder, OutlinerEdit};

/// How wide the dot is that says that an instance is not as its prefab.
pub(super) const CHANGED_DOT: f32 = 6.0;
/// Between the edge of the field that renames a row and the text in it: that of a field.
const RENAME_PAD: f32 = 6.0;
/// Between a name and the end of its row.
pub(super) const NAME_END: f32 = 4.0;
/// Between the field of a new name and the end of the row.
const RENAME_GAP: f32 = 2.0;
/// The line below the rows that says how many there are: as that of the Console.
const FOOTER_H: f32 = 26.0;
/// Between the count and the button beside it.
const FOOTER_GAP: f32 = 8.0;
/// The room of what the panel says when it has no rows.
const EMPTY_H: f32 = 150.0;

/// dnd payload carried while a hierarchy row is dragged.
#[derive(Clone, Copy, PartialEq)]
enum DragRow {
    Entity(Entity),
    Folder(Uuid),
}

/// What all rows are drawn from.
#[derive(Clone, Copy)]
struct Tree<'a> {
    scene: SceneView<'a>,
    roots: &'a Roots,
    icons: &'a HashMap<String, TextureId>,
    keymap: &'a Keymap,
    read_only: bool,
    /// All rows have room: the fill of one goes to the edge of the panel, where the scroll
    /// bar would be.
    to_edge: bool,
    /// A row has others below it: all keep room for the arrow that opens one.
    has_arrows: bool,
    /// The lock has its column beside the eye.
    is_wide: bool,
    /// The row that the keys are at, while somebody goes through them.
    ring: Option<Uuid>,
}

impl<'a> Tree<'a> {
    fn editor(&self) -> &'a EditorData {
        self.roots.editor()
    }

    /// The room for the eye and the lock at the end of each row, pointed at or not: a name is
    /// cut at the same place in all of them, and never changes under the pointer.
    fn flags_width(&self) -> f32 {
        FLAG_WIDTH * if self.is_wide { 2.0 } else { 1.0 }
    }
}

/// Borrowed hierarchy state (shared with `hierarchy_panel.rs`).
pub struct HierarchyPanelCtx<'a> {
    pub panel: &'a mut HierarchyPanel,
    pub scene: SceneView<'a>,
    pub scene_name: &'a str,
    /// What is at the top of the tree, in its order.
    pub roots: &'a Roots,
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
    /// The project's assets, for the prefabs that Add offers.
    pub assets: &'a AssetRegistry,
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
                scene_name,
                roots,
                selection,
                play_mode,
                icons,
                world_object,
                has_keys,
                keymap,
                assets,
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
                } else if ui.ctx().dnd.holds::<DragRow>() {
                    ui.ctx_mut().dnd.clear();
                } else if has_keys {
                    selection.clear();
                }
            }

            ui.add_space((panel_top + 8.0 - ui.cursor().y).max(0.0));
            let in_search =
                panel.search_id.is_some() && ui.ctx().memory.focused_widget == panel.search_id;
            // The list of what can be added ends above the count.
            let end = rect.max.y - FOOTER_H;
            let root = roots.order().first().filter(|_| panel.in_prefab);
            let into = match root {
                Some(root) => format!("Add under {}", shown_name(scene, *root)),
                None => format!("Add to {scene_name}"),
            };
            render_tools(ui, panel, read_only, (assets, icons), scene, (end, &into));
            ui.add_space(4.0);
            panel.follow_selection(scene, roots.editor(), selection);
            panel.build_visible_rows(scene, roots);
            panel.follow_rename(scene, roots);
            // A search that finds none of them leaves the names where they are.
            let has_arrows = panel.flat_rows.iter().any(|row| row.has_children);
            panel.has_arrows = has_arrows || panel.filter_active && panel.has_arrows;
            let has_world = world_object.is_some();
            let focused = walk_with_keys(
                ui,
                panel,
                scene,
                roots,
                selection,
                WalkKeys {
                    rect,
                    has_keys,
                    in_search,
                    has_world,
                },
            );
            let shows_ring = (focused || panel.walks) && ui.shows_focus();
            let ring = panel.row_at(selection).filter(|_| shows_ring);
            // The ground is a row that can be selected like any other.
            let is_ground = has_world && selection.world_selected();
            let selected = selection.count() + usize::from(is_ground);
            let found = panel.found.map(|(matches, _)| matches);
            let texts = counted(found, selected, panel.entities);
            let way = way_to_selection(panel, scene, selection);
            let footer = Footer::new(ui, rect.width(), &texts, way);
            // The last line always says how many there are.
            let mut tree = ui.available();
            tree.max.y -= footer.height();
            let of = Tree {
                scene,
                roots,
                icons,
                keymap,
                read_only,
                to_edge: false,
                has_arrows: panel.has_arrows,
                is_wide: rect.width() >= WITH_LOCK,
                ring: ring.map(|row| panel.flat_rows[row].id),
            };
            // Whole rows: the line below them cuts none.
            let rows = ((tree.max.y - ui.cursor().y) / ROW_HEIGHT).floor();
            render_tree(
                ui,
                panel,
                of,
                selection,
                world_object,
                rows.max(0.0) * ROW_HEIGHT,
            );
            if footer.show(ui, tree) {
                selection
                    .primary()
                    .into_iter()
                    .for_each(|it| panel.show(it));
            }
            if !read_only {
                below_the_rows(ui, panel, of, selection, tree);
            }
            if has_keys && !read_only {
                handle_keyboard_shortcuts(ui, panel, of, selection);
            }
            let in_field =
                panel.search_id.is_some() && ui.ctx().memory.focused_widget == panel.search_id;
            match in_field && panel.filter_active {
                true => leave_field_hints(ui, &SEARCH_KEYS),
                false => say_keys(ui, keymap, rect, focused, read_only),
            }
        },
    );
}

/// For the keyboard, all rows are one thing.
fn tree_id() -> Id {
    Id::new("hierarchy_tree")
}

struct WalkKeys {
    /// Of the whole panel.
    rect: Rect,
    has_keys: bool,
    /// The search had the keyboard when the frame began.
    in_search: bool,
    /// The ground is above all rows.
    has_world: bool,
}

/// Goes through the rows with the arrow keys: while the tree has the keyboard, which Tab and Down
/// in the search give it, and after a click in the panel. Returns whether it has.
fn walk_with_keys(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    scene: SceneView<'_>,
    roots: &Roots,
    selection: &mut Selection,
    keys: WalkKeys,
) -> bool {
    let id = tree_id();
    let input = &ui.ctx().input;
    if input.pointer_pressed || input.right_pressed {
        panel.was_clicked = ui.contains_pointer(keys.rect);
        panel.walks = false;
    }
    let pressed = |ui: &Ui, key| ui.ctx().input.key_pressed(key);
    if keys.in_search && !panel.flat_rows.is_empty() {
        let is_enter = pressed(ui, Key::Enter) && panel.filter_active;
        if is_enter || pressed(ui, Key::ArrowDown) {
            ui.ctx_mut().memory.focused_widget = Some(id);
            let first = panel.first_found(scene, roots.editor());
            let row = first.filter(|_| is_enter).unwrap_or(0);
            panel.go_to(selection, row, false);
            if is_enter {
                show_among_all(panel, scene, roots, selection);
            }
            return list_stop_interact(ui, id, keys.has_keys);
        }
    }
    let focused = list_stop_interact(ui, id, keys.has_keys);
    ui.name_next("tree");
    ui.record(id, WidgetKind::Canvas, "Hierarchy", keys.rect);
    let is_free = ui.ctx().memory.focused_widget.is_none() && !ui.ctx().text_was_focused();
    let is_busy = panel.renaming.is_some() || panel.picking || ui.ctx().dnd.is_dragging();
    if is_busy || !(focused || keys.has_keys && panel.was_clicked && is_free) {
        return focused;
    }
    let shift = ui.ctx().input.modifiers.contains(Modifiers::SHIFT);
    for (key, step) in [
        (Key::ArrowUp, Step::Up),
        (Key::ArrowDown, Step::Down),
        (Key::ArrowLeft, Step::Out),
        (Key::ArrowRight, Step::In),
        (Key::Home, Step::First),
        (Key::End, Step::Last),
    ] {
        if !pressed(ui, key) {
            continue;
        }
        panel.walks = true;
        let is_at_top = panel.row_at(selection).is_none_or(|row| row == 0);
        match step {
            Step::Up if keys.has_world && is_at_top => {
                panel.cursor = None;
                selection.select_world();
            }
            Step::Down if keys.has_world && selection.world_selected() => {
                panel.go_to(selection, 0, false);
            }
            _ => panel.walk(selection, step, shift),
        }
        // A branch may be open now.
        panel.build_visible_rows(scene, roots);
    }
    if pressed(ui, Key::Enter) && panel.filter_active {
        show_among_all(panel, scene, roots, selection);
    }
    focused
}

/// The search is done: what it led to is in sight among all the others.
fn show_among_all(
    panel: &mut HierarchyPanel,
    scene: SceneView<'_>,
    roots: &Roots,
    selection: &Selection,
) {
    let Some(entity) = selection.primary() else {
        return;
    };
    panel.show(entity);
    panel.follow_selection(scene, roots.editor(), selection);
    panel.build_visible_rows(scene, roots);
}

/// While somebody types in the search.
const SEARCH_KEYS: [(&str, &str); 2] =
    [("\u{2193}", "Go to the list"), ("Enter", "Show among all")];

/// What the keys do here, in the status bar.
fn say_keys(ui: &mut Ui, keymap: &Keymap, rect: Rect, focused: bool, read_only: bool) {
    let key = |action| keymap.chord_label(action).unwrap_or_default();
    let more = [
        (key(Action::RENAME_OBJECT), "Rename"),
        (key(Action::FOCUS_SELECTION), "Frame"),
        (key(Action::DELETE), "Delete"),
    ];
    let mut hints = vec![
        ("\u{2191}/\u{2193}", "Choose"),
        ("\u{2190}/\u{2192}", "Close and open"),
    ];
    let has_key = |it: &&(String, &'static str)| !it.0.is_empty() && !read_only;
    hints.extend(
        more.iter()
            .filter(has_key)
            .map(|(key, does)| (key.as_str(), *does)),
    );
    match focused {
        true => leave_field_hints(ui, &hints),
        false => leave_hints(ui, rect, &hints),
    }
}

/// From this width of the panel on, its button for a new entity has a word.
const WITH_WORD: f32 = 210.0;

/// From this width of the panel on, a row has its lock beside the eye. Below it the lock is in
/// the menu of the row: the name needs the room more.
pub(super) const WITH_LOCK: f32 = 200.0;

/// The search, and the button that adds an entity, whose list ends at `end` and begins with
/// where that goes.
fn render_tools(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    read_only: bool,
    assets: (&AssetRegistry, &HashMap<String, TextureId>),
    scene: SceneView<'_>,
    (list_end, into): (f32, &str),
) {
    let (at, width) = (ui.cursor(), ui.available_size().x);
    ui.allocate(Vec2::new(width, SEARCH_H));
    let after = ui.cursor();
    // The word goes first where both have no room.
    let button = match width >= WITH_WORD {
        true => Button::add(ui, "Add"),
        false => Button::add(ui, ""),
    };
    let end = at.x + width - MARGIN;
    let add_w = button.desired_size(ui).x.max(SEARCH_H);
    let add = Rect::from_min_max(
        Pos2::new(end - add_w, at.y),
        Pos2::new(end, at.y + SEARCH_H),
    );
    ui.set_cursor(Pos2::new(at.x + MARGIN, at.y));
    let width = (add.min.x - 4.0 - at.x - MARGIN).max(40.0);
    let hint = search_hint(width);
    let search = search_field(ui, "search", &mut panel.search_text, hint, width);
    panel.search_id = Some(search);
    panel.filter_active = !panel.search_text.is_empty();
    ui.name_next("add");
    let why = read_only.then_some("The game is running. Stop it to add entities");
    let list = add_list_id();
    if read_only {
        Popup::close(ui, list);
    }
    let button = button
        .tooltip("Add to the Scene\nAn empty entity, a shape, a light or a prefab.")
        .open(Popup::is_open(ui, list))
        .blocked(why)
        .at(add);
    if button.show(ui).clicked {
        add_list_crusty::toggle(ui, list);
    }
    if Popup::is_open(ui, list) {
        let picked = ui.named("add", |ui| {
            add_list(ui, list, (add, list_end), into, assets, scene)
        });
        let request = picked.map(HierarchyRequest::Add);
        panel.requests.extend(request);
    }
    ui.set_cursor(after);
}

/// Words that the field has room for beside its glass.
fn search_hint(width: f32) -> &'static str {
    match width < 124.0 {
        true => "Search",
        false => "Search entities",
    }
}

fn add_list_id() -> Id {
    Id::new("hierarchy_add_list")
}

fn render_tree(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    mut tree: Tree<'_>,
    selection: &mut Selection,
    world_object: Option<&super::world_object::WorldObjectInfo>,
    height: f32,
) {
    // With the row that is left free below the last one.
    let rows = panel.flat_rows.len() + usize::from(world_object.is_some()) + 1;
    tree.to_edge = rows as f32 * ROW_HEIGHT <= height;
    // The way down to the selected row, for the lines that lead to it.
    let primary = selection.primary();
    let to_selected = primary.map_or(Vec::new(), |it| panel.rows_down_to(it));

    let mut area = ScrollArea::new(height);
    if let Some(at) = panel.take_reveal() {
        let row = at + usize::from(world_object.is_some());
        let top = row as f32 * ROW_HEIGHT;
        area = area.reveal(top, top + ROW_HEIGHT);
    }
    area.auto_shrink(false)
        .keep_gutter()
        .rows(ROW_HEIGHT)
        .inset(0.0)
        // Rows are contiguous so consecutive tree-guide segments meet with
        // no visible gap (item_spacing.y = 0 for the same reason).
        .spacing(0.0)
        .show(ui, |ui| {
            if let Some(info) = world_object {
                render_world_row(ui, selection, tree, &info.name, panel.picking);
            }
            if panel.flat_rows.is_empty() {
                if panel.filter_active {
                    say_nothing_found(ui, panel);
                } else if world_object.is_none() {
                    say_empty(ui, tree);
                }
                panel.rows_end = ui.cursor().y;
                return;
            }
            // A row's path is `entities/<name>`; a second entity of the
            // same name is `<name>#2`, in row order.
            let names = ui.ctx().recording().then(|| {
                let rows = panel.flat_rows.iter();
                let names: Vec<_> = rows
                    .map(|row| row.name(tree.scene, tree.editor()))
                    .collect();
                let paths = unique_segments(names.iter().map(String::as_str));
                names.into_iter().zip(paths).collect::<Vec<_>>()
            });
            let count = panel.flat_rows.len();
            let shown = rows_in_view(ui.cursor().y, ui.clip_rect(), count);
            // The one with the text field also when it is scrolled away: a click on something
            // else still has to end the edit.
            let renamed = panel.renamed_row().filter(|row| !shown.contains(row));
            let above = renamed.filter(|row| *row < shown.start);
            let below = renamed.filter(|row| *row >= shown.end);
            let drawn = above.into_iter().chain(shown).chain(below);
            ui.named("entities", |ui| {
                let names = names.as_deref();
                let mut next = 0;
                for row in drawn {
                    leave_out(ui, panel, selection, names, next..row);
                    next = row + 1;
                    let path = names.as_ref().map(|names| names[row].1.as_str());
                    render_row(ui, panel, tree, selection, &to_selected, row, path);
                }
                leave_out(ui, panel, selection, names, next..count);
            });
            panel.rows_end = ui.cursor().y;
            // So that a long list has a place without a row, too, for a drop and for the menu.
            ui.allocate(Vec2::new(0.0, ROW_HEIGHT));
        });
}

/// Of `count` rows that start at `top`, those that are in `clip`.
pub(super) fn rows_in_view(top: f32, clip: Rect, count: usize) -> Range<usize> {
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
    if rows.is_empty() {
        return;
    }
    ui.allocate(Vec2::new(0.0, rows.len() as f32 * ROW_HEIGHT));
    let Some(names) = names else {
        return;
    };
    for (row, (name, path)) in panel.flat_rows[rows.clone()].iter().zip(&names[rows]) {
        ui.name_next(path);
        if let Some(node) = ui.record_hidden(widget_id(row), WidgetKind::TreeNode, name) {
            node.checked = row.entity.map(|it| selection.is_selected(it));
        }
    }
}

fn widget_id(row: &VisibleRow) -> Id {
    match row.entity {
        Some(entity) => Id::new("hierarchy_row").with(entity.id() as u64),
        None => Id::new("hierarchy_folder").with(row.id),
    }
}

/// Instead of the rows, when the search has no result: what was searched for, and the way
/// back to all of them.
fn say_nothing_found(ui: &mut Ui, panel: &mut HierarchyPanel) {
    let room = ui.available();
    let rect = Rect::from_min_size(room.min, Vec2::new(room.width(), EMPTY_H));
    ui.allocate(rect.size());
    let state = EmptyState::nothing_matches(&panel.search_text);
    let state = state.hint("Folders and entities are searched by name.");
    if state.show(ui, rect) {
        panel.search_text.clear();
    }
}

/// Instead of the rows, in a scene with nothing in it.
fn say_empty(ui: &mut Ui, tree: Tree<'_>) {
    let room = ui.available();
    let rect = Rect::from_min_size(room.min, Vec2::new(room.width(), EMPTY_H));
    ui.allocate(rect.size());
    let (title, hint) = match tree.read_only {
        true => ("Nothing here", "The game has made no entity yet."),
        false => ("Nothing here yet", "Add an entity, or drop a prefab here."),
    };
    let state = EmptyState::new(title).hint(hint);
    if tree.read_only {
        state.show(ui, rect);
        return;
    }
    ui.name_next("add_first");
    let add = Button::add(ui, "Add Entity");
    if state.button(add).show(ui, rect) {
        add_list_crusty::toggle(ui, add_list_id());
    }
}

/// What the last line says: how many the search found and how many are selected, or how many
/// there are, from the longest form to the shortest: the line takes the first one that has
/// room. The Inspector says how an instance is not as its prefab.
pub(super) fn counted(found: Option<usize>, selected: usize, entities: usize) -> Vec<String> {
    let all = group_digits(entities as u64);
    let some = |count: usize, what| format!("{} {what}", group_digits(count as u64));
    let text = match (found, selected) {
        (Some(found), 0) => format!("{} of {all} found", group_digits(found as u64)),
        (Some(found), _) => {
            let selected = some(selected, "selected");
            let found = some(found, "found");
            return vec![format!("{found} · {selected}"), found];
        }
        (None, 0) if entities == 1 => "1 entity".into(),
        (None, 0) => format!("{all} entities"),
        (None, _) => format!("{} of {all} selected", group_digits(selected as u64)),
    };
    vec![text]
}

/// What is selected while the search does not list it: how the button that leads there is called.
fn way_to_selection(
    panel: &HierarchyPanel,
    scene: SceneView<'_>,
    selection: &Selection,
) -> Option<String> {
    let entity = selection.primary().filter(|_| panel.found.is_some())?;
    let is_listed = |it: &Entity| panel.row_of(*it).is_some();
    if selection.all().iter().any(is_listed) {
        return None;
    }
    Some(match selection.count() {
        1 => format!("Show {}", shown_name(scene, entity)),
        _ => "Show Selection".to_string(),
    })
}

/// Below the rows, always: how many there are, and the way to a selection that the search hides.
struct Footer {
    /// The longest text that has room.
    text: String,
    /// The longest one there is.
    whole: String,
    way: Option<String>,
    /// The way has no room beside the text: it has a line of its own above it.
    is_tall: bool,
}

impl Footer {
    fn new(ui: &mut Ui, width: f32, texts: &[String], way: Option<String>) -> Self {
        let font = ui.style().fonts.body;
        let room = width - 2.0 * MARGIN;
        let button = way.as_ref().map_or(0.0, |way| {
            FOOTER_GAP + Button::new(way.as_str()).desired_size(ui).x
        });
        let mut fitting = |room: f32| {
            let width = |text: &&String| ui.painter().measure_text(text, font, None).x <= room;
            texts.iter().find(width)
        };
        let beside = fitting(room - button);
        let is_tall = way.is_some() && beside.is_none();
        let text = beside.or_else(|| fitting(room)).or(texts.last());
        Self {
            text: text.cloned().unwrap_or_default(),
            whole: texts.first().cloned().unwrap_or_default(),
            way,
            is_tall,
        }
    }

    fn height(&self) -> f32 {
        FOOTER_H * if self.is_tall { 2.0 } else { 1.0 }
    }

    /// Below `tree`. Returns whether somebody wants to see what is selected.
    fn show(self, ui: &mut Ui, tree: Rect) -> bool {
        let style = ui.style();
        let from = Pos2::new(tree.min.x, tree.max.y);
        let all = Rect::from_min_size(from, Vec2::new(tree.width(), self.height()));
        ui.set_cursor(all.min);
        ui.allocate(all.size());
        ui.painter().rect_filled(all, 0.0, style.palette.header);
        let end = Pos2::new(all.max.x, all.min.y);
        ui.painter()
            .line_segment(all.min, end, 1.0, style.palette.stroke);
        let line = Rect::from_min_max(Pos2::new(all.min.x, all.max.y - FOOTER_H), all.max);
        let room = line.width() - 2.0 * MARGIN;
        let color = style.palette.text_secondary;
        pick_list::line_text(ui, line.min.x + MARGIN, line, room, &self.text, color);
        let font = style.fonts.body;
        let text_w = ui.painter().measure_text(&self.text, font, None).x;
        let id = ui.alloc_id("count");
        ui.name_next("count");
        let text_end = Pos2::new(line.min.x + MARGIN + text_w, line.max.y);
        let count = Rect::from_min_max(line.min, text_end);
        ui.record(id, WidgetKind::Label, &self.whole, count);
        if self.text != self.whole {
            Tooltip::new(self.whole).show_for(ui, count);
        }
        let Some(way) = self.way else {
            return false;
        };
        let x = match self.is_tall {
            true => all.min.x + MARGIN,
            false => text_end.x + FOOTER_GAP,
        };
        let room = all.max.x - MARGIN - x;
        let pad = 2.0 * style.spacing.button_padding.x;
        let shown = ui.painter().elide(&way, font, room - pad, Elide::Middle);
        let why = "Clears the search and shows what is selected.";
        let button = Button::new(shown).name("show selection");
        let button = button.tooltip(format!("{way}\n{why}")).takes_focus(false);
        let size = Vec2::new(button.desired_size(ui).x.min(room), FOOTER_H - 4.0);
        let at = Rect::from_min_size(Pos2::new(x, all.min.y + 2.0), size);
        button.tab_stop().at(at).show(ui).clicked
    }
}

/// The rest of `area`, where no row is.
fn below_the_rows(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    tree: Tree<'_>,
    selection: &Selection,
    area: Rect,
) {
    let rows = std::mem::take(&mut panel.rows_end);
    let rest = Rect::from_min_max(Pos2::new(area.min.x, rows.max(area.min.y)), area.max);
    ui.context_menu_for("hierarchy_empty_ctx", rest, |ui| {
        empty_menu(ui, panel, tree);
    });
    if !ui.contains_pointer(rest) {
        return;
    }
    let line = Rect::from_min_size(rest.min, Vec2::new(rest.width(), ROW_HEIGHT));
    let target = DropTarget::Folder(None);
    if carries_prefab(ui) {
        show_drop(ui, line, Some(DropMode::InsertAbove));
        if let Some(asset) = ui.dnd_drop_target::<DragAsset>(rest) {
            let path = with_slashes(&asset.path);
            let request = HierarchyRequest::DropPrefab { path, target };
            panel.requests.push(request);
        }
    } else if ui.ctx().dnd.holds::<DragRow>() {
        let changes = drop_in_folder(ui, panel, tree, selection, None);
        show_drop(ui, line, changes.as_ref().map(|_| DropMode::InsertAbove));
        if changes.is_some() && ui.dnd_drop_target::<DragRow>(rest).is_some() {
            panel.requests.extend(changes);
        }
    }
}

/// All that goes along when `source` is dragged.
fn taken_with<'a>(source: &'a Entity, selection: &'a Selection) -> &'a [Entity] {
    match selection.is_selected(*source) {
        true => selection.all(),
        false => std::slice::from_ref(source),
    }
}

/// What a drop of the row that is dragged into a folder asks for. None if it cannot go there.
fn drop_in_folder(
    ui: &Ui,
    panel: &HierarchyPanel,
    tree: Tree<'_>,
    selection: &Selection,
    parent: Option<Uuid>,
) -> Option<HierarchyRequest> {
    let folder = match *ui.ctx().dnd.peek::<DragRow>()? {
        DragRow::Folder(folder) => folder,
        DragRow::Entity(source) => {
            let target = DropTarget::Folder(parent);
            let can_go = panel.can_go(tree.scene, taken_with(&source, selection));
            return can_go.then_some(HierarchyRequest::Drop { source, target });
        }
    };
    let editor = tree.editor();
    let name = editor.folders().get(&folder)?.name.clone();
    if !editor.can_be_in(folder, parent) {
        return None;
    }
    let what = format!("Move Folder {name}");
    let change = OutlinerEdit::Folder(folder, Some(Folder { name, parent }));
    Some(HierarchyRequest::Outliner(vec![change], what))
}

/// What the fill of a selected or pointed row covers. It ends where the scroll bar begins:
/// under it, it would look as if it went on. Without a bar it goes to the edge of the panel.
fn fill_of(ui: &Ui, row: Rect, to_edge: bool) -> Rect {
    let end = match to_edge {
        true => ui.clip_rect().max.x.max(row.max.x),
        false => row.max.x,
    };
    Rect::from_min_max(row.min, Pos2::new(end, row.max.y))
}

/// Synthetic streamed-world row pinned above the entity tree (UE
/// Landscape-style): selectable, no chevron / rename / drag / visibility.
fn render_world_row(
    ui: &mut Ui,
    selection: &mut Selection,
    tree: Tree<'_>,
    name: &str,
    picking: bool,
) {
    let icons = tree.icons;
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
    let fill = fill_of(ui, row_rect, tree.to_edge);
    if is_selected {
        ui.painter().selected_row(fill, 0.0, &style);
    } else if resp.hovered {
        ui.painter().hovered_row(fill, 0.0, &style);
    }

    let center_y = 0.5 * (row_rect.min.y + row_rect.max.y);
    let icon_x = row_rect.min.x + icon_x(tree.has_arrows);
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
    let at = Pos2::new(icon_rect.max.x + ICON_GAP, center_y - text_h * 0.5);
    let room = row_rect.max.x - MARGIN - at.x;
    let shown = ui.painter().elide(name, size, room, Elide::Middle);
    if shown != name {
        ui.tooltip_for(row_rect, name);
    }
    ui.painter().text(at, &shown, size, color, None);

    if resp.clicked && !picking {
        selection.select_world();
    }
}

/// What a row says of its prefab has its own place at the end of it, before the eye.
const MARK_W: f32 = 18.0;

/// What a row says of its prefab.
fn draw_mark(
    ui: &mut Ui,
    icons: &HashMap<String, TextureId>,
    mark: Mark,
    at: Pos2,
    is_visible: bool,
) {
    let palette = ui.style().palette;
    let icon = |stem| icons.get(stem).copied();
    match mark {
        Mark::Trouble => {
            if let Some(tex) = icon("warning") {
                paint_icon(ui, tex, at, ICON_SIZE, own_colors(!is_visible));
            }
        }
        Mark::Changed => {
            ui.painter()
                .circle_filled(at, CHANGED_DOT * 0.5, palette.text_secondary);
        }
        Mark::Added => {
            if let Some(tex) = icon("add") {
                paint_icon(ui, tex, at, 12.0, palette.text_secondary);
            }
        }
    }
}

/// The names of the rows around `row`: more than are ever in sight.
fn names_beside(panel: &HierarchyPanel, tree: Tree<'_>, row: usize) -> Vec<String> {
    const NEAR: usize = 60;
    let rows = &panel.flat_rows;
    let near = row.saturating_sub(NEAR)..(row + NEAR + 1).min(rows.len());
    near.filter(|at| *at != row)
        .map(|at| rows[at].name(tree.scene, tree.editor()))
        .collect()
}

/// `path`: that of the row in the UI tree, while one is being recorded.
fn render_row(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    tree: Tree<'_>,
    selection: &mut Selection,
    to_selected: &[usize],
    row_idx: usize,
    path: Option<&str>,
) {
    let Tree {
        scene,
        icons,
        read_only,
        ..
    } = tree;
    let row = panel.flat_rows[row_idx];
    let VisibleRow {
        entity,
        id,
        depth,
        has_children,
        is_expanded,
        is_on_the_way,
        ..
    } = row;
    let RowLook {
        name,
        icon_stem,
        missing_parent,
        role,
    } = row.look(scene, tree.editor());
    let hidden = panel.flag_of(tree.editor(), Flag::Hidden, row_idx);
    let is_visible = hidden.is_none();
    let is_selected = entity.is_some_and(|it| selection.is_selected(it));
    let is_renaming = panel.renaming == Some(id);

    let width = ui.available().width();
    let row_rect = ui.allocate(Vec2::new(width, ROW_HEIGHT));
    let row_id = widget_id(&row);

    if let Some(path) = path {
        ui.name_next(path);
    }
    let row_resp = ui.interact(row_id, row_rect);
    // The row holds its parts and its menu, to the end of this function:
    // `Player/expand`, `Player/visible`, `Player/context/Delete`.
    ui.record_scope(row_id, WidgetKind::TreeNode, &name, row_rect, |node| {
        node.checked = entity.map(|_| is_selected)
    });
    let dragging = ui.ctx().dnd.is_dragging();

    // Selection / hover backgrounds — painted first so they sit behind the
    // row's guides, icons and text. Selected uses the preset-invariant
    // selection pair; hover stays neutral (never combined with selection).
    let style = ui.style();
    let mut fill = fill_of(ui, row_rect, tree.to_edge);
    if is_selected {
        // Two that are selected are two rows, not one block.
        let next = panel.flat_rows.get(row_idx + 1).and_then(|it| it.entity);
        if next.is_some_and(|it| selection.is_selected(it)) {
            fill.max.y -= 1.0;
        }
        ui.painter().selected_row(fill, 0.0, &style);
    } else if row_resp.hovered && !dragging && !is_renaming {
        ui.painter().hovered_row(fill, 0.0, &style);
    }

    // Whole-row drag source, same id as the row interact so a completed
    // drag can't double as a click. Chevron / eye presses re-claim the
    // active widget below, which disarms this source.
    if !read_only && !is_renaming {
        let what = match selection.count() {
            count if is_selected && count > 1 => format!("{count} Entities"),
            _ => name.clone(),
        };
        ui.dnd_drag_source(row_id, row_rect, what, || match entity {
            Some(entity) => DragRow::Entity(entity),
            None => DragRow::Folder(id),
        });
    }

    if tree.ring == Some(id) && !is_renaming {
        ui.painter()
            .row_focus_ring(fill, style.rounding.small, &style);
    }

    draw_tree_guides(ui, row_rect, depth, row_idx, to_selected);

    let left = row_rect.min.x;
    let indent = depth as f32 * INDENT;
    let center_y = 0.5 * (row_rect.min.y + row_rect.max.y);

    // Chevron column — reserved in all rows as soon as one has an arrow, so that the icons
    // align. The arrow is small, but what a click hits is as high as the row.
    let chevron_rect = Rect::from_center_size(
        Pos2::new(left + indent + COL_PAD, center_y),
        Vec2::new(24.0, ROW_HEIGHT),
    );
    if has_children {
        ui.name_next("expand");
        let ch_id = row_id.with("chevron");
        let ch_resp = ui.interact(ch_id, chevron_rect);
        let does = if is_expanded { "Close" } else { "Open" };
        let says = format!("{does} {name}");
        if let Some(node) = ui.record(ch_id, WidgetKind::Toggle, &says, chevron_rect) {
            node.checked = Some(is_expanded);
            node.enabled = !is_on_the_way;
        }
        let center = chevron_rect.center();
        let s = 3.5;
        let color = if is_on_the_way {
            style.palette.text_disabled
        } else if ch_resp.hovered {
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

        // The search holds it open, and what was open before is for after it.
        if ch_resp.clicked && !is_on_the_way {
            if is_expanded {
                panel.expanded.remove(&id);
            } else {
                panel.expanded.insert(id);
            }
        }
    }

    // Entity icon: SVG texture when uploaded, faint dot fallback otherwise.
    // A plain mesh is what most rows are: paler, so that the few others stand out.
    let is_plain = icon_stem == icon_of("MeshRenderer") && role.prefab.is_none();
    let tint = match is_plain && is_visible && !is_selected && !row_resp.hovered {
        true => own_colors(false).with_alpha(0.65),
        false => own_colors(!is_visible),
    };
    let icon_x = left + indent + icon_x(tree.has_arrows);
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

    let lost = missing_parent.map(|it| format!("Its parent “{it}” is not in this scene"));
    let mark = match &lost {
        Some(_) => Some(Mark::Trouble),
        // What a script made while the game runs is nothing that somebody added.
        None => role.mark().filter(|it| !(read_only && *it == Mark::Added)),
    };
    let mark_says = mark.and_then(|_| lost.or_else(|| role.tip()));
    let locked = panel.flag_of(tree.editor(), Flag::Locked, row_idx);
    let keys = [(Flag::Locked, locked), (Flag::Hidden, hidden)];
    // One that is on is always there. The same open eye in each row says nothing: it is there
    // to click, in the row that is pointed at. Neither is there beside the field of a new name.
    let is_pointed_at = ui.contains_pointer(row_rect) && !dragging && !read_only;
    let label_x = icon_rect.max.x + ICON_GAP;
    // Of a narrow panel the lock has the place of the eye, where it is on and the eye is not.
    let has_lock = tree.is_wide || locked.is_some() && hidden.is_none();
    let has_eye = tree.is_wide || !has_lock;
    let is_shown = |by: Option<usize>| by.is_some() || is_pointed_at;

    if is_renaming {
        // From where the name is to the end of the row: a long name has all the room.
        let edit_right = row_rect.max.x - RENAME_GAP;
        let edit_rect = Rect::from_min_max(
            Pos2::new(label_x - RENAME_PAD, row_rect.min.y),
            Pos2::new(edit_right.max(label_x + 40.0), row_rect.max.y),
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
                    .width(edit_rect.width())
                    .height(ROW_HEIGHT)
                    .request_focus(request_focus)
                    .show_full(ui)
            },
        );
        if out.submitted {
            panel.commit_rename(scene, tree.editor(), &row);
        } else if out.cancelled {
            panel.renaming = None;
        } else if !out.focused && !request_focus {
            panel.commit_rename(scene, tree.editor(), &row);
        }
    } else {
        // Of several, the first is the one that the Inspector and the gizmo go by.
        let is_one_of_more = is_selected && selection.primary() != entity;
        let color = if !is_visible || role.is_part && !is_selected {
            style.palette.text_secondary
        } else if is_selected {
            style.palette.selection_text
        } else {
            style.palette.text
        };
        let family = match is_selected && !is_one_of_more {
            true => FontFamily::Medium,
            false => FontFamily::Ui,
        };
        let size = style.fonts.body;
        let flags = row_rect.max.x - tree.flags_width();
        let end = flags - if mark.is_some() { MARK_W } else { NAME_END };
        let room = end - label_x;
        let mut painter = ui.painter();
        let mut width = |text: &str| painter.measure_text_family(text, size, None, family).x;
        let shown = if width(&name) <= room {
            name.clone()
        } else {
            let near = names_beside(panel, tree, row_idx);
            shorter_name(&name, &near, room, |it| letter_width(it, &mut width))
        };
        let text_h = painter.measure_text(&shown, size, None).y;
        let at = Pos2::new(label_x, center_y - text_h * 0.5);
        // Left of the keys, which say something themselves.
        let says = Rect::from_min_max(row_rect.min, Pos2::new(flags, row_rect.max.y));
        let has_ring = tree.ring == Some(id);
        if has_ring || ui.contains_pointer(says) && !dragging {
            let whole = (shown != name).then(|| name.clone());
            let tip: Vec<String> = whole.into_iter().chain(mark_says).collect();
            match tip.is_empty() {
                true => {}
                // Who goes through the rows with the keys reads it at once.
                false if has_ring => {
                    Tooltip::new(tip.join("\n")).show_focused(ui, row_rect);
                }
                false => ui.tooltip_for(row_rect, &tip.join("\n")),
            }
        }
        // While something is searched for, what was found is what stands out: the rest of
        // a name, and the rows that only lead to one, are paler.
        let rest = match panel.filter_active && !is_selected {
            true => style.palette.text_secondary,
            false => color,
        };
        let wanted = if panel.filter_active {
            panel.search_text.as_str()
        } else {
            ""
        };
        marked_text_family(ui, at, &shown, wanted, size, rest, family);
        if let Some(mark) = mark {
            let x = flags - MARK_W * 0.5;
            draw_mark(ui, icons, mark, Pos2::new(x, center_y), is_visible);
        }
    }

    let is_there = |flag| match flag {
        Flag::Hidden => has_eye,
        Flag::Locked => has_lock,
    };
    for (flag, now) in keys.into_iter().filter(|_| !is_renaming) {
        if !is_there(flag) {
            continue;
        }
        let by = now.map(|by| (by == row_idx, panel.flat_rows[by]));
        if flag_button(ui, tree, row_id, row_rect, flag, by, is_shown(now)) {
            let is_on = tree.editor().has(flag, id);
            let request = set_flag(tree, selection, &row, flag, !is_on);
            panel.requests.push(request);
        }
    }

    // ─── row-wide interactions ────────────────────────────────────────
    match entity {
        Some(entity) => {
            use_entity_row(
                ui, panel, tree, selection, &row, entity, &role, row_rect, &row_resp,
            );
        }
        None => use_folder_row(ui, panel, tree, selection, &row, row_rect, &row_resp),
    }
    if !read_only {
        open_under_drag(ui, panel, &row, row_rect);
    }
    ui.end_scope();
}

#[allow(clippy::too_many_arguments)]
fn use_entity_row(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    tree: Tree<'_>,
    selection: &mut Selection,
    row: &VisibleRow,
    entity: Entity,
    role: &Role,
    rect: Rect,
    resp: &Response,
) {
    let scene = tree.scene;
    if panel.picking && resp.clicked {
        panel.picked = Some(entity);
    } else if panel.renaming != Some(row.id) && resp.clicked {
        let is_down = |key| ui.ctx().input.modifiers.contains(key);
        let (ctrl, shift) = (is_down(Modifiers::CTRL), is_down(Modifiers::SHIFT));
        panel.click_row(selection, entity, ctrl, shift);
    }
    if tree.read_only {
        return;
    }
    if resp.double_clicked(ui) && !panel.picking {
        panel.start_rename(row.id, shown_name(scene, entity));
    }
    // The menu is about what is selected, so that is what somebody points at.
    let menu_at = context_menu_opens(ui, rect);
    if menu_at.is_some() && !selection.is_selected(entity) {
        panel.click_row(selection, entity, false, false);
    }
    context_menu_at(ui, ("hierarchy_ctx", entity.id() as u64), menu_at, |ui| {
        row_menu(ui, panel, tree, selection, (entity, role), row);
    });
    handle_drop_of_prefab(ui, panel, scene, (entity, row.id), rect);
    handle_drag_drop(ui, panel, scene, selection, (entity, row.id), rect);
}

/// A click opens and closes a folder: it is nothing that can be selected.
fn use_folder_row(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    tree: Tree<'_>,
    selection: &mut Selection,
    row: &VisibleRow,
    rect: Rect,
    resp: &Response,
) {
    let id = row.id;
    // The second click of a double-click would undo the first one.
    let is_click = resp.clicked && !resp.double_clicked(ui);
    if resp.clicked {
        panel.cursor = Some(id);
    }
    if is_click && panel.renaming != Some(id) && !panel.expanded.remove(&id) {
        panel.expanded.insert(id);
    }
    if tree.read_only {
        return;
    }
    let menu_at = context_menu_opens(ui, rect);
    context_menu_at(ui, ("hierarchy_folder_ctx", id), menu_at, |ui| {
        folder_menu(ui, panel, tree, selection, id);
    });
    if !ui.contains_pointer(rect) {
        return;
    }
    if carries_prefab(ui) {
        show_drop(ui, rect, Some(DropMode::MakeChild));
        if let Some(asset) = ui.dnd_drop_target::<DragAsset>(rect) {
            panel.expanded.insert(id);
            panel.requests.push(HierarchyRequest::DropPrefab {
                path: with_slashes(&asset.path),
                target: DropTarget::Folder(Some(id)),
            });
        }
    } else if ui
        .ctx()
        .dnd
        .peek::<DragRow>()
        .is_some_and(|it| *it != DragRow::Folder(id))
    {
        let request = drop_in_folder(ui, panel, tree, selection, Some(id));
        show_drop(ui, rect, request.as_ref().map(|_| DropMode::MakeChild));
        if request.is_some() && ui.dnd_drop_target::<DragRow>(rect).is_some() {
            panel.expanded.insert(id);
            panel.requests.extend(request);
        }
    }
}

fn folder_menu(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    tree: Tree<'_>,
    selection: &mut Selection,
    folder: Uuid,
) {
    let editor = tree.editor();
    if ui.menu_item("New Subfolder") {
        panel.add_folder(tree.scene, editor, Some(folder), &[]);
    }
    ui.separator();
    if ui.menu_item("Rename") {
        panel.start_rename(folder, folder_name(editor, folder).to_string());
    }
    if ui.menu_item("Remove Folder (Keep Contents)") {
        panel.delete_folder(tree.scene, tree.roots, folder);
    }
    ui.separator();
    let is_inside = |it: &&Entity| {
        let its = tree.scene.id_of(**it).and_then(|id| editor.folder_of(id));
        editor.way_up(its).any(|it| it == folder)
    };
    let inside: Vec<Entity> = tree
        .roots
        .order()
        .iter()
        .filter(is_inside)
        .copied()
        .collect();
    let why = inside.is_empty().then_some("The folder is empty");
    if ui.menu_item_blocked("Select Contents", None, why) {
        selection.clear();
        inside.iter().for_each(|it| selection.add(*it));
        panel.selected_in_tree(selection);
    }
}

/// Marks a row, or all that is selected if it is that.
fn set_flag(
    tree: Tree<'_>,
    selection: &Selection,
    row: &VisibleRow,
    flag: Flag,
    on: bool,
) -> HierarchyRequest {
    let is_selected = row.entity.is_some_and(|it| selection.is_selected(it));
    let name = row.name(tree.scene, tree.editor());
    match is_selected {
        true => flag_selected(tree, selection, flag, on, name),
        false => flag_these(vec![row.id], flag, on, name),
    }
}

/// Marks all that is selected. `name`: of the one that it was asked of.
fn flag_selected(
    tree: Tree<'_>,
    selection: &Selection,
    flag: Flag,
    on: bool,
    name: String,
) -> HierarchyRequest {
    let ids = selection.all().iter();
    let ids = ids.filter_map(|it| tree.scene.id_of(*it));
    flag_these(ids.collect(), flag, on, name)
}

fn flag_these(ids: Vec<Uuid>, flag: Flag, on: bool, name: String) -> HierarchyRequest {
    let verb = match (flag, on) {
        (Flag::Hidden, true) => "Hide",
        (Flag::Hidden, false) => "Show",
        (Flag::Locked, true) => "Lock",
        (Flag::Locked, false) => "Unlock",
    };
    let what = label(verb, ids.len(), Some(name));
    let changes = ids.into_iter().map(|id| OutlinerEdit::Flag(flag, id, on));
    HierarchyRequest::Outliner(changes.collect(), what)
}

/// Why something cannot be cut, copied in place or deleted.
const STAYS: &str = "The root of a prefab stays: all of the prefab is below it";

fn nothing_copied(panel: &HierarchyPanel) -> Option<&'static str> {
    (!panel.can_paste).then_some("Nothing copied")
}

/// What can be done with the selection, where `entity` with this role is the row that was clicked.
fn row_menu(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    tree: Tree<'_>,
    selection: &Selection,
    (entity, role): (Entity, &Role),
    row: &VisibleRow,
) {
    let Tree {
        scene,
        roots,
        keymap,
        ..
    } = tree;
    let key = |action| keymap.chord_label(action).unwrap_or_default();
    let parent_of = |entity| parent_of(scene.world(), entity);
    // What is only ever for one is not there with several.
    let is_one = selection.all().len() == 1;
    let can_go = panel.can_go(scene, selection.all());
    let stays = (!can_go).then_some(STAYS);
    let mut ask = None;
    if ui.menu_item_blocked("Cut", Some(&key(Action::CUT)), stays) {
        ask = Some(HierarchyRequest::Cut);
    }
    if ui.menu_item_shortcut("Copy", key(Action::COPY), true) {
        ask = Some(HierarchyRequest::Copy);
    }
    if ui.menu_item_blocked("Paste", Some(&key(Action::PASTE)), nothing_copied(panel)) {
        ask = Some(HierarchyRequest::Paste(Some(entity)));
    }
    if ui.menu_item_blocked("Duplicate", Some(&key(Action::DUPLICATE)), stays) {
        ask = Some(HierarchyRequest::Duplicate);
    }
    ui.separator();
    let id = row_id(scene, entity);
    if is_one {
        let keys = key(Action::RENAME_OBJECT);
        if ui.menu_item_shortcut("Rename", keys, true) {
            panel.start_rename(id, shown_name(scene, entity));
        }
        ui.separator();
        if ui.menu_item("Add Empty Child") {
            ask = Some(HierarchyRequest::AddEmpty(Some(entity)));
        }
        // In a prefab all stays below its root.
        let above = parent_of(entity).map(|parent| !panel.in_prefab || parent_of(parent).is_some());
        let why = match above {
            _ if role.is_part => Some("It is a part of a prefab. Open the prefab to move it"),
            None => Some("Already at the top"),
            Some(false) => Some("All of a prefab is below its root"),
            Some(true) => None,
        };
        if ui.menu_item_blocked("Unparent", None, why) {
            ask = Some(HierarchyRequest::Unparent(entity));
        }
    }
    if !panel.in_prefab {
        // A folder is for what is at the top of the tree.
        let ids = selection.all().iter().map(|it| match parent_of(*it) {
            Some(_) => None,
            None => scene.id_of(*it),
        });
        let ids: Option<Vec<Uuid>> = ids.collect();
        let why = "Folders are for entities without a parent. Unparent it first";
        let why = ids.is_none().then_some(why);
        if ui.menu_item_blocked("Move to New Folder", None, why) {
            let editor = roots.editor();
            panel.add_folder(
                scene,
                editor,
                editor.folder_of(id),
                &ids.unwrap_or_default(),
            );
        }
    }
    // What changes the scene is above, and how one sees it below.
    if is_one || !panel.in_prefab {
        ui.separator();
    }
    if ui.menu_item_shortcut("Frame", key(Action::FOCUS_SELECTION), true) {
        ask = Some(HierarchyRequest::Focus);
    }
    // What the eye and the lock of the row do, for somebody who has not found them.
    for (flag, off, on, key) in [
        (
            Flag::Hidden,
            "Hide in Editor",
            "Show in Editor",
            key(Action::TOGGLE_HIDDEN),
        ),
        (Flag::Locked, "Lock", "Unlock", String::new()),
    ] {
        let is_on = roots.editor().has(flag, id);
        if ui.menu_item_shortcut(if is_on { on } else { off }, key, true) {
            ask = Some(set_flag(tree, selection, row, flag, !is_on));
        }
    }
    if is_one {
        ui.separator();
        ask = prefab_items(ui, scene, entity, role).or(ask);
    }
    // Nothing to open: nothing about it in the menu.
    let has_children = |it: &Entity| !children_of(scene.world(), *it).is_empty();
    if selection.all().iter().any(has_children) {
        ui.separator();
        if let Some(open) = expand_items(ui, "Children", true) {
            panel.expand_all(scene, selection.all(), open);
        }
    }
    ui.separator();
    // It says what goes: a menu may be open far from its row.
    let what = match selection.all() {
        [one] => shown_name(scene, *one),
        all => format!("{} Entities", all.len()),
    };
    ui.name_next("Delete");
    let keys = key(Action::DELETE);
    if ui.menu_item_danger(format!("Delete {what}"), Some(&keys), stays) {
        ask = Some(HierarchyRequest::Delete);
    }
    panel.requests.extend(ask);
}

/// What the menu of one entity has about prefabs.
fn prefab_items(
    ui: &mut Ui,
    scene: SceneView<'_>,
    entity: Entity,
    role: &Role,
) -> Option<HierarchyRequest> {
    let mut ask = None;
    if let Some(prefab) = &role.prefab {
        // A variant opens without the prefab that it is made from.
        let is_there = !role.trouble.as_ref().is_some_and(|it| it.path() == prefab);
        let why = (!is_there).then_some("The file of the prefab is not there");
        if ui.menu_item_blocked("Open Prefab", None, why) {
            ask = Some(HierarchyRequest::OpenPrefab(prefab.clone()));
        }
    }
    let create = match role.prefab {
        Some(_) => "Create Prefab Variant\u{2026}",
        None => "Create Prefab\u{2026}",
    };
    ui.name_next(create.trim_end_matches('\u{2026}'));
    // Of what none can be made, the answer says why.
    if ui.menu_item(create) {
        ask = Some(HierarchyRequest::CreatePrefab(entity));
    }
    if role.prefab.is_some() && !role.is_part {
        let id = scene.id_of(entity).filter(|_| role.trouble.is_none());
        let broken = "Something in it could not be loaded, and would be lost";
        if ui.menu_item_blocked("Unlink Prefab", None, id.is_none().then_some(broken)) {
            ask = id.map(HierarchyRequest::Unlink);
        }
    }
    ask
}

fn expand_items(ui: &mut Ui, what: &str, can: bool) -> Option<bool> {
    let why = (!can).then_some("There is nothing in the scene");
    let mut item = |verb| ui.menu_item_blocked(format!("{verb} {what}"), None, why);
    let open = item("Expand").then_some(true);
    let close = item("Collapse").then_some(false);
    open.or(close)
}

/// Where there is no row.
fn empty_menu(ui: &mut Ui, panel: &mut HierarchyPanel, tree: Tree<'_>) {
    if ui.menu_item("Add Empty Entity") {
        panel.requests.push(HierarchyRequest::AddEmpty(None));
    }
    if !panel.in_prefab && ui.menu_item("New Folder") {
        panel.add_folder(tree.scene, tree.editor(), None, &[]);
    }
    let key = tree.keymap.chord_label(Action::PASTE).unwrap_or_default();
    if ui.menu_item_blocked("Paste", Some(&key), nothing_copied(panel)) {
        panel.requests.push(HierarchyRequest::Paste(None));
    }
    ui.separator();
    let hidden = tree.editor().flagged(Flag::Hidden);
    let why = hidden.is_empty().then_some("Nothing is hidden");
    if ui.menu_item_blocked("Show All Hidden", None, why) {
        let show = |id: &Uuid| OutlinerEdit::Flag(Flag::Hidden, *id, false);
        let request =
            HierarchyRequest::Outliner(hidden.iter().map(show).collect(), "Show All".into());
        panel.requests.push(request);
    }
    ui.separator();
    let roots = tree.roots.order();
    if let Some(open) = expand_items(ui, "All", !roots.is_empty()) {
        panel.expand_all(tree.scene, roots, open);
        for folder in tree.editor().folders().keys() {
            match open {
                true => _ = panel.expanded.insert(*folder),
                false => _ = panel.expanded.remove(folder),
            }
        }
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
            target: DropTarget::Row(entity, mode),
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
        }
        None => {
            let danger = style.palette.danger;
            ui.painter().rect_stroke(row, round, edge, danger);
        }
    }
}

fn handle_drag_drop(
    ui: &mut Ui,
    panel: &mut HierarchyPanel,
    scene: SceneView<'_>,
    selection: &Selection,
    (entity, id): (Entity, Uuid),
    row_rect: Rect,
) {
    let Some(&dragged) = ui.ctx().dnd.peek::<DragRow>() else {
        return;
    };
    if dragged == DragRow::Entity(entity) || !ui.contains_pointer(row_rect) {
        return;
    }
    let DragRow::Entity(source) = dragged else {
        // Folders come before all else, in the order of their names.
        show_drop(ui, row_rect, None);
        return;
    };
    let mouse_y = ui.ctx().input.pointer_pos.map(|p| p.y).unwrap_or(0.0);
    let mode = panel.calculate_drop_mode(mouse_y, row_rect.min.y, row_rect.max.y);
    let sources = taken_with(&source, selection);
    let is_valid = panel.is_valid_drop(scene, sources, entity, mode);
    show_drop(ui, row_rect, is_valid.then_some(mode));
    if is_valid && ui.dnd_drop_target::<DragRow>(row_rect).is_some() {
        let target = DropTarget::Row(entity, mode);
        let request = HierarchyRequest::Drop { source, target };
        panel.requests.push(request);
        if mode == DropMode::MakeChild {
            panel.expanded.insert(id);
        }
    }
}

/// Opens a closed row when something is held over it for half a second.
fn open_under_drag(ui: &Ui, panel: &mut HierarchyPanel, row: &VisibleRow, rect: Rect) {
    let is_over = ui.ctx().dnd.holds::<DragRow>() && ui.contains_pointer(rect);
    if !is_over || !row.has_children || row.is_expanded {
        if panel.drag_hover == Some(row.id) {
            panel.drag_hover = None;
            panel.drag_hover_start = None;
        }
        return;
    }
    let start = match panel.drag_hover_start {
        Some(start) if panel.drag_hover == Some(row.id) => start,
        _ => {
            panel.drag_hover = Some(row.id);
            *(panel.drag_hover_start).insert(crate::engine::utils::clock::now())
        }
    };
    if crate::engine::utils::clock::elapsed(start) > Duration::from_millis(500) {
        panel.expanded.insert(row.id);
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

/// The eye, or the lock left of it. `by`: the row that is marked, and whether it is this one or
/// one that it is under. Returns whether it was clicked.
fn flag_button(
    ui: &mut Ui,
    tree: Tree<'_>,
    row_id: Id,
    row_rect: Rect,
    flag: Flag,
    by: Option<(bool, VisibleRow)>,
    is_shown: bool,
) -> bool {
    let is_marked = by.is_some();
    let own = by.is_some_and(|(own, _)| own);
    // What the row above it says holds for this one, whatever this one says.
    let is_live = !tree.read_only && (own || !is_marked);
    // Off, on, and what each of them says.
    let (name, column, stems, off, on, marked) = match flag {
        Flag::Hidden => (
            "visible",
            0.5,
            ["visible", "hidden"],
            "Hide in editor",
            "Show in editor",
            "Hidden",
        ),
        Flag::Locked => (
            "locked",
            if tree.is_wide { 1.5 } else { 0.5 },
            ["unlock", "lock"],
            "Lock",
            "Unlock",
            "Locked",
        ),
    };
    let at = Pos2::new(row_rect.max.x - FLAG_WIDTH * column, row_rect.center().y);
    let rect = Rect::from_center_size(at, Vec2::new(FLAG_WIDTH, ROW_HEIGHT));
    let id = row_id.with(name);
    // What a click does, or why it does nothing.
    let says = match by {
        Some((true, _)) => on.to_string(),
        Some((_, by)) => format!("{marked} by {}", by.name(tree.scene, tree.editor())),
        None => off.to_string(),
    };
    ui.name_next(name);
    // While nothing can be edited, a click there is one on the row.
    let resp = (!tree.read_only).then(|| ui.interact(id, rect));
    if let Some(node) = ui.record(id, WidgetKind::Toggle, &says, rect) {
        node.checked = Some(is_marked == (flag == Flag::Locked));
        node.enabled = is_live;
    }

    if !is_shown {
        return false;
    }
    let is_hovered = resp.as_ref().is_some_and(|resp| resp.hovered);
    let palette = ui.style().palette;
    // What an entity has from the row above it is paler than what is its own.
    let tint = match own || !is_marked && is_hovered {
        true => palette.text,
        false if is_marked => palette.text_secondary.with_alpha(0.6),
        false => palette.text_secondary,
    };
    if let Some(&tex) = tree.icons.get(stems[usize::from(is_marked)]) {
        paint_icon(ui, tex, at, ICON_SIZE, tint);
    }
    if is_hovered {
        // Below its name: the key, or what it is for.
        let more = match (flag, by) {
            (_, Some((false, _))) => None,
            (Flag::Hidden, _) => tree.keymap.chord_label(Action::TOGGLE_HIDDEN),
            (Flag::Locked, None) => Some("A click in the viewport does not select it".into()),
            (Flag::Locked, Some(_)) => None,
        };
        let tip = Tooltip::new(says);
        let tip = match more {
            Some(more) => tip.meta(more),
            None => tip,
        };
        tip.show_for(ui, rect);
    }
    is_live && resp.is_some_and(|resp| resp.clicked)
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
    let x_hook_end = left + depth as f32 * INDENT + COL_PAD - 6.0;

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
    tree: Tree<'_>,
    selection: &Selection,
) {
    // Don't fire while any text field (search / rename / console) has focus.
    let focused = ui.ctx().memory.focused_widget;
    if focused.is_some_and(|it| it != tree_id()) {
        return;
    }
    let scene = tree.scene;
    // The other ones are the host's, which reads the same presses after this pass.
    let pressed = tree.keymap.pressed(&ui.ctx().input, Context::Global);
    let is_pressed = |wanted: Action| pressed.iter().any(|(_, action)| *action == wanted);
    let Some(entity) = selection.primary() else {
        return;
    };
    if is_pressed(Action::RENAME_OBJECT) {
        panel.start_rename(row_id(scene, entity), shown_name(scene, entity));
    }
    if is_pressed(Action::TOGGLE_HIDDEN) {
        // As the eye of its row: all that is selected goes the way of the first.
        let id = row_id(scene, entity);
        let is_on = tree.editor().has(Flag::Hidden, id);
        let name = shown_name(scene, entity);
        let request = flag_selected(tree, selection, Flag::Hidden, !is_on, name);
        panel.requests.push(request);
    }
}
