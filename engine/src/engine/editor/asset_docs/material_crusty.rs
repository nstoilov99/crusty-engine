//! Draws the tab of a material or an instance: the lit preview, and its values.

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers};
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    format_number, show_tooltip_for, Button, ColorField, DragValue, FormRow, Note, ReadSlot,
};
use glam::{Quat, Vec3};
use schema::Value;

use super::facts;
use super::material::{MaterialDoc, MaterialField, PreviewShape, TextureSlot};
use super::{note, read_again, split_bar, Panel};
use crate::engine::assets::asset_type::AssetType;
use crate::engine::editor::anim_preview_crusty::centred_text;
use crate::engine::editor::asset_browser::{AssetBrowserEvent, BrowserKind};
use crate::engine::editor::asset_field_crusty::{asset_name, AssetField, KEY_W};
use crate::engine::editor::document_frame::DocumentFrame;
use crate::engine::editor::file_menu::FileMenu;
use crate::engine::editor::inspector_crusty::ground;
use crate::engine::editor::instance_look::overrides;
use crate::engine::editor::mesh_editor::MeshPreviewState;
use crate::engine::editor::mesh_editor_crusty::{orbit_controls, ORBIT_FRAME_HINTS};
use crate::engine::editor::pick_list::line_text;
use crate::engine::editor::preview_stage::{floor_button, frame_button, stage};
use crate::engine::editor::property_panel::{self, beside_bars, Bar};
use crate::engine::editor::row_layout::{label_width, End, END_W, FIELD_H, GAP};
use crate::engine::editor::secondary_kind::AssetDocKind;
use crate::engine::editor::widgets::{segmented_width, SegmentedControl};
use crate::engine::math::axes::right_of;

const HINTS: &[(&str, &str)] = &[
    ORBIT_FRAME_HINTS[0],
    ("Ctrl", "Drag to turn light"),
    ORBIT_FRAME_HINTS[1],
    ORBIT_FRAME_HINTS[2],
    ORBIT_FRAME_HINTS[3],
];
/// Brighter than any screen, and still not so much that the drag gets coarse.
const MOST_GLOW: f32 = 100.0;
/// In the place of the strength of a glow that there is none of.
const NO_LIGHT: &str = "Black gives no light";

