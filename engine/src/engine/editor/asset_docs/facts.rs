//! What there is to know about the file of a tab, and what to do with it next: small tiles with
//! the facts, the place of the file, and who has it in it.

use std::path::Path;

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, Button, Note, ReadSlot, Tooltip};

use super::{note, Panel};
use crate::engine::assets::asset_type::AssetType;
use crate::engine::editor::asset_browser::AssetBrowserEvent;
use crate::engine::editor::asset_field_crusty::asset_name;
use crate::engine::editor::document_frame::section;
use crate::engine::editor::icons::{own_colors, paint_icon, PLAIN_FOLDER};
use crate::engine::editor::pick_list::{line_text, name_text};
use crate::engine::editor::row_layout::END_W;
use crate::engine::utils::file_manager::REVEAL_LABEL;

const TILE_H: f32 = 42.0;
/// A tile is at least this wide, or there are fewer in a line.
const TILE_W: f32 = 92.0;
const GAP: f32 = 4.0;
/// Of one that has the file in it.
const ROW_H: f32 = 24.0;
/// The files that are listed. A texture can be in hundreds of materials.
const MOST: usize = 12;

/// The place of the file with its buttons, and `facts` in tiles below that.
pub(super) fn file(ui: &mut Ui, path: &str, facts: &[(&str, String)], panel: &mut Panel) {
    section(ui, "File", |ui| {
        place_of(ui, path, panel);
        if !facts.is_empty() {
            tiles(ui, facts);
        }
    });
}

fn place_of(ui: &mut Ui, path: &str, panel: &mut Panel) {
    let height = ui.style().metrics.control_height;
    let registry = &panel.assets.registry;
    let id = registry.get_by_path(Path::new(path)).map(|it| it.id);
    let missing = id
        .is_none()
        .then_some("The asset browser does not know the file");
    ui.row(height, |ui| {
        let room = ui.available_size().x - END_W - 3.0 * (height + ui.style().spacing.item);
        ui.name_next("path");
        ReadSlot::new(path).width(room.max(1.0)).show(ui);
        let mut button = |name: &str, icon: &str, tip: &str| {
            ui.name_next(name);
            let button = Button::new("").icon(panel.icon(icon)).tooltip(tip);
            let button = button.exact_size(Vec2::splat(height)).takes_focus(false);
            button.blocked(missing).show(ui).clicked
        };
        let shows = button("locate", "locate", "Show in Assets");
        let reveals = button("reveal", PLAIN_FOLDER, REVEAL_LABEL);
        let tip = "Open in Its Program\nThe one that the system has for such files. What you save \
                   there shows here at once";
        let opens = button("open file", "file", tip);
        let events = &mut panel.assets.events;
        if reveals {
            events.push(AssetBrowserEvent::RevealInExplorer { path: path.into() });
        }
        if opens {
            events.push(AssetBrowserEvent::OpenInSystem { path: path.into() });
        }
        if let Some(id) = id.filter(|_| shows) {
            panel.assets.show_asset(id);
        }
    });
}

/// As many beside each other as there is room for, all equally wide. They end where the
/// fields of the rows do.
pub(super) fn tiles(ui: &mut Ui, facts: &[(&str, String)]) {
    let width = (ui.available_size().x - END_W).max(1.0);
    let columns = columns_in(width, facts.len());
    let rows = facts.len().div_ceil(columns);
    let height = rows as f32 * (TILE_H + GAP) - GAP;
    let all = ui.allocate(Vec2::new(width, height.max(0.0)));
    for (at, (label, text)) in facts.iter().enumerate() {
        let row = at / columns;
        // The last line is full, too.
        let in_row = match row + 1 == rows {
            true => facts.len() - row * columns,
            false => columns,
        };
        let step = (width + GAP) / in_row as f32;
        let min = all.min + Vec2::new((at % columns) as f32 * step, row as f32 * (TILE_H + GAP));
        tile(
            ui,
            Rect::from_min_size(min, Vec2::new(step - GAP, TILE_H)),
            label,
            text,
        );
    }
}

fn columns_in(width: f32, count: usize) -> usize {
    let most = ((width + GAP) / (TILE_W + GAP)) as usize;
    most.clamp(1, count.max(1))
}

