//! Top-level GUI context.
//!
//! [`Context`] owns the [`Memory`] (per-widget state that survives across
//! frames), the per-frame paint list, and the processed pointer/keyboard
//! input state. Widgets read these and append paint commands during the
//! frame.

mod dnd;
mod memory;
mod modal;
mod ui;

pub use dnd::DragDrop;
pub use memory::{AreaState, Memory, WidgetMemory};
pub use modal::DismissCause;
pub use ui::{Align, Direction, Ui, UiOptions};

use modal::ModalStack;

use std::collections::VecDeque;
use std::time::Duration;

use crate::id::Id;
use crate::input::{Event, Key, Modifiers, MouseButton, RawInput};
use crate::layer::Order;
use crate::math::{Pos2, Rect, Vec2};
use crate::paint::PaintCmd;
use crate::paint::TextureId;
use crate::style::Style;
use crate::ui_tree::{Recorder, UiTree};

/// Pictures for the buttons that widgets have of their own: [`Context::icons`].
#[derive(Clone, Copy, Debug, Default)]
pub struct WidgetIcons {
    /// Of a [`SearchField`](crate::widgets::SearchField).
    pub search: Option<TextureId>,
    /// Back to the value from before: at the end of a [`FormRow`](crate::widgets::FormRow).
    pub reset: Option<TextureId>,
    /// Before the text of a warning.
    pub warning: Option<TextureId>,
    /// Before the text of what stops a save.
    pub error: Option<TextureId>,
    /// Of [`Button::add`](crate::widgets::Button::add).
    pub add: Option<TextureId>,
}

#[derive(Default)]
pub struct Context {
    /// Per-widget persistent state.
    pub memory: Memory,
    /// Paint commands accumulated this frame.
    pub paint: Vec<PaintCmd>,
    /// Overlay paint commands — appended *after* `paint` at end_frame so
    /// they render on top of the regular UI. Used by floating things:
    /// ComboBox dropdowns, tooltips, context menus.
    pub overlay_paint: Vec<PaintCmd>,
    /// Processed input state (pointer + click flags). Refreshed from
    /// `RawInput.events` at the start of every frame.
    pub input: InputState,
    /// Active style; read by widgets every frame. Swap freely between
    /// frames to retheme the UI.
    pub style: Style,
    /// The pictures on the buttons that widgets have of their own. The host
    /// sets them once; without them those buttons are drawn with lines.
    pub icons: WidgetIcons,
    /// In-flight drag-and-drop payload (type-erased).
    pub dnd: DragDrop,

    screen_rect: Rect,
    pixels_per_point: f32,
    time: f64,
    predicted_dt: f32,
    frame_index: u64,
    inside_frame: bool,

    /// Finished floating-layer command lists for this frame; sorted by
    /// `(Order, z)` and appended after `paint` at end_frame.
    layers: Vec<(Id, Order, Vec<PaintCmd>)>,
    /// Saved parent buffers while painting into a floating layer.
    layer_stack: Vec<Vec<PaintCmd>>,
    /// Area owning the pointer this frame (topmost at the pointer using
    /// last-frame rects; modal-aware). `None` = the root UI.
    hovered_area: Option<Id>,
    /// Explicit pointer claim for this frame (e.g. a dock tab drag whose
    /// state lives outside `Memory`); reset at begin_frame, OR-ed into
    /// [`FrameOutput::owns_pointer`].
    pointer_claimed: bool,
    /// Cursor requested by widgets this frame; reset to `Default` at
    /// begin_frame, reported through [`FrameOutput::cursor_icon`].
    cursor_icon: CursorIcon,
    /// Earliest repaint request made this frame (`None` = only repaint on
    /// new input). Reported through [`FrameOutput::repaint_after`].
    repaint_after: Option<Duration>,
    /// Content hash of the previous frame's merged paint list; compared at
    /// end_frame to report [`FrameOutput::paint_changed`].
    last_paint_hash: Option<u64>,
    /// Single-instance tooltip arbitration (hover timer + last-wins anchor).
    pub(crate) tooltip: TooltipState,
    /// Open transient surfaces (context menus, popups, combo dropdowns, menu
    /// flyouts). Dismissal is resolved here once per frame — see
    /// [`modal`](self::modal).
    modals: ModalStack,
    /// See [`escape_is_for`](Self::escape_is_for), and the frame in which it was said.
    escape: Option<(Id, u64)>,
    escaped: Option<Id>,
    /// Input for the next frames: see [`next_step`](Self::next_step).
    waiting: VecDeque<InputStep>,
    /// The next frame gets none of it.
    holds_input: bool,
    /// Did the window lose focus (or minimize) this frame? Drives modal
    /// dismissal and, for hosts, drag abort. Edge flag, reset every frame.
    focus_lost: bool,
    /// Inverted so `Default` means "focused" — only an [`Event::Focused`]
    /// event ever sets it.
    unfocused: bool,
    /// Names every widget of the frame while a script drives the UI; `None`
    /// costs a widget one branch. See [`ui_tree`](crate::ui_tree).
    pub(crate) tree: Option<Box<Recorder>>,
}

