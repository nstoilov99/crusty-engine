//! Draws the tab of a material or an instance: the lit preview, and its values.

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::input::Key;
use crusty_gui::math::{Color, Rect, Vec2};
use crusty_gui::widgets::{Button, ColorPicker, DragValue, FormRow};
use schema::Value;

use super::material::{MaterialDoc, MaterialField, PreviewShape, TextureSlot};
use super::material_preview::BACKDROP;
use super::{bar_button, note, split_bar, Panel};
use crate::engine::assets::asset_source::file_name;
use crate::engine::assets::asset_type::AssetType;
use crate::engine::editor::anim_preview_crusty::centred_text;
use crate::engine::editor::asset_browser::AssetBrowserEvent;
use crate::engine::editor::asset_field_crusty::AssetField;
use crate::engine::editor::document_frame::{section, DocumentFrame};
use crate::engine::editor::mesh_editor_crusty::orbit_controls;
use crate::engine::editor::row_layout::{label_width, End};
use crate::engine::editor::theme;
use crate::engine::editor::widgets::segmented_control;

const HINT: &str = "Left-drag to orbit \u{B7} middle-drag to pan \u{B7} wheel to zoom";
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
        true => ("Material instance", "material-instance"),
        false => ("Material", "material"),
    };
    let frame = DocumentFrame {
        path: &path,
        kind,
        icon: panel.icons.get(icon).copied(),
        color: "materials",
        hint: HINT,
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
    let width = (button - pad - left.x).clamp(1.0, 210.0);
    let shapes = Rect::from_min_size(left, Vec2::new(width, height));
    let now = PreviewShape::ALL.iter().position(|it| *it == doc.shape);
    let now = now.unwrap_or_default();
    let labels = &PreviewShape::LABELS;
    let clicked = segmented_control(ui, "shape", shapes, labels, now, true);
    if let Some(shape) = clicked.and_then(|at| PreviewShape::ALL.get(at)) {
        doc.shape = *shape;
    }
    let icon = panel.icons.get("focus").copied();
    let again = bar_button(ui, bar, button, "Reset view", icon, "Reset the view (F)").show(ui);
    if again.clicked || (panel.has_keys && ui.ctx().input.key_pressed(Key::Char('f'))) {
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
    orbit_controls(ui, view, Id::new(("material view", &doc.path)), target);
}

fn details(ui: &mut Ui, doc: &mut MaterialDoc, panel: &mut Panel) {
    let status = theme::Palette::invariant_status();
    let warning = panel.icons.get("warning").copied();
    if doc.changed_on_disk {
        let text = "Another program changed this file. A save writes what you see here.";
        note(ui, warning, status.warning, text);
        ui.name_next("read again");
        let button = Button::new("Read the file again");
        let button = button.tooltip("Your unsaved changes are lost");
        if button.show(ui).clicked {
            if let Err(why) = doc.read_again() {
                log::warn!("{}: {why}", doc.path);
            }
        }
    }
    if doc.is_instance() {
        section(ui, "Parent", |ui| parent(ui, doc, panel));
    }
    section(ui, "Color", |ui| {
        color_row(ui, doc, panel, MaterialField::BaseColor);
        texture_row(ui, doc, panel, TextureSlot::BaseColor);
    });
    section(ui, "Surface", |ui| {
        let help =
            "0 is not a metal, 1 is one. The blue of the metal-rough map is taken times this";
        share_row(ui, doc, "Metallic", help, MaterialField::Metallic);
        let help = "0 is a mirror, 1 has no highlight. The green of the map is taken times this";
        share_row(ui, doc, "Roughness", help, MaterialField::Roughness);
        texture_row(ui, doc, panel, TextureSlot::MetalRough);
        texture_row(ui, doc, panel, TextureSlot::Normal);
        texture_row(ui, doc, panel, TextureSlot::Occlusion);
    });
    section(ui, "Emissive", |ui| {
        color_row(ui, doc, panel, MaterialField::Emissive);
        strength_row(ui, doc);
    });
}

fn parent(ui: &mut Ui, doc: &mut MaterialDoc, panel: &mut Panel) {
    let status = theme::Palette::invariant_status();
    let path = doc.parent_path().unwrap_or_default().to_string();
    let field = AssetField {
        id: Id::new(("material parent", &doc.path)),
        label: "Parent",
        help: "Its textures are used, and its values wherever this one has none of its own",
        indent: 0.0,
        types: &[AssetType::Material],
        can_be_none: false,
        mixed: false,
        is_own: false,
        end: None,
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
        let icon = panel.icons.get("error").or(panel.icons.get("warning"));
        note(ui, icon.copied(), status.error, &why);
        return;
    }
    let own = match doc.count_own() {
        0 => "None".to_string(),
        own => format!("{own} of {}", MaterialField::FACTORS.len()),
    };
    let secondary = ui.style().palette.text_secondary;
    let width = label_width(ui.available_size().x);
    FormRow::new("Own values")
        .help("How many values are not those of the parent. The arrow in their rows goes back")
        .label_width(width)
        .show(ui, |ui| {
            crusty_gui::widgets::Label::new(own)
                .color(secondary)
                .wrap(false)
                .show(ui)
        });
    let registry = &panel.assets.registry;
    let id = registry.get_by_path(path.as_ref()).map(|meta| meta.id);
    ui.name_next("open parent");
    let button = Button::new("Open the parent").enabled(id.is_some());
    let button = button.icon(panel.icons.get("material").copied());
    if let (true, Some(id)) = (button.show(ui).clicked, id) {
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
    let height = ui.style().metrics.control_height;
    let icon = panel.icons.get("eyedropper").copied();
    let inspector = &mut *panel.inspector;
    let out = row.show(ui, |ui| {
        let mut picker = ColorPicker::new(label, &mut color)
            .alpha(false)
            .width(ui.available_size().x)
            .height(height)
            .swatches(&mut inspector.crusty_swatches)
            .eyedropper(&mut inspector.crusty_eyedropper);
        if let Some(icon) = icon {
            picker = picker.eyedropper_icon(icon);
        }
        picker.show_full(ui).edited.contains(&true)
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
    let row = FormRow::new("Glow strength")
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
    if changed.inner {
        doc.set_glow(color, strength);
    }
}

fn texture_row(ui: &mut Ui, doc: &mut MaterialDoc, panel: &mut Panel, slot: TextureSlot) {
    let status = theme::Palette::invariant_status();
    let path = doc.texture(slot);
    let problem = doc.problems.iter().find(|(of, _)| *of == slot);
    let problem = problem.map(|(_, why)| why.clone());
    if doc.is_instance() {
        // It is that of the parent, and no field of this file.
        let row = FormRow::new(slot.label())
            .help("An instance has the textures of its parent")
            .label_width(label_width(ui.available_size().x));
        let palette = ui.style().palette;
        let (text, color) = match path.is_empty() {
            true => ("None", palette.text_secondary),
            false => (file_name(&path), palette.text),
        };
        let shown = row.show(ui, |ui| {
            let font = ui.style().fonts.body;
            let room = ui.available_size().x;
            let end = crusty_gui::text::Elide::End;
            let text = ui.painter().elide(text, font, room, end);
            let label = crusty_gui::widgets::Label::new(text).color(color);
            label.wrap(false).show(ui)
        });
        if !path.is_empty() {
            crusty_gui::widgets::show_tooltip_for(ui, shown.inner.rect, &path);
        }
    } else {
        let default = Value::Text(String::new());
        let is_own = doc.is_own(MaterialField::Texture(slot));
        let field = AssetField {
            id: Id::new(("material texture", &doc.path, slot.label())),
            label: slot.label(),
            help: match slot {
                TextureSlot::BaseColor => "Taken times the base color",
                TextureSlot::Normal => "Fine bumps and dents, as a tangent-space map",
                TextureSlot::MetalRough => "Green is the roughness, blue is the metal",
                TextureSlot::Occlusion => "Red is how much of the light around gets there",
            },
            indent: 0.0,
            types: &[AssetType::Texture],
            can_be_none: true,
            mixed: false,
            is_own,
            end: is_own.then_some(End::Reset(&default)),
        };
        let (reset, chosen) = field.show(ui, &path, panel.assets, panel.icons);
        if reset {
            doc.reset(MaterialField::Texture(slot));
        } else if let Some(chosen) = chosen {
            doc.set_texture(slot, &chosen);
            doc.end_drag();
        }
    }
    if let Some(why) = problem {
        let icon = panel.icons.get("warning").copied();
        note(ui, icon, status.warning, &why);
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
