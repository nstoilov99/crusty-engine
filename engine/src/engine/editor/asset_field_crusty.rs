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
use crusty_gui::widgets::{Button, Popup, Tooltip, MIXED};

use super::asset_browser::{AssetBrowserPanel, AssetFilter};
use super::asset_browser_crusty::{type_color, type_icon_stem, DragAsset};
use super::icons::{own_colors, paint_icon};
use super::pick_list::{self, Pick, PickField, PickList, Picked, Picture, ROW_H};
use super::row_layout::{draw_label, label_width, End, LabelOf, END_W, GAP};
use crate::engine::assets::asset_source::{file_name, with_slashes};
use crate::engine::assets::asset_type::AssetType;
use crate::engine::assets::import::{asset_label, split_clip};
use crate::engine::assets::AssetId;
use crate::engine::rendering::rendering_3d::mesh::PRIMITIVE_PATHS;

/// With less room than this, the name has the first line for itself, and the picture is
/// small and below it.
const NARROW: f32 = 170.0;

/// The name of an asset as a field and a list show it: without the folders and the
/// ending, which the picture and the tooltip tell.
pub(super) fn asset_name(path: &str) -> &str {
    let file = file_name(path);
    match file.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => file,
    }
}

/// The colour of a picture that is all of one colour, from its RGBA bytes.
fn flat_color(pixels: &[u8]) -> Option<Color> {
    let first = pixels.first_chunk::<4>()?;
    // Enough to tell a plain picture from one with something in it.
    let step = (pixels.len() / 4 / 64).max(1);
    let is_near = |pixel: &[u8; 4]| pixel.iter().zip(first).all(|(a, b)| a.abs_diff(*b) <= 3);
    let mut samples = pixels.as_chunks::<4>().0.iter().step_by(step);
    let [r, g, b, _] = *first;
    samples
        .all(is_near)
        .then(|| Color::from_srgb_u8(r, g, b, 255))
}

