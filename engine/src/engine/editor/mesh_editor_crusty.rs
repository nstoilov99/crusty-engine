//! Mesh asset preview and material assignments.
use super::asset_browser::{AssetBrowserEvent, AssetBrowserPanel};
use super::asset_field_crusty::AssetField;
use super::document_frame::{section, DocumentFrame};
use super::mesh_editor::{MeshEditorData, MeshPreviewState};
use super::row_layout::End;
use crate::engine::assets::{
    asset_type::AssetType, import::is_source, mesh_import::MaterialSlot, AssetId,
};
use crate::engine::camera::right_of;
use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers, MouseButton};
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::widgets::{Button, Checkbox, EmptyState, FormRow, Label};
use glam::Vec3;
use std::collections::HashMap;

pub struct MeshEditorPanelCtx<'a> {
    pub data: &'a mut MeshEditorData,
    pub texture: Option<TextureId>,
    pub asset_browser: &'a mut AssetBrowserPanel,
    pub icons: &'a HashMap<String, TextureId>,
    pub focused: bool,
    pub float_thumbs: Option<&'a HashMap<AssetId, TextureId>>,
}

pub fn mesh_editor_panel(ui: &mut Ui, rect: Rect, ctx: MeshEditorPanelCtx) {
    let MeshEditorPanelCtx {
        data,
        texture,
        asset_browser,
        icons,
        focused,
        float_thumbs,
    } = ctx;
    let path = data.mesh_path.clone();
    let id = Id::new(("mesh_editor", &path));
    let keys = focused && !ui.ctx().text_focused() && !ui.ctx().modal_any_open();
    let input = &ui.ctx().input;
    let fit = keys && input.modifiers.is_empty() && input.key_pressed(Key::Char('f'));
    if keys && float_thumbs.is_some() {
        let ctrl = input.modifiers == Modifiers::CTRL;
        if ctrl && input.key_pressed(Key::Char('z')) {
            data.undo();
        }
        if ctrl && input.key_pressed(Key::Char('y'))
            || input.modifiers == Modifiers::CTRL.union(Modifiers::SHIFT)
                && input.key_pressed(Key::Char('z'))
        {
            data.redo();
        }
        if ctrl && input.key_pressed(Key::Char('s')) {
            data.save_requested = true;
        }
    }
    DocumentFrame {
        path: &path,
        kind: "Mesh",
        icon: icons.get("mesh").copied(),
        color: "geometry",
        hint: "Drag to orbit    ·    Middle-drag to pan    ·    Wheel to zoom    ·    F to frame",
    }
    .show(
        ui,
        rect,
        data,
        |ui, rect, data| {
            let h = ui.style().metrics.control_height;
            let mut frame = fit;
            ui.add_space(4.0);
            ui.row(h, |ui| {
                ui.add_space(6.0);
                frame |= Button::new("Frame")
                    .icon(icons.get("focus").copied())
                    .tooltip("Frame mesh (F)")
                    .takes_focus(false)
                    .show(ui)
                    .clicked;
                ui.add_space(12.0);
                Checkbox::new(&mut data.show_bounds, "Bounds").show(ui);
            });
            let view = Rect::from_min_max(Pos2::new(rect.min.x, ui.cursor().y + 4.0), rect.max);
            preview(ui, view, id, data, texture, frame);
        },
        |ui, data| {
            if let Some(bind) = data.preview.as_ref().and_then(|p| p.bind.as_ref()) {
                section(ui, "Mesh", |ui| {
                    fact(ui, "Vertices", bind.vertices.to_string());
                    fact(ui, "Triangles", bind.triangles.to_string());
                    fact(ui, "Bones", bind.palette.len().to_string());
                    let v = bind.size;
                    fact(
                        ui,
                        "Size",
                        format!("{:.2} × {:.2} × {:.2} m", v.x, v.y, v.z),
                    );
                });
            }
            section(ui, "Materials", |ui| {
                let mut slots = data.material_slots.clone();
                let mut remove = None;
                if slots.is_empty() {
                    Label::new("No materials assigned").show(ui);
                }
                for (i, slot) in slots.iter_mut().enumerate() {
                    let original = data
                        .original
                        .get(i)
                        .filter(|s| s.name == slot.name)
                        .map(|s| s.material_path.as_str())
                        .unwrap_or_default();
                    let removable = data
                        .preview
                        .as_ref()
                        .is_some_and(|p| !p.mesh_indices.is_empty() && i >= p.mesh_indices.len());
                    let reset = schema::Value::Text(original.to_string());
                    let end = if removable {
                        Some(End::Remove)
                    } else if original != slot.material_path {
                        Some(End::Reset(&reset))
                    } else {
                        None
                    };
                    let color = ui.style().palette.text_secondary;
                    Label::new(&slot.name).color(color).show(ui);
                    let (clicked, chosen) = AssetField {
                        id: id.with(("slot", i)),
                        label: &slot.name,
                        help: "",
                        indent: 0.0,
                        types: &[AssetType::Material],
                        can_be_none: true,
                        mixed: false,
                        is_own: false,
                        end,
                    }
                    .show_wide(
                        ui,
                        &slot.material_path,
                        asset_browser,
                        icons,
                        float_thumbs,
                    );
                    if let Some(path) = chosen {
                        slot.material_path = path;
                    }
                    if clicked {
                        if removable {
                            remove = Some(i);
                        } else {
                            slot.material_path = original.to_string();
                        }
                    }
                }
                if let Some(i) = remove {
                    slots.remove(i);
                }
                if Button::new("Add slot")
                    .takes_focus(false)
                    .icon(icons.get("add").copied())
                    .show(ui)
                    .clicked
                {
                    let mut n = slots.len() + 1;
                    while slots.iter().any(|slot| slot.name == format!("Slot {n}")) {
                        n += 1;
                    }
                    slots.push(MaterialSlot {
                        name: format!("Slot {n}"),
                        material_path: String::new(),
                    });
                }
                data.set_slots(slots);
            });
            if is_source(&path) {
                section(ui, "Import", |ui| {
                    fact(ui, "Scale", format!("{}×", data.scale));
                    if Button::new("Reimport")
                        .takes_focus(false)
                        .icon(icons.get("refresh").copied())
                        .tooltip("Refresh from the source file")
                        .show(ui)
                        .clicked
                    {
                        asset_browser.events.push(AssetBrowserEvent::Reimport {
                            path: path.clone().into(),
                        });
                    }
                });
            }
        },
    );
}

