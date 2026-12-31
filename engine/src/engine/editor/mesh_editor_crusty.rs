//! Mesh asset preview and material assignments.
use super::asset_browser::{AssetBrowserEvent, AssetBrowserPanel};
use super::asset_field_crusty::AssetField;
use super::document_frame::{section, DocumentFrame};
use super::import_settings::{ImportRows, ImportWhat};
use super::mesh_editor::{MeshEditorData, MeshPreviewState, MeshView};
use super::row_layout::{End, END_W};
use crate::engine::assets::{
    asset_type::AssetType, import::is_source, mesh_import::MaterialSlot, AssetId,
};
use crate::engine::assets::{import::asset_label, UpAxis};
use crate::engine::camera::right_of;
use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers, MouseButton};
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::text::FontFamily;
use crusty_gui::widgets::{
    group_digits, quantity, Button, ButtonBar, EmptyState, FormRow, Label, Note, Popup, ReadSlot,
};
use glam::Vec3;
use std::collections::HashMap;
use vulkano::device::DeviceOwned;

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
    let sheet = DocumentFrame {
        path: &path,
        kind: "Mesh",
        icon: icons.get("mesh").copied(),
        color: "geometry",
        hints: ORBIT_FRAME_HINTS,
    };
    sheet.split(
        ui,
        rect,
        data,
        |ui, rect, data| {
            let (bar, view) = super::asset_docs::split_bar(ui, rect);
            let frame = view_toolbar(ui, bar, data, icons, id, fit);
            preview(ui, view, id, data, texture, frame);
        },
        |ui, data| {
            let mut body = |ui: &mut Ui, data: &mut MeshEditorData| {
                details(ui, data, id, asset_browser, icons, float_thumbs)
            };
            if is_source(&path) {
                let mut reimport = false;
                sheet.pinned(ui, None, data, body, |ui, data| {
                    reimport = import_actions(ui, data, icons);
                });
                if reimport {
                    match data.save() {
                        Ok(_) => asset_browser.events.push(AssetBrowserEvent::Reimport {
                            path: path.clone().into(),
                        }),
                        Err(error) => data.import_error = Some(error.to_string()),
                    }
                }
            } else {
                sheet.details(ui, ui.available(), |ui| body(ui, data));
            }
        },
    );
}

fn view_toolbar(
    ui: &mut Ui,
    bar: Rect,
    data: &mut MeshEditorData,
    icons: &HashMap<String, TextureId>,
    id: Id,
    fit: bool,
) -> bool {
    let h = ui.style().metrics.control_height;
    let frame = Rect::from_center_size(
        Pos2::new(bar.max.x - 8.0 - h * 0.5, bar.center().y),
        Vec2::splat(h),
    );
    ui.name_next("frame");
    let clicked = Button::new("")
        .at(frame)
        .icon(icons.get("focus").copied())
        .ghost()
        .tooltip("Frame (F)")
        .show(ui)
        .clicked;
    let menu = id.with("view menu");
    ui.name_next("view menu");
    let at = Rect::from_min_size(Pos2::new(bar.min.x + 8.0, frame.min.y), Vec2::new(78.0, h));
    let button = Button::new("View")
        .icon(icons.get("visible").copied())
        .caret()
        .open(Popup::is_open(ui, menu))
        .tooltip("Shading and overlays")
        .at(at)
        .show(ui);
    if button.clicked {
        Popup::toggle(ui, menu);
    }
    Popup::new(menu, button.rect, 160.0)
        .opener(button.id)
        .show(ui, |ui| {
            ui.menu_group_header("Shading");
            ui.menu_radio("Material", &mut data.view, MeshView::Material);
            ui.menu_radio("Clay", &mut data.view, MeshView::Clay);
            if data.preview.as_ref().is_some_and(|p| {
                p.framebuffer
                    .device()
                    .enabled_features()
                    .fill_mode_non_solid
            }) {
                ui.menu_radio("Wireframe", &mut data.view, MeshView::Wireframe);
            }
            ui.menu_group_header("Show");
            ui.menu_check("Bounds", None, &mut data.show_bounds);
            if data
                .preview
                .as_ref()
                .and_then(|p| p.bind.as_ref())
                .is_some_and(|b| !b.skeleton.is_empty())
            {
                ui.menu_check("Skeleton", None, &mut data.show_skeleton);
            }
        });
    fit || clicked
}

