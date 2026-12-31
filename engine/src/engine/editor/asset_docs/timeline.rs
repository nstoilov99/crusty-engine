//! Seconds from left to right: the ruler and the line of now, for sounds and clips.

use crusty_gui::context::{CursorIcon, Ui};
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::text::FontFamily;
use crusty_gui::ui_tree::WidgetKind;

pub(super) const RULER_H: f32 = 22.0;
/// Room at both sides, so that the first and the last moment can be taken by the pointer.
const SIDE: f32 = 12.0;
/// Between two numbers of the ruler.
const LEAST_STEP: f32 = 72.0;

#[derive(Debug, Clone, Copy)]
pub(super) struct Timeline {
    /// All of it, with the ruler at the top.
    pub rect: Rect,
    /// In seconds.
    pub length: f32,
}

impl Timeline {
    fn width(&self) -> f32 {
        (self.rect.width() - 2.0 * SIDE).max(1.0)
    }

    pub fn x_of(&self, time: f32) -> f32 {
        let share = match self.length > 0.0 {
            true => time / self.length,
            false => 0.0,
        };
        self.rect.min.x + SIDE + share * self.width()
    }

    /// Never before the start or after the end.
    pub fn time_at(&self, x: f32) -> f32 {
        let share = (x - self.rect.min.x - SIDE) / self.width();
        share.clamp(0.0, 1.0) * self.length
    }

    /// How many seconds a point is.
    pub fn seconds(&self, points: f32) -> f32 {
        points / self.width() * self.length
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

    pub fn paint_ruler(&self, ui: &mut Ui) {
        let style = ui.style();
        let (ruler, below) = (self.ruler(), self.below_ruler());
        ui.painter().rect_filled(ruler, 0.0, style.palette.header);
        if self.length <= 0.0 {
            return;
        }
        let step = self.step();
        let decimals = (-step.log10().floor()).max(0.0) as usize;
        let font = style.fonts.small;
        for at in 0..=(self.length / step + 1e-3) as usize {
            let time = at as f32 * step;
            let x = self.x_of(time);
            let line = style.palette.stroke;
            let (top, bottom) = (Pos2::new(x, ruler.max.y - 5.0), Pos2::new(x, below.max.y));
            ui.painter().line_segment(top, bottom, 1.0, line);
            let text = format!("{time:.decimals$} s");
            let color = style.palette.text_secondary;
            let mut painter = ui.painter();
            let size = painter.measure_text_family(&text, font, None, FontFamily::Mono);
            // The last one stays inside.
            if x + 4.0 + size.x <= ruler.max.x {
                let at = Pos2::new(x + 4.0, ruler.center().y - size.y * 0.5);
                painter.text_family(at, &text, font, color, None, FontFamily::Mono);
            }
        }
    }

    pub fn paint_now(&self, ui: &mut Ui, time: f32) {
        let color = ui.style().palette.accent_active;
        let (x, ruler) = (self.x_of(time), self.ruler());
        let mut painter = ui.painter();
        let (top, bottom) = (Pos2::new(x, ruler.min.y), Pos2::new(x, self.rect.max.y));
        painter.line_segment(top, bottom, 1.0, color);
        let handle = Rect::from_min_size(Pos2::new(x - 4.0, ruler.min.y), Vec2::new(8.0, 9.0));
        painter.rect_filled(handle, 0.0, color);
        let tip = [
            Pos2::new(handle.min.x, handle.max.y),
            Pos2::new(handle.max.x, handle.max.y),
            Pos2::new(x, handle.max.y + 5.0),
        ];
        painter.triangle(tip[0], tip[1], tip[2], color);
    }

    /// Goes where the pointer is held down in `rect`. Returns the time there.
    pub fn scrub(&self, ui: &mut Ui, id: Id, rect: Rect) -> Option<f32> {
        ui.name_next("time");
        let response = ui.interact(id, rect);
        ui.record(id, WidgetKind::Slider, "time", rect);
        if response.hovered {
            ui.ctx_mut().set_cursor_icon(CursorIcon::ResizeEw);
        }
        let at = ui.ctx().input.pointer_pos.filter(|_| response.pressed)?;
        Some(self.time_at(at.x))
    }
}

/// `1.25 s`, or `2:05.25` from a minute on.
pub(super) fn time_in_words(seconds: f32) -> String {
    let hundredths = (seconds.max(0.0) * 100.0).round() as u64;
    let (minutes, rest) = (hundredths / 6000, (hundredths % 6000) as f32 / 100.0);
    match minutes {
        0 => format!("{rest:.2} s"),
        _ => format!("{minutes}:{rest:05.2}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(length: f32, width: f32) -> Timeline {
        let size = Vec2::new(width + 2.0 * SIDE, 100.0);
        Timeline {
            rect: Rect::from_min_size(Pos2::new(50.0, 0.0), size),
            length,
        }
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
    fn the_ruler_has_room_for_its_numbers() {
        assert_eq!(of(4.0, 800.0).step(), 0.5);
        assert_eq!(of(180.0, 800.0).step(), 20.0);
        for length in [0.03, 1.1, 7.0, 95.0, 4000.0] {
            let line = of(length, 640.0);
            assert!(line.x_of(line.step()) - line.x_of(0.0) >= LEAST_STEP - 0.01);
        }
    }

    #[test]
    fn long_times_have_minutes() {
        assert_eq!(time_in_words(1.254), "1.25 s");
        assert_eq!(time_in_words(125.5), "2:05.50");
        assert_eq!(time_in_words(59.999), "1:00.00");
    }
}
