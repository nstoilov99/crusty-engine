//! The top of the content browser: search, filter, views, the path of the
//! folder, and a chip for each type that is filtered for.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::FontFamily;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{Button, FilterChip, Popup, ScrollArea, Slider};

use super::asset_browser::{AssetBrowserEvent, AssetBrowserPanel, ViewMode};
use super::asset_browser_crusty::{path_name, truncate_to_width, type_color};
use super::search_field::{search_field, SEARCH_H};
use super::widgets::bar_button;
use crate::engine::assets::AssetType;

/// Left and right of the rows.
const INSET: f32 = 8.0;
const GAP: f32 = 6.0;
const ROW_GAP: f32 = 6.0;
const BUTTON: f32 = SEARCH_H;
const SEARCH_MIN_W: f32 = 120.0;
const SEARCH_MAX_W: f32 = 260.0;
const SIZE_W: f32 = 100.0;
const CRUMB_H: f32 = 20.0;
const CHIP_H: f32 = 20.0;
const CHIP_GAP: f32 = 4.0;
/// More rows of chips would leave no room for the assets.
const CHIP_ROWS: usize = 2;
const MENU_W: f32 = 190.0;
/// What the menu has above its types, and around them.
const MENU_TOP_H: f32 = 56.0;
/// Without this much room the panel has no list of folders: their names would be cut to
/// two letters. The path above the assets is still there.
pub(super) const FOLDERS_MIN_W: f32 = 320.0;

/// Draws all of it from the top of `ui` on, `count` being how many assets are shown below.
pub(super) fn asset_toolbar(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    count: usize,
) {
    let area = ui.available();
    let row = Rect::from_min_max(
        Pos2::new(area.min.x + INSET, area.min.y + ROW_GAP),
        Pos2::new((area.max.x - INSET).max(area.min.x + INSET), area.max.y),
    );
    let mut y = tools(ui, row, panel, icons);
    y = path(ui, row, y + ROW_GAP, panel, count);
    y = chips(ui, row, y + ROW_GAP, panel);
    ui.add_space(y - area.min.y);
    ui.separator();
}

/// Search and filter on the left, views on the right, or below when the panel is too
/// narrow for both. Returns where they end.
fn tools(
    ui: &mut Ui,
    row: Rect,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
) -> f32 {
    let filter = bar_button(icons.get("filter"), "Filter")
        .toggled(!panel.type_filter.is_empty())
        .ghost()
        .caret()
        .tooltip("Show only some types of assets");
    let filter_w = filter.desired_size(ui).x;
    let is_grid = panel.view_mode == ViewMode::Grid;
    let size_w = if is_grid { SIZE_W + GAP } else { 0.0 };
    let views_w = 3.0 * BUTTON + 2.0 * GAP;
    let around_search = BUTTON + GAP + GAP + filter_w;

    let width = row.width();
    let fits = |more: f32| width >= around_search + SEARCH_MIN_W + GAP + views_w + more;
    let (one_row, has_size) = match (fits(size_w), fits(0.0)) {
        (true, _) => (true, is_grid),
        // The size goes first: the preferences have it, too.
        (_, true) => (true, false),
        _ => (false, is_grid && width >= views_w + size_w),
    };
    let views_w = views_w + if has_size { size_w } else { 0.0 };
    let left_w = if one_row {
        width - views_w - GAP
    } else {
        width
    };
    let search_w = (left_w - around_search).clamp(40.0, SEARCH_MAX_W);

    let mut x = row.min.x;
    let mut next = |w: f32| {
        let rect = Rect::from_min_size(Pos2::new(x, row.min.y), Vec2::new(w, BUTTON));
        x += w + GAP;
        rect
    };
    let has_room = row.width() + 2.0 * INSET >= FOLDERS_MIN_W;
    let tooltip = match has_room {
        true => "Folders",
        false => "Folders: make the panel wider to see them",
    };
    let folders = icon_button(icons, "tree-view", tooltip)
        .toggled(panel.show_folders && has_room)
        .enabled(has_room);
    if put(ui, next(BUTTON), "toggle folders", folders) {
        panel.show_folders = !panel.show_folders;
    }
    at(ui, next(search_w), "search", |ui| {
        let hint = if search_w < SEARCH_MIN_W {
            "Search"
        } else {
            "Search assets"
        };
        search_field(ui, icons, "search", &mut panel.search_text, hint, search_w);
    });
    filter_menu(ui, next(filter_w), filter, &mut panel.type_filter);

    let top = if one_row {
        row.min.y
    } else {
        row.min.y + BUTTON + ROW_GAP
    };
    let mut x = if one_row {
        row.max.x - views_w
    } else {
        row.min.x
    };
    let mut next = |w: f32| {
        let rect = Rect::from_min_size(Pos2::new(x, top), Vec2::new(w, BUTTON));
        x += w + GAP;
        rect
    };
    if has_size {
        let height = ui.style().sizes.slider_height;
        let mut rect = next(SIZE_W);
        rect.min.y += ((BUTTON - height) * 0.5).floor();
        at(ui, rect, "size", |ui| {
            ui.name_next("size");
            let slider = Slider::new(&mut panel.grid_item_size, 48.0..=192.0);
            let slider = slider.width(SIZE_W).quiet().show(ui);
            if slider.hovered {
                ui.tooltip_for(slider.rect, "Size of the pictures");
            }
        });
    }
    for (stem, tooltip, mode) in [
        ("grid-view", "Grid view", ViewMode::Grid),
        ("list-view", "List view", ViewMode::List),
    ] {
        let button = icon_button(icons, stem, tooltip).toggled(panel.view_mode == mode);
        if put(ui, next(BUTTON), &tooltip.to_lowercase(), button) {
            panel.view_mode = mode;
        }
    }
    let rescan = icon_button(icons, "refresh", "Look for changed files");
    if put(ui, next(BUTTON), "rescan", rescan) {
        panel.request_rescan();
    }
    top + BUTTON
}

