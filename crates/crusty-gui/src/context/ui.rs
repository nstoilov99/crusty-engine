//! Cursor-based immediate-mode UI handle.
//!
//! A [`Ui`] borrows the [`Context`](super::Context) and a
//! [`TextRenderer`](crate::text::TextRenderer) for the duration of a
//! single layout pass, and tracks a "cursor" that advances as widgets
//! allocate space inside the available rect.

use crate::context::Context;
use crate::id::Id;
use crate::math::{Pos2, Rect, Vec2};
use crate::paint::{PaintCmd, RectShape};
use crate::text::TextRenderer;
use crate::ui_tree::{WidgetKind, WidgetNode};
use std::any::TypeId;

/// Pointer travel (px) before a press inside a drag source turns into an
/// actual drag, so a click doesn't accidentally start dragging.
const DRAG_THRESHOLD: f32 = 4.0;

/// Direction the cursor advances when widgets allocate space.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    TopDown,
    LeftToRight,
}

/// Position of a group within its available cross/main extent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Align {
    /// Flush to the start (left / top).
    Min,
    /// Centered in the available extent.
    Center,
    /// Flush to the end (right / bottom).
    Max,
}

#[derive(Clone, Copy, Debug)]
pub struct UiOptions {
    /// Padding inside the available rect before the cursor starts.
    pub padding: Vec2,
    /// Space between consecutive widgets in the layout direction.
    pub spacing: f32,
}

impl Default for UiOptions {
    fn default() -> Self {
        Self {
            padding: Vec2::splat(12.0),
            spacing: 8.0,
        }
    }
}

pub struct Ui<'a> {
    pub(crate) ctx: &'a mut Context,
    pub(crate) text: &'a mut TextRenderer,
    available: Rect,
    cursor: Pos2,
    direction: Direction,
    spacing: f32,
    /// In a [`row`](Self::row): how high it is.
    row_h: Option<f32>,
    /// Salt for child Ids — every widget gets `parent_id.with(index)`.
    next_index: u64,
    /// Tracks the bounding box of all child widgets so callers can know
    /// how much space the Ui actually used.
    used: Rect,
    /// Id namespace prefix. Every widget Id is derived from this, so
    /// otherwise-identical labels in different Uis (e.g. two docked
    /// panels) get distinct Ids and don't collide in Memory.
    root_id: Id,
    /// Floating area this Ui belongs to (`None` = root UI). Drives
    /// occlusion-aware hit testing in [`contains_pointer`](Self::contains_pointer).
    area: Option<Id>,
    /// Hit-test bound. Widget rects are intersected with this before testing
    /// the pointer, so content that overflows its container (e.g. a dock
    /// panel) can't be clicked outside the container's bounds. Defaults to
    /// the Ui's full rect; scroll viewports and clipped containers narrow it.
    clip: Rect,
}

impl<'a> Ui<'a> {
    pub fn new(
        ctx: &'a mut Context,
        text: &'a mut TextRenderer,
        rect: Rect,
        direction: Direction,
        opts: UiOptions,
    ) -> Self {
        Self::with_root(ctx, text, rect, direction, opts, Id::ROOT.with("ui"))
    }

    pub fn with_root(
        ctx: &'a mut Context,
        text: &'a mut TextRenderer,
        rect: Rect,
        direction: Direction,
        opts: UiOptions,
        root_id: Id,
    ) -> Self {
        let available = rect.shrink2(opts.padding);
        let cursor = available.min;
        Self {
            ctx,
            text,
            available,
            cursor,
            direction,
            spacing: opts.spacing,
            row_h: None,
            next_index: 0,
            used: Rect::from_min_size(cursor, Vec2::ZERO),
            root_id,
            area: None,
            clip: rect,
        }
    }

    /// Bind this Ui (and the widgets inside it) to a floating area so
    /// hit testing respects z-order. Containers like `Area`, `Window`
    /// and popup bodies call this right after construction.
    pub fn set_area(&mut self, area: Option<Id>) {
        self.area = area;
    }