/// Cross-frame tooltip state. Widgets file requests during the frame
/// (`pending`, last one wins = topmost); begin_frame commits the winner
/// and starts the hover timer. The tooltip paints only once the pointer
/// has rested on the same anchor for the delay.
#[derive(Default)]
pub(crate) struct TooltipState {
    /// Anchor that won last frame's arbitration.
    pub committed: Option<u64>,
    /// Time the committed anchor was first hovered.
    pub hover_start: f64,
    /// This frame's requests; last caller wins.
    pub pending: Option<u64>,
    /// Guards against double paint if two widgets share an anchor hash.
    pub shown_this_frame: bool,
    /// The panel whose rows are being drawn, and the area it is in: see
    /// [`Ui::rows_of_panel`].
    pub rows: Option<(Option<Id>, Rect)>,
}

/// What one frame gets of the input.
#[derive(Debug, Default)]
struct InputStep {
    events: Vec<Event>,
    modifiers: Modifiers,
    /// When it came: a slow frame does not make a double click a slow one.
    time: f64,
}

impl InputStep {
    /// Only the last place of the pointer counts, so the next step may follow in the same
    /// frame.
    fn only_moves(&self) -> bool {
        let is_move = |event: &Event| {
            matches!(
                event,
                Event::PointerMoved(_)
                    | Event::PointerGone
                    | Event::Scroll(_)
                    | Event::Resized(_)
                    | Event::Key { pressed: false, .. }
            )
        };
        self.events.iter().all(is_move)
    }
}

impl Context {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin_frame(&mut self, input: RawInput) {
        debug_assert!(
            !self.inside_frame,
            "begin_frame called twice without an intervening end_frame"
        );
        self.screen_rect = input.screen_rect;
        self.pixels_per_point = if input.pixels_per_point > 0.0 {
            input.pixels_per_point
        } else {
            1.0
        };
        self.predicted_dt = input.predicted_dt.max(0.0);
        self.time = input.time;
        let step = self.next_step(InputStep {
            events: input.events,
            modifiers: input.modifiers,
            time: input.time,
        });
        self.input.modifiers = step.modifiers;
        let mut leaves_text = false;
        self.input.advance_frame();
        self.focus_lost = false;
        for ev in &step.events {
            leaves_text |= matches!(ev, Event::LeaveText);
            if let Event::Focused(now) = ev {
                if !*now && !self.unfocused {
                    self.focus_lost = true;
                }
                self.unfocused = !*now;
            }
            match ev {
                Event::PointerButton { pressed: true, .. } => self.memory.focus_by_mouse = true,
                Event::Key {
                    key, pressed: true, ..
                } if key.moves_focus() => self.memory.focus_by_mouse = false,
                _ => {}
            }
            self.input.apply_event(ev);
        }
        self.input.detect_double_press(step.time);
        // Rule 1: transient surfaces die here, before any widget reads the
        // input, so the dismissing press can be consumed on the way through.
        let window_opened = (self.memory).modal_window_opened(|id| self.modals.is_open(id));
        self.modals.resolve(
            &mut self.input,
            self.focus_lost,
            window_opened,
            self.frame_index,
        );
        let escape = self.escape.take();
        self.escaped = escape
            .filter(|(_, frame)| self.frame_index.saturating_sub(*frame) <= 1)
            .map(|(id, _)| id)
            .filter(|_| self.input.consume_key(Key::Escape));
        self.paint.clear();
        self.overlay_paint.clear();
        self.layers.clear();
        self.layer_stack.clear();
        self.cursor_icon = CursorIcon::Default;
        self.repaint_after = None;
        if !self.waiting.is_empty() {
            self.request_repaint();
        }
        if leaves_text && self.memory.text_focus {
            self.memory.leave_text = self.memory.focused_widget;
        }
        self.pointer_claimed = false;
        self.memory.popup_close_requested = false;
        // Uses last frame's `seen` flags, so this must run before
        // `memory.begin_frame()` clears them.
        self.hovered_area = self.memory.hovered_area(self.input.pointer_pos);
        self.memory.begin_frame();
        // Focus loss takes the OS pointer capture with it, so anything held is
        // now unanchored: drop the held flags and the active widget rather than
        // let them resume when the window comes back.
        if self.focus_lost {
            self.input.clear_held();
            self.memory.active_widget = None;
            self.dnd.clear();
        }
        // A click anywhere should clear focus; widgets then have a
        // chance to re-claim it during the frame.
        if self.input.pointer_pressed {
            self.memory.focused_widget = None;
        }
        // Commit last frame's tooltip request (last caller won = topmost
        // widget); an anchor change restarts the hover-delay timer.
        let pending = self.tooltip.pending.take();
        if pending != self.tooltip.committed {
            self.tooltip.committed = pending;
            self.tooltip.hover_start = self.time;
        }
        self.tooltip.shown_this_frame = false;
        if let Some(tree) = &mut self.tree {
            tree.begin_frame();
        }
        self.inside_frame = true;
    }

