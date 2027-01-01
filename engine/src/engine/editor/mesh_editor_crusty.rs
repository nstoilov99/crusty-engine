//! Mesh asset preview and material assignments.
use super::asset_browser::{AssetBrowserEvent, AssetBrowserPanel, BrowserKind};
use super::asset_docs::facts::{fact, users};
use super::asset_field_crusty::AssetField;
use super::document_frame::{section, section_of_users, section_that_is, DocumentFrame};
use super::file_menu::FileMenu;
use super::import_settings::{ImportRows, ImportWhat};
use super::mesh_editor::{BindPose, MeshEditorData, MeshPreviewState, MeshView};
use super::preview_stage::{floor_button, floor_switch, frame_button, stage, view_menu, VIEW_W};
use super::read_rows::{axis_slot, read_out, slot, Piece, SLOT_PAD};
use super::row_layout::{axis_colors, label_width, End, END_W, FIELD_H, GAP};
use super::rows::{cell_widths, common_decimals};
use crate::engine::assets::{asset_source::file_name, UpAxis};
use crate::engine::assets::{
    asset_type::AssetType, import::is_source, mesh_import::MaterialSlot, AssetId,
};
use crate::engine::camera::right_of;
use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::input::{Key, Modifiers, MouseButton};
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::text::FontFamily;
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
    let file = FileMenu::new(&path, asset_browser);
    let sheet = DocumentFrame {
        path: &path,
        file: &file,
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
            let frame = view_toolbar(ui, bar, data, id, fit);
            preview(ui, view, id, data, texture, frame);
        },
        |ui, data| {
            match details(ui, data, id, asset_browser, icons, float_thumbs) {
                // One way to one end: the Save of the status bar reads the file again, too.
                Some(FileAction::Save) => data.save_requested = true,
                Some(FileAction::Reimport) => {
                    asset_browser.events.push(AssetBrowserEvent::Reimport {
                        path: path.clone().into(),
                    });
                }
                None => {}
            }
        },
    );
    file.act(asset_browser);
}

fn view_toolbar(ui: &mut Ui, bar: Rect, data: &mut MeshEditorData, id: Id, fit: bool) -> bool {
    let button = frame_button(ui, bar, "frame", None);
    let (frame, clicked) = (button.rect, button.clicked);
    let menu = id.with("view menu");
    let pad = ui.style().spacing.padding;
    let floor = floor_button(ui, bar, bar.min.x + pad + VIEW_W, frame.min.x - pad);
    let after = floor.unwrap_or(frame);
    let at = Pos2::new(after.min.x - pad - VIEW_W, frame.min.y);
    let tip = "Shading and overlays";
    view_menu(ui, menu, at, tip, |ui| {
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
        if floor.is_none() {
            floor_switch(ui);
        }
    });
    fit || clicked
}

/// What is done with the file below the import settings.
#[derive(Clone, Copy, PartialEq)]
enum FileAction {
    /// Saves, which reads the file again with the settings that were changed.
    Save,
    /// Reads it again as it is set, for a file that is new on the disk.
    Reimport,
}

const ADD_SLOT_TIP: &str = "Add Slot\nFor a material that no part of the mesh has yet";

fn details(
    ui: &mut Ui,
    data: &mut MeshEditorData,
    id: Id,
    asset_browser: &mut AssetBrowserPanel,
    icons: &HashMap<String, TextureId>,
    float_thumbs: Option<&HashMap<AssetId, TextureId>>,
) -> Option<FileAction> {
    let mut asked = None;
    let path = data.mesh_path.clone();
    let mut changes = data.changes.clone();
    data.highlight = None;
    let count = Some(changes.slots.len());
    section_that_is(ui, "Materials", None, count, |ui| {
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
        if Button::add(ui, "Add Slot")
            .tooltip(ADD_SLOT_TIP)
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
        let is_pending = changes.settings != data.original.settings;
        let state = is_pending.then_some("Changed");
        section_that_is(ui, "Import", state, None, |ui| {
            let file = file_name(&path);
            let label = super::row_layout::label_width(ui.available_size().x);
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
                let saves = "Saving reads the file again with these settings.";
                super::asset_docs::note(ui, Note::new(saves));
            } else if changes != data.original {
                // A new material needs no import. The Save of the status bar is for it.
                return;
            }
            // Below all that they use.
            let row = ui.allocate(Vec2::new(ui.available_size().x - END_W, FIELD_H + 2.0));
            let options = UiOptions {
                padding: Vec2::ZERO,
                spacing: 0.0,
            };
            let (actions, _) =
                ui.run_at(row, Direction::TopDown, id.with("actions"), options, |ui| {
                    import_actions(ui, file, pending)
                });
            match actions {
                Some(0) if pending => changes.settings.clone_from(&data.original.settings),
                Some(_) if pending => asked = Some(FileAction::Save),
                Some(_) => asked = Some(FileAction::Reimport),
                None => {}
            }
        });
    }
    let files = data.used_by.of(ui, &path, asset_browser);
    section_of_users(ui, Some(files.len()), |ui| {
        let nothing = "Nothing yet. Drag the mesh into a scene.";
        users(ui, &path, nothing, Some(files), icons, asset_browser);
    });
    if let Some(bind) = data.preview.as_ref().and_then(|it| it.bind.as_ref()) {
        let (was, now) = (&data.original.settings, &changes.settings);
        let next = (now.scale != was.scale).then(|| bind.size * (now.scale / was.scale));
        section(ui, "About this file", |ui| about(ui, bind, next));
    }
    data.edit_settings(changes, ui.ctx().input.pointer_down);
    asked
}

