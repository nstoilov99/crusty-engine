//! The command palette's popover: the search field, its rows, and a hint. It is drawn into
//! `overlay_paint`, so that it is over every panel.

use std::collections::HashMap;

use super::command_palette::{Chosen, CommandPalette, Entry};
use super::icons::{paint_icon, quiet_colors};
use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::input::Key;
use crusty_gui::layer::Order;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, RectShape, TextureId};
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{Label, ScrollArea, TextEdit};

const WIDTH: f32 = 560.0;
const ROW_H: f32 = 26.0;
const MAX_LIST_H: f32 = ROW_H * 12.0;
const ICON: f32 = 16.0;
const PAD: f32 = 8.0;

/// Draws the palette that is open. Returns what was chosen with Enter or a click. Escape and a
/// click beside it close it.
pub fn command_palette_panel(
    ui: &mut Ui,
    palette: &mut CommandPalette,
    icons: &HashMap<String, TextureId>,
) -> Option<Chosen> {
    let words = palette.words?;
    let style = ui.style();
    let screen = ui.ctx().screen_rect();
    // Whole points keep its lines sharp.
    let origin = Pos2::new(
        (screen.center().x - WIDTH * 0.5).round(),
        (screen.height() * 0.18).round(),
    );

    let mut chosen = None;
    let mut should_close = false;

    let palette_id = ui.alloc_id(words.name);
    let area_id = palette_id.with("area");
    let scratch = Rect::from_min_size(origin, Vec2::new(WIDTH, 600.0));

    // Body paints to the main list first, then gets sandwiched into
    // overlay_paint above the popover background (ComboBox pattern).
    let body_start = ui.ctx().paint.len();

    let opts = UiOptions {
        padding: Vec2::new(8.0, 8.0),
        spacing: 6.0,
    };
    // `command palette/search`, and a command by its label under it.
    let (_, used) = ui.named(words.name, |ui| {
        ui.run_at(
            scratch,
            Direction::TopDown,
            palette_id.with("root"),
            opts,
            |inner| {
                inner.set_area(Some(area_id));

                let query = palette.query.clone();
                inner.name_next("search");
                let out = TextEdit::new(&mut palette.query)
                    .hint(words.hint)
                    .width(inner.available().width())
                    .request_focus(std::mem::take(&mut palette.just_opened))
                    .keep_focus_on_submit(true)
                    .show_full(inner);

                if palette.query != query {
                    palette.search();
                }
                let count = palette.rows().len();
                if out.cancelled {
                    should_close = true;
                }
                if out.nav_down {
                    palette.selected = (palette.selected + 1).min(count.saturating_sub(1));
                }
                if out.nav_up {
                    palette.selected = palette.selected.saturating_sub(1);
                }
                if out.submitted {
                    chosen = Some(palette.selected);
                }

                inner.separator();
                let rows = count + usize::from(palette.more > 0);
                let list_h = ((rows as f32) * ROW_H).clamp(ROW_H, MAX_LIST_H);
                let mut list = ScrollArea::new(list_h)
                    .auto_shrink(false)
                    .inset(0.0)
                    .spacing(0.0);
                if palette.query != query || out.nav_down || out.nav_up {
                    let top = palette.selected as f32 * ROW_H;
                    list = list.reveal(top, top + ROW_H);
                }
                list.show(inner, |ui| {
                    let dim = ui.style().palette.text_secondary;
                    if count == 0 {
                        Label::new(words.none).color(dim).show(ui);
                    }
                    for (row, entry) in palette.rows().enumerate() {
                        if entry_row(ui, icons, row == palette.selected, entry) {
                            chosen = Some(row);
                        }
                    }
                    if palette.more > 0 {
                        let more = format!("{} more: type to narrow it down", palette.more);
                        let rect = ui.allocate(Vec2::new(ui.available().width(), ROW_H));
                        let small = ui.style().fonts.small;
                        let at = Pos2::new(rect.min.x + PAD + ICON + 6.0, rect.center().y);
                        text_at(ui, at, &more, small, dim);
                    }
                });

                inner.separator();
                let hint = format!(
                    "\u{2191}\u{2193} navigate \u{00B7} Enter {} \u{00B7} Esc close",
                    words.enter
                );
                Label::new(hint)
                    .size(style.fonts.small)
                    .color(style.palette.text_secondary)
                    .show(inner);
            },
        )
    });
    let used_h = used.height();

    let drained: Vec<PaintCmd> = ui.ctx_mut().paint.drain(body_start..).collect();
    let popover_rect = Rect::from_min_size(origin, Vec2::new(WIDTH, used_h + 16.0));

    ui.ctx_mut().overlay_paint.push(PaintCmd::Rrect(
        RectShape::fill(
            popover_rect,
            style.rounding.panel,
            style
                .palette
                .elevated
                .with_alpha(style.palette.popover_alpha),
        )
        .with_stroke(style.metrics.border, style.palette.stroke_strong)
        .with_shadow(24.0, Color::BLACK.with_alpha(0.45)),
    ));
    ui.ctx_mut().overlay_paint.extend(drained);

    // Top-order area so palette rows win pointer priority over panels below.
    let area = ui
        .ctx_mut()
        .memory
        .area_entry(area_id, popover_rect.min, Order::Tooltip);
    area.pos = popover_rect.min;
    area.size = popover_rect.size();

    if ui.ctx().input.key_pressed(Key::Escape) {
        should_close = true;
    }
    if ui.ctx().input.pointer_pressed {
        if let Some(p) = ui.ctx().input.pointer_pos {
            if !popover_rect.contains(p) {
                should_close = true;
            }
        }
    }

    if should_close {
        palette.close();
    }
    let chosen = palette.choose(chosen?)?;
    // The search field is gone, so the keys are the editor's again.
    ui.ctx_mut().clear_focus();
    Some(chosen)
}