fn fact(ui: &mut Ui, label: &str, value: String) {
    FormRow::new(label).no_reset().show(ui, |ui| {
        let text = ui.style().palette.text;
        let rect = ui.available();
        super::pick_list::line_text(ui, rect.min.x, rect, rect.width(), &value, text);
        if ui.contains_pointer(rect) {
            ui.tooltip_for(rect, &value);
        }
    });
}

fn preview(
    ui: &mut Ui,
    rect: Rect,
    id: Id,
    data: &mut MeshEditorData,
    texture: Option<TextureId>,
    frame: bool,
) {
    let Some(preview) = data.preview.as_mut() else {
        EmptyState::new("Loading preview").show(ui, rect);
        return;
    };
    let first = preview.size.0 == 0 || preview.size.1 == 0;
    preview.size = ui.ctx().pixel_size(rect);
    if first || frame {
        preview.frame();
    }
    if preview.mesh_indices.is_empty() || preview.bind.is_none() {
        EmptyState::new("Mesh unavailable")
            .hint("Check the source file and reimport the mesh.")
            .show(ui, rect);
        return;
    }
    let Some(texture) = texture else {
        return;
    };
    ui.ctx_mut().paint.push(PaintCmd::Image {
        rect,
        uv_min: Pos2::new(0.0, 0.0),
        uv_max: Pos2::new(1.0, 1.0),
        tint: Color::WHITE,
        texture,
    });
    if data.show_bounds {
        bounds(ui, rect, preview);
    }
    data.preview_dirty |= frame || orbit_controls(ui, rect, id.with("preview"), preview);
}

