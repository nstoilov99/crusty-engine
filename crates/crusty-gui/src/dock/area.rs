use std::collections::HashMap;

use crate::context::{Context, CursorIcon, Direction, Ui, UiOptions};
use crate::dock::tree::{DockNode, DropTarget, Leaf, Split, SplitDirection, TabId};
use crate::id::Id;
use crate::input::Key;
use crate::math::{Color, Pos2, Rect, Rounding, Vec2};
use crate::paint::{PaintCmd, RectShape, TextureId, scale_alpha};
use crate::text::{Elide, TextRenderer};
use crate::widgets::{Button, Popup, SelectableValue, show_tooltip_for, splitter_color};

/// The room between two panels, which a splitter fills.
pub const SPLITTER_THICKNESS: f32 = 5.0;
/// What a panel with no minimum width of its own keeps beside one that has.
const MIN_LEAF_WIDTH: f32 = 48.0;
const SPLITTER_HIT_PADDING: f32 = 2.0;
const DRAG_ACTIVATION_PX: f32 = 4.0;
/// What a click on the cross of a tab has to hit, which is more than is drawn.
const CLOSE_BUTTON_W: f32 = 22.0;
/// From it to the end of the tab.
const CLOSE_INSET: f32 = 3.0;
/// Before the name of a tab, and after it. Where tabs can be closed, the room of the cross is
/// after the name instead, always: it never lies over a letter.
const TAB_PAD: f32 = 12.0;
const TAB_ICON: f32 = 16.0;
const TAB_ICON_GAP: f32 = 6.0;
/// The dot of a tab with unsaved changes. It is between the name and the cross, so that it is
/// still there for somebody who is about to close the tab.
const DIRTY_DOT: f32 = 6.0;
/// Before it in a list, and in a tab without a cross.
const DIRTY_GAP: f32 = 5.0;
/// Before it where the cross follows, whose own edge keeps it away.
const DIRTY_BESIDE_CROSS: f32 = 3.0;
/// How strong the icons of the tabs behind are: that of the one in front stands out.
const ICON_BEHIND: f32 = 0.6;
/// Before the first tab of a bar, and between two.
const BAR_PAD: f32 = 6.0;
const TAB_GAP: f32 = 4.0;
/// What the host puts after the tabs, or at the end of the bar.
const BAR_END: f32 = 34.0;
/// The same for the host's button behind the last tab of the strip.
const STRIP_END: f32 = 32.0;
/// A full bar cuts names to this, but no shorter one. Then the last tabs go into the list
/// behind [`MORE_W`].
const NAME_LEAST: f32 = 160.0;
/// The button with the list of the tabs that a bar has no room for: "12 more".
const MORE_W: f32 = 76.0;

/// Persistent dock state — drag-in-progress info that has to survive
/// across frames. Construct once in your app, pass `&mut` to
/// [`DockArea::new`] each frame.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Default)]
pub struct DockState {
    #[cfg_attr(feature = "serde", serde(skip))]
    drag: Option<DragState>,
    /// The tab whose leaf was most recently clicked (tab bar or body).
    /// Hosts use this for "focused panel" logic — e.g. which viewport's
    /// scene is active. Cleared automatically if the tab leaves the tree.
    #[cfg_attr(feature = "serde", serde(default))]
    pub focused_tab: Option<TabId>,
    /// The leaf with this tab has the whole dock to itself; the others keep
    /// their places for when this is `None` again. Cleared automatically if
    /// the tab leaves the tree, and not persisted.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub maximized: Option<TabId>,
}

impl DockState {
    /// True while a tab is held down or moved, in its bar or just out of it.
    pub fn is_dragging_tab(&self) -> bool {
        self.drag.is_some()
    }

    /// The height to give [`DockArea::strip`] for bars of `tab_bar_h`: none
    /// while the tabs of the [`Leaf::strip`] are hidden, or another leaf has
    /// the whole dock ([`DockState::maximized`]).
    pub fn strip_height(&self, root: &DockNode, tab_bar_h: f32) -> f32 {
        let full = self.maximized.as_ref();
        let full = full.filter(|tab| root.contains_tab(tab));
        match root.strip_leaf() {
            Some(leaf) if leaf.tabs_hidden => 0.0,
            Some(leaf) if full.is_some_and(|full| !leaf.tabs.contains(full)) => 0.0,
            _ => tab_bar_h,
        }
    }
}

struct DragState {
    /// The tab the user picked up.
    tab_id: TabId,
    pointer_start: Pos2,
    pointer_now: Pos2,
    /// True once the pointer has moved past the activation threshold —
    /// no preview / drop zones until then, so a pure click still works
    /// for switching active tabs.
    activated: bool,
    /// Recomputed each frame by `draw_tabs`: true while the pointer is still
    /// inside the dragged tab's own tab bar. In that state the drag reorders
    /// tabs (browser-style); once it leaves the bar the tab tears off.
    home_bar: bool,
}

#[derive(Clone)]
struct DropCandidate {
    target: DropTarget,
    target_rect: Rect,
    /// `None` = pointer is over the panel but not over any specific
    /// compass button or its tab bar. Compass still renders so the user
    /// can see their options; drop on release is a no-op.
    zone: Option<DropZone>,
    /// The tab may join the leaf's tabs ([`DockArea::can_join`]).
    joins: bool,
    /// True if the active drop is the panel's tab bar (visual
    /// distinction; still adds the tab to the leaf — same as `Center`).
    via_tab_bar: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DropZone {
    Center,
    North,
    South,
    East,
    West,
}

/// An incoming tab being dragged from *outside* this dock — e.g. a panel
/// that was torn off into its own OS window and is now being dragged back
/// over the main window. The host translates the global cursor into this
/// dock's local space and feeds it here so the normal 5-way drop zones
/// light up; on `released` over a zone the tab is re-inserted into the tree.
#[derive(Clone)]
pub struct ExternalDrag {
    pub tab_id: TabId,
    /// Cursor position in this dock's local coordinate space.
    pub pointer: Pos2,
    /// Cursor offset (window-local) where the source window was grabbed, so the
    /// translucent decorator preview sits under the cursor the same way the
    /// source window's title strip did. `Vec2::ZERO` is a sensible default.
    pub grab: Vec2,
    /// True on the frame the external drag is released (dropped).
    pub released: bool,
    /// Force a re-dock on release regardless of where the pointer is (used
    /// when a floating window is *closed* and we must put its tab back rather
    /// than lose it). Normal drags require releasing on a compass target.
    pub force: bool,
    /// Draw the translucent decorator card under the cursor. `false` when a
    /// real "decorator window" (Unreal-style) is following the cursor instead,
    /// so we still light up this dock's compass but don't double-draw the card.
    pub ghost: bool,
}

/// A tab that was just dragged out of the dock (off the window edge). The
/// host should spawn an OS window hosting this panel near `pointer`.
#[derive(Clone)]
pub struct DetachedTab {
    pub tab: TabId,
    /// Last in-window cursor position before the tab left the window.
    pub pointer: Pos2,
}

/// Per-leaf tab-bar geometry reported each frame so the host can place
/// trailing widgets (e.g. a "+" new-tab button) after the last tab.
#[derive(Clone)]
pub struct TabBarSlot {
    /// First tab of the leaf, identifying which leaf this bar belongs to.
    /// `None` for the [`Leaf::strip`] while it has no tabs.
    pub anchor: Option<TabId>,
    /// The bar of the [`Leaf::strip`].
    pub strip: bool,
    /// X just past the last tab — where a trailing widget should start.
    pub end_x: f32,
    /// The full tab-bar rect of the leaf.
    pub bar_rect: Rect,
    /// The keyboard is at its tabs.
    pub has_keys: bool,
    /// The tabs that have no room in it. [`DockArea::show_in`] has a button for them.
    hidden: Vec<TabId>,
}

/// What [`DockArea::show`] reports back to the host after a frame.
#[derive(Default)]
pub struct DockResponse {
    /// A tab was torn off the window edge this frame (already removed from
    /// the tree). Spawn an OS window for it.
    pub detached: Option<DetachedTab>,
    /// An [`ExternalDrag`] was committed into the tree this frame. The host
    /// can close the source OS window.
    pub docked: bool,
    /// A tab's × close button was clicked. The tree is *not* mutated — the
    /// host decides (veto point) and calls [`DockNode::close_tab`] to accept.
    pub close_requested: Option<TabId>,
    /// A tab was right-clicked this frame, and the place below it where the
    /// host can open a context menu.
    pub tab_right_clicked: Option<(TabId, Pos2)>,
    /// One entry per leaf: where its tab bar ends, for trailing widgets.
    pub tab_bar_slots: Vec<TabBarSlot>,
    /// The panel with the text field that somebody types in.
    pub typing_in: Option<TabId>,
    /// The tab under the pointer whose name is cut, and that name.
    cut_tab: Option<(Rect, String)>,
}

/// Per-show options threaded through layout, so tab geometry (width math in
/// render, reorder, and drop-caret paths) stays consistent everywhere.
struct LayoutOpts<'t> {
    titles: Option<&'t HashMap<TabId, String>>,
    icons: Option<&'t HashMap<TabId, TextureId>>,
    tab_bar_h: f32,
    min_tab_width: f32,
    close_buttons: bool,
    dirty_tabs: Option<&'t std::collections::HashSet<TabId>>,
    dirty_color: Color,
    min_panel_width: Option<&'t dyn Fn(&str) -> f32>,
    strip: Option<Rect>,
    strip_tab_place: Option<usize>,
    menu_tab: Option<&'t str>,
    work_tab: Option<&'t str>,
    can_join: Option<&'t dyn Fn(&str, Option<&str>) -> bool>,
    /// [`DockState::maximized`].
    maximized: Option<TabId>,
}

impl LayoutOpts<'_> {
    /// Where the tab bar of `leaf` is, when that is not in the leaf.
    fn strip_of(&self, leaf: &Leaf) -> Option<Rect> {
        self.strip.filter(|r| leaf.strip && r.height() > 0.0)
    }

    /// The tab bar of `leaf`, which is laid out in `rect`: no height while it
    /// is hidden, so that nothing is dropped on it.
    fn tab_bar(&self, leaf: &Leaf, rect: Rect) -> Rect {
        self.strip_of(leaf).unwrap_or_else(|| {
            let height = if leaf.tabs_hidden {
                0.0
            } else {
                self.tab_bar_h
            };
            let bottom = (rect.min.y + height).min(rect.max.y);
            Rect::from_min_max(rect.min, Pos2::new(rect.max.x, bottom))
        })
    }

    /// True when `carried` may be a tab of `leaf` ([`DockArea::can_join`]).
    fn joins(&self, carried: &str, leaf: &Leaf) -> bool {
        let first = leaf.tabs.first().map(String::as_str);
        self.can_join.is_none_or(|can| can(carried, first))
    }

    /// Whether `node` takes no space: folded away, or beside the maximized
    /// leaf.
    fn folded(&self, node: &DockNode) -> bool {
        match &self.maximized {
            Some(tab) => !node.contains_tab(tab),
            None => node.is_collapsed(),
        }
    }

    fn title<'a>(&'a self, tab: &'a str) -> &'a str {
        self.titles
            .and_then(|m| m.get(tab))
            .map_or(tab, String::as_str)
    }

    fn is_dirty(&self, tab: &str) -> bool {
        self.dirty_tabs.is_some_and(|dirty| dirty.contains(tab))
    }

    /// Its tab has the room of the dot: a document, which is what has an icon.
    fn can_be_dirty(&self, tab: &str) -> bool {
        self.icon(tab).is_some() || self.is_dirty(tab)
    }

    fn icon(&self, tab: &str) -> Option<TextureId> {
        self.icons?.get(tab).copied()
    }

    /// The width `node` needs for the panels in it, by
    /// [`DockArea::min_panel_width`]: every one keeps at least a sliver.
    fn min_width(&self, node: &DockNode) -> f32 {
        let Some(min_of) = self.min_panel_width else {
            return 0.0;
        };
        match node {
            _ if self.folded(node) => 0.0,
            DockNode::Leaf(leaf) => {
                let widths = leaf.tabs.iter().map(|t| min_of(t));
                widths.fold(MIN_LEAF_WIDTH, f32::max)
            }
            DockNode::Split(split) => {
                let first = self.min_width(&split.first);
                let second = self.min_width(&split.second);
                match split.direction {
                    SplitDirection::Horizontal if first > 0.0 && second > 0.0 => {
                        first + SPLITTER_THICKNESS + second
                    }
                    // One of them is folded away, and the splitter with it.
                    SplitDirection::Horizontal => first + second,
                    SplitDirection::Vertical => first.max(second),
                }
            }
        }
    }
}