fn tile(ui: &mut Ui, rect: Rect, label: &str, text: &str) {
    const PAD: f32 = 8.0;
    let style = ui.style();
    let ground = style.read_ground();
    ui.painter()
        .rect_filled(rect, style.rounding.widget, ground);
    let room = rect.width() - 2.0 * PAD;
    let (small, body) = (style.fonts.small, style.fonts.body);
    let mut painter = ui.painter();
    let name = painter.elide(label, small, room, Elide::End);
    let at = rect.min + Vec2::new(PAD, 5.0);
    painter.text(at, &name, small, style.palette.text_secondary, None);
    let shown = painter.elide(text, body, room, Elide::End);
    let height = painter.measure_text(&shown, body, None).y;
    let at = Pos2::new(rect.min.x + PAD, rect.max.y - 5.0 - height);
    painter.text(at, &shown, body, style.palette.text, None);
    let id = ui.alloc_id(("fact", label));
    ui.name_next(label);
    if let Some(node) = ui.record(id, WidgetKind::Label, label, rect) {
        node.value = Some(text.to_string());
    }
    if shown != text && ui.contains_pointer(rect) {
        show_tooltip_for(ui, rect, text);
    }
}

/// Who has the file in it, to go there. `nothing`: what to do so that somebody has.
pub(super) fn used_by(ui: &mut Ui, path: &str, nothing: &str, panel: &mut Panel) {
    section(ui, "Used by", |ui| {
        let Some(files) = panel.used_by else {
            note(ui, Note::new("Looking for it\u{2026}"));
            return;
        };
        if files.is_empty() {
            note(ui, Note::new(nothing));
        }
        for file in files.iter().take(MOST) {
            user(ui, path, file, panel);
        }
        if let Some(more) = files.len().checked_sub(MOST).filter(|more| *more > 0) {
            note(ui, Note::new(&format!("and {more} more")));
        }
    });
}

/// The row of one that has it in it. A click opens that.
fn user(ui: &mut Ui, path: &str, file: &str, panel: &mut Panel) {
    let style = ui.style();
    let row = ui.allocate(Vec2::new((ui.available_size().x - END_W).max(1.0), ROW_H));
    let id = Id::new(("used by", path, file));
    // As the asset browser calls it.
    let name = file.replace('/', "|");
    ui.name_next(&name);
    let response = ui.interact(id, row);
    ui.record(id, WidgetKind::Button, &name, row);
    let ground = style.read_ground();
    ui.painter().rect_filled(row, style.rounding.widget, ground);
    if response.hovered {
        let rounding = style.rounding.widget;
        ui.painter().hovered_row(row, rounding, &style);
    }
    let left = row.min.x + 8.0;
    if let Some(icon) = panel.icon(AssetType::icon_of(file)) {
        let at = Pos2::new(left + 8.0, row.center().y);
        paint_icon(ui, icon, at, 16.0, own_colors(false));
    }
    let kind = AssetType::name_of(file);
    let color = style.palette.text_secondary;
    let kind_w = ui.painter().measure_text(kind, style.fonts.body, None).x;
    let end = row.max.x - 8.0 - kind_w;
    line_text(ui, end, row, kind_w + 1.0, kind, color);
    let left = left + 24.0;
    let room = (end - 8.0 - left).max(1.0);
    name_text(ui, left, row, room, asset_name(file), style.palette.text);
    if response.hovered {
        Tooltip::new(format!("Open the {}", kind.to_lowercase()))
            .path(file)
            .show_for(ui, row);
    }
    let registry = &panel.assets.registry;
    let asset = registry.get_by_path(Path::new(file)).map(|it| it.id);
    if let Some(id) = asset.filter(|_| response.clicked) {
        let opened = AssetBrowserEvent::AssetOpened { id };
        panel.assets.events.push(opened);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_panel_has_fewer_tiles_in_a_line() {
        assert_eq!(columns_in(340.0, 5), 3);
        assert_eq!(columns_in(240.0, 5), 2);
        assert_eq!(columns_in(80.0, 5), 1);
        assert_eq!(columns_in(900.0, 2), 2);
        assert_eq!(columns_in(900.0, 0), 1);
    }
}
