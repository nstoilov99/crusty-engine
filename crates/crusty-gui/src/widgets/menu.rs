//! Menu bar, dropdown menus, nested submenus, and clickable menu items.
//!
//! Menus reuse the same floating-popup machinery as
//! [`context_menu_for`](crate::widgets::context_menu_for): the body paints
//! into a scratch buffer that's drained into `overlay_paint` and filed as a
//! `Tooltip`-order area so hit testing treats it as topmost. Top-level menus
//! and submenus toggle on click; selecting a [`menu_item`](Ui::menu_item)
//! (or any `SelectableValue`) sets `popup_close_requested`, which cascades up
//! and closes the whole chain.

use super::checkbox::{BoxState, paint_box};
use super::radio::paint_circle;
use crate::context::{Direction, Ui, UiOptions};
use crate::id::Id;
use crate::input::Key;
use crate::layer::Order;
use crate::math::{Color, Pos2, Rect, Vec2};
use crate::paint::{PaintCmd, RectShape};
use crate::widgets::ScrollArea;
use std::time::Duration;

/// The least width of a menu. Its rows make it wider.
pub const MENU_WIDTH: f32 = 160.0;
/// The widest a menu gets for its rows: a longer label is cut.
const MENU_MAX_WIDTH: f32 = 440.0;
/// From the edge of a row to its label, and from its key to the other edge.
const MENU_INSET: f32 = 10.0;
/// The least room between a label and the key of its row.
const MENU_KEY_GAP: f32 = 24.0;
/// What the panel of a menu has around its rows.
const MENU_PAD: f32 = 4.0;
/// Menu rows are a fixed 24px tall (Crusty Design System).
const MENU_ROW_H: f32 = 24.0;
const MENU_ROW_GAP: f32 = 2.0;
/// How long the pointer rests on the row of a submenu before that opens.
const SUBMENU_DELAY: f64 = 0.15;
/// Above the heading of a group that is not the first of its menu.
const GROUP_GAP: f32 = 6.0;
/// What a [`Ui::menu_list`] keeps free under it, for the panel's edge.
const MENU_LIST_MARGIN: f32 = 16.0;