/// The tabs of a bar that show, each with its place in `tabs` and its width. Where there is no
/// room for all, the last ones are left out, but never the one in front.
fn tabs_shown(
    text: &mut TextRenderer,
    (tabs, active): (&[TabId], usize),
    bar: Rect,
    font: f32,
    opts: &LayoutOpts,
    strip: bool,
) -> Vec<(usize, f32)> {
    let needs: Vec<TabNeeds> = tabs
        .iter()
        .map(|tab| tab_needs(text, tab, font, opts))
        .collect();
    let end = BAR_END + if strip { STRIP_END } else { 0.0 };
    fit_tabs(&needs, active, bar.width() - BAR_PAD - end)
}

/// How wide a tab is, with the room of its cross.
#[derive(Clone, Copy)]
struct TabNeeds {
    /// With its whole name.
    whole: f32,
    /// With the least that its name is cut to.
    least: f32,
}

/// [`tabs_shown`] for tabs with these `needs` in `room`.
fn fit_tabs(needs: &[TabNeeds], active: usize, room: f32) -> Vec<(usize, f32)> {
    let room_for = |count: usize| room - TAB_GAP * count.saturating_sub(1) as f32;
    let least = |places: &[usize]| places.iter().map(|i| needs[*i].least).sum::<f32>();
    let mut places: Vec<usize> = (0..needs.len()).collect();
    let mut room_left = room_for(places.len());
    if least(&places) > room_left {
        // The one in front is the last one that shows, when it is further back than that.
        let mut count = needs.len();
        while count > 1 && least(&places) > room_left {
            count -= 1;
            places = (0..count).collect();
            if active >= count {
                places[count - 1] = active;
            }
            room_left = room_for(count) - MORE_W - TAB_GAP;
        }
    }
    // One alone has no more than there is, however long its name.
    let is_alone = places.len() == 1;
    let limit = width_limit(places.iter().map(|i| needs[*i].whole), room_left);
    let width = |i: usize| match is_alone {
        true => needs[i].whole.min(room_left.max(0.0)),
        false => needs[i].whole.min(limit).max(needs[i].least),
    };
    places.into_iter().map(|i| (i, width(i))).collect()
}

/// The width that the widest of `widths` are cut to, so that all of them fit in `room`.
fn width_limit(widths: impl Iterator<Item = f32>, room: f32) -> f32 {
    let mut sorted: Vec<f32> = widths.collect();
    sorted.sort_by(f32::total_cmp);
    let mut left = room;
    for (i, width) in sorted.iter().enumerate() {
        let share = left / (sorted.len() - i) as f32;
        if *width > share {
            return share.floor();
        }
        left -= width;
    }
    f32::INFINITY
}

/// What is in a tab beside its name: what stands before it, and after it.
fn tab_sides(tab: &str, opts: &LayoutOpts) -> (f32, f32) {
    let icon = opts.icon(tab).map_or(0.0, |_| TAB_ICON + TAB_ICON_GAP);
    let end = match (opts.close_buttons, opts.can_be_dirty(tab)) {
        (true, true) => DIRTY_BESIDE_CROSS + DIRTY_DOT + CLOSE_BUTTON_W + CLOSE_INSET,
        (true, false) => CLOSE_BUTTON_W + CLOSE_INSET,
        (_, true) => 2.0 * DIRTY_GAP + DIRTY_DOT,
        _ => TAB_PAD,
    };
    (TAB_PAD + icon, end)
}

fn tab_needs(text: &mut TextRenderer, tab: &str, font: f32, opts: &LayoutOpts) -> TabNeeds {
    let name = text.measure(opts.title(tab), font, None).x.ceil();
    needs_of(name, tab, opts)
}

/// `name`: how wide the name of the tab is.
fn needs_of(name: f32, tab: &str, opts: &LayoutOpts) -> TabNeeds {
    let (before, after) = tab_sides(tab, opts);
    let width = |name: f32| (before + name + after).max(opts.min_tab_width);
    TabNeeds {
        whole: width(name),
        least: width(name.min(NAME_LEAST)),
    }
}

/// Whether a tab of this `width` has room for its whole name, and for its cross no more: one
/// alone in a narrow panel. Its menu closes it.
fn gives_up_cross(name: f32, (before, after): (f32, f32), width: f32) -> bool {
    before + name + after > width && before + name + TAB_PAD <= width
}

pub struct DockArea<'a> {
    root: &'a mut DockNode,
    state: &'a mut DockState,
    external: Option<ExternalDrag>,
    lone_tearoff: bool,
    titles: Option<&'a HashMap<TabId, String>>,
    icons: Option<&'a HashMap<TabId, TextureId>>,
    tab_bar_height: Option<f32>,
    min_tab_width: f32,
    show_close_buttons: bool,
    dirty_tabs: Option<&'a std::collections::HashSet<TabId>>,
    dirty_color: Color,
    min_panel_width: Option<&'a dyn Fn(&str) -> f32>,
    strip: Option<Rect>,
    strip_tab_place: Option<usize>,
    menu_tab: Option<&'a str>,
    work_tab: Option<&'a str>,
    can_join: Option<&'a dyn Fn(&str, Option<&str>) -> bool>,
}

impl<'a> DockArea<'a> {
    pub fn new(root: &'a mut DockNode, state: &'a mut DockState) -> Self {
        Self {
            root,
            state,
            external: None,
            lone_tearoff: false,
            titles: None,
            icons: None,
            tab_bar_height: None,
            min_tab_width: 0.0,
            show_close_buttons: false,
            dirty_tabs: None,
            dirty_color: Color::rgb(0.9, 0.75, 0.31),
            min_panel_width: None,
            strip: None,
            strip_tab_place: None,
            menu_tab: None,
            work_tab: None,
            can_join: None,
        }
    }

    /// Draw the tab bar of the [`Leaf::strip`] in `rect`, a row outside the
    /// dock's own rect, and give the leaf the room. It works as it does in
    /// the leaf: tabs are reordered in it, torn off it and dropped on it. An
    /// empty rect leaves the bar where it is.
    pub fn strip(mut self, rect: Rect) -> Self {
        self.strip = Some(rect);
        self
    }

    /// Where the bar of the [`strip`](Self::strip) is in the order of Tab: a
    /// [`Memory::tab_place`](crate::context::Memory::tab_place), taken where its row is
    /// on the screen. Without one it comes where the dock is drawn, after the rows
    /// between the two.
    pub fn strip_tab_place(mut self, place: usize) -> Self {
        self.strip_tab_place = Some(place);
        self
    }

    /// The tab whose menu is open: it is lit as under the pointer, to show what the menu is for.
    pub fn menu_tab(mut self, tab: Option<&'a str>) -> Self {
        self.menu_tab = tab;
        self
    }

    /// The document that the host works in: of several documents beside each other only its tab has
    /// the line. Without it the one in front in the [`Leaf::strip`] has it.
    pub fn work_tab(mut self, tab: Option<&'a str>) -> Self {
        self.work_tab = tab;
        self
    }

    /// Which tabs may share a leaf: asked with the carried tab and the first
    /// tab of the leaf under it, `None` for the [`Leaf::strip`] while it has
    /// no tabs. Where they may not, the tab can still be dropped beside the
    /// leaf. Every tab may join any leaf by default.
    pub fn can_join(mut self, can: &'a dyn Fn(&str, Option<&str>) -> bool) -> Self {
        self.can_join = Some(can);
        self
    }

    /// Display titles per tab id. Tabs missing from the map fall back to
    /// their id. Lets hosts keep stable ids (`"viewport:3"`) while showing
    /// live names (`"Main Scene*"`).
    pub fn titles(mut self, titles: &'a HashMap<TabId, String>) -> Self {
        self.titles = Some(titles);
        self
    }

    /// Pictures in front of the titles, for the few tabs that are easily taken for others.
    pub fn icons(mut self, icons: &'a HashMap<TabId, TextureId>) -> Self {
        self.icons = Some(icons);
        self
    }

    /// Override the tab-bar height (default: body font size + 10).
    pub fn tab_bar_height(mut self, h: f32) -> Self {
        self.tab_bar_height = Some(h);
        self
    }

    /// Minimum width for each tab (default 0 = fit to label).
    pub fn min_tab_width(mut self, w: f32) -> Self {
        self.min_tab_width = w;
        self
    }

    /// Draw an × close button on every tab. Clicks report
    /// [`DockResponse::close_requested`]; the host commits the close.
    pub fn show_close_buttons(mut self, yes: bool) -> Self {
        self.show_close_buttons = yes;
        self
    }

    /// Tabs with unsaved changes: each shows a dot (in `dirty_color`) before
    /// its name. The cross keeps its place at the end.
    pub fn dirty_tabs(mut self, tabs: &'a std::collections::HashSet<TabId>, color: Color) -> Self {
        self.dirty_tabs = Some(tabs);
        self.dirty_color = color;
        self
    }

    /// The width a panel keeps, by tab id (0 for no minimum): neither a
    /// smaller window nor a splitter takes it below that while the other
    /// panels in the row have room to give.
    pub fn min_panel_width(mut self, min_of: &'a dyn Fn(&str) -> f32) -> Self {
        self.min_panel_width = Some(min_of);
        self
    }

    /// Feed an external tab drag (from another OS window) so its drop zones
    /// render and a release can re-dock it. See [`ExternalDrag`].
    pub fn external_drag(mut self, ext: Option<ExternalDrag>) -> Self {
        self.external = ext;
        self
    }

    /// Allow the *last remaining* tab to tear off too. The main window leaves
    /// this off (its lone tab has nowhere to go), but a floating host turns it
    /// on so grabbing its single tab picks the panel up as a re-dockable ghost
    /// and empties the host (which the caller then closes).
    pub fn lone_tearoff(mut self, yes: bool) -> Self {
        self.lone_tearoff = yes;
        self
    }

