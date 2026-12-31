//! The field for a path of an asset: its picture, its name, which opens the list
//! to pick another one, and buttons for the asset browser. [`AssetSlot`] is the field
//! alone, for any panel; [`AssetField`] is a row of the Inspector with it.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::text::FontFamily;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, Note, Popup, ReadSlot, Tooltip, MIXED};

use super::asset_browser::{AssetBrowserPanel, AssetFilter};
use super::asset_browser_crusty::{type_color, DragAsset};
use super::icons::{own_colors, paint_icon};
use super::pick_list::{self, Pick, PickField, PickList, Picked, Picture, ROW_H, ROW_PAD};
use super::row_layout::{
    draw_label, icon_button, label_width, End, LabelOf, END_W, FIELD_H, GAP, ICON_BUTTON,
    LABEL_ABOVE_H,
};
use crate::engine::assets::asset_source::{file_name, with_slashes};
use crate::engine::assets::asset_type::AssetType;
use crate::engine::assets::import::{asset_label, split_clip};
use crate::engine::assets::AssetId;
use crate::engine::rendering::rendering_3d::mesh::PRIMITIVE_PATHS;

/// Of the tile with the picture.
const TILE: f32 = 44.0;
/// Between the tile and what is beside it.
const TILE_GAP: f32 = 6.0;
/// Of the picture of a kind in the tile.
const KIND: f32 = 28.0;
/// With less room than this for the name, the two keys are on a line of their own.
const LEAST_NAME: f32 = 128.0;
/// Between the name and the keys below it.
const LINE_GAP: f32 = 2.0;

/// The name of an asset as a field and a list show it: without the folders and the
/// ending, which the picture and the tooltip tell.
pub(super) fn asset_name(path: &str) -> &str {
    let file = file_name(path);
    match file.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => file,
    }
}

/// As people count: `wood 2` is before `wood 10`.
fn in_order(a: &str, b: &str) -> std::cmp::Ordering {
    fn parts(name: &str) -> Vec<(u64, String)> {
        let mut parts = Vec::new();
        let mut rest = name;
        while !rest.is_empty() {
            let words = rest
                .find(|c: char| c.is_ascii_digit())
                .unwrap_or(rest.len());
            let (text, after) = rest.split_at(words);
            let digits = after
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(after.len());
            let (number, after) = after.split_at(digits);
            // The text before the number, which counts first.
            parts.push((0, text.to_lowercase()));
            parts.push((number.parse().unwrap_or(0), String::new()));
            rest = after;
        }
        parts
    }
    parts(a).cmp(&parts(b)).then_with(|| a.cmp(b))
}

/// Where the parts of the field are.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Layout {
    /// The tile, the name and the keys in one line.
    Beside,
    /// The keys are below the name, at its right end.
    Below,
    /// Without a tile: the picture is in the field of the name, the keys are behind it.
    Compact,
}

impl Layout {
    fn height(self) -> f32 {
        match self {
            Self::Beside => TILE,
            Self::Below => FIELD_H + LINE_GAP + ICON_BUTTON,
            Self::Compact => FIELD_H,
        }
    }

    /// How far below the top the field of the name is.
    fn name_y(self) -> f32 {
        match self {
            Self::Beside => (TILE - FIELD_H) * 0.5,
            Self::Below | Self::Compact => 0.0,
        }
    }
}

