use crate::animation::approach_half_life;
use crate::context::{Direction, Ui, UiOptions};
use crate::id::Id;
use crate::math::{Pos2, Rect, Rounding, Vec2};
use crate::paint::{PaintCmd, RectShape};

/// A scrollable viewport. `max_height` caps the rect we allocate; if the
/// inner content is taller, the user can scroll with the wheel or by
/// dragging the scrollbar.
pub struct ScrollArea {
    max_height: f32,
    auto_shrink: bool,
    stick_to_bottom: bool,
    inset: f32,
    spacing: Option<f32>,
    reveal: Option<(f32, f32)>,
    gutter: Option<bool>,
    row: Option<f32>,
}

impl ScrollArea {
    /// Taken from the width of content that is too tall.
    pub const GUTTER: f32 = 14.0;

    pub fn new(max_height: f32) -> Self {
        Self {
            max_height,
            auto_shrink: true,
            stick_to_bottom: false,
            inset: 8.0,
            spacing: None,
            reveal: None,
            gutter: None,
            row: None,
        }
    }

    /// Override the inner content's item spacing (defaults to the theme's
    /// `spacing.item`). Set to 0 for contiguous rows (tree views, lists).
    pub fn spacing(mut self, v: f32) -> Self {
        self.spacing = Some(v);
        self
    }

    /// Scroll as little as needed to show the content from `top` to `bottom`.
    /// For the frame in which a key moved the selection there; on every frame
    /// it would hold the wheel back.
    pub fn reveal(mut self, top: f32, bottom: f32) -> Self {
        self.reveal = Some((top, bottom));
        self
    }

    /// Horizontal inset of the inner content (default 8). The default keeps
    /// left-edge widget effects (hover glow, stroke) from being clipped by
    /// the viewport; lower it for plain-text content that should sit flush.
    pub fn inset(mut self, v: f32) -> Self {
        self.inset = v;
        self
    }

    /// If true (default), the area shrinks to its content's height when
    /// the content is shorter than `max_height`. Disable for fixed-size
    /// scrolling regions.
    pub fn auto_shrink(mut self, v: bool) -> Self {
        self.auto_shrink = v;
        self
    }

    /// Leaves room for the scrollbar also while there is none, so that what is in it
    /// keeps its width.
    pub fn keep_gutter(self) -> Self {
        self.gutter(true)
    }

    /// For an owner that knows whether the content is too tall. Without it the last frame
    /// decides, and what depends on the width moves a frame later.
    pub fn gutter(mut self, is_kept: bool) -> Self {
        self.gutter = Some(is_kept);
        self
    }

    /// For rows that are all this high: the view stops where one begins, so that none is
    /// cut at the top, and the wheel goes by three of them.
    pub fn rows(mut self, height: f32) -> Self {
        self.row = Some(height);
        self
    }

    /// Keep the view pinned to the bottom while it *is* at the bottom
    /// (e.g. a log view following new lines). Scrolling up unpins; scrolling
    /// back to the bottom re-pins.
    pub fn stick_to_bottom(mut self, v: bool) -> Self {
        self.stick_to_bottom = v;
        self
    }

    pub fn show<R>(self, ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
        let style = ui.style();
        let id = ui.alloc_id("scroll_area");
        let width = ui.available().width();

        // Snapshot last-frame content height + scroll offset.
        let (prev_offset_y, prev_content_h) = match ui.ctx().memory.get(id) {
            Some(m) => (m.aux_vec2.y, m.aux_anim),
            None => (0.0, 0.0),
        };

        // Decide the outer rect height. If auto-shrink and the content
        // fits, shrink. Otherwise lock to max_height.
        let outer_h = if self.auto_shrink && prev_content_h > 0.0 {
            prev_content_h.min(self.max_height)
        } else {
            self.max_height
        };
        let outer_rect = ui.allocate(Vec2::new(width, outer_h));

        // A 6px thumb is centered in it; the track itself stays transparent.
        let scrollbar_w = Self::GUTTER - 4.0;
        // Only reserve scrollbar space when the content actually overflows
        // (egui-like): otherwise the inner content spans the full width.
        let will_overflow = self.gutter.unwrap_or(prev_content_h > outer_h + 0.5);
        let inner_width = if will_overflow {
            (outer_rect.width() - Self::GUTTER).max(1.0)
        } else {
            outer_rect.width()
        };
        // Inner Ui starts at a y shifted up by the scroll offset so
        // content "slides" under the clip rect.
        let shown_offset = match self.row {
            // The offset itself is kept as it is: small steps of a touchpad add up.
            Some(row) => {
                let most = (prev_content_h - outer_h).max(0.0);
                ((prev_offset_y / row).round() * row).min(most)
            }
            None => prev_offset_y,
        };
        let inner_top = outer_rect.min.y - shown_offset;
        let inner_rect = Rect::from_min_size(
            Pos2::new(outer_rect.min.x, inner_top),
            Vec2::new(inner_width, prev_content_h.max(outer_h)),
        );

        // Clip everything we draw inside to the outer rect.
        ui.ctx_mut().paint.push(PaintCmd::PushClip(outer_rect));

        let inner_root = id.with("inner");
        let (result, used_h) = {
            // Vertical padding stays 0 so content still aligns with the
            // scroll offset.
            let inner_opts = UiOptions {
                padding: Vec2::new(self.inset, 0.0),
                spacing: self.spacing.unwrap_or(style.spacing.item),
            };
            let parent_area = ui.area();
            let Ui { ctx, text, .. } = ui;
            let mut inner = Ui::with_root(
                ctx,
                text,
                inner_rect,
                Direction::TopDown,
                inner_opts,
                inner_root,
            );
            inner.set_area(parent_area);
            // Hit testing must respect the visible viewport, not the tall
            // (scrolled) inner rect — otherwise off-screen rows stay clickable.
            inner.set_clip(outer_rect);
            let result = inner.rows_of_panel(outer_rect, body);
            let used = (inner.used_rect().height()).max(0.0);
            (result, used)
        };

        ui.ctx_mut().paint.push(PaintCmd::PopClip);

        // Handle mouse wheel.
        let pointer_in_outer = ui.contains_pointer(outer_rect);
        let max_offset = (used_h - outer_rect.height()).max(0.0);
        let mut new_offset = prev_offset_y.clamp(0.0, max_offset);
        if self.stick_to_bottom {
            let prev_max = (prev_content_h - outer_rect.height()).max(0.0);
            if prev_offset_y >= prev_max - 1.0 {
                new_offset = max_offset;
            }
        }
        if pointer_in_outer {
            let wheel = ui.ctx().input.scroll_delta.y;
            if wheel != 0.0 {
                let step = self.row.map_or(30.0, |row| 3.0 * row);
                new_offset = (new_offset - wheel * step).clamp(0.0, max_offset);
            }
        }

        // One that shows all of it leaves this to the one around it.
        let asked = &mut ui.ctx_mut().memory.scroll_to;
        let asked = asked.take_if(|_| max_offset > 0.0);
        let asked = asked.map(|it| (it.min.y - inner_top, it.max.y - inner_top));
        if let Some((top, bottom)) = self.reveal.or(asked) {
            new_offset = new_offset
                .max(bottom - outer_rect.height())
                .min(top)
                .clamp(0.0, max_offset);
        }

        let track = Rect::from_min_max(
            Pos2::new(outer_rect.max.x - scrollbar_w, outer_rect.min.y),
            outer_rect.max,
        );
        new_offset = scrollbar(ui, id.with("thumb"), track, false, used_h, new_offset);

        // Save state for next frame.
        let mem = ui.ctx_mut().memory.get_or_default(id);
        mem.seen_this_frame = true;
        mem.last_rect = outer_rect;
        mem.aux_vec2.y = new_offset;
        mem.aux_anim = used_h;

        result
    }
}

