//! Per-widget persistent state keyed by [`Id`]. Lives across frames so
//! widgets can hit-test against last frame's rect, animate smoothly, and
//! remember focus/scroll/etc.
//!
//! Phase 3 stores only what the Label/Button widgets need. The map is
//! garbage-collected once per frame: entries not touched by the current
//! frame's UI calls get dropped after a grace period.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::hash::BuildHasherDefault;

use ahash::AHasher;

use crate::id::Id;
use crate::layer::Order;
use crate::math::{Pos2, Rect, Vec2};

/// One slot in the typed data store: a boxed `T` plus the same GC
/// bookkeeping the fixed [`WidgetMemory`] entries use.
struct DataEntry {
    value: Box<dyn Any>,
    seen_this_frame: bool,
    frames_unseen: u8,
}

#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WidgetMemory {
    /// Rect the widget occupied last time it was called. Used for hit
    /// testing in the *current* frame.
    pub last_rect: Rect,
    pub hover_anim: f32,
    pub press_anim: f32,
    /// Widget-specific extra animation value (semantics depend on the
    /// widget that owns the Id): Checkbox/Radio = check-fade,
    /// ProgressBar = smoothed display value, CollapsingHeader = openness
    /// animation, ScrollArea = remembered total content height.
    pub aux_anim: f32,
    /// Widget-specific boolean — e.g. CollapsingHeader's open/closed
    /// state, TextEdit's focus across frames if needed.
    pub bool_state: bool,
    /// Widget-specific 2D value — e.g. ScrollArea's scroll offset.
    pub aux_vec2: Vec2,
    /// Widget-specific unsigned int — e.g. TextEdit's cursor position.
    pub aux_usize: usize,
    /// True if this id was visited during the current frame's UI pass.
    /// Reset to false at frame start; checked at frame end for GC.
    pub seen_this_frame: bool,
    /// Frames since this widget was last seen — anything > a few frames
    /// gets evicted.
    pub frames_unseen: u8,
}

impl Default for WidgetMemory {
    fn default() -> Self {
        Self {
            last_rect: Rect::ZERO,
            hover_anim: 0.0,
            press_anim: 0.0,
            aux_anim: 0.0,
            bool_state: false,
            aux_vec2: Vec2::ZERO,
            aux_usize: 0,
            seen_this_frame: false,
            frames_unseen: 0,
        }
    }
}

/// Persistent state for a floating region (Area / Window / popup).
/// `pos`/`size` describe the rect the area occupied last frame and drive
/// pointer-priority hit testing for the *current* frame.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct AreaState {
    pub pos: Pos2,
    pub size: Vec2,
    pub order: Order,
    /// Monotonic stacking counter; higher = in front within the same
    /// [`Order`].
    pub z: u64,
    /// Non-interactable areas (tooltips) never claim the pointer.
    pub interactable: bool,
    pub seen_this_frame: bool,
    pub frames_unseen: u8,
}

impl AreaState {
    pub fn rect(&self) -> Rect {
        Rect::from_min_size(self.pos, self.size)
    }

    fn is_open_modal(&self) -> bool {
        self.seen_this_frame && self.order == Order::Modal
    }
}