/// The field of an asset without a row around it: the picture with the colour of the
/// type, the name that opens the list, and the buttons that take the selection of the
/// asset browser and show the asset there. It needs no entity, so settings, the mesh
/// editor and lists of assets use the same one.
///
/// ```ignore
/// let slot = AssetSlot {
///     is_compact: true,
///     ..AssetSlot::new(id, "Preview Mesh", &[AssetType::Mesh])
/// };
/// // In a `FormRow`: `.height(slot.height(ui, width))`.
/// if let Some(path) = slot.show(ui, &mesh, asset_browser, icons) {
///     mesh = path;
/// }
/// ```
pub(super) struct AssetSlot<'a> {
    pub id: Id,
    /// What a script calls the field. Its buttons and its list are below that name.
    pub name: &'a str,
    /// The first one gives the colour and the icon.
    pub types: &'a [AssetType],
    pub can_be_none: bool,
    /// It stands for several that are not the same.
    pub mixed: bool,
    /// What the tooltip says below "Mixed".
    pub more: &'a str,
    /// One line of the height of a control, for a list of them.
    pub is_compact: bool,
    /// The row that it is in has the picture.
    pub has_no_picture: bool,
    /// A row of a window with settings: the name and its list, without a picture and without
    /// keys. The asset browser is behind that window, so there is nothing to take or to show.
    pub in_window: bool,
    /// It shows the asset and changes nothing: no list and no buttons.
    pub is_read_only: bool,
    /// It has none of its own: what is shown is that of the parent, which is called this.
    /// Another one can be picked.
    pub parent: Option<&'a str>,
    /// The pictures of the assets in a window of its own, whose ids are not those of
    /// the main window.
    pub window_thumbs: Option<&'a HashMap<AssetId, TextureId>>,
    /// It ends where the fields of the rows around it do, which have a reset arrow behind them.
    pub ends_like_rows: bool,
    /// What an empty reference means, e.g. automatic preview selection.
    pub empty_label: &'a str,
    /// Behind the name, gray: what this one is among others.
    pub note: Option<&'a str>,
    /// The list alone, without the two keys: a cell of a table, whose row has them in its menu.
    pub is_bare: bool,
    /// Without the key that shows the file in the asset browser: a menu has it.
    pub no_locate: bool,
}

impl<'a> AssetSlot<'a> {
    pub fn new(id: Id, name: &'a str, types: &'a [AssetType]) -> Self {
        Self {
            id,
            name,
            types,
            can_be_none: true,
            mixed: false,
            more: "",
            is_compact: false,
            has_no_picture: false,
            in_window: false,
            is_read_only: false,
            parent: None,
            window_thumbs: None,
            ends_like_rows: false,
            empty_label: "None",
            note: None,
            is_bare: false,
            no_locate: false,
        }
    }

    /// Whatever is set in it: nothing moves when that changes.
    fn layout(&self, width: f32) -> Layout {
        if self.is_compact {
            return Layout::Compact;
        }
        let name = width - TILE - TILE_GAP - GAP - self.buttons_width();
        match name >= LEAST_NAME {
            true => Layout::Beside,
            false => Layout::Below,
        }
    }

    /// How high it is with this much room.
    pub fn height(&self, width: f32) -> f32 {
        self.layout(width).height()
    }

    fn has_keys(&self) -> bool {
        !(self.is_read_only || self.in_window || self.is_bare)
    }

    /// The eyedropper and the key that shows the asset.
    fn buttons_width(&self) -> f32 {
        keys_width(!self.no_locate)
    }

    /// At the cursor, as wide as the room there. Returns the path that the user chose,
    /// which is empty for none.
    pub fn show(
        self,
        ui: &mut Ui,
        path: &str,
        asset_browser: &mut AssetBrowserPanel,
        icons: &HashMap<String, TextureId>,
    ) -> Option<String> {
        let end = if self.ends_like_rows { END_W } else { 0.0 };
        let width = (ui.available_size().x - end).max(0.0);
        let rect = ui.allocate(Vec2::new(width, self.height(width)));
        self.draw(ui, rect, path, asset_browser, icons)
    }