fn details(
    ui: &mut Ui,
    data: &mut MeshEditorData,
    id: Id,
    asset_browser: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    float_thumbs: Option<&HashMap<AssetId, TextureId>>,
) {
    let path = data.mesh_path.clone();
    let mut changes = data.changes.clone();
    data.highlight = None;
    section(ui, "Materials", |ui| {
        let slots = &mut changes.slots;
        let mut remove = None;
        if slots.is_empty() {
            Label::new("No materials assigned").show(ui);
        }
        for (i, slot) in slots.iter_mut().enumerate() {
            let original = data
                .original
                .slots
                .get(i)
                .filter(|s| s.name == slot.name)
                .map(|s| s.material_path.as_str())
                .unwrap_or_default();
            let removable = data
                .preview
                .as_ref()
                .is_some_and(|p| !p.mesh_indices.is_empty() && i >= p.mesh_indices.len());
            let pid = id.with(("slot", i));
            let changed = original != slot.material_path;
            let default = schema::Value::Text(original.to_string());
            let end = if removable {
                Some(End::Remove)
            } else if changed {
                Some(End::Reset(&default))
            } else {
                None
            };
            let field = AssetField {
                window_thumbs: float_thumbs,
                is_changed: changed,
                end,
                ..AssetField::new(pid, &slot.name, &[AssetType::Material])
            };
            let top = ui.cursor();
            let (action, picked) = field.show(ui, &slot.material_path, asset_browser, icons);
            let area = Rect::from_min_max(top, Pos2::new(ui.available().max.x, ui.cursor().y));
            if let Some(path) = picked {
                slot.material_path = path;
            }
            if action {
                if removable {
                    remove = Some(i);
                } else {
                    slot.material_path = original.to_string();
                }
            }
            if ui.ctx().memory.focused_widget == Some(pid.with("field"))
                || ui.contains_pointer(area)
                || Popup::is_open(ui, pid)
            {
                data.highlight = Some(i);
            }
        }
        if let Some(i) = remove {
            slots.remove(i);
        }
        ui.name_next("Add slot");
        if Button::new("Add Slot")
            .exact_size(Vec2::new(
                ui.available_size().x - END_W,
                ui.style().metrics.control_height,
            ))
            .icon(icons.get("add").copied())
            .show(ui)
            .clicked
        {
            let mut n = slots.len() + 1;
            while slots.iter().any(|slot| slot.name == format!("Slot {n}")) {
                n += 1;
            }
            ui.ctx_mut().memory.focused_widget = Some(id.with(("slot", slots.len())).with("field"));
            slots.push(MaterialSlot {
                name: format!("Slot {n}"),
                material_path: String::new(),
            });
        }
    });
    if is_source(&path) {
        section(ui, "Import", |ui| {
            let h = ui.style().metrics.control_height;
            FormRow::new("Source").show(ui, |ui| {
                let file =
                    Rect::from_min_size(ui.cursor(), Vec2::new(ui.available_size().x - h - 6.0, h));
                let file = ui.allocate(file.size());
                let why =
                    format!("{path}\nThe source is fixed at import. Reimport to read its changes.");
                ReadSlot::new(asset_label(&path))
                    .why(&why)
                    .show_in(ui, file);
                ui.name_next("reveal source");
                if Button::new("")
                    .icon(icons.get(super::icons::PLAIN_FOLDER).copied())
                    .icon_tint(ui.style().palette.text_secondary)
                    .exact_size(Vec2::splat(h))
                    .ghost()
                    .tooltip("Show source in file manager")
                    .show(ui)
                    .clicked
                {
                    asset_browser
                        .events
                        .push(AssetBrowserEvent::RevealInExplorer {
                            path: path.clone().into(),
                        });
                }
            });
            let was = &data.original.settings;
            let obj = path.to_ascii_lowercase().ends_with(".obj");
            let animations = !obj && (data.has_clips || !was.import_animations);
            // The preview already has the scale and axis of the last import.
            let size = data
                .preview
                .as_ref()
                .and_then(|p| p.bind.as_ref())
                .map(|bind| {
                    let mut size = bind.size / was.scale;
                    if obj && was.up_axis == UpAxis::ZUp {
                        std::mem::swap(&mut size.y, &mut size.z);
                    }
                    size
                });
            ImportRows {
                id: id.with("import"),
                source: &path,
                what: if animations {
                    &ImportWhat::ALL[..2]
                } else {
                    &[]
                },
                size,
                was: Some(was),
                label_w: super::row_layout::label_width(ui.available_size().x),
            }
            .show(ui, &mut changes.settings);
            let pending = changes.settings != data.original.settings;
            if let Some(why) = &data.import_error {
                Note::new(why).warning().show(ui);
            }
            if pending {
                Note::new(
                    "Saving or reimporting rebuilds the mesh and clips. The source stays intact.",
                )
                .show(ui);
            }
        });
    }
    data.edit_settings(changes, ui.ctx().input.pointer_down);
}