#[derive(Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Memory {
    /// Stored as a sequence of `(Id, _)` pairs rather than a JSON object so
    /// it survives formats (like JSON) that only allow string map keys.
    #[cfg_attr(feature = "serde", serde(with = "id_map_serde"))]
    widgets: HashMap<Id, WidgetMemory, BuildHasherDefault<AHasher>>,
    #[cfg_attr(feature = "serde", serde(with = "id_map_serde"))]
    areas: HashMap<Id, AreaState, BuildHasherDefault<AHasher>>,
    /// Typed any-map: each `(Id, TypeId)` slot holds one boxed value so
    /// widgets (built-in or user) can persist arbitrary typed state —
    /// `Grid`/`Table` column widths, selection ranges, etc. — without
    /// fighting over the fixed `WidgetMemory` scratch fields. Holds
    /// `Box<dyn Any>` so it cannot be serialized; skipped on persist.
    #[cfg_attr(feature = "serde", serde(skip))]
    data: HashMap<(Id, TypeId), DataEntry, BuildHasherDefault<AHasher>>,
    /// Next value handed out by [`bring_area_to_front`](Self::bring_area_to_front).
    #[cfg_attr(feature = "serde", serde(skip))]
    next_area_z: u64,
    /// Whichever widget the user is currently pressing the primary
    /// pointer button on. Set when a press starts over a widget, cleared
    /// when the button is released. Used so a press that drifts off the
    /// widget still counts as "this widget is being pressed".
    #[cfg_attr(feature = "serde", serde(skip))]
    pub active_widget: Option<Id>,
    /// Widget that has keyboard focus (typed text + keys route here).
    /// Cleared at the start of any frame with a pointer press; the
    /// just-clicked widget gets to re-claim it.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub focused_widget: Option<Id>,
    /// The list that has the keyboard and leaves the host its shortcuts. Cleared at the start of
    /// every frame.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub(crate) list_focus: Option<Id>,
    /// The mouse was used last, and not a key that goes from widget to widget or presses one.
    /// The widget that was clicked has the keyboard, but nobody asks where that is.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub(crate) focus_by_mouse: bool,
    /// The [`Order::Modal`] areas drawn last frame. Areas are known only
    /// once drawn, so this is one frame behind; read through
    /// [`Context::input_blocked_by_modal`](super::Context::input_blocked_by_modal).
    #[cfg_attr(feature = "serde", serde(skip))]
    modal_windows: Vec<Id>,
    /// Is the focused widget a *text* field? `focused_widget` alone can't say —
    /// buttons and sliders take focus too — and single-key shortcuts must not
    /// fire mid-typing. Text widgets set this every frame they hold focus;
    /// cleared at `begin_frame`, so it is always one frame's truth.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub text_focus: bool,
    /// A field took, in this frame, what the user typed in it before: its value changed
    /// at once and not letter by letter. Cleared at the start of every frame; an owner
    /// that asks for each field clears it, too.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub took_typed: bool,
    /// What the text field with the keyboard holds in this frame, before it is taken: its
    /// owner can show it elsewhere, and asks right after the field is drawn. Cleared at the
    /// start of every frame.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub typed_now: Option<String>,
    /// This text field lets go of the keyboard once it has taken this frame's input:
    /// [`Context::leave_text_first`](super::Context::leave_text_first).
    #[cfg_attr(feature = "serde", serde(skip))]
    pub(crate) leave_text: Option<Id>,
    /// `text_focus` of the frame before, for a host that asks before the
    /// widgets are drawn; read through
    /// [`Context::text_was_focused`](super::Context::text_was_focused).
    #[cfg_attr(feature = "serde", serde(skip))]
    pub(super) text_focus_before: bool,
    /// Set by a popup child (e.g. `SelectableValue` inside a `ComboBox`
    /// dropdown) to ask its parent popup to close on the current frame.
    /// Cleared at the start of every frame.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub popup_close_requested: bool,
    /// Focusable `(id, scope)` pairs in declaration order, rebuilt every
    /// frame. Drives Tab / Shift-Tab traversal; scope = the widget's Ui
    /// area, so Tab inside a floating window/popup cycles that surface only.
    #[cfg_attr(feature = "serde", serde(skip))]
    focusable: Vec<(Id, Option<Id>)>,
    /// Disabled menu rows explain why when reached with the arrows.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub(crate) skip_on_entry: Vec<Id>,
    /// Those of them that somebody can type in.
    #[cfg_attr(feature = "serde", serde(skip))]
    text_fields: Vec<Id>,
    /// Focus step requested by a widget this frame (arrow-key list nav);
    /// `true` = backward. Handled at end_frame like Tab.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub focus_move_requested: Option<bool>,
    /// How many widgets had registered when [`Self::tab_starts_here`] was called.
    #[cfg_attr(feature = "serde", serde(skip))]
    tab_start: Option<usize>,
    /// The toolbars of this frame: each is one stop for Tab.
    #[cfg_attr(feature = "serde", serde(skip))]
    tab_groups: Vec<TabGroup>,
    /// The one that is being drawn.
    #[cfg_attr(feature = "serde", serde(skip))]
    tab_group_open: Option<TabGroup>,
    /// Of each toolbar, the widget that had the keyboard last: Tab comes back to it.
    #[cfg_attr(feature = "serde", serde(skip))]
    tab_group_last: HashMap<Id, Id>,
    /// Request to focus the first focusable registered under this scope
    /// (e.g. ComboBox ArrowDown enters its dropdown list).
    #[cfg_attr(feature = "serde", serde(skip))]
    pub focus_scope_requested: Option<Id>,
    /// What [`Ui::scroll_to`](crate::context::Ui::scroll_to) asked for in this frame.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub(crate) scroll_to: Option<Rect>,
    /// While a list opens: its current row comes into view, and with `true` it takes the
    /// keyboard. The row that did takes this away.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub(crate) list_opens: Option<bool>,
    /// What [`Ui::mark_row_field`](crate::context::Ui::mark_row_field) said in the row that is
    /// drawn now. The row clears it before its field and takes it after, and puts back what
    /// the row around it had.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub(crate) field_of_row: Option<Rect>,
    /// The same for [`Ui::report_invalid_entry`](crate::context::Ui::report_invalid_entry).
    #[cfg_attr(feature = "serde", serde(skip))]
    pub(crate) wrong_of_row: Option<(String, String)>,
    /// A key moved the keyboard to another widget at the end of the last frame.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub(crate) focus_moved: bool,
}

