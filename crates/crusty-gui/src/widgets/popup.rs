use crate::context::{Direction, DismissCause, Ui, UiOptions};
use crate::id::Id;
use crate::input::Key;
use crate::layer::Order;
use crate::math::{Pos2, Rect, Vec2};
use crate::paint::{PaintCmd, RectShape};

/// Anchored dropdown popup — the ComboBox overlay mechanism as a reusable
/// widget, for custom triggers (split buttons, toolbar menus).
///
/// Open state persists in [`Memory`](crate::context::memory::Memory) under
/// `id`. Call [`toggle`](Self::toggle) when the trigger is clicked, then
/// [`show`](Self::show) every frame; the body renders into the overlay
/// (above all same-frame UI) while open. Closes on Escape, click outside
/// the anchor and popup, or when a child requests it (e.g. a clicked
/// [`SelectableValue`](crate::widgets::SelectableValue) setting
/// `popup_close_requested`).
pub struct Popup {
    id: Id,
    anchor: Rect,
    width: f32,
    opener: Option<Id>,
    upward: bool,
    beside: Option<f32>,
    over_menu: bool,
}

/// Whether the keyboard was in the popup when it was drawn last.
struct HasKeys {
    has: bool,
    /// Who can have it in there. A key that opened the popup gives it to one of them only after
    /// that is drawn.
    inside: Vec<Id>,
}

/// What had the keyboard when a key opened the popup.
struct OpenedFrom(Id);

impl Popup {
    pub fn new(id: Id, anchor: Rect, width: f32) -> Self {
        Self {
            id,
            anchor,
            width,
            opener: None,
            upward: false,
            beside: None,
            over_menu: false,
        }
    }

    /// The list of a field: at that field in a menu too, and not beside the menu.
    pub fn over_menu(mut self) -> Self {
        self.over_menu = true;
        self
    }

    /// Above its anchor where there is room: for a row with a message below it, which the
    /// user reads while choosing.
    pub fn upward(mut self, upward: bool) -> Self {
        self.upward = upward;
        self
    }

    /// Keep a tall list beside the panel when it would run past either end.
    /// Use the full list height so filtering it never moves the search field.
    pub fn beside_if_tall(mut self, height: f32) -> Self {
        self.beside = Some(height);
        self
    }

    /// The widget that opens it. When the popup closes while the keyboard is
    /// in it, that one gets the keyboard back; without it nobody has it then.
    pub fn opener(mut self, opener: Id) -> Self {
        self.opener = Some(opener);
        self
    }

    /// [`toggle`](Self::toggle) with the keyboard: one that opens takes the
    /// keyboard, for its first widget that can have it.
    pub fn toggle_by_key(ui: &mut Ui, id: Id) {
        Self::toggle(ui, id);
        if Self::is_open(ui, id) {
            ui.ctx_mut().memory.focus_scope_requested = Some(id.with("popup_area"));
        }
    }

    pub fn is_open(ui: &Ui, id: Id) -> bool {
        ui.ctx()
            .memory
            .get(id)
            .map(|m| m.bool_state)
            .unwrap_or(false)
    }

    /// One that a key opens takes the keyboard, as [`toggle_by_key`](Self::toggle_by_key), and
    /// gives it back to the widget that had it.
    pub fn toggle(ui: &mut Ui, id: Id) {
        let mem = ui.ctx_mut().memory.get_or_default(id);
        mem.bool_state = !mem.bool_state;
        let opens = mem.bool_state;
        let input = &ui.ctx().input;
        let by_key = input.key_pressed(Key::Enter) || input.key_pressed(Key::Space);
        let memory = &mut ui.ctx_mut().memory;
        if let Some(focused) = memory.focused_widget.filter(|_| opens && by_key) {
            memory.data_insert(id, OpenedFrom(focused));
            memory.focus_scope_requested = Some(id.with("popup_area"));
        }
    }

    /// For a caller that does not [`show`](Self::show) an open popup any more:
    /// it would be open again when it comes back.
    pub fn close(ui: &mut Ui, id: Id) {
        ui.ctx_mut().memory.get_or_default(id).bool_state = false;
    }

