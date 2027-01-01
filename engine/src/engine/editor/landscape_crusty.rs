//! The part of the inspector that chooses and sets the brush for the ground of a world, and the
//! materials that it is painted with.

use std::collections::HashMap;

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, Button, DragValue, FormRow, Note, Popup, Tooltip};
use game_shared::paint::{PaintMaterial, LAYERS, METRES};

use super::asset_browser::AssetBrowserPanel;
use super::asset_browser_crusty::DragAsset;
use super::asset_field_crusty::{asset_picker, AssetField};
use super::icons::{own_colors, paint_icon};
use super::inspector_crusty::property_row;
use super::keymap::{Action, Keymap};
use super::pick_list::{self, line_text};
use super::property_panel::{section, Bar};
use super::row_layout::{draw_label, label_width, LabelOf, END_W, FIELD_H, ICON_BUTTON};
use super::sculpt_mode::{
    material_name, Landscape, MaterialRequest, SculptMode, PAINT_TOOLS, TOOLS,
};
use super::widgets::{segmented_control, segmented_width};
use crate::engine::assets::asset_source::with_slashes;
use crate::engine::assets::asset_type::AssetType;

/// A material in the list, with its picture.
const LAYER_H: f32 = 30.0;

/// The tools that shape and paint the ground.
pub(super) fn landscape_section(
    ui: &mut Ui,
    landscape: &mut Landscape<'_>,
    assets: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    keymap: &Keymap,
) {
    // The icon of the world is in the header above it.
    section(ui, Bar::new(None, "Landscape"), |ui| {
        let mode = &mut *landscape.mode;
        let line = control_line(ui);
        let active = usize::from(mode.paints);
        let labels = ["Sculpt", "Paint"];
        // `Mode/Paint`: one of the tools has the same name.
        let what = ui.named("Mode", |ui| {
            segmented_control(ui, "landscape mode", line, &labels, active, true)
        });
        if let Some(clicked) = what {
            mode.set_paints(clicked == 1);
            mode.turn_on();
        }
        // Two rows of choices, of which each is about something else.
        ui.add_space(8.0);
        if !mode.paints {
            tools(ui, mode);
            sliders(ui, mode, keymap);
        } else if let Err(why) = landscape.paint.check() {
            // The mode would do nothing.
            note(ui, &format!("The ground cannot be painted: {why}."));
            return;
        } else {
            tools(ui, mode);
            sliders(ui, mode, keymap);
            layers(ui, mode, landscape.paint.materials(), assets, icons);
        }
        if !mode.is_on() {
            note(ui, "Choose a tool to turn the brush on.");
        }
        if !mode.paints {
            note(ui, "Entities on the ground stay where they are.");
        }
    });
}

fn note(ui: &mut Ui, text: &str) {
    Note::new(text).show(ui);
}

fn control_line(ui: &mut Ui) -> Rect {
    ui.allocate(Vec2::new(ui.available_size().x - END_W, FIELD_H))
}

/// The line of the tools, behind the label. It is the same for both modes, whose first field is
/// as high then: the one with more tools says whether they have room there.
fn tools_line(ui: &mut Ui) -> Rect {
    const LABEL: &str = "Brush";
    // The words can be close to the edges.
    const CLOSER: f32 = 10.0;
    let least = segmented_width(ui, &TOOLS.map(|it| it.1)) - CLOSER * TOOLS.len() as f32;
    let all = ui.allocate(Vec2::new(ui.available_size().x, FIELD_H));
    let end = all.max.x - END_W;
    let mut start = label_width(all.width());
    if end - all.min.x - start < least {
        // In a narrow panel they begin right behind the label.
        let font = ui.style().fonts.body;
        start = ui.painter().measure_text(LABEL, font, None).x + 12.0;
    }
    let about = LabelOf {
        text: LABEL,
        help: "What the brush does. A click on the one that is on turns it off",
        ..Default::default()
    };
    draw_label(ui, all, all, about, start);
    Rect::from_min_max(
        Pos2::new(all.min.x + start, all.min.y),
        Pos2::new(end, all.max.y),
    )
}