    fn draw(
        self,
        ui: &mut Ui,
        rect: Rect,
        path: &str,
        asset_browser: &mut AssetBrowserPanel,
        icons: &HashMap<String, TextureId>,
    ) -> Option<String> {
        let (pid, allowed_types) = (self.id, self.types);
        let path = if self.mixed { "" } else { path };
        let style = ui.style();
        let status = super::theme::Palette::invariant_status();
        let primary_type = allowed_types[0];
        let tcol = type_color(primary_type);
        let type_icon = icons.get(primary_type.icon()).copied();
        let layout = self.layout(rect.width());

        // Resolve the current reference. A clip of a model is `file#clip`.
        let (source, clip) = split_clip(path);
        let is_primitive = PRIMITIVE_PATHS.contains(&path);
        let meta = if path.is_empty() || is_primitive {
            None
        } else {
            asset_browser
                .registry
                .get_by_path(std::path::Path::new(source))
                .cloned()
        };
        let missing = !path.is_empty() && !is_primitive && meta.is_none();
        // Asked of the cache also for another window: that makes the picture.
        let main_thumb = meta
            .as_ref()
            .and_then(|m| asset_browser.thumbnails.crusty_texture_id(m));
        let thumb_tex = match (self.window_thumbs, &meta) {
            (Some(thumbs), Some(meta)) => thumbs.get(&meta.id).copied(),
            _ => main_thumb,
        };
        // The picture of the file is the model, which does not show the clip.
        let thumb_tex = thumb_tex.filter(|_| clip.is_none());
        let icon = type_icon.filter(|_| !path.is_empty());

        // One that does nothing is not there.
        let can_locate = !self.no_locate && meta.is_some();
        // At the right end in all, so that they are below each other in a panel.
        let keys_y = match layout {
            Layout::Below => rect.min.y + FIELD_H + LINE_GAP,
            _ => rect.center().y - ICON_BUTTON * 0.5,
        };
        let buttons = Pos2::new(rect.max.x - keys_width(can_locate), keys_y);
        let tile = Rect::from_min_size(rect.min, Vec2::splat(TILE));
        let name_x = match layout {
            Layout::Compact => rect.min.x,
            _ => tile.max.x + TILE_GAP,
        };
        let name_end = match layout != Layout::Below && self.has_keys() {
            true => buttons.x - GAP,
            false => rect.max.x,
        };
        let name_at = Pos2::new(name_x, rect.min.y + layout.name_y());
        let name_size = Vec2::new((name_end - name_x).max(0.0), FIELD_H);
        let name_rect = Rect::from_min_size(name_at, name_size);

        if layout != Layout::Compact {
            let palette = style.palette;
            ui.painter().rect_filled(tile, 3.0, palette.window);
            ui.painter().rect_stroke(tile, 3.0, 1.0, palette.stroke);
            let inner = Rect::from_min_max(
                Pos2::new(tile.min.x + 1.0, tile.min.y + 1.0),
                Pos2::new(tile.max.x - 1.0, tile.max.y - 1.0),
            );
            if let Some(texture) = thumb_tex {
                ui.ctx_mut().paint.push(PaintCmd::Image {
                    rect: inner,
                    uv_min: Pos2::new(0.0, 0.0),
                    uv_max: Pos2::new(1.0, 1.0),
                    tint: Color::WHITE,
                    texture,
                });
                // A dark one is a picture, too, and no empty frame.
                let edge = palette.stroke_strong;
                ui.painter().rect_stroke(inner, 2.0, 1.0, edge);
            } else if let Some(icon) = type_icon {
                // Dim where nothing is set, which says what can be.
                let is_dim = missing || path.is_empty();
                paint_icon(ui, icon, tile.center(), KIND, own_colors(is_dim));
            }
            if !path.is_empty() {
                let edge = Rect::from_min_max(
                    Pos2::new(inner.min.x, tile.max.y - 3.0),
                    Pos2::new(inner.max.x, tile.max.y - 1.0),
                );
                ui.painter().rect_filled(edge, 0.0, tcol);
            }
            if missing {
                let at = Pos2::new(tile.max.x - 7.0, tile.min.y + 7.0);
                ui.painter().circle_filled(at, 3.5, status.error);
            }
        }

        // The name opens the list: `Mesh Renderer/Mesh`, with the buttons and the
        // list's rows under it.
        let shown = clip.unwrap_or(asset_name(path));
        let (text, color) = match shown {
            "" if self.mixed => (MIXED, style.palette.text_secondary),
            "" => (self.empty_label, style.palette.text_secondary),
            name if missing => (name, status.error),
            name => (name, style.palette.text),
        };
        if self.is_read_only {
            // It has no keys, and is where the name is while it can be changed.
            let slot = name_rect;
            let icon = icon.filter(|_| layout == Layout::Compact);
            ReadSlot::new(text)
                .color(color)
                .icon(icon.filter(|_| !self.in_window))
                .show_in(ui, slot);
            ui.name_next(self.name);
            if let Some(node) = ui.record(pid.with("read"), WidgetKind::Label, "", slot) {
                node.text = path.into();
            }
            let title = match self.parent {
                Some(parent) => format!("{text}\nFrom {parent}. Open the parent to change it"),
                None => shown.to_string(),
            };
            if !title.is_empty() {
                Tooltip::new(title).path(path).show_for(ui, rect);
            }
            return None;
        }
        let picture = Picture::Framed {
            image: thumb_tex,
            icon,
            color: tcol,
        };
        let field = PickField {
            id: pid,
            rect: name_rect,
            name: self.name,
            script_value: if self.mixed { MIXED } else { path },
            shown: text,
            color,
            picture: (layout == Layout::Compact && !path.is_empty())
                .then_some(picture)
                .filter(|_| !self.in_window && !self.has_no_picture),
            note: match (missing, self.parent) {
                (true, _) => Some("missing"),
                (false, Some(_)) => Some("inherited"),
                (false, None) => self.note,
            },
            waits: false,
        };
        field.show(ui);
        ui.is_the_field(name_rect);
        if self.mixed && !Popup::is_open(ui, pid) {
            show_tooltip_for(ui, name_rect, &format!("{MIXED}\n{}", self.more));
        }
        if !path.is_empty() && !Popup::is_open(ui, pid) {
            // The name has no folders and no ending: here is all of it.
            let title = match missing {
                true => format!("{shown} is missing"),
                false => shown.to_string(),
            };
            let title = match self.parent {
                Some(parent) => format!("{title}, from {parent}. Pick another one for this one"),
                None => title,
            };
            Tooltip::new(title).path(path).show_for(ui, name_rect);
        }

        let browser_pick = asset_browser
            .selection
            .primary()
            .and_then(|id| asset_browser.registry.get(id))
            .filter(|m| !self.in_window && asset_browser.registry.can_be_picked(m, allowed_types))
            .map(|m| with_slashes(&m.path));
        let mut chosen = None;
        // One that fits can be dropped anywhere on the field.
        let fits = |asset: &DragAsset| allowed_types.contains(&asset.asset_type);
        let dragged = ui.ctx().dnd.peek::<DragAsset>().is_some_and(fits);
        if dragged && ui.dnd_hovering::<DragAsset>(rect) {
            let edge = style.palette.accent_active;
            ui.painter().rect_stroke(rect, 3.0, 1.0, edge);
        }
        if let Some(asset) = ui.dnd_drop_target::<DragAsset>(rect).filter(|a| fits(a)) {
            chosen = Some(with_slashes(&asset.path));
        }
        let no_room = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        let mut place = buttons;
        let mut button = |ui: &mut Ui, key: &str, tip: &str, icon: &str| {
            let at = Rect::from_min_size(place, Vec2::splat(ICON_BUTTON));
            place.x += ICON_BUTTON + GAP;
            let button = icon_button(ui, icons.get(icon).copied(), tip).at(at);
            let across = Direction::LeftToRight;
            let (clicked, _) = ui.run_at(at, across, pid.with(key), no_room, |ui| {
                ui.named(self.name, |ui| {
                    ui.name_next(key);
                    button.show(ui).clicked
                })
            });
            clicked
        };
        if self.has_keys() {
            let tip = match &browser_pick {
                Some(pick) => format!("Use {} from Assets", asset_name(pick)),
                None => format!(
                    "Pick in Assets\nSelect {} there, then click here again.",
                    a(primary_type)
                ),
            };
            if button(ui, "use selection", &tip, "eyedropper") {
                if browser_pick.is_none() {
                    asset_browser.show_panel();
                }
                chosen = browser_pick;
            }
        }
        if let Some(meta) = meta.filter(|_| self.has_keys() && can_locate) {
            if button(ui, "locate", "Show in Assets", "locate") {
                asset_browser.show_asset(meta.id);
            }
        }

        // Picker popover (E3): search + type chip, list, actions, mono footer.
        if Popup::is_open(ui, pid) {
            let current = (!self.mixed).then_some(path);
            let picked = ui.named(self.name, |ui| {
                asset_picker(
                    ui,
                    pid,
                    current,
                    self.can_be_none,
                    allowed_types,
                    asset_browser,
                    icons,
                    // Below all of the slot: the list covers no part of its tile.
                    Rect::from_min_max(Pos2::new(name_rect.min.x, rect.min.y), rect.max),
                    self.window_thumbs,
                )
            });
            chosen = picked.or(chosen);
        }
        chosen
    }
}