    /// What this frame gets of the input. A press or a release of a button is the last
    /// thing in its frame, and the keys before it have one of their own. A frame that gets
    /// both has no order among them, and it is the press that decides whose keys they are:
    /// a slow frame, or quick hands, would give them to the wrong widget. The same goes for
    /// what comes after Tab, Enter and Escape, which end a text. What comes later than the rest does not catch up with it,
    /// except with moves of the pointer: else a hand that never rests would be behind for
    /// good.
    fn next_step(&mut self, new: InputStep) -> InputStep {
        let (modifiers, time) = (new.modifiers, new.time);
        let empty = || InputStep {
            events: Vec::new(),
            modifiers,
            time,
        };
        let (mut step, mut has_keys, mut is_over) = (empty(), false, false);
        for event in new.events {
            let is_key = matches!(event, Event::Text(_) | Event::Key { pressed: true, .. });
            let button = match &event {
                Event::PointerButton { modifiers, .. } => Some(*modifiers),
                _ => None,
            };
            let leaves = matches!(event, Event::LeaveText);
            if (button.is_some() && has_keys) || (is_over && (is_key || leaves)) {
                self.waiting
                    .push_back(std::mem::replace(&mut step, empty()));
                (has_keys, is_over) = (false, false);
            }
            has_keys |= is_key;
            is_over |= matches!(
                &event,
                Event::Key {
                    key: Key::Tab | Key::Enter | Key::Escape,
                    pressed: true,
                    ..
                }
            );
            step.events.push(event);
            if button.is_some() || leaves {
                // Those of the batch may be up again.
                step.modifiers = button.unwrap_or(modifiers);
                self.waiting
                    .push_back(std::mem::replace(&mut step, empty()));
                (has_keys, is_over) = (false, false);
            }
        }
        if !step.events.is_empty() {
            self.waiting.push_back(step);
        }
        if std::mem::take(&mut self.holds_input) {
            return empty();
        }
        let mut now = self.waiting.pop_front().unwrap_or_else(empty);
        while now.only_moves() {
            // With Shift the wheel does something else.
            let fits = |next: &mut InputStep| next.modifiers == now.modifiers;
            let Some(next) = self.waiting.pop_front_if(fits) else {
                break;
            };
            now.events.extend(next.events);
            now.time = next.time;
        }
        now
    }

    /// Where Tab begins while nothing has the keyboard: the surface under the pointer, unless a
    /// modal window is over that.
    fn area_for_tab(&self) -> Option<Id> {
        let area = self.hovered_area.and_then(|id| self.memory.area(id));
        match self.memory.front_modal() {
            Some(front) if area.is_none_or(|it| it.order <= Order::Modal) => Some(front),
            _ => self.hovered_area,
        }
    }

    pub fn end_frame(&mut self) -> FrameOutput {
        debug_assert!(self.inside_frame, "end_frame called without begin_frame");
        if self.input.pointer_released {
            self.memory.active_widget = None;
            // Any drop target had its chance during the frame; a release
            // that reaches here means the drag ended over empty space.
            self.dnd.clear();
        }
        // Tab / Shift-Tab moves keyboard focus among widgets that registered
        // as focusable this frame. Handled here, after the whole UI has been
        // built, so the focus order is complete; the change lands next frame.
        let mut focus_moved = false;
        if let Some(tab) = self.input.key_presses.iter().find(|k| k.key == Key::Tab) {
            let backward = tab.modifiers.contains(Modifiers::SHIFT);
            self.memory.focus_next(backward, self.area_for_tab());
            focus_moved = true;
        }
        // Widget-requested focus moves (arrow-key list navigation, combo
        // "enter the dropdown"); same deferred handling as Tab.
        if let Some(scope) = self.memory.focus_scope_requested.take() {
            self.memory.focus_first_in_scope(scope);
            focus_moved = true;
        } else if let Some(backward) = self.memory.focus_move_requested.take() {
            self.memory.focus_next(backward, self.area_for_tab());
            focus_moved = true;
        }
        // The engine seam: does the UI claim this frame's pointer/keyboard,
        // or may the host route them to the scene underneath?
        let owns_pointer = self.pointer_claimed
            || self.hovered_area.is_some()
            || self.memory.active_widget.is_some()
            || self.dnd.is_dragging();
        let wants_pointer = owns_pointer || self.memory.any_widget_contains(self.input.pointer_pos);
        let focused = self.memory.focused_widget;
        let wants_keyboard = focused.is_some() && focused != self.memory.list_focus;
        if let Some(tree) = &mut self.tree {
            tree.end_frame();
        }
        self.memory.end_frame(8);
        self.memory.focus_moved = focus_moved;
        self.inside_frame = false;
        self.frame_index = self.frame_index.wrapping_add(1);
        debug_assert!(
            self.layer_stack.is_empty(),
            "begin_layer without matching end_layer"
        );
        // Floating layers render above the root paint, sorted by
        // (order class, stacking counter); legacy overlay commands
        // (tooltips, combo dropdowns) render last → on very top.
        let mut layers = std::mem::take(&mut self.layers);
        layers.sort_by_key(|(id, order, _)| (*order, self.memory.area(*id).map_or(0, |a| a.z)));
        let overlay = std::mem::take(&mut self.overlay_paint);
        let mut paint = std::mem::take(&mut self.paint);
        for (_, _, cmds) in layers {
            paint.extend(cmds);
        }
        paint.extend(overlay);
        let paint_hash = crate::paint::paint_hash(&paint);
        let paint_changed = self.last_paint_hash != Some(paint_hash);
        self.last_paint_hash = Some(paint_hash);
        FrameOutput {
            screen_rect: self.screen_rect,
            paint,
            paint_changed,
            wants_pointer,
            owns_pointer,
            wants_keyboard,
            cursor_icon: self.cursor_icon,
            repaint_after: self.repaint_after,
        }
    }

    /// Redirect subsequent `paint` pushes into a fresh floating layer.
    /// Every call must be paired with [`end_layer`](Self::end_layer).
    pub fn begin_layer(&mut self) {
        self.layer_stack.push(std::mem::take(&mut self.paint));
    }

