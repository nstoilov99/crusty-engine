//! The command palette's popover: the search field, its rows, and a hint. It is drawn into
//! `overlay_paint`, so that it is over every panel.

use std::collections::HashMap;

use super::command_palette::{Chosen, CommandPalette, Entry};
use super::icons::{paint_icon, row_colors};
use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::layer::Order;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, RectShape, TextureId};
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{marked_text, EmptyState, HintStrip, ScrollArea, TextEdit};

const WIDTH: f32 = 560.0;
const ROW_H: f32 = 26.0;
const MAX_LIST_H: f32 = ROW_H * 12.0;
const ICON: f32 = 16.0;
const PAD: f32 = 8.0;
/// The list while it has no row: what says so, and its button.
const NOTHING_H: f32 = 72.0;
/// From the right edge of a row to where the group of a command begins.
const GROUP_X: f32 = 230.0;

/// Whether a dialog was open already when the palette opened.
struct OverDialog(bool);

/// Its popup.
pub fn area_id() -> Id {
    Id::new("command palette")
}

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
    let opens = palette.just_opened;

    let palette_id = ui.alloc_id(words.name);
    let area_id = area_id();
    // A dialog that opened after it is in front: the list must not lie over it.
    // One that was there before stays below: a command can be run from above it.
    let has_dialog = ui.ctx().modal_window_open();
    if opens {
        ui.ctx_mut()
            .memory
            .data_insert(area_id, OverDialog(has_dialog));
    }
    let over_dialog = ui.ctx_mut().memory.data_get_mut::<OverDialog>(area_id);
    let is_behind = has_dialog && over_dialog.is_some_and(|over| !over.0);
    if is_behind || ui.ctx().modal_dismissed(area_id).is_some() {
        palette.close();
        return None;
    }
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
                    .icon(icons.get("search").copied())
                    .width(inner.available().width())
                    .request_focus(std::mem::take(&mut palette.takes_keys))
                    .keep_focus_on_submit(true)
                    .show_full(inner);

                if palette.query != query {
                    palette.search();
                }
                let count = palette.rows().len();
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
                let list_h = match count {
                    0 => NOTHING_H,
                    count => (count as f32 * ROW_H).min(MAX_LIST_H),
                };
                let mut list = ScrollArea::new(list_h)
                    .auto_shrink(false)
                    .inset(0.0)
                    .spacing(0.0);
                if opens || palette.query != query || out.nav_down || out.nav_up {
                    let top = palette.selected as f32 * ROW_H;
                    list = list.reveal(top, top + ROW_H);
                }
                let mut clears = false;
                list.show(inner, |ui| {
                    if count == 0 {
                        let state = match palette.query.trim() {
                            "" => EmptyState::new(words.empty),
                            typed => EmptyState::nothing_matches(typed),
                        };
                        let room = ui.allocate(Vec2::new(ui.available().width(), NOTHING_H));
                        clears = state.show(ui, room);
                    }
                    let mut was_recent = false;
                    for (row, entry) in palette.rows().enumerate() {
                        let is_recent = entry.is_recent();
                        if was_recent && !is_recent && palette.query.is_empty() {
                            // In the middle of a point it is one sharp line.
                            let at = ui.cursor() + Vec2::new(0.0, 0.5);
                            let end = Pos2::new(ui.available().max.x, at.y);
                            let line = ui.style().palette.stroke;
                            ui.painter().line_segment(at, end, 1.0, line);
                        }
                        was_recent = is_recent;
                        if entry_row(ui, icons, row == palette.selected, &palette.query, entry) {
                            chosen = Some(row);
                        }
                    }
                });

                if clears {
                    palette.query.clear();
                    palette.search();
                    palette.takes_keys = true;
                }

                inner.separator();
                footer(inner, palette);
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
        .with_stroke(style.metrics.border, style.palette.stroke_strong),
    ));
    ui.ctx_mut().overlay_paint.extend(drained);

    // Top-order area so palette rows win pointer priority over panels below.
    let area = ui
        .ctx_mut()
        .memory
        .area_entry(area_id, popover_rect.min, Order::Tooltip);
    area.pos = popover_rect.min;
    area.size = popover_rect.size();

    // Escape and a click beside it close it, and are for nobody else.
    ui.ctx_mut().modal_push(area_id, popover_rect);
    palette.just_opened = false;
    // A click on a row that stays, or on the scroll bar.
    palette.takes_keys = ui.ctx().input.pointer_released && !ui.ctx().text_focused();

    let chosen = palette.choose(chosen?)?;
    ui.ctx_mut().modal_dismiss(area_id);
    // The search field is gone, so the keys are the editor's again.
    ui.ctx_mut().clear_focus();
    Some(chosen)
}

