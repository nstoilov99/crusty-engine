use crate::context::{Direction, Ui, UiOptions};
use crate::id::Id;
use crate::input::Key;
use crate::layer::Order;
use crate::math::{Color, Pos2, Rect, Vec2};
use crate::paint::{PaintCmd, RectShape, TextureId};
use crate::response::Response;
use crate::style::Style;
use crate::text::Elide;

/// Dropdown selector. A trigger button that, when clicked, reveals a
/// popup containing a closure-provided list of options — typically
/// [`SelectableValue`](crate::widgets::SelectableValue)s.
///
/// The dropdown renders into [`Context::overlay_paint`] so it can float
/// above any UI rendered later in the same frame.
pub struct ComboBox {
    id_source: String,
    selected_text: String,
    width: Option<f32>,
    height: Option<f32>,
    popup_width: Option<f32>,
    max_popup_height: f32,
    icon: Option<(TextureId, Color)>,
    dot: Option<Color>,
    inert_end: f32,
    mixed: bool,
    opens: bool,
}

/// The radius of the dot of [`ComboBox::dot`].
const DOT_R: f32 = 4.0;

/// Space around the text of a closed box of height `h`.
fn inset_of(h: f32) -> f32 {
    6.0f32.min(h * 0.4)
}

fn slot_arrow_w(style: &Style) -> f32 {
    style.fonts.body * 0.65
}

/// The chevron at the right end of a field that opens a list. It points up while the list is
/// `open`.
pub fn paint_field_chevron(ui: &mut Ui, field: Rect, open: bool) {
    let color = ui.style().palette.text_secondary;
    paint_field_chevron_in(ui, field, open, color);
}

/// [`paint_field_chevron`] in another colour: quieter in the rows of a list that are not the
/// one in work.
pub fn paint_field_chevron_in(ui: &mut Ui, field: Rect, open: bool, color: Color) {
    let style = ui.style();
    let half = slot_arrow_w(&style) * 0.5;
    let right = field.max.x - inset_of(field.height());
    super::paint_chevron(
        &mut ui.ctx_mut().paint,
        Pos2::new(right - half, field.center().y),
        half,
        style.fonts.body * 0.11,
        match open {
            true => super::ChevronDirection::Up,
            false => super::ChevronDirection::Down,
        },
        color,
    );
}

/// All of a closed box that is not text: the space at both ends, the arrow,
/// and a gap before it.
fn chrome_w(inset: f32, arrow_w: f32) -> f32 {
    inset * 2.0 + arrow_w + 4.0f32.min(inset)
}

/// The `w` in front of the arrow of the closed box `field`.
fn before_arrow(field: Rect, arrow_w: f32, w: f32) -> Rect {
    let end = field.max.x - inset_of(field.height()) - arrow_w;
    Rect::from_min_max(Pos2::new(end - w, field.min.y), Pos2::new(end, field.max.y))
}

impl ComboBox {
    pub fn new(id_source: impl Into<String>) -> Self {
        Self {
            id_source: id_source.into(),
            selected_text: String::new(),
            width: None,
            height: None,
            popup_width: None,
            max_popup_height: 200.0,
            icon: None,
            dot: None,
            inert_end: 0.0,
            mixed: false,
            opens: false,
        }
    }

    /// With `true` the list opens in this frame, and the box has the keyboard. For a key that
    /// the owner of the box reads.
    pub fn open_now(mut self, opens: bool) -> Self {
        self.opens = opens;
        self
    }

    /// It stands for several that are not the same, and says so in place of the text.
    pub fn mixed(mut self, mixed: bool) -> Self {
        self.mixed = mixed;
        self
    }

    /// A picture in front of the selected text: what kind of thing it names.
    pub fn icon(mut self, texture: TextureId, tint: Color) -> Self {
        self.icon = Some((texture, tint));
        self
    }

    /// From the left edge of a box of the usual height to its text, when it has a dot: for
    /// a caller that draws such a value without the box.
    pub const DOT_LEAD: f32 = 22.0;

    /// A dot in front of the selected text, in the colour that this value has elsewhere.
    pub fn dot(mut self, color: Color) -> Self {
        self.dot = Some(color);
        self
    }

    /// Room before the arrow that belongs to a button of the caller, drawn
    /// over the box: a press there does not open the list.
    pub fn inert_end(mut self, w: f32) -> Self {
        self.inert_end = w;
        self
    }

    /// Where the room of [`Self::inert_end`] is in the closed box `field`, for
    /// a style with [`slot_fields`](crate::style::Style::slot_fields).
    pub fn inert_rect(style: &Style, field: Rect, inert_end: f32) -> Rect {
        before_arrow(field, slot_arrow_w(style), inert_end)
    }