    /// Close the current floating layer, filing its commands under
    /// `(id, order)` for z-sorted composition at end_frame.
    pub fn end_layer(&mut self, id: Id, order: Order) {
        let parent = self
            .layer_stack
            .pop()
            .expect("end_layer called without begin_layer");
        let cmds = std::mem::replace(&mut self.paint, parent);
        self.layers.push((id, order, cmds));
    }

    /// Area owning the pointer this frame (`None` = root UI).
    #[inline]
    pub fn hovered_area(&self) -> Option<Id> {
        self.hovered_area
    }

    /// Start or stop naming every widget of a frame (see
    /// [`ui_tree`](crate::ui_tree)). Takes effect from the next frame.
    pub fn record_ui_tree(&mut self, on: bool) {
        match (on, &self.tree) {
            (true, None) => self.tree = Some(Box::default()),
            (false, Some(_)) => self.tree = None,
            _ => {}
        }
    }

    /// True while widgets are being named. For names that cost something
    /// to build: `if ctx.recording() { … }`.
    #[inline]
    pub fn recording(&self) -> bool {
        self.tree.is_some()
    }

    /// True when the next widget gets its name from outside (a given name,
    /// or the field it is the value of), so that what it has for a label
    /// is not needed.
    pub(crate) fn next_is_named(&self) -> bool {
        self.tree.as_deref().is_some_and(Recorder::next_is_named)
    }

    /// The widgets of the last finished frame, when recording is on.
    pub fn ui_tree(&self) -> Option<&UiTree> {
        self.tree.as_deref().map(Recorder::last)
    }

    /// Open a name scope for code inside this crate that draws with no
    /// [`Ui`] at hand (the dock, table rows). Pair with
    /// [`pop_name`](Self::pop_name). Not public: an unpaired push would
    /// misname the rest of the frame, so hosts use the closure forms,
    /// [`Ui::named`] and [`Ui::named_field`].
    pub(crate) fn push_name(&mut self, name: &str) {
        if let Some(tree) = &mut self.tree {
            tree.push(name, false);
        }
    }

    pub(crate) fn pop_name(&mut self) {
        if let Some(tree) = &mut self.tree {
            tree.pop();
        }
    }

    /// Open a field scope ([`Ui::named_field`]), with no `Ui`.
    pub(crate) fn push_field_name(&mut self, name: &str) {
        if let Some(tree) = &mut self.tree {
            tree.push(name, true);
        }
    }

    /// Where a click on the widget `path` lands, by the last finished
    /// frame; or why a click would not reach it.
    pub fn widget_point(&self, path: &str) -> Result<Pos2, crate::ui_tree::Lookup> {
        use crate::ui_tree::Lookup;
        let widget = self.ui_tree().ok_or(Lookup::NotRecording)?.find(path)?;
        if !widget.visible() {
            return Err(Lookup::OutOfView);
        }
        let point = widget.center();
        if self.area_at(point) != widget.area() {
            return Err(Lookup::Covered);
        }
        Ok(point)
    }

    /// [`Ui::record`] for code that draws with no `Ui` (the dock): the
    /// widget is `scopes…/name` whatever scope is open, and `rect` is taken
    /// as it is, in the root UI. `name` is one segment.
    pub(crate) fn record_under(
        &mut self,
        scopes: &[&str],
        name: &str,
        id: Id,
        kind: crate::ui_tree::WidgetKind,
        label: &str,
        rect: Rect,
    ) -> Option<&mut crate::ui_tree::WidgetNode> {
        let tree = self.tree.as_mut()?;
        Some(tree.record_under(scopes, name, id, kind, label, rect))
    }

    /// The area a press at `p` would go to, by the last frame's layout
    /// (`None` = the root UI). Call between frames: a script uses it to tell
    /// whether the widget it is about to click is covered.
    pub fn area_at(&self, p: Pos2) -> Option<Id> {
        self.memory.hovered_area(Some(p))
    }

    /// Request a cursor for this frame (hovering a text field, a resize
    /// edge, …). Later callers win, so widgets drawn on top override the
    /// ones below them. Resets to [`CursorIcon::Default`] every frame.
    #[inline]
    pub fn set_cursor_icon(&mut self, icon: CursorIcon) {
        self.cursor_icon = icon;
    }

    /// Claim this frame's pointer for the UI (reported through
    /// [`FrameOutput::owns_pointer`]) even when no widget is active or
    /// hovered — e.g. a dock tab drag whose state lives outside `Memory`.
    /// Resets every frame.
    #[inline]
    pub fn claim_pointer(&mut self) {
        self.pointer_claimed = true;
    }

    /// The window lost focus (or was minimized) this frame. The OS drops
    /// pointer capture at the same moment, so any in-flight gesture is now
    /// unanchored — hosts should abort their drags (Rule 3). Edge flag.
    #[inline]
    pub fn focus_lost(&self) -> bool {
        self.focus_lost
    }

    /// Register (or refresh) a transient surface on the modal stack for this
    /// frame. Call order within a frame *is* the stack order, so a child popup
    /// drawn inside a menu shields its parent from the outside-press rule.
    #[inline]
    pub fn modal_push(&mut self, id: Id, rect: Rect) {
        self.modals.push(id, rect, None, self.frame_index);
    }

    /// The same for one that was opened from `anchor`: a press there is not outside,
    /// so that it still reaches the toggle.
    #[inline]
    pub fn modal_push_from(&mut self, id: Id, anchor: Rect, rect: Rect) {
        self.modals.push(id, rect, Some(anchor), self.frame_index);
    }

