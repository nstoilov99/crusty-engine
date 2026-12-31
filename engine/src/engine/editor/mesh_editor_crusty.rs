//! Mesh asset preview and material assignments.
use super::asset_browser::{AssetBrowserEvent, AssetBrowserPanel, BrowserKind};
use super::asset_field_crusty::AssetField;
use super::document_frame::{section, DocumentFrame};
use super::import_settings::{ImportRows, ImportWhat};
use super::mesh_editor::{MeshEditorData, MeshPreviewState, MeshView};
use super::preview_stage::{has_floor, stage, view_menu, VIEW_W};
use super::read_rows::axis_slot;
use super::row_layout::{axis_colors, draw_label, End, LabelOf, END_W, FIELD_H, GAP};
use crate::engine::assets::{
    asset_source::{file_name, folder_shown, resolve},
    UpAxis,
};
use crate::engine::assets::{
    asset_type::AssetType, import::is_source, mesh_import::MaterialSlot, AssetId,
};
use crate::engine::camera::right_of;
use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers, MouseButton};
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::widgets::{
    format_number, group_digits, Button, ButtonBar, EmptyState, FormRow, Label, Note, Popup,
    ReadSlot,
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
        kind: BrowserKind::of_type(AssetType::Mesh),
        icons,
        part: None,
        hints: ORBIT_FRAME_HINTS,
    };
    sheet.show(
        ui,
        rect,
        data,
        |ui, rect, data| {
            let (bar, view) = super::asset_docs::split_bar(ui, rect);
            let frame = view_toolbar(ui, bar, data, icons, id, fit);
            preview(ui, view, id, data, texture, frame);
        },
        |ui, data| {
            if details(ui, data, id, asset_browser, icons, float_thumbs) {
                match data.save() {
                    Ok(_) => asset_browser.events.push(AssetBrowserEvent::Reimport {
                        path: path.clone().into(),
                    }),
                    Err(error) => data.import_error = Some(error.to_string()),
                }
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
    let at = Pos2::new(bar.min.x + 8.0, frame.min.y);
    let tip = "Shading and overlays";
    view_menu(ui, menu, at, tip, icons, |ui| {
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
    let summary = view_summary(data.view, data.show_bounds, data.show_skeleton, has_floor());
    let left = at.x + VIEW_W + 10.0;
    let room = (frame.min.x - left - 8.0).max(0.0);
    let color = ui.style().palette.text_secondary;
    super::pick_list::line_text(ui, left, bar, room, &summary, color);
    let area = Rect::from_min_size(Pos2::new(left, at.y), Vec2::new(room, h));
    ui.name_next("view settings");
    ui.record_named(
        id.with("summary"),
        crusty_gui::ui_tree::WidgetKind::Label,
        &summary,
        area,
    );
    if ui.contains_pointer(area) {
        ui.tooltip_for(area, &summary);
    }
    fit || clicked
}

fn view_summary(view: MeshView, bounds: bool, skeleton: bool, floor: bool) -> String {
    let shading = match view {
        MeshView::Material => "Material",
        MeshView::Clay => "Clay",
        MeshView::Wireframe => "Wireframe",
    };
    let mut shown = vec![shading];
    for (enabled, label) in [(bounds, "Bounds"), (skeleton, "Skeleton"), (floor, "Floor")] {
        if enabled {
            shown.push(label);
        }
    }
    shown.join(" · ")
}

fn details(
    ui: &mut Ui,
    data: &mut MeshEditorData,
    id: Id,
    asset_browser: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    float_thumbs: Option<&HashMap<AssetId, TextureId>>,
) -> bool {
    let mut reimport = false;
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
        if Button::add(ui, "Add Slot").show(ui).clicked {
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
            let file = file_name(&path);
            let folder = folder_shown(path.rsplit_once('/').map_or("", |(folder, _)| folder));
            let source = resolve(&path);
            let full = std::path::absolute(&source).unwrap_or(source);
            let full = full.to_string_lossy();
            let label = super::row_layout::label_width(ui.available_size().x);
            let width = ui.available_size().x - END_W;
            FormRow::new("Source").help(&full).show(ui, |ui| {
                ReadSlot::new(file)
                    .why(&full)
                    .width(ui.available_size().x)
                    .show(ui);
            });
            FormRow::new("Folder")
                .name("Source")
                .help(&full)
                .show(ui, |ui| {
                    let icon = icons.get(super::icons::PLAIN_FOLDER).copied();
                    let font = ui.style().fonts.body;
                    let room = (ui.available_size().x - 40.0).max(0.0);
                    let name = ui.painter().elide(&folder, font, room, Elide::Middle);
                    ui.name_next("reveal source");
                    if Button::new(name)
                        .icon(icon)
                        .ghost()
                        .tooltip(format!("Open Folder\\n{full}"))
                        .tab_stop()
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
            let pending = changes.settings != data.original.settings;
            let row = ui.allocate(Vec2::new(width, FIELD_H + 2.0));
            let options = UiOptions {
                padding: Vec2::ZERO,
                spacing: 0.0,
            };
            let (actions, _) =
                ui.run_at(row, Direction::TopDown, id.with("actions"), options, |ui| {
                    import_actions(ui, file, pending, icons)
                });
            if actions == Some(0) && pending {
                changes.settings.clone_from(&data.original.settings);
            } else if actions.is_some() {
                reimport = true;
            }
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
                label_w: label,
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
    reimport
}

fn import_actions(
    ui: &mut Ui,
    file: &str,
    pending: bool,
    icons: &HashMap<String, TextureId>,
) -> Option<usize> {
    let tip = format!(
        "Reads {file} again with these settings\nSaves import settings and material assignments."
    );
    let reimport = Button::new("Reimport")
        .icon(icons.get("refresh").copied())
        .tooltip(tip);
    let bar = ButtonBar::new();
    if pending {
        let revert = Button::new("Revert").tooltip("Revert import settings");
        bar.right(revert).right(reimport.primary()).show(ui)
    } else {
        bar.right(reimport).show(ui)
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
    let stats_h = if rect.width() < 696.0 { 62.0 } else { 34.0 };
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
    stage(ui, rect, Some(preview), &[]);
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
        let top = rect.max.y + 5.0;
        let width = rect.width() - 16.0;
        let wrap = stats_h > 34.0;
        let counts_w = if wrap { width } else { width - 310.0 };
        let mut left = rect.min.x + 8.0;
        for (caption, count) in [
            ("triangles", bind.triangles as u64),
            ("vertices", bind.vertices as u64),
            ("bones", bind.palette.len() as u64),
        ] {
            let text = format!("{} {caption}", group_digits(count));
            let mono = FontFamily::Mono;
            let natural = ui
                .painter()
                .measure_text_family(&text, st.fonts.mono, None, mono)
                .x;
            let w = (natural + 14.0).min((counts_w - 2.0 * GAP) / 3.0);
            let tile = Rect::from_min_size(Pos2::new(left, top), Vec2::new(w, FIELD_H));
            ui.name_next(caption);
            ReadSlot::number(&text, "").show_in(ui, tile);
            left += w + GAP;
        }
        let start = if wrap {
            Pos2::new(rect.min.x + 8.0, top + FIELD_H + GAP)
        } else {
            Pos2::new(left + 12.0, top)
        };
        let row = Rect::from_min_size(start, Vec2::new(width.min(292.0), FIELD_H));
        let label = LabelOf {
            text: "Size",
            unit: "m",
            ..Default::default()
        };
        draw_label(ui, row, row, label, 46.0);
        let (w, last) = super::rows::cell_widths(row.width() - 46.0, 3);
        for (i, name) in ["X", "Y", "Z"].into_iter().enumerate() {
            let at = Pos2::new(start.x + 46.0 + (w + GAP) * i as f32, start.y);
            let cell = Rect::from_min_size(at, Vec2::new(if i == 2 { last } else { w }, FIELD_H));
            let inner = axis_slot(ui, cell, name, axis_colors()[i]);
            ui.name_next(name);
            let value = bind.size[i];
            let shown = format_number(value, 1, 3);
            // The axis already provides the ground and the padding.
            let piece = super::read_rows::Piece::new(&shown, FontFamily::Mono, st.palette.text);
            super::read_rows::read_out(ui, inner, &[piece], &shown);
            if ui.contains_pointer(cell) {
                ui.tooltip_for(cell, &format!("{name}  {value} m"));
            }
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
pub const ORBIT_HINTS: &[(&str, &str)] = &[
    ("", "Drag to orbit"),
    ("", "Middle-drag to pan"),
    ("", "Scroll to zoom"),
];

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_enabled_overlays_are_named() {
        assert_eq!(
            view_summary(MeshView::Clay, true, false, true),
            "Clay · Bounds · Floor"
        );
        assert_eq!(
            view_summary(MeshView::Wireframe, false, true, false),
            "Wireframe · Skeleton"
        );
        assert_eq!(
            view_summary(MeshView::Material, false, false, false),
            "Material"
        );
    }
}