    /// How much wider than its text the closed box is, for a style with
    /// [`slot_fields`](crate::style::Style::slot_fields): with a box this much
    /// wider, the text is shown whole.
    pub fn chrome_width(style: &Style, height: f32) -> f32 {
        chrome_w(inset_of(height), slot_arrow_w(style))
    }

    pub fn selected_text(mut self, text: impl Into<String>) -> Self {
        self.selected_text = text.into();
        self
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    /// Height of the closed box (default: the style's `control_height`). The space
    /// around its text shrinks with it.
    pub fn height(mut self, h: f32) -> Self {
        self.height = Some(h);
        self
    }

    /// Cap the dropdown's height (default 200); taller content scrolls.
    pub fn max_popup_height(mut self, h: f32) -> Self {
        self.max_popup_height = h;
        self
    }

    /// Dropdown width (defaults to the trigger's width). Useful when the
    /// options are longer than the trigger can afford to be.
    pub fn popup_width(mut self, w: f32) -> Self {
        self.popup_width = Some(w);
        self
    }

    pub fn show_ui<R>(self, ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> Response {
        let popup_width = self.popup_width;
        let width = self.width;
        self.show_fitted_ui(
            ui,
            move |ui| {
                popup_width
                    .or(width)
                    .unwrap_or_else(|| ui.available().width().min(220.0))
            },
            body,
        )
    }

    /// [`show_ui`](Self::show_ui) with a list as wide as `popup_width` says,
    /// which is asked only while the list is open: measuring every option for
    /// a closed box is wasted.
    pub fn show_fitted_ui<R>(
        mut self,
        ui: &mut Ui,
        popup_width: impl FnOnce(&mut Ui) -> f32,
        body: impl FnOnce(&mut Ui) -> R,
    ) -> Response {
        if self.mixed {
            self.selected_text = super::MIXED.into();
        }
        let style = ui.style();
        let id = ui.alloc_id(("combo", &self.id_source));
        let width = self
            .width
            .unwrap_or_else(|| ui.available().width().min(220.0));
        let trigger_h = self.height.unwrap_or(style.metrics.control_height);
        let inset = inset_of(trigger_h);
        let trigger_rect = ui.allocate(Vec2::new(width, trigger_h));

        // The options are named under the combo box. Its id source is a
        // name for want of a label: when the combo box is named from
        // outside, as the value of a field is (`Rigid Body/Type`, not
        // `…/Type/rb_type`), the id source stays out of the tree.
        let label = if ui.ctx().next_is_named() {
            ""
        } else {
            self.id_source.as_str()
        };
        ui.record_scope(
            id,
            crate::ui_tree::WidgetKind::ComboBox,
            label,
            trigger_rect,
            |node| node.value = Some(self.selected_text.clone()),
        );

        let font = style.fonts.body;
        let arrow_w = slot_arrow_w(&style);
        // The caller's own button sits before the arrow.
        let inert = before_arrow(trigger_rect, arrow_w, self.inert_end);
        let hovered = ui.contains_pointer(trigger_rect)
            && !(self.inert_end > 0.0 && ui.contains_pointer(inert));
        let pointer_pressed = ui.ctx().input.pointer_pressed;

        let was_open = ui
            .ctx()
            .memory
            .get(id)
            .map(|m| m.bool_state)
            .unwrap_or(false);
        let mut is_open = was_open;
        if ui.ctx().modal_dismissed(id.with("popup_area")).is_some() {
            is_open = false;
        }

        // A press on the trigger toggles as usual: the trigger is inside the
        // registered modal rect, so it is never an outside-press and is never
        // consumed out from under us.
        if pointer_pressed && hovered {
            is_open = !is_open;
        }
        let (focused, activated) =
            crate::widgets::focus_interact(ui, id, pointer_pressed && hovered);
        if activated {
            is_open = !is_open;
        }
        if self.opens {
            is_open = true;
            ui.ctx_mut().memory.focused_widget = Some(id);
        }
        // The keyboard goes on to the row of what is chosen now: at once when a key opened the
        // list, and with ArrowDown when the pointer did.
        let down = focused && ui.ctx().input.key_pressed(Key::ArrowDown);
        let to_rows = is_open && (activated || down);
        let keys_id = id.with("opened_by_key");
        if to_rows {
            ui.ctx_mut().memory.data_insert(keys_id, ());
        }

        // ── Trigger render
        let shows_focus = focused && !is_open && ui.shows_focus();
        if style.slot_fields {
            let hover = if hovered { 1.0 } else { 0.0 };
            // Open is gray, as it is for every button with a list. Orange is the keyboard.
            let fill = is_open.then_some(style.palette.selection_fill);
            super::paint_slot(ui, trigger_rect, fill, hover, shows_focus);
        } else {
            let fill = match hovered {
                _ if is_open => style.palette.selection_fill,
                true => style.palette.hover,
                false => style.palette.input,
            };
            let stroke = if shows_focus {
                style.palette.focus_ring
            } else if hovered {
                style.palette.stroke_strong
            } else {
                style.palette.stroke
            };
            ui.ctx_mut().paint.push(PaintCmd::Rrect(
                RectShape::fill(trigger_rect, style.rounding.widget, fill)
                    .with_stroke(style.metrics.border, stroke),
            ));
        }

        // Picture, selected text, arrow
        let mut text_x = trigger_rect.min.x + inset;
        if let Some((texture, tint)) = self.icon {
            let side = (font * 1.1).min(trigger_h);
            let center = Pos2::new(text_x + side * 0.5, trigger_rect.center().y);
            let rect = ui.ctx().snap_square(center, side);
            ui.painter().image(rect, texture, tint);
            text_x += side + inset * 0.7;
        }
        if let Some(color) = self.dot {
            let center = Pos2::new(text_x + DOT_R, trigger_rect.center().y);
            ui.painter().circle_filled(center, DOT_R, color);
            text_x += Self::DOT_LEAD - inset;
        }
        let line_h = ui.text_mut().measure("X", font, None).y;
        let text_max_w =
            trigger_rect.max.x + inset - chrome_w(inset, arrow_w) - self.inert_end - text_x;
        let selected_text = ui
            .text_mut()
            .elide(&self.selected_text, font, text_max_w, Elide::End);
        let selected_pos = Pos2::new(text_x, trigger_rect.center().y - line_h * 0.5);
        paint_field_chevron(ui, trigger_rect, is_open);
        let Ui { ctx, text, .. } = ui;
        text.add_text(
            &mut ctx.paint,
            &selected_text,
            font,
            selected_pos,
            match self.mixed {
                true => style.palette.text_secondary,
                false => style.palette.text,
            },
            None,
        );

        // ── Dropdown render (overlay)
        let popup_area_id = id.with("popup_area");
        let focus_id = id.with("popup_focus");
        let mut measured_h = None;
        if is_open {
            let popup_w = popup_width(ui).max(trigger_rect.width());
            let popup_w = super::menu::menu_width(ui, id, popup_w);
            let panel = ui.clip_rect();
            let dropdown_root = id.with("popup");
            let dropdown_pos = super::popup_pos(
                ui,
                popup_area_id,
                trigger_rect,
                panel,
                popup_w,
                trigger_h,
                2.0,
            );
            // Reserve a generous max height; the dropdown will be tighter
            // than this after we measure the body.
            let scratch_h = 600.0_f32.max(self.max_popup_height + 16.0);
            let scratch_rect = Rect::from_min_size(dropdown_pos, Vec2::new(popup_w, scratch_h));

            // We need the body's commands to land *between* the dropdown
            // background and any later overlay commands, so they:
            //   1. sit above any UI rendered later in this frame, and
            //   2. sit above the dropdown's own background fill.
            // Easiest: push to ctx.paint while the body runs, then move
            // those commands into overlay_paint after sandwiching a
            // background underneath.
            let body_start_main = ui.ctx().paint.len();

            // Content taller than the cap scrolls. The raw height is only
            // known after an unscrolled render, so it's remembered from the
            // last such frame (`aux_anim`): the first open of an oversized
            // popup renders raw once, then scrolls from the next frame on.
            let prev_content_h = ui.ctx().memory.get(id).map(|m| m.aux_anim).unwrap_or(0.0);
            let needs_scroll = prev_content_h > self.max_popup_height + 0.5;
            // As long as it is open.
            ui.ctx_mut().memory.data_get_mut::<()>(keys_id);
            // It opens on its current row. Whether it scrolls is only known in the frame after.
            let opened_id = id.with("opened_in");
            let frame = ui.ctx().frame_index();
            let memory = &mut ui.ctx_mut().memory;
            if !was_open {
                memory.data_insert(opened_id, (frame, to_rows));
            }
            let opened = memory.data_get::<(u64, bool)>(opened_id).copied();
            let opened = opened.filter(|(at, _)| frame.wrapping_sub(*at) <= 1);
            let opens = opened.is_some();
            // The rows are other widgets once they scroll.
            let to_rows = to_rows || needs_scroll && opened.is_some_and(|(_, to_rows)| to_rows);
            memory.list_opens = (opens || to_rows).then_some(to_rows);
            if opens {
                ui.ctx_mut().request_repaint();
            }
            let used_h = {
                let max_h = self.max_popup_height;
                let Ui { ctx, text, .. } = ui;
                let opts = UiOptions {
                    padding: Vec2::new(4.0, 4.0),
                    spacing: 2.0,
                };
                let mut inner = Ui::with_root(
                    ctx,
                    text,
                    scratch_rect,
                    Direction::TopDown,
                    opts,
                    dropdown_root,
                );
                inner.set_area(Some(popup_area_id));
                let outer = super::menu::menu_rows_begin(&mut inner, id);
                if needs_scroll {
                    super::ScrollArea::new(max_h)
                        .auto_shrink(false)
                        .inset(0.0)
                        .spacing(2.0)
                        .show(&mut inner, |ui| {
                            body(ui);
                        });
                } else {
                    body(&mut inner);
                    measured_h = Some(inner.used_rect().height());
                }
                super::menu::menu_rows_end(&mut inner, id, outer);
                inner.used_rect().height()
            };

            let memory = &mut ui.ctx_mut().memory;
            memory.scroll_to = None;
            // None of the rows is the current one.
            if memory.list_opens.take().unwrap_or(false) {
                memory.focus_scope_requested = Some(popup_area_id);
            }
            // Remembered for the frame in which the list is gone.
            let memory = &mut ui.ctx_mut().memory;
            let before = memory.data_remove::<Vec<Id>>(focus_id).unwrap_or_default();
            let mut inside = memory.focusable_in(popup_area_id);
            // A row that a click took away still has the keyboard.
            inside.extend(memory.focused_widget.filter(|id| before.contains(id)));
            memory.data_insert(focus_id, inside);

            let drained: Vec<PaintCmd> = ui.ctx_mut().paint.drain(body_start_main..).collect();

            let dropdown_rect = Rect::from_min_size(
                dropdown_pos,
                Vec2::new(popup_w, (used_h + 8.0).max(trigger_h)),
            );

            // Now push background + drained body into overlay.
            ui.ctx_mut().overlay_paint.push(PaintCmd::Rrect(
                RectShape::fill(
                    dropdown_rect,
                    style.rounding.panel,
                    style
                        .palette
                        .elevated
                        .with_alpha(style.palette.popover_alpha),
                )
                .with_stroke(style.metrics.border, style.palette.stroke_strong),
            ));
            ui.ctx_mut().overlay_paint.extend(drained);

            // Register the dropdown as a top-order interaction area so
            // its items win pointer priority over any window beneath.
            let area =
                ui.ctx_mut()
                    .memory
                    .area_entry(popup_area_id, dropdown_rect.min, Order::Tooltip);
            area.pos = dropdown_rect.min;
            area.size = dropdown_rect.size();

            // ── Close conditions
            // Rule 1: outside-press / Escape / wheel / focus-loss are resolved
            // once in `Context::begin_frame` and the input is consumed there.
            // The trigger is registered too, so that its press still reaches
            // the toggle instead of being swallowed as an outside-press.
            ui.ctx_mut()
                .modal_push_from(popup_area_id, trigger_rect, dropdown_rect);

            if ui.ctx().memory.popup_close_requested {
                is_open = false;
                // Consume the flag: selecting a combo option closes only
                // this popup, not an enclosing menu chain.
                ui.ctx_mut().memory.popup_close_requested = false;
            }
        }

        if !is_open {
            ui.ctx_mut().modal_dismiss(popup_area_id);
            // What had the keyboard in the list is not drawn again: it must
            // not keep the keys from the host. Who opened it by key is at the box again.
            let memory = &mut ui.ctx_mut().memory;
            let back = memory.data_remove::<()>(keys_id).map(|()| id);
            if let Some(gone) = memory.data_remove::<Vec<Id>>(focus_id)
                && memory.focused_widget.is_some_and(|id| gone.contains(&id))
            {
                memory.focused_widget = back;
            }
        }

        ui.end_scope();

        // ── Persist state
        let mem = ui.ctx_mut().memory.get_or_default(id);
        mem.seen_this_frame = true;
        mem.last_rect = trigger_rect;
        mem.bool_state = is_open;
        if let Some(h) = measured_h {
            mem.aux_anim = h;
        }

        Response {
            id,
            rect: trigger_rect,
            hovered,
            pressed: false,
            clicked: pointer_pressed && hovered,
            hover_anim: if hovered { 1.0 } else { 0.0 },
            press_anim: 0.0,
        }
    }
}