/// Of the two keys behind a name, or of the eyedropper alone.
fn keys_width(can_locate: bool) -> f32 {
    match can_locate {
        true => 2.0 * ICON_BUTTON + GAP,
        false => ICON_BUTTON,
    }
}

/// The row of an asset in the Inspector: the label, the [`AssetSlot`], and the way back
/// at its end. With nothing in it, or with several that are not the same, it is a row like
/// every other. The picture, and the label above where there is no room, come with an asset.
pub(super) struct AssetField<'a> {
    pub id: Id,
    pub label: &'a str,
    pub help: &'a str,
    /// See [`LabelOf::mark`].
    pub mark: &'a str,
    /// Below the help, small.
    pub more: &'a str,
    /// How much further right the label begins.
    pub indent: f32,
    /// The first one gives the colour and the icon.
    pub types: &'a [AssetType],
    pub can_be_none: bool,
    /// It stands for several that are not the same.
    pub mixed: bool,
    /// It is not the default, or not that of the prefab.
    pub is_changed: bool,
    /// See [`AssetSlot::no_locate`].
    pub no_locate: bool,
    /// See [`AssetSlot::is_read_only`].
    pub is_read_only: bool,
    /// See [`AssetSlot::parent`].
    pub parent: Option<&'a str>,
    /// See [`AssetSlot::window_thumbs`].
    pub window_thumbs: Option<&'a HashMap<AssetId, TextureId>>,
    pub end: Option<End<'a>>,
    /// How many objects the row stands for, which the button at the end says.
    pub count: usize,
    /// The button at the end is there while the pointer is in the row.
    pub is_quiet_end: bool,
    /// What is wrong with it: an edge around the field, and the words below it.
    pub warning: Option<&'a str>,
}