fn import_actions(
    ui: &mut Ui,
    data: &mut MeshEditorData,
    icons: &HashMap<String, TextureId>,
) -> bool {
    let pending = data.changes.settings != data.original.settings;
    let revert = Button::new("Revert")
        .tooltip("Revert import settings")
        .blocked((!pending).then_some("Import settings match the source settings"));
    let reimport = Button::new("Reimport")
        .icon(icons.get("refresh").copied())
        .tooltip("Save assignments and rebuild from the source");
    match ButtonBar::new()
        .right(revert)
        .right(if pending {
            reimport.primary()
        } else {
            reimport
        })
        .show(ui)
    {
        Some(0) => {
            let mut changes = data.changes.clone();
            changes.settings.clone_from(&data.original.settings);
            data.edit_settings(changes, false);
            false
        }
        Some(1) => true,
        _ => false,
    }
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
    let stats_h = if rect.width() < 660.0 { 62.0 } else { 34.0 };
    let bottom = rect.max.y;
    let rect = Rect::from_min_max(
        rect.min,
        Pos2::new(rect.max.x, (bottom - stats_h).max(rect.min.y)),
    );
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
    ui.painter()
        .rect_filled(rect, 0.0, super::anim_preview_crusty::PREVIEW_BG);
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
    if let Some(bind) = &preview.bind {
        let st = ui.style();
        if data.show_skeleton {
            let vp = preview.compute_view_projection(rect.width() / rect.height().max(1.0));
            let project = |v| {
                let p = vp.project_point3(v);
                (p.z > 0.0 && p.z < 1.0).then(|| {
                    rect.center() + Vec2::new(p.x * rect.width() * 0.5, p.y * rect.height() * 0.5)
                })
            };
            ui.ctx_mut().paint.push(PaintCmd::PushClip(rect));
            let ink = super::theme::Palette::invariant_status().info;
            let mut joints = Vec::new();
            for (a, b, name) in &bind.skeleton {
                if let (Some(a), Some(b)) = (project(*a), project(*b)) {
                    let mut painter = ui.painter();
                    painter.line_segment(a, b, 4.0, st.palette.window);
                    painter.line_segment(a, b, 2.0, ink);
                    joints.push((b, name));
                }
            }
            let distance = |p: Pos2, q: Pos2| (p.x - q.x).hypot(p.y - q.y);
            let hovered = ui
                .ctx()
                .input
                .pointer_pos
                .filter(|_| ui.contains_pointer(rect))
                .and_then(|pos| {
                    joints
                        .iter()
                        .filter(|(p, _)| distance(*p, pos) <= 11.0)
                        .min_by(|(p, _), (q, _)| distance(*p, pos).total_cmp(&distance(*q, pos)))
                });
            let mut shown: Vec<Pos2> = Vec::new();
            for &(joint, _) in &joints {
                if shown.iter().any(|p| distance(*p, joint) < 6.0) {
                    continue;
                }
                shown.push(joint);
                let mut painter = ui.painter();
                painter.circle_filled(joint, 3.5, st.palette.window);
                painter.circle_filled(joint, 2.5, ink);
            }
            if let Some((point, name)) = hovered {
                ui.painter().circle_filled(*point, 5.0, st.palette.window);
                ui.painter().circle_filled(*point, 4.0, st.palette.text);
                ui.tooltip_for(Rect::from_center_size(*point, Vec2::splat(22.0)), name);
            }
            ui.ctx_mut().paint.push(PaintCmd::PopClip);
        }
        let v = bind.size;
        let mut at = Pos2::new(rect.min.x + 8.0, rect.max.y + 5.0);
        for (caption, tip) in [
            (
                format!("{} triangles", group_digits(bind.triangles as u64)),
                "Triangle count".into(),
            ),
            (
                format!("{} vertices", group_digits(bind.vertices as u64)),
                "Vertex count".into(),
            ),
            (
                format!("{} bones", group_digits(bind.palette.len() as u64)),
                "Bones in the bind pose".into(),
            ),
            (
                format!(
                    "X {}   Y {}   Z {}",
                    quantity(v.x, "m"),
                    quantity(v.y, "m"),
                    quantity(v.z, "m")
                ),
                format!("X {} m   Y {} m   Z {} m", v.x, v.y, v.z),
            ),
        ] {
            let size =
                ui.painter()
                    .measure_text_family(&caption, st.fonts.body, None, FontFamily::Mono);
            let width = size.x + 16.0;
            if at.x + width > rect.max.x - 8.0 {
                at.x = rect.min.x + 8.0;
                at.y += 28.0;
            }
            let tile = Rect::from_min_size(at, Vec2::new(width, 24.0));
            ui.painter()
                .rect_filled(tile, st.rounding.small, st.palette.window.with_alpha(0.9));
            ui.painter().text_family(
                Pos2::new(at.x + 8.0, tile.center().y - size.y * 0.5),
                &caption,
                st.fonts.body,
                st.palette.text,
                None,
                FontFamily::Mono,
            );
            if ui.contains_pointer(tile) {
                ui.tooltip_for(tile, &tip);
            }
            at.x += width + 6.0;
        }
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
    let color = ui.style().palette.text_secondary.with_alpha(0.7);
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
/// What [`orbit_controls`] does, for the hint strip of a view.
pub const ORBIT_HINTS: &[(&str, &str)] =
    &[("Drag", "Orbit"), ("Middle-drag", "Pan"), ("Wheel", "Zoom")];

/// [`ORBIT_HINTS`] for a view that frames what is in it, too.
pub const ORBIT_FRAME_HINTS: &[(&str, &str)] = &[
    ORBIT_HINTS[0],
    ORBIT_HINTS[1],
    ORBIT_HINTS[2],
    ("F", "Frame"),
];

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
