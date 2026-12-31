//! Draws the tab of a material or an instance: the lit preview, and its values.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers};
use crusty_gui::math::{Color, Rect, Vec2};
use crusty_gui::widgets::{ColorField, DragValue, FormRow, Note};
use glam::{Quat, Vec3};
use schema::Value;

use super::material::{MaterialDoc, MaterialField, PreviewShape, TextureSlot};
use super::material_preview::BACKDROP;
use super::{bar_button, note, read_again, split_bar, Panel};
use crate::engine::assets::asset_type::AssetType;
use crate::engine::editor::anim_preview_crusty::centred_text;
use crate::engine::editor::asset_browser::AssetBrowserEvent;
use crate::engine::editor::asset_field_crusty::AssetField;
use crate::engine::editor::document_frame::{section, section_that_is, DocumentFrame};
use crate::engine::editor::mesh_editor::MeshPreviewState;
use crate::engine::editor::mesh_editor_crusty::{orbit_controls, ORBIT_FRAME_HINTS};
use crate::engine::editor::row_layout::{label_width, End};
use crate::engine::editor::widgets::{segmented_control, segmented_width};
use crate::engine::math::axes::right_of;

const HINTS: &[(&str, &str)] = &[
    ORBIT_FRAME_HINTS[0],
    ("Ctrl+Drag", "Turn light"),
    ORBIT_FRAME_HINTS[1],
    ORBIT_FRAME_HINTS[2],
    ORBIT_FRAME_HINTS[3],
];
/// With less room than this the maps of the parent are folded at first: below them would be
/// what can be changed.
const HIGH: f32 = 520.0;

/// Brighter than any screen, and still not so much that the drag gets coarse.
const MOST_GLOW: f32 = 100.0;

pub(super) fn show(ui: &mut Ui, rect: Rect, doc: &mut MaterialDoc, mut panel: Panel) {
    let input = &ui.ctx().input;
    if !input.pointer_down && !input.pointer_released {
        doc.end_drag();
    }
    doc.is_drawn = true;
    let path = doc.path.clone();
    let (kind, icon) = match doc.is_instance() {
        true => ("Material Instance", "material-instance"),
        false => ("Material", "material"),
    };
    let frame = DocumentFrame {
        path: &path,
        kind,
        icon: panel.icon(icon),
        color: "materials",
        hints: HINTS,
    };
    let mut both = (doc, &mut panel);
    frame.show(
        ui,
        rect,
        &mut both,
        |ui, room, (doc, panel)| canvas(ui, room, doc, panel),
        |ui, (doc, panel)| details(ui, doc, panel),
    );
}

fn canvas(ui: &mut Ui, room: Rect, doc: &mut MaterialDoc, panel: &mut Panel) {
    let (bar, view) = split_bar(ui, room);
    let style = ui.style();
    let pad = style.spacing.padding;
    let height = style.metrics.control_height;
    let left = bar.min + Vec2::new(pad, (bar.height() - height) * 0.5);
    let button = bar.max.x - pad - height;
    let labels = &PreviewShape::LABELS;
    let width = segmented_width(ui, labels).min((button - pad - left.x).max(1.0));
    let shapes = Rect::from_min_size(left, Vec2::new(width, height));
    let now = PreviewShape::ALL.iter().position(|it| *it == doc.shape);
    let now = now.unwrap_or_default();
    let clicked = segmented_control(ui, "shape", shapes, labels, now, true);
    if let Some(shape) = clicked.and_then(|at| PreviewShape::ALL.get(at)) {
        doc.shape = *shape;
    }
    let icon = panel.icon("focus");
    let tip = "Frame (F)\nThe light goes back, too";
    let frame = bar_button(ui, bar, button, "Frame", icon, tip).show(ui);
    if frame.clicked || panel.has_key(ui, Key::Char('f')) {
        // The next one is made with the camera of a new one.
        doc.preview = None;
    }

    ui.painter().rect_filled(view, 0.0, BACKDROP);
    let Some((_, target)) = &mut doc.preview else {
        return;
    };
    target.size = ui.ctx().pixel_size(view);
    match panel.texture {
        Some(texture) => ui.painter().image(view, texture, Color::WHITE),
        None => {
            let color = style.palette.text_secondary;
            let text = "Loading the preview\u{2026}";
            centred_text(
                ui,
                view.center(),
                text,
                style.fonts.body,
                color,
                view.width(),
            );
        }
    }
    let before = (target.orbit_yaw, target.orbit_pitch);
    orbit_controls(ui, view, Id::new(("material view", &doc.path)), target);
    if ui.ctx().input.modifiers.contains(Modifiers::CTRL) {
        let (yaw, pitch) = (target.orbit_yaw - before.0, target.orbit_pitch - before.1);
        (target.orbit_yaw, target.orbit_pitch) = before;
        turn_light(target, yaw, pitch);
    }
}