/// Text that starts at `at`, with its middle there.
fn text_at(ui: &mut Ui, at: Pos2, text: &str, size: f32, color: Color) {
    let at = Pos2::new(at.x, at.y - size * 0.625);
    ui.painter().text(at, text, size, color, None);
}

/// Icon, name and what tells it from others. On the right its keys, or why it cannot be done.
fn entry_row(
    ui: &mut Ui,
    icons: &HashMap<String, TextureId>,
    is_selected: bool,
    entry: &Entry,
) -> bool {
    let style = ui.style();
    let id = ui.alloc_id(&entry.name);
    let rect = ui.allocate(Vec2::new(ui.available().width(), ROW_H));
    let is_enabled = entry.refused.is_none();
    if let Some(node) = ui.record(id, WidgetKind::MenuItem, &entry.name, rect) {
        node.checked = Some(is_selected);
        node.enabled = is_enabled;
    }

    let hovered = ui.contains_pointer(rect);
    let pointer_pressed = ui.ctx().input.pointer_pressed;
    let pointer_released = ui.ctx().input.pointer_released;
    if pointer_pressed && hovered {
        ui.ctx_mut().memory.active_widget = Some(id);
    }
    let is_active = ui.ctx().memory.active_widget == Some(id) || (pointer_pressed && hovered);
    if is_selected {
        ui.painter()
            .selected_row(rect, style.rounding.small, &style);
    } else if hovered && is_enabled {
        ui.painter()
            .rect_filled(rect, style.rounding.small, style.palette.hover);
    }

    let (body, small) = (style.fonts.body, style.fonts.small);
    let dim = style.palette.text_secondary;
    let mid = rect.center().y;
    if let Some(&icon) = icons.get(entry.icon) {
        let center = Pos2::new(rect.min.x + PAD + ICON * 0.5, mid);
        paint_icon(ui, icon, center, ICON, quiet_colors());
    }

    let (right, family) = match entry.refused {
        Some(why) => (why, FontFamily::Ui),
        None => (entry.keys.as_str(), FontFamily::Mono),
    };
    let mut painter = ui.painter();
    let right_w = painter.measure_text_family(right, small, None, family).x;
    let right_x = rect.max.x - PAD - right_w;
    let at = Pos2::new(right_x, mid - small * 0.625);
    painter.text_family(at, right, small, dim, None, family);

    let color = match (is_enabled, is_selected) {
        (false, _) => style.palette.text_disabled,
        (true, true) => style.palette.selection_text,
        (true, false) => style.palette.text,
    };
    let mut x = rect.min.x + PAD + ICON + 6.0;
    let name = painter.elide(&entry.name, body, right_x - PAD - x, Elide::End);
    painter.text(Pos2::new(x, mid - body * 0.625), &name, body, color, None);
    x += painter.measure_text(&name, body, None).x + PAD;
    let detail_w = right_x - PAD - x;
    if detail_w > 24.0 && !entry.detail.is_empty() {
        // The end of a path says the most.
        let detail = painter.elide(&entry.detail, small, detail_w, Elide::Start);
        let at = Pos2::new(x, mid - small * 0.625);
        painter.text(at, &detail, small, dim, None);
    }
    pointer_released && is_active && hovered
}
