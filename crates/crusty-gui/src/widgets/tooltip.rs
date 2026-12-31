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
/// A panel with less width than this has its rows on top of each other, and room beside it.
const PANEL: f32 = 480.0;

/// Hover delay before a tooltip appears.
const DELAY: f64 = 0.4;
/// Between an item and the tooltip [under](Tooltip::under) it.
const UNDER_GAP: f32 = 6.0;
/// Between a panel and a tooltip that is [`left_of`](Tooltip::left_of) it.
const BESIDE_GAP: f32 = 8.0;

/// Structured tooltip: title, optional secondary meta line ("Mesh · 75.2 KB")
/// and optional mono path line. The first line of the title is the name of the thing and its
/// key, and what comes after it is quieter. Single instance app-wide — when several
/// hovered widgets request one in the same frame, the last request (the
/// topmost widget) wins; it appears after the pointer rests 400 ms on the
/// same anchor. It is under the thing, not at the pointer, and beside the menu or the list
/// if the thing is a row of one: the rows below are what one goes to next.
pub struct Tooltip {
    title: String,
    meta: Option<String>,
    path: Option<String>,
    outside: Option<Rect>,
    under: Option<Rect>,
    left_of: Option<f32>,
}

impl Tooltip {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            meta: None,
            path: None,
            outside: None,
            under: None,
            left_of: None,
        }
    }

    pub fn meta(mut self, meta: impl Into<String>) -> Self {
        self.meta = Some(meta.into());
        self
    }

    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Keep the entire item in sight, even when the pointer is over its title.
    pub fn outside(mut self, item: Rect) -> Self {
        self.outside = Some(item);
        self
    }

    /// In the middle under `item`, not at the pointer: the name of a small
    /// icon stands at the icon then, wherever in it the pointer is.
    pub fn under(mut self, item: Rect) -> Self {
        self.under = Some(item);
        self
    }

    /// Beside the panel that begins at `edge`, level with what it is about: the rows below
    /// that one often belong to it, and stay in sight. Where there is no room it is as ever.
    pub fn left_of(mut self, edge: f32) -> Self {
        self.left_of = Some(edge);
        self
    }

    /// About a row of a form or of a list: in a narrow panel it is at the left of that, and
    /// else under the row.
    pub fn of_row(self, ui: &Ui) -> Self {
        let panel = ui.clip_rect();
        match panel.width() <= PANEL {
            true => self.left_of(panel.min.x),
            false => self,
        }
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
        let (plain, mono) = (FontFamily::Ui, FontFamily::Mono);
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
        let mut content = Vec2::new(0.0, -LINE_GAP);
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
        if let Some((edge, about)) = self.left_of.zip(about) {
            let left = edge - BESIDE_GAP - size.x;
            if left >= screen.min.x {
                return Pos2::new(left, down(about.min.y));
            }
            // Above a tile at the left of its panel are the tools of that panel.
            let right = self.outside.map(|item| item.max.x + BESIDE_GAP);
            if let Some(x) = right.filter(|x| x + size.x <= screen.max.x) {
                return Pos2::new(x, down(about.min.y));
            }
        }
        let item = self.under.or(self.outside);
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
        let below = item.max.y + UNDER_GAP;
        let y = match below + size.y <= screen.max.y {
            true => below,
            false => item.min.y - UNDER_GAP - size.y,
        };
        Pos2::new(across(x), y.max(screen.min.y))
    }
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