impl Ui<'_> {
    /// Lay out a horizontal menu bar across the available width. Put
    /// [`menu_button`](Ui::menu_button) calls inside `body`.
    pub fn menu_bar(&mut self, body: impl FnOnce(&mut Ui)) {
        let style = self.style();
        let height = style.fonts.body + 12.0;
        let strip = Rect::from_min_size(self.cursor(), Vec2::new(self.available().width(), height));
        self.ctx_mut().paint.push(PaintCmd::Rrect(RectShape::fill(
            strip,
            style.rounding.small,
            style.palette.header,
        )));
        self.horizontal(body);
    }

    /// A top-level menu button. Click toggles a dropdown below it whose
    /// contents come from `body`.
    pub fn menu_button(&mut self, label: impl AsRef<str>, body: impl FnOnce(&mut Ui)) {
        self.menu_button_width(label, MENU_WIDTH, body);
    }

    /// [`menu_button`](Ui::menu_button) with an explicit dropdown width, for
    /// menus whose rows carry shortcut columns (Edit menu: 250px).
    pub fn menu_button_width(
        &mut self,
        label: impl AsRef<str>,
        width: f32,
        body: impl FnOnce(&mut Ui),
    ) {
        let label = label.as_ref();
        let style = self.style();
        let id = self.alloc_id(("menu_button", label));

        let text_size = self.text_mut().measure(label, style.fonts.body, None);
        let pad = Vec2::new(8.0, 5.0);
        let rect = self.allocate(Vec2::new(
            text_size.x + pad.x * 2.0,
            text_size.y + pad.y * 2.0,
        ));
        // The menu names its items.
        self.record_scope(id, crate::ui_tree::WidgetKind::Menu, label, rect, |_| {});

        // Shared slot naming the currently open top-level menu, so sibling
        // buttons can hover-switch (standard menu-mode behavior).
        let bar_key = Id::ROOT.with("menu_bar_open");
        let open_sibling = self.ctx().memory.data_get::<Id>(bar_key).copied();

        let hovered = self.contains_pointer(rect);
        let mut is_open = self.ctx().memory.get(id).is_some_and(|m| m.bool_state);
        // Another menu took over (hover-switch) since last frame: close.
        if is_open && open_sibling.is_some_and(|o| o != id) {
            is_open = false;
        }
        // Where the pointer was when the keyboard went to another menu: while
        // it rests there, it does not take the menu back.
        let keys_at = Id::ROOT.with("menu_bar_keys_at");
        let pointer = self.ctx().input.pointer_pos;
        // `data_get_mut` keeps it from being dropped as unused.
        let kept = self.ctx_mut().memory.data_get_mut::<Option<Pos2>>(keys_at);
        let rests = kept.is_some_and(|at| *at == pointer);
        if self.ctx().input.pointer_pressed && hovered {
            is_open = !is_open;
        } else if hovered && !is_open && !rests && open_sibling.is_some_and(|o| o != id) {
            // With a sibling menu open, hovering this button switches to it.
            is_open = true;
        }
        // With the keyboard: Tab comes here, Enter or Down opens it and goes to
        // its first row. Left and Right go to the menus beside it: the bar is a
        // [`tab_group`](Ui::tab_group). With a menu open, that opens this one.
        let (focused, activated) = super::tab_stop_interact(self, id);
        let down = focused && self.ctx().input.key_pressed(Key::ArrowDown);
        let switches = focused && open_sibling.is_some_and(|o| o != id);
        if down || (!is_open && (activated || switches)) {
            is_open = true;
            self.ctx_mut().memory.data_insert(keys_at, pointer);
            self.ctx_mut().memory.focus_scope_requested = Some(panel_area(id));
        }

        // While the keys have the menus, the pointer that rests on a title does not light
        // it: one title is lit, the one whose menu is open.
        let fill = if is_open {
            style.palette.active
        } else if hovered && !rests {
            style.palette.hover
        } else {
            Color::TRANSPARENT
        };
        if fill.a > 0.0 {
            self.ctx_mut().paint.push(PaintCmd::Rrect(RectShape::fill(
                rect,
                style.rounding.small,
                fill,
            )));
        }
        if focused {
            self.focus_ring(rect);
        }
        let text_pos = Pos2::new(
            rect.min.x + pad.x,
            rect.min.y + (rect.height() - text_size.y) * 0.5,
        );
        {
            let Ui { ctx, text, .. } = self;
            text.add_text(
                &mut ctx.paint,
                label,
                style.fonts.body,
                text_pos,
                style.palette.text,
                None,
            );
        }

        if is_open {
            let anchor = Pos2::new(rect.min.x, rect.max.y);
            if menu_panel(self, id, anchor, rect, width, PanelOf::Menu, body) {
                is_open = false;
            }
        }
        self.end_scope();

        if is_open {
            self.ctx_mut().memory.data_insert(bar_key, id);
        } else if open_sibling == Some(id) {
            self.ctx_mut().memory.data_remove::<Id>(bar_key);
        }

        let mem = self.ctx_mut().memory.get_or_default(id);
        mem.seen_this_frame = true;
        mem.bool_state = is_open;
    }

    /// A submenu row inside a menu body. Click toggles a flyout panel to the
    /// right whose contents come from `body`.
    pub fn submenu(&mut self, label: impl AsRef<str>, body: impl FnOnce(&mut Ui)) {
        self.submenu_width(label, MENU_WIDTH, body);
    }

    /// [`submenu`](Ui::submenu) with an explicit flyout panel width, for
    /// bodies wider than the default (embedded editors, forms).
    pub fn submenu_width(
        &mut self,
        label: impl AsRef<str>,
        width: f32,
        body: impl FnOnce(&mut Ui),
    ) {
        let label = label.as_ref();
        let style = self.style();
        let id = self.alloc_id(("submenu", label));

        let text_size = self.text_mut().measure(label, style.fonts.body, None);
        let rect = self.allocate(Vec2::new(self.available().width(), MENU_ROW_H));
        self.record_scope(id, crate::ui_tree::WidgetKind::Menu, label, rect, |_| {});
        // The arrow at its end takes the room of a key.
        let marks = self.menu_asks(text_size.x + MENU_KEY_GAP, false);
        let mark_w = match marks {
            true => style.sizes.checkbox + style.spacing.box_label_gap,
            false => 0.0,
        };

        let hovered = self.contains_pointer(rect);
        let mut is_open = self.ctx().memory.get(id).is_some_and(|m| m.bool_state);
        // It opens when the pointer rests on its row, and at once on a click.
        // It closes when the pointer goes on to another row of this menu.
        let rested = id.with("rested");
        let now = self.ctx().time();
        // While the pointer rests where it was when a key opened a submenu, the keys have the
        // menu: only what they opened is open.
        let (keys_at, own_keys_at) = (Id::ROOT.with("submenu_keys_at"), id.with("keys_at"));
        let pointer = self.ctx().input.pointer_pos;
        let is_pressed = self.ctx().input.pointer_pressed;
        let mut rests_at = |kept: Id| {
            // `data_get_mut` keeps it from being dropped as unused.
            let kept = self.ctx_mut().memory.data_get_mut::<Option<Pos2>>(kept);
            !is_pressed && kept.is_some_and(|at| *at == pointer)
        };
        let (rests, by_keys) = (rests_at(keys_at), rests_at(own_keys_at));
        let mut leaves = false;
        if rests {
            self.ctx_mut().memory.data_remove::<f64>(rested);
            leaves = !by_keys;
        } else if hovered {
            let memory = &mut self.ctx_mut().memory;
            let since = *memory.data_get_or_insert_with(rested, || now);
            let pressed = self.ctx().input.pointer_pressed;
            is_open |= pressed || now - since >= SUBMENU_DELAY;
            if !is_open {
                let left = Duration::from_secs_f64(SUBMENU_DELAY - (now - since));
                self.ctx_mut().request_repaint_after(left);
            }
        } else {
            self.ctx_mut().memory.data_remove::<f64>(rested);
            let column = Rect::from_min_max(
                Pos2::new(rect.min.x, f32::MIN),
                Pos2::new(rect.max.x, f32::MAX),
            );
            leaves = self.contains_pointer(column);
        }
        // With the keyboard: Right or Enter opens it and goes to its first row.
        let (focused, activated) = super::focus_interact(self, id, false);
        let key = |ui: &Ui, key| focused && ui.ctx().input.key_pressed(key);
        if activated || key(self, Key::ArrowRight) {
            (is_open, leaves) = (true, false);
            let memory = &mut self.ctx_mut().memory;
            memory.data_insert(keys_at, pointer);
            memory.data_insert(own_keys_at, pointer);
            memory.focus_scope_requested = Some(panel_area(id));
        }
        self.row_keys(focused);

        let fill = if is_open && !leaves {
            style.palette.active
        } else if hovered {
            style.palette.hover
        } else {
            Color::TRANSPARENT
        };
        if fill.a > 0.0 {
            self.ctx_mut().paint.push(PaintCmd::Rrect(RectShape::fill(
                rect,
                style.rounding.small,
                fill,
            )));
        }
        if focused {
            self.focus_ring(rect);
        }
        let text_pos = Pos2::new(
            rect.min.x + MENU_INSET + mark_w,
            rect.min.y + (MENU_ROW_H - text_size.y) * 0.5,
        );
        {
            let Ui { ctx, text, .. } = self;
            text.add_text(
                &mut ctx.paint,
                label,
                style.fonts.body,
                text_pos,
                style.palette.text,
                None,
            );
        }
        // Right-pointing chevron to mark the submenu.
        let cy = rect.min.y + rect.height() * 0.5;
        let cx = rect.max.x - MENU_INSET - 2.0;
        super::paint_chevron(
            &mut self.ctx_mut().paint,
            Pos2::new(cx, cy),
            4.0,
            1.5,
            super::ChevronDirection::Right,
            style.palette.text_secondary,
        );

        if is_open {
            let anchor = Pos2::new(rect.max.x + 2.0, rect.min.y - 4.0);
            if menu_panel(
                self,
                id,
                anchor,
                rect,
                width,
                PanelOf::Submenu { leaves },
                body,
            ) {
                is_open = false;
            }
        }
        self.end_scope();

        let mem = self.ctx_mut().memory.get_or_default(id);
        mem.seen_this_frame = true;
        mem.bool_state = is_open;
    }

    /// A clickable menu entry. Returns `true` on the frame it's clicked and
    /// asks the enclosing menu chain to close.
    pub fn menu_item(&mut self, label: impl AsRef<str>) -> bool {
        self.menu_row(label.as_ref(), None, true)
    }

    /// [`menu_item`](Ui::menu_item) that can be disabled: dimmed text, no
    /// hover highlight, never reports a click.
    pub fn menu_item_enabled(&mut self, label: impl AsRef<str>, enabled: bool) -> bool {
        self.menu_row(label.as_ref(), None, enabled)
    }

    /// Menu entry with a right-aligned mono shortcut column ("Ctrl+Z").
    pub fn menu_item_shortcut(
        &mut self,
        label: impl AsRef<str>,
        shortcut: impl AsRef<str>,
        enabled: bool,
    ) -> bool {
        self.menu_row(label.as_ref(), Some(shortcut.as_ref()), enabled)
    }

    /// Menu entry that is off while there is a reason, which its tooltip then says.
    pub fn menu_item_blocked(
        &mut self,
        label: impl AsRef<str>,
        shortcut: Option<&str>,
        why: Option<&str>,
    ) -> bool {
        self.menu_row_or_why(label.as_ref(), shortcut, why, None)
    }

    fn menu_row_or_why(
        &mut self,
        label: &str,
        shortcut: Option<&str>,
        why: Option<&str>,
        color: Option<Color>,
    ) -> bool {
        let Some(why) = why else {
            return self.menu_row_marked(label, shortcut, true, None, color);
        };
        let rect = Rect::from_min_size(
            self.cursor(),
            Vec2::new(self.available().width(), MENU_ROW_H),
        );
        // The arrow keys stop at it too, or nobody without a pointer learns the reason.
        let id = self.alloc_id(("menu_reason", label));
        self.ctx_mut().memory.skip_on_entry.push(id);
        let (focused, _) = super::focus_interact(self, id, false);
        self.row_keys(focused);
        let clicked = self.menu_row_marked(label, shortcut, false, None, color);
        // Beside the menu: the key of the command stays in its place.
        super::show_tooltip_for(self, rect, why);
        if focused && self.shows_focus() {
            super::Tooltip::new(why).show_focused(self, rect);
        }
        if focused {
            self.focus_ring(rect);
        }
        clicked
    }

    /// Menu entry that destroys something, in red: the last one of its menu, after a divider.
    /// `why`: as in [`menu_item_blocked`](Ui::menu_item_blocked).
    pub fn menu_item_danger(
        &mut self,
        label: impl AsRef<str>,
        shortcut: Option<&str>,
        why: Option<&str>,
    ) -> bool {
        let red = self.style().palette.danger_text;
        self.menu_row_or_why(label.as_ref(), shortcut, why, Some(red))
    }

    /// One menu item for each of `items`, drawn by `row`, as the last part of
    /// a menu: when they do not fit above the bottom of the screen, they
    /// scroll.
    pub fn menu_list<I>(&mut self, items: I, mut row: impl FnMut(&mut Ui, I::Item))
    where
        I: IntoIterator<IntoIter: ExactSizeIterator>,
    {
        let items = items.into_iter();
        let room = self.ctx().screen_rect().max.y - self.cursor().y - MENU_LIST_MARGIN;
        let fits = items.len() as f32 * (MENU_ROW_H + MENU_ROW_GAP) <= room;
        let body = |ui: &mut Ui| items.for_each(|item| row(ui, item));
        if fits {
            return body(self);
        }
        ScrollArea::new(room.max(MENU_ROW_H))
            .auto_shrink(false)
            .inset(0.0)
            .spacing(MENU_ROW_GAP)
            .show(self, body);
    }

    /// A menu entry that switches `value` on and off. The menu stays open.
    /// Returns whether it was clicked.
    pub fn menu_check(&mut self, label: &str, shortcut: Option<&str>, value: &mut bool) -> bool {
        let clicked = self.menu_row_marked(label, shortcut, true, Some(Mark::Check(*value)), None);
        *value ^= clicked;
        clicked
    }

    /// One of a group of menu entries, which picks `option`. The menu stays
    /// open. Returns whether it was clicked.
    pub fn menu_radio<T: PartialEq>(&mut self, label: &str, picked: &mut T, option: T) -> bool {
        let mark = Mark::Radio(*picked == option);
        let clicked = self.menu_row_marked(label, None, true, Some(mark), None);
        if clicked {
            *picked = option;
        }
        clicked
    }

    /// [`menu_radio`](Ui::menu_radio) that can be off: it shows which one is
    /// picked, and cannot be clicked.
    pub fn menu_radio_enabled<T: PartialEq>(
        &mut self,
        label: &str,
        picked: &mut T,
        option: T,
        enabled: bool,
    ) -> bool {
        let mark = Mark::Radio(*picked == option);
        let clicked = self.menu_row_marked(label, None, enabled, Some(mark), None);
        if clicked {
            *picked = option;
        }
        clicked
    }

    /// One of a group of menu entries, `on` for the one that is chosen now. The
    /// menu closes. Returns whether it was clicked.
    pub fn menu_choice(&mut self, label: &str, on: bool) -> bool {
        self.menu_choice_with_key(label, on, None)
    }

    /// Like `menu_choice`, with the shortcut that selects this option.
    pub fn menu_choice_with_key(&mut self, label: &str, on: bool, key: Option<&str>) -> bool {
        let clicked = self.menu_row_marked(label, key, true, Some(Mark::Radio(on)), None);
        self.ctx_mut().memory.popup_close_requested |= clicked;
        clicked
    }

    /// Uppercase mono group header inside a menu (History / Edit / ...).
    pub fn menu_group_header(&mut self, label: impl AsRef<str>) {
        let style = self.style();
        let font = style.fonts.small;
        let text_str = label.as_ref().to_uppercase();
        // Not close under the last row of the group before it.
        if self.used_rect().height() > GROUP_GAP {
            self.add_space(GROUP_GAP);
        }
        let rect = self.allocate(Vec2::new(self.available().width(), font * 1.25 + 8.0));
        let Ui { ctx, text, .. } = self;
        text.add_text_family(
            &mut ctx.paint,
            &text_str,
            font,
            Pos2::new(rect.min.x + MENU_INSET, rect.min.y + 6.0),
            style.palette.text_secondary,
            None,
            crate::text::FontFamily::Mono,
        );
    }

    fn menu_row(&mut self, label: &str, shortcut: Option<&str>, enabled: bool) -> bool {
        self.menu_row_marked(label, shortcut, enabled, None, None)
    }

    fn menu_row_marked(
        &mut self,
        label: &str,
        shortcut: Option<&str>,
        enabled: bool,
        mark: Option<Mark>,
        color: Option<Color>,
    ) -> bool {
        let style = self.style();
        let id = self.alloc_id(("menu_item", label));

        let text_size = self.text_mut().measure(label, style.fonts.body, None);
        let rect = self.allocate(Vec2::new(self.available().width(), MENU_ROW_H));
        if let Some(node) = self.record(id, crate::ui_tree::WidgetKind::MenuItem, label, rect) {
            node.enabled = enabled;
            node.checked = mark.map(Mark::is_on);
        }
        let key_font = style.fonts.mono;
        let key_w = shortcut.filter(|key| !key.is_empty()).map(|key| {
            let mono = crate::text::FontFamily::Mono;
            self.text_mut().measure_family(key, key_font, None, mono).x
        });
        let key_room = key_w.map_or(0.0, |w| MENU_KEY_GAP + w);
        // One column for the marks: a row without one starts where the others do.
        let marks = self.menu_asks(text_size.x + key_room, mark.is_some());
        let mark_w = match marks {
            true => style.sizes.checkbox + style.spacing.box_label_gap,
            false => 0.0,
        };
        let text_pos = Pos2::new(
            rect.min.x + MENU_INSET + mark_w,
            rect.min.y + (MENU_ROW_H - text_size.y) * 0.5,
        );
        let label_room = rect.max.x - MENU_INSET - key_room - text_pos.x;
        let cut = (text_size.x > label_room).then(|| {
            let font = style.fonts.body;
            let end = crate::text::Elide::End;
            self.painter().elide(label, font, label_room, end)
        });
        let label = cut.as_deref().unwrap_or(label);

        let mut clicked = false;
        if enabled {
            let hovered = self.contains_pointer(rect);
            let pointer_pressed = self.ctx().input.pointer_pressed;
            let pointer_released = self.ctx().input.pointer_released;
            let active_id = self.ctx().memory.active_widget;
            if pointer_pressed && hovered {
                self.ctx_mut().memory.active_widget = Some(id);
            }
            let is_active = active_id == Some(id) || (pointer_pressed && hovered);
            if pointer_released && is_active && hovered {
                clicked = true;
                if mark.is_none() {
                    self.ctx_mut().memory.popup_close_requested = true;
                }
            }

            // The keyboard is in a menu only when a key brought it there: a
            // click on a row leaves it where it was.
            let (focused, activated) = super::focus_interact(self, id, false);
            if activated {
                clicked = true;
                if mark.is_none() {
                    self.ctx_mut().memory.popup_close_requested = true;
                    self.ctx_mut().memory.focused_widget = None;
                }
            }
            self.row_keys(focused);

            let highlight = if is_active {
                Some(style.palette.active)
            } else if hovered {
                Some(style.palette.hover)
            } else {
                None
            };
            if let Some(fill) = highlight {
                self.ctx_mut().paint.push(PaintCmd::Rrect(RectShape::fill(
                    rect,
                    style.rounding.small,
                    fill,
                )));
            }
            if focused {
                self.focus_ring(rect);
            }
        }

        if let Some(mark) = mark {
            let at = Pos2::new(rect.min.x + MENU_INSET, rect.center().y);
            self.paint_mark(mark, at);
        }

        let label_color = if enabled {
            color.unwrap_or(style.palette.text)
        } else {
            style.palette.text_disabled
        };
        // A key must be readable on a row that is off, too.
        let key_color = match enabled {
            true => style.palette.text_secondary,
            false => style.palette.text_disabled,
        };
        let shortcut_draw = key_w.map(|w| {
            let y = rect.min.y + (MENU_ROW_H - key_font * 1.25) * 0.5;
            (
                Pos2::new(rect.max.x - MENU_INSET - w, y),
                key_font,
                key_color,
            )
        });
        let Ui { ctx, text, .. } = self;
        text.add_text(
            &mut ctx.paint,
            label,
            style.fonts.body,
            text_pos,
            label_color,
            None,
        );
        if let Some((pos, font, color)) = shortcut_draw {
            let shortcut = shortcut.unwrap_or_default();
            text.add_text_family(
                &mut ctx.paint,
                shortcut,
                font,
                pos,
                color,
                None,
                crate::text::FontFamily::Mono,
            );
        }
        clicked
    }
}

