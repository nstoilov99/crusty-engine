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
use crusty_gui::widgets::{show_tooltip_for, Button, Note, Popup, ReadSlot, Tooltip, MIXED};

use super::asset_browser::{AssetBrowserPanel, AssetFilter};
use super::asset_browser_crusty::{type_color, DragAsset};
use super::icons::{own_colors, paint_icon};
use super::pick_list::{self, Pick, PickField, PickList, Picked, Picture, ROW_H, ROW_PAD};
use super::row_layout::{draw_label, label_width, End, LabelOf, END_W, GAP, LABEL_ABOVE_H};
use crate::engine::assets::asset_source::{file_name, with_slashes};
use crate::engine::assets::asset_type::AssetType;
use crate::engine::assets::import::{asset_label, split_clip};
use crate::engine::assets::AssetId;
use crate::engine::rendering::rendering_3d::mesh::PRIMITIVE_PATHS;

/// With less room than this the field is one line, with the picture in it.
const NARROW: f32 = 170.0;
/// Of the big picture, without its frame.
const PICTURE: f32 = 44.0;
/// With less room than this for the field, the label of the row is above it, and the field
/// has all of the row.
const LABEL_ABOVE: f32 = 150.0;

/// The name of an asset as a field and a list show it: without the folders and the
/// ending, which the picture and the tooltip tell.
pub(super) fn asset_name(path: &str) -> &str {
    let file = file_name(path);
    match file.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => file,
    }
}

/// From the edge of a slot that is only read to its text.
const READ_PAD: f32 = 6.0;
/// One of two lines in it.
const READ_LINE: f32 = 16.0;

