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
/// Returns the one that the user chose. `active` can be none of them. With `enabled` false it
/// shows the same and does nothing. In the UI tree a segment is called by its label.
///
/// ```ignore
/// let rect = ui.allocate(Vec2::new(segmented_width(ui, &["1D", "2D"]), 24.0));
/// if let Some(at) = segmented_control(ui, "axes", rect, &["1D", "2D"], axes, true) {
///     axes = at;
/// }
/// ```
pub fn segmented_control(
    ui: &mut Ui,
    id_source: &str,
    rect: Rect,
    labels: &[&str],
    active: usize,
    enabled: bool,
) -> Option<usize> {
    let named: Vec<_> = labels.iter().map(|label| (*label, *label)).collect();
    segmented_control_named(ui, id_source, rect, &named, active, enabled)
}

/// How wide a [`segmented_control`] is at least to show all of these labels.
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

/// [`segmented_control`] over `(name, label)` pairs, for labels that change with state
/// (`All 2`, `Enabled 1`): a script calls the segment by its name.
pub fn segmented_control_named(
    ui: &mut Ui,
    id_source: &str,
    rect: Rect,
    named: &[(&str, &str)],
    active: usize,
    enabled: bool,
) -> Option<usize> {
    segmented_control_inset(ui, id_source, rect, named, active, enabled, 0.0)
}

/// As [`segmented_control_named`], reserving space before each label for a colour sample.
pub fn segmented_control_inset(
    ui: &mut Ui,
    id_source: &str,
    rect: Rect,
    named: &[(&str, &str)],
    active: usize,
    enabled: bool,
    inset: f32,
) -> Option<usize> {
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
        if input.key_pressed(Key::ArrowRight) && active + 1 < count {
            chosen = Some(active + 1);
        } else if input.key_pressed(Key::ArrowLeft) && active > 0 && is_there {
            chosen = Some(active - 1);
        } else if !is_there
            && (input.key_pressed(Key::ArrowRight) || input.key_pressed(Key::ArrowLeft))
        {
            chosen = (count > 0).then_some(0);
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