pub(super) fn show(ui: &mut Ui, rect: Rect, doc: &mut MaterialDoc, mut panel: Panel) {
    let input = &ui.ctx().input;
    if !input.pointer_down && !input.pointer_released {
        doc.end_drag();
    }
    doc.is_drawn = true;
    let path = doc.path.clone();
    let file = FileMenu::new(&path, panel.assets);
    let frame = DocumentFrame {
        path: &path,
        file: &file,
        kind: BrowserKind::material(&path),
        icons: panel.icons,
        part: None,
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
    file.act(panel.assets);
}

fn canvas(ui: &mut Ui, room: Rect, doc: &mut MaterialDoc, panel: &mut Panel) {
    let (bar, view) = split_bar(ui, room);
    let style = ui.style();
    let pad = style.spacing.padding;
    let height = style.metrics.control_height;
    let left = bar.min + Vec2::new(pad, (bar.height() - height) * 0.5);
    let frame = frame_button(ui, bar, "Frame", None);
    let end = frame.rect.min.x - pad;
    let labels = &PreviewShape::LABELS;
    let mut resets = false;
    let mut free = end;
    if let Some(floor) = floor_button(ui, bar, left.x, end) {
        free = floor.min.x - pad;
        // Only while there is something to take back: Ctrl and a drag turn the light.
        let is_turned = doc.preview.as_ref();
        let is_turned = is_turned.is_some_and(|(_, target)| target.light != Quat::IDENTITY);
        let reset = Button::new("Reset Light").takes_focus(false).tab_stop();
        let size = reset.desired_size(ui);
        let at = Pos2::new(free - size.x, left.y);
        if is_turned && at.x - pad >= left.x + segmented_width(ui, labels) {
            resets = reset.at(Rect::from_min_size(at, size)).show(ui).clicked;
        }
    }
    let width = segmented_width(ui, labels).min((free - left.x).max(1.0));
    let shapes = Rect::from_min_size(left, Vec2::new(width, height));
    let now = PreviewShape::ALL.iter().position(|it| *it == doc.shape);
    let now = now.unwrap_or_default();
    let clicked = SegmentedControl::new("shape", labels).show(ui, shapes, now);
    if let Some(shape) = clicked.and_then(|at| PreviewShape::ALL.get(at)) {
        doc.shape = *shape;
    }
    if let Some((_, target)) = &mut doc.preview {
        target.size = ui.ctx().pixel_size(view);
        if frame.clicked || panel.has_key(ui, Key::Char('f')) {
            target.frame();
        }
        if resets {
            target.light = Quat::IDENTITY;
        }
        target.floor = doc.shape.lowest(target.mesh_radius);
    }

    stage(ui, view, doc.preview.as_ref().map(|(_, it)| it), &[]);
    let Some((_, target)) = &mut doc.preview else {
        return;
    };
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
        if yaw != 0.0 || pitch != 0.0 {
            turn_light(target, yaw, pitch);
        }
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
        let _ = doc.read_again();
    }
    if let Some(why) = &doc.problem {
        ui.named("reload", |ui| super::top_note(ui, Note::new(why).warning()));
    }
    if doc.is_instance() {
        let (top, below) = (ui.cursor().y, ui.ctx().paint.len());
        ui.add_space(6.0);
        ui.named("Parent", |ui| beside_bars(ui, |ui| parent(ui, doc, panel)));
        ground(ui, top, below, ui.style().palette.header);
    }
    let key = Id::new(("material section", &doc.path));
    let bar = |title: &'static str| Bar {
        id: Some(key.with(title)),
        ..Bar::new(None, title)
    };
    property_panel::section(ui, bar("Surface"), |ui| {
        color_row(ui, doc, panel, MaterialField::BaseColor);
        let help =
            "0 is not a metal, 1 is one. The blue of the metallic and roughness map is taken \
             times this";
        share_row(ui, doc, "Metallic", help, MaterialField::Metallic);
        let help = "0 is a mirror, 1 has no highlight. The green of the map is taken times this";
        share_row(ui, doc, "Roughness", help, MaterialField::Roughness);
    });
    let section = Bar {
        title: "Glow",
        ..bar("Emissive")
    };
    property_panel::section(ui, section, |ui| {
        color_row(ui, doc, panel, MaterialField::Emissive);
        strength_row(ui, doc);
    });
    let mut slots = TextureSlot::ALL.into_iter();
    if !doc.is_instance() || slots.any(|slot| !doc.texture(slot).is_empty()) {
        property_panel::section(ui, bar("Maps"), |ui| {
            for slot in TextureSlot::ALL {
                texture_row(ui, doc, panel, slot);
            }
            if doc.is_instance() {
                edit_in_parent(ui, doc, panel);
            }
        });
    }
    let nothing = "Nothing yet. Choose this material in a Mesh Renderer or in the tab of a mesh.";
    facts::used_by(ui, AssetDocKind::Material, &doc.path, nothing, panel);
}