    /// [`show`](DockArea::show) from inside an existing `Ui` (e.g. a host
    /// that drives its whole frame through one root closure), reusing its
    /// context and text renderer.
    pub fn show_in<F>(mut self, ui: &mut Ui, rect: Rect, f: F) -> DockResponse
    where
        F: FnMut(&mut Ui, &str),
    {
        let Ui { ctx, text, .. } = ui;
        let mut response = self.lay_out(ctx, text, rect, f);
        if let Some((tab, title)) = response.cut_tab.take() {
            show_tooltip_for(ui, tab, &title);
        }
        for slot in &response.tab_bar_slots {
            let chosen = (!slot.hidden.is_empty())
                .then(|| self.more_tabs(ui, slot))
                .flatten();
            if let Some(tab) = chosen {
                self.root.activate_tab(&tab);
                self.state.focused_tab = Some(tab);
            }
        }
        response
    }

    /// The button at the end of a bar that has no room for all of its tabs: how many do not
    /// show, and under it the list of those with their whole names. Returns the chosen one.
    fn more_tabs(&self, ui: &mut Ui, slot: &TabBarSlot) -> Option<TabId> {
        let anchor = slot.anchor.as_deref()?;
        let leaf = self.root.leaf_of(anchor)?;
        let bar = slot.bar_rect;
        let id = Id::ROOT.with(("dock_more_tabs", anchor));
        let popup = id.with("list");
        let hidden = leaf.tabs.iter().enumerate();
        let hidden: Vec<_> = hidden
            .filter(|(_, tab)| slot.hidden.contains(tab))
            .collect();
        ui.named_in(&[DOCK_SCOPE, "more tabs"], |ui| {
            let is_open = Popup::is_open(ui, popup);
            let words = format!("{} more", slot.hidden.len());
            let button = Button::new(words).open(is_open).takes_focus(false);
            let size = button.desired_size(ui);
            let end = bar.max.x - BAR_END;
            let y = (bar.center().y - size.y * 0.5 + 0.5).round();
            let rect = Rect::from_min_size(Pos2::new((end - size.x).round(), y), size);
            ui.name_next(anchor);
            let button = button.tooltip("Tabs without room").at(rect).show(ui);
            if button.clicked {
                Popup::toggle(ui, popup);
            }
            let mut picked = leaf.active;
            Popup::new(popup, rect, 180.0)
                .opener(button.id)
                .show(ui, |ui| {
                    ui.menu_list(hidden, |ui, (i, tab)| {
                        self.listed_tab(ui, tab, (i, &mut picked));
                    });
                });
            (picked != leaf.active).then(|| leaf.tabs[picked].clone())
        })
    }

    /// One of the list: its icon, its whole name, and a dot while it is not saved.
    fn listed_tab(&self, ui: &mut Ui, tab: &TabId, (at, picked): (usize, &mut usize)) {
        let name = self.titles.and_then(|it| it.get(tab)).unwrap_or(tab);
        let icon = self.icons.and_then(|icons| icons.get(tab)).copied();
        ui.name_next(tab);
        let leading = icon.map_or(0.0, |_| TAB_ICON + TAB_ICON_GAP);
        let row = SelectableValue::new(picked, at, name).leading(leading);
        let row = row.show(ui).rect;
        let style = ui.style();
        let x = row.min.x + 8.0;
        let mut center = Pos2::new(x + TAB_ICON * 0.5, row.center().y);
        if let Some(icon) = icon {
            let at = ui.ctx().snap_square(center, TAB_ICON);
            ui.painter().image(at, icon, Color::WHITE);
        }
        if self.dirty_tabs.is_some_and(|dirty| dirty.contains(tab)) {
            let name_w = ui.painter().measure_text(name, style.fonts.body, None).x;
            let end = leading + name_w + DIRTY_GAP + DIRTY_DOT;
            ui.menu_asks(end, false);
            center.x = x + end - DIRTY_DOT * 0.5;
            let dot = Rect::from_center_size(center, Vec2::splat(DIRTY_DOT));
            let round = DIRTY_DOT * 0.5;
            ui.painter().rect_filled(dot, round, self.dirty_color);
        }
    }

    pub fn show<F>(
        mut self,
        ctx: &mut Context,
        text: &mut TextRenderer,
        rect: Rect,
        f: F,
    ) -> DockResponse
    where
        F: FnMut(&mut Ui, &str),
    {
        self.lay_out(ctx, text, rect, f)
    }

    fn lay_out<F>(
        &mut self,
        ctx: &mut Context,
        text: &mut TextRenderer,
        rect: Rect,
        mut f: F,
    ) -> DockResponse
    where
        F: FnMut(&mut Ui, &str),
    {
        let mut response = DockResponse::default();
        // The host skips empty windows, so this only guards stray callers.
        if self.root.is_disposable_leaf() {
            return response;
        }
        // With every leaf folded away there would be nothing left to click.
        if self.root.is_collapsed() {
            self.root.expand_all();
        }
        // Two strips would share one row.
        self.root.keep_one_strip();
        let gone = |tab: &TabId| !self.root.contains_tab(tab);
        if self.state.maximized.as_ref().is_some_and(gone) {
            self.state.maximized = None;
        }

        let opts = LayoutOpts {
            titles: self.titles,
            icons: self.icons,
            tab_bar_h: self.tab_bar_height.unwrap_or(ctx.style.fonts.body + 10.0),
            min_tab_width: self.min_tab_width,
            close_buttons: self.show_close_buttons,
            dirty_tabs: self.dirty_tabs,
            dirty_color: self.dirty_color,
            min_panel_width: self.min_panel_width,
            strip: self.strip,
            strip_tab_place: self.strip_tab_place,
            menu_tab: self.menu_tab,
            work_tab: self.work_tab,
            can_join: self.can_join,
            maximized: self.state.maximized.clone(),
        };

        // A tab drag lives in `DockState`, not `Memory`, so the context
        // doesn't know the UI owns the pointer — claim it explicitly or the
        // host routes the held button to the scene under the ghost.
        if self.state.drag.is_some() || self.external.is_some() {
            ctx.claim_pointer();
        }

        // ── Pre-recursion: refresh drag state from input.
        let pointer_now = ctx.input.pointer_pos;
        if let Some(drag) = self.state.drag.as_mut() {
            if let Some(p) = pointer_now {
                drag.pointer_now = p;
                if !drag.activated {
                    let d = p - drag.pointer_start;
                    if (d.x * d.x + d.y * d.y).sqrt() > DRAG_ACTIVATION_PX {
                        drag.activated = true;
                    }
                }
            }
            // Recomputed by `draw_tabs` during recursion; assume "left the bar"
            // unless a leaf claims the pointer is still over the dragged tab bar.
            drag.home_bar = false;
        }

        // ── Recursion: lay out and render chrome + content. While a drag is
        //    active, `draw_tabs` reorders the dragged tab within its own bar
        //    (browser-style) and records `home_bar`.
        let dock_root = Id::ROOT.with("dock");
        show_node(
            self.root,
            rect,
            ctx,
            text,
            &mut f,
            dock_root,
            self.state,
            &opts,
            &mut response,
        );

        // ── Tear-off: once the drag leaves its home tab bar, pull the tab out
        //    and report it `detached` so the host hands it to a windowless ghost
        //    drag. Inside the bar we only reorder (above), so a sideways drag
        //    rearranges tabs and a drag away detaches — like a browser. Not once the
        //    button is up: nothing would end the carry.
        if let Some(drag) = self.state.drag.as_ref()
            && drag.activated
            && !ctx.input.pointer_released
            && !drag.home_bar
            && (count_tabs(self.root) > 1 || self.lone_tearoff)
        {
            let tab = drag.tab_id.clone();
            let pointer = drag.pointer_now;
            if remove_tab(self.root, &tab) {
                response.detached = Some(DetachedTab { tab, pointer });
            }
            self.state.drag = None;
        }

        // ── External drag (a torn-off panel dragged back over us): light
        //    up drop zones at the translated cursor and re-dock on release.
        if let Some(ext) = &self.external {
            // Not on the frame of the release: the carry ends with it.
            if ctx.recording() && !ext.released {
                record_drop_targets(ctx, self.root, rect, &ext.tab_id, &opts);
            }
            if let Some((leaf, leaf_rect)) = locate_leaf(self.root, rect, ext.pointer, &opts)
                && let Some(target) = leaf.drop_target()
            {
                // Drop semantics, with the full compass visible:
                //   • tab bar        → dock as a tab next to the others
                //   • N/S/E/W button → split the leaf in that direction
                //   • center button  → dock as a tab into the leaf
                //   • leaf body      → float (becomes its own window)
                // The two that dock it as a tab only where it may join.
                let joins = opts.joins(&ext.tab_id, leaf);
                let tab_bar_rect = opts.tab_bar(leaf, leaf_rect);
                let in_tab_bar = tab_bar_rect.contains(ext.pointer);
                let over_tab_bar = in_tab_bar && joins;
                let button = compute_drop_zone_compass(leaf_rect, ext.pointer)
                    .filter(|zone| !in_tab_bar && (joins || *zone != DropZone::Center));

                // Highlight the tab bar when hovered, else the hovered compass
                // button (including center — it just floats on release).
                let (vis_zone, via_tab_bar) = if over_tab_bar {
                    (Some(DropZone::Center), true)
                } else {
                    (button, false)
                };
                // Over the tab bar: figure out which slot the drop lands in from
                // the cursor x and draw an insertion caret there so the position
                // is explicit before release.
                let tab_slot = over_tab_bar.then(|| {
                    let font = ctx.style.fonts.body;
                    tab_drop_index(leaf, tab_bar_rect, ext.pointer.x, text, font, &opts)
                });
                let candidate = DropCandidate {
                    target,
                    target_rect: leaf_rect,
                    zone: vis_zone,
                    joins,
                    via_tab_bar,
                };
                // Paint order: zone preview under the ghost card, compass and
                // insertion caret above it, so drop targets stay visible.
                render_drop_preview(ctx, &candidate);
                if ext.ghost {
                    render_external_decorator(
                        ctx,
                        text,
                        &ext.tab_id,
                        ext.pointer,
                        ext.grab,
                        &mut f,
                        &opts,
                    );
                }
                render_compass(ctx, &candidate);
                if let Some((_, caret_x)) = tab_slot {
                    let caret = Rect::from_min_max(
                        Pos2::new(caret_x, tab_bar_rect.min.y + 2.0),
                        Pos2::new(caret_x + 2.5, tab_bar_rect.max.y - 2.0),
                    );
                    ctx.paint.push(PaintCmd::Rrect(RectShape::fill(
                        caret,
                        Rounding::same(1.0),
                        ctx.style.palette.accent_active,
                    )));
                }
                let drop_at = match tab_slot {
                    Some((index, _)) => Some((DropZone::Center, Some(index))),
                    None => button.map(|zone| (zone, None)),
                };
                if let Some((zone, index)) = drop_at.filter(|_| ext.released) {
                    // One that was opened here while it was carried stays the
                    // only one: a tab's id is the name of its widgets.
                    if !self.root.activate_tab(&ext.tab_id) {
                        insert_at(self.root, &candidate.target, &ext.tab_id, zone, index);
                        // Dropped beside the maximized leaf, it would be gone.
                        let full = self.state.maximized.as_deref();
                        if full.is_some_and(|full| !self.root.share_leaf(full, &ext.tab_id)) {
                            self.state.maximized = None;
                        }
                    }
                    response.docked = true;
                    // In front of the other tabs. One that is docked beside
                    // the leaf hides nothing and leaves the focus alone.
                    if zone == DropZone::Center {
                        self.state.focused_tab = Some(ext.tab_id.clone());
                    }
                }
            } else if ext.released && ext.force {
                // Forced re-dock (window closed) but not over any leaf: drop it
                // onto the empty-tree root so the tab is never lost.
                if matches!(self.root, DockNode::Leaf(l) if l.tabs.is_empty()) {
                    *self.root = DockNode::leaf(ext.tab_id.as_str());
                    response.docked = true;
                }
            }
        }

        // ── Resolve on release. A drag that leaves its bar is already torn off
        //    above; one that survives here was a reorder-within-bar (committed
        //    live each frame) or a plain click (tab-switch handled in
        //    `draw_tabs`). Either way just clear it.
        if ctx.input.pointer_released {
            self.state.drag = None;
        }

        // Focus can't outlive its tab (closed, torn off, moved to another
        // window): drop stale entries so hosts never see a ghost focus.
        if self
            .state
            .focused_tab
            .as_deref()
            .is_some_and(|ft| !self.root.contains_tab(ft))
        {
            self.state.focused_tab = None;
        }

        response
    }
}