    /// Close `id` and everything stacked above it — the "a command ran, take
    /// the menu down" path.
    #[inline]
    pub fn modal_dismiss(&mut self, id: Id) {
        self.modals.remove(id);
    }

    /// Why `id` was dismissed by this frame's resolve step, if it was. Surfaces
    /// call this to clear their own open flag; the dismissing input has already
    /// been consumed by the time they see it.
    #[inline]
    pub fn modal_dismissed(&self, id: Id) -> Option<DismissCause> {
        self.modals.was_dismissed(id)
    }

    /// Did this frame's input close a transient surface? A press or a wheel
    /// turn that did is used up: a host that reads the same device by itself
    /// must not act on it as well.
    #[inline]
    pub fn modal_any_dismissed(&self) -> bool {
        self.modals.any_dismissed()
    }

    #[inline]
    pub fn modal_is_open(&self, id: Id) -> bool {
        self.modals.is_open(id)
    }

    /// Topmost open transient surface, if any.
    #[inline]
    pub fn modal_top(&self) -> Option<Id> {
        self.modals.top()
    }

    /// The next press of Escape is for `id` alone, and no other widget sees it. For a surface
    /// that leaves the other keys and the pointer to the host, and so is not on the modal stack:
    /// it says so in each frame in which it is there.
    pub fn escape_is_for(&mut self, id: Id) {
        self.escape = Some((id, self.frame_index));
    }

    /// Whether Escape was pressed for `id` in this frame.
    pub fn is_escaped(&self, id: Id) -> bool {
        self.escaped == Some(id)
    }

    /// Is any transient surface open? Hosts gate single-key shortcuts on this.
    #[inline]
    pub fn modal_any_open(&self) -> bool {
        !self.modals.is_empty()
    }

    /// May a global shortcut not fire because something modal is in the way?
    /// True for an open menu or popup ([`modal_any_open`](Self::modal_any_open))
    /// and for a modal window ([`Order::Modal`](crate::layer::Order::Modal))
    /// drawn last frame. The one query for "is the user in a dialog".
    #[inline]
    pub fn input_blocked_by_modal(&self) -> bool {
        self.modal_any_open() || self.memory.modal_window_open()
    }

    /// Was a modal window drawn last frame? For a panel that reads the pointer
    /// or a key by itself: it is behind the window, unless the window is its
    /// own.
    #[inline]
    pub fn modal_window_open(&self) -> bool {
        self.memory.modal_window_open()
    }

    /// Is `p` inside any open transient surface?
    #[inline]
    pub fn modal_contains(&self, p: Pos2) -> bool {
        self.modals.contains(p)
    }

    /// Does `p` fall inside a surface stacked strictly above `id`? For
    /// surfaces that host interactive content and must not shield their own
    /// body. Falls back to [`modal_contains`](Self::modal_contains) when `id`
    /// is not on the stack.
    #[inline]
    pub fn modal_contains_above(&self, id: Id, p: Pos2) -> bool {
        self.modals.contains_above(id, p)
    }

    /// Is `p` in a surface above `own` that is no floating area, but drawn by
    /// the panel it is in? A widget sees by itself that an area covers it
    /// ([`pointer_over`](Self::pointer_over)); under one of these it does not.
    pub fn modal_without_area_contains(&self, own: Option<Id>, p: Pos2) -> bool {
        let mut around = self.modals.around(own, p);
        around.any(|id| !self.memory.is_area(id))
    }

    /// Is any surface stacked strictly above `id` open? Falls back to
    /// [`modal_any_open`](Self::modal_any_open) when `id` is not on the stack.
    #[inline]
    pub fn modal_any_open_above(&self, id: Id) -> bool {
        self.modals.any_above(id)
    }

    /// Where a *right* press dismissed the stack this frame, if it did. The
    /// intent of right-clicking outside an open menu is unambiguous — dismiss,
    /// then open a fresh menu here — so the press is consumed but its position
    /// is handed on. Read with [`take_modal_reopen`](Self::take_modal_reopen)
    /// if you act on it.
    #[inline]
    pub fn modal_reopen_at(&self) -> Option<Pos2> {
        self.modals.reopen_at()
    }

    /// Claim the reopen position so only one surface acts on it.
    #[inline]
    pub fn take_modal_reopen(&mut self) -> Option<Pos2> {
        self.modals.take_reopen()
    }

    /// Is a text field currently holding keyboard focus? Single-key shortcuts
    /// must not fire while the user is typing.
    #[inline]
    pub fn text_focused(&self) -> bool {
        self.memory.text_focus
    }

    /// Does a text field have the keys, or did one have them last frame?
    /// Use for shortcuts before all fields have been drawn. The field that
    /// releases focus this frame still owns the key that ended the edit.
    #[inline]
    pub fn text_has_keys(&self) -> bool {
        self.text_focused() || self.text_was_focused()
    }

    /// Take the keyboard from a widget that was not drawn this frame. Call it
    /// at the end of a frame in which a key hid something; a click takes the
    /// keyboard away by itself. Not done on every frame: a list does not draw
    /// the rows that are scrolled away, and a rename there goes on.
    pub fn drop_absent_focus(&mut self) {
        self.memory.drop_absent_focus();
    }

