//! Seconds from left to right: the ruler, the line of now and the part that is seen, for sounds
//! and clips.

use crusty_gui::context::{CursorIcon, Ui};
use crusty_gui::id::Id;
use crusty_gui::input::Modifiers;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::text::FontFamily;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, ChevronDirection, Tooltip};

use crate::engine::editor::value_chip::{moment, ValueChip};

/// Of the ruler: the time of the playhead above, the numbers of the steps below it.
pub(super) const RULER_H: f32 = 40.0;
/// Of its upper part, for the chip of the playhead: that covers no number.
const CHIP_H: f32 = 20.0;
/// Each frame has a short line in the ruler from this many points between two on.
const LEAST_FRAME: f32 = 8.0;
/// From the edges of the ruler to the time of the playhead.
const TAG_SIDE: f32 = 4.0;
/// Room at both sides, so that the first and the last moment can be taken by the pointer.
const SIDE: f32 = 12.0;
/// Between two numbers of the ruler.
const LEAST_STEP: f32 = 72.0;
/// The least that can be seen at once, in seconds.
const LEAST_SEEN: f32 = 0.05;
/// Of the bar that moves what is seen.
pub(super) const BAR_H: f32 = 12.0;

/// The part of the time that is seen. All of it at first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    /// The second at the left edge.
    from: f32,
    /// How many times larger than all of it.
    zoom: f32,
}

impl Default for Seen {
    fn default() -> Self {
        Self {
            from: 0.0,
            zoom: 1.0,
        }
    }
}

impl Seen {
    fn is_all(&self) -> bool {
        self.zoom <= 1.0
    }

    fn seconds(&self, length: f32) -> f32 {
        length / self.zoom
    }

    /// Never before the start or after the end.
    fn start_at(&mut self, from: f32, length: f32) {
        self.from = from.clamp(0.0, (length - self.seconds(length)).max(0.0));
    }

    /// Larger or smaller around `time`, which stays where it is.
    fn zoom_at(&mut self, time: f32, times: f32, length: f32) {
        let before = self.zoom;
        self.zoom = (before * times).clamp(1.0, (length / LEAST_SEEN).max(1.0));
        let from = time - (time - self.from) * before / self.zoom;
        self.start_at(from, length);
    }

    /// With `time` in the middle, as near as the start and the end allow.
    fn center_on(&mut self, time: f32, length: f32) {
        self.start_at(time - self.seconds(length) * 0.5, length);
    }

    /// Goes on with what plays, a page at a time.
    pub fn follow(&mut self, now: f32, length: f32) {
        let seconds = self.seconds(length);
        if now < self.from || now > self.from + seconds {
            self.start_at(now, length);
        }
    }
}

/// Where the playhead is of what is seen.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Side {
    Before,
    Inside,
    After,
}

