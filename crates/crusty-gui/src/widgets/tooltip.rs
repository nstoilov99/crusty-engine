use std::hash::{Hash, Hasher};
use std::time::Duration;

use crate::context::Ui;
use crate::layer::Order;
use crate::math::{Pos2, Rect, Vec2};
use crate::paint::{PaintCmd, RectShape};
use crate::text::{Elide, FontFamily};

/// The widest it gets. A longer text goes on in the next line.
const MOST_W: f32 = 320.0;
const PAD: Vec2 = Vec2::new(10.0, 8.0);
/// Between two parts of it.
const LINE_GAP: f32 = 3.0;
/// The least room between it and the edge of the screen.
const MARGIN: f32 = 4.0;
/// Under something as narrow as this it is in the middle, and else at the pointer.
const NARROW: f32 = 160.0;
/// Something higher than this is no control but a view: it is at the pointer there.
const TALL: f32 = 160.0;
/// From the pointer to the edge of the panel beside which it is. Further away nobody sees it.
const REACH: f32 = 480.0;
/// Something in a panel that is higher than this is no row but a tile, with others around it.
const ROW_H: f32 = 48.0;

/// Between the name of a thing and its key.
const KEY_GAP: f32 = 10.0;

/// Hover delay before a tooltip appears.
const DELAY: f64 = 0.4;
/// Between an item and the tooltip [under](Tooltip::under) it.
const UNDER_GAP: f32 = 6.0;
/// Between a panel or a menu and a tooltip beside it.
const BESIDE_GAP: f32 = 8.0;

/// Structured tooltip: title, optional secondary meta line ("Mesh · 75.2 KB")
/// and optional mono path line. The first line of the title is the name of the thing and its
/// key, and what comes after it is quieter. Single instance app-wide — when several
/// hovered widgets request one in the same frame, the last request (the
/// topmost widget) wins; it appears after the pointer rests 400 ms on the
/// same anchor. It is under the thing, not at the pointer. Of anything in a menu, a
/// [`ScrollArea`](super::ScrollArea) or a [`FormRow`](super::FormRow) it is beside that, by
/// itself: the rows below are what one goes to next.
pub struct Tooltip {
    title: String,
    meta: Option<String>,
    path: Option<String>,
    under: Option<Rect>,
    above: Option<f32>,
    beside: Option<Rect>,
    right_of: Option<Rect>,
}