/// A click on the one that is on turns the brush off.
fn tools(ui: &mut Ui, mode: &mut SculptMode) {
    let (labels, at): (Vec<&str>, _) = match mode.paints {
        true => (
            PAINT_TOOLS.map(|(_, label)| label).into(),
            PAINT_TOOLS.iter().position(|it| it.0 == mode.paint_tool),
        ),
        false => (
            TOOLS.map(|(_, label)| label).into(),
            TOOLS.iter().position(|it| it.0 == mode.tool),
        ),
    };
    let active = at.filter(|_| mode.is_on()).unwrap_or(usize::MAX);
    let line = tools_line(ui);
    // Outside of the row: for scripts a tool is `Landscape/Lower`.
    let clicked = segmented_control(ui, "sculpt tool", line, &labels, active, true);
    if let Some(clicked) = clicked {
        match clicked == active {
            true => mode.turn_off(),
            false => mode.turn_on(),
        }
        match mode.paints {
            true => mode.paint_tool = PAINT_TOOLS[clicked].0,
            false => mode.tool = TOOLS[clicked].0,
        }
    }
}

fn sliders(ui: &mut Ui, mode: &mut SculptMode, keymap: &Keymap) {
    let radius = "How far the brush reaches from its middle.";
    let falloff = "How much of the brush fades out towards its edge.";
    let strength = "How much it does each time that it comes down. It does so while it \
                    moves, and while the button is held.";
    let (percent, radius_range) = (0.0..=100.0, mode.radius_range());
    for (label, value, range, unit, tip, less, more) in [
        (
            "Radius",
            &mut mode.radius,
            radius_range,
            "m",
            radius,
            Action::BRUSH_SMALLER,
            Action::BRUSH_LARGER,
        ),
        (
            "Falloff",
            &mut mode.falloff,
            percent.clone(),
            "%",
            falloff,
            Action::BRUSH_HARDER,
            Action::BRUSH_SOFTER,
        ),
        (
            "Strength",
            &mut mode.strength,
            percent,
            "%",
            strength,
            Action::BRUSH_WEAKER,
            Action::BRUSH_STRONGER,
        ),
    ] {
        property_row(ui, label, |ui| {
            let width = ui.available_size().x;
            let field = DragValue::new(value).range(range).speed(0.5).unit(unit);
            // Metres have their digits from the unit; a share is whole, and has its line.
            let is_share = unit == "%";
            let field = if is_share { field.decimals(0) } else { field };
            let field = field.width(width).height(FIELD_H);
            let field = field.range_line(is_share).fill(ui.style().palette.input);
            let field = field.show(ui);
            if field.hovered {
                let key = |action| keymap.chord_label(action).unwrap_or_default();
                let tip = format!("{label} ({} and {})\n{tip}", key(less), key(more));
                Tooltip::new(tip).show_for(ui, field.rect);
            }
        });
    }
    ui.add_space(4.0);
}

/// The materials of the ground, of which one is selected, and what can be changed of that.
fn layers(
    ui: &mut Ui,
    mode: &mut SculptMode,
    materials: &[PaintMaterial],
    assets: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
) {
    let selected = mode.selected(materials.len());
    for (layer, it) in materials.iter().enumerate() {
        let asked = layer_row(ui, layer, it, layer == selected, assets, icons);
        if asked.is_selected {
            mode.layer = layer;
        }
        if asked.has_keys {
            mode.list_has_keys(ui.ctx().frame_index());
        }
        if let Some(material) = asked.material {
            mode.asked = Some(MaterialRequest::Use { layer, material });
        } else if asked.is_removed {
            mode.asked = Some(MaterialRequest::Remove { layer });
        }
    }
    if let Some(it) = materials.get(selected) {
        // Of the chosen one, and always at the same place: no row of the list moves.
        ui.add_space(4.0);
        material_of(ui, mode, selected, it, assets, icons);
        tile_size(ui, mode, selected, it);
    }
    ui.add_space(4.0);
    if materials.len() == 1 {
        note(ui, "Add a material to paint with.");
    }
    add_button(ui, mode, materials, assets, icons);
    ui.add_space(4.0);
}

fn layer_name(layer: usize) -> String {
    format!("Layer {}", layer + 1)
}

/// What somebody did with the row of a material.
#[derive(Default)]
struct RowAsked {
    is_selected: bool,
    /// Another one is to be in its place.
    material: Option<String>,
    is_removed: bool,
    /// The pointer or the keyboard is at it, so Del is for the list.
    has_keys: bool,
}