    /// Floating area this Ui belongs to (`None` = root UI).
    pub fn area(&self) -> Option<Id> {
        self.area
    }

    /// The current hit-test bound. Widget rects are intersected with this in
    /// [`contains_pointer`](Self::contains_pointer).
    pub fn clip_rect(&self) -> Rect {
        self.clip
    }

    /// Narrow (or replace) the hit-test bound. Containers that scissor their
    /// content — scroll viewports, clipped panels — call this so overflowing
    /// widgets can't be clicked outside the visible region.
    pub fn set_clip(&mut self, clip: Rect) {
        self.clip = clip;
    }

    /// Occlusion-aware pointer test: true when the pointer is inside
    /// `rect` and no floating area above this Ui's layer (or a modal)
    /// owns the pointer. Widgets use this instead of raw
    /// `input.pointer_in`.
    pub fn contains_pointer(&self, rect: Rect) -> bool {
        self.ctx.pointer_over(self.area, rect.intersect(self.clip))
    }

    pub fn ctx(&self) -> &Context {
        self.ctx
    }
    pub fn ctx_mut(&mut self) -> &mut Context {
        self.ctx
    }
    pub fn text(&self) -> &TextRenderer {
        self.text
    }
    pub fn text_mut(&mut self) -> &mut TextRenderer {
        self.text
    }
    /// Draw and measure all text of `body` in the medium weight. For small
    /// text on a busy ground (the nodes of a graph), where the regular weight
    /// gets thin.
    pub fn heavier_text<R>(&mut self, body: impl FnOnce(&mut Self) -> R) -> R {
        let before = self.text.set_heavier(true);
        let result = body(self);
        self.text.set_heavier(before);
        result
    }
    pub fn available(&self) -> Rect {
        self.available
    }
    /// Space remaining from the cursor to the far edge of the available
    /// rect, clamped to non-negative. Widgets negotiate their size against
    /// this (e.g. a slider fills the leftover width, text wraps to it).
    pub fn available_size(&self) -> Vec2 {
        Vec2::new(
            (self.available.max.x - self.cursor.x).max(0.0),
            (self.available.max.y - self.cursor.y).max(0.0),
        )
    }
    pub fn cursor(&self) -> Pos2 {
        self.cursor
    }
    /// Snapshot of the active style. Widgets typically take this once at
    /// the top of their `show` and then read fields by value, which keeps
    /// the borrow on `ctx` short and avoids fighting the borrow checker
    /// when other `ui.*` methods need `&mut`.
    pub fn style(&self) -> crate::style::Style {
        self.ctx.style
    }