/// `1.81 m, 3.00 m after saving`.
fn height_after(now: f32, next: f32) -> String {
    let metres = |height: f32| format!("{} m", format_number(height, 2, 2));
    format!("{}, {} after saving", metres(now), metres(next))
}

/// How large it is, of all of its parts. `next`: what its size will be once it is saved.
fn about(ui: &mut Ui, bind: &BindPose, next: Option<Vec3>) {
    for (label, count) in [
        ("Triangles", bind.triangles),
        ("Vertices", bind.vertices),
        ("Bones", bind.palette.len()),
    ] {
        fact(ui, label, &group_digits(count as u64));
    }
    if let Some(next) = next {
        size_after(ui, bind.size, next);
        return;
    }
    let row = FormRow::new("Size in meters")
        .help("In the game, along each axis")
        .label_width(label_width(ui.available_size().x));
    row.show(ui, |ui| {
        let room = ui.allocate(Vec2::new(ui.available_size().x, FIELD_H));
        let (each, last) = cell_widths(room.width(), 3);
        let size = bind.size.to_array();
        let digits = common_decimals(ui, &size, each).unwrap_or(1);
        for (i, name) in ["X", "Y", "Z"].into_iter().enumerate() {
            let left = room.min.x + (each + GAP) * i as f32;
            let width = if i == 2 { last } else { each };
            let cell = Rect::from_min_size(Pos2::new(left, room.min.y), Vec2::new(width, FIELD_H));
            slot(ui, cell);
            let inner = axis_slot(ui, cell, name, axis_colors()[i]);
            ui.name_next(name);
            let shown = format_number(size[i], digits, digits);
            let piece = Piece::new(&shown, FontFamily::Mono, ui.style().palette.text);
            read_out(ui, inner, &[piece], &shown);
            if ui.contains_pointer(cell) {
                ui.tooltip_for(cell, &format!("{name}  {} m", size[i]));
            }
        }
    });
}

/// The same while another size waits to be saved: how high it is, and how high it will be.
fn size_after(ui: &mut Ui, now: Vec3, next: Vec3) {
    let text = height_after(now.z, next.z);
    let width = ui.available_size().x;
    let font = ui.style().fonts.body;
    let text_w = ui.painter().measure_text(&text, font, None).x + 2.0 * SLOT_PAD;
    let row = FormRow::new("Size").help("How high the model is in the game");
    let row = match text_w <= width - label_width(width) - END_W {
        true => row.label_width(label_width(width)),
        false => row.label_above(true),
    };
    let axes = |size: Vec3| {
        let all = [("X", size.x), ("Y", size.y), ("Z", size.z)];
        all.map(|(name, size)| format!("{name} {}", format_number(size, 2, 2)))
            .join("  ")
    };
    let why = format!("Now {} m\nAfter saving {} m", axes(now), axes(next));
    row.show(ui, |ui| ReadSlot::new(&text).why(&why).show(ui));
}

fn import_actions(ui: &mut Ui, file: &str, pending: bool) -> Option<usize> {
    const REVERT: &str = "Revert Import Settings";
    let bar = ButtonBar::new();
    if !pending {
        let tip = format!("Reimport\nReads {file} again, for one that is new on the disk");
        return bar.right(Button::new("Reimport").tooltip(tip)).show(ui);
    }
    let tip =
        "Save and Reimport  Ctrl+S\nBuilds the mesh and its clips from the file again, which \
               stays as it is";
    let save = Button::new("Save and Reimport").name("Reimport");
    let save = save.tooltip(tip).primary();
    let room = ui.available_size().x - save.desired_size(ui).x - 8.0;
    let label = match Button::new(REVERT).desired_size(ui).x <= room {
        true => REVERT,
        false => "Revert",
    };
    let tip = "Revert Import Settings\nThe materials stay as they are";
    let revert = Button::new(label).name("Revert").tooltip(tip);
    bar.right(revert).right(save).show(ui)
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
    fn a_new_height_is_said_beside_the_one_of_now() {
        assert_eq!(height_after(1.814, 3.0), "1.81 m, 3.00 m after saving");
    }
}
