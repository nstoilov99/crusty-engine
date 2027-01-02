//! The field for a path of an asset: its picture, its name, which opens the list
//! to pick another one, and buttons for the asset browser. [`AssetSlot`] is the field
//! alone, for any panel; [`AssetField`] is a row of the Inspector with it.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, Note, Popup, ReadSlot, Tooltip, MIXED};

use super::asset_browser::{AssetBrowserPanel, AssetFilter, AssetRegistry};
use super::asset_browser_crusty::{type_color, DragAsset};
use super::icons::{own_colors, paint_icon, plain_kind};
use super::pick_list::{
    self, framed, Pick, PickField, PickList, Picked, Picture, FRAME, ROW_H, ROW_PAD,
};
use super::row_layout::{
    draw_label, icon_button, label_width, End, LabelOf, END_W, FIELD_H, GAP, ICON_BUTTON,
    LABEL_ABOVE_H,
};
use crate::engine::assets::asset_source::{file_name, with_slashes};
use crate::engine::assets::asset_type::AssetType;
use crate::engine::assets::import::{asset_label, split_clip};
use crate::engine::assets::AssetId;
use crate::engine::rendering::rendering_3d::mesh::PRIMITIVE_PATHS;

fn can_drop(registry: &AssetRegistry, asset: &DragAsset, types: &[AssetType]) -> bool {
    registry
        .get(asset.id)
        .is_some_and(|meta| meta.path == asset.path && registry.can_be_picked(meta, types))
}

/// Of the tile with the picture.
const TILE: f32 = 44.0;
/// Between the tile and what is beside it.
const TILE_GAP: f32 = 6.0;
/// Of the place of one of the keys behind a field.
pub(super) const KEY_W: f32 = ICON_BUTTON + GAP;
/// Of a field, beside its name: the chevron and the edges.
const AROUND_NAME: f32 = 24.0;
/// With less room for its name, a field has the label above it.
const LEAST_NAME_W: f32 = 120.0;
/// Of the picture of a kind in the tile.
const KIND: f32 = 28.0;
/// Of the picture of a map: what it looks like is what one picks it for.
const MAP_TILE: f32 = 40.0;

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