/// The area of the panel that the menu or submenu `id` opens.
fn panel_area(id: Id) -> Id {
    id.with("panel").with("area")
}

impl Ui<'_> {
    /// Up and Down go from the row that has the keyboard to the rows beside it.
    fn row_keys(&mut self, focused: bool) {
        for (arrow, backward) in [(Key::ArrowUp, true), (Key::ArrowDown, false)] {
            if focused && self.ctx().input.key_pressed(arrow) {
                self.ctx_mut().memory.focus_move_requested = Some(backward);
            }
        }
    }

    fn focus_ring(&mut self, rect: Rect) {
        if !self.shows_focus() {
            return;
        }
        let style = self.style();
        (self.painter()).row_focus_ring(rect, style.rounding.small, &style);
    }
}

/// What the rows of one menu ask of it. It is kept from one frame for the next:
/// a menu is as wide as its longest label, a gap and its longest key, and all
/// its labels start after the marks when one row has a mark.
#[derive(Clone, Copy, Default)]
struct MenuFit {
    width: f32,
    marks: bool,
}

/// The menu whose rows are laid out now: what they asked last time, and what
/// they ask in this frame.
#[derive(Clone, Copy, Default)]
pub(crate) struct MenuNow {
    last: MenuFit,
    next: MenuFit,
}

