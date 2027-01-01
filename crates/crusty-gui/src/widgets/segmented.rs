//! One of a few, side by side.

use crate::context::Ui;
use crate::input::Key;
use crate::math::{Pos2, Rect, Vec2};
use crate::text::{Elide, FontFamily};
use crate::ui_tree::WidgetKind;

/// Between the edge of a segment and its label.
const PAD: f32 = 6.0;

/// A choice of a few in one flat group, of which the chosen one has
/// [`selected_segment`](crate::paint::Painter::selected_segment). It is one stop for Tab, and
/// Left and Right choose then. A click leaves the keyboard where it is.
///
/// ```ignore
/// let rect = ui.allocate(Vec2::new(segmented_width(ui, &["1D", "2D"]), 24.0));
/// if let Some(at) = SegmentedControl::new("axes", &["1D", "2D"]).show(ui, rect, axes) {
///     axes = at;
/// }
/// ```
pub struct SegmentedControl<'a> {
    id_source: &'a str,
    named: Vec<(&'a str, &'a str)>,
    enabled: bool,
    inset: f32,
}

/// How wide a [`SegmentedControl`] is at least to show all of these labels.
pub fn segmented_width(ui: &mut Ui, labels: &[&str]) -> f32 {
    let font = ui.style().fonts.body;
    let medium = FontFamily::Medium;
    let widths = labels.iter().map(|label| {
        let size = ui.painter().measure_text_family(label, font, None, medium);
        size.x
    });
    let widest = widths.fold(0.0, f32::max);
    ((widest + 2.0 * PAD) * labels.len() as f32).ceil()
}

impl<'a> SegmentedControl<'a> {
    /// In the UI tree a segment is called by its label.
    pub fn new(id_source: &'a str, labels: &[&'a str]) -> Self {
        let named = labels.iter().map(|label| (*label, *label)).collect();
        Self::of(id_source, named)
    }

    /// Over `(name, label)` pairs, for labels that change with state (`All 2`, `Enabled 1`):
    /// a script calls the segment by its name.
    pub fn named(id_source: &'a str, named: &[(&'a str, &'a str)]) -> Self {
        Self::of(id_source, named.to_vec())
    }

    fn of(id_source: &'a str, named: Vec<(&'a str, &'a str)>) -> Self {
        Self {
            id_source,
            named,
            enabled: true,
            inset: 0.0,
        }
    }

    /// With `false` it shows the same and does nothing.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Room before each label for a colour sample, which the caller draws.
    pub fn inset(mut self, inset: f32) -> Self {
        self.inset = inset;
        self
    }

    /// In `rect`, with `active` chosen, which can be none of them. Returns the one that the
    /// user chose.
    pub fn show(self, ui: &mut Ui, rect: Rect, active: usize) -> Option<usize> {
        let Self {
            id_source,
            named,
            enabled,
            inset,
        } = self;
        let style = ui.style();
        let (palette, border) = (style.palette, style.metrics.border);
        let rounding = style.rounding.small;
        let count = named.len();
        let width = rect.width() / count.max(1) as f32;
        let mut chosen = None;

        let group = ui.alloc_id((id_source, "group"));
        let mut is_focused = false;
        if enabled {
            let scope = ui.area();
            let memory = &mut ui.ctx_mut().memory;
            memory.register_focusable(group, scope);
            let node = memory.get_or_default(group);
            (node.seen_this_frame, node.last_rect) = (true, rect);
            is_focused = memory.focused_widget == Some(group);
        }
        if is_focused {
            let input = &ui.ctx().input;
            let is_there = active < count;
            let right = input.key_pressed(Key::ArrowRight);
            let left = input.key_pressed(Key::ArrowLeft);
            if !is_there {
                chosen = ((right || left) && count > 0).then_some(0);
            } else if right && active + 1 < count {
                chosen = Some(active + 1);
            } else if left && active > 0 {
                chosen = Some(active - 1);
            }
            // A toolbar around it goes on to the next widget only from the last segment.
            if chosen.is_some() {
                let input = &mut ui.ctx_mut().input;
                input.consume_key(Key::ArrowRight);
                input.consume_key(Key::ArrowLeft);
            }
        }

        ui.painter().rect_filled(rect, rounding, palette.header);
        for (at, (name, label)) in named.iter().enumerate() {
            let left = Pos2::new(rect.min.x + width * at as f32, rect.min.y);
            let segment = Rect::from_min_size(left, Vec2::new(width, rect.height()));
            let is_active = at == active;
            ui.name_next(name);
            // One id whether or not it is enabled: it is still on screen and in the UI tree.
            let id = ui.alloc_id((id_source, at));
            let response = enabled.then(|| ui.interact(id, segment));
            if let Some(node) = ui.record(id, WidgetKind::Radio, label, segment) {
                node.checked = Some(is_active);
                node.enabled = enabled;
            }
            let hovered = response.as_ref().is_some_and(|it| it.hovered);
            // Inside the border of the group, which is drawn last.
            let inside = segment.shrink(border);
            if is_active && enabled {
                ui.painter().selected_segment(inside, rounding, &style);
            } else if is_active {
                let fill = palette.header.lerp(palette.selection_fill, 0.5);
                ui.painter().rect_filled(inside, rounding, fill);
            } else if hovered {
                ui.painter().hovered_row(inside, rounding, &style);
            }
            let color = match (enabled, is_active || hovered) {
                (true, true) => palette.text,
                (true, false) | (false, true) => palette.text_secondary,
                (false, false) => palette.text_disabled,
            };
            let (font, medium) = (style.fonts.body, FontFamily::Medium);
            let mut painter = ui.painter();
            let mut size = painter.measure_text_family(label, font, None, medium);
            let mut shown = std::borrow::Cow::Borrowed(*label);
            let room = (width - inset - 4.0).max(0.0);
            if size.x > room {
                // Medium is a little wider than what is measured here.
                let cut = painter.elide(label, font, room * 0.96, Elide::End);
                size = painter.measure_text_family(&cut, font, None, medium);
                shown = cut.into();
            }
            let place = segment.center() + Vec2::new(inset * 0.5, 0.0) - size * 0.5;
            painter.text_family(place, &shown, font, color, None, medium);
            if shown != *label && hovered {
                super::show_tooltip_for(ui, segment, label);
            }
            if response.is_some_and(|it| it.clicked) {
                chosen = Some(at);
            }
        }

        // One border around all of it, so that it is one control.
        let edge = match enabled {
            true => palette.stroke,
            false => palette.stroke.with_alpha(0.5),
        };
        ui.painter().rect_stroke(rect, rounding, border, edge);
        if is_focused {
            ui.painter().focus_ring(rect, rounding, &style);
        }
        chosen
    }
}
