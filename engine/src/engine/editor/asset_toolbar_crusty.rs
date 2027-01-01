//! The top of the content browser: search, filter, views, the path of the
//! folder, and a chip for each type that is filtered for.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{Button, FilterChip, Popup, ScrollArea, Slider};

use super::asset_browser::{AssetBrowserEvent, AssetBrowserPanel, BrowserKind, ViewMode};
use super::asset_browser_crusty::{
    path_name, picture_size_key, push_create_event, searches, truncate_to_width, type_color,
    type_item, PictureSize, CREATE_ENTRIES,
};
use super::icons::{own_colors, paint_icon};
use super::import_name::{is_old, NameRow};
use super::path_field::{content_folder, Browse, PathField};
use super::pick_list::line_text;
use super::search_field::{search_field, SEARCH_H};
use super::widgets::bar_button;
use crate::engine::assets::{
    asset_source::{folder_shown, CONTENT_NAME},
    AssetType,
};
use crate::engine::utils::clock;
use crusty_gui::widgets::{ButtonBar, FormRow, Note};

/// Left and right of the rows.
const INSET: f32 = 8.0;
const GAP: f32 = 6.0;
const ROW_GAP: f32 = 4.0;
const BUTTON: f32 = SEARCH_H;
const SEARCH_MIN_W: f32 = 120.0;
const SEARCH_MAX_W: f32 = 260.0;
const SIZE_W: f32 = 96.0;
const CRUMB_H: f32 = BUTTON;
/// Less is no use for the name of a folder.
const CRUMB_LEAST: f32 = 64.0;
const CHIP_GAP: f32 = 4.0;
/// More rows of chips would leave no room for the assets.
const CHIP_ROWS: usize = 2;
const MENU_W: f32 = 230.0;
/// What the menu has above its types, and around them.
const MENU_TOP_H: f32 = 56.0;
/// Without this much room the panel has no list of folders: their names would be cut to
/// two letters. The path above the assets is still there.
pub(super) const FOLDERS_MIN_W: f32 = 320.0;

/// Draws all of it from the top of `ui` on, `counts` saying what is shown below: whole, and short
/// for where that has no room.
pub(super) fn asset_toolbar(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    counts: &[String; 2],
) {
    let area = ui.available();
    let row = Rect::from_min_max(
        Pos2::new(area.min.x + INSET, area.min.y + ROW_GAP),
        Pos2::new((area.max.x - INSET).max(area.min.x + INSET), area.max.y),
    );
    let (y, inline) = tools(ui, row, panel, icons, counts);
    let mut y = y + ROW_GAP;
    if !inline && chips_fit_below(row, y) {
        y = chips(ui, row, y, panel);
    }
    ui.add_space(y - area.min.y);
    ui.separator();
}

/// Whether the chips of the types have room from `y` on, and the assets below them.
fn chips_fit_below(row: Rect, y: f32) -> bool {
    row.max.y - y > 115.0
}

/// Under this width the search has a row of its own.
const OWN_SEARCH_W: f32 = 280.0;

/// How the room of the tools is shared.
#[derive(Clone, Copy)]
struct Layout {
    one_row: bool,
    has_size: bool,
    /// The count, the slider and the keys of the views.
    views_w: f32,
    path_w: f32,
    /// What Add, the search and the filter have.
    left_w: f32,
}

impl Layout {
    fn new(width: f32, around_search: f32, views_w: f32, can_size: bool) -> Self {
        let one_row = width >= around_search + SEARCH_MIN_W + views_w + 165.0;
        let has_size = can_size && one_row && width >= 820.0;
        let views_w = views_w + if has_size { SIZE_W + 28.0 } else { 0.0 };
        let path_w = match one_row {
            true => {
                (width - around_search - views_w - SEARCH_MAX_W - GAP * 2.0).clamp(145.0, 240.0)
            }
            false => 0.0,
        };
        let left_w = match one_row {
            true => width - views_w - path_w - GAP * 2.0,
            false => width,
        };
        Self {
            one_row,
            has_size,
            views_w,
            path_w,
            left_w,
        }
    }
}

