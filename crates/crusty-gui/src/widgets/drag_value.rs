use std::ops::RangeInclusive;

use crate::animation::approach_half_life;
use crate::context::{CursorIcon, Ui};
use crate::input::Key;
use crate::math::{Color, Pos2, Rect, Vec2};
use crate::paint::{PaintCmd, RectShape};
use crate::response::Response;
use crate::widgets::TextEdit;

/// Persisted while the pointer drags the field horizontally.
#[derive(Clone, Copy)]
struct DragState {
    start_x: f32,
    last_x: f32,
    /// The number where it was pressed.
    start: Start,
    /// It went far enough to be no click, and stays none on the way back.
    is_drag: bool,
    /// What was dragged and is not a step yet.
    rest: f64,
}

#[derive(Clone, Copy)]
enum Start {
    F32(f32),
    Whole(i128),
}

/// Persisted while the field is in click-to-type edit mode.
struct EditState {
    text: String,
    /// The text at the start. It can be a rounded value, so it is not written
    /// back unless the user changes it.
    opened: String,
    just_opened: bool,
}

impl EditState {
    fn open(text: String) -> Self {
        Self {
            opened: text.clone(),
            text,
            just_opened: true,
        }
    }
}

/// Stands for values that are not the same.
pub const MIXED: &str = "Mixed";

/// What a [`DragValue`] did in a frame.
pub struct DragValueOutput {
    pub response: Response,
    /// The user set the number. It can be the one that was there, which is an edit all the
    /// same of a [`mixed`](DragValue::mixed) field.
    pub changed: bool,
}

/// Numeric field in the spirit of egui's `DragValue`: drag horizontally to
/// scrub the value, click (without dragging) to type it. Styled like the
/// rest of crusty (flat fill, 1px stroke, accent on interaction).
pub struct DragValue<'a> {
    value: Number<'a>,
    // f64 like egui: literal 0.01 gives 2 auto decimals, while an
    // f32-widened 0.01 gives 3 — call sites rely on that distinction.
    speed: f64,
    range: Option<RangeInclusive<f32>>,
    prefix: String,
    suffix: String,
    /// The suffix is a unit, with a space before it.
    has_unit: bool,
    min_decimals: Option<usize>,
    max_decimals: Option<usize>,
    width: Option<f32>,
    height: Option<f32>,
    fill: Option<Color>,
    caps_step: Option<f32>,
    axis: Option<(String, Color)>,
    inert_end: f32,
    range_line: bool,
    whole: bool,
    mixed: bool,
    changed: bool,
}

