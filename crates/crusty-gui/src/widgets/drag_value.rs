use std::ops::RangeInclusive;

use crate::animation::approach_half_life;
use crate::context::{CursorIcon, Ui};
use crate::input::Key;
use crate::math::{Color, Pos2, Rect, Vec2};
use crate::paint::{PaintCmd, RectShape};
use crate::response::Response;
use crate::text::FontFamily;
use crate::widgets::TextEdit;

/// A part of the range that is less has no line: a stub of it looks like a mistake.
const SHORTEST_RANGE: f32 = 0.02;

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
    /// While a number is typed that is out of the range: the one that it becomes, without its
    /// unit.
    pub becomes: Option<String>,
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
    unit: String,
    /// The unit is in the last field of the row, and not in this one.
    is_unit_elsewhere: bool,
    keep_unit: bool,
    min_decimals: Option<usize>,
    max_decimals: Option<usize>,
    width: Option<f32>,
    height: Option<f32>,
    fill: Option<Color>,
    axis: Option<(String, Color)>,
    name: Option<String>,
    inert_end: f32,
    range_line: bool,
    whole: bool,
    mixed: bool,
    mixed_dash: bool,
    enabled: bool,
    quiet: bool,
    shown_decimals: Option<usize>,
    clock: bool,
    changed: bool,
    becomes: Option<String>,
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
            unit: String::new(),
            is_unit_elsewhere: false,
            keep_unit: false,
            min_decimals: None,
            max_decimals: None,
            width: None,
            height: None,
            fill: None,
            axis: None,
            name: None,
            inert_end: 0.0,
            range_line: false,
            whole: false,
            mixed: false,
            mixed_dash: false,
            enabled: true,
            quiet: false,
            shown_decimals: None,
            clock: false,
            changed: false,
            becomes: None,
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

    /// A word inside the field before its number, for a field that has no label beside it:
    /// `Min 0.00`. In a field that is too narrow for both the word is cut, then left out.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// It stands for several numbers that are not the same: it says "Mixed", and one
    /// types a new one instead of changing that of the value. A drag starts at the value.
    pub fn mixed(mut self, mixed: bool) -> Self {
        self.mixed = mixed;
        self
    }

    /// A [`mixed`](Self::mixed) field shows the dash also where the word has room: another
    /// field of its row has none, and one row says it in one way. See
    /// [`mixed_width`](Self::mixed_width).
    pub fn mixed_dash(mut self, is_dash: bool) -> Self {
        self.mixed_dash = is_dash;
        self
    }

    /// Off: the number stays there to read, and nothing changes it. Say why beside it.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Keep a step editable while the setting that uses it is off.
    pub fn quiet(mut self, quiet: bool) -> Self {
        self.quiet = quiet;
        self
    }

    /// Exactly so many decimals, while nobody types: the fields of one row have the same. The
    /// tooltip and a script have all of the number.
    pub fn shown_decimals(mut self, decimals: Option<usize>) -> Self {
        self.shown_decimals = decimals;
        self
    }

    /// The number is an hour of the day, and the field shows and takes a time: `09:30`. A drag
    /// goes by quarters.
    pub fn clock(mut self) -> Self {
        self.clock = true;
        self
    }

    /// How wide a field with the letter of an [`axis`](Self::axis) is that has room for this
    /// number.
    pub fn axis_width(ui: &mut Ui, number: &str) -> f32 {
        Self::width_with_axis(ui, &in_groups(number), FontFamily::Mono)
    }

    /// How wide a [`mixed`](Self::mixed) field with the letter of an [`axis`](Self::axis) is
    /// that has room for the word.
    pub fn mixed_width(ui: &mut Ui) -> f32 {
        Self::width_with_axis(ui, MIXED, FontFamily::Medium)
    }

    fn width_with_axis(ui: &mut Ui, text: &str, family: FontFamily) -> f32 {
        let style = ui.style();
        let font = style.fonts.body;
        let k = font / 12.0;
        let mut painter = ui.painter();
        let letter = painter.measure_text_family("X", 10.0 * k, None, FontFamily::Mono);
        let word = painter.measure_text_family(text, font, None, family);
        style.metrics.border + 12.0 * k + letter.x + word.x
    }

    /// Value change per dragged pixel (default 0.1).
    pub fn speed(mut self, speed: impl Into<f64>) -> Self {
        self.speed = speed.into();
        self
    }

    /// A line at the bottom shows where the number is in its range: grey, and in the accent
    /// under the pointer. For a range that is closed for a reason, as 0 to 1 or 0 to 180°,
    /// and not for a limit that only keeps mistakes out. It follows a drag if the speed is the
    /// range by the width.
    pub fn range_line(mut self, shows: bool) -> Self {
        self.range_line = shows;
        self
    }

    /// Clamp the value to this range on drag and on typed input.
    pub fn range(mut self, range: RangeInclusive<f32>) -> Self {
        self.range = Some(range);
        self
    }

    /// The unit of the number: grey, at the right end inside the field. It also says how many
    /// decimals there are, if nobody else does: [`decimals_of`]. Where the field is narrow it is
    /// the first to go, and the tooltip has it. The sign for "times" stands before the number:
    /// after it, it looks like the button that clears a search.
    pub fn unit(mut self, unit: &str) -> Self {
        self.unit = unit.into();
        self
    }

    /// Reserve room for the unit even while typing in a wide field.
    pub fn keep_unit(mut self, keep: bool) -> Self {
        self.keep_unit = keep;
        self
    }

    /// The same for one of several side by side, of which only the last shows the unit.
    pub fn unit_elsewhere(mut self, unit: &str) -> Self {
        self.unit = unit.into();
        self.is_unit_elsewhere = true;
        self
    }

    /// Maximum shown decimal places. Default: that of the [unit](decimals_of), or
    /// speed-derived (like egui): `ceil(log10(1/speed))` plus two extra digits when
    /// needed to round-trip the value.
    pub fn decimals(mut self, decimals: usize) -> Self {
        self.max_decimals = Some(decimals);
        self
    }

    /// Minimum shown decimal places (trailing zeros kept up to this count).
    /// Default: that of the [unit](decimals_of), or speed-derived, `ceil(log10(1/speed))`
    /// clamped to [0, 15].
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
        let (least, most) = decimals_of(&self.unit).unwrap_or((auto, auto + 2));
        let max = self.max_decimals.unwrap_or(most);
        let min = self.min_decimals.unwrap_or(least.min(max));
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
            _ if self.clock => 0.25,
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
        // As the field shows it.
        let plain = typed.replace(',', "");
        let hour = hour_of(typed)
            .filter(|_| self.clock)
            .map(|it| it.to_string());
        let typed = match &hour {
            Some(hour) => hour,
            None if in_groups(&plain) == typed => &plain,
            None => typed,
        };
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

    /// See [`DragValueOutput::becomes`]. `None` too for one with too few digits, as the first
    /// `5` of 500 where 10 is the least: more are to come.
    fn out_of_range(&self, typed: &str) -> Option<String> {
        let (is_less, least, becomes) = match &self.value {
            Number::F32(_) => {
                let range = self.range.as_ref()?;
                let value: f32 = typed.parse().ok().filter(|it: &f32| it.is_finite())?;
                let becomes = self.clamp(value);
                let words = |number| format_number(number, 0, self.decimal_range().1);
                let (least, text) = (words(*range.start()), words(becomes));
                (value < becomes, least, (value != becomes).then_some(text)?)
            }
            Number::Whole(_, range) => {
                let value = whole_number(typed)?;
                let becomes = value.clamp(*range.start(), *range.end());
                let text = (value != becomes).then(|| becomes.to_string())?;
                (value < becomes, range.start().to_string(), text)
            }
        };
        let goes_on = is_less && !typed.starts_with('-') && typed.len() < least.len();
        (!goes_on).then_some(becomes)
    }

    fn text(&self, min_decimals: usize, max_decimals: usize) -> String {
        match &self.value {
            Number::F32(value) if self.clock => clock_text(**value),
            Number::F32(value) => format_number(**value, min_decimals, max_decimals),
            Number::Whole(value, _) => value.get().to_string(),
        }
    }

    /// What stands in the field while nobody types.
    fn shown(&self, min_decimals: usize, max_decimals: usize) -> String {
        match self.mixed {
            true => MIXED.into(),
            false => self.text(min_decimals, max_decimals),
        }
    }

    /// The range in words: `0 to 10 m`. A limit that nobody gets to is none.
    fn limits(&self) -> Option<String> {
        const ENDLESS: f32 = 1e9;
        let (min, max) = match (&self.value, &self.range) {
            (Number::F32(_), Some(range)) => (*range.start(), *range.end()),
            (Number::F32(_), None) => return None,
            (Number::Whole(_, range), _) => (*range.start() as f32, *range.end() as f32),
        };
        let number = |limit: f32| format_number(limit, 0, 3);
        let whole = |limit: f32| with_unit_of(&number(limit), &self.unit);
        match (min > -ENDLESS, max < ENDLESS) {
            (true, true) => Some(format!("{} to {}", number(min), whole(max))),
            (true, false) => Some(format!("At least {}", whole(min))),
            (false, true) => Some(format!("At most {}", whole(max))),
            (false, false) => None,
        }
    }

    /// From 0 to 1, from where to where the number goes in its range: from zero where the range
    /// goes below that, and else from its least. `None` for one that is nowhere in it.
    fn part(&self) -> Option<(f32, f32)> {
        let (value, min, max) = match (&self.value, &self.range) {
            (Number::F32(value), Some(range)) => (**value, *range.start(), *range.end()),
            (Number::Whole(value, range), _) => {
                let from = |at: i128| at.saturating_sub(*range.start()) as f32;
                let least = *range.start() as f32;
                (least + from(value.get()), least, least + from(*range.end()))
            }
            _ => return None,
        };
        let at = |value: f32| ((value - min) / (max - min)).clamp(0.0, 1.0);
        let (zero, part) = (at(min.max(0.0).min(max)), at(value));
        let is_there = !self.mixed && zero.is_finite() && part.is_finite();
        is_there.then(|| (zero.min(part), zero.max(part)))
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
            becomes: self.becomes,
        }
    }

    /// Pointer handling alone for a table cell that owns its text editor and
    /// keyboard navigation. The caller paints and records the cell.
    pub fn scrub_in(mut self, ui: &mut Ui, id: crate::id::Id, rect: Rect) -> DragValueOutput {
        let (hovered, pressed, clicked) = self.pointer(ui, id, rect);
        let response = Response {
            id,
            rect,
            hovered,
            pressed,
            clicked,
            hover_anim: 0.0,
            press_anim: 0.0,
        };
        DragValueOutput {
            response,
            changed: self.changed,
            becomes: None,
        }
    }

    fn pointer(&mut self, ui: &mut Ui, id: crate::id::Id, rect: Rect) -> (bool, bool, bool) {
        let pointer_pos = ui.ctx().input.pointer_pos;
        let pointer_pressed = ui.ctx().input.pointer_pressed;
        let pointer_released = ui.ctx().input.pointer_released;
        let pointer_down = ui.ctx().input.pointer_down;

        let mut live = rect;
        live.max.x -= self.inert_end;
        let hovered = ui.contains_pointer(live);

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

        if scrubbing || hovered {
            ui.ctx_mut().set_cursor_icon(CursorIcon::ResizeEw);
        }
        (hovered, pressed, clicked)
    }

    fn draw(&mut self, ui: &mut Ui) -> Response {
        let style = ui.style();
        let id = ui.alloc_id("drag_value");
        let width = self.width.unwrap_or(64.0);
        let height = self.height.unwrap_or(style.metrics.control_height);
        let (min_dec, max_dec) = self.decimal_range();

        // ── Edit mode: hand the rect to an embedded TextEdit until the
        //    user commits (Enter / click-away) or cancels (Escape).
        if let Some(mut edit) = ui.ctx_mut().memory.data_remove::<EditState>(id) {
            // By now somebody may have clicked something else.
            let takes_focus = edit.just_opened && !ui.ctx().input.pointer_pressed;
            let unit = self.keep_unit && !self.is_unit_elsewhere && !self.unit.is_empty();
            let size = if unit {
                ui.painter().measure_text_family(
                    &self.unit,
                    style.fonts.small,
                    None,
                    FontFamily::Mono,
                )
            } else {
                Vec2::ZERO
            };
            let room = if unit { size.x + 8.0 } else { 0.0 };
            let out = TextEdit::new(&mut edit.text)
                .id(id.with("text"))
                .width(width)
                .height(height)
                .fill(self.fill.unwrap_or(style.palette.input))
                .request_focus(takes_focus)
                .inert_end(self.inert_end + room)
                .show_full(ui);
            if unit {
                let rect = out.response.rect;
                let at = Pos2::new(
                    rect.max.x - self.inert_end - size.x - 6.0,
                    rect.center().y - size.y * 0.5,
                );
                ui.painter().text_family(
                    at,
                    &self.unit,
                    style.fonts.small,
                    style.palette.text_secondary,
                    None,
                    FontFamily::Mono,
                );
            }
            edit.just_opened = false;
            let commit = out.submitted || (!out.focused && !out.cancelled);
            let raw = edit.text.trim();
            let number = raw.trim_end_matches(&*self.unit).trim_start_matches(TIMES);
            let number = number.trim().to_string();
            if !commit && !out.cancelled {
                self.becomes = self.out_of_range(&number);
            }
            if commit && edit.text != edit.opened {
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
        let (hovered, pressed, mut clicked) = match self.enabled {
            true => self.pointer(ui, id, rect),
            false => (false, false, false),
        };
        let (focused, activated) = match self.enabled {
            true => crate::widgets::focus_interact(ui, id, clicked),
            false => (false, false),
        };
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
                // A fast one goes as far as with one pixel of a drag.
                let step = match self.whole {
                    false if self.speed.abs() > 1.0 => self.speed.abs(),
                    _ => self.step(),
                };
                self.scrub(way * step);
            }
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
        } else {
            let palette = &style.palette;
            let edge = match focused || pressed {
                true => palette.focus_ring,
                false => palette.stroke.lerp(palette.stroke_strong, hover_anim),
            };
            let shape = RectShape::fill(
                rect,
                style.rounding.widget,
                self.fill.unwrap_or(palette.input),
            );
            let shape = shape.with_stroke(style.metrics.border, edge);
            ui.ctx_mut().paint.push(PaintCmd::Rrect(shape));
        }
        self.paint_range(ui, rect, hover_anim);
        let number = self.shown(min_dec, max_dec);
        let digits = self.shown_decimals.filter(|_| !self.mixed);
        let is_whole = match digits {
            Some(digits) => {
                let painted = self.text(digits, digits);
                let is_same = painted.parse::<f32>().ok() == number.parse::<f32>().ok();
                self.paint_value(ui, rect, &painted, [digits, digits]) && is_same
            }
            None => self.paint_value(ui, rect, &number, [min_dec, max_dec]),
        };
        let with_unit = |has_unit: bool| match has_unit && !self.mixed {
            true => with_unit_of(&number, &self.unit),
            false => number.clone(),
        };
        // What the row of the field says of it comes first: that has the limits, too.
        let limits = (self.limits()).filter(|_| !is_whole || !ui.ctx().wants_tooltip());
        let tip = match (is_whole, limits) {
            (true, None) => String::new(),
            (true, Some(limits)) => limits,
            (false, None) => with_unit(true),
            (false, Some(limits)) => format!("{}\n{limits}", with_unit(true)),
        };
        if !tip.is_empty() && hovered && !pressed {
            super::show_tooltip_for(ui, rect, &tip);
        }
        let text = with_unit(!self.is_unit_elsewhere);
        if let Some(node) = ui.record(id, crate::ui_tree::WidgetKind::DragValue, "", rect) {
            node.value = Some(text);
            node.enabled = self.enabled;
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

    /// The line of [`range_line`](Self::range_line). `lit`: from 0 to 1, how much the pointer
    /// is at the field.
    fn paint_range(&self, ui: &mut Ui, rect: Rect, lit: f32) {
        let Some((from, to)) = self.part().filter(|_| self.range_line) else {
            return;
        };
        let style = ui.style();
        let (border, palette) = (style.metrics.border, &style.palette);
        let line = Rect::from_min_max(
            Pos2::new(rect.min.x + border, rect.max.y - border - 2.0),
            Pos2::new(rect.max.x - border, rect.max.y - border),
        );
        // All that it can be, so that one at its least is a slider, too.
        ui.painter().rect_filled(line, 0.0, palette.stroke);
        if to - from >= SHORTEST_RANGE {
            let x = |part: f32| line.min.x + line.width() * part;
            let (from, to) = (Pos2::new(x(from), line.min.y), Pos2::new(x(to), line.max.y));
            let color = palette.text_disabled.lerp(palette.text_secondary, lit);
            ui.painter()
                .rect_filled(Rect::from_min_max(from, to), 0.0, color);
        }
    }

    /// The number at the left, after the letter of its axis, and its unit at the right end.
    /// Where there is no room for all of it, first the unit goes, then decimals, then the text
    /// is a little smaller. The letter always stays: without it X, Y and Z look the same.
    /// Returns whether all of the number and its unit are there.
    fn paint_value(
        &self,
        ui: &mut Ui,
        rect: Rect,
        number: &str,
        [min_dec, max_dec]: [usize; 2],
    ) -> bool {
        let style = ui.style();
        let palette = style.palette;
        let (font, mono) = (style.fonts.body, FontFamily::Mono);
        // All of it is smaller on a canvas that is seen from afar.
        let k = font / 12.0;
        let border = style.metrics.border;
        let mut left = rect.min.x + 6.0 * k;
        let mut end = rect.max.x - self.inert_end - 6.0 * k;
        let width_of = |ui: &mut Ui, text: &str, size: f32| {
            ui.painter().measure_text_family(text, size, None, mono).x
        };
        let at = |ui: &mut Ui, x: f32, size: f32| {
            let line = ui.painter().measure_text_family("0", size, None, mono).y;
            Pos2::new(x, rect.center().y - line * 0.5)
        };
        ui.ctx_mut().paint.push(PaintCmd::PushClip(rect));
        if let Some((name, color)) = &self.axis {
            let strip = Rect::from_min_size(
                Pos2::new(rect.min.x + border, rect.min.y + border),
                Vec2::new(3.0 * k, rect.height() - 2.0 * border),
            );
            let round = style.rounding.widget;
            let rounding = crate::math::Rounding {
                nw: (round.nw - border).max(0.0),
                sw: (round.sw - border).max(0.0),
                ne: 0.0,
                se: 0.0,
            };
            ui.painter().rect_filled(strip, rounding, *color);
            let size = 10.0 * k;
            let at = at(ui, strip.max.x + 3.0 * k, size);
            // A small letter needs more light than a strip to be read as easily.
            let light = color.lerp(Color::WHITE, 0.12);
            ui.painter().text_family(at, name, size, light, None, mono);
            left = at.x + width_of(ui, name, size) + 3.0 * k;
            end += 3.0 * k;
        }
        if let Some(name) = self.name.as_deref().filter(|_| !self.mixed) {
            // The number comes first: the word has what that leaves.
            let gap = 6.0 * k;
            let unit_w = match &*self.unit {
                "" => 0.0,
                _ if self.is_unit_elsewhere => 0.0,
                TIMES => width_of(ui, TIMES, font) + 2.0 * k,
                unit => width_of(ui, unit, style.fonts.small) + 3.0 * k,
            };
            let room = end - left - width_of(ui, number, font) - unit_w - gap;
            if room >= 16.0 * k {
                let (cut, face) = (crate::text::Elide::End, FontFamily::Ui);
                let mut painter = ui.painter();
                let shown = painter.elide_family(name, font, room, cut, face);
                let size = painter.measure_text_family(&shown, font, None, face);
                let at = Pos2::new(left, rect.center().y - size.y * 0.5);
                let color = palette.text_secondary;
                painter.text_family(at, &shown, font, color, None, face);
                left += size.x + gap;
            }
        }
        let unit = match self.is_unit_elsewhere {
            true => "",
            false if self.unit == TIMES && !self.mixed => {
                let color = palette.text_secondary;
                let at = at(ui, left, font);
                ui.painter().text_family(at, TIMES, font, color, None, mono);
                left += width_of(ui, TIMES, font);
                ""
            }
            false => &*self.unit,
        };
        let small = style.fonts.small;
        let unit_w = match unit {
            "" => 0.0,
            unit => width_of(ui, unit, small) + 3.0 * k,
        };

        if self.mixed {
            // It is a word, and not a number. As strong as one: the letters of a number are wider.
            let font_of = FontFamily::Medium;
            let word = ui.painter().measure_text_family(MIXED, font, None, font_of);
            // The dash is whole where the word would be cut.
            let text = match self.mixed_dash || word.x > end - left {
                true => "\u{2014}",
                false => MIXED,
            };
            let at = Pos2::new(left, rect.center().y - word.y * 0.5);
            let color = palette.text_secondary;
            ui.painter()
                .text_family(at, text, font, color, None, font_of);
            ui.ctx_mut().paint.push(PaintCmd::PopClip);
            // What there is to say of it is for its row to say.
            return true;
        }

        // The texts there can be, the best first.
        let plain = number;
        let number = &*in_groups(number);
        let mut texts = vec![number.to_string()];
        match &self.value {
            Number::F32(value) => {
                let least = if value.abs() < 10.0 { 1 } else { 0 };
                let shorter = (least..max_dec).rev();
                let shorter = shorter.map(|most| in_groups(&self.text(min_dec.min(most), most)));
                // Something small is not shown as nothing.
                let is_zero = |text: &String| !text.contains(|c| matches!(c, '1'..='9'));
                let is_none = is_zero(&texts[0]);
                texts.extend(shorter.filter(|text| is_none || !is_zero(text)));
            }
            Number::Whole(..) => {}
        }
        // Before a digit is cut the commas go.
        texts.push(plain.to_string());
        let room = end - left;
        let shown = match width_of(ui, number, font) + unit_w <= room {
            true => Some((number.to_string(), font, unit_w)),
            false => {
                let sizes = [font, font - k];
                let mut all = sizes
                    .iter()
                    .flat_map(|size| texts.iter().map(move |text| (text, *size)));
                let found = all.find(|(text, size)| width_of(ui, text, *size) <= room);
                found.map(|(text, size)| (text.clone(), size, 0.0))
            }
        };
        let (shown, size, unit_w) = shown.unwrap_or_else(|| {
            // Cut without a sign, it would say something that is not true.
            let size = font - k;
            let mut painter = ui.painter();
            let cut = painter.elide_family(number, size, room, crate::text::Elide::End, mono);
            (cut, size, 0.0)
        });

        if unit_w > 0.0 {
            let at = at(ui, end - unit_w + 3.0 * k, small);
            let color = palette.text_secondary;
            ui.painter().text_family(at, unit, small, color, None, mono);
        }
        let at = at(ui, left, size);
        let color = match self.enabled {
            true if self.quiet => palette.text_secondary,
            true => palette.text,
            false => palette.text_disabled,
        };
        ui.painter()
            .text_family(at, &shown, size, color, None, mono);
        ui.ctx_mut().paint.push(PaintCmd::PopClip);
        shown == number && (unit_w > 0.0 || unit.is_empty())
    }
}

/// How many digits after the point a number with this unit has, at least and at most: one
/// quantity looks the same in a field, on a ruler and where it is only read. `None` for a unit
/// without a rule, and for none.
pub fn decimals_of(unit: &str) -> Option<(usize, usize)> {
    Some(match unit {
        "m" | "m/s" | "m/s\u{b2}" | "\u{b0}" | "\u{b0}/s" | "\u{d7}" => (1, 3),
        "s" => (3, 3),
        "ms" => (2, 2),
        "px" => (0, 1),
        _ => return None,
    })
}

/// A number with its unit, as a field shows them: `1.5 m`, `0.250 s`. For a ruler, a playhead,
/// a tooltip or a [`ReadSlot`](super::ReadSlot).
pub fn quantity(number: f32, unit: &str) -> String {
    let (least, most) = decimals_of(unit).unwrap_or((0, 3));
    with_unit_of(&format_number(number, least, most), unit)
}

/// The sign for "times", which stands before its number.
const TIMES: &str = "\u{d7}";

/// A number with its unit, as [`quantity`] has them, for one that is a text already.
pub fn with_unit_of(number: &str, unit: &str) -> String {
    match unit {
        TIMES => format!("{TIMES}{number}"),
        unit => format!("{number}{}", unit_suffix(unit)),
    }
}

/// What stands after a number that has this unit.
pub fn unit_suffix(unit: &str) -> String {
    match unit {
        "" | "\u{b0}" | "%" => unit.into(),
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

/// A large number in groups of three, with a comma between them: `147,336`.
pub fn group_digits(number: u64) -> String {
    let digits = number.to_string();
    let mut grouped = String::with_capacity(digits.len() * 2);
    for (at, digit) in digits.char_indices() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

/// The text of a number with a comma between each three digits before the point: `-1,000.5`.
/// What is no number stays as it is.
pub fn in_groups(number: &str) -> String {
    let (sign, digits) = match number.strip_prefix('-') {
        Some(digits) => ("-", digits),
        None => ("", number),
    };
    let end = digits.find('.').unwrap_or(digits.len());
    let (whole, rest) = digits.split_at(end);
    match whole.parse() {
        Ok(whole) if whole >= 1000 => format!("{sign}{}{rest}", group_digits(whole)),
        _ => number.into(),
    }
}

/// An hour of the day as a time: `9.5` is `09:30`.
pub fn clock_text(hour: f32) -> String {
    if !hour.is_finite() {
        return hour.to_string();
    }
    let minutes = (hour.max(0.0) * 60.0).round() as u32;
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// The other way: `9:30` is `9.5`. `None` for what is no time.
fn hour_of(typed: &str) -> Option<f32> {
    let (hours, minutes) = typed.split_once(':')?;
    let (hours, minutes): (u32, u32) = (hours.trim().parse().ok()?, minutes.trim().parse().ok()?);
    (minutes < 60).then(|| hours as f32 + minutes as f32 / 60.0)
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
    use super::{
        DragValue, clock_text, format_number, group_digits, hour_of, in_groups, quantity,
        whole_number,
    };

    #[test]
    fn the_line_of_a_range_begins_at_zero() {
        let part = |mut value: f32, range: std::ops::RangeInclusive<f32>| {
            DragValue::new(&mut value).range(range).part()
        };
        assert_eq!(part(0.25, 0.0..=1.0), Some((0.0, 0.25)));
        assert_eq!(part(0.0, -90.0..=90.0), Some((0.5, 0.5)));
        assert_eq!(part(45.0, -90.0..=90.0), Some((0.5, 0.75)));
        assert_eq!(part(-90.0, -90.0..=90.0), Some((0.0, 0.5)));
        assert_eq!(part(3.0, 2.0..=4.0), Some((0.0, 0.5)));
        assert_eq!(DragValue::int(&mut 5, 0..=10).part(), Some((0.0, 0.5)));
        assert_eq!(DragValue::int(&mut 0, -5..=5).part(), Some((0.5, 0.5)));
    }

    #[test]
    fn a_thousand_has_a_comma_and_can_be_typed_with_it() {
        for (plain, shown) in [
            ("999.5", "999.5"),
            ("1000.0", "1,000.0"),
            ("-25000", "-25,000"),
            ("NaN", "NaN"),
            ("09:30", "09:30"),
        ] {
            assert_eq!(in_groups(plain), shown);
        }
        let typed = |text: &str| {
            let mut value = 7.0;
            DragValue::new(&mut value).read(text);
            value
        };
        assert_eq!(typed("1,000.5"), 1000.5);
        // No group: what somebody means by it is not clear.
        assert_eq!(typed("1,5"), 7.0);
    }

    #[test]
    fn an_hour_is_a_time() {
        assert_eq!(clock_text(9.0), "09:00");
        assert_eq!(clock_text(23.999), "24:00");
        assert_eq!(hour_of("9:30"), Some(9.5));
        assert_eq!(hour_of("9:75"), None);
        let mut hour = 9.0;
        let mut field = DragValue::new(&mut hour).range(0.0..=24.0).clock();
        assert_eq!(field.text(1, 3), "09:00");
        field.read("18:15");
        field.scrub(0.5);
        assert_eq!(hour, 18.75);
        DragValue::new(&mut hour).clock().read("6.5");
        assert_eq!(hour, 6.5);
    }

    #[test]
    fn a_number_that_is_typed_out_of_the_range_says_what_it_becomes() {
        let whole = |typed: &str| DragValue::int(&mut 100, 10..=1000).out_of_range(typed);
        assert_eq!(whole("1009").as_deref(), Some("1000"));
        assert_eq!(whole("05").as_deref(), Some("10"));
        assert_eq!(whole("-5").as_deref(), Some("10"));
        for fine in ["10", "1000", "", "no", "5"] {
            assert_eq!(whole(fine), None, "{fine}");
        }
        let part = |typed: &str| {
            let mut value = 1.0;
            let field = DragValue::new(&mut value).range(0.5..=8.0);
            field.unit("ms").out_of_range(typed)
        };
        assert_eq!(part("9.5").as_deref(), Some("8"));
        assert_eq!(part("0.1").as_deref(), Some("0.5"));
        // Of `0.7`.
        assert_eq!(part("0"), None);
        assert_eq!(part("7.25"), None);
        assert_eq!(DragValue::new(&mut 1.0).out_of_range("1e9"), None);
    }

    #[test]
    fn a_range_is_said_and_a_limit_that_nobody_gets_to_is_not() {
        let limits = |range: std::ops::RangeInclusive<f32>, unit: &str| {
            DragValue::new(&mut 1.0).range(range).unit(unit).limits()
        };
        assert_eq!(limits(0.0..=10.0, "").as_deref(), Some("0 to 10"));
        assert_eq!(limits(0.01..=8.0, "m").as_deref(), Some("0.01 to 8 m"));
        assert_eq!(limits(0.0..=f32::MAX, "m").as_deref(), Some("At least 0 m"));
        assert_eq!(limits(f32::MIN..=f32::MAX, "m"), None);
        assert_eq!(DragValue::new(&mut 1.0).limits(), None);
        let whole = DragValue::int(&mut 5, 1..=i32::MAX).limits();
        assert_eq!(whole.as_deref(), Some("At least 1"));
    }

    #[test]
    fn a_quantity_looks_the_same_everywhere() {
        for (number, unit, text) in [
            (100.0, "%", "100%"),
            (0.0, "m", "0.0 m"),
            (-6.0, "m", "-6.0 m"),
            (0.075, "m", "0.075 m"),
            (45.0, "\u{b0}", "45.0\u{b0}"),
            (0.25, "s", "0.250 s"),
            (4.0, "ms", "4.00 ms"),
            (12.0, "wires", "12 wires"),
            (0.5, "", "0.5"),
        ] {
            assert_eq!(quantity(number, unit), text);
        }
    }

    #[test]
    fn a_large_number_has_groups_of_three() {
        for (number, text) in [
            (0, "0"),
            (999, "999"),
            (1000, "1,000"),
            (147_336, "147,336"),
            (1_000_000, "1,000,000"),
        ] {
            assert_eq!(group_digits(number), text);
        }
    }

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