/// The folders down to the one that is shown, and how many assets are in it. Of a path
/// that is too long the first ones are left out, behind "…". Returns where it ends.
fn path(ui: &mut Ui, row: Rect, y: f32, panel: &mut AssetBrowserPanel, count: usize) -> f32 {
    let style = ui.style();
    let (small, dim) = (style.fonts.small, style.palette.text_secondary);
    let count = match count {
        1 => "1 asset".to_string(),
        count => format!("{count} assets"),
    };
    let mono = FontFamily::Mono;
    let size = ui.painter().measure_text_family(&count, small, None, mono);
    let count_at = Pos2::new(row.max.x - size.x, y + (CRUMB_H - size.y) * 0.5);
    ui.painter()
        .text_family(count_at, &count, small, dim, None, mono);

    let current = panel.current_folder.clone();
    let mut folders: Vec<(String, PathBuf)> = current
        .ancestors()
        .map(|folder| {
            let name = folder.file_name().map(|name| name.to_string_lossy());
            let name = name.map_or("Content".to_string(), |name| name.into_owned());
            (name, folder.to_path_buf())
        })
        .collect();
    folders.reverse();

    const SLASH_W: f32 = 8.0;
    let room = count_at.x - GAP - row.min.x;
    let width = |ui: &mut Ui, name: &str| crumb_width(ui, name) + SLASH_W;
    let mut used: f32 = folders.iter().map(|(name, _)| width(ui, name)).sum();
    let mut first = 0;
    while used > room && first + 1 < folders.len() {
        // What opens the last one that is left out.
        used -= width(ui, &folders[first].0);
        if first == 0 {
            used += width(ui, "…");
        }
        first += 1;
    }
    if first > 0 {
        first -= 1;
        folders[first].0 = "…".into();
    }
    // The open folder is always there, if need be with a part of its name.
    if let Some((name, _)) = folders.last_mut().filter(|_| used > room) {
        let body = ui.style().fonts.body;
        let others = used - width(ui, name);
        *name = truncate_to_width(ui, name, body, room - others - SLASH_W - 2.0 * CRUMB_PAD);
    }

    let mut clicked = None;
    let rect = Rect::from_min_size(Pos2::new(row.min.x, y), Vec2::new(room.max(0.0), CRUMB_H));
    at(ui, rect, "path", |ui| {
        ui.set_spacing(0.0);
        ui.named("path", |ui| {
            for (i, (name, folder)) in folders[first..].iter().enumerate() {
                if i > 0 {
                    let slash = ui.allocate(Vec2::new(SLASH_W, CRUMB_H));
                    let size = ui.painter().measure_text("/", small, None);
                    let at = slash.center() - size * 0.5;
                    ui.painter().text(at, "/", small, dim, None);
                }
                if crumb(ui, name, folder, *folder == current) && *folder != current {
                    clicked = Some(folder.clone());
                }
            }
        });
    });
    if let Some(path) = clicked {
        panel.current_folder = path.clone();
        panel.events.push(AssetBrowserEvent::FolderChanged { path });
    }
    y + CRUMB_H
}

const CRUMB_PAD: f32 = 4.0;

fn crumb_width(ui: &mut Ui, text: &str) -> f32 {
    let body = ui.style().fonts.body;
    ui.painter().measure_text(text, body, None).x + 2.0 * CRUMB_PAD
}