impl<'a> AssetField<'a> {
    pub fn new(id: Id, label: &'a str, types: &'a [AssetType]) -> Self {
        Self {
            id,
            label,
            help: "",
            mark: "",
            more: "",
            indent: 0.0,
            types,
            can_be_none: true,
            mixed: false,
            is_changed: false,
            no_locate: false,
            is_read_only: false,
            parent: None,
            window_thumbs: None,
            end: None,
            count: 1,
            is_quiet_end: false,
            warning: None,
        }
    }

    /// The label is above the slot where the column is too narrow for all of it in one line.
    fn label_above(&self, width: f32, path: &str) -> f32 {
        let beside = width - label_width(width) - END_W;
        match self.slot(path).layout(beside) {
            Layout::Below => LABEL_ABOVE_H,
            _ => 0.0,
        }
    }

    /// The line of the name in a row that is this wide and shows `path`, from the top of the
    /// row: for a button at its end.
    pub fn line(&self, width: f32, path: &str) -> Rect {
        let above = self.label_above(width, path);
        let room = match above > 0.0 {
            true => width - self.indent - END_W,
            false => width - label_width(width) - END_W,
        };
        let y = above + self.slot(path).layout(room).name_y();
        Rect::from_min_size(Pos2::new(0.0, y), Vec2::new(width, FIELD_H))
    }

