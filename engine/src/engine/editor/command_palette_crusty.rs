//! The command palette's popover: the search field, its rows, and a hint. It is drawn into
//! `overlay_paint`, so that it is over every panel.

use std::collections::HashMap;

use super::command_palette::{marks, Chosen, CommandPalette, Entry};
use super::icons::{paint_icon, row_colors};
use super::pick_list::{group_row, list_footer, GROUP_H};
use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::layer::Order;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, RectShape, TextureId};
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{marked_parts, show_tooltip_for, EmptyState, ScrollArea, TextEdit};

const WIDTH: f32 = 560.0;
const ROW_H: f32 = 26.0;
const MAX_LIST_H: f32 = ROW_H * 12.0;
const ICON: f32 = 16.0;
const PAD: f32 = 8.0;
/// The list while it has no row: what says so, and its button.
const NOTHING_H: f32 = 72.0;
/// The keys of commands keep their column while typing. The folder of an asset
/// or the parent of an entity goes to the end of its row.
const KEYS_W: f32 = 112.0;
const PLACE_W: f32 = 132.0;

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
                let headings = |rows| (0..rows).filter(|row| palette.heading(*row).is_some());
                let height =
                    |rows: usize| rows as f32 * ROW_H + headings(rows).count() as f32 * GROUP_H;
                let list_h = match count {
                    0 => NOTHING_H,
                    count => height(count).min(MAX_LIST_H),
                };
                let mut list = ScrollArea::new(list_h)
                    .auto_shrink(false)
                    .inset(0.0)
                    .spacing(0.0);
                let goes = opens || palette.query != query || out.nav_down || out.nav_up;
                if goes && palette.selected < count {
                    // With its heading, if it is the first below one.
                    let end = height(palette.selected + 1);
                    let has_heading = palette.heading(palette.selected).is_some();
                    let above = if has_heading { GROUP_H } else { 0.0 };
                    list = list.reveal(end - ROW_H - above, end);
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
                    let has_keys = palette.has_keys();
                    for (row, entry) in palette.rows().enumerate() {
                        if let Some(name) = palette.heading(row) {
                            group_row(ui, name);
                        }
                        let is_selected = row == palette.selected;
                        if entry_row(ui, icons, is_selected, &palette.query, has_keys, entry) {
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
    let selected = palette.rows().nth(palette.selected);
    // With the keys one sees no tooltip: why Enter does nothing is said here.
    let why = selected.and_then(|entry| entry.refused.as_deref());
    list_footer(ui, why.unwrap_or(&count), selected.and_then(Entry::enter));
}

/// Icon, name, where it belongs and its keys.
fn entry_row(
    ui: &mut Ui,
    icons: &HashMap<String, TextureId>,
    is_selected: bool,
    query: &str,
    has_keys: bool,
    entry: &Entry,
) -> bool {
    let style = ui.style();
    let id = ui.alloc_id(&entry.widget);
    let rect = ui.allocate(Vec2::new(ui.available().width(), ROW_H));
    let is_enabled = entry.refused.is_none();
    if let Some(node) = ui.record(id, WidgetKind::MenuItem, &entry.widget, rect) {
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
    if is_selected && is_enabled {
        ui.painter()
            .selected_row(rect, style.rounding.small, &style);
    } else if is_selected {
        // Where the keys are, and nothing that Enter could take.
        let mut mark = rect;
        mark.max.x = mark.min.x + style.metrics.edge_accent;
        ui.painter()
            .rect_filled(mark, 0.0, style.palette.accent_active);
    } else if hovered && is_enabled {
        ui.painter().hovered_row(rect, style.rounding.small, &style);
    }
    if let Some(why) = entry.refused.as_deref().filter(|_| hovered) {
        show_tooltip_for(ui, rect, why);
    }

    let (body, small) = (style.fonts.body, style.fonts.small);
    let (color, dim) = match is_enabled {
        true if is_selected => (style.palette.selection_text, style.palette.text_secondary),
        true => (style.palette.text, style.palette.text_secondary),
        false => (style.palette.text_disabled, style.palette.text_disabled),
    };
    let mid = rect.center().y;
    if let Some(&icon) = icons.get(entry.icon) {
        let center = Pos2::new(rect.min.x + PAD + ICON * 0.5, mid);
        paint_icon(ui, icon, center, ICON, row_colors(false, false));
    }
    let end = rect.max.x - PAD;
    if !entry.keys.is_empty() {
        // They look as in a menu.
        let (font, mono) = (style.fonts.mono, FontFamily::Mono);
        let mut painter = ui.painter();
        let width = painter.measure_text_family(&entry.keys, font, None, mono).x;
        let at = Pos2::new(end - width, mid - font * 0.625);
        painter.text_family(at, &entry.keys, font, dim, None, mono);
    }
    // Under a heading it would only say that again.
    let is_grouped = query.trim().is_empty() && entry.is_command();
    let place_end = end
        - if entry.is_command() && has_keys {
            KEYS_W
        } else {
            0.0
        };
    let detail = match is_grouped && !entry.has_namesake {
        true => "",
        false => entry.detail.as_str(),
    };
    // The end of a path says the most.
    let shown = ui
        .painter()
        .elide(detail, body, PLACE_W - PAD, Elide::Start);
    let parts = match shown == detail {
        true => marks(&entry.found_in_detail(query), &shown),
        false => Vec::new(),
    };
    let ui_font = FontFamily::Ui;
    let place = place_end - ui.painter().measure_text(&shown, body, None).x;
    let at = Pos2::new(place, mid - body * 0.625);
    marked_parts(ui, at, &shown, &parts, body, dim, ui_font);

    // Only a list with icons keeps room for them: commands have none.
    let x = match entry.is_command() {
        true => rect.min.x + PAD,
        false => rect.min.x + PAD + ICON + 6.0,
    };
    let room = place - 2.0 * PAD - x;
    // `Duck \u{b7} Mesh`: what kind of file it is goes before a name is cut.
    let what = match entry.what {
        "" => String::new(),
        what => format!(" \u{b7} {what}"),
    };
    let mut painter = ui.painter();
    let what_w = painter.measure_text(&what, body, None).x;
    let name_w = painter.measure_text(&entry.name, body, None).x;
    let what = if name_w + what_w <= room {
        what
    } else {
        String::new()
    };
    let name = painter.elide(&entry.name, body, room, Elide::Middle);
    let name_w = painter.measure_text(&name, body, None).x;
    let y = mid - body * 0.625;
    // A cut name has its end in another place.
    let parts = match name == entry.name {
        true => marks(query, &name),
        false => Vec::new(),
    };
    marked_parts(ui, Pos2::new(x, y), &name, &parts, body, color, ui_font);
    let mut after = x + name_w;
    if !what.is_empty() {
        let at = Pos2::new(after, y);
        ui.painter().text(at, &what, body, dim, None);
        after += what_w;
    }
    let why = entry.found_by(query).join(" ");
    if !why.is_empty() {
        let at = Pos2::new(after + 8.0, mid - small * 0.625);
        let room = x + room - at.x;
        if ui.painter().measure_text(&why, small, None).x <= room {
            marked_parts(ui, at, &why, &marks(query, &why), small, dim, ui_font);
        }
    }
    pointer_released && is_active && hovered
}

#[cfg(test)]
mod tests {
    use super::super::command_palette::{ALL_WORDS, ENTITY_WORDS, SCENE_WORDS};
    use super::super::test_screen::TestScreen;
    use super::*;

    /// File > New Empty Scene, and then Edit > Find Entity.
    #[test]
    fn a_list_of_nothing_says_so() {
        let Some(mut screen) = TestScreen::new(Vec2::new(900.0, 700.0)) else {
            return;
        };
        for words in [&ALL_WORDS, &SCENE_WORDS, &ENTITY_WORDS] {
            let mut palette = CommandPalette::default();
            palette.open(words, Vec::new(), &[]);
            for _ in 0..3 {
                screen.frame(vec![], |ui| {
                    let chosen = command_palette_panel(ui, &mut palette, &HashMap::new());
                    assert!(chosen.is_none());
                });
            }
            assert!(palette.is_open());
        }
    }
}