/// The lights go with the pointer, and the camera stays: a metal shows only by its highlights.
fn turn_light(target: &mut MeshPreviewState, yaw: f32, pitch: f32) {
    /// How much faster than the camera.
    const TIMES: f32 = 2.0;
    let forward = (target.orbit_target - target.camera_position()).normalize();
    let turn = Quat::from_axis_angle(right_of(forward, Vec3::Z), pitch * TIMES)
        * Quat::from_rotation_z(-yaw * TIMES);
    target.light = (turn * target.light).normalize();
}

fn details(ui: &mut Ui, doc: &mut MaterialDoc, panel: &mut Panel) {
    if doc.changed_on_disk && read_again(ui, "this file") {
        if let Err(why) = doc.read_again() {
            log::warn!("{}: {why}", doc.path);
        }
    }
    if doc.is_instance() {
        section(ui, "Parent", |ui| parent(ui, doc, panel));
    }
    section(ui, "Color", |ui| {
        color_row(ui, doc, panel, MaterialField::BaseColor);
        if !doc.is_instance() {
            texture_row(ui, doc, panel, TextureSlot::BaseColor);
        }
    });
    section(ui, "Surface", |ui| {
        let help =
            "0 is not a metal, 1 is one. The blue of the metal-rough map is taken times this";
        share_row(ui, doc, "Metallic", help, MaterialField::Metallic);
        let help = "0 is a mirror, 1 has no highlight. The green of the map is taken times this";
        share_row(ui, doc, "Roughness", help, MaterialField::Roughness);
        if !doc.is_instance() {
            texture_row(ui, doc, panel, TextureSlot::MetalRough);
            texture_row(ui, doc, panel, TextureSlot::Normal);
            texture_row(ui, doc, panel, TextureSlot::Occlusion);
        }
    });
    section(ui, "Emissive", |ui| {
        color_row(ui, doc, panel, MaterialField::Emissive);
        strength_row(ui, doc);
    });
    if doc.is_instance() {
        // Nothing to change: last.
        let is_open = ui.clip_rect().height() >= HIGH;
        section_that_is(ui, "Maps of the Parent", is_open, |ui| {
            for slot in TextureSlot::ALL {
                texture_row(ui, doc, panel, slot);
            }
        });
    }
}

fn parent(ui: &mut Ui, doc: &mut MaterialDoc, panel: &mut Panel) {
    let path = doc.parent_path().unwrap_or_default().to_string();
    let field = AssetField {
        help: "Its textures are used, and its values wherever this one has none of its own",
        can_be_none: false,
        ..AssetField::new(
            Id::new(("material parent", &doc.path)),
            "Parent",
            &[AssetType::Material],
        )
    };
    let (_, chosen) = field.show(ui, &path, panel.assets, panel.icons);
    // Of this frame only: a click on one that cannot be is a short way.
    let refused = Id::new(("refused parent", &doc.path));
    if let Some(chosen) = chosen {
        let result = match chosen == path {
            true => Ok(()),
            false => doc.set_parent(&chosen),
        };
        ui.ctx_mut().memory.data_insert(refused, result.err());
    }
    let why = ui.ctx().memory.data_get::<Option<String>>(refused).cloned();
    let why = why.flatten();
    let why = why.or(doc.parent_problem().map(String::from));
    if let Some(why) = why {
        note(ui, Note::new(&why).warning());
        return;
    }
    let own = match doc.count_own() {
        0 => "Changes nothing yet".to_string(),
        own => format!("Changes {own} of {} values", MaterialField::FACTORS.len(),),
    };
    let registry = &panel.assets.registry;
    let id = registry.get_by_path(path.as_ref()).map(|meta| meta.id);
    let button = id.is_some().then_some("Open Parent");
    if let (true, Some(id)) = (note(ui, Note::new(&own).button(button)), id) {
        let opened = AssetBrowserEvent::AssetOpened { id };
        panel.assets.events.push(opened);
    }
}

/// A row that goes back to the parent, or to the default.
fn row<'a>(
    ui: &Ui,
    doc: &MaterialDoc,
    label: &'a str,
    what: MaterialField,
    default: impl FnOnce() -> Option<String>,
) -> FormRow<'a> {
    let default = doc.is_own(what).then(default).flatten();
    FormRow::new(label)
        .label_width(label_width(ui.available_size().x))
        .reset_to(match doc.is_instance() {
            true => "the parent",
            false => "the default",
        })
        .reset(default)
}

fn color_row(ui: &mut Ui, doc: &mut MaterialDoc, panel: &mut Panel, what: MaterialField) {
    let is_base = what == MaterialField::BaseColor;
    let (label, help) = match is_base {
        true => ("Base color", "Taken times the color map"),
        false => (
            "Glow color",
            "The light that it gives by itself. Black gives none",
        ),
    };
    let (before, strength) = match is_base {
        true => {
            let [r, g, b, _] = doc.factors().base_color;
            ([r, g, b], 1.0)
        }
        false => doc.glow(),
    };
    let default = || {
        let default = doc.default_factors()?;
        let [r, g, b, _] = default.base_color;
        let color = if is_base { [r, g, b] } else { default.emissive };
        Some(hex(color))
    };
    let row = row(ui, doc, label, what, default).help(help);
    let mut color = Color::rgb(before[0], before[1], before[2]);
    let icon = panel.icon("eyedropper");
    let inspector = &mut *panel.inspector;
    let out = row.show(ui, |ui| {
        let field = ColorField::new(label, &mut color)
            .alpha(false)
            .swatches(&mut inspector.crusty_swatches)
            .eyedropper(&mut inspector.crusty_eyedropper, icon);
        field.show(ui).edited.contains(&true)
    });
    if out.reset {
        doc.reset(what);
    } else if out.inner {
        let new = [color.r, color.g, color.b];
        match is_base {
            true => doc.change(what, |factors| {
                factors.base_color[..3].copy_from_slice(&new);
            }),
            false => doc.set_glow(new, strength),
        }
    }
}