/// What one tells apart by its picture: it has a tile, and its label is above it. The others, a
/// map or a clip, are rows like every other.
fn has_picture(ty: AssetType) -> bool {
    use AssetType::{Material, Mesh, Model, Prefab};
    matches!(ty, Mesh | Model | Material | Prefab)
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
/// // In a `FormRow`: `.height(slot.height())`.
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
    /// One line of the height of a control also for what has a picture, for a list of them.
    pub is_compact: bool,
    /// A map of a material: as [`is_compact`](Self::is_compact), and still with a picture that
    /// shows what is in it.
    pub is_map: bool,
    /// The row that it is in has the picture.
    pub has_no_picture: bool,
    /// A row of a window with settings: the name and its list, without a picture and without
    /// keys. The asset browser is behind that window, so there is nothing to take or to show.
    pub in_window: bool,
    /// It is in the editor of a file, which has no scene to pick from: it has no eyedropper and no
    /// place for one.
    pub in_file: bool,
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
            is_map: false,
            has_no_picture: false,
            in_window: false,
            in_file: false,
            is_read_only: false,
            parent: None,
            window_thumbs: None,
            ends_like_rows: false,
            empty_label: "None",
            note: None,
            is_bare: false,
        }
    }

    /// Whatever is set in it: nothing moves when that changes.
    fn has_tile(&self) -> bool {
        self.is_map || !self.is_compact && has_picture(self.types[0])
    }

    /// Of the tile, if it has one.
    fn tile(&self) -> f32 {
        match self.is_map {
            true => MAP_TILE,
            false => TILE,
        }
    }

    pub fn height(&self) -> f32 {
        match self.has_tile() {
            true => self.tile(),
            false => FIELD_H,
        }
    }

    /// Whether it can show the asset in the asset browser.
    fn has_keys(&self) -> bool {
        !(self.in_window || self.is_bare)
    }

    /// One that cannot be changed can be found all the same.
    fn has_eyedropper(&self) -> bool {
        self.has_keys() && !self.is_read_only && !self.in_file
    }

    /// Of the places behind the edge of the field: first the key that takes what is selected in
    /// the asset browser, then the one that shows the asset there. One with nothing to do stays
    /// empty, so that they are below each other in all rows.
    fn keys_w(&self) -> f32 {
        match (self.has_keys(), self.in_file) {
            (false, _) => 0.0,
            (true, true) => KEY_W,
            (true, false) => 2.0 * KEY_W,
        }
    }

    /// What is left for the name in a field of this width.
    fn name_room(&self, width: f32) -> f32 {
        let picture = if self.has_tile() {
            self.tile() + TILE_GAP
        } else {
            FRAME + 8.0
        };
        width - self.keys_w() - picture - AROUND_NAME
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
        let rect = ui.allocate(Vec2::new(width, self.height()));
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
        let has_tile = self.has_tile();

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
        let locate = meta.as_ref().filter(|_| self.has_keys());
        let locate = locate.map(|meta| meta.id);
        let keys_y = rect.center().y - ICON_BUTTON * 0.5;
        let locate_at = Pos2::new(rect.max.x - ICON_BUTTON, keys_y);
        let eyedropper_at = Pos2::new(locate_at.x - ICON_BUTTON - GAP, keys_y);
        let tile = Rect::from_min_size(rect.min, Vec2::splat(self.tile()));
        let name_x = match has_tile {
            true => tile.max.x + TILE_GAP,
            false => rect.min.x,
        };
        let name_at = Pos2::new(name_x, rect.center().y - FIELD_H * 0.5);
        let name_size = Vec2::new((rect.max.x - self.keys_w() - name_x).max(0.0), FIELD_H);
        let name_rect = Rect::from_min_size(name_at, name_size);

        if has_tile {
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
            } else if path.is_empty() {
                // What can be set here. Without its colour, or it looks like something that is.
                let kind = match self.is_map {
                    true => AssetType::Material,
                    false => primary_type,
                };
                let plain = plain_kind(kind.icon());
                if let Some(icon) = plain.and_then(|name| icons.get(&name).copied()) {
                    let tint = Color::WHITE.with_alpha(0.25);
                    paint_icon(ui, icon, tile.center(), KIND, tint);
                }
            } else if let Some(icon) = type_icon {
                paint_icon(ui, icon, tile.center(), KIND, own_colors(missing));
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
        // What no file has is no path that anybody knows.
        let whole_path = if is_primitive { "" } else { path };
        let (text, color) = match shown {
            "" if self.mixed => (MIXED, style.palette.text_secondary),
            "" if self.in_window && self.can_be_none => (self.empty_label, style.palette.text),
            "" => (self.empty_label, style.palette.text_secondary),
            name if missing => (name, status.error),
            name => (name, style.palette.text),
        };
        if self.is_read_only {
            let has_frame = !has_tile && !path.is_empty() && !self.in_window;
            let frame = if has_frame { FRAME + 2.0 } else { 0.0 };
            ReadSlot::new(text)
                .color(color)
                .room_before(frame)
                .trailing(self.note.unwrap_or_default())
                .show_in(ui, name_rect);
            if has_frame {
                let center = name_rect.min + Vec2::new(3.0 + FRAME * 0.5, FIELD_H * 0.5);
                framed(ui, center, thumb_tex, icon, tcol);
            }
            ui.name_next(self.name);
            if let Some(node) = ui.record(pid.with("read"), WidgetKind::Label, "", name_rect) {
                node.text = path.into();
            }
            let title = match self.parent {
                Some(parent) => format!("{text}\nFrom {parent}. Open the parent to change it"),
                None if is_primitive => built_in(shown),
                None => shown.to_string(),
            };
            if !title.is_empty() {
                Tooltip::new(title).path(whole_path).show_for(ui, name_rect);
            }
            if let Some(asset) = locate {
                if self.key(ui, locate_at, "locate", "Show in Assets", icons) {
                    asset_browser.show_asset(asset);
                }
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
            picture: (!has_tile && !path.is_empty())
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
        ui.mark_row_field(name_rect);
        if self.mixed && !Popup::is_open(ui, pid) {
            show_tooltip_for(ui, name_rect, &format!("{MIXED}\n{}", self.more));
        }
        if !path.is_empty() && !Popup::is_open(ui, pid) {
            // The name has no folders and no ending: here is all of it.
            let title = match missing {
                true => format!("{shown} is missing"),
                false if is_primitive => built_in(shown),
                false => shown.to_string(),
            };
            let title = match self.parent {
                Some(parent) => format!("{title}, from {parent}. Pick another one for this one"),
                None => title,
            };
            Tooltip::new(title).path(whole_path).show_for(ui, name_rect);
        }

        let browser_pick = asset_browser
            .selection
            .primary()
            .and_then(|id| asset_browser.registry.get(id))
            .filter(|m| !self.in_window && asset_browser.registry.can_be_picked(m, allowed_types))
            .map(|m| with_slashes(&m.path));
        let mut chosen = None;
        // One that fits can be dropped anywhere on the field.
        let fits = |asset: &DragAsset| can_drop(&asset_browser.registry, asset, allowed_types);
        let dragged = ui.ctx().dnd.peek::<DragAsset>().is_some_and(fits);
        if dragged && ui.dnd_hovering::<DragAsset>(rect) {
            let edge = style.palette.accent_active;
            ui.painter().rect_stroke(rect, 3.0, 1.0, edge);
        }
        if let Some(asset) = ui.dnd_drop_target::<DragAsset>(rect).filter(|a| fits(a)) {
            chosen = Some(with_slashes(&asset.path));
        }
        if self.has_eyedropper() {
            let tip = match &browser_pick {
                Some(pick) => format!("Use {} from Assets", asset_name(pick)),
                None => format!(
                    "Pick in Assets\nSelect {} there, then click here again.",
                    a(primary_type)
                ),
            };
            if self.key(ui, eyedropper_at, "use selection", &tip, icons) {
                if browser_pick.is_none() {
                    asset_browser.show_panel();
                }
                chosen = browser_pick;
            }
        }
        if let Some(asset) = locate {
            if self.key(ui, locate_at, "locate", "Show in Assets", icons) {
                asset_browser.show_asset(asset);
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

    /// One of the keys behind the name. Returns whether it was clicked.
    fn key(
        &self,
        ui: &mut Ui,
        at: Pos2,
        name: &str,
        tip: &str,
        icons: &HashMap<String, TextureId>,
    ) -> bool {
        let icon = match name {
            "locate" => "locate",
            _ => "eyedropper",
        };
        let at = Rect::from_min_size(at, Vec2::splat(ICON_BUTTON));
        let button = icon_button(ui, icons.get(icon).copied(), tip).at(at);
        let no_room = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        let across = Direction::LeftToRight;
        let (clicked, _) = ui.run_at(at, across, self.id.with(name), no_room, |ui| {
            ui.named(self.name, |ui| {
                ui.name_next(name);
                button.show(ui).clicked
            })
        });
        clicked
    }
}

/// The row of an asset in the Inspector: the label, the [`AssetSlot`], and the way back at its
/// end. One with a tile has the label above it, and so has every other one that would leave too
/// little room for a name. It is so whether something is set or not: what is below stays where
/// it is.
pub(super) struct AssetField<'a> {
    pub id: Id,
    pub label: &'a str,
    /// What a script calls it, if not by its label.
    pub name: &'a str,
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
    /// See [`AssetSlot::note`].
    pub note: Option<&'a str>,
    /// See [`AssetSlot::empty_label`].
    pub empty_label: &'a str,
    /// See [`AssetSlot::in_file`].
    pub in_file: bool,
    /// See [`AssetSlot::is_read_only`].
    pub is_read_only: bool,
    /// See [`AssetSlot::parent`].
    pub parent: Option<&'a str>,
    /// See [`AssetSlot::window_thumbs`].
    pub window_thumbs: Option<&'a HashMap<AssetId, TextureId>>,
    pub end: Option<End<'a>>,
    /// How many objects the row stands for, which the button at the end says.
    pub count: usize,
    /// See [`AssetSlot::is_compact`]: a map, which is never a tile.
    pub is_compact: bool,
    /// See [`AssetSlot::is_map`].
    pub is_map: bool,
    /// The button at the end is dim until the pointer is in the row.
    pub is_quiet_end: bool,
    /// What is wrong with it: an edge around the field, and the words below it.
    pub warning: Option<&'a str>,
}

impl<'a> AssetField<'a> {
    pub fn new(id: Id, label: &'a str, types: &'a [AssetType]) -> Self {
        Self {
            id,
            label,
            name: label,
            help: "",
            mark: "",
            more: "",
            indent: 0.0,
            types,
            can_be_none: true,
            mixed: false,
            is_changed: false,
            note: None,
            empty_label: "None",
            in_file: false,
            is_read_only: false,
            parent: None,
            window_thumbs: None,
            end: None,
            count: 1,
            is_compact: false,
            is_map: false,
            is_quiet_end: false,
            warning: None,
        }
    }

    /// Whether a map has its label above it in a row that is this wide.
    pub fn is_map_above(width: f32) -> bool {
        let map = AssetSlot {
            in_file: true,
            is_map: true,
            ..AssetSlot::new(Id::new(""), "", &[AssetType::Texture])
        };
        map.name_room(width - label_width(width) - END_W) < LEAST_NAME_W
    }

    /// How much room the label has above the slot in a row that is this wide.
    fn label_above(&self, width: f32) -> f32 {
        let slot = self.slot();
        if slot.is_map {
            return if Self::is_map_above(width) {
                LABEL_ABOVE_H
            } else {
                0.0
            };
        }
        let beside = width - label_width(width) - END_W;
        match slot.has_tile() || slot.name_room(beside) < LEAST_NAME_W {
            true => LABEL_ABOVE_H,
            false => 0.0,
        }
    }

    /// The line of the name in a row that is this wide, from the top of the row: for a button at
    /// its end.
    pub fn line(&self, width: f32) -> Rect {
        let y = self.label_above(width) + (self.slot().height() - FIELD_H) * 0.5;
        Rect::from_min_size(Pos2::new(0.0, y), Vec2::new(width, FIELD_H))
    }

    /// From where to where its list is in a row that is this wide.
    pub fn field_in(&self, width: f32) -> Rect {
        let slot = self.slot();
        let start = match self.label_above(width) > 0.0 {
            true => self.indent,
            false => label_width(width),
        };
        let tile = if slot.has_tile() {
            slot.tile() + TILE_GAP
        } else {
            0.0
        };
        let end = (width - END_W - slot.keys_w()).max(start + tile);
        Rect::from_min_max(Pos2::new(start + tile, 0.0), Pos2::new(end, FIELD_H))
    }

    fn slot(&self) -> AssetSlot<'a> {
        AssetSlot {
            can_be_none: self.can_be_none,
            mixed: self.mixed,
            more: self.more,
            note: self.note,
            empty_label: self.empty_label,
            in_file: self.in_file,
            is_read_only: self.is_read_only,
            parent: self.parent,
            is_compact: self.is_compact,
            is_map: self.is_map,
            window_thumbs: self.window_thumbs,
            ..AssetSlot::new(self.id, self.name, self.types)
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
        let slot = self.slot();
        let has_tile = slot.has_tile();
        let width = ui.available_size().x;
        let column = label_width(width);
        let above = self.label_above(width);
        // Where the field starts, and the room of the label.
        let (label_w, label_room) = match above > 0.0 {
            true => (self.indent, width - self.indent - END_W),
            false => (column, column - self.indent),
        };
        let room = (width - label_w - END_W).max(0.0);
        let row = ui.allocate(Vec2::new(width, above + slot.height()));
        // That of the name, for all that is beside it.
        let line = self.line(width).translate(row.min.to_vec2());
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
        let is_loud = !self.is_quiet_end || ui.contains_pointer(row);
        let show = |end: End<'_>| {
            let tip = end.tip_for(label, self.count);
            ui.named(self.name, |ui| {
                end.show_with(ui, pid, line, icons, tip, is_loud)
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
            let below = Rect::from_min_size(
                Pos2::new(at.min.x, row.max.y + GAP),
                Vec2::new(row.max.x - at.min.x, 0.0),
            );
            let (_, used) = ui.run_at(below, down, pid.with("warning"), no_room, |ui| {
                ui.named(self.name, |ui| Note::new(why).warning().show(ui))
            });
            ui.allocate(Vec2::new(width, used.height()));
        }
        if has_tile {
            // Apart from the next tile.
            ui.add_space(if self.is_map { 2.0 } else { 4.0 });
        }
        (clicked, chosen)
    }
}

/// A shape that is no file.
fn built_in(name: &str) -> String {
    format!("Built-in shape: {name}")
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
    let rows = 10;
    let list = PickList {
        id,
        anchor,
        nothing: can_be_none.then_some("None"),
        hint: &format!("Search {}", ty.plural()),
        empty: &format!("No {} yet", ty.plural()),
        mixed: current.is_none(),
        rows,
    };
    let mut popup = Popup::new(id, anchor, list.width(ui, &picks));
    if ty == AssetType::Material {
        let count = (picks.len() + usize::from(can_be_none)).min(rows);
        let tools = if clipboard { 130.0 } else { 78.0 };
        popup = popup.beside_if_tall(tools + count as f32 * ROW_H);
    }
    let picked = list.show_in(
        ui,
        popup,
        &picks,
        path.map(String::from).as_ref(),
        |ui, _| {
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

/// A row below the list that does something. `blocked`: why it cannot now, which it says at its
/// right end under the pointer.
pub(super) fn action_row(ui: &mut Ui, id: Id, label: &str, blocked: Option<&str>) -> bool {
    let enabled = blocked.is_none();
    let width = ui.available().width();
    let rect = ui.allocate(Vec2::new(width, ROW_H));
    ui.name_next(label);
    let resp = ui.interact(id, rect);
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
    if let Some(why) = blocked {
        show_tooltip_for(ui, rect, why);
    }
    resp.clicked && enabled
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Its picture is there whether it is set or not, and it ends where all rows of a file do.
    #[test]
    fn a_map_has_its_label_beside_it_where_there_is_room() {
        let map = |width: f32| {
            let field = AssetField {
                is_map: true,
                in_file: true,
                ..AssetField::new(Id::new("map"), "Color map", &[AssetType::Texture])
            };
            (field.label_above(width), field.field_in(width))
        };
        // A panel of 360 is none: the name would be cut there.
        assert_eq!(map(320.0).0, LABEL_ABOVE_H);
        let wide = 420.0;
        let (above, field) = map(wide);
        assert_eq!(above, 0.0);
        assert_eq!(field.min.x, label_width(wide) + MAP_TILE + TILE_GAP);
        assert_eq!(field.max.x, wide - END_W - KEY_W);
        assert!(field.width() - AROUND_NAME >= LEAST_NAME_W);
        let (above, field) = map(240.0);
        assert_eq!((above, field.min.x), (LABEL_ABOVE_H, MAP_TILE + TILE_GAP));
    }

    #[test]
    fn names_with_numbers_are_in_the_order_of_the_numbers() {
        let mut names = ["wood 10", "Stone", "wood 2", "19", "7", "wood"];
        names.sort_by(|a, b| in_order(a, b));
        assert_eq!(names, ["7", "19", "Stone", "wood", "wood 2", "wood 10"]);
    }

    #[test]
    fn what_is_told_by_its_picture_has_a_tile_and_the_others_are_rows() {
        let field = |ty: &'static [AssetType]| AssetField::new(Id::new(""), "", ty);
        for ty in [
            &[AssetType::Mesh],
            &[AssetType::Material],
            &[AssetType::Prefab],
        ] {
            let empty = field(ty);
            let height = LABEL_ABOVE_H + 44.0;
            assert_eq!(empty.label_above(300.0) + empty.slot().height(), height);
            // The name is in the middle of the tile.
            assert_eq!(empty.line(300.0).min.y, LABEL_ABOVE_H + 10.0);
            let several = AssetField {
                mixed: true,
                ..empty
            };
            assert_eq!(several.label_above(300.0) + several.slot().height(), height);
        }
        for ty in [
            &[AssetType::Texture],
            &[AssetType::Animation],
            &[AssetType::Curve],
        ] {
            // Below its label where the name would have no room, which is the case in a panel.
            assert_eq!(field(ty).label_above(600.0), 0.0);
            assert_eq!(field(ty).label_above(315.0), LABEL_ABOVE_H);
            assert_eq!(field(ty).slot().height(), FIELD_H);
            let slot = field(ty).slot();
            assert!(slot.name_room(315.0 - END_W) >= LEAST_NAME_W);
        }
    }

    #[test]
    fn what_cannot_be_changed_can_be_found() {
        let slot = AssetSlot::new(Id::new(""), "", &[AssetType::Mesh]);
        assert!(slot.has_eyedropper() && slot.has_keys());
        let read = AssetSlot {
            is_read_only: true,
            ..slot
        };
        assert!(!read.has_eyedropper() && read.has_keys());
        // The places are the same: nothing moves when the game starts.
        assert_eq!(read.keys_w(), 2.0 * KEY_W);
    }

    #[test]
    fn an_editor_of_a_file_has_no_place_for_an_eyedropper() {
        let slot = AssetSlot {
            in_file: true,
            ..AssetSlot::new(Id::new(""), "", &[AssetType::Texture])
        };
        assert!(!slot.has_eyedropper() && slot.has_keys());
        assert_eq!(slot.keys_w(), KEY_W);
    }

    #[test]
    fn a_name_has_no_folders_and_no_ending() {
        assert_eq!(asset_name("materials/floor.material"), "floor");
        assert_eq!(asset_name("models/Duck.red.glb"), "Duck.red");
        assert_eq!(asset_name("Cube"), "Cube");
        assert_eq!(asset_name(".hidden"), ".hidden");
        assert_eq!(asset_name(""), "");
    }

    #[test]
    fn dropping_a_model_requires_a_mesh() {
        use crate::engine::assets::{import::Contents, AssetMetadata};
        let mut registry = AssetRegistry::default();
        let model = AssetMetadata::new("walk.fbx".into(), AssetType::Model, "walk".into(), 1);
        let drag = DragAsset {
            id: model.id,
            path: model.path.clone(),
            asset_type: model.asset_type,
        };
        registry.register(model);
        for has_mesh in [false, true] {
            let contents = Contents {
                has_mesh,
                clips: vec!["Walk".into()],
                ..Default::default()
            };
            registry.set_imports([("walk.fbx".into(), contents)].into());
            assert_eq!(
                can_drop(&registry, &drag, &[AssetType::Mesh, AssetType::Model]),
                has_mesh
            );
        }
    }
}