/// The keys, for the row that is selected, and how many rows there are.
fn footer(ui: &mut Ui, palette: &CommandPalette) {
    let style = ui.style();
    let (small, dim) = (style.fonts.small, style.palette.text_secondary);
    let rect = ui.allocate(Vec2::new(ui.available().width(), HintStrip::HEIGHT));
    let count = palette.rows().len();
    let count = match (palette.more, count) {
        (0, 1) => "1 result".to_string(),
        (0, count) => format!("{count} results"),
        (more, count) => format!("{count} of {} results", count + more),
    };
    let top = rect.center().y - small * 0.625;
    let count_w = ui.painter().measure_text(&count, small, None).x;
    let at = Pos2::new(rect.max.x - count_w, top);
    ui.painter().text(at, &count, small, dim, None);

    let enter = palette.rows().nth(palette.selected).and_then(Entry::enter);
    // With no row there is nowhere to move to.
    let moves = (palette.rows().len() != 0).then_some("Move");
    let keys = [
        ("\u{2191}\u{2193}", moves),
        ("Enter", enter),
        ("Esc", Some("Close")),
    ];
    let keys: Vec<(&str, &str)> = keys
        .into_iter()
        .filter_map(|(key, does)| Some((key, does?)))
        .collect();
    let room = Rect::from_min_max(rect.min, Pos2::new(at.x - 12.0, rect.max.y));
    HintStrip::new(&keys).show_in(ui, room);
}

/// Icon, name and what tells it from others. On the right its keys, or why it cannot be done.
fn entry_row(
    ui: &mut Ui,
    icons: &HashMap<String, TextureId>,
    is_selected: bool,
    query: &str,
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
        ui.painter().hovered_row(rect, style.rounding.small, &style);
    }

    let (body, small) = (style.fonts.body, style.fonts.small);
    let dim = style.palette.text_secondary;
    let mid = rect.center().y;
    if let Some(&icon) = icons.get(entry.icon) {
        let center = Pos2::new(rect.min.x + PAD + ICON * 0.5, mid);
        paint_icon(ui, icon, center, ICON, row_colors(false, false));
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
        // Nothing disabled is dark enough on the selection.
        (false, true) => dim,
        (false, false) => style.palette.text_disabled,
        (true, true) => style.palette.selection_text,
        (true, false) => style.palette.text,
    };
    // Only a list with icons keeps room for them: commands have none.
    let mut x = match entry.is_command() {
        true => rect.min.x + PAD,
        false => rect.min.x + PAD + ICON + 6.0,
    };
    // The groups of the commands are one column, before the keys.
    let group_x = rect.max.x - GROUP_X;
    let has_column = entry.is_command() && group_x + 60.0 < right_x;
    let name_end = if has_column { group_x } else { right_x };
    let name = painter.elide(&entry.name, body, name_end - PAD - x, Elide::End);
    let name_w = painter.measure_text(&name, body, None).x;
    let at = Pos2::new(x, mid - body * 0.625);
    marked_text(ui, at, &name, query, body, color);
    x += name_w + PAD;
    let mut painter = ui.painter();
    if has_column {
        let at = Pos2::new(group_x, mid - small * 0.625);
        let color = if is_enabled { dim } else { color };
        painter.text(at, &entry.detail, small, color, None);
        return pointer_released && is_active && hovered;
    }
    let detail_w = right_x - PAD - x;
    if detail_w > 24.0 && !entry.detail.is_empty() {
        // The end of a path says the most.
        let detail = painter.elide(&entry.detail, small, detail_w, Elide::Start);
        let at = Pos2::new(x, mid - small * 0.625);
        let color = if is_enabled { dim } else { color };
        painter.text(at, &detail, small, color, None);
    }
    pointer_released && is_active && hovered
}