/// Total number of tabs across every leaf in the tree. Used to decide
/// whether a tab can tear off (only when more than one remains overall).
fn count_tabs(node: &DockNode) -> usize {
    let mut tabs = Vec::new();
    node.collect_tabs(&mut tabs);
    tabs.len()
}

/// Walk the layout (mirroring `show_node`'s split math) to find the leaf
/// whose rect or tab bar contains `p`, and its rect.
fn locate_leaf<'n>(
    node: &'n DockNode,
    rect: Rect,
    p: Pos2,
    opts: &LayoutOpts,
) -> Option<(&'n Leaf, Rect)> {
    match node {
        DockNode::Leaf(leaf) => {
            let strip = opts.strip_of(leaf);
            let here = rect.contains(p) || strip.is_some_and(|bar| bar.contains(p));
            here.then_some((leaf, rect))
        }
        DockNode::Split(split) => {
            let at = place_split(split, rect, opts);
            let find = |node, rect: Option<Rect>| locate_leaf(node, rect?, p, opts);
            find(&split.first, at.first).or_else(|| find(&split.second, at.second))
        }
    }
}

impl DropZone {
    fn name(self) -> &'static str {
        match self {
            DropZone::Center => "center",
            DropZone::North => "north",
            DropZone::South => "south",
            DropZone::East => "east",
            DropZone::West => "west",
        }
    }
}

/// The scope everything the dock records is under: a panel's widgets
/// (`dock/<tab>/…`), its tab, the splitters, the drop targets. A host that
/// adds a widget to the dock's chrome uses it too.
pub const DOCK_SCOPE: &str = "dock";

/// The scope of the tabs: `dock/tabs/<tab>`.
const TABS_SCOPE: [&str; 2] = [DOCK_SCOPE, "tabs"];

/// The scope of what belongs to one tab, its close button and its context
/// menu: `dock/tabs/<tab>`.
pub fn tab_scope(tab: &str) -> [&str; 3] {
    [TABS_SCOPE[0], TABS_SCOPE[1], tab]
}

/// The scope the drop targets are recorded under:
/// `dock/drop/<first tab of the leaf>/<zone>`.
const DROP_SCOPE: [&str; 2] = [DOCK_SCOPE, "drop"];

/// True for the path of a drop target: a widget that exists only while a
/// tab is carried ([`record_drop_targets`]).
pub fn is_drop_target(path: &str) -> bool {
    let mut segments = path.split('/');
    DROP_SCOPE
        .iter()
        .all(|scope| segments.next() == Some(scope))
        && segments.next().is_some()
}

