//! What there is to know about the file of a tab: who has it in it, and the facts.

use std::path::Path;

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{tab_stop_interact, FormRow, Note, ReadSlot, Tooltip};

use super::{note, Panel};
use crate::engine::assets::asset_source::AssetFiles;
use crate::engine::assets::asset_type::AssetType;
use crate::engine::editor::asset_browser::{AssetBrowserEvent, AssetBrowserPanel, AssetUses};
use crate::engine::editor::asset_field_crusty::asset_name;
use crate::engine::editor::document_frame::section;
use crate::engine::editor::icons::{own_colors, paint_icon};
use crate::engine::editor::pick_list::{line_text, name_text};
use crate::engine::editor::row_layout::{label_width, END_W};

/// Of one that has the file in it.
const ROW_H: f32 = 24.0;
/// The files that are listed. A texture can be in hundreds of materials.
const MOST: usize = 12;

/// The last section: what there is to know about the file, which nobody can change.
pub(super) fn about(ui: &mut Ui, facts: &[(&str, String)], more: Option<&str>) {
    section(ui, "About this file", |ui| {
        for (label, text) in facts {
            fact(ui, label, text);
        }
        if let Some(more) = more {
            note(ui, Note::new(more));
        }
    });
}

/// One that nobody can change.
pub(crate) fn fact(ui: &mut Ui, label: &str, text: &str) {
    let (number, unit) = match text.split_once(' ') {
        // `52 of 65` is no number with a unit.
        Some((number, unit)) if is_number(number) && !unit.contains(' ') => (number, unit),
        _ => (text, ""),
    };
    let slot = match is_number(number) {
        true => ReadSlot::number(number, unit),
        false => ReadSlot::new(text),
    };
    FormRow::new(label)
        .label_width(label_width(ui.available_size().x))
        .show(ui, |ui| slot.width(ui.available_size().x).show(ui));
}

/// `1.5`, `0:01.300` or `64×64`.
fn is_number(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_digit()) && !text.contains(char::is_alphabetic)
}

/// Who has the file in it, to go there. `nothing`: what to do so that somebody has.
pub(super) fn used_by(ui: &mut Ui, path: &str, nothing: &str, panel: &mut Panel) {
    section(ui, "Used by", |ui| {
        users(ui, path, nothing, panel.used_by, panel.icons, panel.assets);
    });
}

/// Who has a file in it, as its tab found it, and the last frame that drew that.
#[derive(Debug, Default)]
pub struct Users(Option<(u64, Vec<String>)>);

impl Users {
    /// Looked for again when the tab comes back: meanwhile another file may have been saved.
    pub(crate) fn of(&mut self, ui: &Ui, path: &str, assets: &AssetBrowserPanel) -> &[String] {
        let frame = ui.ctx().frame_index();
        let is_known = |(drawn, _): &(u64, Vec<String>)| frame.wrapping_sub(*drawn) <= 1;
        if !self.0.as_ref().is_some_and(is_known) {
            self.0 = None;
        }
        let (drawn, files) = self.0.get_or_insert_with(|| {
            let mut uses = AssetUses::default();
            uses.saved(path, &AssetFiles::game(), &assets.registry);
            (frame, uses.files())
        });
        *drawn = frame.max(*drawn);
        files
    }
}

/// The rows of "Used by", also for a tab that is no document of this module. `files` is
/// `None` until somebody looked.
pub(crate) fn users(
    ui: &mut Ui,
    path: &str,
    nothing: &str,
    files: Option<&[String]>,
    icons: &Icons,
    assets: &mut AssetBrowserPanel,
) {
    let Some(files) = files else {
        note(ui, Note::new("Looking for it\u{2026}"));
        return;
    };
    if files.is_empty() {
        note(ui, Note::new(nothing));
    }
    for file in files.iter().take(MOST) {
        user(ui, path, file, icons, assets);
    }
    if let Some(more) = files.len().checked_sub(MOST).filter(|more| *more > 0) {
        note(ui, Note::new(&format!("and {more} more")));
    }
}

type Icons = std::collections::HashMap<String, TextureId>;

/// The row of one that has it in it. A click opens that.
fn user(ui: &mut Ui, path: &str, file: &str, icons: &Icons, assets: &mut AssetBrowserPanel) {
    let style = ui.style();
    let row = ui.allocate(Vec2::new((ui.available_size().x - END_W).max(1.0), ROW_H));
    let id = Id::new(("used by", path, file));
    // As the asset browser calls it.
    let name = file.replace('/', "|");
    ui.name_next(&name);
    let response = ui.interact(id, row);
    let (has_keys, by_key) = tab_stop_interact(ui, id);
    ui.record(id, WidgetKind::Button, &name, row);
    let ground = style.read_ground();
    ui.painter().rect_filled(row, style.rounding.widget, ground);
    if response.hovered {
        let rounding = style.rounding.widget;
        ui.painter().hovered_row(row, rounding, &style);
    }
    if has_keys {
        ui.painter().focus_ring(row, style.rounding.widget, &style);
    }
    let left = row.min.x + 8.0;
    if let Some(icon) = icons.get(AssetType::icon_of(file)).copied() {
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
    let asset = assets.registry.get_by_path(Path::new(file));
    let asset = asset.map(|it| it.id);
    if let Some(id) = asset.filter(|_| response.clicked || by_key) {
        let opened = AssetBrowserEvent::AssetOpened { id };
        assets.events.push(opened);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_has_its_unit_apart() {
        for text in ["8\u{d7}4", "12", "0.5", "0:01.300", "44.1"] {
            assert!(is_number(text), "{text}");
        }
        for text in ["PNG", "8-bit", "RGBA", "", "Opaque"] {
            assert!(!is_number(text), "{text}");
        }
    }
}
