//! Reusable editor widgets.

use crate::engine::ecs::resources::PlayMode;

/// A button of the main toolbar, the status bar or the viewport. A click
/// leaves the keyboard alone: after it, Ctrl+Z must still undo. Tab reaches it.
pub(super) fn bar_button(
    icon: Option<&crusty_gui::paint::TextureId>,
    label: &str,
) -> crusty_gui::widgets::Button {
    crusty_gui::widgets::Button::new(label)
        .icon(icon.copied())
        .takes_focus(false)
        .tab_stop()
}

/// The colour of a play state in the toolbar and the status bar.
pub(super) fn play_color(mode: PlayMode) -> crusty_gui::math::Color {
    let status = super::theme::Palette::invariant_status();
    match mode {
        PlayMode::Edit | PlayMode::Playing => status.success,
        PlayMode::Paused => status.warning,
    }
}

fn record_segment(
    ui: &mut crusty_gui::context::Ui,
    id: crusty_gui::id::Id,
    label: &str,
    rect: crusty_gui::math::Rect,
    active: bool,
    enabled: bool,
) {
    if let Some(node) = ui.record(id, crusty_gui::ui_tree::WidgetKind::Radio, label, rect) {
        node.checked = Some(active);
        node.enabled = enabled;
    }
}

/// A 3-ish-way segmented choice: one flat group, the active segment carrying
/// [`selected_segment`](crusty_gui::paint::Painter::selected_segment).
///
/// Returns the index that was clicked, if any. Shared by Editor Preferences
/// ▸ Graph and the graph toolbar so the two can never drift apart.
///
/// `enabled = false` renders the standard disabled state (header fill, half
/// -strength border, disabled text) and swallows clicks — rows disable, they
/// never hide, and they must not change size doing it.
///
/// In the UI tree a segment is called by its label.
pub fn segmented_control(
    ui: &mut crusty_gui::context::Ui,
    id_source: &str,
    rect: crusty_gui::math::Rect,
    labels: &[&str],
    active: usize,
    enabled: bool,
) -> Option<usize> {
    let segment = |i: usize| (labels[i], labels[i]);
    segments(ui, id_source, rect, labels.len(), segment, active, enabled)
}

/// [`segmented_control`] over `(name, label)` pairs, for labels that change
/// with state (`All 2`, `Enabled 1`): the name is what the segment is
/// called in the UI tree.
pub fn segmented_control_named(
    ui: &mut crusty_gui::context::Ui,
    id_source: &str,
    rect: crusty_gui::math::Rect,
    named: &[(&str, &str)],
    active: usize,
    enabled: bool,
) -> Option<usize> {
    segments(
        ui,
        id_source,
        rect,
        named.len(),
        |i| named[i],
        active,
        enabled,
    )
}

/// The control itself: `count` segments, each a `(name, label)` pair.
fn segments<'a>(
    ui: &mut crusty_gui::context::Ui,
    id_source: &str,
    rect: crusty_gui::math::Rect,
    count: usize,
    segment: impl Fn(usize) -> (&'a str, &'a str),
    active: usize,
    enabled: bool,
) -> Option<usize> {
    use crusty_gui::math::{Pos2, Rect, Vec2};

    let style = ui.style();
    let pal = style.palette;
    let rounding = style.rounding.small;
    let seg_w = rect.width() / count.max(1) as f32;
    let mut clicked = None;

    ui.painter().rect_filled(rect, rounding, pal.header);

    for i in 0..count {
        let (name, label) = segment(i);
        let seg = Rect::from_min_size(
            Pos2::new(rect.min.x + seg_w * i as f32, rect.min.y),
            Vec2::new(seg_w, rect.height()),
        );
        let is_active = i == active;
        ui.name_next(name);
        // One id whether or not the control is enabled: a disabled segment
        // takes no input, but it is still on screen and in the UI tree.
        let id = ui.alloc_id((id_source, i));
        let resp = enabled.then(|| ui.interact(id, seg));
        record_segment(ui, id, label, seg, is_active, enabled);
        let hovered = resp.as_ref().is_some_and(|r| r.hovered);

        if is_active && enabled {
            // Inside the border of the group, which is drawn last.
            let inside = seg.shrink(style.metrics.border);
            ui.painter().selected_segment(inside, rounding, &style);
        } else if is_active {
            let inside = seg.shrink(style.metrics.border);
            let fill = pal.header.lerp(pal.selection_fill, 0.5);
            ui.painter().rect_filled(inside, rounding, fill);
        } else if hovered {
            // State ladder: hover is fill one step lighter *and* a
            // `stroke_strong` border — the fill alone leaves the segment
            // reading as a different surface rather than a hovered control.
            ui.painter().rect_filled(seg, rounding, pal.hover);
            ui.painter()
                .rect_stroke(seg, rounding, style.metrics.border, pal.stroke_strong);
        }

        let text_color = if !enabled {
            match is_active {
                true => pal.text_secondary,
                false => pal.text_disabled,
            }
        } else if is_active || hovered {
            pal.text
        } else {
            pal.text_secondary
        };
        let px = style.fonts.small;
        let tw = ui.painter().measure_text(label, px, None).x;
        ui.painter().text(
            Pos2::new(seg.center().x - tw * 0.5, seg.center().y - px * 0.62),
            label,
            px,
            text_color,
            None,
        );

        if resp.is_some_and(|r| r.clicked) {
            clicked = Some(i);
        }
    }

    // One border around the whole group, so it reads as a single control.
    ui.painter().rect_stroke(
        rect,
        rounding,
        style.metrics.border,
        if enabled {
            pal.stroke
        } else {
            pal.stroke.with_alpha(0.5)
        },
    );
    clicked
}