/// One material: its picture, its name, and at the end "Base" or the way out.
fn layer_row(
    ui: &mut Ui,
    layer: usize,
    material: &PaintMaterial,
    is_selected: bool,
    assets: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
) -> RowAsked {
    const PAD: f32 = 6.0;
    const PICTURE: f32 = 24.0;
    let width = ui.available_size().x;
    let rect = ui.allocate(Vec2::new(width, LAYER_H));
    let rect = Rect::from_min_max(rect.min, Pos2::new(rect.max.x - END_W, rect.max.y));
    let id = Id::new("ground layer").with(layer);
    let name = material_name(&material.material);
    let label = layer_name(layer);
    ui.name_next(&label);
    let row = ui.interact(id, rect);
    if let Some(node) = ui.record(id, WidgetKind::Selectable, &label, rect) {
        node.checked = Some(is_selected);
        node.text = name.to_string();
    }
    let is_pointed = ui.contains_pointer(rect);
    let style = ui.style();
    let rounding = style.rounding.small;
    if is_selected {
        ui.painter().selected_row(rect, rounding, &style);
    } else if row.hovered {
        ui.painter().hovered_row(rect, rounding, &style);
    }
    let at = Pos2::new(rect.min.x + PAD, rect.center().y - PICTURE * 0.5);
    let picture = Rect::from_min_size(at, Vec2::splat(PICTURE));
    let is_missing = picture_of(ui, picture, &material.material, assets, icons);

    // The ground has the first one where nothing else is painted.
    let mut end = rect.max.x - END_W;
    if layer == 0 {
        end = rect.max.x - PAD;
        const BASE: &str = "Base";
        let width = ui.painter().measure_text(BASE, style.fonts.body, None).x;
        end -= width;
        let color = style.palette.text_secondary;
        line_text(ui, end, rect, width + 1.0, BASE, color);
        end -= 8.0;
    }
    let left = picture.max.x + PAD;
    let room = (end - left).max(1.0);
    let color = match is_missing {
        true => super::theme::Palette::invariant_status().error,
        false => style.palette.text,
    };
    pick_list::name_text(ui, left, rect, room, name, color);
    if row.hovered {
        let what = match layer {
            _ if is_missing => "This file is not there.",
            0 => "The ground has it where nothing else is painted.",
            _ if is_selected => "The brush paints with it.",
            _ => "Click to paint with it.",
        };
        let tip = format!("{}\n{what}", material.material);
        Tooltip::new(tip).show_for(ui, rect);
    }
    let material = dropped_material(ui, rect);
    let is_removed = way_out(ui, rect, layer, name, is_selected || is_pointed, icons);
    RowAsked {
        is_selected: row.clicked && !is_removed,
        material,
        is_removed,
        has_keys: is_pointed,
    }
}

/// How much further right the label of what belongs to the chosen row begins.
const INDENT: f32 = 12.0;

/// Another one replaces it wherever it is painted.
fn material_of(
    ui: &mut Ui,
    mode: &mut SculptMode,
    layer: usize,
    material: &PaintMaterial,
    assets: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
) {
    let id = Id::new("ground material").with(layer);
    let field = AssetField {
        help: "Another one replaces it wherever it is painted",
        indent: INDENT,
        can_be_none: false,
        is_compact: true,
        ..AssetField::new(id, "Material", &[AssetType::Material])
    };
    let (_, chosen) = ui.named(&layer_name(layer), |ui| {
        field.show(ui, &material.material, assets, icons)
    });
    if let Some(material) = chosen.filter(|it| *it != material.material) {
        mode.asked = Some(MaterialRequest::Use { layer, material });
    }
    // Del is for the list.
    if ui.ctx().memory.focused_widget == Some(id.with("field")) {
        mode.list_has_keys(ui.ctx().frame_index());
    }
}

/// The bin at the end of a row, and the menu of the row. The base has none: it is the ground
/// where nothing is painted.
fn way_out(
    ui: &mut Ui,
    row: Rect,
    layer: usize,
    name: &str,
    is_shown: bool,
    icons: &HashMap<String, TextureId>,
) -> bool {
    let label = layer_name(layer);
    let mut is_removed = false;
    if layer > 0 && is_shown {
        let at = Pos2::new(
            row.max.x - ICON_BUTTON - 3.0,
            row.center().y - ICON_BUTTON * 0.5,
        );
        let place = Rect::from_min_size(at, Vec2::splat(ICON_BUTTON));
        let palette = ui.style().palette;
        let color = match ui.contains_pointer(place) {
            true => super::theme::Palette::invariant_status().error,
            false => palette.text_secondary,
        };
        let tip = format!("Remove {name} (Del)\nThe materials below it are where it is painted");
        let bin = Button::new("")
            .icon(icons.get("delete").copied())
            .icon_tint(color)
            .ghost()
            // It goes with the click, and Ctrl+Z must still undo.
            .takes_focus(false)
            .tooltip(tip)
            .at(place);
        is_removed = ui.named(&label, |ui| {
            ui.name_next("remove");
            bin.show(ui).clicked
        });
    }
    ui.named(&label, |ui| {
        ui.context_menu_for(("ground layer", layer), row, |ui| {
            let why = (layer == 0).then_some("The base is the ground where nothing is painted");
            is_removed |= ui.menu_item_danger("Remove Material", Some("Del"), why);
        });
    });
    is_removed
}

