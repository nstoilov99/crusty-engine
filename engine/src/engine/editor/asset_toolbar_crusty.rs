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

use super::asset_browser::{AssetBrowserEvent, AssetBrowserPanel, BrowserKind, ViewMode};
use super::asset_browser_crusty::{
    path_name, push_create_event, truncate_to_width, type_color, type_item, CREATE_ENTRIES,
};
use super::icons::{own_colors, paint_icon};
use super::path_field::{Browse, PathField};
use super::search_field::{search_field, SEARCH_H};
use super::widgets::bar_button;
use crate::engine::assets::{asset_source::with_slashes, AssetType};
use crusty_gui::widgets::{group_digits, ButtonBar, Label};

/// Left and right of the rows.
const INSET: f32 = 8.0;
const GAP: f32 = 6.0;
const ROW_GAP: f32 = 4.0;
const BUTTON: f32 = SEARCH_H;
const SEARCH_MIN_W: f32 = 120.0;
const SEARCH_MAX_W: f32 = 260.0;
const SIZE_W: f32 = 156.0;
const CRUMB_H: f32 = BUTTON;
const CHIP_GAP: f32 = 4.0;
/// More rows of chips would leave no room for the assets.
const CHIP_ROWS: usize = 2;
const MENU_W: f32 = 230.0;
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
    let y = tools(ui, row, panel, icons, count);
    let mut y = y + ROW_GAP;
    if row.max.y - y > 115.0 {
        y = chips(ui, row, y, panel);
    }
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
    count: usize,
) -> f32 {
    let width = row.width();
    let narrow = width < 440.0;
    let active = panel.type_filter.len();
    let title = match (narrow, active) {
        (true, 0) => String::new(),
        (true, n) => n.to_string(),
        (_, 0) => "Filter".to_string(),
        (_, n) => format!("Filter ({n})"),
    };
    let filter = bar_button(icons.get("filter"), &title)
        .toggled(active > 0)
        .ghost()
        .caret()
        .tooltip("Filter by asset type");
    // Keep an open menu anchored when the first check adds the count.
    let widest = bar_button(
        icons.get("filter"),
        if narrow { "99" } else { "Filter (99)" },
    )
    .ghost()
    .caret();
    let filter_w = widest.desired_size(ui).x;
    let add = bar_button(icons.get("add"), if narrow { "" } else { "Add" })
        .tooltip("Create or import an asset");
    let add_w = add.desired_size(ui).x;
    let views_w = 3.0 * BUTTON + 2.0 * GAP;
    let has_room = width + INSET * 2.0 >= FOLDERS_MIN_W;
    let around_search = add_w + filter_w + GAP * 2.0 + if has_room { BUTTON + GAP } else { 0.0 };
    let one_row = width >= around_search + SEARCH_MIN_W + views_w + 160.0;
    let has_size =
        panel.view_mode == ViewMode::Grid && one_row && width > 790.0 && row.height() >= 180.0;
    let views_w = views_w + if has_size { SIZE_W + GAP } else { 0.0 };
    let path_w = if one_row {
        let wanted = if panel.current_folder.as_os_str().is_empty() {
            160.0
        } else {
            360.0
        };
        (width - around_search - views_w - SEARCH_MAX_W - GAP * 2.0).clamp(145.0, wanted)
    } else {
        0.0
    };
    let left_w = if one_row {
        width - views_w - path_w - GAP * 2.0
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
    if has_room {
        let folders = icon_button(icons, "tree-view", "Show folders").toggled(panel.show_folders);
        if put(ui, next(BUTTON), "toggle folders", folders) {
            panel.show_folders = !panel.show_folders;
        }
    }
    if one_row {
        let path_rect = next(path_w);
        path(ui, path_rect, row.min.y, panel, count);
    }
    let add_rect = next(add_w);
    let id = Id::new("ab_add");
    if put(ui, add_rect, "add", add) {
        Popup::toggle(ui, id);
    }
    Popup::new(id, add_rect, MENU_W).show(ui, |ui| {
        ui.named("add", |ui| {
            for ty in CREATE_ENTRIES {
                if type_item(ui, icons, ty.map(BrowserKind::of_type), None) {
                    push_create_event(panel, ty, panel.current_folder.clone());
                }
            }
            ui.separator();
            let point = ui.cursor() + Vec2::new(18.0, BUTTON * 0.5);
            ui.name_next("Import…");
            let import = ui.menu_item("");
            if let Some(&icon) = icons.get("import") {
                paint_icon(ui, icon, point, 16.0, own_colors(false));
            }
            let style = ui.style();
            ui.painter().text(
                point + Vec2::new(14.0, -style.fonts.body * 0.625),
                "Import…",
                style.fonts.body,
                style.palette.text,
                None,
            );
            if import {
                panel.import_path = Some(String::new());
            }
        });
    });
    at(ui, next(search_w), "search", |ui| {
        let hint = if search_w < SEARCH_MIN_W {
            "Search"
        } else {
            "Search assets"
        };
        search_field(ui, "search", &mut panel.search_text, hint, search_w);
    });
    filter_menu(ui, next(filter_w), filter, &mut panel.type_filter, icons);

    let top = if one_row {
        row.min.y
    } else {
        row.min.y + BUTTON + ROW_GAP
    };
    let mut x = row.max.x - views_w;
    if !one_row {
        let mut path_row = row;
        path_row.max.x = x - GAP;
        path(ui, path_row, top, panel, count);
    }
    let mut next = |w: f32| {
        let rect = Rect::from_min_size(Pos2::new(x, top), Vec2::new(w, BUTTON));
        x += w + GAP;
        rect
    };
    if has_size {
        let height = ui.style().sizes.slider_height;
        let mut rect = next(SIZE_W);
        for (x, icon_size, name, value) in [
            (rect.min.x, 12.0, "Small tiles", 48.0),
            (rect.max.x - BUTTON, 18.0, "Large tiles", 192.0),
        ] {
            let end = Rect::from_min_size(Pos2::new(x, rect.min.y), Vec2::splat(BUTTON));
            ui.name_next(name);
            let (r, focus) = ui.interact_focusable(Id::new(name), end);
            let style = ui.style();
            if r.hovered {
                ui.painter().hovered_row(end, style.rounding.small, &style);
            }
            if focus {
                ui.painter()
                    .rect_stroke(end, style.rounding.small, 1.0, style.palette.focus_ring);
            }
            if let Some(&icon) = icons.get("grid-view") {
                paint_icon(ui, icon, end.center(), icon_size, own_colors(false));
            }
            ui.tooltip_for(end, name);
            if r.clicked {
                panel.grid_item_size = value;
            }
        }
        rect.min.x += BUTTON;
        rect.max.x -= BUTTON;
        rect.min.y += ((BUTTON - height) * 0.5).floor();
        at(ui, rect, "size", |ui| {
            ui.name_next("size");
            let slider = Slider::new(&mut panel.grid_item_size, 48.0..=192.0);
            let slider = slider.width(rect.width()).quiet().show(ui);
            if slider.hovered {
                ui.tooltip_for(
                    slider.rect,
                    &format!("Tile size · {:.0} px (48–192 px)", panel.grid_item_size),
                );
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
    let rescan = icon_button(icons, "refresh", "Look for changed files (F5)");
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
        _ if row.width() < 150.0 => String::new(),
        1 => "1 item".to_string(),
        count => format!("{} items", group_digits(count as u64)),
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
    if resp.hovered {
        ui.tooltip_for(rect, &path_name(path));
    }
    if resp.hovered && !selected {
        ui.painter().hovered_row(rect, style.rounding.small, &style);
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
fn filter_menu(
    ui: &mut Ui,
    rect: Rect,
    button: Button,
    filter: &mut Vec<BrowserKind>,
    icons: &HashMap<String, TextureId>,
) {
    let id = filter_menu_id();
    at(ui, rect, "filter", |ui| {
        ui.name_next("filter");
        if button.at(rect).show(ui).clicked {
            Popup::toggle(ui, id);
        }
        Popup::new(id, rect, MENU_W).show(ui, |ui| {
            ui.named("filter", |ui| {
                // Keep both the list's position and its scroll ID when the first
                // filter replaces the heading with the clear action.
                let top = ui.allocate(Vec2::new(ui.available_size().x, BUTTON));
                at(ui, top, "filter action", |ui| {
                    if filter.is_empty() {
                        ui.menu_group_header("Asset types");
                    } else if ui.menu_item("Clear filters") {
                        filter.clear();
                    }
                });
                ui.separator();
                // As high as the window at most. The menu finds the place for it.
                let room = ui.ctx().screen_rect().height() - MENU_TOP_H;
                let height = (BUTTON + 2.0) * BrowserKind::all().count() as f32;
                let list = ScrollArea::new(room.min(height)).inset(0.0).spacing(2.0);
                list.show(ui, |ui| {
                    for kind in BrowserKind::all() {
                        let mut on = filter.contains(&kind);
                        if type_item(ui, icons, Some(kind), Some(&mut on)) {
                            toggle(filter, kind);
                        }
                    }
                });
            });
        });
    });
}

fn toggle(filter: &mut Vec<BrowserKind>, kind: BrowserKind) {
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
    let mut height = 0.0;
    let more = |count: usize| FilterChip::new(format!("+{count} more")).active(true);
    let count = panel.type_filter.len();
    for (i, &kind) in panel.type_filter.iter().enumerate() {
        let chip = FilterChip::new(kind.name)
            .active(true)
            .dot(type_color(kind.ty))
            .removable();
        let size = chip.desired_size(ui);
        height = size.y;
        if to.x + size.x > row.max.x && to.x > row.min.x && rows < CHIP_ROWS {
            to = Pos2::new(row.min.x, to.y + height + CHIP_GAP);
            rows += 1;
        }
        let left = count - i;
        let after = match left {
            1 => 0.0,
            _ => CHIP_GAP + more(left - 1).desired_size(ui).x,
        };
        if rows == CHIP_ROWS && to.x + size.x + after > row.max.x {
            let chip = more(left);
            let rect = Rect::from_min_size(to, chip.desired_size(ui));
            let clicked = at(ui, rect, "more", |ui| {
                ui.name_next("more types");
                chip.show(ui).clicked
            });
            if clicked {
                Popup::toggle(ui, filter_menu_id());
            }
            break;
        }
        let rect = Rect::from_min_size(to, size);
        at(ui, rect, kind.name, |ui| {
            ui.named("types", |ui| {
                ui.name_next(kind.name);
                if chip.show(ui).clicked {
                    gone = Some(kind);
                }
            });
        });
        to.x += size.x + CHIP_GAP;
    }
    if let Some(kind) = gone {
        toggle(&mut panel.type_filter, kind);
    }
    to.y + height + ROW_GAP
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

fn import_destination(path: &Path, folder: &Path) -> Result<PathBuf, &'static str> {
    use super::asset_browser::{copy_destination, COPY_EXTENSIONS};
    if path.as_os_str().is_empty() {
        return Err("Choose a file to import");
    }
    if !path.is_file() {
        return Err(if path.is_dir() {
            "Choose a file, not a folder"
        } else {
            "File not found"
        });
    }
    if crate::engine::assets::import::is_source(&path.to_string_lossy()) {
        // The next dialog chooses which files to create from a model.
        return Ok(folder.to_owned());
    }
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    if !COPY_EXTENSIONS.contains(&ext.as_str()) {
        return Err("Unsupported file type");
    }
    copy_destination(path, folder).ok_or("Too many copies. Choose another folder")
}

/// Reuse the drop handler so model options and collision checks are identical.
pub(super) fn import_file(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    just_opened: bool,
) {
    let Some(input) = &mut panel.import_path else {
        return;
    };
    let root = panel.registry.root_path();
    let folder = root.join(&panel.current_folder);
    let mut close = false;
    let mut open = true;
    super::dialogs_crusty::dialog_window("Import Asset", 480.0)
        .open(&mut open)
        .show(ui, |ui| {
            let style = ui.style();
            let dim = style.palette.text_secondary;
            Label::new("Source file").color(dim).show(ui);
            let extensions = [
                super::asset_browser::COPY_EXTENSIONS,
                AssetType::Model.extensions(),
            ]
            .concat();
            ui.name_next("file");
            let out = PathField::new("import asset", input, Browse::Open("Assets", &extensions))
                .alone(just_opened)
                .show(ui);
            let path = PathBuf::from(input.trim().trim_matches('"'));
            let result = import_destination(&path, &folder);
            if let Err(why) = result.as_ref() {
                if !path.as_os_str().is_empty() {
                    let warning = super::theme::Palette::invariant_status().warning;
                    ui.painter().rect_stroke(
                        out.response.rect,
                        style.rounding.widget,
                        1.0,
                        warning,
                    );
                    ui.row(style.metrics.control_height, |ui| {
                        if let Some(icon) = icons.get("warning") {
                            let spot = ui.allocate(Vec2::splat(16.0));
                            paint_icon(ui, *icon, spot.center(), 16.0, warning);
                        }
                        Label::new(*why).color(warning).show(ui);
                    });
                }
            }
            let dest = result.as_deref().unwrap_or(&folder);
            let relative = dest.strip_prefix(root).unwrap_or(dest);
            let full = with_slashes(&Path::new("Content").join(relative));
            ui.row(style.metrics.control_height, |ui| {
                Label::new("Destination").color(dim).show(ui);
                let name = truncate_to_width(ui, &full, style.fonts.body, ui.available_size().x);
                let label = Label::new(name).wrap(false).show(ui);
                ui.tooltip_for(label.rect, &dest.display().to_string());
            });
            Label::new("You can also drop files on the Assets panel")
                .color(dim)
                .show(ui);
            ui.add_space(12.0);
            let import = Button::new("Import")
                .primary()
                .blocked(result.as_ref().err().copied());
            let clicked = ButtonBar::new()
                .right(Button::new("Cancel"))
                .right(import)
                .show(ui);
            close = clicked == Some(0)
                || out.cancelled
                || ui.ctx().input.key_pressed(crusty_gui::input::Key::Escape);
            if result.is_ok() && (out.submitted || clicked == Some(1)) {
                panel.events.push(AssetBrowserEvent::ImportFile { path });
                close = true;
            }
        });
    if close || !open {
        panel.import_path = None;
        ui.ctx_mut().clear_focus();
    }
}