/// As much of a name as there is room for, up to the end of a word if there is one, and the
/// rest of it.
fn in_two_lines(name: &str, mut fits: impl FnMut(&str) -> bool) -> (&str, &str) {
    if fits(name) {
        return (name, "");
    }
    let ends = name.char_indices().map(|(at, _)| at).skip(1);
    let most = ends.take_while(|at| fits(&name[..*at])).last();
    let Some(most) = most else {
        return (name, "");
    };
    let word = name[..most].rfind(['_', '-', ' ']).map(|at| at + 1);
    name.split_at(word.unwrap_or(most))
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
#[derive(Clone, Copy, PartialEq)]
enum Layout {
    /// A big picture, beside it the name and below that the buttons, at the right end.
    Big,
    /// One line: the picture is in the field of the name, the buttons are behind it.
    Line,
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
    /// One line of the height of a control, for a list of them.
    pub is_compact: bool,
    /// The asset browser is behind the window of the field, and nothing can be selected or
    /// dragged there.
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
            is_compact: false,
            in_window: false,
            is_read_only: false,
            parent: None,
            window_thumbs: None,
            ends_like_rows: false,
            empty_label: "None",
            is_bare: false,
        }
    }

    fn layout(&self, width: f32) -> Layout {
        match self.is_compact || width < NARROW {
            true => Layout::Line,
            false => Layout::Big,
        }
    }

    /// How high it is with this much room.
    pub fn height(&self, ui: &Ui, width: f32) -> f32 {
        match self.layout(width) {
            Layout::Line => ui.style().metrics.control_height,
            Layout::Big => PICTURE + 4.0 + 2.0,
        }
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
        let rect = ui.allocate(Vec2::new(width, self.height(ui, width)));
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
        let control = style.metrics.control_height;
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

        // At the right end in both, so that they are below each other in a panel.
        let buttons_w = match (self.is_bare, self.in_window) {
            // The name ends where the slot does.
            (true, _) => -GAP,
            (false, true) => control,
            (false, false) => 2.0 * control + GAP,
        };
        let buttons = Pos2::new(rect.max.x - buttons_w, rect.max.y - control);
        let (thumb, name_rect) = match layout {
            Layout::Big => {
                let thumb = Rect::from_min_size(rect.min, Vec2::splat(rect.height()));
                let start = Pos2::new(thumb.max.x + 6.0, rect.min.y);
                let end = Pos2::new(rect.max.x, rect.min.y + control);
                (Some(thumb), Rect::from_min_max(start, end))
            }
            Layout::Line => {
                let end = Pos2::new(buttons.x - GAP, rect.max.y);
                (None, Rect::from_min_max(rect.min, end))
            }
        };

        if let Some(thumb) = thumb {
            // Thumb: bg-window frame, live preview or typed icon, 2px type edge.
            ui.painter().rect_filled(thumb, 3.0, style.palette.window);
            ui.painter()
                .rect_stroke(thumb, 3.0, 1.0, style.palette.stroke);
            let inner = Rect::from_min_max(
                Pos2::new(thumb.min.x + 1.0, thumb.min.y + 1.0),
                Pos2::new(thumb.max.x - 1.0, thumb.max.y - 1.0),
            );
            if let Some(tex) = thumb_tex {
                ui.ctx_mut().paint.push(PaintCmd::Image {
                    rect: inner,
                    uv_min: Pos2::new(0.0, 0.0),
                    uv_max: Pos2::new(1.0, 1.0),
                    tint: Color::WHITE,
                    texture: tex,
                });
                // A dark one is a picture, too, and no empty frame.
                let edge = style.palette.stroke_strong;
                ui.painter().rect_stroke(inner, 2.0, 1.0, edge);
            } else if let Some(tex) = type_icon {
                // Also for none: the frame says what goes in it.
                let is_dim = missing || path.is_empty();
                paint_icon(ui, tex, thumb.center(), 32.0, own_colors(is_dim));
            }
            ui.painter().rect_filled(
                Rect::from_min_max(
                    Pos2::new(inner.min.x, thumb.max.y - 3.0),
                    Pos2::new(inner.max.x, thumb.max.y - 1.0),
                ),
                0.0,
                tcol,
            );
            if missing {
                let at = Pos2::new(thumb.max.x - 7.0, thumb.min.y + 7.0);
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
            let whole = Rect::from_min_max(name_rect.min, Pos2::new(rect.max.x, name_rect.max.y));
            let is_line = layout == Layout::Line;
            // Beside a big picture a long name has two lines: there are no buttons here.
            let slot = match is_line {
                true => rect,
                false => Rect::from_min_max(whole.min, rect.max),
            };
            let (first, rest) = match is_line {
                true => (text, ""),
                false => in_two_lines(text, |text| {
                    let size = ui.painter().measure_text(text, style.fonts.body, None);
                    size.x <= slot.width() - 2.0 * READ_PAD
                }),
            };
            let shown = if rest.is_empty() { first } else { "" };
            let read = ReadSlot::new(shown).color(color);
            read.icon(icon.filter(|_| is_line)).show_in(ui, slot);
            ui.name_next(self.name);
            if let Some(node) = ui.record(pid.with("read"), WidgetKind::Label, "", slot) {
                node.text = path.into();
            }
            if !rest.is_empty() {
                let (left, room) = (slot.min.x + READ_PAD, slot.width() - 2.0 * READ_PAD);
                let middle = slot.center().y;
                let line = |top: f32| {
                    let size = Vec2::new(slot.width(), READ_LINE);
                    Rect::from_min_size(Pos2::new(slot.min.x, top), size)
                };
                pick_list::name_text(ui, left, line(middle - READ_LINE), room, first, color);
                pick_list::name_text(ui, left, line(middle), room, rest, color);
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
            picture: (layout == Layout::Line && !path.is_empty()).then_some(picture),
            note: match (missing, self.parent) {
                (true, _) => Some("missing"),
                (false, Some(_)) => Some("inherited"),
                (false, None) => None,
            },
            waits: false,
        };
        field.show(ui);
        ui.is_the_field(name_rect);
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
        let mut button = |ui: &mut Ui, key: &str, tip: &str, icon: &str, enabled: bool| {
            let at = Rect::from_min_size(place, Vec2::splat(control));
            place.x += control + GAP;
            let button = match layout {
                Layout::Big => Button::new("").ghost(),
                Layout::Line => Button::new(""),
            };
            let button = button
                .icon(icons.get(icon).copied())
                .tooltip(tip)
                .enabled(enabled)
                // The keys stay where they are: Ctrl+Z must still undo.
                .takes_focus(false)
                .at(at);
            let across = Direction::LeftToRight;
            let (clicked, _) = ui.run_at(at, across, pid.with(key), no_room, |ui| {
                ui.named(self.name, |ui| {
                    ui.name_next(key);
                    button.show(ui).clicked
                })
            });
            clicked
        };
        let tip = match &browser_pick {
            Some(pick) => format!("Use {} from the asset browser", asset_name(pick)),
            None => format!("Select {} in the asset browser to use it", a(primary_type)),
        };
        let can_use = browser_pick.is_some();
        let has_keys = !self.is_bare;
        if has_keys && !self.in_window && button(ui, "use selection", &tip, "eyedropper", can_use) {
            chosen = browser_pick.clone();
        }
        let tip = match meta.is_some() {
            true => "Show it in the asset browser",
            false => "There is no file of it to show",
        };
        if has_keys && button(ui, "locate", tip, "locate", meta.is_some()) {
            if let Some(m) = &meta {
                asset_browser.show_asset(m.id);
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
                    // Below all of the slot: the list covers no part of its picture.
                    Rect::from_min_max(Pos2::new(name_rect.min.x, rect.min.y), rect.max),
                    self.window_thumbs,
                )
            });
            chosen = picked.or(chosen);
        }
        chosen
    }
}

/// The row of an asset in the Inspector: the label, the [`AssetSlot`], and the way back
/// at its end.
pub(super) struct AssetField<'a> {
    pub id: Id,
    pub label: &'a str,
    pub help: &'a str,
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
    /// One line, for an asset that has no picture of its own.
    pub is_compact: bool,
    /// See [`AssetSlot::is_read_only`].
    pub is_read_only: bool,
    /// See [`AssetSlot::parent`].
    pub parent: Option<&'a str>,
    /// See [`AssetSlot::window_thumbs`].
    pub window_thumbs: Option<&'a HashMap<AssetId, TextureId>>,
    pub end: Option<End<'a>>,
    /// What is wrong with it: an edge around the field, and the words below it.
    pub warning: Option<&'a str>,
}