fn menu_now_key() -> Id {
    Id::ROOT.with("menu_laid_out_now")
}

/// How wide the menu `id` is in this frame: what its rows asked for last time,
/// and at least `min`.
pub(crate) fn menu_width(ui: &Ui, id: Id, min: f32) -> f32 {
    let fit = ui.ctx().memory.data_get::<MenuFit>(id.with("fit"));
    let asked = fit.map_or(0.0, |fit| fit.width + 2.0 * MENU_PAD);
    asked.clamp(min, MENU_MAX_WIDTH.max(min))
}

/// Before the rows of the menu `id`. Returns what [`menu_rows_end`] needs: the
/// menu that this one is a part of.
pub(crate) fn menu_rows_begin(ui: &mut Ui, id: Id) -> Option<MenuNow> {
    let memory = &mut ui.ctx_mut().memory;
    let last = memory.data_get::<MenuFit>(id.with("fit")).copied();
    let outer = memory.data_remove::<MenuNow>(menu_now_key());
    let now = MenuNow {
        last: last.unwrap_or_default(),
        next: MenuFit::default(),
    };
    memory.data_insert(menu_now_key(), now);
    outer
}

/// After the rows of the menu `id`.
pub(crate) fn menu_rows_end(ui: &mut Ui, id: Id, outer: Option<MenuNow>) {
    let memory = &mut ui.ctx_mut().memory;
    if let Some(now) = memory.data_remove::<MenuNow>(menu_now_key()) {
        memory.data_insert(id.with("fit"), now.next);
    }
    if let Some(outer) = outer {
        memory.data_insert(menu_now_key(), outer);
    }
}