/// What the field changes.
enum Number<'a> {
    F32(&'a mut f32),
    /// Every digit counts: an `f32` has only seven.
    Whole(&'a mut dyn Whole, RangeInclusive<i128>),
}

/// A whole number of any width.
pub trait Whole {
    fn get(&self) -> i128;
    fn set(&mut self, value: i128);
}

impl Whole for i128 {
    fn get(&self) -> i128 {
        *self
    }

    fn set(&mut self, value: i128) {
        *self = value;
    }
}

impl Whole for i32 {
    fn get(&self) -> i128 {
        (*self).into()
    }

    fn set(&mut self, value: i128) {
        *self = value.clamp(i32::MIN.into(), i32::MAX.into()) as i32;
    }
}

impl<'a> DragValue<'a> {
    pub fn new(value: &'a mut f32) -> Self {
        Self::of(Number::F32(value))
    }

    /// For a whole number, which stays in `range`: a drag goes by whole steps, and
    /// an arrow key by one.
    pub fn int<T: Whole>(value: &'a mut T, range: RangeInclusive<T>) -> Self {
        let range = range.start().get()..=range.end().get();
        let mut field = Self::of(Number::Whole(value, range));
        field.whole = true;
        field.decimals(0).min_decimals(0)
    }

    fn of(value: Number<'a>) -> Self {
        Self {
            value,
            speed: 0.1,
            range: None,
            prefix: String::new(),
            suffix: String::new(),
            has_unit: false,
            min_decimals: None,
            max_decimals: None,
            width: None,
            height: None,
            fill: None,
            caps_step: None,
            axis: None,
            inert_end: 0.0,
            range_line: false,
            whole: false,
            mixed: false,
            changed: false,
        }
    }

    /// Room at the right end that belongs to a button of the caller, drawn
    /// over the field: a press there is not a press on the field.
    pub fn inert_end(mut self, w: f32) -> Self {
        self.inert_end = w;
        self
    }

    /// Transform-style axis marking: a 3px color inset edge plus a tinted
    /// mono letter at the field's left. The axis color stays inside the
    /// field — never on its border or fill.
    pub fn axis(mut self, label: impl Into<String>, color: Color) -> Self {
        self.axis = Some((label.into(), color));
        self
    }

    /// Spinbox caps: −/+ buttons (22px, `header` fill) at the field's
    /// ends, stepping the value by `step` per click.
    pub fn caps(mut self, step: f32) -> Self {
        self.caps_step = Some(step);
        self
    }

    /// It stands for several numbers that are not the same: it says "Mixed", and one
    /// types a new one instead of changing that of the value. A drag starts at the value.
    pub fn mixed(mut self, mixed: bool) -> Self {
        self.mixed = mixed;
        self
    }

    /// Display-only prefix shown before the number (e.g. `"X: "`).
    pub fn prefix(mut self, prefix: impl Into<String>) -> Self {
        self.prefix = prefix.into();
        self
    }

    /// Value change per dragged pixel (default 0.1).
    pub fn speed(mut self, speed: impl Into<f64>) -> Self {
        self.speed = speed.into();
        self
    }

    /// A line at the bottom shows where the number is in its range. It follows a drag if
    /// the speed is the range by the width.
    pub fn range_line(mut self, shows: bool) -> Self {
        self.range_line = shows;
        self
    }

    /// Clamp the value to this range on drag and on typed input.
    pub fn range(mut self, range: RangeInclusive<f32>) -> Self {
        self.range = Some(range);
        self
    }

    /// Display-only suffix right after the number.
    pub fn suffix(mut self, suffix: impl Into<String>) -> Self {
        (self.suffix, self.has_unit) = (suffix.into(), false);
        self
    }

    /// The unit of the number: grey, at the end of the field, and it gives way to a long
    /// number. A degree sign stays at the number, as people write it.
    pub fn unit(self, unit: &str) -> Self {
        let suffix = unit_suffix(unit);
        let has_unit = suffix.starts_with(' ');
        Self {
            has_unit,
            ..self.suffix(suffix)
        }
    }

    /// Maximum shown decimal places. Default: speed-derived (like egui) —
    /// `ceil(log10(1/speed))` plus two extra digits when needed to
    /// round-trip the value.
    pub fn decimals(mut self, decimals: usize) -> Self {
        self.max_decimals = Some(decimals);
        self
    }

    /// Minimum shown decimal places (trailing zeros kept up to this count).
    /// Default: speed-derived, `ceil(log10(1/speed))` clamped to [0, 15].
    pub fn min_decimals(mut self, decimals: usize) -> Self {
        self.min_decimals = Some(decimals);
        self
    }

    fn decimal_range(&self) -> (usize, usize) {
        let auto = if self.speed.abs() > 0.0 {
            (1.0 / self.speed.abs()).log10().ceil().clamp(0.0, 15.0) as usize
        } else {
            2
        };
        let max = self.max_decimals.unwrap_or(auto + 2);
        let min = self.min_decimals.unwrap_or(auto.min(max));
        (min, max.max(min))
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    pub fn height(mut self, h: f32) -> Self {
        self.height = Some(h);
        self
    }

    /// Override the field background (default: `palette.active`).
    pub fn fill(mut self, color: Color) -> Self {
        self.fill = Some(color);
        self
    }

    fn add(&mut self, delta: f64) {
        self.changed = true;
        match &mut self.value {
            Number::F32(value) => {
                let now = **value + delta as f32;
                self.set(now);
            }
            Number::Whole(value, range) => {
                let now = value.get().saturating_add(delta as i128);
                value.set(now.clamp(*range.start(), *range.end()));
            }
        }
    }

    fn set(&mut self, v: f32) {
        let v = self.clamp(v);
        if let Number::F32(value) = &mut self.value {
            **value = v;
        }
    }

    /// By how much it changes at least: hundredths for a speed of 0.03.
    fn step(&self) -> f64 {
        match self.speed.abs() {
            speed if speed > 0.0 && !self.whole => 10f64.powf(speed.log10().floor()).min(1.0),
            _ => 1.0,
        }
    }

    /// Goes `delta` on from where it is, by whole [steps](Self::step). Returns what is left
    /// over.
    fn scrub(&mut self, delta: f64) -> f64 {
        let step = self.step();
        let before = match &self.value {
            // An edit of what is no number starts at zero.
            Number::F32(value) if !value.is_finite() => 0.0,
            Number::F32(value) => f64::from(**value),
            // By itself: it can have more digits than this.
            Number::Whole(..) => 0.0,
        };
        let steps = ((before + delta) / step).round() - (before / step).round();
        if steps == 0.0 {
            return delta;
        }
        // A tenth has no exact number, one by ten has.
        let (after, per) = ((before / step).round() + steps, (1.0 / step).round());
        match &self.value {
            Number::F32(_) => {
                self.changed = true;
                self.set((after / per) as f32);
            }
            Number::Whole(..) => self.add(steps),
        }
        before + delta - after / per
    }

    fn start(&self) -> Start {
        match &self.value {
            Number::F32(value) => Start::F32(**value),
            Number::Whole(value, _) => Start::Whole(value.get()),
        }
    }

    fn go_back(&mut self, start: Start) {
        self.changed = true;
        match (&mut self.value, start) {
            // Also one that is out of range, but not one that is no number.
            (Number::F32(value), Start::F32(start)) if start.is_finite() => **value = start,
            (Number::F32(_), _) => self.set(0.0),
            (Number::Whole(value, _), Start::Whole(start)) => value.set(start),
            _ => {}
        }
    }

    /// Takes what the user typed, if that is a number.
    fn read(&mut self, typed: &str) {
        match &mut self.value {
            Number::F32(_) => {
                // "nan" and "inf" can be parsed, too.
                if let Some(v) = typed.parse::<f32>().ok().filter(|v| v.is_finite()) {
                    self.changed = true;
                    self.set(v);
                }
            }
            Number::Whole(value, range) => {
                if let Some(v) = whole_number(typed) {
                    self.changed = true;
                    value.set(v.clamp(*range.start(), *range.end()));
                }
            }
        }
    }

    fn text(&self, min_decimals: usize, max_decimals: usize) -> String {
        match &self.value {
            Number::F32(value) => format_number(**value, min_decimals, max_decimals),
            Number::Whole(value, _) => value.get().to_string(),
        }
    }

    /// What stands in the field while nobody types, and the unit after it.
    fn shown(&self, min_decimals: usize, max_decimals: usize) -> (String, &str) {
        if self.mixed {
            return (MIXED.into(), "");
        }
        let number = self.text(min_decimals, max_decimals);
        (format!("{}{number}", self.prefix), &self.suffix)
    }

    fn clamp(&self, v: f32) -> f32 {
        // An edit of what is no number starts at zero.
        let v = if v.is_nan() { 0.0 } else { v };
        match &self.range {
            Some(r) => v.clamp(*r.start(), *r.end()),
            None => v,
        }
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        self.show_full(ui).response
    }

    pub fn show_full(mut self, ui: &mut Ui) -> DragValueOutput {
        let response = self.draw(ui);
        DragValueOutput {
            response,
            changed: self.changed,
        }
    }

    fn draw(&mut self, ui: &mut Ui) -> Response {
        let style = ui.style();
        let id = ui.alloc_id("drag_value");
        let font = style.fonts.body;
        let width = self.width.unwrap_or(64.0);
        let height = self.height.unwrap_or(style.metrics.control_height);
        let (min_dec, max_dec) = self.decimal_range();

        // ── Edit mode: hand the rect to an embedded TextEdit until the
        //    user commits (Enter / click-away) or cancels (Escape).
        if let Some(mut edit) = ui.ctx_mut().memory.data_remove::<EditState>(id) {
            // By now somebody may have clicked something else.
            let takes_focus = edit.just_opened && !ui.ctx().input.pointer_pressed;
            let out = TextEdit::new(&mut edit.text)
                .id(id.with("text"))
                .width(width)
                .height(height)
                .fill(self.fill.unwrap_or(if style.slot_fields {
                    style.palette.input
                } else {
                    style.palette.active
                }))
                .request_focus(takes_focus)
                .inert_end(self.inert_end)
                .show_full(ui);
            edit.just_opened = false;
            let commit = out.submitted || (!out.focused && !out.cancelled);
            if commit && edit.text != edit.opened {
                let raw = edit.text.trim();
                let raw = raw.strip_prefix(self.prefix.trim()).unwrap_or(raw);
                let number = raw.trim_end_matches(self.suffix.trim()).trim().to_string();
                self.read(&number);
                ui.ctx_mut().memory.took_typed = true;
            }
            if !commit && !out.cancelled {
                ui.ctx_mut().memory.data_insert(id, edit);
            }
            return out.response;
        }

        // ── Drag mode.
        let rect = ui.allocate(Vec2::new(width, height));
        let pointer_pos = ui.ctx().input.pointer_pos;
        let pointer_pressed = ui.ctx().input.pointer_pressed;
        let pointer_released = ui.ctx().input.pointer_released;
        let pointer_down = ui.ctx().input.pointer_down;

        // Spinbox caps claim the field's ends; scrub/edit own the middle.
        let cap_w = if self.caps_step.is_some() && !style.slot_fields {
            22.0f32.min(rect.width() * 0.3)
        } else {
            0.0
        };
        let minus_rect =
            crate::math::Rect::from_min_size(rect.min, Vec2::new(cap_w, rect.height()));
        let plus_rect = crate::math::Rect::from_min_size(
            Pos2::new(rect.max.x - cap_w, rect.min.y),
            Vec2::new(cap_w, rect.height()),
        );
        let over_minus = cap_w > 0.0 && ui.contains_pointer(minus_rect);
        let over_plus = cap_w > 0.0 && ui.contains_pointer(plus_rect);
        if let Some(step) = self.caps_step
            && pointer_pressed
        {
            if over_minus {
                self.add(-f64::from(step));
            } else if over_plus {
                self.add(f64::from(step));
            }
        }

        let mut live = rect;
        live.max.x -= self.inert_end;
        let hovered = ui.contains_pointer(live) && !over_minus && !over_plus;

        if pointer_pressed && hovered {
            ui.ctx_mut().memory.active_widget = Some(id);
            // Where it was pressed: it can have moved on in the same frame.
            let start_x = ui.ctx().input.press_pos.x;
            let state = DragState {
                start_x,
                last_x: start_x,
                start: self.start(),
                is_drag: false,
                rest: 0.0,
            };
            ui.ctx_mut().memory.data_insert(id, state);
        }
        let is_active = ui.ctx().memory.active_widget == Some(id);
        let pressed = is_active && pointer_down;

        // Scrub: past a small dead zone, every dragged pixel changes the
        // value by `speed`. Below it a press-release still counts as a
        // click that opens edit mode.
        const DRAG_DEAD_ZONE: f32 = 3.0;
        let mut scrubbing = false;
        // Also what comes with the release: a quick one is over in a frame.
        if is_active
            && (pointer_down || pointer_released)
            && let Some(p) = pointer_pos
            && let Some(st) = ui.ctx_mut().memory.data_get_mut::<DragState>(id)
        {
            let dx = p.x - st.last_x;
            st.last_x = p.x;
            let way = p.x - st.start_x;
            // The dead zone is part of the way.
            let dx = if st.is_drag { dx } else { way };
            st.is_drag |= way.abs() > DRAG_DEAD_ZONE;
            if st.is_drag {
                if dx != 0.0 && way == 0.0 {
                    // The steps are round numbers, and the old one may be none.
                    self.go_back(st.start);
                    st.rest = 0.0;
                } else if dx != 0.0 {
                    st.rest = self.scrub(f64::from(dx) * self.speed + st.rest);
                }
                scrubbing = true;
            }
        }

        let mut clicked = false;
        if pointer_released && is_active {
            let was_click = ui
                .ctx()
                .memory
                .data_get::<DragState>(id)
                .is_none_or(|st| !st.is_drag);
            ui.ctx_mut().memory.data_remove::<DragState>(id);
            if was_click && hovered {
                clicked = true;
            }
        }

        let (focused, activated) = crate::widgets::focus_interact(ui, id, clicked);
        if activated || clicked {
            clicked = true;
            let edit = EditState::open(match self.mixed {
                true => String::new(),
                false => self.text(min_dec, max_dec),
            });
            let memory = &mut ui.ctx_mut().memory;
            memory.data_insert(id, edit);
            // The next key is for its text, also for a host that asks before the next
            // frame.
            (memory.focused_widget, memory.text_focus) = (Some(id.with("text")), true);
        } else if focused {
            for (key, way) in [(Key::ArrowUp, 1.0), (Key::ArrowDown, -1.0)] {
                if !ui.ctx().input.key_pressed(key) {
                    continue;
                }
                match self.caps_step {
                    Some(step) => self.add(way * f64::from(step)),
                    // A fast one goes as far as with one pixel of a drag.
                    None if self.speed.abs() > 1.0 && !self.whole => {
                        self.scrub(way * self.speed.abs());
                    }
                    None => _ = self.scrub(way * self.step()),
                }
            }
        }

        if scrubbing || hovered {
            ui.ctx_mut().set_cursor_icon(CursorIcon::ResizeEw);
        }

        let dt = ui.ctx().dt();
        let mem = ui.ctx_mut().memory.get_or_default(id);
        mem.seen_this_frame = true;
        mem.last_rect = rect;
        mem.hover_anim = approach_half_life(
            mem.hover_anim,
            if hovered || pressed { 1.0 } else { 0.0 },
            dt,
            style.motion.hover_half_life,
        );
        mem.press_anim = approach_half_life(
            mem.press_anim,
            if pressed { 1.0 } else { 0.0 },
            dt,
            style.motion.press_half_life,
        );
        let hover_anim = mem.hover_anim;
        let press_anim = mem.press_anim;

        if style.slot_fields {
            super::paint_slot(ui, rect, self.fill, hover_anim, focused || pressed);
            let (number, suffix) = self.shown(min_dec, max_dec);
            paint_slot_value(
                ui,
                rect,
                &number,
                suffix.trim(),
                self.axis.as_ref().map(|(_, color)| *color),
                self.inert_end,
            );
            if let Some(node) = ui.record(id, crate::ui_tree::WidgetKind::DragValue, "", rect) {
                node.value = Some(format!("{number}{suffix}"));
            }
            return Response {
                id,
                rect,
                hovered,
                pressed,
                clicked,
                hover_anim,
                press_anim,
            };
        }

        let fill = self.fill.unwrap_or(style.palette.input);
        let stroke = if focused {
            style.palette.focus_ring
        } else {
            style
                .palette
                .stroke
                .lerp(style.palette.stroke_strong, hover_anim)
        };
        let shape = RectShape::fill(rect, style.rounding.widget, fill)
            .with_stroke(style.metrics.border, stroke);
        ui.ctx_mut().paint.push(PaintCmd::Rrect(shape));

        // Axis inset edge + letter, inside the border.
        let mut text_left = rect.min.x;
        if let Some((label, axis_color)) = &self.axis {
            let b = style.metrics.border;
            // The letter is never larger than the value beside it.
            let k = (font / 10.0).min(1.0);
            let strip = crate::math::Rect::from_min_size(
                Pos2::new(rect.min.x + b, rect.min.y + b),
                Vec2::new(3.0 * k, rect.height() - 2.0 * b),
            );
            let r = style.rounding.widget;
            let strip_rounding = crate::math::Rounding {
                nw: (r.nw - b).max(0.0),
                ne: 0.0,
                sw: (r.sw - b).max(0.0),
                se: 0.0,
            };
            ui.ctx_mut().paint.push(PaintCmd::Rrect(RectShape::fill(
                strip,
                strip_rounding,
                *axis_color,
            )));
            let letter_font = 10.0 * k;
            let lsize = ui.text_mut().measure_family(
                label,
                letter_font,
                None,
                crate::text::FontFamily::Mono,
            );
            let lpos = Pos2::new(
                strip.max.x + 5.0 * k,
                rect.min.y + (rect.height() - lsize.y) * 0.5,
            );
            let Ui { ctx, text: tr, .. } = ui;
            tr.add_text_family(
                &mut ctx.paint,
                label,
                letter_font,
                lpos,
                *axis_color,
                None,
                crate::text::FontFamily::Mono,
            );
            text_left = lpos.x + lsize.x + 2.0 * k;
        }

        if cap_w > 0.0 {
            for (cap, over, glyph) in [(minus_rect, over_minus, "−"), (plus_rect, over_plus, "+")]
            {
                let cap = cap.shrink(1.0);
                let cap_fill = if over {
                    style.palette.hover
                } else {
                    style.palette.header
                };
                ui.ctx_mut().paint.push(PaintCmd::Rrect(RectShape::fill(
                    cap,
                    style.rounding.small,
                    cap_fill,
                )));
                let gsize =
                    ui.text_mut()
                        .measure_family(glyph, font, None, crate::text::FontFamily::Mono);
                let gpos = Pos2::new(
                    cap.min.x + (cap.width() - gsize.x) * 0.5,
                    cap.min.y + (cap.height() - gsize.y) * 0.5,
                );
                let gcolor = style.palette.text_secondary;
                let Ui { ctx, text: tr, .. } = ui;
                tr.add_text_family(
                    &mut ctx.paint,
                    glyph,
                    font,
                    gpos,
                    gcolor,
                    None,
                    crate::text::FontFamily::Mono,
                );
            }
        }

        // Values render mono — width-stable while scrubbing.
        let (number, suffix) = self.shown(min_dec, max_dec);
        let text = format!("{number}{suffix}");
        let mono = crate::text::FontFamily::Mono;
        let (mut shown, unit) = match self.has_unit {
            true => (number, suffix.trim_start()),
            false => (text.clone(), ""),
        };
        let mut size = ui.painter().measure_text_family(&shown, font, None, mono);
        let y = rect.min.y + (rect.height() - size.y) * 0.5;
        if cap_w > 0.0 {
            shown.clone_from(&text);
            size = ui.painter().measure_text_family(&shown, font, None, mono);
            text_left += ((rect.max.x - text_left) - size.x).max(0.0) * 0.5;
        } else {
            let pad = if self.axis.is_some() { 3.0 } else { 6.0 };
            text_left += pad;
            let end = rect.max.x - self.inert_end - pad;
            let unit_size = ui.painter().measure_text_family(unit, font, None, mono);
            let unit_left = end - unit_size.x;
            let is_whole = text_left + size.x <= end;
            if !unit.is_empty() && text_left + size.x + 6.0 <= unit_left {
                // It is read, like the number.
                let color = style.palette.text_secondary;
                let at = Pos2::new(unit_left, y);
                ui.painter().text_family(at, unit, font, color, None, mono);
            } else if (!unit.is_empty() || !is_whole) && hovered && !pressed {
                super::show_tooltip_for(ui, rect, &text);
            }
            if self.mixed && !is_whole {
                shown = "\u{2014}".into();
                size = ui.painter().measure_text_family(&shown, font, None, mono);
            }
            // One that is too long shows fewer decimals.
            let ending = if unit.is_empty() { suffix } else { "" };
            for decimals in (0..max_dec).rev() {
                if self.mixed || self.whole || text_left + size.x <= end {
                    break;
                }
                let number = self.text(decimals.min(min_dec), decimals);
                shown = format!("{}{number}{ending}", self.prefix);
                size = ui.painter().measure_text_family(&shown, font, None, mono);
            }
        }
        let color = match self.mixed {
            true => style.palette.text_secondary,
            false => style.palette.text_mono,
        };
        let part = match (&self.value, &self.range) {
            (Number::F32(value), Some(range)) => {
                (**value - range.start()) / (range.end() - range.start())
            }
            (Number::Whole(value, range), _) => {
                let from = |at: i128| at.saturating_sub(*range.start()) as f32;
                from(value.get()) / from(*range.end())
            }
            _ => 0.0,
        };
        if self.range_line {
            let border = style.metrics.border;
            let line = Rect::from_min_max(
                Pos2::new(rect.min.x + border, rect.max.y - border - 2.0),
                Pos2::new(rect.max.x - border, rect.max.y - border),
            );
            let width = match self.mixed || part.is_nan() {
                true => 0.0,
                // At its least, too, it can be seen where the range begins.
                false => (line.width() * part.clamp(0.0, 1.0)).max(2.0),
            };
            let to = Pos2::new(line.min.x + width, line.max.y);
            let filled = Rect::from_min_max(line.min, to);
            let track = style.palette.stroke_strong;
            ui.painter().rect_filled(line, 0.0, track);
            ui.painter()
                .rect_filled(filled, 0.0, style.palette.accent_active);
        }
        ui.ctx_mut().paint.push(PaintCmd::PushClip(rect));
        let at = Pos2::new(text_left, y);
        ui.painter()
            .text_family(at, &shown, font, color, None, mono);
        ui.ctx_mut().paint.push(PaintCmd::PopClip);

        if let Some(node) = ui.record(id, crate::ui_tree::WidgetKind::DragValue, "", rect) {
            node.value = Some(text);
        }
        Response {
            id,
            rect,
            hovered,
            pressed,
            clicked,
            hover_anim,
            press_anim,
        }
    }
}

/// The value of a number drawn as a slot: at the left with its unit in grey
/// behind it, and "‹ ›" at the right end, which says that it can be dragged. A
/// field of a vector has the color of its axis at the left instead, and the
/// number in the middle.
fn paint_slot_value(
    ui: &mut Ui,
    rect: Rect,
    number: &str,
    unit: &str,
    axis: Option<Color>,
    inert_end: f32,
) {
    let style = ui.style();
    let font = style.fonts.body;
    let p = &style.palette;
    let size = ui.text_mut().measure(number, font, None);
    let mid = rect.center().y;
    let mut x = rect.min.x + font * 0.5;
    if let Some(color) = axis {
        let r = style.rounding.widget;
        let strip = Rect::from_min_size(rect.min, Vec2::new(font * 0.25, rect.height()));
        let rounding = crate::math::Rounding {
            ne: 0.0,
            se: 0.0,
            ..r
        };
        ui.painter().rect_filled(strip, rounding, color);
        x = strip.max.x + (rect.max.x - inert_end - strip.max.x - size.x).max(0.0) * 0.5;
    }
    ui.ctx_mut().paint.push(PaintCmd::PushClip(rect));
    ui.painter()
        .text(Pos2::new(x, mid - size.y * 0.5), number, font, p.text, None);
    let mut end = x + size.x;
    if !unit.is_empty() {
        let small = font * 0.92;
        let unit_size = ui.text_mut().measure(unit, small, None);
        let pos = Pos2::new(end + font * 0.25, mid - unit_size.y * 0.5);
        ui.painter().text(pos, unit, small, p.text_secondary, None);
        end = pos.x + unit_size.x;
    }
    // The sign gives way to a long value.
    let half = font * 0.22;
    let sign = rect.max.x - inert_end - font * 0.45;
    if axis.is_none() && sign - half * 5.0 > end {
        for (x, toward) in [
            (sign - half * 3.6, super::ChevronDirection::Left),
            (sign - half * 0.5, super::ChevronDirection::Right),
        ] {
            super::paint_chevron(
                &mut ui.ctx_mut().paint,
                Pos2::new(x, mid),
                half,
                font * 0.1,
                toward,
                p.text_disabled,
            );
        }
    }
    ui.ctx_mut().paint.push(PaintCmd::PopClip);
}

/// What stands after a number that has this unit.
pub fn unit_suffix(unit: &str) -> String {
    match unit {
        "" | "\u{b0}" => unit.into(),
        unit => format!(" {unit}"),
    }
}

/// The text of a number, as fields show it: rounded to `max_decimals`, and without zeros at
/// its end past the first `min_decimals`.
pub fn format_number(number: f32, min_decimals: usize, max_decimals: usize) -> String {
    let mut text = format!("{number:.max_decimals$}");
    if let Some(point) = text.find('.') {
        let used = text.trim_end_matches('0').len();
        // Without any decimals there is no point.
        let least = match min_decimals {
            0 => point,
            some => (point + 1 + some).min(text.len()),
        };
        let used = if used == point + 1 { point } else { used };
        text.truncate(used.max(least));
    }
    match text.strip_prefix('-') {
        Some(zero) if zero.chars().all(|c| matches!(c, '0' | '.')) => zero.to_string(),
        _ => text,
    }
}

/// `None` if `typed` is no number. A fraction is rounded, without a way through a
/// float, which has too few digits.
fn whole_number(typed: &str) -> Option<i128> {
    let (number, power) = typed.split_once(['e', 'E']).unwrap_or((typed, "0"));
    let power: i64 = power.parse().ok()?;
    let (negative, number) = match number.strip_prefix('-') {
        Some(number) => (true, number),
        None => (false, number.strip_prefix('+').unwrap_or(number)),
    };
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    let digits = [whole, fraction].concat();
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // Where the point is. A place further right is only for a number that is too big.
    let point = (whole.len() as i64).saturating_add(power);
    let digit = |place: i64| {
        let digit = usize::try_from(place)
            .ok()
            .and_then(|at| digits.as_bytes().get(at));
        digit.map_or(0, |digit| i128::from(digit - b'0'))
    };
    let further = |value: i128, by: i128| match negative {
        true => value.saturating_sub(by),
        false => value.saturating_add(by),
    };
    let mut value = 0i128;
    for place in 0..point.min(digits.len() as i64 + 40) {
        value = further(value.saturating_mul(10), digit(place));
    }
    Some(further(value, i128::from(digit(point) >= 5)))
}

#[cfg(test)]
mod tests {
    use super::{format_number, whole_number};

    #[test]
    fn a_number_has_no_more_zeros_than_it_must() {
        for (number, min, max, text) in [
            (1.0, 0, 3, "1"),
            (1.0, 1, 3, "1.0"),
            (1.0, 2, 3, "1.00"),
            (1.0, 3, 2, "1.00"),
            (100.0, 0, 0, "100"),
            (100.0, 0, 2, "100"),
            (0.1 + 0.2, 1, 3, "0.3"),
            (1.25, 0, 3, "1.25"),
            (1.2344, 1, 3, "1.234"),
            (-0.0001, 1, 3, "0.0"),
            (-0.0001, 0, 3, "0"),
            (-0.0, 0, 0, "0"),
            (-20.0, 0, 1, "-20"),
            (f32::NAN, 1, 3, "NaN"),
            (f32::NEG_INFINITY, 1, 3, "-inf"),
        ] {
            assert_eq!(
                format_number(number, min, max),
                text,
                "{number} {min} {max}"
            );
        }
    }

    #[test]
    fn a_whole_number_keeps_every_digit() {
        for (typed, number) in [
            ("18446744073709551614", Some(18446744073709551614)),
            ("18446744073709551614.0", Some(18446744073709551614)),
            ("-3.5", Some(-4)),
            ("-0.5", Some(-1)),
            ("2.4", Some(2)),
            (".6", Some(1)),
            ("1e3", Some(1000)),
            ("9007199254740993e0", Some(9007199254740993)),
            ("-1.25e1", Some(-13)),
            ("5E-1", Some(1)),
            ("5e-2", Some(0)),
            ("1e999", Some(i128::MAX)),
            (&i128::MIN.to_string(), Some(i128::MIN)),
            ("0e999", Some(0)),
            ("+7", Some(7)),
            ("1e", None),
            (".", None),
            ("--1", None),
            ("inf", None),
            ("a", None),
            ("", None),
        ] {
            assert_eq!(whole_number(typed), number, "{typed}");
        }
    }
}