impl<'a> AssetField<'a> {
    pub fn new(id: Id, label: &'a str, types: &'a [AssetType]) -> Self {
        Self {
            id,
            label,
            help: "",
            more: "",
            indent: 0.0,
            types,
            can_be_none: true,
            mixed: false,
            is_changed: false,
            is_compact: false,
            is_read_only: false,
            parent: None,
            window_thumbs: None,
            end: None,
            warning: None,
        }
    }

    /// Returns whether the button at the end was clicked, and the path that the user chose.
    /// How far below the top of a row that is this wide its field is: the label is above
    /// it where the column is too narrow for both.
    pub fn label_above(width: f32) -> f32 {
        match width - label_width(width) - END_W < LABEL_ABOVE {
            true => LABEL_ABOVE_H,
            false => 0.0,
        }
    }

    pub fn show(
        self,
        ui: &mut Ui,
        path: &str,
        asset_browser: &mut AssetBrowserPanel,
        icons: &HashMap<String, TextureId>,
    ) -> (bool, Option<String>) {
        let slot = AssetSlot {
            can_be_none: self.can_be_none,
            mixed: self.mixed,
            is_compact: self.is_compact,
            is_read_only: self.is_read_only,
            parent: self.parent,
            window_thumbs: self.window_thumbs,
            ..AssetSlot::new(self.id, self.label, self.types)
        };
        let width = ui.available_size().x;
        let column = label_width(width);
        let above = Self::label_above(width);
        // Where the field starts, and the room of the label.
        let (label_w, label_room) = match above > 0.0 {
            true => (self.indent, width - self.indent - END_W),
            false => (column, column - self.indent),
        };
        let room = (width - label_w - END_W).max(0.0);
        let row = ui.allocate(Vec2::new(width, above + slot.height(ui, room)));
        let name = Pos2::new(row.min.x + self.indent, row.min.y);
        let name = Rect::from_min_max(name, row.max);
        let about = LabelOf {
            text: self.label,
            help: self.help,
            more: self.more,
            is_changed: self.is_changed,
        };
        draw_label(ui, name, row, about, label_room);
        let (label, pid) = (self.label, self.id);
        // In line with the field, as in all rows.
        let line = Rect::from_min_max(Pos2::new(row.min.x, row.min.y + above), row.max);
        let show = |end: End<'_>| ui.named(label, |ui| end.show(ui, pid, line, icons));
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
        if row.height() > END_W {
            // Apart from the next picture.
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
    let list = PickList {
        id,
        anchor,
        nothing: can_be_none.then_some("None"),
        hint: &format!("Search {}", ty.plural()),
        empty: &format!("No {} yet", ty.plural()),
        mixed: current.is_none(),
        rows: 10,
    };
    let path = current.filter(|path| !path.is_empty());
    let picked = list.show(ui, &picks, path.map(String::from).as_ref(), |ui, found| {
        ui.separator();
        let unless = |is_there: bool, why: &'static str| (!is_there).then_some(why);
        let paste = asset_browser.copied_reference.clone();
        let nothing = "Nothing is set here";
        let why = unless(path.is_some(), nothing);
        if action_row(ui, id.with("copy_ref"), "Copy Reference", why) {
            asset_browser.copied_reference = path.map(String::from);
        }
        let why = unless(paste.is_some(), "Copy a reference first");
        if action_row(ui, id.with("paste_ref"), "Paste Reference", why) {
            chosen = paste;
        }
        let why = match can_be_none {
            true => unless(current != Some(""), nothing),
            false => Some("This cannot be empty"),
        };
        if action_row(ui, id.with("clear_ref"), "Clear", why) {
            chosen = Some(String::new());
        }
        ui.separator();
        footer(ui, &format!("{found} of {} {}", picks.len(), ty.plural()));
    });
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
fn action_row(ui: &mut Ui, id: Id, label: &str, blocked: Option<&str>) -> bool {
    let enabled = blocked.is_none();
    let width = ui.available().width();
    let rect = ui.allocate(Vec2::new(width, ROW_H));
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
    fn a_long_name_goes_on_at_a_word() {
        let split = |name, most: usize| in_two_lines(name, |text: &str| text.len() <= most);
        assert_eq!(split("Duck_albedo", 20), ("Duck_albedo", ""));
        assert_eq!(
            split("Duck_blinn3-fx_albedo", 18),
            ("Duck_blinn3-fx_", "albedo")
        );
        assert_eq!(split("Wallpaper", 4), ("Wall", "paper"));
        assert_eq!(split("Wallpaper", 0), ("Wallpaper", ""));
    }

    #[test]
    fn names_with_numbers_are_in_the_order_of_the_numbers() {
        let mut names = ["wood 10", "Stone", "wood 2", "19", "7", "wood"];
        names.sort_by(|a, b| in_order(a, b));
        assert_eq!(names, ["7", "19", "Stone", "wood", "wood 2", "wood 10"]);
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
