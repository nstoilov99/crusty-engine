//! The part of the inspector that chooses and sets the brush for the ground of a world, and the
//! materials that it is painted with.

use std::collections::HashMap;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{show_tooltip_for, Button, DragValue, HintStrip, Note, Popup, Tooltip};
use game_shared::paint::{PaintMaterial, LAYERS, METRES};
use game_shared::painting::PaintTool;
use game_shared::sculpt::Tool;

use super::asset_browser::AssetBrowserPanel;
use super::asset_browser_crusty::DragAsset;
use super::asset_field_crusty::{asset_picker, AssetSlot};
use super::icons::{own_colors, paint_icon};
use super::inspector_crusty::property_row;
use super::keymap::{Action, Keymap};
use super::pick_list;
use super::property_panel::{section, Bar};
use super::row_layout::{END_W, FIELD_H};
use super::sculpt_mode::{
    material_name, Landscape, MaterialRequest, SculptMode, PAINT_TOOLS, TOOLS,
};
use super::widgets::segmented_control;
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
        ui.add_space(4.0);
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
        let has_one = landscape.paint.materials().len() == 1;
        match () {
            _ if !mode.is_on() => note(ui, "Choose a tool to turn the brush on."),
            _ if mode.paints && has_one => note(ui, "Add a material to paint with."),
            _ => brush_hints(ui, mode),
        }
        if !mode.paints {
            note(ui, "Objects on the ground stay where they are.");
        }
    });
}

fn note(ui: &mut Ui, text: &str) {
    Note::new(text).show(ui);
}

fn control_line(ui: &mut Ui) -> Rect {
    ui.allocate(Vec2::new(ui.available_size().x - END_W, FIELD_H))
}

/// What the mouse does with the brush that is on, as the keys of every other view are said.
fn brush_hints(ui: &mut Ui, mode: &SculptMode) {
    let back = ("Esc", "Cancel the stroke, then exit");
    let hints: &[(&str, &str)] = match (mode.paints, mode.tool, mode.paint_tool) {
        (false, Tool::Raise, _) => &[("Drag", "Raise"), ("Shift", "Lower"), back],
        (false, Tool::Lower, _) => &[("Drag", "Lower"), ("Shift", "Raise"), back],
        (false, Tool::Smooth, _) => &[("Drag", "Even out"), back],
        (false, Tool::Flatten, _) => &[("Drag", "Level to where it begins"), back],
        (true, _, PaintTool::Paint) => &[("Drag", "Paint"), ("Shift", "Erase"), back],
        (true, _, PaintTool::Erase) => &[("Drag", "Erase"), ("Shift", "Paint"), back],
        (true, _, PaintTool::Smooth) => &[("Drag", "Blend the materials"), back],
    };
    let width = ui.available_size().x - END_W;
    HintStrip::new(hints).show_wrapped(ui, width);
}

/// A click on the one that is on turns the brush off.
fn tools(ui: &mut Ui, mode: &mut SculptMode) {
    let line = control_line(ui);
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
    if let Some(clicked) = segmented_control(ui, "sculpt tool", line, &labels, active, true) {
        match clicked == active {
            true => mode.turn_off(),
            false => mode.turn_on(),
        }
        match mode.paints {
            true => mode.paint_tool = PAINT_TOOLS[clicked].0,
            false => mode.tool = TOOLS[clicked].0,
        }
    }
    ui.add_space(4.0);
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
        let asked = if layer == selected {
            let chosen = selected_layer(ui, layer, it, assets, icons);
            tile_size(ui, mode, layer, it);
            ui.add_space(4.0);
            chosen
        } else {
            let (clicked, dropped) = layer_row(ui, layer, it, assets, icons);
            if clicked {
                mode.layer = layer;
            }
            dropped
        };
        if let Some(material) = asked {
            mode.asked = Some(MaterialRequest::Use { layer, material });
        }
    }
    ui.add_space(4.0);
    add_button(ui, mode, materials, assets, icons);
    ui.add_space(4.0);
}

fn layer_name(layer: usize) -> String {
    format!("Layer {}", layer + 1)
}

/// The ground has the first one where nothing else is painted.
fn layer_note(layer: usize) -> &'static str {
    if layer == 0 {
        "Base"
    } else {
        ""
    }
}