/// Search and filter on the left, views on the right, or below when the panel is too
/// narrow for both. Returns where they end.
fn tools(
    ui: &mut Ui,
    row: Rect,
    panel: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    [count_text, short_count]: &[String; 2],
) -> (f32, bool) {
    let width = row.width();
    // Keep an open menu anchored when the first check adds the count.
    let widest = bar_button(None, "Filter (99)").caret();
    let filter_w = widest.desired_size(ui).x;
    let add = Button::add(
        ui,
        if width + INSET * 2.0 < 240.0 {
            ""
        } else {
            "Add"
        },
    )
    .tooltip("Create or import an asset");
    let add_w = add.desired_size(ui).x;
    let views_w = 2.0 * BUTTON + GAP;
    let has_room = width + INSET * 2.0 >= FOLDERS_MIN_W;
    // At the side of the window the search has a row of its own, and all of it.
    let own_search = width + INSET * 2.0 < OWN_SEARCH_W;
    let around_search = add_w + filter_w + GAP * 2.0 + if has_room { BUTTON + GAP } else { 0.0 };
    let style = ui.style();
    let picture = ui
        .ctx()
        .memory
        .data_get::<PictureSize>(picture_size_key())
        .copied();
    let can_size = panel.view_mode == ViewMode::Grid;
    let font = style.fonts.body;
    let count_size = ui.painter().measure_text(count_text, font, None);
    let count_w = count_size.x.max(64.0) + GAP;
    let layout = |count_w: f32| Layout::new(width, around_search, views_w + count_w, can_size);
    // The count is the first to go: before the search gets smaller.
    let with_count = layout(count_w);
    let has_count = match layout(0.0).one_row {
        true => {
            let room = around_search + SEARCH_MAX_W + 2.0 * GAP;
            with_count.one_row && with_count.left_w >= room
        }
        false => width >= views_w + 160.0,
    };
    let count_w = if has_count { count_w } else { 0.0 };
    let Layout {
        one_row,
        has_size,
        views_w,
        path_w,
        left_w,
    } = layout(count_w);
    let search_w = match own_search {
        true => width,
        false => (left_w - around_search).clamp(40.0, SEARCH_MAX_W),
    };
    let mut x = row.min.x;
    let mut next = |w: f32| {
        let rect = Rect::from_min_size(Pos2::new(x, row.min.y), Vec2::new(w, BUTTON));
        x += w + GAP;
        rect
    };
    let folder_rect = has_room.then(|| next(BUTTON));
    if one_row {
        let path_rect = next(path_w);
        path(ui, path_rect, row.min.y, panel);
    }
    let add_rect = next(add_w);
    let id = Id::new("ab_add");
    let add = add.open(Popup::is_open(ui, id));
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
    let search_rect = match own_search {
        true => Rect::from_min_size(
            Pos2::new(row.min.x, row.min.y + BUTTON + ROW_GAP),
            Vec2::new(width, BUTTON),
        ),
        false => next(search_w),
    };
    at(ui, search_rect, "search", |ui| {
        let hint = if search_w < 150.0 {
            "Search"
        } else {
            "Search all assets"
        };
        let id = search_field(ui, "search", &mut panel.search_text, hint, search_w);
        panel.search_id = Some(id);
    });
    let filter_rect = next(filter_w);
    let chip_space = Rect::from_min_max(
        Pos2::new(filter_rect.max.x + GAP, row.min.y),
        Pos2::new(row.max.x - views_w - GAP, row.min.y + BUTTON),
    );
    let needed = panel
        .type_filter
        .iter()
        .map(|kind| filter_chip(*kind).desired_size(ui).x + CHIP_GAP)
        .sum::<f32>();
    let inline = one_row && chip_space.width() >= needed;
    let top = match (one_row, own_search) {
        (true, _) => row.min.y,
        (false, false) => row.min.y + BUTTON + ROW_GAP,
        (false, true) => row.min.y + 2.0 * (BUTTON + ROW_GAP),
    };
    // The types are told once: by their chips, or by their number where those have no room.
    let has_chips = inline || chips_fit_below(row, top + BUTTON + ROW_GAP);
    let title = match panel.type_filter.len() {
        n if n > 0 && !has_chips => format!("Filter ({n})"),
        _ => "Filter".to_string(),
    };
    let filter = bar_button(None, &title)
        .caret()
        .tooltip("Filter by asset type");
    filter_menu(ui, filter_rect, filter, &mut panel.type_filter, icons);
    if inline {
        chips(ui, chip_space, row.min.y, panel);
    }

    let mut x = row.max.x - views_w;
    if !one_row {
        let mut path_row = row;
        path_row.max.x = if own_search { row.max.x } else { x - GAP };
        if own_search {
            // Their number has room behind the path alone.
            let whole = ui.painter().measure_text(count_text, font, None).x;
            let text = match whole + CRUMB_LEAST <= width {
                true => count_text,
                false => short_count,
            };
            let size = ui.painter().measure_text(text, font, None);
            let end = path_row.max.x - 4.0;
            path_row.max.x = end - size.x - GAP;
            let at = Pos2::new(end - size.x, top + (CRUMB_H - size.y) * 0.5);
            let color = style.palette.text_secondary;
            ui.painter().text(at, text, font, color, None);
        }
        path(ui, path_row, top, panel);
    }
    // With a row for the search, the views are beside Add and Filter.
    let views_top = if own_search { row.min.y } else { top };
    let mut next = |w: f32| {
        let rect = Rect::from_min_size(Pos2::new(x, views_top), Vec2::new(w, BUTTON));
        x += w + GAP;
        rect
    };
    if count_w > 0.0 {
        let place = next(count_w - GAP);
        let point = Pos2::new(
            place.max.x - count_size.x - 4.0,
            place.center().y - count_size.y * 0.5,
        );
        let color = style.palette.text_secondary;
        ui.painter().text(point, count_text, font, color, None);
    }
    if has_size {
        let mut rect = next(SIZE_W + 22.0);
        rect.min.x += 10.0;
        let x = rect.max.x - 3.0;
        ui.painter().line_segment(
            Pos2::new(x, rect.min.y + 3.0),
            Pos2::new(x, rect.max.y - 3.0),
            1.0,
            style.palette.stroke,
        );
        rect.max.x -= 12.0;
        rect.min.y += ((BUTTON - style.sizes.slider_height) * 0.5).floor();
        at(ui, rect, "size", |ui| {
            ui.name_next("size");
            let slider = Slider::new(&mut panel.grid_item_size, 48.0..=192.0)
                .width(SIZE_W)
                .quiet()
                .show(ui);
            let size = picture.map_or(panel.grid_item_size, |it| it.0);
            ui.tooltip_for(slider.rect, &format!("Tile size\n{size:.0} px"));
        });
    }
    ui.tab_group("asset views", |ui| {
        if let Some(rect) = folder_rect {
            let folders = icon_button(icons, "tree-view", "Folders").toggled(panel.show_folders);
            if put(ui, rect, "toggle folders", folders) {
                panel.show_folders = !panel.show_folders;
            }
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
    });
    (top + BUTTON, inline)
}

/// The folders down to the one that is shown, or that it is what a search found. Of a path
/// that is too long the first ones are left out, behind "…". Returns where it ends.
fn path(ui: &mut Ui, row: Rect, y: f32, panel: &mut AssetBrowserPanel) -> f32 {
    let style = ui.style();
    let (small, dim) = (style.fonts.small, style.palette.text_secondary);
    if searches(panel) {
        // The folder is still the one that is open when the search ends.
        let line = Rect::from_min_size(Pos2::new(row.min.x, y), Vec2::new(row.width(), CRUMB_H));
        let says = format!("Results in {CONTENT_NAME}");
        let id = Id::new("ab_results");
        ui.name_next("results");
        ui.record(id, WidgetKind::Label, &says, line);
        let at = line.min.x + CRUMB_PAD;
        line_text(ui, at, line, line.width(), &says, style.palette.text);
        return y + CRUMB_H;
    }
    let current = panel.current_folder.clone();
    let mut folders: Vec<(String, PathBuf)> = current
        .ancestors()
        .map(|folder| {
            let name = folder.file_name().map(|name| name.to_string_lossy());
            let name = name.map_or(CONTENT_NAME.to_string(), |name| name.into_owned());
            (name, folder.to_path_buf())
        })
        .collect();
    folders.reverse();

    const SLASH_W: f32 = 8.0;
    let room = row.width();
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
        let button = button.open(Popup::is_open(ui, id));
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
                    } else if ui.menu_item("Clear Filters") {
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

fn filter_chip(kind: BrowserKind) -> FilterChip {
    FilterChip::new(kind.name)
        .active(true)
        .dot(type_color(kind.ty))
        .removable()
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
        let chip = filter_chip(kind);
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
    copy_destination(path, folder).ok_or("Unsupported file type")
}

fn import_folder(root: &Path, text: &str) -> Result<PathBuf, &'static str> {
    use crate::engine::assets::asset_source::folder_in_content;
    const OUTSIDE: &str = "Choose a folder inside Content";
    let relative = folder_in_content(text).ok_or(OUTSIDE)?;
    let folder = root.join(&relative);
    if !folder.is_dir() {
        return Err("Choose an existing folder in Content");
    }
    let base = root.canonicalize().map_err(|_| OUTSIDE)?;
    if !folder
        .canonicalize()
        .is_ok_and(|path| path.starts_with(base))
    {
        return Err(OUTSIDE);
    }
    Ok(relative.into())
}

/// Both warnings and the Import button use the same check, even on a frame
/// where typing changes one of the paths. It is made again after a moment: files come and go.
pub(super) struct ImportCheck {
    at: Instant,
    source: PathBuf,
    folder: String,
    folder_error: Option<&'static str>,
    result: Result<(PathBuf, PathBuf), &'static str>,
}

impl ImportCheck {
    fn check<'a>(last: &'a mut Option<Self>, root: &Path, path: &Path, folder: &str) -> &'a Self {
        if last
            .as_ref()
            .is_some_and(|it| it.source != path || it.folder != folder || is_old(it.at))
        {
            *last = None;
        }
        last.get_or_insert_with(|| {
            let relative = import_folder(root, folder);
            let folder_error = relative.as_ref().err().copied();
            let result = relative.and_then(|relative| {
                let dest = import_destination(path, &root.join(&relative))?;
                Ok((relative, dest))
            });
            Self {
                at: clock::now(),
                source: path.to_owned(),
                folder: folder.to_owned(),
                folder_error,
                result,
            }
        })
    }
}