impl Ui<'_> {
    /// A row tells its menu how wide its label and key are, without the
    /// insets, and whether it has a mark. Returns whether the rows of this
    /// menu leave room for a mark.
    pub(crate) fn menu_asks(&mut self, content: f32, mark: bool) -> bool {
        let style = self.style();
        let mark_w = style.sizes.checkbox + style.spacing.box_label_gap;
        let Some(now) = self
            .ctx_mut()
            .memory
            .data_get_mut::<MenuNow>(menu_now_key())
        else {
            return mark;
        };
        now.next.marks |= mark;
        let marks = now.last.marks || now.next.marks;
        let width = content + 2.0 * MENU_INSET + if marks { mark_w } else { 0.0 };
        now.next.width = now.next.width.max(width);
        marks
    }
}

/// What a row of a menu shows before its label: the box of a
/// [`Checkbox`](super::Checkbox) or the circle of a [`Radio`](super::Radio),
/// on or off.
#[derive(Clone, Copy)]
enum Mark {
    Check(bool),
    Radio(bool),
}

impl Mark {
    fn is_on(self) -> bool {
        let (Mark::Check(on) | Mark::Radio(on)) = self;
        on
    }
}

impl Ui<'_> {
    /// `at` is the middle of its left edge.
    fn paint_mark(&mut self, mark: Mark, at: Pos2) {
        let size = self.style().sizes.checkbox;
        let rect = Rect::from_min_size(Pos2::new(at.x, at.y - size * 0.5), Vec2::splat(size));
        match mark {
            Mark::Check(on) => {
                let state = BoxState {
                    on: f32::from(on),
                    ..Default::default()
                };
                paint_box(self, rect, state);
            }
            Mark::Radio(on) => paint_circle(self, rect, f32::from(on), 0.0, false),
        }
    }
}