/// Which one it is of, and what is different about it: with the words of an instance of a prefab.
fn parent(ui: &mut Ui, doc: &mut MaterialDoc, panel: &mut Panel) {
    let path = doc.parent_path().unwrap_or_default().to_string();
    let field = AssetField {
        help: "Its textures are used, and its values wherever this one has none of its own",
        can_be_none: false,
        in_file: true,
        ..AssetField::new(
            Id::new(("material parent", &doc.path)),
            "Parent",
            &[AssetType::Material],
        )
    };
    let (_, chosen) = field.show(ui, &path, panel.assets, panel.icons);
    let id = panel
        .assets
        .registry
        .get_by_path(path.as_ref())
        .map(|meta| meta.id);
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
    let count = doc.count_own();
    let own = overrides(count);
    let width = ui.available_size().x;
    let row = ui.allocate(Vec2::new(width, FIELD_H));
    // No button here has the keys after a click: Ctrl+Z must still undo.
    let revert = Button::new("Revert All").takes_focus(false).tab_stop();
    let revert = revert.tooltip("Revert All\nMakes this as its parent is again");
    let open = Button::new("Open Parent").takes_focus(false).tab_stop();
    let open = match id {
        Some(_) => open,
        None => open.enabled(false).tooltip("The parent is missing"),
    };
    // Where the fields begin, and further left only if they have no room there.
    let revert_w = match count {
        0 => 0.0,
        _ => revert.desired_size(ui).x.ceil() + GAP,
    };
    let open_w = open.desired_size(ui).x.ceil();
    let end = row.max.x - END_W - open_w - revert_w;
    let end = end.min(row.min.x + label_width(width));
    let open_at = Rect::from_min_size(Pos2::new(end, row.min.y), Vec2::new(open_w, FIELD_H));
    let revert_at = (count > 0).then(|| {
        let at = Pos2::new(open_at.max.x + GAP, row.min.y);
        Rect::from_min_size(at, Vec2::new(revert_w - GAP, FIELD_H))
    });
    let palette = ui.style().palette;
    let color = match count {
        0 => palette.text_secondary,
        _ => palette.text,
    };
    line_text(ui, row.min.x, row, end - GAP - row.min.x, &own, color);
    ui.name_next("changes");
    let changes_id = Id::new(("material changes", &doc.path));
    ui.record(changes_id, WidgetKind::Label, &own, row);
    let across = Direction::LeftToRight;
    let no_room = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let ((opens, reverts), _) = ui.run_at(row, across, changes_id.with("buttons"), no_room, |ui| {
        ui.name_next("open parent");
        let opens = open.at(open_at).show(ui).clicked;
        let reverts = revert_at.is_some_and(|at| {
            ui.name_next("revert all");
            revert.at(at).show(ui).clicked
        });
        (opens, reverts)
    });
    if reverts {
        doc.revert_all();
    }
    if let Some(id) = id.filter(|_| opens) {
        let opened = AssetBrowserEvent::AssetOpened { id };
        panel.assets.events.push(opened);
    }
    if let Some(why) = why {
        note(ui, Note::new(&why).warning());
    }
}

/// A map of an instance is that of its parent, where it can be changed.
fn edit_in_parent(ui: &mut Ui, doc: &MaterialDoc, panel: &mut Panel) {
    let path = doc.parent_path().unwrap_or_default();
    let Some(id) = panel
        .assets
        .registry
        .get_by_path(path.as_ref())
        .map(|it| it.id)
    else {
        return;
    };
    ui.add_space(2.0);
    let button = Button::new(format!("Edit in {}", asset_name(path))).name("edit in parent");
    let width = ui.available_size().x;
    let row = ui.allocate(Vec2::new(width, FIELD_H));
    let needed = button.desired_size(ui).x.ceil();
    let room = width - END_W;
    let start = match label_width(width) + needed <= room {
        true => label_width(width),
        false => 0.0,
    };
    let at = Rect::from_min_size(
        row.min + Vec2::new(start, 0.0),
        Vec2::new(needed.min(room), FIELD_H),
    );
    let button = button.tooltip("Opens the parent. Every instance of it has these maps");
    if button.takes_focus(false).tab_stop().at(at).show(ui).clicked {
        let opened = AssetBrowserEvent::AssetOpened { id };
        panel.assets.events.push(opened);
    }
}

/// How wide the field of a row is: that of a map has a key behind it, and all of them end at the
/// same place.
fn field_width(ui: &Ui) -> f32 {
    (ui.available_size().x - KEY_W).max(1.0)
}