/// One folder of the path, named by it in the UI tree.
fn crumb(ui: &mut Ui, text: &str, path: &Path, selected: bool) -> bool {
    let style = ui.style();
    let width = crumb_width(ui, text);
    let rect = ui.allocate(Vec2::new(width, CRUMB_H));
    let id = Id::new("ab_crumb").with(path);
    ui.name_next(&path_name(path));
    let resp = ui.interact(id, rect);
    if let Some(node) = ui.record(id, WidgetKind::Button, text, rect) {
        node.checked = Some(selected);
    }
    if resp.hovered && !selected {
        ui.painter().rect_filled(rect, 3.0, style.palette.hover);
    }
    let color = if selected {
        style.palette.text
    } else {
        style.palette.text_secondary
    };
    let body = style.fonts.body;
    let height = ui.painter().measure_text(text, body, None).y;
    let at = Pos2::new(rect.min.x + CRUMB_PAD, rect.center().y - height * 0.5);
    ui.painter().text(at, text, body, color, None);
    resp.clicked
}

fn filter_menu_id() -> Id {
    Id::new("ab_filter")
}

/// The button that opens the menu of the types.
fn filter_menu(ui: &mut Ui, rect: Rect, button: Button, filter: &mut Vec<AssetType>) {
    let id = filter_menu_id();
    at(ui, rect, "filter", |ui| {
        ui.name_next("filter");
        if button.at(rect).show(ui).clicked {
            Popup::toggle(ui, id);
        }
        Popup::new(id, rect, MENU_W).show(ui, |ui| {
            ui.named("filter", |ui| {
                if ui.menu_item_enabled("Clear Filter", !filter.is_empty()) {
                    filter.clear();
                }
                ui.separator();
                // As high as the window at most. The menu finds the place for it.
                let room = ui.ctx().screen_rect().height() - MENU_TOP_H;
                let list = ScrollArea::new(room).inset(0.0).spacing(2.0);
                list.show(ui, |ui| {
                    for &kind in AssetType::all() {
                        let mut on = filter.contains(&kind);
                        if ui.menu_check(kind.display_name(), None, &mut on) {
                            toggle(filter, kind);
                        }
                    }
                });
            });
        });
    });
}

fn toggle(filter: &mut Vec<AssetType>, kind: AssetType) {
    if filter.contains(&kind) {
        filter.retain(|it| *it != kind);
    } else {
        filter.push(kind);
    }
}

/// A chip for each type that is filtered for; a click takes it away. The last one
/// stands for all that have no room, and opens the menu. Returns where they end.
fn chips(ui: &mut Ui, row: Rect, y: f32, panel: &mut AssetBrowserPanel) -> f32 {
    if panel.type_filter.is_empty() {
        return y;
    }
    let mut to = Pos2::new(row.min.x, y);
    let mut rows = 1;
    let mut gone = None;
    let more = |count: usize| FilterChip::new(format!("+{count} more")).active(true);
    let count = panel.type_filter.len();
    for (i, &kind) in panel.type_filter.iter().enumerate() {
        let chip = FilterChip::new(kind.display_name())
            .active(true)
            .dot(type_color(kind))
            .removable();
        let width = chip.width(ui);
        if to.x + width > row.max.x && to.x > row.min.x && rows < CHIP_ROWS {
            to = Pos2::new(row.min.x, to.y + CHIP_H + CHIP_GAP);
            rows += 1;
        }
        let left = count - i;
        let after = match left {
            1 => 0.0,
            _ => CHIP_GAP + more(left - 1).width(ui),
        };
        if rows == CHIP_ROWS && to.x + width + after > row.max.x && to.x > row.min.x {
            let chip = more(left);
            let rect = Rect::from_min_size(to, Vec2::new(chip.width(ui), CHIP_H));
            let clicked = at(ui, rect, "more", |ui| {
                ui.name_next("more types");
                chip.show(ui).clicked
            });
            if clicked {
                Popup::toggle(ui, filter_menu_id());
            }
            break;
        }
        let rect = Rect::from_min_size(to, Vec2::new(width, CHIP_H));
        at(ui, rect, kind.display_name(), |ui| {
            ui.named("types", |ui| {
                ui.name_next(kind.display_name());
                if chip.show(ui).clicked {
                    gone = Some(kind);
                }
            });
        });
        to.x += width + CHIP_GAP;
    }
    if let Some(kind) = gone {
        toggle(&mut panel.type_filter, kind);
    }
    to.y + CHIP_H + ROW_GAP
}

fn icon_button(icons: &HashMap<String, TextureId>, stem: &str, tooltip: &str) -> Button {
    let icon = icons.get(stem);
    let text = if icon.is_some() { "" } else { &tooltip[..1] };
    bar_button(icon, text).ghost().tooltip(tooltip)
}

fn put(ui: &mut Ui, rect: Rect, name: &str, button: Button) -> bool {
    at(ui, rect, name, |ui| {
        ui.name_next(name);
        button.at(rect).show(ui).clicked
    })
}

/// Draws in `rect`, whatever stands before it. `key` tells it from the others.
fn at<R>(ui: &mut Ui, rect: Rect, key: &str, body: impl FnOnce(&mut Ui) -> R) -> R {
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let id = Id::new("ab_toolbar").with(key);
    let across = Direction::LeftToRight;
    ui.run_at(rect, across, id, options, body).0
}