    /// Take the keyboard from whatever widget has it, so the host's shortcuts
    /// work from the next frame. For a dialog that closes on Enter: its field
    /// is not drawn again, and the keys are the host's.
    pub fn clear_focus(&mut self) {
        self.memory.focused_widget = None;
    }

    /// Like a click beside the text field that has the keyboard: it gives that up, and its
    /// owner takes what is typed. In the next frame, before any input that is not drawn yet.
    /// For one that is to come after it: [`Event::LeaveText`].
    pub fn leave_text_first(&mut self) {
        if self.memory.text_focus {
            self.waiting.push_front(InputStep {
                events: vec![Event::LeaveText],
                modifiers: self.input.modifiers,
                time: self.time,
            });
        }
    }

    /// Whether that frame is still to come.
    pub fn is_leaving_text(&self) -> bool {
        let mut events = self.waiting.iter().flat_map(|step| &step.events);
        events.any(|event| matches!(event, Event::LeaveText))
    }

    /// The next frame draws as if nothing was pressed or moved since the last one. Its input
    /// waits for the frame after it.
    pub fn hold_input(&mut self) {
        self.holds_input = true;
    }

    /// Whether there is input that no frame had yet.
    pub fn has_waiting_input(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Did a text field hold the keyboard last frame? For shortcut handling
    /// before drawing the widgets, use [`text_has_keys`](Self::text_has_keys).
    #[inline]
    pub fn text_was_focused(&self) -> bool {
        self.memory.text_focus_before
    }

    /// Ask the host to repaint immediately (an animation is running).
    #[inline]
    pub fn request_repaint(&mut self) {
        self.request_repaint_after(Duration::ZERO);
    }

    /// Ask the host to repaint no later than `after` from now (a blinking
    /// caret, a timed toast). Multiple requests keep the earliest.
    pub fn request_repaint_after(&mut self, after: Duration) {
        self.repaint_after = Some(self.repaint_after.map_or(after, |cur| cur.min(after)));
    }

    /// True when the pointer is inside `rect` *and* not occluded by (or
    /// blocked from) a floating area other than `area`.
    pub fn pointer_over(&self, area: Option<Id>, rect: Rect) -> bool {
        self.input.pointer_in(rect) && self.hovered_area == area
    }

    /// Run a UI pass within a region. Convenience for the common case of
    /// filling the whole screen with a single top-level vertical layout.
    pub fn run_root<R>(
        &mut self,
        text: &mut crate::text::TextRenderer,
        rect: Rect,
        f: impl FnOnce(&mut Ui) -> R,
    ) -> R {
        let mut ui = Ui::new(self, text, rect, Direction::TopDown, UiOptions::default());
        f(&mut ui)
    }

    #[inline]
    pub fn screen_rect(&self) -> Rect {
        self.screen_rect
    }
    #[inline]
    pub fn pixels_per_point(&self) -> f32 {
        self.pixels_per_point
    }
    /// Pixels an image drawn into `rect` covers: the size to render it at.
    pub fn pixel_size(&self, rect: Rect) -> (u32, u32) {
        let px = rect.snap_to_pixels(self.pixels_per_point);
        (px.width().max(1.0) as u32, px.height().max(1.0) as u32)
    }
    /// A square `size` points around `center`, in points, with its edges on
    /// whole pixels and the same number of them wide wherever it lands: for
    /// an icon, which must not be resampled.
    pub fn snap_square(&self, center: Pos2, size: f32) -> Rect {
        let k = self.pixels_per_point;
        let px = (size * k).round();
        let min = Pos2::new(
            (center.x * k - px * 0.5).round() / k,
            (center.y * k - px * 0.5).round() / k,
        );
        Rect::from_min_size(min, Vec2::splat(px / k))
    }
    #[inline]
    pub fn dt(&self) -> f32 {
        self.predicted_dt
    }
    #[inline]
    /// No tooltip appears while this is called in each frame: for a window
    /// that took the keyboard and left the pointer on something behind it.
    pub fn hold_tooltips(&mut self) {
        self.tooltip.hover_start = self.time;
    }

    /// Something that is drawn by now has a tooltip for the place of the pointer. One that asks
    /// for its own after it takes that one away.
    pub fn wants_tooltip(&self) -> bool {
        self.tooltip.pending.is_some()
    }

    pub fn time(&self) -> f64 {
        self.time
    }
    #[inline]
    pub fn frame_index(&self) -> u64 {
        self.frame_index
    }
}

#[derive(Clone, Debug, Default)]
pub struct FrameOutput {
    pub screen_rect: Rect,
    pub paint: Vec<PaintCmd>,
    /// The merged paint list differs from the previous frame's (content
    /// hash). When false and `repaint_after` is `None`, the host can keep
    /// presenting the last rendered image instead of re-rendering.
    pub paint_changed: bool,
    /// The UI claims the pointer this frame: it is over a widget or a
    /// floating area, or a widget/drag is holding it. A host embedding the
    /// UI over a scene should not forward pointer input to the scene.
    pub wants_pointer: bool,
    /// Stronger than `wants_pointer`: the pointer is over a *floating*
    /// layer (popup/window), a pressed widget is holding it, or a
    /// drag-and-drop is active. A host stacking this UI over another UI
    /// toolkit (not just a scene) must withhold pointer events from the
    /// UI beneath while this is set, or clicks/drags on floating crusty
    /// windows leak through them.
    pub owns_pointer: bool,
    /// A widget has keyboard focus; the host should not treat keys as
    /// scene/game input.
    pub wants_keyboard: bool,
    /// Cursor the OS window should show, as requested by widgets this frame.
    pub cursor_icon: CursorIcon,
    /// Repaint scheduling hint: `Some(ZERO)` = repaint now (animating),
    /// `Some(d)` = repaint within `d`, `None` = idle until new input.
    pub repaint_after: Option<Duration>,
}

/// Backend-agnostic cursor shapes widgets can request via
/// [`Context::set_cursor_icon`]; the shell maps them to OS cursors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorIcon {
    #[default]
    Default,
    /// Hand with pointing finger (links, clickable chips).
    Pointer,
    /// I-beam over editable text.
    Text,
    /// Open hand: something grabbable (slider knob, pannable canvas).
    Grab,
    /// Closed hand while actively dragging.
    Grabbing,
    /// Horizontal resize (vertical splitter, column edge).
    ResizeEw,
    /// Vertical resize (horizontal splitter, row edge).
    ResizeNs,
    /// Diagonal ↘ resize (window corner).
    ResizeNwSe,
    /// Diagonal ↗ resize.
    ResizeNeSw,
    Move,
    NotAllowed,
    /// Precise picking (eyedropper, pixel selection).
    Crosshair,
}