/// The bar in `track` for something that is `content` long and as much of which is seen as
/// the track is long. Returns the offset after a drag of it, or `offset`. Nothing if all is
/// seen.
pub(super) fn scrollbar(
    ui: &mut Ui,
    id: Id,
    track: Rect,
    sideways: bool,
    content: f32,
    offset: f32,
) -> f32 {
    let along = |x: f32, y: f32| if sideways { x } else { y };
    let (length, start) = (
        along(track.width(), track.height()),
        along(track.min.x, track.min.y),
    );
    let max_offset = (content - length).max(0.0);
    if max_offset <= 0.5 {
        return offset;
    }
    let mut offset = offset;
    let thickness = 6.0;
    let thumb_length = (length * (length / content).clamp(0.05, 1.0)).max(24.0);
    let thumb_start = start + (length - thumb_length) * (offset / max_offset);
    let across = |min: f32, size: f32| min + (size - thickness) * 0.5;
    let thumb_rect = match sideways {
        true => Rect::from_min_size(
            Pos2::new(thumb_start, across(track.min.y, track.height())),
            Vec2::new(thumb_length, thickness),
        ),
        false => Rect::from_min_size(
            Pos2::new(across(track.min.x, track.width()), thumb_start),
            Vec2::new(thickness, thumb_length),
        ),
    };

    // Thumb hover + drag.
    ui.record(
        id,
        crate::ui_tree::WidgetKind::Scrollbar,
        if sideways { "scrollbar x" } else { "scrollbar" },
        thumb_rect,
    );
    let hovered = ui.contains_pointer(thumb_rect);
    let pointer_pressed = ui.ctx().input.pointer_pressed;
    let pointer_down = ui.ctx().input.pointer_down;
    let active_id = ui.ctx().memory.active_widget;
    if pointer_pressed && hovered {
        ui.ctx_mut().memory.active_widget = Some(id);
    }
    let is_active = active_id == Some(id) || (pointer_pressed && hovered);
    if is_active
        && pointer_down
        && let Some(p) = ui.ctx().input.pointer_pos
    {
        let first = start + thumb_length * 0.5;
        let last = start + length - thumb_length * 0.5;
        let t = ((along(p.x, p.y) - first) / (last - first).max(1e-3)).clamp(0.0, 1.0);
        offset = t * max_offset;
    }

    let style = ui.style();
    let dt = ui.ctx().dt();
    let thumb_mem = ui.ctx_mut().memory.get_or_default(id);
    thumb_mem.seen_this_frame = true;
    thumb_mem.last_rect = thumb_rect;
    let hover_target = if hovered || is_active { 1.0 } else { 0.0 };
    thumb_mem.hover_anim = approach_half_life(
        thumb_mem.hover_anim,
        hover_target,
        dt,
        style.motion.hover_half_life,
    );
    let hover_anim = thumb_mem.hover_anim;

    // Neutral ladder only — scrollbars never take accent.
    let thumb_color = if is_active && pointer_down {
        style.palette.text_disabled
    } else {
        style
            .palette
            .active
            .lerp(style.palette.stroke_strong, hover_anim)
    };
    ui.ctx_mut().paint.push(PaintCmd::Rrect(RectShape::fill(
        thumb_rect,
        Rounding::same(3.0),
        thumb_color,
    )));
    offset
}
