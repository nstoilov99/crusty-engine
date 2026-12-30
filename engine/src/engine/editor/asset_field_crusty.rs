//! The field for a path of an asset: its picture, its name, which opens the list
//! to pick another one, and buttons for the asset browser.

use std::collections::HashMap;

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::text::FontFamily;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{Popup, MIXED};

use super::asset_browser::{AssetBrowserPanel, AssetFilter};
use super::asset_browser_crusty::{type_color, type_icon_stem};
use super::icons::{own_colors, paint_icon};
use super::pick_list::{self, Pick, PickField, PickList, Picked, Picture, ROW_H};
use super::row_layout::{draw_label, End, FIELD_H, LABEL_W};
use crate::engine::assets::asset_source::with_slashes;
use crate::engine::assets::asset_type::AssetType;
use crate::engine::rendering::rendering_3d::mesh::PRIMITIVE_PATHS;

/// 44px framed thumbnail with a 2px bottom type edge (DESIGN-panels ▸ Asset
/// reference fields).
const REF_THUMB: f32 = 44.0;

/// Asset reference field — one layout for every asset-typed property:
/// framed live thumbnail with type edge, name dropdown opening the picker
/// popover, and an 18px utility strip (use browser selection / locate in
/// browser / reset). Missing refs read status-error on the name + a dot on
/// the thumb; the field itself stays neutral.
pub(super) struct AssetField<'a> {
    pub id: Id,
    pub label: &'a str,
    pub help: &'a str,
    /// How much further right the label begins.
    pub indent: f32,
    /// The first one gives the colour and the icon.
    pub types: &'a [AssetType],
    /// It stands for several that are not the same.
    pub mixed: bool,
    /// The last button of the strip: without one it is there, but does nothing.
    pub end: Option<End<'a>>,
}