impl Tooltip {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            meta: None,
            path: None,
            under: None,
            above: None,
            beside: None,
            right_of: None,
        }
    }

    /// Above all of `view`, which has other things like this one that are not to be covered.
    pub fn above(mut self, view: Rect) -> Self {
        self.above = Some(view.min.y);
        self
    }

    /// At the right of `item`, at its height: in a bar, for what goes on with the words
    /// that stand there, where all that is above and below the bar is read meanwhile.
    pub fn right_of(mut self, item: Rect) -> Self {
        self.right_of = Some(item);
        self
    }

    /// Left or right of `panel`, as of a row in it: for a line that is above its rows.
    pub fn beside(mut self, panel: Rect) -> Self {
        self.beside = Some(panel);
        self
    }

    pub fn meta(mut self, meta: impl Into<String>) -> Self {
        self.meta = Some(meta.into());
        self
    }

    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into()).filter(|path| !path.is_empty());
        self
    }

    /// In the middle under `item`, not at the pointer: the name of a small
    /// icon stands at the icon then, wherever in it the pointer is.
    pub fn under(mut self, item: Rect) -> Self {
        self.under = Some(item);
        self
    }

    /// Request this tooltip while the pointer hovers `rect`.
    pub fn show_for(self, ui: &mut Ui, rect: Rect) {
        if !ui.contains_pointer(rect) || ui.ctx().input.pointer_down {
            return;
        }
        let Some(pointer) = ui.ctx().input.pointer_pos else {
            return;
        };
        let anchor = anchor_hash(rect);
        ui.ctx_mut().tooltip.pending = Some(anchor);

        let committed = ui.ctx().tooltip.committed;
        let elapsed = ui.ctx().time() - ui.ctx().tooltip.hover_start;
        if committed != Some(anchor) {
            // Not yet the winner — arbitration lands next frame.
            ui.ctx_mut()
                .request_repaint_after(Duration::from_millis(16));
            return;
        }
        if elapsed < DELAY {
            ui.ctx_mut()
                .request_repaint_after(Duration::from_secs_f64(DELAY - elapsed));
            return;
        }
        if ui.ctx().tooltip.shown_this_frame {
            return;
        }
        ui.ctx_mut().tooltip.shown_this_frame = true;
        self.paint(ui, pointer, Some(rect));
    }

    /// Under `item`, which has the keyboard: who does not use the pointer
    /// reads the name of an icon this way.
    pub fn show_focused(self, ui: &mut Ui, item: Rect) {
        if std::mem::replace(&mut ui.ctx_mut().tooltip.shown_this_frame, true) {
            return;
        }
        self.under(item).paint(ui, item.center(), Some(item));
    }

    /// Without waiting: for what the pointer does right now, not for an
    /// explanation of what is under it.
    pub fn show_now(self, ui: &mut Ui) {
        if let Some(pointer) = ui.ctx().input.pointer_pos {
            ui.ctx_mut().tooltip.shown_this_frame = true;
            self.paint(ui, pointer, None);
        }
    }

    /// `about`: what the pointer rests on.
    fn paint(self, ui: &mut Ui, pointer: Pos2, about: Option<Rect>) {
        let style = ui.style();
        let palette = style.palette;
        let (body, small) = (style.fonts.body, style.fonts.small);
        let most = MOST_W - PAD.x * 2.0;
        let (first, rest) = match self.title.split_once('\n') {
            Some((first, rest)) => (first, Some(rest)),
            None => (&*self.title, None),
        };
        let (first, key) = name_and_key(first);
        let (plain, mono) = (FontFamily::Ui, FontFamily::Mono);
        let key_w = key.map_or(0.0, |key| {
            let size = ui.painter().measure_text_family(key, body, None, mono);
            KEY_GAP + size.x.ceil()
        });
        let name_w = (ui.painter().measure_text(first, body, None).x.ceil()).min(most - key_w);
        // A path has no spaces to break it at, and its end says the most.
        let path = self.path.as_ref().map(|path| {
            let mut painter = ui.painter();
            painter.elide_family(path, small, most, Elide::Start, mono)
        });
        let parts = [
            Some((first, body, plain, palette.text)),
            rest.map(|rest| (rest, body, plain, palette.text_secondary)),
            (self.meta.as_deref()).map(|meta| (meta, small, plain, palette.text_secondary)),
            (path.as_deref()).map(|path| (path, small, mono, palette.text_mono)),
        ];
        let mut parts: Vec<_> = parts.into_iter().flatten().map(|it| (it, 0.0)).collect();
        let mut content = Vec2::new(name_w + key_w, -LINE_GAP);
        for ((text, font, family, _), height) in &mut parts {
            let mut painter = ui.painter();
            let size = painter.measure_text_family(text, *font, Some(most), *family);
            *height = size.y;
            content.x = content.x.max(size.x.ceil());
            content.y += LINE_GAP + size.y;
        }
        let at = self.place(ui, content + PAD * 2.0, pointer, about);
        let tip = Rect::from_min_size(at, content + PAD * 2.0);

        let ground = palette.elevated.with_alpha(palette.popover_alpha);
        let shape = RectShape::fill(tip, style.rounding.small, ground)
            .with_stroke(style.metrics.border, palette.stroke_strong);
        ui.ctx_mut().overlay_paint.push(PaintCmd::Rrect(shape));
        let mut cursor = tip.min + PAD;
        let mut painter = ui.overlay_painter();
        if let Some(key) = key {
            let at = cursor + Vec2::new(name_w + KEY_GAP, 0.0);
            painter.text_family(at, key, body, palette.text_secondary, None, mono);
        }
        for ((text, font, family, color), height) in parts {
            painter.text_family(cursor, text, font, color, Some(most), family);
            cursor.y += height + LINE_GAP;
        }
    }

    /// Where it is, `size` large.
    fn place(&self, ui: &Ui, size: Vec2, pointer: Pos2, about: Option<Rect>) -> Pos2 {
        let screen = ui.ctx().screen_rect().shrink(MARGIN);
        let across = |x: f32| x.round().min(screen.max.x - size.x).max(screen.min.x);
        let down = |y: f32| y.min(screen.max.y - size.y).max(screen.min.y);
        if let Some(item) = self.right_of {
            let y = item.center().y - size.y * 0.5;
            return Pos2::new(across(item.max.x + BESIDE_GAP), down(y.round()));
        }
        if let Some((above, about)) = self.above.zip(about) {
            let x = about.center().x - size.x * 0.5;
            return Pos2::new(across(x), down(above - UNDER_GAP - size.y));
        }
        // The menu or the list that the thing is in, and the panel that it is a row of.
        let of_menu = ui.area().and_then(|id| ui.ctx().memory.area(id));
        let of_menu = of_menu.filter(|area| area.order == Order::Tooltip);
        let of_menu = of_menu.map(|area| Rect::from_min_size(area.pos, area.size));
        if let Some((beside, about)) = of_menu.zip(about) {
            let right = beside.max.x + BESIDE_GAP;
            let left = beside.min.x - BESIDE_GAP - size.x;
            let x = match right + size.x <= screen.max.x {
                true => Some(right),
                false => (left >= screen.min.x).then_some(left),
            };
            if let Some(x) = x {
                return Pos2::new(x, down(about.min.y));
            }
        }
        if let Some((panel, about)) = self.beside.or_else(|| ui.panel_of_rows()).zip(about) {
            return beside_row(screen, panel, about, size, pointer);
        }
        let item = self.under;
        let item = item.or(about.filter(|about| about.height() <= TALL));
        let Some(item) = item else {
            let below = pointer.y + 18.0;
            let y = match below + size.y <= screen.max.y {
                true => below,
                false => pointer.y - 8.0 - size.y,
            };
            return Pos2::new(across(pointer.x + 12.0), y.max(screen.min.y));
        };
        let x = match self.under.is_some() || item.width() <= NARROW {
            true => item.center().x - size.x * 0.5,
            false => (pointer.x - 12.0).min(item.max.x - size.x).max(item.min.x),
        };
        // Over the panel that it is of: it says nothing about the one beside it.
        let own = ui.clip_rect();
        let x = match own.width() >= size.x {
            true => x.min(own.max.x - size.x).max(own.min.x),
            false => x,
        };
        let below = item.max.y + UNDER_GAP;
        let y = match below + size.y <= screen.max.y {
            true => below,
            false => item.min.y - UNDER_GAP - size.y,
        };
        Pos2::new(across(x), y.max(screen.min.y))
    }
}