/// Put where a carried tab can be dropped in the UI tree, for every leaf:
/// `dock/drop/<first tab of the leaf>/tabs` and
/// `…/center|north|south|east|west`. The compass is painted only in the
/// leaf under the pointer, but a release acts in whichever leaf it is in.
///
/// A target is only the part of its button where a release does what the
/// name says: inside the leaf and below its tab bar, which is tested first
/// and docks as a tab. In a small leaf a button may have no such part, and
/// then it is not recorded. Nor are `tabs` and `center` where `carried` may
/// not join the leaf.
fn record_drop_targets(
    ctx: &mut Context,
    node: &DockNode,
    rect: Rect,
    carried: &str,
    opts: &LayoutOpts,
) {
    let leaf = match node {
        DockNode::Split(split) => {
            let at = place_split(split, rect, opts);
            for (child, rect) in [(&split.first, at.first), (&split.second, at.second)] {
                if let Some(rect) = rect {
                    record_drop_targets(ctx, child, rect, carried, opts);
                }
            }
            return;
        }
        DockNode::Leaf(leaf) => leaf,
    };
    let Some(target) = leaf.drop_target() else {
        return;
    };
    let anchor = target.name();
    let joins = opts.joins(carried, leaf);
    let bar = opts.tab_bar(leaf, rect);
    let below = match opts.strip_of(leaf) {
        Some(_) => rect.min.y,
        None => bar.max.y,
    };
    let body = Rect::from_min_max(Pos2::new(rect.min.x, below), rect.max);
    let buttons = compass_button_rects(rect)
        .into_iter()
        .filter(|(zone, _)| joins || *zone != DropZone::Center)
        .map(|(zone, button)| (zone.name(), button.intersect(body)));
    let [dock, drop] = DROP_SCOPE;
    for (name, target) in joins.then_some(("tabs", bar)).into_iter().chain(buttons) {
        if target.width() > 0.0 && target.height() > 0.0 {
            ctx.record_under(
                &[dock, drop, anchor],
                name,
                Id::ROOT.with(("dock_drop", anchor, name)),
                crate::ui_tree::WidgetKind::Button,
                name,
                target,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn show_node<F>(
    node: &mut DockNode,
    rect: Rect,
    ctx: &mut Context,
    text: &mut TextRenderer,
    f: &mut F,
    node_id: Id,
    state: &mut DockState,
    opts: &LayoutOpts,
    response: &mut DockResponse,
) where
    F: FnMut(&mut Ui, &str),
{
    match node {
        DockNode::Split(split) => {
            let at = place_split(split, rect, opts);
            if let Some(splitter_rect) = at.splitter {
                let splitter_id = node_id.with("splitter");
                if let Some(ratio) =
                    splitter_drag(ctx, splitter_id, splitter_rect, split.direction, rect)
                {
                    split.ratio = ratio;
                    // Keep what is on screen, not a ratio past a minimum.
                    split.ratio = fitted_ratio(split, rect, opts);
                }
                draw_splitter(ctx, splitter_rect, splitter_id);
                if ctx.recording() {
                    // Named by the panels it divides.
                    let name = format!("{}+{}", first_tab(&split.first), first_tab(&split.second));
                    ctx.record_under(
                        &[DOCK_SCOPE, "split"],
                        &name,
                        splitter_id,
                        crate::ui_tree::WidgetKind::Splitter,
                        &name,
                        splitter_rect,
                    );
                }
            }

            let children = [(&mut split.first, at.first), (&mut split.second, at.second)];
            for (i, (child, rect)) in children.into_iter().enumerate() {
                if let Some(rect) = rect {
                    show_node(
                        child,
                        rect,
                        ctx,
                        text,
                        f,
                        node_id.with(i as i32),
                        state,
                        opts,
                        response,
                    );
                }
            }
        }
        DockNode::Leaf(leaf) => {
            show_leaf(leaf, rect, ctx, text, f, node_id, state, opts, response);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn show_leaf<F>(
    leaf: &mut Leaf,
    rect: Rect,
    ctx: &mut Context,
    text: &mut TextRenderer,
    f: &mut F,
    node_id: Id,
    state: &mut DockState,
    opts: &LayoutOpts,
    response: &mut DockResponse,
) where
    F: FnMut(&mut Ui, &str),
{
    // A layout file can name a tab in front that is not there.
    leaf.active = leaf.active.min(leaf.tabs.len().saturating_sub(1));
    let style = ctx.style;
    let strip = opts.strip_of(leaf);
    // A hidden tab bar gives its row back to the content; the corner triangle
    // (drawn over the content below) is the whole restore affordance. One
    // that is drawn outside the leaf takes no room in it either.
    let tab_bar = opts.tab_bar(leaf, rect);
    let tab_bar_h = if strip.is_some() {
        0.0
    } else {
        tab_bar.height()
    };

    // Panel background.
    let panel_shape = RectShape::fill(rect, style.rounding.panel, style.palette.panel)
        .with_stroke(1.0, style.palette.stroke);
    ctx.paint.push(PaintCmd::Rrect(panel_shape));

    if !leaf.tabs_hidden {
        // Tab bar — flat, darker than the body so the active tab
        // (filled with the panel color) reads as connected to its content.
        let bar_bg = RectShape::fill(tab_bar, style.rounding.small, style.palette.window);
        ctx.paint.push(PaintCmd::Rrect(bar_bg));

        // Clip the tabs to their bar so a leaf with more tabs than fit its
        // width can't bleed sideways over the adjacent panel.
        ctx.paint.push(PaintCmd::PushClip(tab_bar));
        let (end_x, hidden) = draw_tabs(
            ctx,
            text,
            tab_bar,
            node_id.with("tab_bar"),
            leaf.strip,
            &mut leaf.tabs,
            &mut leaf.active,
            state,
            opts,
            response,
        );
        ctx.paint.push(PaintCmd::PopClip);
        // Where the tabs end, so the host can place trailing widgets (e.g. a
        // "+" new-tab button) in the leftover bar space. Only the
        // `Leaf::strip` has a bar without tabs.
        if !leaf.tabs.is_empty() || leaf.strip {
            response.tab_bar_slots.push(TabBarSlot {
                anchor: leaf.tabs.first().cloned(),
                strip: leaf.strip,
                end_x,
                bar_rect: tab_bar,
                has_keys: ctx.memory.focused_widget == Some(node_id.with("tab_bar")),
                hidden,
            });
        }
    }

    // Only the `Leaf::strip` is ever empty.
    let Some(active_tab) = leaf.tabs.get(leaf.active).cloned() else {
        return;
    };

    // Any click inside the leaf (tab bar or body) focuses its active tab —
    // unless an overlay (floating window, popup) owns the pointer there.
    let over_leaf = [Some(rect), strip]
        .into_iter()
        .flatten()
        .any(|r| ctx.pointer_over(None, r));
    if ctx.input.pointer_pressed && over_leaf {
        state.focused_tab = Some(active_tab.clone());
    }
    let content_rect = Rect::from_min_max(Pos2::new(rect.min.x, rect.min.y + tab_bar_h), rect.max);
    let leaf_root_id = node_id.with("leaf").with(&active_tab);
    let opts = UiOptions {
        padding: Vec2::splat(style.spacing.padding),
        spacing: style.spacing.item,
    };
    // Scissor the body to the panel so content that overflows can neither
    // draw over adjacent panels nor be clicked through them — the Ui's clip
    // (set to `content_rect` by `with_root`) handles hit testing; this clip
    // handles paint.
    ctx.paint.push(PaintCmd::PushClip(content_rect));
    // A panel's widgets are named by its tab, not by where the leaf sits,
    // so their paths survive a move.
    ctx.push_name(DOCK_SCOPE);
    ctx.push_name(&active_tab);
    let mut ui = Ui::with_root(
        ctx,
        text,
        content_rect,
        Direction::TopDown,
        opts,
        leaf_root_id,
    );
    let is_elsewhere = ui.ctx().text_focused();
    f(&mut ui, &active_tab);
    if leaf.tabs_hidden {
        show_tabs_triangle(&mut ui, node_id, rect, &mut leaf.tabs_hidden);
    }
    if ui.ctx().text_focused() && !is_elsewhere {
        response.typing_in = Some(active_tab);
    }
    ctx.pop_name();
    ctx.pop_name();
    ctx.paint.push(PaintCmd::PopClip);
}

/// Edge of the square in the top left of a panel's content that takes the
/// pointer while the tab bar is hidden.
pub const SHOW_TABS_CORNER: f32 = 16.0;

/// Corner triangle drawn over the content while the tab bar is hidden —
/// 12px accent at rest, 14px focus-ring + tooltip on hover; click restores
/// the bar in place (mockup "Editor tabs" § C).
fn show_tabs_triangle(ui: &mut Ui, node_id: Id, rect: Rect, hidden: &mut bool) {
    let hit = Rect::from_min_size(rect.min, Vec2::splat(SHOW_TABS_CORNER));
    ui.name_next("show tabs");
    let resp = ui.interact(node_id.with("show_tabs"), hit);
    let style = ui.style();
    let (size, color) = if resp.hovered {
        (14.0, style.palette.focus_ring)
    } else {
        (12.0, style.palette.accent_active)
    };
    ui.ctx_mut().paint.push(PaintCmd::ConvexPolygon {
        points: vec![
            rect.min,
            Pos2::new(rect.min.x + size, rect.min.y),
            Pos2::new(rect.min.x, rect.min.y + size),
        ],
        color,
    });
    if resp.hovered {
        crate::widgets::show_tooltip_for(ui, hit, "Show tabs");
    }
    if resp.clicked {
        *hidden = false;
    }
}

/// Where a split puts its children; `None` for a child that is folded away.
struct SplitPlaces {
    first: Option<Rect>,
    second: Option<Rect>,
    /// Only between two children that both show.
    splitter: Option<Rect>,
}

fn place_split(split: &Split, rect: Rect, opts: &LayoutOpts) -> SplitPlaces {
    match (opts.folded(&split.first), opts.folded(&split.second)) {
        (false, false) => {
            let ratio = fitted_ratio(split, rect, opts);
            let (first, second, splitter) = compute_split(rect, split.direction, ratio);
            SplitPlaces {
                first: Some(first),
                second: Some(second),
                splitter: Some(splitter),
            }
        }
        (first, second) => SplitPlaces {
            first: (!first).then_some(rect),
            second: (!second).then_some(rect),
            splitter: None,
        },
    }
}

/// The split's ratio, moved as far as its children's minimum widths ask.
/// Where both do not fit, each gives way in proportion.
fn fitted_ratio(split: &Split, rect: Rect, opts: &LayoutOpts) -> f32 {
    let (first, second) = (opts.min_width(&split.first), opts.min_width(&split.second));
    let (width, half) = (rect.width(), SPLITTER_THICKNESS * 0.5);
    if split.direction == SplitDirection::Vertical || first + second <= 0.0 {
        return split.ratio;
    }
    let shared = width - SPLITTER_THICKNESS;
    if shared <= 0.0 {
        return 0.5;
    }
    if first + second >= shared {
        return (shared * first / (first + second) + half) / width;
    }
    // Not `clamp`: rounding may put the two ends the wrong way round.
    let most = 1.0 - (second + half) / width;
    split.ratio.max((first + half) / width).min(most)
}

fn compute_split(rect: Rect, dir: SplitDirection, ratio: f32) -> (Rect, Rect, Rect) {
    let half = SPLITTER_THICKNESS * 0.5;
    match dir {
        SplitDirection::Horizontal => {
            let split_x = rect.min.x + rect.width() * ratio;
            let a = Rect::from_min_max(rect.min, Pos2::new(split_x - half, rect.max.y));
            let b = Rect::from_min_max(Pos2::new(split_x + half, rect.min.y), rect.max);
            let s = Rect::from_min_max(
                Pos2::new(split_x - half - SPLITTER_HIT_PADDING, rect.min.y),
                Pos2::new(split_x + half + SPLITTER_HIT_PADDING, rect.max.y),
            );
            (a, b, s)
        }
        SplitDirection::Vertical => {
            let split_y = rect.min.y + rect.height() * ratio;
            let a = Rect::from_min_max(rect.min, Pos2::new(rect.max.x, split_y - half));
            let b = Rect::from_min_max(Pos2::new(rect.min.x, split_y + half), rect.max);
            let s = Rect::from_min_max(
                Pos2::new(rect.min.x, split_y - half - SPLITTER_HIT_PADDING),
                Pos2::new(rect.max.x, split_y + half + SPLITTER_HIT_PADDING),
            );
            (a, b, s)
        }
    }
}

/// The ratio a held splitter asks for; `None` while it is not dragged.
fn splitter_drag(
    ctx: &mut Context,
    splitter_id: Id,
    splitter_rect: Rect,
    dir: SplitDirection,
    parent_rect: Rect,
) -> Option<f32> {
    let hovered = ctx.pointer_over(None, splitter_rect);
    let pointer_pressed = ctx.input.pointer_pressed;
    let pointer_down = ctx.input.pointer_down;
    if pointer_pressed && hovered {
        ctx.memory.active_widget = Some(splitter_id);
    }
    let is_active = ctx.memory.active_widget == Some(splitter_id);
    if hovered || is_active {
        ctx.set_cursor_icon(match dir {
            SplitDirection::Horizontal => CursorIcon::ResizeEw,
            SplitDirection::Vertical => CursorIcon::ResizeNs,
        });
    }
    let p = ctx
        .input
        .pointer_pos
        .filter(|_| is_active && pointer_down)?;
    let ratio = match dir {
        SplitDirection::Horizontal => (p.x - parent_rect.min.x) / parent_rect.width(),
        SplitDirection::Vertical => (p.y - parent_rect.min.y) / parent_rect.height(),
    };
    Some(ratio.clamp(0.05, 0.95))
}

fn draw_splitter(ctx: &mut Context, splitter_rect: Rect, splitter_id: Id) {
    let hovered = ctx.pointer_over(None, splitter_rect);
    let is_active = ctx.memory.active_widget == Some(splitter_id);
    let color = splitter_color(ctx, splitter_id, hovered, is_active);
    let rest = ctx.style.palette.stroke;
    let shape = RectShape::fill(splitter_rect, Rounding::ZERO, rest);
    ctx.paint.push(PaintCmd::Rrect(shape));
    if color != rest {
        // Only a line in the middle of the gap: a whole bar of it is loud.
        let half = Vec2::splat(if is_active { 1.0 } else { 0.5 });
        let (center, size) = (splitter_rect.center(), splitter_rect.size());
        let line = match size.x < size.y {
            true => Vec2::new(half.x * 2.0, size.y),
            false => Vec2::new(size.x, half.y * 2.0),
        };
        let line = Rect::from_center_size(center, line);
        let shape = RectShape::fill(line, Rounding::ZERO, color);
        ctx.paint.push(PaintCmd::Rrect(shape));
    }
}

/// Returns the x just past the last tab, and how many tabs have no room.
#[allow(clippy::too_many_arguments)]
fn draw_tabs(
    ctx: &mut Context,
    text: &mut TextRenderer,
    tab_bar_rect: Rect,
    bar: Id,
    strip: bool,
    tabs: &mut Vec<TabId>,
    active: &mut usize,
    state: &mut DockState,
    opts: &LayoutOpts,
    response: &mut DockResponse,
) -> (f32, Vec<TabId>) {
    let style = ctx.style;

    // ── Reorder-within-bar: if an active drag owns one of these tabs and the
    //    pointer is still inside this bar, slide the dragged tab to the slot
    //    under the cursor (browser-style) and mark `home_bar` so the caller
    //    reorders instead of tearing off.
    let drag_tab = state
        .drag
        .as_ref()
        .filter(|d| d.activated)
        .map(|d| d.tab_id.clone());
    if let Some(dtab) = drag_tab
        && let Some(from) = tabs.iter().position(|t| *t == dtab)
    {
        let in_bar = ctx
            .input
            .pointer_pos
            .is_some_and(|p| tab_bar_rect.contains(p));
        if let Some(drag) = state.drag.as_mut() {
            drag.home_bar = in_bar;
        }
        if let (true, Some(px)) = (in_bar, ctx.input.pointer_pos.map(|p| p.x)) {
            let mut cx = tab_bar_rect.min.x + BAR_PAD;
            let shown = (tabs.as_slice(), *active);
            let shown = tabs_shown(text, shown, tab_bar_rect, style.fonts.body, opts, strip);
            let mut to = shown.last().map_or(from, |(i, _)| *i);
            for (i, w) in shown {
                if px < cx + w * 0.5 {
                    to = i;
                    break;
                }
                cx += w + TAB_GAP;
            }
            if to != from {
                let t = tabs.remove(from);
                tabs.insert(to, t);
            }
            *active = to;
        }
    }

    // One stop for Tab, as a segmented control: Left and Right choose the tab.
    // A click leaves the keyboard where it is.
    match opts.strip_tab_place.filter(|_| strip) {
        Some(place) => ctx.memory.register_focusable_at(place, bar, None),
        None => ctx.memory.register_focusable(bar, None),
    }
    let node = ctx.memory.get_or_default(bar);
    (node.seen_this_frame, node.last_rect) = (true, tab_bar_rect);
    let has_keys = ctx.memory.focused_widget == Some(bar);
    if has_keys {
        let to = if ctx.input.key_pressed(Key::ArrowRight) {
            Some(*active + 1).filter(|to| *to < tabs.len())
        } else if ctx.input.key_pressed(Key::ArrowLeft) {
            active.checked_sub(1)
        } else {
            None
        };
        if let Some(to) = to {
            *active = to;
            state.focused_tab = Some(tabs[to].clone());
        }
        if ctx.input.key_pressed(Key::Escape) {
            ctx.memory.focused_widget = None;
        }
    }

    let shown = (tabs.as_slice(), *active);
    let shown = tabs_shown(text, shown, tab_bar_rect, style.fonts.body, opts, strip);
    let is_hidden = |i: &usize| !shown.iter().any(|(it, _)| it == i);
    let hidden = (0..tabs.len()).filter(is_hidden);
    let hidden = hidden.map(|i| tabs[i].clone()).collect();
    let mut x = tab_bar_rect.min.x + BAR_PAD;
    let bar_h = tab_bar_rect.height();
    let active_was = *active;
    for (i, tab_w) in shown {
        let tab = &tabs[i];
        let title = opts.title(tab);
        let font = style.fonts.body;
        let (before, after) = tab_sides(tab, opts);
        let name_w = text.measure(title, font, None).x.ceil();
        let has_cross = opts.close_buttons && !gives_up_cross(name_w, (before, after), tab_w);
        let after = if has_cross || !opts.close_buttons {
            after
        } else {
            TAB_PAD
        };
        let tab_rect = Rect::from_min_size(
            Pos2::new(x, tab_bar_rect.min.y + 1.0),
            Vec2::new(tab_w, bar_h - 1.0),
        );
        // In a full bar the last ones are cut off, for the pointer too: past
        // the end is the next panel.
        let hit_rect = tab_rect.intersect(tab_bar_rect);

        let is_active = i == active_was;
        if ctx.recording() {
            // Named by the tab's id, shown by its title.
            let id = Id::ROOT.with(("dock_tab", tab));
            if let Some(node) = ctx.record_under(
                &TABS_SCOPE,
                tab,
                id,
                crate::ui_tree::WidgetKind::Tab,
                title,
                hit_rect,
            ) {
                node.checked = Some(is_active);
            }
        }
        let hovered = ctx.pointer_over(None, hit_rect);
        let name = text.elide(title, font, tab_w - before - after, Elide::Middle);
        if hovered && name != title {
            response.cut_tab = Some((hit_rect, title.to_string()));
        }
        let label_size = text.measure(&name, font, None);
        // Inactive tabs sit flat on the bar; the one in front has the gray fill. The line along
        // its top edge is orange for the document one works in and for the panel with the
        // keyboard, and gray for the others.
        let is_lit = hovered || opts.menu_tab == Some(tab.as_str());
        let ground = match (is_active, is_lit) {
            (true, _) => style.palette.selection_fill,
            (false, true) => style.palette.hover,
            (false, false) => style.palette.window,
        };
        if is_active || is_lit {
            let shape = RectShape::fill(tab_rect, style.rounding.small, ground);
            ctx.paint.push(PaintCmd::Rrect(shape));
        }
        if is_active {
            let is_work = match opts.work_tab {
                Some(work) => work == tab,
                None => strip,
            };
            let color = match is_work || state.focused_tab.as_ref() == Some(tab) {
                true => style.palette.accent_active,
                false => style.palette.stroke_strong,
            };
            let end = Pos2::new(tab_rect.max.x, tab_rect.min.y + 2.0);
            let line = Rect::from_min_max(tab_rect.min, end);
            let shape = RectShape::fill(line, Rounding::same(1.0), color);
            ctx.paint.push(PaintCmd::Rrect(shape));
        }
        if is_active && has_keys {
            let ring = RectShape::fill_translucent(
                tab_rect.shrink(1.0),
                style.rounding.small,
                Color::TRANSPARENT,
            );
            let ring = ring.with_stroke(style.metrics.border, style.palette.focus_ring);
            ctx.paint.push(PaintCmd::Rrect(ring));
        }

        let mut left = tab_rect.min.x + TAB_PAD;
        if let Some(texture) = opts.icon(tab) {
            let center = Pos2::new(left + TAB_ICON * 0.5, tab_rect.center().y);
            let rect = ctx.snap_square(center, TAB_ICON);
            ctx.paint.push(PaintCmd::Image {
                rect,
                uv_min: Pos2::new(0.0, 0.0),
                uv_max: Pos2::new(1.0, 1.0),
                tint: match is_active {
                    true => Color::WHITE,
                    false => Color::WHITE.with_alpha(ICON_BEHIND),
                },
                texture,
            });
            left += TAB_ICON + TAB_ICON_GAP;
        }
        if opts.is_dirty(tab) {
            let x = match has_cross {
                true => tab_rect.max.x - CLOSE_INSET - CLOSE_BUTTON_W - DIRTY_DOT * 0.5,
                false => left + label_size.x + DIRTY_GAP + DIRTY_DOT * 0.5,
            };
            let center = Pos2::new(x, tab_rect.center().y);
            let dot = Rect::from_center_size(center, Vec2::splat(DIRTY_DOT));
            ctx.paint.push(PaintCmd::Rrect(RectShape::fill(
                dot,
                Rounding::same(DIRTY_DOT * 0.5),
                opts.dirty_color,
            )));
        }
        let text_pos = Pos2::new(
            left,
            tab_rect.min.y + (tab_rect.height() - label_size.y) * 0.5,
        );
        let label_color = if is_active {
            style.palette.text
        } else {
            style.palette.text_secondary
        };
        text.add_text(&mut ctx.paint, &name, font, text_pos, label_color, None);

        // × close button, right-aligned inside the tab. Clicks report a
        // close request (host commits) and never start a tab drag.
        let mut over_close = false;
        if has_cross {
            let s = CLOSE_BUTTON_W;
            let close_rect = Rect::from_center_size(
                Pos2::new(tab_rect.max.x - CLOSE_INSET - s * 0.5, tab_rect.center().y),
                Vec2::splat(s),
            );
            if ctx.recording() {
                let id = Id::ROOT.with(("dock_tab_close", tab));
                ctx.record_under(
                    &tab_scope(tab),
                    "close",
                    id,
                    crate::ui_tree::WidgetKind::Button,
                    "close",
                    close_rect.intersect(tab_bar_rect),
                );
            }
            over_close = ctx.pointer_over(None, close_rect.intersect(tab_bar_rect));
            if over_close {
                // Lighter than the tab under it, which the pointer has lit too.
                let lit = match is_active {
                    true => style.palette.hover,
                    false => style.palette.active,
                };
                ctx.paint.push(PaintCmd::Rrect(RectShape::fill(
                    close_rect.shrink(2.0),
                    style.rounding.small,
                    lit,
                )));
            }
            if hovered || (is_active && opts.icon(tab).is_some()) {
                let g = Rect::from_center_size(close_rect.center(), Vec2::splat(8.0));
                let col = if over_close {
                    style.palette.text
                } else {
                    style.palette.text_secondary
                };
                ctx.paint.push(PaintCmd::Line {
                    from: g.min,
                    to: g.max,
                    width: 1.2,
                    color: col,
                });
                ctx.paint.push(PaintCmd::Line {
                    from: Pos2::new(g.max.x, g.min.y),
                    to: Pos2::new(g.min.x, g.max.y),
                    width: 1.2,
                    color: col,
                });
            }
            if ctx.input.pointer_pressed && over_close {
                response.close_requested = Some(tab.clone());
            }
        }

        if ctx.input.right_pressed && hovered {
            // Its menu opens under it: what the menu is about stays in sight.
            let below = Pos2::new(hit_rect.min.x, tab_rect.max.y);
            response.tab_right_clicked = Some((tab.clone(), below));
        }

        // Start a drag on press (don't switch yet — switching happens
        // on release without movement).
        if ctx.input.pointer_pressed
            && hovered
            && !over_close
            && state.drag.is_none()
            && let Some(p) = ctx.input.pointer_pos
        {
            state.drag = Some(DragState {
                tab_id: tab.clone(),
                pointer_start: p,
                pointer_now: p,
                activated: false,
                home_bar: false,
            });
        }

        // Click without drag = switch active tab (and focus it).
        if ctx.input.pointer_released
            && hovered
            && let Some(drag) = state.drag.as_ref()
            && !drag.activated
            && drag.tab_id == *tab
        {
            *active = i;
            state.focused_tab = Some(tab.clone());
        }

        x += tab_w + TAB_GAP;
    }

    (x, hidden)
}

// ─── compass + preview overlay (egui_dock-style) ───────────────────────────

const COMPASS_BUTTON_SIZE: f32 = 38.0;
const COMPASS_BUTTON_GAP: f32 = 6.0;

/// Five small buttons clustered at the panel center: Center in the middle,
/// N/S/E/W as a cross around it.
fn compass_button_rects(leaf: Rect) -> [(DropZone, Rect); 5] {
    let cx = leaf.center();
    let s = COMPASS_BUTTON_SIZE;
    let off = s + COMPASS_BUTTON_GAP;
    let center = Rect::from_center_size(cx, Vec2::splat(s));
    let north = Rect::from_center_size(Pos2::new(cx.x, cx.y - off), Vec2::splat(s));
    let south = Rect::from_center_size(Pos2::new(cx.x, cx.y + off), Vec2::splat(s));
    let east = Rect::from_center_size(Pos2::new(cx.x + off, cx.y), Vec2::splat(s));
    let west = Rect::from_center_size(Pos2::new(cx.x - off, cx.y), Vec2::splat(s));
    [
        (DropZone::Center, center),
        (DropZone::North, north),
        (DropZone::South, south),
        (DropZone::East, east),
        (DropZone::West, west),
    ]
}

/// Which compass button (if any) the pointer is inside.
fn compute_drop_zone_compass(leaf: Rect, p: Pos2) -> Option<DropZone> {
    for (zone, rect) in compass_button_rects(leaf) {
        if rect.contains(p) {
            return Some(zone);
        }
    }
    None
}

/// Where the dropped tab will end up — used for the preview overlay.
fn preview_rect_for_zone(leaf: Rect, zone: DropZone) -> Rect {
    let mid_x = leaf.center().x;
    let mid_y = leaf.center().y;
    match zone {
        DropZone::Center => leaf,
        DropZone::North => Rect::from_min_max(leaf.min, Pos2::new(leaf.max.x, mid_y)),
        DropZone::South => Rect::from_min_max(Pos2::new(leaf.min.x, mid_y), leaf.max),
        DropZone::West => Rect::from_min_max(leaf.min, Pos2::new(mid_x, leaf.max.y)),
        DropZone::East => Rect::from_min_max(Pos2::new(mid_x, leaf.min.y), leaf.max),
    }
}

/// Translucent zone-preview fill; drawn below the drag decorator so the
/// ghost card isn't tinted.
fn render_drop_preview(ctx: &mut Context, candidate: &DropCandidate) {
    let style = ctx.style;
    if candidate.via_tab_bar {
        // Drop on tab bar = add as a tab here — the exact insertion slot is
        // shown by the caret drawn in the caller, so don't tint the whole bar.
    } else if let Some(zone) = candidate.zone {
        let preview = preview_rect_for_zone(candidate.target_rect, zone);
        let mut tint = style.palette.accent_active;
        tint.a = 0.22;
        let mut stroke = style.palette.accent_active;
        stroke.a = 0.95;
        // Plain quad, not an rrect fill: translucent rrect fills take the
        // shader's glass path, which composites the backdrop opaquely.
        ctx.paint.push(PaintCmd::Rect {
            rect: preview,
            color: tint,
        });
        let mut border = RectShape::fill(preview, style.rounding.widget, stroke)
            .with_stroke(style.metrics.edge_accent, stroke);
        border.fill = None;
        ctx.paint.push(PaintCmd::Rrect(border));
    }
}

/// Compass buttons; drawn above the drag decorator so the drop targets stay
/// visible under the ghost card.
fn render_compass(ctx: &mut Context, candidate: &DropCandidate) {
    let style = ctx.style;
    let buttons = compass_button_rects(candidate.target_rect);
    for (zone, btn_rect) in buttons {
        if zone == DropZone::Center && !candidate.joins {
            continue;
        }
        let is_active = Some(zone) == candidate.zone && !candidate.via_tab_bar;
        let mut fill = style.palette.header;
        fill.a = if is_active { 0.98 } else { 0.92 };
        let (stroke_w, stroke) = if is_active {
            (1.5, style.palette.accent_active)
        } else {
            (1.0, style.palette.stroke)
        };
        ctx.paint.push(PaintCmd::Rrect(
            RectShape::fill(btn_rect, style.rounding.small, fill).with_stroke(stroke_w, stroke),
        ));
        draw_compass_icon(ctx, btn_rect, zone, is_active);
    }
}

/// egui_dock-style compass glyph: a mini window (title-bar strip + faint
/// border) with a dashed line previewing the split axis; Center has no
/// dashes (drop merges as a tab).
fn draw_compass_icon(ctx: &mut Context, btn_rect: Rect, zone: DropZone, active: bool) {
    let style = ctx.style;
    let ink = if active {
        style.palette.text
    } else {
        style.palette.text_secondary
    };
    let icon = btn_rect.shrink(7.0);

    ctx.paint.push(PaintCmd::Rrect(
        RectShape::fill(icon, Rounding::same(1.0), Color::TRANSPARENT)
            .with_stroke(1.0, ink.with_alpha(0.35)),
    ));
    let bar = Rect::from_min_size(icon.min, Vec2::new(icon.width(), 4.0));
    ctx.paint.push(PaintCmd::Rrect(RectShape::fill(
        bar,
        Rounding::same(1.0),
        ink,
    )));

    // Dashed split preview through the window body.
    let body = Rect::from_min_max(Pos2::new(icon.min.x, bar.max.y), icon.max);
    let c = body.center();
    let inset = 2.5;
    match zone {
        DropZone::Center => {}
        DropZone::North | DropZone::South => dashed_line(
            ctx,
            Pos2::new(body.min.x + inset, c.y),
            Pos2::new(body.max.x - inset, c.y),
            ink,
        ),
        DropZone::East | DropZone::West => dashed_line(
            ctx,
            Pos2::new(c.x, body.min.y + inset),
            Pos2::new(c.x, body.max.y - inset),
            ink,
        ),
    }
}

/// Axis-aligned dashed line built from small rect segments.
fn dashed_line(ctx: &mut Context, from: Pos2, to: Pos2, color: Color) {
    const DASH: f32 = 3.0;
    const GAP: f32 = 2.5;
    const THICK: f32 = 1.5;
    let horizontal = (to.y - from.y).abs() < 0.5;
    let len = if horizontal {
        to.x - from.x
    } else {
        to.y - from.y
    };
    let mut t = 0.0;
    while t < len {
        let seg = DASH.min(len - t);
        let r = if horizontal {
            Rect::from_min_size(
                Pos2::new(from.x + t, from.y - THICK * 0.5),
                Vec2::new(seg, THICK),
            )
        } else {
            Rect::from_min_size(
                Pos2::new(from.x - THICK * 0.5, from.y + t),
                Vec2::new(THICK, seg),
            )
        };
        ctx.paint
            .push(PaintCmd::Rrect(RectShape::fill(r, Rounding::ZERO, color)));
        t += DASH + GAP;
    }
}

/// Width/height of the translucent decorator preview shown while a whole
/// window is dragged to re-dock. Mirrors Unreal's drag behaviour: the panel's
/// real content follows the cursor semi-transparently, with no OS chrome/logo.
pub const DECORATOR_SIZE: Vec2 = Vec2::new(360.0, 280.0);

/// Render a translucent "decorator" preview of the dragged window at the
/// cursor: a panel-shaped card with a slim title pill plus the panel's *actual*
/// content, the whole thing faded so the drop indicators beneath stay visible.
/// Replaces the old label chip so re-docking looks like dragging the real
/// window, exactly like Unreal Engine.
fn render_external_decorator<F>(
    ctx: &mut Context,
    text: &mut TextRenderer,
    tab_id: &str,
    pointer: Pos2,
    grab: Vec2,
    f: &mut F,
    opts: &LayoutOpts,
) where
    F: FnMut(&mut Ui, &str),
{
    let style = ctx.style;
    let tab_bar_h = opts.tab_bar_h;
    // Place the card so the cursor sits where the title strip was grabbed.
    let origin = Pos2::new(pointer.x - grab.x, pointer.y - grab.y);
    let rect = Rect::from_min_size(origin, DECORATOR_SIZE);

    // Everything from here is faded together at the end.
    let start = ctx.paint.len();

    // Panel body + slim header bar carrying the tab name (no window chrome).
    // Translucent so the closing `scale_alpha` actually fades them — glass
    // mode would read that alpha as a tint strength and stay opaque, hiding
    // the drop compass this decorator is meant to float above.
    let body = RectShape::fill_translucent(rect, style.rounding.panel, style.palette.panel)
        .with_stroke(1.0, style.palette.accent_active);
    ctx.paint.push(PaintCmd::Rrect(body));
    let header = Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + tab_bar_h));
    ctx.paint.push(PaintCmd::Rrect(RectShape::fill_translucent(
        header,
        style.rounding.small,
        style.palette.window,
    )));
    text.add_text(
        &mut ctx.paint,
        opts.title(tab_id),
        style.fonts.body,
        Pos2::new(header.min.x + 8.0, header.min.y + 5.0),
        style.palette.text,
        None,
    );

    // The panel's real content, clipped to the card body.
    let content_rect = Rect::from_min_max(Pos2::new(rect.min.x, rect.min.y + tab_bar_h), rect.max);
    ctx.paint.push(PaintCmd::PushClip(content_rect));
    let opts = UiOptions {
        padding: Vec2::splat(style.spacing.padding),
        spacing: style.spacing.item,
    };
    // The carried panel is not `dock/<tab>` while it is under the pointer:
    // a script that names one of its widgets means the docked panel.
    let ghost = [DOCK_SCOPE, "ghost", tab_id];
    for name in ghost {
        ctx.push_name(name);
    }
    let mut ui = Ui::with_root(
        ctx,
        text,
        content_rect,
        Direction::TopDown,
        opts,
        Id::ROOT.with("dock_ghost"),
    );
    f(&mut ui, tab_id);
    for _ in ghost {
        ctx.pop_name();
    }
    ctx.paint.push(PaintCmd::PopClip);

    // Fade the whole decorator so the host's drop compass shows through.
    scale_alpha(&mut ctx.paint[start..], 0.6);
}

// ─── tree mutation ──────────────────────────────────────────────────────────

impl DockNode {
    /// Remove `tab` from the tree, collapsing any split left with an empty
    /// side. Returns true if the tab was found. Call this to commit a
    /// [`DockResponse::close_requested`] (or skip it to veto the close).
    pub fn close_tab(&mut self, tab: &str) -> bool {
        remove_tab(self, tab)
    }
}

/// Walk the tree, remove the first leaf-entry matching `tab_id`. If the
/// owning leaf becomes empty, collapse the surrounding Split by replacing
/// it with the surviving sibling. Returns true if something was removed.
fn remove_tab(node: &mut DockNode, tab_id: &str) -> bool {
    match node {
        DockNode::Leaf(leaf) => {
            if let Some(i) = leaf.tabs.iter().position(|t| t == tab_id) {
                leaf.tabs.remove(i);
                // The tab in front stays in front; when it is the one that
                // goes, its right neighbour takes over, or the last tab.
                if i < leaf.active {
                    leaf.active -= 1;
                }
                leaf.active = leaf.active.min(leaf.tabs.len().saturating_sub(1));
                return true;
            }
            false
        }
        DockNode::Split(_) => {
            // Try first; if first becomes empty, collapse.
            let removed_first = {
                if let DockNode::Split(s) = node {
                    remove_tab(&mut s.first, tab_id)
                } else {
                    false
                }
            };
            if removed_first && node_first(node).is_disposable_leaf() {
                collapse_to(node, true);
                return true;
            }
            if removed_first {
                return true;
            }
            let removed_second = {
                if let DockNode::Split(s) = node {
                    remove_tab(&mut s.second, tab_id)
                } else {
                    false
                }
            };
            if removed_second && node_second(node).is_disposable_leaf() {
                collapse_to(node, false);
            }
            removed_second
        }
    }
}

/// The first tab of the first leaf under `node` (`""` for an empty leaf).
fn first_tab(node: &DockNode) -> &str {
    match node {
        DockNode::Leaf(leaf) => leaf.tabs.first().map_or("", String::as_str),
        DockNode::Split(split) => first_tab(&split.first),
    }
}

fn node_first(n: &DockNode) -> &DockNode {
    match n {
        DockNode::Split(s) => &s.first,
        DockNode::Leaf(_) => n,
    }
}
fn node_second(n: &DockNode) -> &DockNode {
    match n {
        DockNode::Split(s) => &s.second,
        DockNode::Leaf(_) => n,
    }
}

/// Replace a Split node with one of its children — used after removing
/// a tab that emptied a leaf. `first_emptied = true` means the first
/// child is the empty one and we keep the second.
fn collapse_to(node: &mut DockNode, first_emptied: bool) {
    if let DockNode::Split(s) = node {
        let survivor = if first_emptied {
            std::mem::replace(&mut *s.second, DockNode::Leaf(Leaf::new(vec![], 0)))
        } else {
            std::mem::replace(&mut *s.first, DockNode::Leaf(Leaf::new(vec![], 0)))
        };
        *node = survivor;
    }
}

/// Find the leaf `target` names and insert `dragged` according to `zone`
/// (Center = add to its tabs; N/S/E/W = create a new Split).
fn insert_at(
    node: &mut DockNode,
    target: &DropTarget,
    dragged: &str,
    zone: DropZone,
    at: Option<usize>,
) -> bool {
    match node {
        DockNode::Leaf(leaf) => {
            if leaf.is_target(target) {
                apply_zone(node, dragged, zone, at);
                true
            } else {
                false
            }
        }
        DockNode::Split(_) => {
            // recurse first
            {
                if let DockNode::Split(s) = node
                    && insert_at(&mut s.first, target, dragged, zone, at)
                {
                    return true;
                }
            }
            if let DockNode::Split(s) = node {
                insert_at(&mut s.second, target, dragged, zone, at)
            } else {
                false
            }
        }
    }
}

fn apply_zone(node: &mut DockNode, dragged: &str, zone: DropZone, at: Option<usize>) {
    match zone {
        DropZone::Center => {
            if let DockNode::Leaf(leaf) = node {
                // `at` chooses the slot among the existing tabs (set from the
                // drop position in the tab bar); `None` appends at the end.
                let idx = at.unwrap_or(leaf.tabs.len()).min(leaf.tabs.len());
                leaf.tabs.insert(idx, dragged.to_string());
                leaf.active = idx;
                // Docking into a hidden tab bar reveals it — the user needs to
                // see where the tab landed.
                leaf.tabs_hidden = false;
            }
        }
        DropZone::North | DropZone::South | DropZone::East | DropZone::West => {
            // Wrap the existing leaf in a new Split, with the dragged
            // tab on the appropriate side.
            let dragged_leaf = DockNode::Leaf(Leaf::new(vec![dragged.to_string()], 0));
            let existing = std::mem::replace(node, DockNode::Leaf(Leaf::new(vec![], 0)));
            *node = match zone {
                DropZone::North => DockNode::split_v(0.5, dragged_leaf, existing),
                DropZone::South => DockNode::split_v(0.5, existing, dragged_leaf),
                DropZone::West => DockNode::split_h(0.5, dragged_leaf, existing),
                DropZone::East => DockNode::split_h(0.5, existing, dragged_leaf),
                DropZone::Center => unreachable!(),
            };
        }
    }
}

/// Where an external tab would land if dropped on `leaf`'s tab bar at cursor x
/// `px`: the insertion index (`0..=tabs.len()`) and the caret x to draw. Mirrors
/// `draw_tabs` geometry so the caret falls on real tab boundaries.
fn tab_drop_index(
    leaf: &Leaf,
    tab_bar: Rect,
    px: f32,
    text: &mut TextRenderer,
    font: f32,
    opts: &LayoutOpts,
) -> (usize, f32) {
    let mut cx = tab_bar.min.x + BAR_PAD;
    let shown = (leaf.tabs.as_slice(), leaf.active);
    for (i, w) in tabs_shown(text, shown, tab_bar, font, opts, leaf.strip) {
        if px < cx + w * 0.5 {
            return (i, cx - 2.0);
        }
        cx += w + TAB_GAP;
    }
    (leaf.tabs.len(), cx - 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tabs that need this much for their whole names.
    fn needs(names: &[f32]) -> Vec<TabNeeds> {
        let of = |whole: &f32| TabNeeds {
            whole: *whole,
            least: whole.min(100.0),
        };
        names.iter().map(of).collect()
    }

    #[test]
    fn a_full_bar_cuts_its_widest_tabs_first() {
        let needs = needs(&[80.0, 200.0, 120.0]);
        let fitted = |room: f32| -> Vec<f32> {
            let shown = fit_tabs(&needs, 0, room + 2.0 * TAB_GAP);
            shown.into_iter().map(|(_, width)| width).collect()
        };
        assert_eq!(fitted(500.0), [80.0, 200.0, 120.0]);
        assert_eq!(fitted(400.0), [80.0, 200.0, 120.0]);
        assert_eq!(fitted(350.0), [80.0, 150.0, 120.0]);
        assert_eq!(fitted(300.0), [80.0, 110.0, 110.0]);
    }

    #[test]
    fn a_tab_keeps_the_room_of_its_cross_and_a_name_up_to_its_least() {
        let no_least = |_: &str| 0.0;
        let opts = LayoutOpts {
            close_buttons: true,
            ..opts(&no_least)
        };
        let beside = TAB_PAD + CLOSE_BUTTON_W + CLOSE_INSET;
        let short = needs_of(110.0, "locomotion_demo", &opts);
        assert_eq!((short.least, short.whole), (beside + 110.0, beside + 110.0));
        let long = needs_of(300.0, "a long one", &opts);
        let both = (long.least, long.whole);
        assert_eq!(both, (beside + NAME_LEAST, beside + 300.0));
        // A narrow panel: the whole name without the cross, or a cut one with it.
        let sides = tab_sides("hierarchy", &opts);
        assert!(!gives_up_cross(53.0, sides, 90.0));
        assert!(gives_up_cross(53.0, sides, 84.0));
        assert!(!gives_up_cross(53.0, sides, 70.0));
    }

    #[test]
    fn the_dot_of_a_tab_has_its_place_beside_the_cross() {
        let min_of = |_: &str| 0.0;
        let unsaved = std::collections::HashSet::from(["scene".to_string()]);
        let opts = LayoutOpts {
            close_buttons: true,
            dirty_tabs: Some(&unsaved),
            ..opts(&min_of)
        };
        let after = |tab| tab_sides(tab, &opts).1;
        let beside = DIRTY_BESIDE_CROSS + DIRTY_DOT;
        assert_eq!(after("scene"), after("other") + beside);
    }

    #[test]
    fn tabs_without_room_are_left_out_but_never_the_one_in_front() {
        let needs = needs(&[200.0; 8]);
        let places = |active: usize, room: f32| -> Vec<usize> {
            let shown = fit_tabs(&needs, active, room);
            let wide = shown.iter().map(|(_, width)| width).sum::<f32>();
            let gaps = TAB_GAP * shown.len() as f32;
            assert!(wide + gaps + MORE_W <= room);
            let is_wide = |(_, width): &(usize, f32)| *width >= 100.0;
            assert!(shown.len() == 1 || shown.iter().all(is_wide));
            shown.into_iter().map(|(i, _)| i).collect()
        };
        assert_eq!(places(0, 520.0), [0, 1, 2, 3]);
        assert_eq!(places(3, 520.0), [0, 1, 2, 3]);
        assert_eq!(places(6, 520.0), [0, 1, 2, 6]);
        assert_eq!(places(6, 150.0), [6], "at least that one, and no wider");
        let all = fit_tabs(&needs, 6, 8.0 * 100.0 + 7.0 * TAB_GAP);
        assert_eq!(all.len(), 8, "no button where all of them fit");
    }

    #[test]
    fn closing_a_tab_keeps_the_one_in_front() {
        let front_after = |active: usize, closed: &str| {
            let tabs = ["a", "b", "c"].map(String::from).to_vec();
            let mut tree = DockNode::Leaf(Leaf::new(tabs, active));
            assert!(tree.close_tab(closed));
            match tree {
                DockNode::Leaf(leaf) => leaf.tabs[leaf.active].clone(),
                DockNode::Split(_) => unreachable!("a leaf stays a leaf"),
            }
        };
        assert_eq!(front_after(1, "a"), "b");
        assert_eq!(front_after(1, "c"), "b");
        assert_eq!(front_after(1, "b"), "c", "the right neighbour takes over");
        assert_eq!(front_after(2, "c"), "b", "or the last tab");
    }

    fn opts<'t>(min_of: &'t dyn Fn(&str) -> f32) -> LayoutOpts<'t> {
        LayoutOpts {
            titles: None,
            icons: None,
            tab_bar_h: 30.0,
            min_tab_width: 0.0,
            close_buttons: false,
            dirty_tabs: None,
            dirty_color: Color::TRANSPARENT,
            min_panel_width: Some(min_of),
            strip: None,
            strip_tab_place: None,
            menu_tab: None,
            work_tab: None,
            can_join: None,
            maximized: None,
        }
    }

    fn split(node: DockNode) -> Split {
        match node {
            DockNode::Split(split) => split,
            DockNode::Leaf(_) => unreachable!("built as a split"),
        }
    }

    #[test]
    fn a_panel_keeps_its_minimum_width() {
        let min_of = |tab: &str| if tab == "inspector" { 280.0 } else { 0.0 };
        let opts = opts(&min_of);
        let row = |ratio| {
            let left = DockNode::split_h(0.5, DockNode::leaf("a"), DockNode::leaf("b"));
            split(DockNode::split_h(ratio, left, DockNode::leaf("inspector")))
        };
        let inspector_w = |ratio, window: f32| {
            let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(window, 600.0));
            let place = place_split(&row(ratio), rect, &opts);
            place.second.expect("it shows").width()
        };
        assert!((inspector_w(0.75, 2000.0) - 497.5).abs() < 0.01, "has room");
        assert!((inspector_w(0.75, 1000.0) - 280.0).abs() < 0.01);
        assert!((inspector_w(0.95, 1600.0) - 280.0).abs() < 0.01);
        // Too narrow for it: the others keep a sliver.
        assert!(inspector_w(0.5, 200.0) < 200.0);
    }

    #[test]
    fn the_strip_has_no_height_when_its_bar_does_not_show() {
        let tree = |hidden| {
            let mut strip = Leaf::new(vec!["scene".into()], 0);
            strip.strip = true;
            strip.tabs_hidden = hidden;
            DockNode::split_h(0.5, DockNode::leaf("graph"), DockNode::Leaf(strip))
        };
        let height = |maximized: Option<&str>, hidden| {
            let state = DockState {
                maximized: maximized.map(str::to_string),
                ..DockState::default()
            };
            state.strip_height(&tree(hidden), 30.0)
        };
        assert_eq!(height(None, false), 30.0);
        assert_eq!(height(None, true), 0.0);
        assert_eq!(height(Some("scene"), false), 30.0);
        assert_eq!(height(Some("graph"), false), 0.0);
        assert_eq!(height(Some("closed"), false), 30.0);
    }

    #[test]
    fn a_maximized_leaf_has_the_dock_to_itself() {
        let min_of = |tab: &str| if tab == "inspector" { 280.0 } else { 0.0 };
        let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(800.0, 600.0));
        let scene = DockNode::split_h(
            0.7,
            DockNode::tabs(["scene".to_string(), "graph".to_string()]),
            DockNode::leaf("inspector"),
        );
        let tree = split(DockNode::split_v(0.7, scene, DockNode::leaf("console")));
        let mut opts = opts(&min_of);
        // Named by any tab of the leaf, in front or not.
        opts.maximized = Some("graph".to_string());
        let at = place_split(&tree, rect, &opts);
        assert_eq!(at.first, Some(rect));
        assert!(at.second.is_none() && at.splitter.is_none());
        let DockNode::Split(scene) = &*tree.first else {
            unreachable!("built as a split")
        };
        assert_eq!(place_split(scene, rect, &opts).first, Some(rect));
        assert!(place_split(scene, rect, &opts).second.is_none());

        opts.maximized = None;
        let at = place_split(&tree, rect, &opts);
        assert!(at.first.is_some() && at.second.is_some());
    }

    /// The outer splitter at its limit leaves the inner split exactly what it
    /// needs, where rounding decides which side of the limit it is on.
    #[test]
    fn an_exact_fit_of_minimum_widths_is_no_error() {
        let min_of = |tab: &str| if tab == "inspector" { 280.0 } else { 0.0 };
        let opts = opts(&min_of);
        let tabs = ["viewport", "profiler", "console", "inspector"];
        let mut tree = DockNode::leaf(tabs[3]);
        for tab in tabs[..3].iter().rev() {
            tree = DockNode::split_h(0.5, DockNode::leaf(*tab), tree);
        }
        let need = opts.min_width(&tree);
        let tree = split(tree);
        for step in -200..200 {
            let width = need + step as f32 * 1e-4;
            let rect = Rect::from_min_size(Pos2::new(610.5, 0.0), Vec2::new(width, 600.0));
            let at = place_split(&tree, rect, &opts);
            assert!(at.first.is_some_and(|r| (r.width() - 48.0).abs() < 0.1));
        }
    }

    /// The minimum has to hold for a panel two splits down, wherever the
    /// outer splitter is dragged, and no panel may turn inside out.
    #[test]
    fn a_nested_panel_keeps_its_minimum_width() {
        let min_of = |tab: &str| if tab == "inspector" { 280.0 } else { 0.0 };
        let opts = opts(&min_of);
        for window in [200.0, 640.0, 1280.0, 2560.0] {
            for ratio in [0.05, 0.17, 0.5, 0.777, 0.781, 0.95] {
                let inner = DockNode::split_h(
                    0.72,
                    DockNode::leaf("viewport"),
                    DockNode::leaf("inspector"),
                );
                let outer = split(DockNode::split_h(ratio, DockNode::leaf("hierarchy"), inner));
                let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(window, 600.0));
                let at = place_split(&outer, rect, &opts);
                let (hierarchy, right) = (at.first.expect("shows"), at.second.expect("shows"));
                let DockNode::Split(inner) = &*outer.second else {
                    unreachable!("built as a split")
                };
                let at = place_split(inner, right, &opts);
                let (viewport, inspector) = (at.first.expect("shows"), at.second.expect("shows"));
                for panel in [hierarchy, viewport, inspector] {
                    assert!(panel.width() > 0.0, "{panel:?} at {ratio} of {window}");
                }
                if window >= 640.0 {
                    assert!(
                        inspector.width() > 279.9,
                        "{inspector:?} at {ratio} of {window}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_folded_leaf_gives_its_room_away() {
        let min_of = |_: &str| 0.0;
        let opts = opts(&min_of);
        let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(800.0, 600.0));
        let mut tree = split(DockNode::split_v(
            0.7,
            DockNode::leaf("viewport"),
            DockNode::tabs(["assets".to_string(), "console".to_string()]),
        ));
        let DockNode::Leaf(bottom) = &mut *tree.second else {
            unreachable!("built as a leaf")
        };
        bottom.collapsed = true;
        let at = place_split(&tree, rect, &opts);
        assert_eq!(at.first, Some(rect));
        assert!(at.second.is_none() && at.splitter.is_none());
        assert!(!tree.second.is_tab_showing("assets"));

        // Bringing one of its tabs to the front unfolds it, as wide as it was.
        assert!(tree.second.activate_tab("console"));
        assert!(tree.second.is_tab_showing("console"));
        assert!(!tree.second.is_tab_showing("assets"), "behind the console");
        let at = place_split(&tree, rect, &opts);
        assert!((at.first.expect("it shows").height() - 417.5).abs() < 0.01);
    }
}