fn tile_size(ui: &mut Ui, mode: &mut SculptMode, layer: usize, material: &PaintMaterial) {
    let column = label_width(ui.available_size().x);
    let row = FormRow::new("Tile size").label_width(column).indent(INDENT);
    let row = row.help("How wide one picture of the material is on the ground");
    row.show(ui, |ui| {
        let width = ui.available_size().x;
        let mut metres = material.metres;
        let speed = f64::from(metres) * 0.01;
        let field = DragValue::new(&mut metres).range(METRES).speed(speed);
        let field = field.unit("m").width(width).height(FIELD_H);
        let field = field.fill(ui.style().palette.input);
        if field.show_full(ui).changed && metres != material.metres {
            mode.asked = Some(MaterialRequest::Resize { layer, metres });
        }
    });
}

fn dropped_material(ui: &mut Ui, rect: Rect) -> Option<String> {
    let is_material = |it: &DragAsset| it.asset_type == AssetType::Material;
    if ui.dnd_hovering::<DragAsset>(rect)
        && ui.ctx().dnd.peek::<DragAsset>().is_some_and(is_material)
    {
        let color = ui.style().palette.accent_active;
        ui.painter().rect_stroke(rect, 3.0, 1.0, color);
    }
    let dropped = ui.dnd_drop_target::<DragAsset>(rect);
    let dropped = dropped.filter(|it| is_material(it));
    dropped.map(|it| with_slashes(&it.path))
}

/// Whether there is no such material.
fn picture_of(
    ui: &mut Ui,
    rect: Rect,
    path: &str,
    assets: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
) -> bool {
    let style = ui.style();
    ui.painter().rect_filled(rect, 3.0, style.palette.window);
    let asset = assets.registry.get_by_path(std::path::Path::new(path));
    let is_missing = asset.is_none();
    let thumbnails = &mut assets.thumbnails;
    let picture = asset.and_then(|it| thumbnails.crusty_texture_id(it));
    if let Some(texture) = picture {
        ui.ctx_mut().paint.push(PaintCmd::Image {
            rect,
            uv_min: Pos2::ZERO,
            uv_max: Pos2::new(1.0, 1.0),
            tint: Color::WHITE,
            texture,
        });
    } else if let Some(icon) = icons.get(AssetType::Material.icon()) {
        paint_icon(ui, *icon, rect.center(), 16.0, own_colors(is_missing));
    }
    let edge = style.palette.stroke_strong;
    ui.painter().rect_stroke(rect, 3.0, 1.0, edge);
    is_missing
}

/// Opens the list of all materials, and takes one that is dropped on it.
fn add_button(
    ui: &mut Ui,
    mode: &mut SculptMode,
    materials: &[PaintMaterial],
    assets: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
) {
    if materials.len() >= LAYERS {
        return note(
            ui,
            "A world can have four materials. Change one to use another.",
        );
    }
    let id = Id::new("add ground material");
    let button = Button::add(ui, "Add Material").show(ui);
    if button.clicked {
        pick_list::toggle(ui, id);
    }
    if button.hovered {
        let tip = "One more material to paint with. A world can have four.";
        show_tooltip_for(ui, button.rect, tip);
    }
    let mut chosen = dropped_material(ui, button.rect);
    if Popup::is_open(ui, id) {
        let types = [AssetType::Material];
        let anchor = button.rect;
        let picked = ui.named("Add Material", |ui| {
            asset_picker(ui, id, Some(""), false, &types, assets, icons, anchor, None)
        });
        chosen = picked.or(chosen);
    }
    if let Some(material) = chosen.filter(|it| !it.is_empty()) {
        // It is what one wants to paint with.
        let is_it = |it: &PaintMaterial| it.material.eq_ignore_ascii_case(&material);
        let known = materials.iter().position(is_it);
        let layer = known.unwrap_or(materials.len());
        mode.layer = layer;
        if known.is_none() {
            mode.asked = Some(MaterialRequest::Use { layer, material });
        }
    }
}