/// The name of a thing and the key that is written behind it: `Save (Ctrl+S)`. What else can be
/// in brackets, as a count, stays in the name.
fn name_and_key(line: &str) -> (&str, Option<&str>) {
    const NAMED: [&str; 16] = [
        "Space",
        "Enter",
        "Esc",
        "Tab",
        "Del",
        "Delete",
        "Backspace",
        "Home",
        "End",
        "PageUp",
        "PageDown",
        "Insert",
        "Up",
        "Down",
        "Left",
        "Right",
    ];
    let split = line.strip_suffix(')').and_then(|it| it.rsplit_once(" ("));
    let Some((name, key)) = split else {
        return (line, None);
    };
    let last = key.rsplit('+').next().unwrap_or(key);
    let is_f_key = (last.strip_prefix('F')).is_some_and(|nr| nr.parse::<u8>().is_ok());
    let has_modifier = ["Ctrl+", "Shift+", "Alt+"]
        .iter()
        .any(|it| key.starts_with(it));
    let is_letter = last.chars().count() == 1 && !last.starts_with(|it: char| it.is_lowercase());
    let is_digit = !has_modifier && last.starts_with(|it: char| it.is_ascii_digit());
    match NAMED.contains(&last) || is_f_key || has_modifier || (is_letter && !is_digit) {
        true => (name, Some(key)),
        false => (line, None),
    }
}