impl AssetField<'_> {
    /// Returns whether the last button was clicked, and the path that the user chose.
    pub fn show(
        self,
        ui: &mut Ui,
        path: &str,
        asset_browser: &mut AssetBrowserPanel,
        icons: &HashMap<String, TextureId>,
    ) -> (bool, Option<String>) {
        let (pid, label, allowed_types) = (self.id, self.label, self.types);
        let path = if self.mixed { "" } else { path };
        let mut chosen = None;
        let style = ui.style();
        let status = super::theme::Palette::invariant_status();
        let primary_type = allowed_types[0];
        let tcol = type_color(primary_type);
        let type_icon = icons.get(type_icon_stem(primary_type)).copied();

        // Resolve the current reference.
        let is_primitive = PRIMITIVE_PATHS.contains(&path);
        let meta = if path.is_empty() || is_primitive {
            None
        } else {
            asset_browser
                .registry
                .get_by_path(std::path::Path::new(path))
                .cloned()
        };
        let missing = !path.is_empty() && !is_primitive && meta.is_none();
        let thumb_tex = meta
            .as_ref()
            .and_then(|m| asset_browser.thumbnails.crusty_texture_id(m));

        let avail_w = ui.available_size().x - 4.0;
        let row = ui.allocate(Vec2::new(avail_w, REF_THUMB));
        let name = Pos2::new(row.min.x + self.indent, row.min.y);
        let name = Rect::from_min_max(name, row.max);
        draw_label(ui, name, label, self.help, LABEL_W - self.indent);

        // Thumb: bg-window frame, live preview or typed icon, 2px type edge.
        let thumb = Rect::from_min_size(
            Pos2::new(row.min.x + LABEL_W, row.min.y),
            Vec2::splat(REF_THUMB),
        );
        ui.painter().rect_filled(thumb, 3.0, style.palette.window);
        ui.painter()
            .rect_stroke(thumb, 3.0, 1.0, style.palette.stroke);
        if let Some(tex) = thumb_tex {
            let inner = Rect::from_min_max(
                Pos2::new(thumb.min.x + 1.0, thumb.min.y + 1.0),
                Pos2::new(thumb.max.x - 1.0, thumb.max.y - 1.0),
            );
            ui.ctx_mut().paint.push(PaintCmd::Image {
                rect: inner,
                uv_min: Pos2::new(0.0, 0.0),
                uv_max: Pos2::new(1.0, 1.0),
                tint: Color::WHITE,
                texture: tex,
            });
        } else if let Some(tex) = type_icon {
            paint_icon(ui, tex, thumb.center(), 32.0, own_colors(missing));
        }
        ui.painter().rect_filled(
            Rect::from_min_max(
                Pos2::new(thumb.min.x + 1.0, thumb.max.y - 3.0),
                Pos2::new(thumb.max.x - 1.0, thumb.max.y - 1.0),
            ),
            0.0,
            tcol,
        );
        if missing {
            ui.painter().circle_filled(
                Pos2::new(thumb.max.x - 7.0, thumb.min.y + 7.0),
                3.5,
                status.error,
            );
        }

        // Name dropdown — the picker trigger.
        let name_x = thumb.max.x + 6.0;
        let name_w = (row.max.x - name_x).max(80.0);
        let name_rect =
            Rect::from_min_size(Pos2::new(name_x, row.min.y), Vec2::new(name_w, FIELD_H));
        // The field opens the list: `Mesh Renderer/Mesh`, with the strip's buttons and
        // the list's rows under it.
        let file = std::path::Path::new(path).file_name();
        let file = file.map(|name| name.to_string_lossy().to_string());
        let (text, color) = match &file {
            None if self.mixed => (MIXED, style.palette.text_secondary),
            None => ("None", style.palette.text_secondary),
            Some(file) if missing => (&**file, status.error),
            Some(file) => (&**file, style.palette.text),
        };
        let field = PickField {
            id: pid,
            rect: name_rect,
            name: label,
            script_value: if self.mixed { MIXED } else { path },
            shown: text,
            color,
            icon: None,
            note: missing.then_some("missing"),
            waits: false,
        };
        field.show(ui);

        // Utility strip: use-browser-selection / locate / reset.
        let strip_y = name_rect.max.y + 4.0;
        let browser_pick = asset_browser
            .selection
            .primary()
            .and_then(|id| asset_browser.registry.get(id))
            .filter(|m| asset_browser.registry.can_be_picked(m, allowed_types))
            .map(|m| with_slashes(&m.path));
        let mut bx = name_x;
        let mut strip_btn =
            |ui: &mut Ui, key: &str, tip: &str, icon: Option<TextureId>, enabled: bool| {
                let r = Rect::from_min_size(Pos2::new(bx, strip_y), Vec2::new(22.0, 18.0));
                bx += 26.0;
                let resp = ui.named(label, |ui| {
                    ui.name_next(key);
                    let resp = ui.interact(pid.with(key), r);
                    if let Some(node) = ui.record(pid.with(key), WidgetKind::Button, "", r) {
                        node.enabled = enabled;
                    }
                    resp
                });
                let style = ui.style();
                let fill = if resp.hovered && enabled {
                    style.palette.hover
                } else {
                    style.palette.elevated
                };
                ui.painter().rect_filled(r, 3.0, fill);
                ui.painter().rect_stroke(r, 3.0, 1.0, style.palette.stroke);
                let tint = if enabled {
                    style.palette.text_secondary
                } else {
                    style.palette.text_disabled
                };
                if let Some(tex) = icon {
                    paint_icon(ui, tex, r.center(), 16.0, tint);
                } else {
                    let t = "R";
                    let sz = ui.painter().measure_text(t, 9.5, None);
                    ui.painter().text_family(
                        Pos2::new(r.center().x - sz.x * 0.5, r.center().y - sz.y * 0.5),
                        t,
                        9.5,
                        tint,
                        None,
                        FontFamily::Mono,
                    );
                }
                if resp.hovered {
                    ui.tooltip_for(r, tip);
                }
                resp.clicked && enabled
            };
        if strip_btn(
            ui,
            "use selection",
            "Use the one that is selected in the asset browser",
            icons.get("eyedropper").copied(),
            browser_pick.is_some(),
        ) {
            chosen = browser_pick;
        }
        if strip_btn(
            ui,
            "locate",
            "Show it in the asset browser",
            icons.get("locate").copied(),
            meta.is_some(),
        ) {
            if let Some(m) = &meta {
                asset_browser.selection.select(m.id);
                if let Some(parent) = m.path.parent() {
                    asset_browser.current_folder = parent.to_path_buf();
                }
            }
        }
        let key = self.end.map_or("reset", End::name);
        let icon = match self.end {
            Some(End::Remove) => icons.get("delete").copied(),
            _ => None,
        };
        let tip = self.end.map_or("It has the default".into(), End::tip);
        let clicked = strip_btn(ui, key, &tip, icon, self.end.is_some());

        // Picker popover (E3): search + type chip, list, actions, mono footer.
        if Popup::is_open(ui, pid) {
            let current = (!self.mixed).then_some(path);
            let picked = ui.named(label, |ui| {
                asset_picker(
                    ui,
                    pid,
                    current,
                    allowed_types,
                    asset_browser,
                    icons,
                    name_rect,
                )
            });
            chosen = picked.or(chosen);
        }
        ui.add_space(4.0);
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
    allowed_types: &[AssetType],
    asset_browser: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    anchor: Rect,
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
        .map(|path| (path.to_string(), path.rsplit('/').next().unwrap_or(path)))
        .map(|(path, name)| pick(path.clone(), name, path, None));
    let assets = assets.into_iter().map(|asset| {
        let image = asset_browser.thumbnails.crusty_texture_id(asset);
        let words = format!("{}\n{}", asset.filename(), asset.tags.join("\n"));
        pick(with_slashes(&asset.path), &asset.display_name, words, image)
    });
    let picks: Vec<_> = primitives.chain(assets).collect();

    let mut chosen = None;
    let list = PickList {
        id,
        anchor,
        nothing: Some("None"),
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
        if action_row(ui, id.with("clear_ref"), "Clear", current != Some("")) {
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
    let rect = ui.allocate(Vec2::new(width, 18.0));
    let color = ui.style().palette.text_disabled;
    let (esc, font, mono) = ("Esc", 9.5, FontFamily::Mono);
    let y = rect.min.y + 3.0;
    let at = Pos2::new(rect.min.x + 6.0, y);
    let end = ui.painter().measure_text_family(esc, font, None, mono).x;
    ui.painter().text_family(at, count, font, color, None, mono);
    let at = Pos2::new(rect.max.x - 6.0 - end, y);
    ui.painter().text_family(at, esc, font, color, None, mono);
}