    fn slot(&self, path: &str) -> AssetSlot<'a> {
        AssetSlot {
            is_compact: self.mixed || path.is_empty(),
            can_be_none: self.can_be_none,
            mixed: self.mixed,
            more: self.more,
            no_locate: self.no_locate,
            is_read_only: self.is_read_only,
            parent: self.parent,
            window_thumbs: self.window_thumbs,
            ..AssetSlot::new(self.id, self.label, self.types)
        }
    }

    /// Returns whether the button at the end was clicked, and the path that the user chose.
    pub fn show(
        self,
        ui: &mut Ui,
        path: &str,
        asset_browser: &mut AssetBrowserPanel,
        icons: &HashMap<String, TextureId>,
    ) -> (bool, Option<String>) {
        let slot = self.slot(path);
        let is_compact = slot.is_compact;
        let width = ui.available_size().x;
        let column = label_width(width);
        let above = self.label_above(width, path);
        // Where the field starts, and the room of the label.
        let (label_w, label_room) = match above > 0.0 {
            true => (self.indent, width - self.indent - END_W),
            false => (column, column - self.indent),
        };
        let room = (width - label_w - END_W).max(0.0);
        let row = ui.allocate(Vec2::new(width, above + slot.height(room)));
        // That of the name, for all that is beside it.
        let line = self.line(width, path).translate(row.min.to_vec2());
        let label_y = if above > 0.0 { row.min.y } else { line.min.y };
        let name = Pos2::new(row.min.x + self.indent, label_y);
        let name = Rect::from_min_max(name, row.max);
        let about = LabelOf {
            text: self.label,
            help: self.help,
            mark: self.mark,
            more: self.more,
            is_changed: self.is_changed,
            ..Default::default()
        };
        draw_label(ui, name, row, about, label_room);
        let (label, pid) = (self.label, self.id);
        let is_shown = !self.is_quiet_end || ui.contains_pointer(row);
        let show = |end: End<'_>| {
            let tip = end.tip_for(label, self.count);
            ui.named(label, |ui| {
                end.show_with(ui, pid, line, icons, tip, is_shown)
            })
        };
        let clicked = self.end.is_some_and(show);
        let at = Rect::from_min_size(
            Pos2::new(row.min.x + label_w, row.min.y + above),
            Vec2::new(room, row.height() - above),
        );
        let no_room = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        let down = Direction::TopDown;
        let (chosen, _) = ui.run_at(at, down, pid.with("slot"), no_room, |ui| {
            slot.show(ui, path, asset_browser, icons)
        });
        if let Some(why) = self.warning {
            let style = ui.style();
            ui.painter().warning_edge(at, &style);
            let below = Rect::from_min_size(
                Pos2::new(at.min.x, row.max.y + GAP),
                Vec2::new(row.max.x - at.min.x, 0.0),
            );
            let (_, used) = ui.run_at(below, down, pid.with("warning"), no_room, |ui| {
                ui.named(label, |ui| Note::new(why).warning().show(ui))
            });
            ui.allocate(Vec2::new(width, used.height()));
        }
        if !is_compact {
            // Apart from the next tile.
            ui.add_space(4.0);
        }
        (clicked, chosen)
    }
}

/// `a sound`, `an animation`.
fn a(ty: AssetType) -> String {
    let name = ty.display_name().to_lowercase();
    let article = match name.starts_with(['a', 'e', 'i', 'o', 'u']) {
        true => "an",
        false => "a",
    };
    format!("{article} {name}")
}