/// Reuse the drop handler so model options and collision checks are identical.
pub(super) fn import_file(
    ui: &mut Ui,
    panel: &mut AssetBrowserPanel,
    just_opened: bool,
    icons: &HashMap<String, TextureId>,
) {
    let Some(input) = &mut panel.import_path else {
        return;
    };
    let root = panel.registry.root_path();
    if just_opened {
        panel.import_folder = folder_shown(&panel.current_folder.to_string_lossy());
        panel.import_name = None;
        panel.import_check = None;
        panel.replace = Default::default();
    }
    if panel.replace.pending.is_some() {
        if panel.replace.confirmed(ui, icons) {
            if let Some(review) = panel.replace.pending.take() {
                match review.copy() {
                    Ok(()) => {
                        panel.import_path = None;
                        panel.request_rescan();
                    }
                    Err(error) => panel.replace.error = Some(error.to_string()),
                }
            }
        }
        return;
    }
    let mut close = false;
    let mut open = true;
    let mut accepted = None;
    super::dialogs_crusty::dialog_window("Import Asset", 520.0)
        .open(&mut open)
        .show(ui, |ui| {
            let extensions = [
                super::asset_browser::COPY_EXTENSIONS,
                AssetType::Model.extensions(),
            ]
            .concat();
            let source = |text: &str| PathBuf::from(text.trim().trim_matches('"'));
            let path = source(input);
            let check =
                ImportCheck::check(&mut panel.import_check, root, &path, &panel.import_folder);
            let error = check
                .result
                .as_ref()
                .err()
                .copied()
                .filter(|_| check.folder_error.is_none() && !path.as_os_str().is_empty());
            let out = FormRow::new("Source file")
                .name("file")
                .label_width(110.0)
                .no_reset()
                .note(error.map(|why| Note::new(why).blocking(true)))
                .show(ui, |ui| {
                    PathField::new("import asset", input, Browse::Open("Assets", &extensions))
                        .relative_to(Path::new("."))
                        .whole_path()
                        .alone(just_opened)
                        .show(ui)
                })
                .inner;
            let error = check.folder_error;
            let folder = FormRow::new("Folder")
                .name("folder")
                .label_width(110.0)
                .no_reset()
                .note(error.map(|why| Note::new(why).blocking(true)))
                .help("A folder in Content")
                .show(ui, |ui| {
                    content_folder(ui, "import folder", &mut panel.import_folder)
                })
                .inner;
            let path = source(input);
            let check =
                ImportCheck::check(&mut panel.import_check, root, &path, &panel.import_folder);
            let mut result = check.result.clone();
            // A copy can be called something else. A model is named in the next dialog.
            let copy = result.as_ref().ok();
            let copy = copy.filter(|(relative, dest)| dest != &root.join(relative));
            let mut named = None;
            if let Some((relative, _)) = copy {
                let row = NameRow {
                    folder: &root.join(relative),
                    root,
                    replace: &mut panel.replace,
                    source: &path,
                    adopts: false,
                    label_w: 110.0,
                };
                match row.show(ui, &mut panel.import_name) {
                    Ok(name) => named = Some(name),
                    Err(why) => result = Err(why),
                }
            }
            ui.add_space(12.0);
            let model = crate::engine::assets::import::is_source(&path.to_string_lossy());
            let import = Button::new(if model { "Import…" } else { "Import" })
                .primary()
                .blocked(result.as_ref().err().copied());
            let clicked = ButtonBar::new()
                .right(Button::new("Cancel"))
                .right(import)
                .show(ui);
            close = clicked == Some(0)
                || out.cancelled
                || folder.cancelled
                || ui.ctx().input.key_pressed(crusty_gui::input::Key::Escape);
            if !close && result.is_ok() && (out.submitted || folder.submitted || clicked == Some(1))
            {
                // The folder may have been moved or replaced since the preview.
                panel.import_check = None;
                let check =
                    ImportCheck::check(&mut panel.import_check, root, &path, &panel.import_folder);
                if let Ok((relative, _)) = &check.result {
                    let folder = root.join(relative);
                    let replace = &mut panel.replace;
                    let is_free = |name: &String| replace.is_still_free(&folder, None, name);
                    if named.as_ref().is_none_or(is_free) {
                        accepted = Some((relative.clone(), path, named));
                        close = true;
                    }
                }
            }
        });
    if let Some((folder, path, name)) = accepted {
        // Both copy and model import use the browser's current folder.
        panel.navigate_to_folder(folder);
        let event = AssetBrowserEvent::ImportFile { path, name };
        panel.events.push(event);
    }
    if close || !open {
        panel.import_path = None;
        ui.ctx_mut().clear_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn import_stays_in_content_and_previews_the_new_name() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../content");
        assert!(import_folder(&root, "../content").is_err());
        assert!(import_folder(&root, "missing").is_err());
        assert_eq!(
            import_folder(&root, "Content").expect("root"),
            PathBuf::new()
        );
        let folder = import_folder(&root, "textures").expect("textures");
        assert_eq!(
            import_folder(&root, "Content/textures").expect("subfolder"),
            folder
        );
        let target = import_destination(&root.join("textures/sprite.png"), &root.join(folder))
            .expect("destination");
        assert_eq!(target, root.join("textures/sprite_1.png"));
    }
    /// Somebody else may write into the folder while the dialog is open. What it says it
    /// writes is what it writes, and nothing is called something else without a word.
    #[test]
    fn a_name_that_is_taken_meanwhile_is_not_accepted() {
        use super::super::panel_input_tests::Screen;
        let folder = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let content = folder.join("content");
        std::fs::create_dir_all(&content).unwrap();
        let source = folder.join("grass.png");
        std::fs::write(&source, "grass").unwrap();
        // Typed, and the usual one.
        for (name, file) in [(Some("moss"), "moss.png"), (None, "grass.png")] {
            for is_taken in [true, false] {
                let mut panel = AssetBrowserPanel::new(content.clone(), None);
                panel.import_path = Some(source.to_string_lossy().into_owned());
                panel.import_folder = "Content".into();
                panel.import_name = name.map(String::from);
                let Some(mut screen) = Screen::new(panel, |ui, _, panel, _| {
                    import_file(ui, panel, false, &Default::default());
                }) else {
                    return;
                };
                if is_taken {
                    std::fs::write(content.join(file), "another").unwrap();
                }
                screen.click("Import Asset/Import");
                let accepted = screen.state.events.drain().find_map(|event| match event {
                    AssetBrowserEvent::ImportFile { name, .. } => name,
                    _ => None,
                });
                assert_eq!(accepted.as_deref(), (!is_taken).then_some(file));
                assert_eq!(screen.state.import_path.is_some(), is_taken);
                let _ = std::fs::remove_file(content.join(file));
            }
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn import_paths_are_checked_once_per_choice() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(root.join("a")).unwrap();
        let file = root.join("image.png");
        std::fs::write(&file, "").unwrap();
        let mut last = None;
        let mut check = |path: &Path, folder| {
            ImportCheck::check(&mut last, &root, path, folder)
                .result
                .clone()
        };
        let first = check(&file, "a");
        std::fs::remove_file(&file).unwrap();
        assert_eq!(check(&file, "a"), first);
        assert_eq!(check(&file, "Content"), Err("File not found"));
        std::fs::write(&file, "").unwrap();
        std::thread::sleep(crate::engine::editor::import_name::CHECK_AGAIN);
        assert!(check(&file, "Content").is_ok(), "it has come");
        assert_eq!(check(&root, "Content"), Err("Choose a file, not a folder"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