    /// A low-level [`Painter`](crate::paint::Painter) over this Ui's main
    /// paint buffer, advertising the remaining available rect as its clip.
    /// Use it for custom drawing (flamegraphs, gizmos, plots) that the
    /// widget set doesn't cover. Does not advance the cursor — pair it with
    /// [`allocate`](Self::allocate) when the drawing should occupy layout
    /// space.
    pub fn painter(&mut self) -> crate::paint::Painter<'_> {
        let clip = self.clip;
        let rings = self.shows_focus();
        crate::paint::Painter::new(&mut self.ctx.paint, &mut *self.text, clip).with_rings(rings)
    }

    /// Whether a widget that has the keyboard shows it. After a click it does not: the ring
    /// would look as if the widget were on. A field that is typed in shows it always.
    pub fn shows_focus(&self) -> bool {
        !self.ctx.memory.focus_by_mouse
    }

    /// Like [`painter`](Self::painter) but targets the overlay buffer, so the
    /// drawing renders above the regular UI (tooltips, drag previews).
    pub fn overlay_painter(&mut self) -> crate::paint::Painter<'_> {
        // No panel cuts it: a tooltip above or below its panel keeps its words.
        let clip = self.ctx.screen_rect();
        let rings = self.shows_focus();
        crate::paint::Painter::new(&mut self.ctx.overlay_paint, &mut *self.text, clip)
            .with_rings(rings)
    }

    /// Brings `rect`, which is drawn now, into view: the [`ScrollArea`]
    /// (crate::widgets::ScrollArea) around it scrolls as little as needed. For the frame in
    /// which a key or a link leads there.
    pub fn scroll_to(&mut self, rect: Rect) {
        self.ctx.memory.scroll_to = Some(rect);
    }

    /// Tells the [`FormRow`](crate::widgets::FormRow) around the widget that `rect` is the
    /// field itself, and buttons are beside it: the sign of a warning goes into this alone.
    /// For the widget that a row's field closure draws; outside a row it does nothing.
    pub fn mark_row_field(&mut self, rect: Rect) {
        self.ctx.memory.field_of_row = Some(rect);
    }

    /// Tells the [`FormRow`](crate::widgets::FormRow) around the widget that what is typed in
    /// the field now cannot stay: `why`, and what it becomes when the field is left, as
    /// `Use 1000`. The row says it as any other warning. Outside a row it does nothing.
    pub fn report_invalid_entry(&mut self, why: String, becomes: String) {
        self.ctx.memory.wrong_of_row = Some((why, becomes));
    }

    /// Gives the keyboard to the first widget in `body` that can have it: for a link that
    /// leads to a field.
    pub fn focus_first<R>(&mut self, body: impl FnOnce(&mut Ui) -> R) -> R {
        let before = self.ctx.memory.focusable_count();
        let result = body(self);
        self.ctx.memory.focus_first_after(before);
        result
    }

    /// Raw-rect interaction for custom-drawn widgets (tree rows, plot
    /// regions): hover / press / click against `rect` with the standard
    /// active-widget protocol, without allocating layout space or painting
    /// anything. Combine with [`Response::double_clicked`] for
    /// double-clicks and [`dnd_drag_source`](Self::dnd_drag_source) (same
    /// `id`) for drags. A release that ends an in-flight drag does not
    /// count as a click.
    pub fn interact(&mut self, id: Id, rect: Rect) -> crate::response::Response {
        if let Some(tree) = &mut self.ctx.tree {
            let focused = self.ctx.memory.focused_widget == Some(id);
            tree.record_region(id, rect.intersect(self.clip), self.area, focused);
        }
        let hovered = self.contains_pointer(rect);
        let pointer_pressed = self.ctx.input.pointer_pressed;
        let pointer_released = self.ctx.input.pointer_released;
        let pointer_down = self.ctx.input.pointer_down;
        if pointer_pressed && hovered {
            self.ctx.memory.active_widget = Some(id);
        }
        let is_active = self.ctx.memory.active_widget == Some(id);
        let pressed = is_active && pointer_down;
        let clicked = pointer_released && is_active && hovered && !self.ctx.dnd.is_dragging();

        let dt = self.ctx.dt();
        let style = self.ctx.style;
        let mem = self.ctx.memory.get_or_default(id);
        mem.seen_this_frame = true;
        mem.last_rect = rect;
        mem.hover_anim = crate::animation::approach_half_life(
            mem.hover_anim,
            if hovered { 1.0 } else { 0.0 },
            dt,
            style.motion.hover_half_life,
        );
        mem.press_anim = crate::animation::approach_half_life(
            mem.press_anim,
            if pressed { 1.0 } else { 0.0 },
            dt,
            style.motion.press_half_life,
        );
        let hover_anim = mem.hover_anim;
        let press_anim = mem.press_anim;

        crate::response::Response {
            id,
            rect,
            hovered,
            pressed,
            clicked,
            hover_anim,
            press_anim,
        }
    }

    /// [`interact`](Self::interact) for a widget that Tab reaches too: Enter
    /// or Space on it is a click. Also says whether it has the keyboard, which
    /// the widget shows.
    pub fn interact_focusable(&mut self, id: Id, rect: Rect) -> (crate::response::Response, bool) {
        let mut response = self.interact(id, rect);
        let (focused, activated) = crate::widgets::focus_interact(self, id, response.clicked);
        response.clicked |= activated;
        (response, focused)
    }

    /// [`interact`](Self::interact) for a widget of a toolbar: Tab reaches it
    /// and Enter or Space is a click, but a click with the pointer does not
    /// give it the keyboard, which the host's shortcuts need. Also says
    /// whether it has the keyboard, which the widget shows.
    pub fn interact_tab_stop(&mut self, id: Id, rect: Rect) -> (crate::response::Response, bool) {
        let mut response = self.interact(id, rect);
        let (focused, activated) = crate::widgets::tab_stop_interact(self, id);
        response.clicked |= activated;
        (response, focused)
    }

    /// Draws a toolbar: Tab stops at it once, at the widget of it that had the
    /// keyboard last, and Left and Right go through its widgets. A toolbar
    /// inside another is a part of it.
    pub fn tab_group<R>(
        &mut self,
        id_source: impl std::hash::Hash,
        f: impl FnOnce(&mut Ui) -> R,
    ) -> R {
        use crate::input::Key;
        // Not `alloc_id`: the widgets after it keep their ids.
        let id = self.root_id.with(&("tab_group", id_source));
        let scope = self.area();
        let is_outer = self.ctx_mut().memory.tab_group_starts(id, scope);
        let result = f(self);
        if !is_outer {
            return result;
        }
        let members = self.ctx_mut().memory.tab_group_ends();
        let focused = self.ctx().memory.focused_widget;
        let Some(at) = members.iter().position(|id| Some(*id) == focused) else {
            return result;
        };
        let input = &self.ctx().input;
        let to = if input.key_pressed(Key::ArrowRight) {
            members.get(at + 1)
        } else if input.key_pressed(Key::ArrowLeft) {
            at.checked_sub(1).and_then(|at| members.get(at))
        } else {
            None
        };
        if let Some(&to) = to {
            self.ctx_mut().memory.focused_widget = Some(to);
        }
        result
    }

    /// Draw `f` inside the name scope `name`: every widget in it gets
    /// `name` as a segment of its path (see [`ui_tree`](crate::ui_tree)).
    pub fn named<R>(&mut self, name: &str, f: impl FnOnce(&mut Ui) -> R) -> R {
        self.ctx.push_name(name);
        let result = f(self);
        self.ctx.pop_name();
        result
    }

    /// [`named`](Self::named) for several scopes, outermost first: for a
    /// widget of a row or a node that is drawn far from the rest of it.
    pub fn named_in<R>(&mut self, names: &[&str], f: impl FnOnce(&mut Ui) -> R) -> R {
        for name in names {
            self.ctx.push_name(name);
        }
        let result = f(self);
        for _ in names {
            self.ctx.pop_name();
        }
        result
    }

    /// Draw `f` as the field `name`: a labelled row that holds a value.
    /// The first widget in it with no label and no given name takes `name`
    /// itself as its path (`Rigidbody/Mass`); anything else in the row is
    /// under it (`Rigidbody/Mass/slider`).
    pub fn named_field<R>(&mut self, name: &str, f: impl FnOnce(&mut Ui) -> R) -> R {
        self.ctx.push_field_name(name);
        let result = f(self);
        self.ctx.pop_name();
        result
    }

    /// Name the next widget, in place of its label. For a widget that has
    /// no label, shares one with a neighbour, or shows a label that changes
    /// with state. The name is one segment, made from `name` as a label
    /// would be, so a name that comes from data needs no escaping; group
    /// the parts of a row with [`named`](Self::named) or
    /// [`record_scope`](Self::record_scope).
    pub fn name_next(&mut self, name: &str) {
        if let Some(tree) = &mut self.ctx.tree {
            tree.name_next(name);
        }
    }

    /// Put a widget in the frame's [`UiTree`](crate::ui_tree::UiTree), and
    /// get its entry to fill in what it knows (`checked`, `value`,
    /// `enabled`). `None` when nothing is recording, so build those values
    /// only inside the `if let`. `label` is the widget's text and its
    /// default name. A widget drawn through [`interact`](Self::interact)
    /// already has an entry, which this completes.
    pub fn record(
        &mut self,
        id: Id,
        kind: WidgetKind,
        label: &str,
        rect: Rect,
    ) -> Option<&mut WidgetNode> {
        let visible = rect.intersect(self.clip);
        let focused = self.ctx.memory.focused_widget == Some(id);
        let tree = self.ctx.tree.as_mut()?;
        Some(tree.record(id, kind, label, visible, self.area, focused))
    }

    /// [`record`](Self::record) for a widget that is not drawn this frame:
    /// a row scrolled out of its list. It is in the tree with an empty
    /// rectangle, so a lookup for it says that it is out of view, not that
    /// it does not exist. Give it the `Id` the widget has when it is drawn,
    /// so that its entry is the same either way. `None` when nothing is
    /// recording.
    pub fn record_hidden(
        &mut self,
        id: Id,
        kind: WidgetKind,
        label: &str,
    ) -> Option<&mut WidgetNode> {
        let focused = self.ctx.memory.focused_widget == Some(id);
        let tree = self.ctx.tree.as_mut()?;
        Some(tree.record(id, kind, label, Rect::ZERO, self.area, focused))
    }

    /// [`record`](Self::record) for a widget that holds others, and open
    /// its scope: until [`end_scope`](Self::end_scope), widgets are named
    /// under this one's path. Call it before the contents are drawn, so
    /// that a name waiting for the widget does not go to its first child.
    pub fn record_scope(
        &mut self,
        id: Id,
        kind: WidgetKind,
        label: &str,
        rect: Rect,
        fill: impl FnOnce(&mut WidgetNode),
    ) {
        let Some(node) = self.record(id, kind, label, rect) else {
            return;
        };
        fill(node);
        let path = node.path.clone();
        if let Some(tree) = &mut self.ctx.tree {
            tree.push_path(&path);
        }
    }

    /// Close the scope [`record_scope`](Self::record_scope) opened.
    pub fn end_scope(&mut self) {
        self.ctx.pop_name();
    }

    /// [`record`](Self::record), but only when a name is waiting: for text
    /// and other things a script reads and never clicks, which are in the
    /// tree only when someone named them.
    pub fn record_named(
        &mut self,
        id: Id,
        kind: WidgetKind,
        label: &str,
        rect: Rect,
    ) -> Option<&mut WidgetNode> {
        if !self.ctx.tree.as_ref()?.has_pending() {
            return None;
        }
        self.record(id, kind, label, rect)
    }

    /// Drag source. When the user presses inside `rect` and moves past a
    /// small threshold, begins carrying a type-erased `payload` (built
    /// lazily so it's only constructed once a real drag starts) labelled
    /// `label`. A translucent ghost follows the pointer until release.
    /// Returns `true` while this source's drag is active so the caller can
    /// dim the original.
    pub fn dnd_drag_source<T: 'static>(
        &mut self,
        id: Id,
        rect: Rect,
        label: impl Into<String>,
        payload: impl FnOnce() -> T,
    ) -> bool {
        if self.ctx.input.pointer_pressed
            && self.contains_pointer(rect)
            && let Some(p) = self.ctx.input.pointer_pos
        {
            self.ctx.memory.active_widget = Some(id);
            self.ctx.memory.data_insert::<Pos2>(id, p);
        }

        if self.ctx.memory.active_widget != Some(id) {
            return false;
        }

        // Already carrying this payload — keep the ghost alive.
        if self.ctx.dnd.is_dragging() {
            if self.ctx.input.pointer_down {
                self.render_dnd_ghost();
                return true;
            }
            return false;
        }

        // Pressed but not yet activated: arm once the pointer travels far
        // enough from the press origin. Read the origin with `data_get_mut`
        // so the entry is marked alive each frame — `data_get` doesn't, and
        // memory GC would evict the origin after a few frames, silently
        // killing any drag slower than a quick flick.
        if self.ctx.input.pointer_down
            && let (Some(p), Some(start)) = (
                self.ctx.input.pointer_pos,
                self.ctx.memory.data_get_mut::<Pos2>(id).map(|s| *s),
            )
        {
            let dx = p.x - start.x;
            let dy = p.y - start.y;
            if (dx * dx + dy * dy).sqrt() > DRAG_THRESHOLD {
                let value = payload();
                self.ctx
                    .dnd
                    .begin(Box::new(value), TypeId::of::<T>(), label.into());
                self.render_dnd_ghost();
                return true;
            }
        }
        false
    }

    /// Drop target. If a payload of type `T` is hovering `rect` and the
    /// pointer is released this frame, takes it and returns the value,
    /// ending the drag.
    pub fn dnd_drop_target<T: 'static>(&mut self, rect: Rect) -> Option<T> {
        if self.ctx.input.pointer_released
            && self.ctx.dnd.holds::<T>()
            && self.contains_pointer(rect)
        {
            self.ctx.dnd.take::<T>()
        } else {
            None
        }
    }

    /// True when a payload of type `T` is in flight and currently over
    /// `rect`. Use to highlight compatible slots mid-drag.
    pub fn dnd_hovering<T: 'static>(&self, rect: Rect) -> bool {
        self.ctx.dnd.is_dragging() && self.ctx.dnd.holds::<T>() && self.contains_pointer(rect)
    }

    /// Draw a faint labelled chip at the pointer into the overlay layer so
    /// the drag preview floats above everything else.
    fn render_dnd_ghost(&mut self) {
        let Some(pos) = self.ctx.input.pointer_pos else {
            return;
        };
        let Some(label) = self.ctx.dnd.label().map(str::to_owned) else {
            return;
        };
        let style = self.ctx.style;
        let label_size = self.text.measure(&label, style.fonts.body, None);
        let pad = Vec2::new(10.0, 6.0);
        let size = Vec2::new(label_size.x + pad.x * 2.0, label_size.y + pad.y * 2.0);
        let origin = Pos2::new(pos.x + 8.0, pos.y - size.y * 0.5);
        let rect = Rect::from_min_size(origin, size);

        let mut fill = style.palette.header;
        fill.a = 0.7;
        let mut stroke = style.palette.accent_active;
        stroke.a = 0.85;
        // Translucent, not glass: the ghost floats over whatever the drop
        // target is, and the user has to see what they are aiming at.
        let shape =
            RectShape::fill_translucent(rect, style.rounding.small, fill).with_stroke(1.0, stroke);
        self.ctx.overlay_paint.push(PaintCmd::Rrect(shape));

        let text_pos = Pos2::new(rect.min.x + pad.x, rect.min.y + pad.y);
        self.text.add_text(
            &mut self.ctx.overlay_paint,
            &label,
            style.fonts.body,
            text_pos,
            style.palette.text.with_alpha(0.9),
            None,
        );
    }

    /// Allocate a fresh widget Id derived from the Ui's index counter and
    /// an optional source hash (e.g. the widget's text). Same combination
    /// of (parent, source, index) on consecutive frames yields the same
    /// Id, which is what makes the persistent [`Memory`](super::Memory)
    /// work across frames.
    pub fn alloc_id<S: std::hash::Hash>(&mut self, source: S) -> Id {
        let id = self.root_id.with(&source).with(self.next_index);
        self.next_index = self.next_index.wrapping_add(1);
        id
    }

    /// Reserve a rect of the given `size` at the current cursor and
    /// advance the cursor by that amount plus spacing. In a [`row`](Self::row)
    /// the rect is in the middle of its height.
    pub fn allocate(&mut self, size: Vec2) -> Rect {
        let down = self.row_h.map_or(0.0, |h| ((h - size.y) * 0.5).max(0.0));
        let rect = Rect::from_min_size(self.cursor + Vec2::new(0.0, down.floor()), size);
        match self.direction {
            Direction::TopDown => {
                self.cursor.y += size.y + self.spacing;
            }
            Direction::LeftToRight => {
                self.cursor.x += size.x + self.spacing;
            }
        }
        self.used = self.used.union(rect);
        rect
    }

    /// Add empty space along the layout direction.
    pub fn add_space(&mut self, amount: f32) {
        match self.direction {
            Direction::TopDown => self.cursor.y += amount,
            Direction::LeftToRight => self.cursor.x += amount,
        }
    }

    /// Draw a thin dividing line across the layout: horizontal (full
    /// available width) in top-down layouts, vertical (one widget-row
    /// tall — a horizontal row's available height can be the parent's
    /// whole remaining space) in left-to-right.
    pub fn separator(&mut self) {
        let style = self.ctx.style;
        let color = style.palette.stroke;
        let rect = match self.direction {
            Direction::TopDown => self.allocate(Vec2::new(self.available().width(), 1.0)),
            Direction::LeftToRight => {
                let h = style.fonts.body + style.spacing.button_padding.y * 2.0;
                self.allocate(Vec2::new(1.0, h))
            }
        };
        let shape = RectShape::fill(rect, 0.0, color);
        self.ctx.paint.push(PaintCmd::Rrect(shape));
    }

    pub fn used_rect(&self) -> Rect {
        self.used
    }

    /// Move the cursor to an absolute position. Low-level escape hatch for
    /// container widgets (grids, tables) that place children explicitly
    /// rather than flowing them from the parent cursor.
    pub fn set_cursor(&mut self, pos: Pos2) {
        self.cursor = pos;
    }

    /// Run `f` in a fresh child layout occupying `rect`, namespaced under
    /// `root_id`, and report what it actually used. Does **not** touch this
    /// Ui's cursor or `used` box — the caller decides how the child's
    /// footprint affects the parent layout (e.g. a grid sums cell widths).
    /// The child inherits this Ui's floating-area binding for hit testing.
    pub fn run_at<R>(
        &mut self,
        rect: Rect,
        direction: Direction,
        root_id: Id,
        opts: UiOptions,
        f: impl FnOnce(&mut Ui) -> R,
    ) -> (R, Rect) {
        let mut child = Ui::with_root(
            &mut *self.ctx,
            &mut *self.text,
            rect,
            direction,
            opts,
            root_id,
        );
        child.area = self.area;
        child.clip = self.clip;
        let result = f(&mut child);
        (result, child.used_rect())
    }

    /// Override the gap inserted between consecutive items. Scoped to the
    /// current [`horizontal`](Self::horizontal)/[`vertical`](Self::vertical)
    /// group when called inside one.
    pub fn set_spacing(&mut self, spacing: f32) {
        self.spacing = spacing;
    }

    /// `rows` draws rows, one below the other, that fill `panel`: their tooltips are beside it.
    /// The outermost panel counts, as a list in it has no room around it.
    pub fn rows_of_panel<R>(&mut self, panel: Rect, rows: impl FnOnce(&mut Ui) -> R) -> R {
        let before = self.ctx.tooltip.rows;
        if self.panel_of_rows().is_none() {
            self.ctx.tooltip.rows = Some((self.area, panel));
        }
        let result = rows(self);
        self.ctx.tooltip.rows = before;
        result
    }

    pub(crate) fn panel_of_rows(&self) -> Option<Rect> {
        let (area, panel) = self.ctx.tooltip.rows?;
        (area == self.area).then_some(panel)
    }

    /// Run `f` in a nested left-to-right layout starting at the current
    /// cursor. The cursor advances in the parent direction by the bounding
    /// box of whatever the children produced.
    pub fn horizontal<R>(&mut self, f: impl FnOnce(&mut Ui) -> R) -> R {
        self.run_nested(Direction::LeftToRight, None, f)
    }

    /// [`horizontal`](Self::horizontal) for things that are not equally high:
    /// each one is in the middle of `height`. The row is that high, whatever
    /// is in it.
    pub fn row<R>(&mut self, height: f32, f: impl FnOnce(&mut Ui) -> R) -> R {
        self.run_nested(Direction::LeftToRight, Some(height), f)
    }

    /// Run `f` in a nested top-down layout starting at the current cursor.
    pub fn vertical<R>(&mut self, f: impl FnOnce(&mut Ui) -> R) -> R {
        self.run_nested(Direction::TopDown, None, f)
    }

    fn run_nested<R>(
        &mut self,
        new_dir: Direction,
        row_h: Option<f32>,
        f: impl FnOnce(&mut Ui) -> R,
    ) -> R {
        let saved_row = std::mem::replace(&mut self.row_h, row_h);
        let saved_cursor = self.cursor;
        let saved_direction = self.direction;
        let saved_used = self.used;
        let saved_spacing = self.spacing;

        self.direction = new_dir;
        self.used = Rect::from_min_size(saved_cursor, Vec2::ZERO);

        let result = f(self);

        let mut child_used = self.used;
        if let Some(height) = row_h {
            let row = Rect::from_min_size(saved_cursor, Vec2::new(1.0, height));
            child_used = child_used.union(row);
        }
        self.row_h = saved_row;

        // Restore parent layout state.
        self.cursor = saved_cursor;
        self.direction = saved_direction;
        self.used = saved_used;
        self.spacing = saved_spacing;

        // Advance the parent cursor by the child's bounding box.
        let child_size = child_used.size();
        if child_size.x > 0.0 && child_size.y > 0.0 {
            let _ = self.allocate(child_size);
        }

        result
    }

    /// Run `f` as a left-to-right group positioned horizontally within the
    /// available width according to `align`. Useful for right-aligned
    /// toolbars or centered titles.
    ///
    /// Alignment shifts the *cursor* (not the emitted paint), so hit-test
    /// rects stay consistent with what's drawn. The group's width is only
    /// known after it runs, so — like [`Grid`](crate::widgets::Grid) — the
    /// measured width is persisted and applied next frame: the first frame a
    /// group appears it renders left-aligned, then snaps to its alignment.
    pub fn horizontal_aligned<R>(&mut self, align: Align, f: impl FnOnce(&mut Ui) -> R) -> R {
        let id = self.alloc_id("h_aligned");
        let prev_w = self.ctx.memory.data_get::<f32>(id).copied().unwrap_or(0.0);

        let avail_w = self.available_size().x;
        let dx = match align {
            Align::Min => 0.0,
            Align::Center => ((avail_w - prev_w) * 0.5).max(0.0),
            Align::Max => (avail_w - prev_w).max(0.0),
        };

        let origin = self.cursor;
        let saved_direction = self.direction;
        let saved_used = self.used;

        let start = Pos2::new(origin.x + dx, origin.y);
        self.cursor = start;
        self.direction = Direction::LeftToRight;
        self.used = Rect::from_min_size(start, Vec2::ZERO);

        let result = f(self);
        let group = self.used;

        self.direction = saved_direction;
        self.used = saved_used;
        self.cursor = origin;

        let size = group.size();
        self.ctx.memory.data_insert::<f32>(id, size.x);

        if size.x > 0.0 && size.y > 0.0 {
            self.used = self.used.union(group);
            match saved_direction {
                Direction::TopDown => self.cursor.y = origin.y + size.y + self.spacing,
                Direction::LeftToRight => self.cursor.x = origin.x + dx + size.x + self.spacing,
            }
        }

        result
    }
}