/// A run of [`Memory::focusable`] that Tab stops at once: the widgets of `scope`
/// that registered `from` one index up to another.
#[derive(Clone, Copy, Debug)]
struct TabGroup {
    id: Id,
    scope: Option<Id>,
    from: usize,
    to: usize,
}

/// Serde adapter: persist a `HashMap<Id, V>` as a `Vec<(Id, V)>` so it works
/// with formats (JSON) that require string-typed map keys.
#[cfg(feature = "serde")]
mod id_map_serde {
    use super::{AHasher, BuildHasherDefault, HashMap, Id};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S, V>(
        map: &HashMap<Id, V, BuildHasherDefault<AHasher>>,
        s: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
        V: Serialize,
    {
        s.collect_seq(map.iter().map(|(k, v)| (*k, v)))
    }

    pub fn deserialize<'de, D, V>(
        d: D,
    ) -> Result<HashMap<Id, V, BuildHasherDefault<AHasher>>, D::Error>
    where
        D: Deserializer<'de>,
        V: Deserialize<'de>,
    {
        let pairs: Vec<(Id, V)> = Vec::deserialize(d)?;
        Ok(pairs.into_iter().collect())
    }
}

impl Memory {
    pub fn get(&self, id: Id) -> Option<&WidgetMemory> {
        self.widgets.get(&id)
    }

    /// Register `id` as focusable this frame under `scope` (call once per
    /// frame, in layout order). Order determines Tab / Shift-Tab traversal;
    /// traversal cycles within a single scope.
    pub fn register_focusable(&mut self, id: Id, scope: Option<Id>) {
        self.focusable.push((id, scope));
    }

    /// How many widgets have registered: a place in the order of Tab, for
    /// [`Self::register_focusable_at`].
    pub fn tab_place(&self) -> usize {
        self.focusable.len()
    }

    /// Gives the keyboard to the first widget that registered at or after `place`, a
    /// [`tab_place`](Self::tab_place) of this frame. For a link that leads to a field: where the
    /// keyboard is shows, as after Tab.
    pub fn focus_from(&mut self, place: usize) {
        if let Some(&(id, _)) = self.focusable.get(place) {
            self.move_focus(id);
            self.focus_by_mouse = false;
        }
    }

    /// [`Self::register_focusable`] at a `place` that was taken earlier in the frame, for
    /// what is drawn late and is further up on the screen. What registered since then
    /// comes after it.
    pub fn register_focusable_at(&mut self, place: usize, id: Id, scope: Option<Id>) {
        let place = place.min(self.focusable.len());
        self.focusable.insert(place, (id, scope));
        // The toolbars behind it are one further on.
        let groups = self.tab_groups.iter_mut().chain(&mut self.tab_group_open);
        for group in groups {
            group.from += usize::from(group.from >= place);
            group.to += usize::from(group.to > place);
        }
        if let Some(start) = self.tab_start.as_mut().filter(|start| **start >= place) {
            *start += 1;
        }
    }