fn hex(color: [f32; 3]) -> String {
    let most = color.into_iter().fold(1.0_f32, f32::max);
    let [r, g, b, _] = Color::rgb(color[0] / most, color[1] / most, color[2] / most).to_srgb_u8();
    match most > 1.0 {
        true => format!("#{r:02X}{g:02X}{b:02X} \u{D7} {most:.1}"),
        false => format!("#{r:02X}{g:02X}{b:02X}"),
    }
}

/// A number from 0 to 1.
fn share_row(ui: &mut Ui, doc: &mut MaterialDoc, label: &str, help: &str, what: MaterialField) {
    let of = |factors: super::material::Factors| match what {
        MaterialField::Metallic => factors.metallic,
        _ => factors.roughness,
    };
    let mut value = of(doc.factors());
    let default = || doc.default_factors().map(|it| of(it).to_string());
    let out = row(ui, doc, label, what, default)
        .help(help)
        .show(ui, |ui| {
            DragValue::new(&mut value)
                .range(0.0..=1.0)
                .range_line(true)
                .speed(0.005)
                .min_decimals(2)
                .width(ui.available_size().x)
                .show_full(ui)
                .changed
        });
    if out.reset {
        doc.reset(what);
    } else if out.inner {
        doc.change(what, |factors| match what {
            MaterialField::Metallic => factors.metallic = value,
            _ => factors.roughness = value,
        });
    }
}

fn strength_row(ui: &mut Ui, doc: &mut MaterialDoc) {
    let (color, mut strength) = doc.glow();
    // The arrow of the color has all of it. This one is for a color that is to stay.
    let is_changed = doc.is_own(MaterialField::Emissive) && strength != 1.0;
    let row = FormRow::new("Glow strength")
        .reset(is_changed.then_some("1.0"))
        .help("How many times brighter than its color. Bloom shows from about 1 on")
        .label_width(label_width(ui.available_size().x));
    let changed = row.show(ui, |ui| {
        DragValue::new(&mut strength)
            .range(0.0..=MOST_GLOW)
            .speed(0.05)
            .min_decimals(1)
            .width(ui.available_size().x)
            .show_full(ui)
            .changed
    });
    if changed.reset {
        doc.set_glow(color, 1.0);
        doc.end_drag();
    } else if changed.inner {
        doc.set_glow(color, strength);
    }
}

fn texture_row(ui: &mut Ui, doc: &mut MaterialDoc, panel: &mut Panel, slot: TextureSlot) {
    let path = doc.texture(slot);
    let problem = doc.problems.iter().find(|(of, _)| *of == slot);
    let problem = problem.map(|(_, why)| why.clone());
    let types = &[AssetType::Texture];
    let id = Id::new(("material texture", &doc.path, slot.label()));
    if doc.is_instance() {
        // It is that of the parent, and no field of this file.
        let parent = doc.parent_path().unwrap_or_default().to_string();
        let field = AssetField {
            help: "It comes from the parent. Open that to change it",
            is_read_only: true,
            is_compact: path.is_empty(),
            parent: Some(&parent),
            warning: problem.as_deref(),
            ..AssetField::new(id, slot.label(), types)
        };
        field.show(ui, &path, panel.assets, panel.icons);
    } else {
        let default = Value::Text(String::new());
        let is_own = doc.is_own(MaterialField::Texture(slot));
        let field = AssetField {
            help: match slot {
                TextureSlot::BaseColor => "Taken times the base color",
                TextureSlot::Normal => "Fine bumps and dents, as a tangent-space map",
                TextureSlot::MetalRough => "Green is the roughness, blue is the metal",
                TextureSlot::Occlusion => "Red is how much of the light around gets there",
            },
            end: is_own.then_some(End::Reset(&default)),
            is_changed: is_own,
            // Four empty pictures would push the rest out of a small window.
            is_compact: path.is_empty(),
            warning: problem.as_deref(),
            ..AssetField::new(id, slot.label(), types)
        };
        let (reset, chosen) = field.show(ui, &path, panel.assets, panel.icons);
        if reset {
            doc.reset(MaterialField::Texture(slot));
        } else if let Some(chosen) = chosen {
            doc.set_texture(slot, &chosen);
            doc.end_drag();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_brighter_than_white_says_so() {
        let red = hex([1.0, 0.0, 0.0]);
        assert!(red.ends_with("FF0000"), "{red}");
        assert_eq!(hex([4.0, 0.0, 0.0]), format!("{red} \u{D7} 4.0"));
    }
}
