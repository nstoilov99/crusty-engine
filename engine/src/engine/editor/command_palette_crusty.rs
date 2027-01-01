//! The command palette's popover: the search field, its rows, and a hint. It is drawn into
//! `overlay_paint`, so that it is over every panel.

use std::collections::HashMap;

use super::command_palette::{marks, Chosen, CommandPalette, Entry};
use super::icons::{paint_icon, row_colors};
use super::pick_list::list_footer;
use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::layer::Order;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, RectShape, TextureId};
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{marked_parts, EmptyState, ScrollArea, TextEdit};

const WIDTH: f32 = 560.0;
const ROW_H: f32 = 26.0;
const MAX_LIST_H: f32 = ROW_H * 12.0;
const ICON: f32 = 16.0;
const PAD: f32 = 8.0;
/// The list while it has no row: what says so, and its button.
const NOTHING_H: f32 = 72.0;
/// The most that the group of a command, the folder of an asset or what an entity is in takes:
/// it ends where the column of the keys begins, or at the end of the row where no row has keys.
const GROUP_W: f32 = 220.0;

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
                    let keys_w = keys_width(ui, palette);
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
                        let is_selected = row == palette.selected;
                        if entry_row(ui, icons, is_selected, &palette.query, keys_w, entry) {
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

/// How many rows there are, and the keys for the row that is selected.
fn footer(ui: &mut Ui, palette: &CommandPalette) {
    let count = palette.rows().len();
    let count = match (palette.more, count) {
        (0, 1) => "1 result".to_string(),
        (0, count) => format!("{count} results"),
        (more, count) => format!("{count} of {} results", count + more),
    };
    let enter = palette.rows().nth(palette.selected).and_then(Entry::enter);
    list_footer(ui, &count, enter);
}

/// How wide the column of the keys is: as the longest of them, all letters of which are equally
/// wide.
fn keys_width(ui: &mut Ui, palette: &CommandPalette) -> f32 {
    let keys = palette.rows().map(|entry| entry.keys.as_str());
    let longest = keys.max_by_key(|keys| keys.chars().count()).unwrap_or("");
    let font = ui.style().fonts.mono;
    let size = ui
        .painter()
        .measure_text_family(longest, font, None, FontFamily::Mono);
    size.x
}

/// Icon, name and what tells it from others. On the right its keys, or why it cannot be done.
fn entry_row(
    ui: &mut Ui,
    icons: &HashMap<String, TextureId>,
    is_selected: bool,
    query: &str,
    keys_w: f32,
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

    // The keys look as in a menu.
    let (right, font, family) = match entry.refused {
        Some(why) => (why, small, FontFamily::Ui),
        None => (entry.keys.as_str(), style.fonts.mono, FontFamily::Mono),
    };
    let mut painter = ui.painter();
    let right_w = painter.measure_text_family(right, font, None, family).x;
    let right_x = rect.max.x - PAD - right_w;
    let at = Pos2::new(right_x, mid - font * 0.625);
    painter.text_family(at, right, font, dim, None, family);

    let color = match (is_enabled, is_selected) {
        // Nothing disabled is dark enough on the selection.
        (false, true) => dim,
        (false, false) => style.palette.text_disabled,
        (true, true) => style.palette.selection_text,
        (true, false) => style.palette.text,
    };
    // Only a list with icons keeps room for them: commands have none.
    let x = match entry.is_command() {
        true => rect.min.x + PAD,
        false => rect.min.x + PAD + ICON + 6.0,
    };
    // The end of a path says the most.
    let mut painter = ui.painter();
    let detail = painter.elide(&entry.detail, small, GROUP_W, Elide::Start);
    let detail_w = painter.measure_text(&detail, small, None).x;
    let right_w = right_w.max(keys_w);
    let gap = if right_w > 0.0 { 2.0 * PAD } else { 0.0 };
    let name_end = rect.max.x - PAD - right_w - gap - detail_w;
    let name_room = name_end - PAD - x;
    let name = ui.painter().elide(&entry.name, body, name_room, Elide::End);
    let at = Pos2::new(x, mid - body * 0.625);
    // A cut name has its end in another place.
    let parts = match name == entry.name {
        true => marks(query, &name),
        false => Vec::new(),
    };
    let ui_font = FontFamily::Ui;
    marked_parts(ui, at, &name, &parts, body, color, ui_font);
    let why = entry.found_by(query).join(" ");
    if !why.is_empty() {
        let name_w = ui.painter().measure_text(&name, body, None).x;
        let at = Pos2::new(x + name_w + 8.0, mid - small * 0.625);
        let room = name_end - PAD - at.x;
        if ui.painter().measure_text(&why, small, None).x <= room {
            marked_parts(ui, at, &why, &marks(query, &why), small, dim, ui_font);
        }
    }
    let color = if is_enabled { dim } else { color };
    let at = Pos2::new(name_end, mid - small * 0.625);
    let parts = match detail == entry.detail {
        true => marks(&entry.found_in_detail(query), &detail),
        false => Vec::new(),
    };
    marked_parts(ui, at, &detail, &parts, small, color, ui_font);
    pointer_released && is_active && hovered
}