    /// The same for a text field.
    pub(crate) fn register_text_field(&mut self, id: Id, scope: Option<Id>) {
        self.register_focusable(id, scope);
        self.text_fields.push(id);
    }

    /// Gives `id` the keyboard from the next frame on. For a text field, that is so at
    /// once for a host that asks before that. One that had it still has something to
    /// take, so for that one it stays so.
    fn move_focus(&mut self, id: Id) {
        self.focused_widget = Some(id);
        self.text_focus |= self.text_fields.contains(&id);
    }

    /// Move keyboard focus to the next (or previous, when `backward`)
    /// focusable widget within the focused widget's scope, wrapping around.
    /// With nothing focused, cycles `fallback_scope` (the hovered area)
    /// starting at its first (or last) entry.
    pub fn focus_next(&mut self, backward: bool, fallback_scope: Option<Id>) {
        let focused = self.focused_widget;
        let scope = focused
            .and_then(|f| self.focusable.iter().find(|(i, _)| *i == f))
            .map(|(_, s)| *s)
            .unwrap_or(fallback_scope);
        // A toolbar is one stop: the widget of it that has the keyboard, or
        // had it last, or its first.
        let stop_of = |group: &TabGroup| {
            let has = |id: &Id| self.tab_group_members(group).any(|member| member == *id);
            let last = self.tab_group_last.get(&group.id).copied();
            let kept = focused.filter(has).or_else(|| last.filter(has));
            kept.or_else(|| self.tab_group_members(group).next())
        };
        let is_stop = |at: usize, id: Id| {
            let mut groups = self.tab_groups.iter();
            let group = groups.find(|g| g.scope == scope && (g.from..g.to).contains(&at));
            group.is_none_or(|group| stop_of(group) == Some(id))
        };
        let in_scope = self.focusable.iter().enumerate();
        let in_scope = in_scope.filter(|(_, (_, s))| *s == scope);
        let stops: Vec<(usize, Id)> = in_scope
            .filter(|(at, (id, _))| is_stop(*at, *id))
            .map(|(at, (id, _))| (at, *id))
            .collect();
        let n = stops.len();
        if n == 0 {
            return;
        }
        let cur = focused.and_then(|f| stops.iter().position(|&(_, id)| id == f));
        // Of the scope's stops, the first that registered after the call.
        let start = self.tab_start.map(|from| {
            let after = stops.iter().position(|&(at, _)| at >= from);
            after.unwrap_or(0)
        });
        let next = match (cur, start) {
            (Some(i), _) if backward => (i + n - 1) % n,
            (Some(i), _) => (i + 1) % n,
            (None, Some(start)) => start,
            (None, None) if backward => n - 1,
            (None, None) => 0,
        };
        self.move_focus(stops[next].1);
    }