/// Where the parts of the field are.
#[derive(Clone, Copy, PartialEq)]
enum Layout {
    /// A big picture, beside it the name and below that the buttons.
    Wide,
    /// The name, and below it a small picture and the buttons.
    Narrow,
    /// One line: the picture is in the field of the name, the buttons are behind it.
    Compact,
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
    /// It shows the asset and changes nothing: no list and no buttons.
    pub is_read_only: bool,
    /// The pictures of the assets in a window of its own, whose ids are not those of
    /// the main window.
    pub window_thumbs: Option<&'a HashMap<AssetId, TextureId>>,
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
            is_read_only: false,
            window_thumbs: None,
        }
    }

    fn layout(&self, width: f32) -> Layout {
        match self.is_compact {
            true => Layout::Compact,
            false if width < NARROW => Layout::Narrow,
            false => Layout::Wide,
        }
    }

    /// How high it is with this much room.
    pub fn height(&self, ui: &Ui, width: f32) -> f32 {
        let control = ui.style().metrics.control_height;
        match self.layout(width) {
            Layout::Compact => control,
            Layout::Wide | Layout::Narrow => 2.0 * control + GAP,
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
        let width = ui.available_size().x;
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
        let type_icon = icons.get(type_icon_stem(primary_type)).copied();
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
        // The picture of a material without textures is one colour, which fills a frame
        // like nothing at all: it is shown as a ball of that colour.
        let ball = meta
            .as_ref()
            .filter(|_| clip.is_none())
            .and_then(|m| asset_browser.thumbnails.crusty_rgba(m.id))
            .and_then(|(pixels, ..)| flat_color(pixels));

        let buttons_w = 2.0 * control + GAP;
        let (thumb, name_rect, buttons) = match layout {
            Layout::Wide => {
                let thumb = Rect::from_min_size(rect.min, Vec2::splat(rect.height()));
                let x = thumb.max.x + 6.0;
                let name = Rect::from_min_max(
                    Pos2::new(x, rect.min.y),
                    Pos2::new(rect.max.x, rect.min.y + control),
                );
                (Some(thumb), name, Pos2::new(x, rect.max.y - control))
            }
            Layout::Narrow => {
                let name = Rect::from_min_size(rect.min, Vec2::new(rect.width(), control));
                let at = Pos2::new(rect.min.x, rect.max.y - control);
                let thumb = Rect::from_min_size(at, Vec2::splat(control));
                (Some(thumb), name, Pos2::new(thumb.max.x + GAP, at.y))
            }
            Layout::Compact => {
                let end = (rect.max.x - buttons_w - GAP).max(rect.min.x);
                let name = Rect::from_min_max(rect.min, Pos2::new(end, rect.max.y));
                (None, name, Pos2::new(end + GAP, rect.min.y))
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
            if let Some(color) = ball {
                let radius = (thumb.height() * 0.32).round();
                ui.painter().circle_filled(thumb.center(), radius, color);
                let edge = style.palette.stroke_strong;
                ui.painter()
                    .circle_stroke(thumb.center(), radius, 1.0, edge);
            } else if let Some(tex) = thumb_tex {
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
                let size = if layout == Layout::Narrow { 16.0 } else { 32.0 };
                let is_dim = missing || path.is_empty();
                paint_icon(ui, tex, thumb.center(), size, own_colors(is_dim));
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
                let (inset, radius) = match layout {
                    Layout::Narrow => (5.0, 2.5),
                    _ => (7.0, 3.5),
                };
                let at = Pos2::new(thumb.max.x - inset, thumb.min.y + inset);
                ui.painter().circle_filled(at, radius, status.error);
            }
        }

        // The name opens the list: `Mesh Renderer/Mesh`, with the buttons and the
        // list's rows under it.
        let shown = clip.unwrap_or(asset_name(path));
        let (text, color) = match shown {
            "" if self.mixed => (MIXED, style.palette.text_secondary),
            "" => ("None", style.palette.text_secondary),
            name if missing => (name, status.error),
            name => (name, style.palette.text),
        };
        if self.is_read_only {
            // The ground of the field without its border, as all that is only to read.
            ui.painter()
                .rect_filled(name_rect, 3.0, style.palette.input);
            let (x, room) = (name_rect.min.x + 6.0, name_rect.width() - 12.0);
            pick_list::line_text(ui, x, name_rect, room, text, color);
            ui.name_next(self.name);
            if let Some(node) = ui.record(pid.with("read"), WidgetKind::Label, "", name_rect) {
                node.text = path.into();
            }
            if !path.is_empty() {
                Tooltip::new(shown).path(path).show_for(ui, name_rect);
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
            picture: (layout == Layout::Compact && !path.is_empty()).then_some(picture),
            note: missing.then_some("missing"),
            waits: false,
        };
        field.show(ui);
        if !path.is_empty() && !Popup::is_open(ui, pid) {
            // The name has no folders and no ending: here is all of it.
            let title = match missing {
                true => format!("{shown} is missing"),
                false => shown.to_string(),
            };
            Tooltip::new(title).path(path).show_for(ui, name_rect);
        }

        let browser_pick = asset_browser
            .selection
            .primary()
            .and_then(|id| asset_browser.registry.get(id))
            .filter(|m| asset_browser.registry.can_be_picked(m, allowed_types))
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
            let button = Button::new("")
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
            None => "Use the asset that is selected in the asset browser".into(),
        };
        if button(
            ui,
            "use selection",
            &tip,
            "eyedropper",
            browser_pick.is_some(),
        ) {
            chosen = browser_pick;
        }
        let tip = "Show it in the asset browser";
        if button(ui, "locate", tip, "locate", meta.is_some()) {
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
                    name_rect,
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
    /// See [`AssetSlot::window_thumbs`].
    pub window_thumbs: Option<&'a HashMap<AssetId, TextureId>>,
    pub end: Option<End<'a>>,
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
            window_thumbs: None,
            end: None,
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
        let slot = AssetSlot {
            can_be_none: self.can_be_none,
            mixed: self.mixed,
            is_compact: self.is_compact,
            is_read_only: self.is_read_only,
            window_thumbs: self.window_thumbs,
            ..AssetSlot::new(self.id, self.label, self.types)
        };
        let width = ui.available_size().x;
        let label_w = label_width(width);
        let room = (width - label_w - END_W).max(0.0);
        let row = ui.allocate(Vec2::new(width, slot.height(ui, room)));
        let name = Pos2::new(row.min.x + self.indent, row.min.y);
        let name = Rect::from_min_max(name, row.max);
        let label_room = label_w - self.indent;
        let about = LabelOf {
            text: self.label,
            help: self.help,
            more: self.more,
            is_changed: self.is_changed,
        };
        draw_label(ui, name, row, about, label_room);
        let (label, pid) = (self.label, self.id);
        let show = |end: End<'_>| ui.named(label, |ui| end.show(ui, pid, row, row, icons));
        let clicked = self.end.is_some_and(show);
        let at = Rect::from_min_size(
            Pos2::new(row.min.x + label_w, row.min.y),
            Vec2::new(room, row.height()),
        );
        let no_room = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        let down = Direction::TopDown;
        let (chosen, _) = ui.run_at(at, down, pid.with("slot"), no_room, |ui| {
            slot.show(ui, path, asset_browser, icons)
        });
        if !self.is_compact {
            // Apart from the next picture.
            ui.add_space(4.0);
        }
        (clicked, chosen)
    }
}

/// The list of the assets, what can be done with the reference, and how many
/// assets there are. `current` is `None` for several that are not the same. Returns the
/// path that the user chose.
fn asset_picker(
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
    let icon = icons.get(type_icon_stem(ty)).copied();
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
        hint: &format!("Search {}", plural(ty)),
        empty: "No assets found",
        chip: Some((ty.display_name().to_uppercase(), color)),
        mixed: current.is_none(),
        rows: 10,
    };
    let path = current.filter(|path| !path.is_empty());
    let picked = list.show(ui, &picks, path.map(String::from).as_ref(), |ui, found| {
        ui.separator();
        let paste = asset_browser.copied_reference.clone();
        if action_row(ui, id.with("copy_ref"), "Copy Reference", path.is_some()) {
            asset_browser.copied_reference = path.map(String::from);
        }
        if action_row(ui, id.with("paste_ref"), "Paste Reference", paste.is_some()) {
            chosen = paste;
        }
        let can_clear = can_be_none && current != Some("");
        if action_row(ui, id.with("clear_ref"), "Clear", can_clear) {
            chosen = Some(String::new());
        }
        ui.separator();
        footer(ui, &format!("{found} of {} {}", picks.len(), plural(ty)));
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

fn plural(ty: AssetType) -> &'static str {
    match ty {
        AssetType::Mesh | AssetType::Model => "meshes",
        AssetType::Material => "materials",
        AssetType::Texture => "textures",
        AssetType::Audio => "audio clips",
        _ => "assets",
    }
}

fn action_row(ui: &mut Ui, id: Id, label: &str, enabled: bool) -> bool {
    let width = ui.available().width();
    let rect = ui.allocate(Vec2::new(width, ROW_H));
    let resp = ui.interact(id, rect);
    if let Some(node) = ui.record(id, WidgetKind::MenuItem, label, rect) {
        node.enabled = enabled;
    }
    let style = ui.style();
    if resp.hovered && enabled {
        ui.painter().rect_filled(rect, 3.0, style.palette.hover);
    }
    let color = match enabled {
        true => style.palette.text,
        false => style.palette.text_disabled,
    };
    pick_list::line_text(ui, rect.min.x + 8.0, rect, width - 16.0, label, color);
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
    let at = Pos2::new(rect.min.x + 8.0, y);
    ui.painter().text_family(at, count, font, color, None, mono);
    let at = Pos2::new(rect.max.x - 8.0 - size.x, y);
    ui.painter().text_family(at, esc, font, color, None, mono);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_has_no_folders_and_no_ending() {
        assert_eq!(asset_name("materials/floor.material"), "floor");
        assert_eq!(asset_name("models/Duck.red.glb"), "Duck.red");
        assert_eq!(asset_name("Cube"), "Cube");
        assert_eq!(asset_name(".hidden"), ".hidden");
        assert_eq!(asset_name(""), "");
    }

    #[test]
    fn only_a_picture_of_one_colour_is_a_ball() {
        let gray = [40, 44, 48, 255].repeat(64 * 64);
        assert!(flat_color(&gray).is_some());
        let mut checker = gray.clone();
        checker[4 * 64 * 32..4 * 64 * 32 + 3].copy_from_slice(&[200, 30, 30]);
        // One pixel in thousands is still a picture.
        let step = (checker.len() / 4 / 64).max(1);
        assert_eq!((64 * 32) % step, 0, "the changed pixel is a sample");
        assert!(flat_color(&checker).is_none());
        assert!(flat_color(&[]).is_none());
    }
}