    pub fn show(self, ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
        let popup_area_id = self.id.with("popup_area");
        let mut is_open = Self::is_open(ui, self.id);
        let dismissed = ui.ctx().modal_dismissed(popup_area_id);
        if dismissed.is_some() {
            is_open = false;
        }
        if is_open {
            let style = ui.style();
            // Menu rows in it make it as wide as they need.
            let width = super::menu::menu_width(ui, self.id, self.width);
            let pos = super::popup_pos(
                ui,
                popup_area_id,
                self.anchor,
                ui.clip_rect(),
                width,
                self.anchor.height(),
                2.0,
            );
            // Its height is that of the frame before, as for `popup_pos`.
            let height = ui.ctx().memory.area(popup_area_id).map(|area| area.size.y);
            let above = height.map(|height| self.anchor.min.y - 2.0 - height);
            let top = ui.ctx().screen_rect().min.y + 4.0;
            let pos = match above.filter(|y| self.upward && *y >= top) {
                Some(y) => Pos2::new(pos.x, y),
                None => pos,
            };
            let mut pos = pos;
            if let Some((height, panel)) = self.beside.zip(ui.panel_of_rows()) {
                let screen = ui.ctx().screen_rect().shrink(4.0);
                let above = self.anchor.min.y - panel.min.y;
                let below = panel.max.y - self.anchor.max.y;
                if height > above.max(below) && panel.min.x - width - 8.0 >= screen.min.x {
                    pos.x = panel.min.x - width - 8.0;
                    let top = panel.min.y.min(screen.max.y - height).max(screen.min.y);
                    pos.y = self.anchor.min.y.min(panel.max.y - height).max(top);
                }
            }
            if let Some(menu) = menu_around(ui).filter(|_| !self.over_menu) {
                pos = beside_menu(
                    ui,
                    menu,
                    self.anchor,
                    Vec2::new(width, height.unwrap_or(0.0)),
                );
            }
            // As high as the screen: rows below it could not be clicked.
            let room = ui.ctx().screen_rect().height().max(600.0);
            let scratch = Rect::from_min_size(pos, Vec2::new(width, room));

            // Body commands go to the main list first, then move to the
            // overlay above a background fill (same trick as ComboBox).
            // Overlay commands a child emits meanwhile (e.g. a combo's
            // dropdown list) must land *above* the popup's own fill, so
            // they are drained too and re-appended last.
            let body_start = ui.ctx().paint.len();
            let overlay_start = ui.ctx().overlay_paint.len();
            let used_h = {
                let Ui { ctx, text, .. } = ui;
                let opts = UiOptions {
                    padding: Vec2::new(4.0, 4.0),
                    spacing: 2.0,
                };
                let mut inner = Ui::with_root(
                    ctx,
                    text,
                    scratch,
                    Direction::TopDown,
                    opts,
                    self.id.with("popup"),
                );
                inner.set_area(Some(popup_area_id));
                let outer = super::menu::menu_rows_begin(&mut inner, self.id);
                body(&mut inner);
                super::menu::menu_rows_end(&mut inner, self.id, outer);
                inner.ctx_mut().memory.scroll_to = None;
                inner.used_rect().height()
            };
            let drained: Vec<PaintCmd> = ui.ctx_mut().paint.drain(body_start..).collect();
            let overlay_drained: Vec<PaintCmd> =
                ui.ctx_mut().overlay_paint.drain(overlay_start..).collect();

            let popup_rect = Rect::from_min_size(pos, Vec2::new(width, used_h + 8.0));
            ui.ctx_mut().overlay_paint.push(PaintCmd::Rrect(
                RectShape::fill(
                    popup_rect,
                    style.rounding.panel,
                    style
                        .palette
                        .elevated
                        .with_alpha(style.palette.popover_alpha),
                )
                .with_stroke(style.metrics.border, style.palette.stroke_strong),
            ));
            ui.ctx_mut().overlay_paint.extend(drained);
            ui.ctx_mut().overlay_paint.extend(overlay_drained);

            // Top-order interaction area so items win pointer priority.
            let area =
                ui.ctx_mut()
                    .memory
                    .area_entry(popup_area_id, popup_rect.min, Order::Tooltip);
            area.pos = popup_rect.min;
            area.size = popup_rect.size();

            // Rule 1: dismissal is decided once, in `Context::begin_frame`.
            // The anchor is registered too, because its
            // own press is the caller's toggle and must reach it rather than
            // being swallowed as an outside-press. Nesting is handled by stack
            // order — a child popup pushed later shields this one — which
            // replaces the old `topmost_area_contains` special case.
            ui.ctx_mut()
                .modal_push_from(popup_area_id, self.anchor, popup_rect);

            if ui.ctx().memory.popup_close_requested {
                is_open = false;
            }
            let memory = &mut ui.ctx_mut().memory;
            let inside = memory.focusable_in(popup_area_id);
            let has = memory.focused_widget.is_some_and(|it| inside.contains(&it));
            memory.data_insert(self.id, HasKeys { has, inside });
            // As long as it is open.
            memory.data_get_mut::<OpenedFrom>(self.id);
        }

        if !is_open {
            ui.ctx_mut().modal_dismiss(popup_area_id);
            // What is in it is gone, and must not keep the keyboard.
            let memory = &mut ui.ctx_mut().memory;
            let opener = memory.data_remove::<OpenedFrom>(self.id).map(|it| it.0);
            if let Some(keys) = memory.data_remove::<HasKeys>(self.id) {
                let focused = memory.focused_widget;
                let has_now = focused.is_some_and(|id| keys.inside.contains(&id));
                // A window that opened over all of it has the keyboard then.
                let is_covered = dismissed == Some(DismissCause::WindowOpened);
                if has_now || keys.has && !is_covered {
                    memory.focused_widget = self.opener.or(opener).filter(|_| !is_covered);
                }
            }
        }

        let mem = ui.ctx_mut().memory.get_or_default(self.id);
        mem.seen_this_frame = true;
        mem.bool_state = is_open;
    }
}

/// The menu or the list that `ui` is in.
fn menu_around(ui: &Ui) -> Option<Rect> {
    let area = ui.ctx().memory.area(ui.area()?)?;
    (area.order == Order::Tooltip).then(|| Rect::from_min_size(area.pos, area.size))
}

/// Where a list that is `size` large goes when `anchor` is in a menu: beside it, level with
/// `anchor`, so that the other rows of the menu can still be read.
fn beside_menu(ui: &Ui, menu: Rect, anchor: Rect, size: Vec2) -> Pos2 {
    const GAP: f32 = 4.0;
    let screen = ui.ctx().screen_rect().shrink(GAP);
    let (right, left) = (menu.max.x + GAP, menu.min.x - GAP - size.x);
    let x = match right + size.x <= screen.max.x || left < screen.min.x {
        true => right.min(screen.max.x - size.x),
        false => left,
    };
    let y = anchor.min.y.min(screen.max.y - size.y).max(screen.min.y);
    Pos2::new(x, y)
}