    fn tab_group_members(&self, group: &TabGroup) -> impl Iterator<Item = Id> + '_ {
        let scope = group.scope;
        let run = &self.focusable[group.from..group.to.min(self.focusable.len())];
        run.iter()
            .filter(move |(_, s)| *s == scope)
            .map(|(id, _)| *id)
    }

    /// From here to [`Self::tab_group_ends`], what registers under `scope` is one
    /// stop for Tab: a toolbar. `false` inside another, which it is a part of then.
    pub(crate) fn tab_group_starts(&mut self, id: Id, scope: Option<Id>) -> bool {
        if self.tab_group_open.is_some() {
            return false;
        }
        let from = self.focusable.len();
        let to = from;
        self.tab_group_open = Some(TabGroup {
            id,
            scope,
            from,
            to,
        });
        true
    }

    /// Returns the widgets of the toolbar, in their order.
    pub(crate) fn tab_group_ends(&mut self) -> Vec<Id> {
        let Some(mut group) = self.tab_group_open.take() else {
            return Vec::new();
        };
        group.to = self.focusable.len();
        let members: Vec<Id> = self.tab_group_members(&group).collect();
        if let Some(focused) = self.focused_widget.filter(|id| members.contains(id)) {
            self.tab_group_last.insert(group.id, focused);
        }
        self.tab_groups.push(group);
        members
    }

    /// While nothing has the keyboard, Tab goes first to the widget that
    /// registers next in this frame: the part under the pointer calls this
    /// before its own widgets, so that Tab starts with them.
    pub fn tab_starts_here(&mut self) {
        self.tab_start = Some(self.focusable.len());
    }

    /// Focus the first focusable widget registered under `scope`.
    pub fn focus_first_in_scope(&mut self, scope: Id) {
        let mut inside = self.focusable.iter().filter(|(_, s)| *s == Some(scope));
        // A menu of only disabled actions can still explain them.
        let first = inside.clone().next();
        let usable = inside.find(|(id, _)| !self.skip_on_entry.contains(id));
        if let Some(&(id, _)) = usable.or(first) {
            self.move_focus(id);
        }
    }

    /// How many widgets have registered in this frame.
    pub(crate) fn focusable_count(&self) -> usize {
        self.focusable.len()
    }

    /// The first widget that registered after so many gets the keyboard.
    pub(crate) fn focus_first_after(&mut self, count: usize) {
        if let Some((id, _)) = self.focusable.get(count).copied() {
            self.move_focus(id);
        }
    }

    /// The widgets drawn under `scope` so far that can have the keyboard.
    pub(crate) fn focusable_in(&self, scope: Id) -> Vec<Id> {
        let inside = self.focusable.iter().filter(|(_, s)| *s == Some(scope));
        inside.map(|(id, _)| *id).collect()
    }

    pub(crate) fn is_area(&self, id: Id) -> bool {
        self.areas.contains_key(&id)
    }

    /// See [`Context::drop_absent_focus`](super::Context::drop_absent_focus).
    pub(super) fn drop_absent_focus(&mut self) {
        let drawn = |id: &Id| self.focusable.iter().any(|(i, _)| i == id);
        self.focused_widget = self.focused_widget.filter(drawn);
    }

    pub fn get_or_default(&mut self, id: Id) -> &mut WidgetMemory {
        self.widgets.entry(id).or_default()
    }

    /// Read typed state of type `T` previously stored under `id`. Returns
    /// `None` if nothing of that type is stored. Read-only access does not
    /// extend the entry's GC lifetime — persistent widgets should touch
    /// their state through [`data_get_or_insert_with`](Self::data_get_or_insert_with)
    /// each frame.
    pub fn data_get<T: 'static>(&self, id: Id) -> Option<&T> {
        self.data
            .get(&(id, TypeId::of::<T>()))
            .and_then(|e| e.value.downcast_ref::<T>())
    }

    /// Mutable typed access; marks the slot alive for this frame. `None` if
    /// nothing of type `T` is stored under `id`.
    pub fn data_get_mut<T: 'static>(&mut self, id: Id) -> Option<&mut T> {
        let entry = self.data.get_mut(&(id, TypeId::of::<T>()))?;
        entry.seen_this_frame = true;
        entry.value.downcast_mut::<T>()
    }

    /// Fetch the `T` stored under `id`, inserting `default()` first if
    /// absent. Marks the slot alive for this frame. This is the primary
    /// accessor widgets use to persist typed state across frames.
    pub fn data_get_or_insert_with<T: 'static>(
        &mut self,
        id: Id,
        default: impl FnOnce() -> T,
    ) -> &mut T {
        let entry = self
            .data
            .entry((id, TypeId::of::<T>()))
            .or_insert_with(|| DataEntry {
                value: Box::new(default()),
                seen_this_frame: true,
                frames_unseen: 0,
            });
        entry.seen_this_frame = true;
        entry
            .value
            .downcast_mut::<T>()
            .expect("data slot type mismatch (Id + TypeId collision)")
    }

    /// Overwrite (or insert) the `T` stored under `id`. Marks it alive.
    pub fn data_insert<T: 'static>(&mut self, id: Id, value: T) {
        self.data.insert(
            (id, TypeId::of::<T>()),
            DataEntry {
                value: Box::new(value),
                seen_this_frame: true,
                frames_unseen: 0,
            },
        );
    }

    /// Drop the `T` stored under `id`, returning it if present.
    pub fn data_remove<T: 'static>(&mut self, id: Id) -> Option<T> {
        self.data
            .remove(&(id, TypeId::of::<T>()))
            .and_then(|e| e.value.downcast::<T>().ok())
            .map(|b| *b)
    }

    pub fn area(&self, id: Id) -> Option<&AreaState> {
        self.areas.get(&id)
    }

    /// Fetch (or create, front-most) the persistent state for a floating
    /// area, marking it alive for this frame.
    pub fn area_entry(&mut self, id: Id, default_pos: Pos2, order: Order) -> &mut AreaState {
        let next_z = &mut self.next_area_z;
        let entry = self.areas.entry(id).or_insert_with(|| {
            let z = *next_z;
            *next_z += 1;
            AreaState {
                pos: default_pos,
                size: Vec2::ZERO,
                order,
                z,
                interactable: true,
                seen_this_frame: false,
                frames_unseen: 0,
            }
        });
        // A dialog that opens again is over the window that it is about.
        let opens = !entry.seen_this_frame && !self.modal_windows.contains(&id);
        if order == Order::Modal && opens {
            entry.z = *next_z;
            *next_z += 1;
        }
        entry.order = order;
        entry.seen_this_frame = true;
        entry
    }

    /// Raise `id` above every other area in its order class.
    pub fn bring_area_to_front(&mut self, id: Id) {
        let z = self.next_area_z;
        if let Some(area) = self.areas.get_mut(&id) {
            area.z = z;
            self.next_area_z += 1;
        }
    }

    /// True when `id` is the front-most area of its order class.
    pub fn is_area_front(&self, id: Id) -> bool {
        let Some(area) = self.areas.get(&id) else {
            return false;
        };
        self.areas
            .values()
            .filter(|a| a.order == area.order)
            .all(|a| a.z <= area.z)
    }

    pub(super) fn modal_window_open(&self) -> bool {
        !self.modal_windows.is_empty()
    }

    /// How many modal windows were drawn in the last frame, one over the other.
    pub fn modal_windows_open(&self) -> usize {
        self.modal_windows.len()
    }

    /// The modal window in front of those that are drawn in this frame, which may have opened
    /// in it.
    pub(super) fn front_modal(&self) -> Option<Id> {
        let open = self.areas.iter().filter(|(_, area)| area.is_open_modal());
        open.max_by_key(|(_, area)| area.z).map(|(id, _)| *id)
    }

    /// Has one been drawn in the frame that just ended, and not in the one before? Must be
    /// called before [`begin_frame`](Self::begin_frame), as [`hovered_area`](Self::hovered_area).
    /// One that is a surface of the stack itself, as `on_stack` tells, does not count: it would
    /// close itself.
    pub(super) fn modal_window_opened(&self, on_stack: impl Fn(Id) -> bool) -> bool {
        let mut open = self.areas.iter().filter(|(_, area)| area.is_open_modal());
        open.any(|(id, _)| !self.modal_windows.contains(id) && !on_stack(*id))
    }

    /// Topmost interactable area at `pointer` using last-frame rects, or
    /// the front-most modal when the pointer is outside every modal-or-
    /// higher area (a modal blocks everything below it). `None` means the
    /// root UI owns the pointer.
    ///
    /// Must be called *before* [`begin_frame`](Self::begin_frame) clears
    /// the `seen_this_frame` flags: only areas alive last frame count.
    /// Area entries themselves are never evicted so closed windows keep
    /// their position/size for when they reopen.
    pub fn hovered_area(&self, pointer: Option<Pos2>) -> Option<Id> {
        let mut top: Option<(Order, u64, Id)> = None;
        let mut front_modal: Option<(u64, Id)> = None;
        for (&id, a) in &self.areas {
            if !a.interactable || !a.seen_this_frame {
                continue;
            }
            if a.order == Order::Modal && front_modal.is_none_or(|(z, _)| a.z > z) {
                front_modal = Some((a.z, id));
            }
            if let Some(p) = pointer
                && a.rect().contains(p)
                && top.is_none_or(|(o, z, _)| (a.order, a.z) > (o, z))
            {
                top = Some((a.order, a.z, id));
            }
        }
        match (top, front_modal) {
            (Some((order, _, id)), Some((_, modal_id))) => {
                // One modal window over another blocks that, too.
                if order > Order::Modal {
                    Some(id)
                } else {
                    Some(modal_id)
                }
            }
            (Some((_, _, id)), None) => Some(id),
            (None, Some((_, modal_id))) => Some(modal_id),
            (None, None) => None,
        }
    }

    /// True when `pointer` is over the rect of any widget visited this
    /// frame. Drives [`FrameOutput::wants_pointer`](crate::context::FrameOutput::wants_pointer)
    /// for hosts that embed the UI over a scene.
    pub fn any_widget_contains(&self, pointer: Option<Pos2>) -> bool {
        let Some(p) = pointer else { return false };
        self.widgets
            .values()
            .any(|w| w.seen_this_frame && w.last_rect.contains(p))
    }

    /// True if `p` lies inside any topmost (`Order::Tooltip`) area alive
    /// this frame. Menu panels, submenu flyouts, and combo popups all file
    /// `Tooltip` areas, so outside-click close checks use this to avoid
    /// closing a parent menu when the click lands in a nested popup.
    pub fn topmost_area_contains(&self, p: Pos2) -> bool {
        self.areas
            .values()
            .any(|a| a.order == Order::Tooltip && a.seen_this_frame && a.rect().contains(p))
    }

    /// Run at the start of each frame, before any widget code runs.
    /// Marks every entry as not-yet-seen so we can detect dead widgets.
    pub fn begin_frame(&mut self) {
        self.focusable.clear();
        self.skip_on_entry.clear();
        self.text_fields.clear();
        self.focus_move_requested = None;
        self.focus_scope_requested = None;
        self.scroll_to = None;
        self.list_opens = None;
        self.tab_start = None;
        self.tab_groups.clear();
        self.tab_group_open = None;
        self.text_focus_before = std::mem::take(&mut self.text_focus);
        self.took_typed = false;
        self.list_focus = None;
        self.typed_now = None;
        for entry in self.widgets.values_mut() {
            entry.seen_this_frame = false;
        }
        self.modal_windows.clear();
        for (id, area) in &mut self.areas {
            if area.is_open_modal() {
                self.modal_windows.push(*id);
            }
            area.seen_this_frame = false;
        }
        for entry in self.data.values_mut() {
            entry.seen_this_frame = false;
        }
    }

    /// Run at the end of each frame, after all widget code has run.
    /// Drops entries that haven't been seen for more than `keep_for`
    /// frames (a small grace window so transiently-hidden widgets
    /// don't lose their animation state immediately).
    pub fn end_frame(&mut self, keep_for: u8) {
        let left = self.leave_text.take();
        // Also one that was not drawn. Another one may have the keyboard by now.
        if left.is_some() && self.focused_widget == left {
            self.focused_widget = None;
        }
        self.widgets.retain(|_, entry| {
            if entry.seen_this_frame {
                entry.frames_unseen = 0;
                true
            } else {
                entry.frames_unseen = entry.frames_unseen.saturating_add(1);
                entry.frames_unseen <= keep_for
            }
        });
        self.data.retain(|_, entry| {
            if entry.seen_this_frame {
                entry.frames_unseen = 0;
                true
            } else {
                entry.frames_unseen = entry.frames_unseen.saturating_add(1);
                entry.frames_unseen <= keep_for
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_starts_on_a_command_but_arrows_can_reach_its_disabled_neighbours() {
        let mut mem = Memory::default();
        let menu = Id::new("edit");
        let undo = menu.with("undo");
        let preferences = menu.with("preferences");
        mem.register_focusable(undo, Some(menu));
        mem.skip_on_entry.push(undo);
        mem.focus_first_in_scope(menu);
        assert_eq!(mem.focused_widget, Some(undo));
        mem.register_focusable(preferences, Some(menu));
        mem.focus_first_in_scope(menu);
        assert_eq!(mem.focused_widget, Some(preferences));
        mem.focus_next(true, None);
        assert_eq!(mem.focused_widget, Some(undo));
    }

    /// The document tabs are drawn with the dock, after the toolbar that is below them.
    #[test]
    fn a_stop_that_registers_late_goes_to_its_place_and_a_toolbar_stays_whole() {
        let mut mem = Memory::default();
        let id = |name: &str| Id::ROOT.with(name);
        mem.register_focusable(id("menu"), None);
        let place = mem.tab_place();
        mem.tab_group_starts(id("toolbar"), None);
        mem.register_focusable(id("add"), None);
        mem.register_focusable(id("play"), None);
        mem.tab_group_ends();
        mem.register_focusable(id("panel"), None);
        mem.register_focusable_at(place, id("tabs"), None);

        let mut order = Vec::new();
        for _ in 0..5 {
            mem.focus_next(false, None);
            order.extend(mem.focused_widget);
        }
        let names = ["menu", "tabs", "add", "panel", "menu"];
        assert_eq!(order, names.map(id));
    }

    #[test]
    fn typed_store_round_trip() {
        let mut mem = Memory::default();
        let id = Id::ROOT.with("widget");
        mem.data_insert::<u32>(id, 7);
        assert_eq!(mem.data_get::<u32>(id), Some(&7));
        *mem.data_get_mut::<u32>(id).unwrap() += 1;
        assert_eq!(mem.data_get::<u32>(id), Some(&8));
        assert_eq!(mem.data_remove::<u32>(id), Some(8));
        assert_eq!(mem.data_get::<u32>(id), None);
    }

    #[test]
    fn typed_store_type_isolation() {
        let mut mem = Memory::default();
        let id = Id::ROOT.with("widget");
        mem.data_insert::<u32>(id, 1);
        mem.data_insert::<f32>(id, 2.5);
        assert_eq!(mem.data_get::<u32>(id), Some(&1));
        assert_eq!(mem.data_get::<f32>(id), Some(&2.5));
    }

    #[test]
    fn typed_store_get_or_insert() {
        let mut mem = Memory::default();
        let id = Id::ROOT.with("widget");
        assert_eq!(*mem.data_get_or_insert_with::<u32>(id, || 5), 5);
        // Second call ignores the default and returns the stored value.
        assert_eq!(*mem.data_get_or_insert_with::<u32>(id, || 99), 5);
    }

    #[test]
    fn typed_store_gc_evicts_untouched() {
        let mut mem = Memory::default();
        let id = Id::ROOT.with("widget");
        mem.data_insert::<u32>(id, 1);

        // Touched each frame → survives.
        for _ in 0..4 {
            mem.begin_frame();
            assert!(mem.data_get_mut::<u32>(id).is_some());
            mem.end_frame(2);
        }
        assert_eq!(mem.data_get::<u32>(id), Some(&1));

        // Untouched for longer than the grace window → evicted.
        for _ in 0..4 {
            mem.begin_frame();
            mem.end_frame(2);
        }
        assert_eq!(mem.data_get::<u32>(id), None);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serde_round_trip_persists_widgets_and_areas() {
        use crate::layer::Order;

        let mut mem = Memory::default();
        let wid = Id::ROOT.with("button");
        let w = mem.get_or_default(wid);
        w.last_rect = Rect::from_min_size(Pos2::new(1.0, 2.0), Vec2::new(30.0, 12.0));
        w.hover_anim = 0.75;
        w.bool_state = true;

        let aid = Id::ROOT.with("window");
        let area = mem.area_entry(aid, Pos2::new(40.0, 50.0), Order::Middle);
        area.size = Vec2::new(200.0, 120.0);

        // The typed any-map is intentionally not serialized.
        mem.data_insert::<u32>(wid, 99);

        let json = serde_json::to_string(&mem).unwrap();
        let back: Memory = serde_json::from_str(&json).unwrap();

        let rw = back.get(wid).expect("widget restored");
        assert_eq!(rw.hover_anim, 0.75);
        assert!(rw.bool_state);
        assert_eq!(rw.last_rect.min, Pos2::new(1.0, 2.0));

        let ra = back.area(aid).expect("area restored");
        assert_eq!(ra.pos, Pos2::new(40.0, 50.0));
        assert_eq!(ra.size, Vec2::new(200.0, 120.0));
        assert_eq!(ra.order, Order::Middle);

        // Skipped fields come back at their defaults.
        assert_eq!(back.data_get::<u32>(wid), None);
        assert_eq!(back.active_widget, None);
    }
}