/// The list of the assets, what can be done with the reference, and how many
/// assets there are. `current` is `None` for several that are not the same. Returns the
/// path that the user chose.
pub(super) fn asset_picker(
    ui: &mut Ui,
    id: Id,
    current: Option<&str>,
    can_be_none: bool,
    allowed_types: &[AssetType],
    asset_browser: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    anchor: Rect,
    window_thumbs: Option<&HashMap<AssetId, TextureId>>,
) -> Option<String> {
    let ty = allowed_types[0];
    let color = type_color(ty);
    let icon = icons.get(ty.icon()).copied();
    let is_mesh = |ty| matches!(ty, &AssetType::Mesh | &AssetType::Model);
    let primitives = match allowed_types.iter().any(is_mesh) {
        true => PRIMITIVE_PATHS,
        false => &[],
    };
    let registry = &asset_browser.registry;
    let mut assets = registry.query(&AssetFilter {
        asset_types: Some(allowed_types.to_vec()),
        include_subfolders: true,
        ..Default::default()
    });
    assets.retain(|asset| registry.can_be_picked(asset, allowed_types));
    assets.sort_by(|a, b| in_order(&a.display_name, &b.display_name));
    let pick = |path: String, name: &str, words, image| Pick {
        name: name.into(),
        note: None,
        picture: Picture::Framed { image, icon, color },
        widget: path.clone(),
        words,
        key: path,
        group: String::new(),
        blocked: None,
    };
    let primitives = primitives
        .iter()
        .map(|path| (path.to_string(), file_name(path)))
        .map(|(path, name)| pick(path.clone(), name, path, None));
    let assets = assets.into_iter().map(|asset| {
        let image = asset_browser.thumbnails.crusty_texture_id(asset);
        let image = window_thumbs.map_or(image, |thumbs| thumbs.get(&asset.id).copied());
        let words = format!("{}\n{}", asset.filename(), asset.tags.join("\n"));
        pick(with_slashes(&asset.path), &asset.display_name, words, image)
    });
    let mut picks: Vec<_> = primitives.chain(assets).collect();
    if ty == AssetType::Animation {
        // The clips inside models, which have no file of their own.
        let clips = registry.clip_names().into_iter();
        let clips = clips.filter(|path| split_clip(path).1.is_some());
        picks.extend(clips.map(|path| pick(path.clone(), asset_label(&path), path.clone(), None)));
    }

    let mut chosen = None;
    let path = current.filter(|path| !path.is_empty());
    let paste = asset_browser.copied_reference.clone();
    let clipboard = path.is_some() || paste.is_some();
    let mut popup = Popup::new(id, anchor, anchor.width().max(220.0));
    let rows = 10;
    if ty == AssetType::Material {
        let count = (picks.len() + usize::from(can_be_none)).min(rows);
        let tools = if clipboard { 124.0 } else { 72.0 };
        popup = popup.beside_if_tall(tools + count as f32 * ROW_H);
    }
    let list = PickList {
        id,
        anchor,
        nothing: can_be_none.then_some("None"),
        hint: &format!("Search {}", ty.plural()),
        empty: &format!("No {} yet", ty.plural()),
        mixed: current.is_none(),
        rows,
    };
    let picked = list.show_in(
        ui,
        popup,
        &picks,
        path.map(String::from).as_ref(),
        |ui, found| {
            if clipboard {
                ui.separator();
                let why = path.is_none().then_some("Nothing is set here");
                if action_row(ui, id.with("copy_ref"), "Copy Reference", why) {
                    asset_browser.copied_reference = path.map(String::from);
                }
                let why = paste.is_none().then_some("Copy a reference first");
                if action_row(ui, id.with("paste_ref"), "Paste Reference", why) {
                    chosen = paste;
                }
            }
            ui.separator();
            footer(ui, &format!("{found} of {} {}", picks.len(), ty.plural()));
        },
    );
    let picked = picked.map(|picked| match picked {
        Picked::This(path) => path,
        Picked::Nothing => String::new(),
    });
    let chosen = picked.or(chosen);
    if chosen.is_some() {
        Popup::close(ui, id);
    }
    chosen
}