/// Pointer/keyboard state distilled from a frame's [`RawInput::events`].
#[derive(Clone, Debug, Default)]
pub struct InputState {
    pub pointer_pos: Option<Pos2>,
    /// Where it was in this frame, one after the other: a slow frame gets many moves. `None`
    /// is outside of the window.
    pub pointer_path: Vec<Option<Pos2>>,
    /// Primary pointer button is currently held.
    pub pointer_down: bool,
    /// Primary pointer button transitioned to "down" this frame.
    pub pointer_pressed: bool,
    /// Primary pointer button transitioned to "up" this frame.
    pub pointer_released: bool,
    /// Where the last primary press was. Read it while `pointer_pressed` is
    /// true: `pointer_pos` may have moved on in the same frame.
    pub press_pos: Pos2,
    /// True while the most recent primary press was the second press of
    /// a double-click (quick + near the previous press). Persists until
    /// the next press, so a widget's release-click can test it:
    /// `response.clicked && press_was_double` = double-click.
    pub press_was_double: bool,
    /// Time of the previous primary press (double-click detection).
    last_press_time: f64,
    /// Position of the previous primary press (double-click detection).
    last_press_pos: Option<Pos2>,
    /// Secondary pointer button transitioned to "down" this frame
    /// (right-click — used to open context menus).
    pub right_pressed: bool,
    /// Middle pointer button is currently held (orbit-pan style drags).
    pub middle_down: bool,
    pub scroll_delta: crate::math::Vec2,
    pub modifiers: Modifiers,
    /// Characters typed this frame (composed text, IME-friendly when
    /// winit gives us text). Focused TextEdit appends these to its
    /// value.
    pub typed_text: String,
    /// Keys that transitioned to "pressed" this frame (used by
    /// TextEdit for Backspace / Enter / arrows). Filtered to printable
    /// non-letter keys plus modifiers when needed.
    pub key_presses: Vec<KeyPress>,
    /// Mouse buttons that transitioned to "pressed" this frame,
    /// including non-primary buttons (middle, back, forward).
    pub button_presses: Vec<MouseButton>,
    /// Secondary pointer button is currently *held*. Right-drag needs the held
    /// state, not just the press edge, to tell a pan from a context click.
    pub right_down: bool,
    /// Keys currently held, as opposed to `key_presses`, which is this frame's
    /// edges only. Needed for chords on non-modifier keys — Space+drag to pan,
    /// most obviously. Cleared on focus loss: the key-up will be delivered to
    /// whichever window took focus, not to us, so a held key would stick.
    keys_down: Vec<Key>,
}

#[derive(Clone, Copy, Debug)]
pub struct KeyPress {
    pub key: Key,
    pub modifiers: Modifiers,
    pub repeat: bool,
}

impl InputState {
    fn advance_frame(&mut self) {
        self.pointer_path.clear();
        // Edge flags reset every frame; the held flag persists.
        self.pointer_pressed = false;
        self.pointer_released = false;
        self.right_pressed = false;
        self.scroll_delta = crate::math::Vec2::ZERO;
        self.typed_text.clear();
        self.key_presses.clear();
        self.button_presses.clear();
    }

    /// Classify this frame's press (if any) as the second of a
    /// double-click. Called once per frame after events are applied.
    fn detect_double_press(&mut self, now: f64) {
        use crate::input::{DOUBLE_CLICK_DIST, DOUBLE_CLICK_TIME};

        if !self.pointer_pressed {
            return;
        }
        let near = match (self.pointer_pos, self.last_press_pos) {
            (Some(a), Some(b)) => {
                let (dx, dy) = (a.x - b.x, a.y - b.y);
                (dx * dx + dy * dy).sqrt() <= DOUBLE_CLICK_DIST
            }
            _ => false,
        };
        self.press_was_double = near && now - self.last_press_time <= DOUBLE_CLICK_TIME;
        if self.press_was_double {
            // A third quick click starts a fresh cycle instead of
            // chaining double-clicks.
            self.last_press_pos = None;
            self.last_press_time = f64::NEG_INFINITY;
        } else {
            self.last_press_pos = self.pointer_pos;
            self.last_press_time = now;
        }
    }