impl Side {
    /// From the chip at the edge to the playhead.
    fn arrow(self) -> Option<ChevronDirection> {
        match self {
            Self::Before => Some(ChevronDirection::Left),
            Self::Inside => None,
            Self::After => Some(ChevronDirection::Right),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Timeline {
    /// All of it, with the ruler at the top.
    pub rect: Rect,
    /// In seconds.
    pub length: f32,
    pub seen: Seen,
    /// How long a frame is, for what the arrow keys step through by frames. A sound has
    /// none.
    pub frame: Option<f32>,
}

impl Timeline {
    fn width(&self) -> f32 {
        (self.rect.width() - 2.0 * SIDE).max(1.0)
    }

    pub fn x_of(&self, time: f32) -> f32 {
        let share = match self.length > 0.0 {
            true => (time - self.seen.from) / self.seen.seconds(self.length),
            false => 0.0,
        };
        self.rect.min.x + SIDE + share * self.width()
    }

    /// Never before the start or after the end.
    pub fn time_at(&self, x: f32) -> f32 {
        let time = self.seen.from + self.seconds(x - self.rect.min.x - SIDE);
        time.clamp(0.0, self.length)
    }

    /// How many seconds a point is.
    pub fn seconds(&self, points: f32) -> f32 {
        points / self.width() * self.seen.seconds(self.length)
    }

    pub fn ruler(&self) -> Rect {
        let max = Pos2::new(self.rect.max.x, self.rect.min.y + RULER_H);
        Rect::from_min_max(self.rect.min, max)
    }

    pub fn below_ruler(&self) -> Rect {
        let min = Pos2::new(self.rect.min.x, self.rect.min.y + RULER_H);
        Rect::from_min_max(min, self.rect.max)
    }

    /// Between two numbers of the ruler: 1, 2 or 5 of tens, tenths and so on.
    fn step(&self) -> f32 {
        let least = self.seconds(LEAST_STEP).max(1e-4);
        let ten = 10.0_f32.powf(least.log10().floor());
        let steps = [1.0, 2.0, 5.0, 10.0].map(|times| times * ten);
        steps
            .into_iter()
            .find(|step| *step >= least)
            .unwrap_or(10.0 * ten)
    }

    /// How long a frame is, where the ruler has room for a line at each of them.
    fn frame_lines(&self) -> Option<f32> {
        let frame = self.frame.filter(|frame| *frame > 0.0)?;
        (frame >= self.seconds(LEAST_FRAME)).then_some(frame)
    }

    /// A small zoom at the start should not hide a stopped playhead just past the edge.
    fn zoom_anchor(&self, x: f32, now: f32, factor: f32) -> f32 {
        if now == 0.0 && self.seen.from == 0.0 && self.seen.zoom * factor <= 1.05 {
            0.0
        } else {
            self.time_at(x)
        }
    }

    fn side_of(&self, now: f32) -> Side {
        let (x, ruler) = (self.x_of(now), self.ruler());
        match (x < ruler.min.x, x > ruler.max.x) {
            (true, _) => Side::Before,
            (_, true) => Side::After,
            _ => Side::Inside,
        }
    }

    /// Where the time of the playhead is in the ruler, and its chip. It is at the edge if the
    /// playhead is out of sight there.
    fn tag(&self, ui: &mut Ui, now: f32, is_hovered: bool) -> (Rect, ValueChip) {
        let ruler = self.ruler();
        let side = self.side_of(now);
        let chip = match side.arrow() {
            None => ValueChip::new(moment(now)),
            Some(to) => ValueChip::new(format!("Show {}", moment(now))).arrow(to, is_hovered),
        };
        let width = chip.size(ui).x;
        let least = match side {
            Side::Inside => ruler.min.y + 1.0,
            // It is a button then, as high as there is room.
            _ => ruler.min.y,
        };
        let least_left = ruler.min.x + TAG_SIDE;
        let most = (ruler.max.x - TAG_SIDE - width).max(least_left);
        let left = (self.x_of(now) - width * 0.5).clamp(least_left, most);
        let bottom = match side {
            Side::Inside => ruler.min.y + CHIP_H - 1.0,
            _ => ruler.min.y + CHIP_H,
        };
        let (min, max) = (Pos2::new(left, least), Pos2::new(left + width, bottom));
        (Rect::from_min_max(min, max), chip)
    }

    /// On `ground`, which is that of what is below it, as in a curve. `now` has its time in a
    /// chip above the numbers, and its line goes down behind them: none is covered.
    pub fn paint_ruler(&self, ui: &mut Ui, now: f32, ground: Color) {
        let style = ui.style();
        let (ruler, below) = (self.ruler(), self.below_ruler());
        if self.length <= 0.0 {
            return;
        }
        let step = self.step();
        let font = style.fonts.small;
        let line = style.palette.stroke;
        let last = self.time_at(ruler.max.x);
        let first = self.time_at(ruler.min.x);
        if let Some(frame) = self.frame_lines() {
            let from = (first / frame - 1e-3).ceil() as usize;
            for at in from..=(last / frame + 1e-3) as usize {
                let x = self.x_of(at as f32 * frame);
                let (top, bottom) = (Pos2::new(x, ruler.max.y - 4.0), Pos2::new(x, ruler.max.y));
                ui.painter()
                    .line_segment(top, bottom, 1.0, style.palette.stroke_strong);
            }
        }
        if self.side_of(now) == Side::Inside {
            let (tag, _) = self.tag(ui, now, false);
            ui.painter().rect_filled(
                self.stem(now, tag.max.y, ruler.max.y),
                0.0,
                style.palette.text,
            );
        }
        let numbers = ruler.max.y - (RULER_H - CHIP_H) * 0.5;
        let first = (first / step - 1e-3).ceil() as usize;
        for at in first..=(last / step + 1e-3) as usize {
            let time = at as f32 * step;
            let x = self.x_of(time);
            let (top, bottom) = (Pos2::new(x, ruler.max.y - 6.0), Pos2::new(x, below.max.y));
            ui.painter().line_segment(top, bottom, 1.0, line);
            let text = step_in_words(time, step);
            let color = style.palette.text_secondary;
            let mut painter = ui.painter();
            let size = painter.measure_text_family(&text, font, None, FontFamily::Mono);
            let (left, right) = (x + 4.0, x + 4.0 + size.x);
            // The last one stays inside.
            if right <= ruler.max.x {
                let at = Pos2::new(left, numbers - size.y * 0.5);
                let behind = Rect::from_min_size(at, size).expand(2.0);
                painter.rect_filled(behind, 0.0, ground);
                painter.text_family(at, &text, font, color, None, FontFamily::Mono);
            }
        }
    }

    /// The line of the playhead from `top` to `bottom`. At the left of its place: the line of
    /// a marker at the same time is at the right.
    fn stem(&self, now: f32, top: f32, bottom: f32) -> Rect {
        let x = self.x_of(now).round();
        Rect::from_min_max(Pos2::new(x - 1.0, top), Pos2::new(x, bottom))
    }

    /// Where the time starts and ends.
    pub fn paint_bounds(&self, ui: &mut Ui) {
        let below = self.below_ruler();
        let color = ui.style().palette.text_secondary;
        for x in [self.x_of(0.0), self.x_of(self.length)] {
            if x >= below.min.x && x <= below.max.x {
                let (top, bottom) = (Pos2::new(x, below.min.y), Pos2::new(x, below.max.y));
                ui.painter().line_segment(top, bottom, 1.0, color);
            }
        }
    }

    /// The playhead with its time. It is near white: yellow is for what is selected. If it is
    /// out of sight its tag is a button at that edge, which brings it back.
    pub fn playhead(&self, ui: &mut Ui, id: Id, now: f32, seen: &mut Seen) {
        let (tag, chip) = self.tag(ui, now, false);
        if self.side_of(now) == Side::Inside {
            let color = ui.style().palette.text;
            let (x, ruler) = (self.x_of(now).round(), self.ruler());
            let mut painter = ui.painter();
            // In the ruler it is drawn with that, behind the numbers.
            let line = self.stem(now, ruler.max.y, self.rect.max.y);
            painter.rect_filled(line, 0.0, color);
            painter.triangle(
                Pos2::new(x - 4.5, tag.max.y),
                Pos2::new(x + 3.5, tag.max.y),
                Pos2::new(x - 0.5, tag.max.y + 5.0),
                color,
            );
            chip.paint(ui, tag);
            return;
        }
        ui.name_next("to playhead");
        let (response, focused) = ui.interact_tab_stop(id, tag);
        ui.record(id, WidgetKind::Button, "Show Playhead", tag);
        if response.hovered {
            ui.ctx_mut().set_cursor_icon(CursorIcon::Pointer);
        }
        self.tag(ui, now, response.hovered).1.paint(ui, tag);
        let style = ui.style();
        let x = if self.side_of(now) == Side::Before {
            tag.min.x + 10.0
        } else {
            tag.max.x - 10.0
        };
        let y = tag.max.y;
        ui.painter().triangle(
            Pos2::new(x - 4.0, y),
            Pos2::new(x + 4.0, y),
            Pos2::new(x, y + 6.0),
            style.palette.text,
        );
        if focused {
            ui.painter().focus_ring(tag, style.rounding.small, &style);
            Tooltip::new("Show Playhead").show_focused(ui, tag);
        } else {
            show_tooltip_for(ui, tag, "Show Playhead");
        }
        if response.clicked {
            seen.center_on(now, self.length);
        }
    }

    /// Goes where the pointer is held down in `rect`. Returns the time there. A press on the
    /// bar or on the button to the playhead at `now` is theirs. The wheel changes
    /// how much is seen, and with Shift which part.
    pub fn scrub(&self, ui: &mut Ui, id: Id, rect: Rect, now: f32, seen: &mut Seen) -> Option<f32> {
        ui.name_next("time");
        let response = ui.interact(id, rect);
        ui.record(id, WidgetKind::Slider, "time", rect);
        if response.hovered {
            ui.ctx_mut().set_cursor_icon(CursorIcon::ResizeEw);
        }
        let is_over = ui.contains_pointer(rect);
        let tag = self.tag(ui, now, false).0;
        let input = &ui.ctx().input;
        let (wheel, pointer) = (input.scroll_delta, input.pointer_pos);
        if let Some(at) = pointer.filter(|_| is_over && wheel != Vec2::ZERO) {
            let is_shift = input.modifiers.contains(Modifiers::SHIFT);
            let aside = if is_shift { wheel.y } else { wheel.x };
            if aside != 0.0 {
                seen.start_at(seen.from - self.seconds(aside), self.length);
            } else {
                // As in the curve and graph canvases: a step of the wheel is a tenth or so.
                let factor = (wheel.y * 0.0025).exp();
                seen.zoom_at(self.zoom_anchor(at.x, now, factor), factor, self.length);
            }
        }
        let at = pointer.filter(|_| response.pressed)?;
        // What is above has the pointer only from the next frame on.
        if input.pointer_pressed && self.is_covered(at, now, tag) {
            return None;
        }
        Some(self.time_at(at.x))
    }

    fn is_covered(&self, at: Pos2, now: f32, tag: Rect) -> bool {
        let has_bar = !self.seen.is_all() && self.bar_place().contains(at);
        has_bar || (self.side_of(now) != Side::Inside && tag.contains(at))
    }

    fn bar_place(&self) -> Rect {
        let min = Pos2::new(self.rect.min.x, self.rect.max.y - BAR_H);
        Rect::from_min_max(min, self.rect.max)
    }

    /// The bar at the bottom that moves what is seen, while that is not all.
    pub fn bar(&self, ui: &mut Ui, id: Id, seen: &mut Seen) {
        if self.seen.is_all() || self.length <= 0.0 {
            return;
        }
        let palette = ui.style().palette;
        let track = self.bar_place();
        let share = |time: f32| track.min.x + time / self.length * track.width();
        let end = self.seen.from + self.seen.seconds(self.length);
        let (left, right) = (share(self.seen.from), share(end));
        let thumb = Rect::from_min_max(
            Pos2::new(left, track.min.y + 3.0),
            Pos2::new(right.max(left + 24.0), track.max.y - 3.0),
        );
        ui.name_next("seen");
        let response = ui.interact(id, track);
        ui.record(id, WidgetKind::Slider, "seen", track);
        ui.painter().rect_filled(track, 0.0, palette.window);
        let color = match response.hovered || response.pressed {
            true => palette.text_secondary,
            false => palette.stroke_strong,
        };
        ui.painter().rect_filled(thumb, 3.0, color);
        if let Some(at) = ui.ctx().input.pointer_pos.filter(|_| response.pressed) {
            // The middle goes to the pointer.
            let middle = (at.x - track.min.x) / track.width() * self.length;
            seen.start_at(middle - (end - self.seen.from) * 0.5, self.length);
        }
    }
}

/// A number of the ruler, with as many digits as steps of this length need: `0.2 s`.
fn step_in_words(time: f32, step: f32) -> String {
    let digits = (-step.log10().floor()).max(0.0) as usize;
    format!("{time:.digits$} s")
}

pub(super) fn time_in_words(seconds: f32) -> String {
    moment(seconds.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(length: f32, width: f32) -> Timeline {
        let size = Vec2::new(width + 2.0 * SIDE, 100.0);
        Timeline {
            rect: Rect::from_min_size(Pos2::new(50.0, 0.0), size),
            length,
            seen: Seen::default(),
            frame: None,
        }
    }

    #[test]
    fn frames_have_lines_in_the_ruler_where_they_are_eight_points_apart() {
        let frame = Some(1.0 / 30.0);
        // 1000 points for 4 s: a frame is 8.3 of them.
        let wide = Timeline {
            frame,
            ..of(4.0, 1000.0)
        };
        assert_eq!(wide.frame_lines(), frame);
        let narrow = Timeline {
            frame,
            ..of(4.0, 900.0)
        };
        assert_eq!(narrow.frame_lines(), None);
        // Zoomed in they come back, and a sound has none at any zoom.
        let mut near = narrow;
        near.seen.zoom = 2.0;
        assert_eq!(near.frame_lines(), frame);
        assert_eq!(of(0.1, 800.0).frame_lines(), None);
    }

    #[test]
    fn the_ruler_has_no_digits_that_say_nothing() {
        assert_eq!(step_in_words(0.4, 0.2), "0.4 s");
        assert_eq!(step_in_words(0.05, 0.05), "0.05 s");
        assert_eq!(step_in_words(3.0, 1.0), "3 s");
        assert_eq!(step_in_words(20.0, 10.0), "20 s");
    }

    #[test]
    fn places_and_times_go_both_ways() {
        let line = of(4.0, 800.0);
        assert_eq!(line.x_of(1.0), 262.0);
        assert_eq!(line.time_at(262.0), 1.0);
        assert_eq!(line.time_at(-1e4), 0.0);
        assert_eq!(line.time_at(1e4), 4.0);
        assert_eq!(of(0.0, 800.0).x_of(0.0), 62.0);
    }

    #[test]
    fn a_small_zoom_keeps_the_start_but_a_large_one_follows_the_pointer() {
        let line = of(4.0, 800.0);
        let x = line.x_of(1.0);
        assert_eq!(line.zoom_anchor(x, 0.0, 1.03), 0.0);
        assert_eq!(line.zoom_anchor(x, 0.0, 1.2), 1.0);
        assert_eq!(line.zoom_anchor(x, 1.0, 1.03), 1.0);
    }

    #[test]
    fn the_ruler_has_room_for_its_numbers() {
        assert_eq!(of(4.0, 800.0).step(), 0.5);
        assert_eq!(of(180.0, 800.0).step(), 20.0);
        for length in [0.03, 1.1, 7.0, 95.0, 4000.0] {
            let line = of(length, 640.0);
            assert!(line.x_of(line.step()) - line.x_of(0.0) >= LEAST_STEP - 0.01);
        }
    }

    #[test]
    fn the_wheel_keeps_the_time_under_the_pointer() {
        let mut line = of(4.0, 800.0);
        line.seen.zoom_at(1.0, 4.0, 4.0);
        assert_eq!(line.x_of(1.0), 262.0);
        assert_eq!(line.seen.seconds(4.0), 1.0);
        // Not past the end, and not smaller than all of it.
        line.seen.start_at(9.0, 4.0);
        assert_eq!(line.seen.from, 3.0);
        line.seen.zoom_at(3.5, 0.01, 4.0);
        assert_eq!(line.seen, Seen::default());
    }

    #[test]
    fn a_playhead_out_of_sight_comes_back_to_the_middle() {
        let mut line = of(4.0, 800.0);
        assert_eq!(line.side_of(0.0), Side::Inside);
        line.seen.zoom_at(4.0, 4.0, 4.0);
        assert_eq!(line.side_of(1.0), Side::Before);
        line.seen.center_on(1.0, 4.0);
        assert_eq!((line.seen.from, line.side_of(1.0)), (0.5, Side::Inside));
        assert_eq!(line.side_of(3.0), Side::After);
        // The start is as far as it goes.
        line.seen.center_on(0.1, 4.0);
        assert_eq!(line.seen.from, 0.0);
    }

    #[test]
    fn a_press_on_the_bar_or_the_button_does_not_move_the_playhead() {
        let mut line = of(4.0, 800.0);
        let tag = Rect::from_min_size(line.rect.min, Vec2::new(60.0, 20.0));
        let on_bar = Pos2::new(400.0, line.rect.max.y - 2.0);
        assert!(!line.is_covered(tag.center(), 1.0, tag) && !line.is_covered(on_bar, 1.0, tag));
        line.seen.zoom_at(4.0, 4.0, 4.0);
        assert!(line.is_covered(tag.center(), 1.0, tag) && line.is_covered(on_bar, 1.0, tag));
        // In sight it is only a mark.
        assert!(!line.is_covered(tag.center(), 3.5, tag));
    }

    #[test]
    fn what_plays_stays_in_sight() {
        let mut seen = Seen::default();
        seen.zoom_at(0.0, 4.0, 4.0);
        seen.follow(0.9, 4.0);
        assert_eq!(seen.from, 0.0);
        seen.follow(1.1, 4.0);
        assert_eq!(seen.from, 1.1);
        // Again from the start.
        seen.follow(0.0, 4.0);
        assert_eq!(seen.from, 0.0);
    }

    #[test]
    fn long_times_are_in_seconds_like_the_field() {
        assert_eq!(time_in_words(1.254), "1.254 s");
        assert_eq!(time_in_words(125.5), "125.500 s");
        assert_eq!(time_in_words(59.9999), "60.000 s");
    }
}