/// A row below the list that does something. `blocked`: why it cannot now, which its
/// tooltip says.
pub(super) fn action_row(ui: &mut Ui, id: Id, label: &str, blocked: Option<&str>) -> bool {
    let enabled = blocked.is_none();
    let width = ui.available().width();
    let rect = ui.allocate(Vec2::new(width, ROW_H));
    ui.name_next(label);
    let resp = ui.interact(id, rect);
    if let Some(why) = blocked.filter(|_| resp.hovered) {
        show_tooltip_for(ui, rect, why);
    }
    if let Some(node) = ui.record(id, WidgetKind::MenuItem, label, rect) {
        node.enabled = enabled;
    }
    let style = ui.style();
    if resp.hovered && enabled {
        ui.painter().hovered_row(rect, 3.0, &style);
    }
    let color = match enabled {
        true => style.palette.text,
        false => style.palette.text_disabled,
    };
    pick_list::line_text(
        ui,
        rect.min.x + ROW_PAD,
        rect,
        width - 2.0 * ROW_PAD,
        label,
        color,
    );
    resp.clicked && enabled
}

/// How many there are, and the key that closes the list.
fn footer(ui: &mut Ui, count: &str) {
    let width = ui.available().width();
    let rect = ui.allocate(Vec2::new(width, 20.0));
    let style = ui.style();
    let (color, font, mono) = (
        style.palette.text_secondary,
        style.fonts.small,
        FontFamily::Mono,
    );
    let esc = "Esc closes";
    let size = ui.painter().measure_text_family(esc, font, None, mono);
    let y = rect.center().y - size.y * 0.5;
    let at = Pos2::new(rect.min.x + ROW_PAD, y);
    ui.painter().text_family(at, count, font, color, None, mono);
    let at = Pos2::new(rect.max.x - ROW_PAD - size.x, y);
    ui.painter().text_family(at, esc, font, color, None, mono);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_with_numbers_are_in_the_order_of_the_numbers() {
        let mut names = ["wood 10", "Stone", "wood 2", "19", "7", "wood"];
        names.sort_by(|a, b| in_order(a, b));
        assert_eq!(names, ["7", "19", "Stone", "wood", "wood 2", "wood 10"]);
    }

    #[test]
    fn the_slot_is_one_line_where_the_name_has_room() {
        let slot = AssetSlot::new(Id::new(""), "", &[AssetType::Mesh]);
        // The tile, the name, the two keys, and what is between them.
        let least = 44.0 + 6.0 + 128.0 + 4.0 + 48.0;
        assert_eq!(slot.layout(least), Layout::Beside);
        assert_eq!(slot.layout(least - 1.0), Layout::Below);
        assert_eq!((slot.height(least), slot.height(least - 1.0)), (44.0, 48.0));
        // What is only read has no keys, and nothing moves for that.
        let read = AssetSlot {
            is_read_only: true,
            ..slot
        };
        assert_eq!(read.layout(least - 1.0), Layout::Below);
    }

    #[test]
    fn a_row_with_no_picture_is_like_every_other() {
        let field = AssetField::new(Id::new(""), "", &[AssetType::Mesh]);
        // Narrow: with an asset the label is above the slot.
        let width = 280.0;
        assert_eq!(field.label_above(width, "a.mesh"), LABEL_ABOVE_H);
        let several = AssetField {
            mixed: true,
            ..AssetField::new(Id::new(""), "", &[AssetType::Mesh])
        };
        for (field, path) in [(field, ""), (several, "a.mesh")] {
            assert_eq!(field.label_above(width, path), 0.0);
            assert_eq!(field.line(width, path).min.y, 0.0);
            assert_eq!(field.slot(path).height(width), FIELD_H);
        }
    }

    #[test]
    fn a_name_has_no_folders_and_no_ending() {
        assert_eq!(asset_name("materials/floor.material"), "floor");
        assert_eq!(asset_name("models/Duck.red.glb"), "Duck.red");
        assert_eq!(asset_name("Cube"), "Cube");
        assert_eq!(asset_name(".hidden"), ".hidden");
        assert_eq!(asset_name(""), "");
    }
}