/// The row of the one that one paints with is the field of its material: another one replaces
/// it wherever it is painted.
fn selected_layer(
    ui: &mut Ui,
    layer: usize,
    material: &PaintMaterial,
    assets: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
) -> Option<String> {
    const PAD: Vec2 = Vec2::new(6.0, 3.0);
    let label = layer_name(layer);
    let id = Id::new("ground material").with(layer);
    let slot = AssetSlot {
        can_be_none: false,
        note: Some(layer_note(layer)).filter(|note| !note.is_empty()),
        ..AssetSlot::new(id, "Material", &[AssetType::Material])
    };
    let width = ui.available_size().x - END_W;
    let inner = width - 2.0 * PAD.x;
    let height = slot.height(inner) + 2.0 * PAD.y;
    let row = ui.allocate(Vec2::new(width, height));
    ui.name_next(&label);
    if let Some(node) = ui.record(id.with("row"), WidgetKind::Selectable, &label, row) {
        node.checked = Some(true);
        node.text = material_name(&material.material).to_string();
    }
    let style = ui.style();
    ui.painter().selected_row(row, style.rounding.small, &style);
    let place = Rect::from_min_size(row.min + PAD, Vec2::new(inner, height));
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let down = Direction::TopDown;
    let (chosen, _) = ui.run_at(place, down, id.with("slot"), options, |ui| {
        ui.named(&label, |ui| {
            slot.show(ui, &material.material, assets, icons)
        })
    });
    chosen.filter(|it| *it != material.material)
}

fn tile_size(ui: &mut Ui, mode: &mut SculptMode, layer: usize, material: &PaintMaterial) {
    property_row(ui, "Tile size", |ui| {
        let width = ui.available_size().x;
        let mut metres = material.metres;
        let speed = f64::from(metres) * 0.01;
        let field = DragValue::new(&mut metres).range(METRES).speed(speed);
        let field = field.unit("m").width(width).height(FIELD_H);
        let field = field.fill(ui.style().palette.input);
        let shown = field.show_full(ui);
        if shown.changed && metres != material.metres {
            mode.asked = Some(MaterialRequest::Resize { layer, metres });
        }
        if shown.response.hovered {
            let tip = "How wide one picture of the material is on the ground.";
            Tooltip::new(tip).show_for(ui, shown.response.rect);
        }
    });
}

/// One of the others: whether it was clicked, and a material that was dropped on it.
fn layer_row(
    ui: &mut Ui,
    layer: usize,
    material: &PaintMaterial,
    assets: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
) -> (bool, Option<String>) {
    let rect = ui.allocate(Vec2::new(ui.available_size().x - END_W, LAYER_H));
    let id = Id::new("ground layer").with(layer);
    let name = material_name(&material.material);
    let label = layer_name(layer);
    ui.name_next(&label);
    let row = ui.interact(id, rect);
    if let Some(node) = ui.record(id, WidgetKind::Selectable, &label, rect) {
        node.checked = Some(false);
        node.text = name.to_string();
    }

    let style = ui.style();
    let rounding = style.rounding.small;
    if row.hovered {
        let color = style.palette.hover;
        ui.painter().rect_filled(rect, rounding, color);
    }
    let picture = Rect::from_min_size(rect.min + Vec2::new(6.0, 3.0), Vec2::splat(24.0));
    let is_missing = picture_of(ui, picture, &material.material, assets, icons);
    let note = layer_note(layer);
    let font = style.fonts.small;
    let end = rect.max.x - 8.0;
    let note_w = ui.painter().measure_text(note, font, None).x;
    let at = Pos2::new(end - note_w, rect.center().y - font * 0.625);
    let dim = style.palette.text_secondary;
    ui.painter().text(at, note, font, dim, None);
    let left = picture.max.x + 8.0;
    let room = (end - note_w - 8.0 - left).max(0.0);
    let shown = (ui.painter()).elide(name, style.fonts.body, room, Elide::End);
    let color = match is_missing {
        true => super::theme::Palette::invariant_status().error,
        false => style.palette.text,
    };
    pick_list::line_text(ui, left, rect, room, &shown, color);
    if row.hovered {
        let what = match layer {
            _ if is_missing => "This file is not there.",
            0 => "The ground has it where nothing else is painted.",
            _ => "Click to paint with it.",
        };
        let tip = format!("{}\n{what}", material.material);
        Tooltip::new(tip).show_for(ui, rect);
    }
    (row.clicked, dropped_material(ui, rect))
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