/// Where a tooltip that is `size` large does not cover the rows after `about`: beside the
/// `panel`, or if that is too far away beside a tile, and above a row.
fn beside_row(screen: Rect, panel: Rect, about: Rect, size: Vec2, pointer: Pos2) -> Pos2 {
    let (left_of, right_of) = (
        |of: Rect| of.min.x - BESIDE_GAP - size.x,
        |of: Rect| of.max.x + BESIDE_GAP,
    );
    let is_near = |x: f32| (pointer.x - x).abs() <= REACH;
    let is_tile = about.height() > ROW_H;
    let places = [
        (left_of(panel), is_near(panel.min.x)),
        (right_of(panel), is_near(panel.max.x)),
        (right_of(about), is_tile),
        (left_of(about), is_tile),
    ];
    let has_room = |x: f32| x >= screen.min.x && x + size.x <= screen.max.x;
    let place = places.iter().find(|(x, is_good)| *is_good && has_room(*x));
    let down = |y: f32| y.min(screen.max.y - size.y).max(screen.min.y);
    if let Some((x, _)) = place {
        return Pos2::new(x.round(), down(about.min.y));
    }
    let x = (pointer.x - 12.0).min(screen.max.x - size.x);
    let above = about.min.y - UNDER_GAP - size.y;
    let y = match above >= screen.min.y {
        true => above,
        false => down(about.max.y + UNDER_GAP),
    };
    Pos2::new(x.max(screen.min.x).round(), y)
}

/// Plain tooltip while the pointer hovers `rect`. After its first line, the name and the key,
/// it is quieter.
pub fn show_tooltip_for(ui: &mut Ui, rect: Rect, text: &str) {
    Tooltip::new(text).show_for(ui, rect);
}

fn anchor_hash(rect: Rect) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    rect.min.x.to_bits().hash(&mut h);
    rect.min.y.to_bits().hash(&mut h);
    rect.max.x.to_bits().hash(&mut h);
    rect.max.y.to_bits().hash(&mut h);
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_told_from_other_brackets() {
        assert_eq!(name_and_key("Save (Ctrl+S)"), ("Save", Some("Ctrl+S")));
        assert_eq!(name_and_key("Play (F5)"), ("Play", Some("F5")));
        assert_eq!(name_and_key("Pause (Space)"), ("Pause", Some("Space")));
        assert_eq!(name_and_key("Move (W)"), ("Move", Some("W")));
        for name in ["Errors (3)", "Multiply (Float)", "Size (m)", "Save"] {
            assert_eq!(name_and_key(name), (name, None));
        }
    }

    #[test]
    fn a_row_and_the_rows_after_it_stay_in_sight() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1600.0, 900.0));
        let size = Vec2::new(200.0, 60.0);
        let place = |panel: (f32, f32), row: Rect| {
            let edge = |x: f32, y: f32| Pos2::new(x, y);
            let panel = Rect::from_min_max(edge(panel.0, 0.0), edge(panel.1, 900.0));
            let at = beside_row(screen, panel, row, size, row.min + Vec2::splat(4.0));
            (at.x, at.y)
        };
        let row = |x: f32| Rect::from_min_size(Pos2::new(x, 300.0), Vec2::new(280.0, 24.0));
        // The Inspector, and the Hierarchy at the other edge of the window.
        assert_eq!(place((1240.0, 1600.0), row(1264.0)), (1032.0, 300.0));
        assert_eq!(place((0.0, 268.0), row(0.0)), (276.0, 300.0));
        // The Console, over all of the width.
        assert_eq!(place((0.0, 1600.0), row(700.0)), (692.0, 234.0));
        let tile = Rect::from_min_size(Pos2::new(700.0, 300.0), Vec2::new(90.0, 120.0));
        assert_eq!(place((0.0, 1600.0), tile), (798.0, 300.0));
    }
}