    fn apply_event(&mut self, ev: &Event) {
        match ev {
            Event::PointerMoved(p) => {
                self.pointer_pos = Some(*p);
                self.pointer_path.push(self.pointer_pos);
            }
            Event::PointerGone => {
                self.pointer_pos = None;
                self.pointer_path.push(None);
            }
            Event::PointerButton {
                pos,
                button,
                pressed,
                ..
            } => {
                self.pointer_pos = Some(*pos);
                self.pointer_path.push(self.pointer_pos);
                if *pressed {
                    self.button_presses.push(*button);
                }
                if matches!(button, MouseButton::Primary) {
                    if *pressed && !self.pointer_down {
                        self.pointer_pressed = true;
                        self.press_pos = *pos;
                    }
                    if !*pressed && self.pointer_down {
                        self.pointer_released = true;
                    }
                    self.pointer_down = *pressed;
                }
                if matches!(button, MouseButton::Secondary) {
                    if *pressed && !self.right_down {
                        self.right_pressed = true;
                    }
                    self.right_down = *pressed;
                }
                if matches!(button, MouseButton::Middle) {
                    self.middle_down = *pressed;
                }
            }
            Event::Scroll(delta) => {
                self.scroll_delta += *delta;
            }
            Event::Text(s) => {
                self.typed_text.push_str(s);
            }
            Event::Key {
                key,
                pressed,
                repeat,
                modifiers,
            } => {
                if *pressed {
                    self.key_presses.push(KeyPress {
                        key: *key,
                        modifiers: *modifiers,
                        repeat: *repeat,
                    });
                    if !self.keys_down.contains(key) {
                        self.keys_down.push(*key);
                    }
                } else {
                    self.keys_down.retain(|k| k != key);
                }
            }
            _ => {}
        }
    }

    /// Is `key` currently held? (`key_pressed` is the press *edge*.)
    #[inline]
    pub fn key_down(&self, key: Key) -> bool {
        self.keys_down.contains(&key)
    }

    /// Forget every held key/button. Called on focus loss, where the matching
    /// releases will never arrive.
    pub(crate) fn clear_held(&mut self) {
        self.keys_down.clear();
        self.pointer_down = false;
        self.middle_down = false;
        self.right_down = false;
    }

    /// True when the pointer is within `rect` (or there's no pointer).
    pub fn pointer_in(&self, rect: Rect) -> bool {
        self.pointer_pos.is_some_and(|p| rect.contains(p))
    }

    /// Returns true once if a press of `key` happened this frame, repeat or
    /// not. Convenience for widgets that don't care about modifiers.
    pub fn key_pressed(&self, key: Key) -> bool {
        self.key_presses.iter().any(|k| k.key == key)
    }

    /// The *first* press of `key` — the OS auto-repeat stream excluded.
    ///
    /// Together with [`key_repeated`](Self::key_repeated) this is the
    /// coalescing hook for held-key gestures: open one undo transaction on the
    /// initial press, extend it while repeats keep arriving, and commit it when
    /// they stop. Holding an arrow key to nudge a node should leave one entry
    /// on the undo stack, not forty.
    pub fn key_pressed_initial(&self, key: Key) -> bool {
        self.key_presses.iter().any(|k| k.key == key && !k.repeat)
    }

    /// An auto-repeat of `key` arrived this frame (the key is being held).
    pub fn key_repeated(&self, key: Key) -> bool {
        self.key_presses.iter().any(|k| k.key == key && k.repeat)
    }

    /// True if `shortcut` (key + exact modifier set) was pressed this frame,
    /// without consuming it. Use [`consume_shortcut`](Self::consume_shortcut)
    /// when only one handler should fire.
    pub fn shortcut_pressed(&self, shortcut: crate::input::Shortcut) -> bool {
        self.key_presses
            .iter()
            .any(|k| k.key == shortcut.key && k.modifiers == shortcut.modifiers)
    }

    /// Remove every press of `key` this frame so later handlers won't see it.
    /// Returns whether anything was removed.
    pub fn consume_key(&mut self, key: Key) -> bool {
        let before = self.key_presses.len();
        self.key_presses.retain(|k| k.key != key);
        self.key_presses.len() != before
    }

    /// Swallow this frame's pointer press entirely — the press edge, the
    /// button list and the double-click classification. The *held* flags
    /// (`pointer_down`, `middle_down`) survive, so a consumed press still
    /// can't turn into a phantom drag: widgets only ever become active on the
    /// press edge.
    pub fn consume_press(&mut self) {
        self.pointer_pressed = false;
        self.right_pressed = false;
        self.press_was_double = false;
        self.button_presses.clear();
    }

    /// Leaves no key, no typed text and no pointer press of this frame to what is drawn
    /// later. A pointer that went up and the wheel stay, as does what is held.
    pub fn consume_keys_and_presses(&mut self) {
        self.key_presses.clear();
        self.typed_text.clear();
        self.consume_press();
    }

    /// Like [`shortcut_pressed`](Self::shortcut_pressed) but removes the
    /// matching press so later handlers in the same frame won't also see it.
    pub fn consume_shortcut(&mut self, shortcut: crate::input::Shortcut) -> bool {
        if let Some(pos) = self
            .key_presses
            .iter()
            .position(|k| k.key == shortcut.key && k.modifiers == shortcut.modifiers)
        {
            self.key_presses.remove(pos);
            true
        } else {
            false
        }
    }
}