/// A row that goes back to the parent, or to the default.
fn row<'a>(
    ui: &Ui,
    doc: &MaterialDoc,
    label: &'a str,
    is_own: bool,
    default: impl FnOnce() -> Option<String>,
) -> FormRow<'a> {
    let default = is_own.then(default).flatten();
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
            "The light that it gives by itself. Black gives none, any other has a strength",
        ),
    };
    let (before, strength) = match is_base {
        true => {
            let [r, g, b, _] = doc.factors().base_color;
            ([r, g, b], 1.0)
        }
        false => doc.glow(),
    };
    let is_own = match is_base {
        true => doc.is_own(what),
        false => doc.is_glow_own()[0],
    };
    let default = match is_base {
        true => doc.default_factors().map(|it| {
            let [r, g, b, _] = it.base_color;
            [r, g, b]
        }),
        false => doc.default_glow().map(|it| it.0),
    };
    let row = row(ui, doc, label, is_own, || default.map(hex)).help(help);
    let mut color = Color::rgb(before[0], before[1], before[2]);
    let icon = panel.icon("eyedropper");
    let inspector = &mut *panel.inspector;
    let out = row.show(ui, |ui| {
        let all = ui.available();
        let room = Rect::from_min_size(ui.cursor(), Vec2::new(field_width(ui), FIELD_H));
        let options = UiOptions {
            padding: Vec2::ZERO,
            spacing: 0.0,
        };
        let id = Id::new(("material color", &doc.path, label));
        let (is_edited, _) = ui.run_at(room, Direction::LeftToRight, id, options, |ui| {
            let field = ColorField::new(label, &mut color)
                .title(label)
                .alpha(false)
                .swatches(&mut inspector.crusty_swatches)
                .eyedropper(&mut inspector.crusty_eyedropper, icon);
            field.show(ui).edited.contains(&true)
        });
        ui.allocate(Vec2::new(all.width(), FIELD_H));
        is_edited
    });
    if out.reset {
        match is_base {
            true => doc.reset(what),
            false => doc.reset_glow(false),
        }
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
    let out = row(ui, doc, label, doc.is_own(what), default)
        .help(help)
        .show(ui, |ui| {
            DragValue::new(&mut value)
                .range(0.0..=1.0)
                .range_line(true)
                .speed(0.005)
                .min_decimals(2)
                .width(field_width(ui))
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
    // The file has the two multiplied: black has no strength.
    let is_black = color == [0.0; 3];
    let is_own = doc.is_glow_own()[1] && !is_black;
    let default = || Some(format_number(doc.default_glow()?.1, 1, 2));
    let row = row(ui, doc, "Glow strength", is_own, default)
        .enabled(!is_black)
        .help("How many times brighter than its color. Bloom shows from about 1 on");
    if is_black {
        row.show(ui, |ui| {
            let size = Vec2::new(field_width(ui), FIELD_H);
            let field = Rect::from_min_size(ui.cursor(), size);
            ui.allocate(Vec2::new(ui.available_size().x, FIELD_H));
            let color = ui.style().palette.text_secondary;
            let slot = ReadSlot::new(NO_LIGHT).color(color);
            slot.show_in(ui, field);
            let id = Id::new(("no glow", &doc.path));
            if let Some(node) = ui.record(id, WidgetKind::Label, "", field) {
                node.text = NO_LIGHT.into();
                node.enabled = false;
            }
            show_tooltip_for(ui, field, "Choose a glow color first");
        });
        return;
    }
    let changed = row.show(ui, |ui| {
        DragValue::new(&mut strength)
            .range(0.0..=MOST_GLOW)
            .speed(0.05)
            .min_decimals(1)
            .width(field_width(ui))
            .show_full(ui)
            .changed
    });
    if changed.reset {
        doc.reset_glow(true);
    } else if changed.inner {
        doc.set_glow(color, strength);
    }
}

/// Its whole name, where the column of the labels or the line above the field has room for it.
fn label_of(ui: &mut Ui, slot: TextureSlot) -> &'static str {
    let Some(whole) = slot.whole_label() else {
        return slot.label();
    };
    let width = ui.available_size().x;
    let room = match AssetField::is_map_above(width) {
        true => width - END_W,
        false => label_width(width) - GAP,
    };
    let font = ui.style().fonts.body;
    match ui.painter().measure_text(whole, font, None).x <= room {
        true => whole,
        false => slot.label(),
    }
}

fn texture_row(ui: &mut Ui, doc: &mut MaterialDoc, panel: &mut Panel, slot: TextureSlot) {
    let path = doc.texture(slot);
    let problem = doc.problems.iter().find(|(of, _)| *of == slot);
    let problem = problem.map(|(_, why)| why.clone());
    let types = &[AssetType::Texture];
    let id = Id::new(("material texture", &doc.path, slot.label()));
    let label = label_of(ui, slot);
    if doc.is_instance() {
        // It is that of the parent, and no field of this file.
        if path.is_empty() {
            return;
        }
        let parent = doc.parent_path().unwrap_or_default().to_string();
        let field = AssetField {
            help: "It comes from the parent. Open that to change it",
            is_map: true,
            in_file: true,
            is_read_only: true,
            parent: Some(&parent),
            warning: problem.as_deref(),
            name: slot.label(),
            ..AssetField::new(id, label, types)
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
            is_map: true,
            in_file: true,
            end: is_own.then_some(End::Reset(&default)),
            is_changed: is_own,
            warning: problem.as_deref(),
            name: slot.label(),
            ..AssetField::new(id, label, types)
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