fn bounds(ui: &mut Ui, rect: Rect, preview: &MeshPreviewState) {
    let Some(bind) = &preview.bind else {
        return;
    };
    let vp = preview.compute_view_projection(rect.width() / rect.height().max(1.0));
    let corner = |i: usize| {
        let sign = |mask: usize| if i & mask == 0 { -0.5 } else { 0.5 };
        let p = vp
            .project_point3(preview.mesh_center + bind.size * Vec3::new(sign(1), sign(2), sign(4)));
        (p.z > 0.0 && p.z < 1.0)
            .then(|| rect.center() + Vec2::new(p.x * rect.width() * 0.5, p.y * rect.height() * 0.5))
    };
    let color = ui.style().palette.accent_active;
    ui.ctx_mut().paint.push(PaintCmd::PushClip(rect));
    for i in 0..8 {
        for mask in [1, 2, 4] {
            if i & mask == 0 {
                if let (Some(a), Some(b)) = (corner(i), corner(i | mask)) {
                    ui.painter().line_segment(a, b, 1.0, color);
                }
            }
        }
    }
    ui.ctx_mut().paint.push(PaintCmd::PopClip);
}
/// The preview's orbit camera gestures over `rect`: left-drag rotates,
/// middle-drag pans, wheel zooms. Returns `true` when the camera moved.
/// Shared with the blend space tab's preview pane.
pub fn orbit_controls(ui: &mut Ui, rect: Rect, id: Id, preview: &mut MeshPreviewState) -> bool {
    let mut moved = false;
    ui.name_next("view");
    let resp = ui.interact(id, rect);
    ui.record(id, crusty_gui::ui_tree::WidgetKind::Image, "view", rect);
    let input = &ui.ctx().input;
    let pointer = input.pointer_pos;
    let scroll_y = input.scroll_delta.y;
    let middle_down = input.middle_down;
    let middle_pressed = input.button_presses.contains(&MouseButton::Middle);

    // Middle-drag latch: starts over the preview, ends on release anywhere.
    let mid_id = id.with("mid_drag");
    let mut mid_drag = ui
        .ctx()
        .memory
        .data_get::<bool>(mid_id)
        .copied()
        .unwrap_or(false);
    if middle_pressed && resp.hovered {
        mid_drag = true;
    }
    if !middle_down {
        mid_drag = false;
    }

    // Pointer delta from the last frame's position.
    let last_id = id.with("last_pos");
    let last = ui.ctx().memory.data_get::<Pos2>(last_id).copied();
    let delta = match (pointer, last) {
        (Some(p), Some(l)) => Vec2::new(p.x - l.x, p.y - l.y),
        _ => Vec2::ZERO,
    };
    {
        let mem = &mut ui.ctx_mut().memory;
        mem.data_insert(mid_id, mid_drag);
        if let Some(p) = pointer {
            mem.data_insert(last_id, p);
        }
    }

    // Left-drag rotates.
    if resp.pressed && (delta.x != 0.0 || delta.y != 0.0) {
        let sensitivity = 0.005;
        preview.orbit_yaw += delta.x * sensitivity;
        preview.orbit_pitch -= delta.y * sensitivity;
        preview.orbit_pitch = preview
            .orbit_pitch
            .clamp(-89.0_f32.to_radians(), 89.0_f32.to_radians());
        moved = true;
    }

    // Middle-drag pans.
    if mid_drag && (delta.x != 0.0 || delta.y != 0.0) {
        let pan_speed = preview.orbit_distance * 0.002;
        let forward = (preview.orbit_target - preview.camera_position()).normalize();
        let right = right_of(forward, Vec3::Z);
        let up = forward.cross(right);
        preview.orbit_target -= right * delta.x * pan_speed;
        preview.orbit_target += up * delta.y * pan_speed;
        moved = true;
    }

    // Scroll zooms.
    if resp.hovered && scroll_y.abs() > 0.0 {
        let zoom_factor = 1.0 - scroll_y * 0.002;
        preview.orbit_distance *= zoom_factor;
        let min_dist = preview.mesh_radius * 0.1;
        let max_dist = preview.mesh_radius * 50.0;
        preview.orbit_distance = preview.orbit_distance.clamp(min_dist, max_dist);
        moved = true;
    }
    moved
}