/// What a [`menu_panel`] belongs to.
#[derive(Clone, Copy)]
enum PanelOf {
    Menu,
    /// `leaves`: it closes with this frame, as the pointer went to another row.
    Submenu {
        leaves: bool,
    },
}

/// Render the floating panel of the menu or submenu `owner` at `anchor`
/// containing `body`, filed as a topmost area. `trigger` is the row/button
/// that opened it, so a click on the trigger itself doesn't count as an
/// outside-click. Returns `true` when the panel should close (selection made,
/// Esc, Left in a submenu, or click outside both the panel and its trigger).
/// The keyboard goes back to `owner` then, if it was in the panel.
fn menu_panel(
    ui: &mut Ui,
    owner: Id,
    anchor: Pos2,
    trigger: Rect,
    width: f32,
    of: PanelOf,
    body: impl FnOnce(&mut Ui),
) -> bool {
    let is_submenu = matches!(of, PanelOf::Submenu { .. });
    let style = ui.style();
    let id = owner.with("panel");
    let area_id = panel_area(owner);
    let focused_before = ui.ctx().memory.focused_widget;
    let width = menu_width(ui, id, width);
    let scratch = Rect::from_min_size(anchor, Vec2::new(width, 2000.0));

    let body_start = ui.ctx().paint.len();
    let overlay_start = ui.ctx().overlay_paint.len();
    let used_h = {
        let Ui { ctx, text, .. } = ui;
        let opts = UiOptions {
            padding: Vec2::splat(MENU_PAD),
            spacing: MENU_ROW_GAP,
        };
        let mut inner = Ui::with_root(
            ctx,
            text,
            scratch,
            Direction::TopDown,
            opts,
            id.with("root"),
        );
        inner.set_area(Some(area_id));
        let outer = menu_rows_begin(&mut inner, id);
        body(&mut inner);
        menu_rows_end(&mut inner, id, outer);
        inner.used_rect().height()
    };
    let drained: Vec<PaintCmd> = ui.ctx_mut().paint.drain(body_start..).collect();

    let panel = Rect::from_min_size(anchor, Vec2::new(width, (used_h + 8.0).max(20.0)));

    // Nested popups (submenus, combo dropdowns) pushed into `overlay_paint`
    // while the body ran; they must render above this panel's bg/shadow, so
    // pull them out, paint the panel, then re-append them.
    let children: Vec<PaintCmd> = ui.ctx_mut().overlay_paint.drain(overlay_start..).collect();
    ui.ctx_mut().overlay_paint.push(PaintCmd::Rrect(
        RectShape::fill(
            panel,
            style.rounding.panel,
            style
                .palette
                .elevated
                .with_alpha(style.palette.popover_alpha),
        )
        .with_stroke(style.metrics.border, style.palette.stroke_strong),
    ));
    ui.ctx_mut().overlay_paint.extend(drained);
    ui.ctx_mut().overlay_paint.extend(children);

    let area = ui
        .ctx_mut()
        .memory
        .area_entry(area_id, panel.min, Order::Tooltip);
    area.pos = panel.min;
    area.size = panel.size();

    // Rule 1: outside-press / Escape / wheel / focus-loss are resolved once in
    // `Context::begin_frame` and the offending input is consumed there. The
    // trigger is registered too, so that the menu button's own press still
    // reaches its toggle; nested flyouts and combo dropdowns push themselves
    // *above* this panel on the stack, which is what keeps a click inside a
    // child from collapsing the chain (this replaces `topmost_area_contains`).
    ui.ctx_mut().modal_push_from(area_id, trigger, panel);

    let memory = &ui.ctx().memory;
    let focused = memory.focused_widget;
    let has_keys = focused.is_some_and(|it| memory.focusable_in(area_id).contains(&it));
    // Left leaves a submenu, as Right opened it.
    let leaves = matches!(of, PanelOf::Submenu { leaves: true })
        || has_keys && is_submenu && ui.ctx().input.key_pressed(Key::ArrowLeft);
    // In a menu of the bar, Left and Right go to the menu beside it: its button
    // takes the keyboard, and the bar moves it on. Not if a row used the key
    // for its submenu.
    let pressed = |key| ui.ctx().input.key_pressed(key);
    let aside = pressed(Key::ArrowLeft) || pressed(Key::ArrowRight);
    let is_free = focused.is_none() || focused == Some(owner) || has_keys;
    let row_took = focused != focused_before || memory.focus_scope_requested.is_some();
    if !is_submenu && aside && is_free && !row_took {
        ui.ctx_mut().memory.focused_widget = Some(owner);
    }
    // A menu that the mouse opened: Down goes to its first row.
    if focused.is_none() && !is_submenu && ui.ctx().input.key_pressed(Key::ArrowDown) {
        ui.ctx_mut().memory.focus_scope_requested = Some(area_id);
    }
    let closed = leaves
        || ui.ctx().memory.popup_close_requested
        || ui.ctx().modal_dismissed(area_id).is_some();
    if closed {
        ui.ctx_mut().modal_dismiss(area_id);
        // A row that is gone must not keep the keyboard.
        if has_keys && ui.ctx().memory.focused_widget == focused {
            ui.ctx_mut().memory.focused_widget = Some(owner);
        }
    }
    closed
}
