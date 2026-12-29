//! Inspector panel rendered with crusty-gui.
//!
//! Reads/writes [`InspectorPanel`] state (see `inspector_panel.rs`) and
//! world components. Intentional deviations from the historical reference
//! (user-approved):
//! - Sliders use crusty-gui's slider design.
//! - Color fields use crusty-gui's `ColorPicker` (Unreal/Unity/Godot style
//!   popup with cached swatches).
//! - Asset slots are searchable dropdowns (no drag-and-drop / thumbnails).

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    show_tooltip_for, Button, Checkbox, CollapsingHeader, ColorPicker, ComboBox, DragValue,
    EyedropperState, Label, ScrollArea, SelectableValue, Slider, TextEdit,
};
use glam::{Quat, Vec3};
use hecs::{Entity, World};
use schema::{Data, Schema, Step, Value};

use super::asset_browser::{AssetBrowserPanel, AssetFilter};
use super::graph_editor::GraphEditorState;
use super::icons::{own_colors, paint_icon};
use super::inspector_panel::{
    clean_display_degrees, euler_degrees_to_quaternion, quaternion_to_euler_degrees,
    quaternions_approximately_equal, InspectorPanel, InspectorRequest,
};
use super::object_values::{set_object, ObjectPick};
use super::object_values_crusty::{object_value_rows, ObjectRequest, ObjectRows};
use super::Selection;
use crate::engine::animation::graph::AnimGraphRunner;
use crate::engine::animation::{AnimationPlayer, PlaybackState, SkeletonInstance};
use crate::engine::assets::asset_source::with_slashes;
use crate::engine::assets::asset_type::AssetType;
use crate::engine::assets::model_loader::BoneData;
use crate::engine::audio::{AudioBus, AudioEmitter, AudioListener};
use crate::engine::ecs::resources::PlayMode;
use crate::engine::ecs::sky::{
    self, checked_sky, SKY_FOG_BASE_RANGE, SKY_FOG_FALLOFF_RANGE, SKY_MAX_AMOUNT, SKY_MAX_FOG,
};
use crate::engine::ecs::{
    Camera, CameraProjection, ComponentRegistry, DirectionalLight, LightFalloff, MeshRenderer,
    Name, ParticleEffect, PointLight, Sky, SpawnShape, SpotLight, Transform, UpdateModule,
};
use crate::engine::physics::{Collider, ColliderShape, RigidBody, RigidBodyType, StaticCollision};
use crate::engine::scripting::{ClawScript, GraphRunner};
use game_shared::components::{CharacterMovement, OrbitCamera, PlayerInput};

/// Section accent stripes: the 2px left bar is one of DESIGN.md's named
/// **deep**-tone jobs ("inspector section left bars"), resolved through the
/// assets map on the component's category slug (Transform = geometry,
/// Mesh Renderer = materials, …). Preset-invariant, index-based.
fn cat(kind: &str) -> Color {
    super::theme::asset_deep_color(kind)
}

pub(super) const PROP_LABEL_W: f32 = 90.0;
const VEC3_LABEL_W: f32 = 52.0;
const VEC3_RESET_W: f32 = 20.0;
const VEC3_INPUT_W: f32 = 92.0;
// Numeric-field height and 26px row pitch.
pub(super) const FIELD_H: f32 = 22.0;

/// Whether the scene's collision was cooked from its file as it is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CookedCollision {
    Current,
    /// Also when the scene was never cooked.
    Missing,
    /// The scene has no file yet, or edits its file does not have.
    Unsaved,
    Cooking,
}

/// What the panel shows while nothing is selected.
#[derive(Clone, Copy)]
pub struct SceneSettings<'a> {
    pub name: &'a str,
    /// Path under `content/`; empty until the scene is saved.
    pub file: &'a str,
    /// The project's, and the same for all of its scenes.
    pub gravity_z: f32,
    pub collision: CookedCollision,
}

/// Borrowed inspector state.
pub struct InspectorPanelCtx<'a> {
    pub panel: &'a mut InspectorPanel,
    pub world: &'a mut World,
    pub registry: &'a ComponentRegistry,
    pub selection: &'a Selection,
    pub play_mode: PlayMode,
    pub asset_browser: &'a mut AssetBrowserPanel,
    /// GPU-uploaded icon set (same map as the hierarchy panel); the color
    /// pickers use the `color-picker` stem for the eyedropper button.
    pub icons: &'a std::collections::HashMap<String, TextureId>,
    /// The open graphs, by path: they can have variables their files do not.
    pub graph_editors: &'a std::collections::HashMap<String, GraphEditorState>,
    /// Streamed-world object info, shown read-only when the world row is
    /// selected in the hierarchy.
    pub world_object: Option<&'a super::world_object::WorldObjectInfo>,
    /// `true` when `physics_rapier` is not running this session (39.8 D7).
    /// Physics components still edit, save and load exactly as before — they
    /// just do nothing — so the inspector says so rather than pretending.
    pub physics_inactive: bool,
    pub scripting_inactive: bool,
    /// Claw scripts do not run in this world: the plugin is off, or it is not
    /// the world the editor started with.
    pub claw_inactive: bool,
    pub scene: SceneSettings<'a>,
}

/// Shared color-picker context threaded to every color row: the saved
/// swatches, the desktop eyedropper bridge and the pipette icon.
struct Picker<'a> {
    swatches: &'a mut Vec<Color>,
    eye: &'a mut EyedropperState,
    icon: Option<TextureId>,
}

/// Whether `entity` has such a component.
fn has<T: Send + Sync + 'static>(world: &World, entity: Entity) -> bool {
    world.satisfies::<&T>(entity) == Ok(true)
}

/// Draw the inspector into the dock tab's content rect (physical pixels).
pub fn inspector_panel(ui: &mut Ui, tab_rect: Rect, ctx: InspectorPanelCtx) {
    let rect = tab_rect;
    let opts = crusty_gui::context::UiOptions {
        padding: Vec2::new(0.0, 4.0),
        spacing: 4.0,
    };
    ui.run_at(
        rect,
        crusty_gui::context::Direction::TopDown,
        Id::new("engine_inspector_panel"),
        opts,
        |ui| {
            let InspectorPanelCtx {
                panel,
                world,
                registry,
                selection,
                play_mode,
                asset_browser,
                icons,
                graph_editors,
                world_object,
                physics_inactive,
                scripting_inactive,
                claw_inactive,
                scene,
            } = ctx;
            panel.physics_inactive = physics_inactive;
            panel.scripting_inactive = scripting_inactive;
            panel.claw_inactive = claw_inactive;
            let picker_icon = icons.get("eyedropper").copied();
            let read_only = play_mode != PlayMode::Edit;

            render_header(ui, selection, read_only);
            ui.add_space(2.0);
            ui.separator();
            ui.add_space(4.0);

            if selection.world_selected() {
                match world_object {
                    Some(info) => render_world_info(ui, info),
                    None => render_empty_state(ui),
                }
                return;
            }

            let Some(entity) = selection.primary() else {
                let request = ui.named("Scene", |ui| {
                    render_scene_settings(ui, world, &scene, read_only)
                });
                if request.is_some() {
                    panel.request = request;
                }
                return;
            };

            // Invalidate caches if entity changed.
            if panel.last_entity != Some(entity) {
                panel.euler_cache.clear();
                panel.last_entity = Some(entity);
            }

            render_filter(ui, panel);
            ui.separator();

            let avail_h = ui.available_size().y;
            ScrollArea::new(avail_h)
                .auto_shrink(false)
                .inset(2.0)
                .spacing(4.0)
                .show(ui, |ui| {
                    ui.add_space(6.0);
                    render_entity_info(ui, world, entity);
                    ui.separator();
                    if read_only {
                        let dim = ui.style().palette.text_secondary;
                        Label::new("Properties are locked during play mode")
                            .color(dim)
                            .show(ui);
                        movement_status(ui, world, entity);
                        return;
                    }
                    // Every field writes to the world on its own; comparing
                    // what a save would write catches them all.
                    let saved = |world: &World| {
                        let name = world.get::<&Name>(entity).ok().map(|name| name.0.clone());
                        (name, registry.read(world, entity))
                    };
                    let before = saved(world);
                    render_components(
                        ui,
                        registry,
                        panel,
                        world,
                        entity,
                        asset_browser,
                        picker_icon,
                        icons,
                        graph_editors,
                    );
                    ui.separator();
                    render_add_component(ui, world, entity);
                    if saved(world) != before {
                        registry.settle(world, entity);
                        panel.edited_scene = true;
                    }
                });
        },
    );
}

fn render_header(ui: &mut Ui, selection: &Selection, read_only: bool) {
    let style = ui.style();
    let dim = style.palette.text_secondary;
    if read_only {
        Label::new("(Playing)")
            .size(style.fonts.small)
            .color(dim)
            .show(ui);
    } else if selection.count() > 1 {
        Label::new(format!("({} selected)", selection.count()))
            .color(dim)
            .show(ui);
    } else {
        ui.add_space(style.fonts.small + 2.0);
    }
}

/// The scene the way the game sees it: which camera it starts with, the
/// gravity, and whether its collision is cooked. Values are read-only; the
/// buttons lead to where each is set.
fn render_scene_settings(
    ui: &mut Ui,
    world: &World,
    scene: &SceneSettings,
    read_only: bool,
) -> Option<InspectorRequest> {
    let mut request = None;
    let name = match scene.name {
        "" => "Untitled Scene",
        name => name,
    };
    let dim = ui.style().palette.text_secondary;
    let status = super::theme::Palette::invariant_status();
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.vertical(|ui| {
            title_row(ui, name, "Scene");
            ui.separator();
            ui.add_space(6.0);

            property_row(ui, "File", |ui| match scene.file {
                "" => row_text(ui, "Not saved yet", Some(dim)),
                file => row_path(ui, file),
            });

            let camera = crate::engine::camera::active_camera(world).map(|entity| {
                let name = world.get::<&Name>(entity).ok().map(|n| n.0.clone());
                (entity, name)
            });
            property_row(ui, "Start Camera", |ui| match camera {
                Some((entity, name)) => {
                    let name = name.unwrap_or_else(|| format!("Entity {}", entity.id()));
                    let tip = format!("Select {name}. The game starts with this camera.");
                    if button_with_tip(ui, name, &tip) {
                        request = Some(InspectorRequest::Select(entity));
                    }
                }
                None => row_text(ui, "No active camera", Some(status.warning)),
            });

            property_row(ui, "Gravity", |ui| {
                let gravity = format!("{:.2} m/s\u{b2}", scene.gravity_z);
                row_text(ui, &gravity, None);
                let tip = "The same in every scene. Opens Project Settings \u{25b8} Physics.";
                if button_with_tip(ui, "Change\u{2026}", tip) {
                    request = Some(InspectorRequest::OpenPhysicsSettings);
                }
            });

            property_row(ui, "Collision", |ui| {
                let (text, color) = match scene.collision {
                    CookedCollision::Current => ("Cooked", status.success),
                    CookedCollision::Missing => ("Needs cooking", status.warning),
                    CookedCollision::Unsaved => ("Cooked when you save", dim),
                    CookedCollision::Cooking => ("Cooking…", dim),
                };
                row_text(ui, text, Some(color));
                let tip = "Build the game's collision from this scene's meshes. \
                           Saving the scene does it too.";
                if scene.collision == CookedCollision::Missing
                    && !read_only
                    && button_with_tip(ui, "Cook", tip)
                {
                    request = Some(InspectorRequest::CookCollision);
                }
            });

            ui.add_space(8.0);
            Label::new("Select an entity to edit its components.")
                .size(ui.style().fonts.small)
                .color(dim)
                .show(ui);
        });
    });
    request
}

fn button_with_tip(ui: &mut Ui, label: impl Into<String>, tip: &str) -> bool {
    let button = Button::new(label).show(ui);
    if button.hovered {
        show_tooltip_for(ui, button.rect, tip);
    }
    button.clicked
}

fn render_empty_state(ui: &mut Ui) {
    let dim = ui.style().palette.text_secondary;
    let font = ui.style().fonts.body;
    ui.add_space(50.0);
    let avail = ui.available().width();
    for (text, gap) in [
        ("No entity selected", 10.0),
        ("Select an entity in the Hierarchy", 0.0),
    ] {
        let w = ui.painter().measure_text(text, font, None).x;
        let x = ui.cursor().x + ((avail - w) * 0.5).max(0.0);
        let y = ui.cursor().y;
        ui.painter().text(Pos2::new(x, y), text, font, dim, None);
        ui.add_space(font + 4.0 + gap);
    }
}

/// Read-only streamed-world details (UE Landscape "Information" style).
fn render_world_info(ui: &mut Ui, info: &super::world_object::WorldObjectInfo) {
    let style = ui.style();
    let text = style.palette.text;
    let dim = style.palette.text_secondary;
    let width = ui.available().width();

    ui.add_space(6.0);
    let row_top = ui.cursor();
    Label::new(info.name.clone()).size(16.0).show(ui);
    let id_text = "Streamed World";
    let id_w = ui
        .painter()
        .measure_text(id_text, style.fonts.small, None)
        .x;
    ui.painter().text(
        Pos2::new(row_top.x + width - id_w - 6.0, row_top.y + 4.0),
        id_text,
        style.fonts.small,
        dim,
        None,
    );
    ui.separator();
    ui.add_space(4.0);

    let bar = ui.allocate(Vec2::new(width, 22.0));
    ui.painter().rect_filled(bar, 2.0, style.palette.header);
    ui.painter().text(
        Pos2::new(bar.min.x + 8.0, bar.min.y + 4.0),
        "Information",
        style.fonts.body,
        text,
        None,
    );
    ui.add_space(4.0);

    let mode = if info.full_world {
        "Full World"
    } else {
        "Around Camera"
    };
    let zones = match info.current_zone {
        Some(z) => format!("{} (current: {z})", info.zone_count),
        None => info.zone_count.to_string(),
    };
    let rows = [
        ("Streaming Mode", mode.to_string()),
        ("Cell Size", format!("{:.0} m", info.cell_size)),
        (
            "Cells Resident",
            format!("{} / {}", info.cells_resident, info.cells_total),
        ),
        (
            "Collision Chunks",
            format!("{} / {}", info.chunks_resident, info.chunks_total),
        ),
        ("Zones", zones),
        ("IO In Flight", info.in_flight.to_string()),
        ("Ready Queue", info.ready.to_string()),
        ("Worst Frame", format!("{:.2} ms", info.worst_ms)),
    ];
    for (label, value) in rows {
        let row = ui.allocate(Vec2::new(width, 20.0));
        ui.painter().text(
            Pos2::new(row.min.x + 12.0, row.min.y + 3.0),
            label,
            style.fonts.body,
            dim,
            None,
        );
        ui.painter().text(
            Pos2::new(row.min.x + 150.0, row.min.y + 3.0),
            &value,
            style.fonts.body,
            text,
            None,
        );
        let id = ui.alloc_id(label);
        ui.name_next(label);
        ui.record(id, WidgetKind::Label, &value, row);
    }
}

fn render_filter(ui: &mut Ui, panel: &mut InspectorPanel) {
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        let style = ui.style();
        let p = ui.cursor();
        ui.painter().text(
            Pos2::new(p.x, p.y + 3.0),
            "Filter:",
            style.fonts.body,
            style.palette.text,
            None,
        );
        let label_w = ui
            .painter()
            .measure_text("Filter:", style.fonts.body, None)
            .x;
        ui.add_space(label_w + 8.0);
        let w = (ui.available_size().x - 2.0).max(60.0);
        ui.name_next("filter");
        let out = TextEdit::new(&mut panel.search_filter)
            .width(w)
            .height(18.0)
            .fill(style.palette.input)
            .hint("Search components...")
            .show_full(ui);
        if out.cancelled {
            panel.search_filter.clear();
        }
    });
}

fn render_entity_info(ui: &mut Ui, world: &World, entity: Entity) {
    let name = world
        .get::<&Name>(entity)
        .map(|n| n.0.clone())
        .unwrap_or_else(|_| format!("Entity {:?}", entity.id()));
    title_row(ui, &name, &format!("ID: {}", entity.id()));
}

/// The name of what the panel shows, with a dim note at the right end.
fn title_row(ui: &mut Ui, name: &str, note: &str) {
    let style = ui.style();
    let row_top = ui.cursor();
    let right = ui.available().max.x;
    Label::new(name).size(16.0).show(ui);
    let note_w = ui.painter().measure_text(note, style.fonts.small, None).x;
    ui.painter().text(
        Pos2::new(right - note_w - 6.0, row_top.y + 4.0),
        note,
        style.fonts.small,
        style.palette.text_secondary,
        None,
    );
}

// ── Section / row helpers ────────────────────────────────────────────────

/// Component section: raised header bar with chevron + title, category
/// accent stripe down the left edge, collapsible body. Right-click on the
/// header opens a "Remove Component" menu when `removable`. Returns true
/// when removal was requested.
fn component_section(
    ui: &mut Ui,
    title: &str,
    accent: Color,
    removable: bool,
    body: impl FnOnce(&mut Ui),
) -> bool {
    let style = ui.style();
    let panel_rect = ui.available();
    let (left, right) = (panel_rect.min.x, panel_rect.max.x);
    let start_y = ui.cursor().y;

    let header_h = 26.0;
    let header_rect = ui.allocate(Vec2::new(panel_rect.width(), header_h));
    let sid = Id::new("inspector_section").with(title);
    // Before `interact`, which itself creates the memory entry.
    let first_time = ui.ctx().memory.get(sid).is_none();
    ui.name_next(title);
    let resp = ui.interact(sid, header_rect);
    {
        let mem = ui.ctx_mut().memory.get_or_default(sid);
        if first_time {
            mem.bool_state = true;
        }
        mem.seen_this_frame = true;
        mem.last_rect = header_rect;
        if resp.clicked {
            mem.bool_state = !mem.bool_state;
        }
    }
    let open = ui
        .ctx()
        .memory
        .get(sid)
        .map(|m| m.bool_state)
        .unwrap_or(true);
    if let Some(node) = ui.record(
        sid,
        crusty_gui::ui_tree::WidgetKind::Header,
        title,
        header_rect,
    ) {
        node.checked = Some(open);
    }

    let bg = if resp.hovered {
        style.palette.hover
    } else {
        style.palette.header
    };
    let header_bg_rect = Rect::from_min_max(
        Pos2::new(left, header_rect.min.y),
        Pos2::new(right, header_rect.max.y),
    );
    ui.painter().rect_filled(header_bg_rect, 0.0, bg);
    ui.painter().line_segment(
        Pos2::new(left, header_rect.max.y),
        Pos2::new(right, header_rect.max.y),
        1.0,
        style.palette.stroke,
    );

    // Chevron (▼ open / ▶ closed), drawn like the hierarchy port.
    let center = Pos2::new(left + 13.0, (header_rect.min.y + header_rect.max.y) * 0.5);
    let s = 3.5;
    let chev = if resp.hovered {
        style.palette.accent_active
    } else {
        style.palette.text_secondary
    };
    let (a, m, b) = if open {
        (
            Pos2::new(center.x - s, center.y - s * 0.45),
            Pos2::new(center.x, center.y + s * 0.55),
            Pos2::new(center.x + s, center.y - s * 0.45),
        )
    } else {
        (
            Pos2::new(center.x - s * 0.45, center.y - s),
            Pos2::new(center.x + s * 0.55, center.y),
            Pos2::new(center.x - s * 0.45, center.y + s),
        )
    };
    ui.painter().line_segment(a, m, 1.5, chev);
    ui.painter().line_segment(m, b, 1.5, chev);

    ui.painter().text(
        Pos2::new(
            left + 24.0,
            header_rect.min.y + (header_h - style.fonts.body) * 0.5,
        ),
        title,
        style.fonts.body,
        style.palette.text,
        None,
    );

    let mut remove = false;
    if removable {
        ui.context_menu_for(("inspector_section_ctx", title), header_rect, |ui| {
            ui.named(title, |ui| {
                if ui.menu_item("Remove Component") {
                    remove = true;
                }
            });
        });
    }

    if open {
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            // A section's rows are under its title: `Transform/Position/x`.
            ui.named(title, |ui| ui.vertical(|ui| body(ui)));
        });
        ui.add_space(6.0);
    }

    // Category stripe over the full section height + bottom separator
    // (2px — the reserved edge-accent width).
    let end_y = ui.cursor().y;
    ui.painter().rect_filled(
        Rect::from_min_max(
            Pos2::new(left, start_y),
            Pos2::new(left + style.metrics.edge_accent, end_y),
        ),
        0.0,
        accent,
    );
    ui.painter().line_segment(
        Pos2::new(left, end_y),
        Pos2::new(right, end_y),
        1.0,
        style.palette.stroke,
    );
    // Gap between sections, outside the accent stripe (~5px).
    ui.add_space(5.0);

    remove
}

/// Two-column property row: fixed-width dim label, then the value widgets.
fn property_row<R>(ui: &mut Ui, label: &str, value: impl FnOnce(&mut Ui) -> R) -> R {
    let style = ui.style();
    let dim = style.palette.text_secondary;
    let font = style.fonts.body;
    let top = ui.cursor().y;
    let r = ui.horizontal(|ui| {
        let start = ui.cursor();
        ui.painter()
            .text(Pos2::new(start.x, start.y + 3.0), label, font, dim, None);
        ui.set_cursor(Pos2::new(start.x + PROP_LABEL_W, start.y));
        // The row is its value: `Rigid Body/Mass`.
        ui.named_field(label.trim_end_matches(':'), value)
    });
    // Short rows (checkbox, swatch) still advance a full field-height pitch.
    let advanced = ui.cursor().y - top;
    if advanced < FIELD_H {
        ui.add_space(FIELD_H - advanced);
    }
    r
}

/// Text as a row's value, on the line of the row's label. A button may
/// follow it.
fn row_text(ui: &mut Ui, text: &str, color: Option<Color>) {
    let at = ui.cursor();
    ui.set_cursor(Pos2::new(at.x, at.y + 3.0));
    let color = color.unwrap_or(ui.style().palette.text);
    Label::new(text).color(color).show(ui);
    ui.set_cursor(Pos2::new(ui.cursor().x, at.y));
}

/// A path as a row's value. One that does not fit loses its start, not the
/// file name, and shows whole in a tooltip.
fn row_path(ui: &mut Ui, path: &str) {
    let (font, room) = (ui.style().fonts.body, ui.available_size().x);
    let shown = ui.painter().elide(path, font, room, Elide::Start);
    let at = ui.cursor();
    row_text(ui, &shown, None);
    let rect = Rect::from_min_max(at, Pos2::new(ui.cursor().x, at.y + FIELD_H));
    if shown != path && ui.contains_pointer(rect) {
        show_tooltip_for(ui, rect, path);
    }
}

/// Transform-style row: label, X/Y/Z drag fields with a 3px axis-colored
/// inset edge + tinted axis letter, then a 20×22 "R" reset at the row's
/// end. Returns true when reset was clicked.
fn vec3_row(
    ui: &mut Ui,
    label: &str,
    vals: &mut [f32; 3],
    speed: f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: Option<&str>,
) -> bool {
    let style = ui.style();
    let font = style.fonts.body;
    let dim = style.palette.text_secondary;
    let axis = super::theme::Palette::invariant_axis();
    // The fields are `<label>/x`, `/y`, `/z` and `/reset`.
    ui.named(label, |ui| {
        ui.horizontal(|ui| {
            let start = ui.cursor();
            ui.painter()
                .text(Pos2::new(start.x, start.y + 3.0), label, font, dim, None);
            ui.set_cursor(Pos2::new(start.x + VEC3_LABEL_W, start.y));

            let remain = ui.available_size().x;
            let field_w =
                ((remain - (VEC3_RESET_W + 6.0) - 3.0 * 6.0) / 3.0).clamp(40.0, VEC3_INPUT_W);

            for (i, (axis_label, color)) in [("X", axis.x), ("Y", axis.y), ("Z", axis.z)]
                .into_iter()
                .enumerate()
            {
                let mut dv = DragValue::new(&mut vals[i])
                    .speed(speed)
                    .range(range.clone())
                    .width(field_w)
                    .height(FIELD_H)
                    .axis(axis_label, color);
                if let Some(suffix) = suffix {
                    dv = dv.suffix(suffix);
                }
                ui.name_next(["x", "y", "z"][i]);
                dv.show(ui);
                ui.add_space(6.0);
            }

            ui.name_next("reset");
            let reset = Button::new("R")
                .exact_size(Vec2::new(VEC3_RESET_W, FIELD_H))
                .show(ui);
            if reset.hovered {
                ui.tooltip_for(reset.rect, "Reset");
            }
            reset.clicked
        })
    })
}

/// Property row with a crusty slider + linked drag field (user-approved
/// crusty-native slider design).
fn slider_row(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) {
    let span = *range.end() - *range.start();
    property_row(ui, label, |ui| {
        let field_bg = ui.style().palette.input;
        let slider_w = 76.0;
        ui.name_next("slider");
        Slider::new(value, range.clone()).width(slider_w).show(ui);
        ui.add_space(6.0);
        DragValue::new(value)
            // Slider gradient: value change per dragged pixel.
            .speed(span / slider_w)
            .range(range)
            .suffix(suffix)
            .width(64.0)
            .height(FIELD_H)
            .fill(field_bg)
            .show(ui);
    });
}

/// Property row with a single drag field.
fn drag_row(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    speed: f64,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) {
    property_row(ui, label, |ui| {
        let field_bg = ui.style().palette.input;
        DragValue::new(value)
            .speed(speed)
            .range(range)
            .suffix(suffix)
            .width(60.0)
            .height(FIELD_H)
            .fill(field_bg)
            .show(ui);
    });
}

/// Checkbox with the label on the property-row left column.
fn checkbox_row(ui: &mut Ui, label: &str, value: &mut bool) {
    property_row(ui, label, |ui| {
        Checkbox::new(value, "").show(ui);
    });
}

/// Color property row backed by crusty's `ColorPicker` (linear RGB [0,1]).
fn color_row(
    ui: &mut Ui,
    id_source: &str,
    label: &str,
    rgb: &mut [f32; 3],
    picker: &mut Picker,
) -> bool {
    property_row(ui, label, |ui| {
        let mut c = Color::rgb(rgb[0], rgb[1], rgb[2]);
        let mut cp = ColorPicker::new(id_source, &mut c)
            .alpha(false)
            .swatches(picker.swatches)
            .eyedropper(picker.eye);
        if let Some(icon) = picker.icon {
            cp = cp.eyedropper_icon(icon);
        }
        cp.show(ui);
        let changed = c.r != rgb[0] || c.g != rgb[1] || c.b != rgb[2];
        if changed {
            *rgb = [c.r, c.g, c.b];
        }
        changed
    })
}

// ── Asset reference field ────────────────────────────────────────────────

/// 44px framed thumbnail with a 2px bottom type edge (DESIGN-panels ▸ Asset
/// reference fields).
const REF_THUMB: f32 = 44.0;
/// Session-wide Copy/Paste Reference clipboard (path string).
fn asset_ref_clipboard_id() -> Id {
    Id::new("asset_ref_clipboard")
}

/// One entry the picker can offer.
struct PickerEntry {
    path: String,
    name: String,
    thumb: Option<TextureId>,
}

/// Asset reference field — one layout for every asset-typed property:
/// framed live thumbnail with type edge, name dropdown opening the picker
/// popover, and an 18px utility strip (use browser selection / locate in
/// browser / reset). Missing refs read status-error on the name + a dot on
/// the thumb; the field itself stays neutral.
fn asset_ref_field(
    ui: &mut Ui,
    id_source: &str,
    label: &str,
    path: &mut String,
    allowed_types: &[AssetType],
    asset_browser: &mut AssetBrowserPanel,
    icons: &std::collections::HashMap<String, TextureId>,
) {
    use super::asset_browser_crusty::{type_color, type_icon_stem};
    use crate::engine::rendering::rendering_3d::mesh::PRIMITIVE_PATHS;
    use crusty_gui::paint::PaintCmd;
    use crusty_gui::text::FontFamily;
    use crusty_gui::widgets::Popup;

    let style = ui.style();
    let status = super::theme::Palette::invariant_status();
    let primary_type = allowed_types[0];
    let tcol = type_color(primary_type);
    let type_icon = icons.get(type_icon_stem(primary_type)).copied();

    // Resolve the current reference.
    let is_primitive = PRIMITIVE_PATHS.contains(&path.as_str());
    let meta = if path.is_empty() || is_primitive {
        None
    } else {
        asset_browser
            .registry
            .get_by_path(std::path::Path::new(path.as_str()))
            .cloned()
    };
    let missing = !path.is_empty() && !is_primitive && meta.is_none();
    let thumb_tex = meta
        .as_ref()
        .and_then(|m| asset_browser.thumbnails.crusty_texture_id(m));

    let avail_w = ui.available().width();
    let row = ui.allocate(Vec2::new(avail_w, REF_THUMB));
    ui.painter().text(
        Pos2::new(row.min.x, row.min.y + 3.0),
        label,
        style.fonts.body,
        style.palette.text_secondary,
        None,
    );

    // Thumb: bg-window frame, live preview or typed icon, 2px type edge.
    let thumb = Rect::from_min_size(
        Pos2::new(row.min.x + PROP_LABEL_W, row.min.y),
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
    let name_rect = Rect::from_min_size(Pos2::new(name_x, row.min.y), Vec2::new(name_w, FIELD_H));
    let pid = Id::new("asset_ref_picker").with(id_source);
    let open = Popup::is_open(ui, pid);
    // The field is its picker's trigger: `Mesh Renderer/Mesh`, with the
    // strip's buttons and the picker's rows under it.
    ui.name_next(label);
    let trigger = ui.interact(pid.with("trigger"), name_rect);
    if let Some(node) = ui.record(pid.with("trigger"), WidgetKind::ComboBox, label, name_rect) {
        node.value = Some(path.clone());
    }
    ui.painter()
        .rect_filled(name_rect, 3.0, style.palette.input);
    let border = if open {
        style.palette.focus_ring
    } else {
        style.palette.stroke
    };
    ui.painter().rect_stroke(name_rect, 3.0, 1.0, border);
    let (display, name_col) = if path.is_empty() {
        ("None".to_string(), style.palette.text_secondary)
    } else {
        let name = std::path::Path::new(path.as_str())
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.clone());
        if missing {
            (name, status.error)
        } else {
            (name, style.palette.text)
        }
    };
    let ty = name_rect.min.y + (FIELD_H - style.fonts.body * 1.25) * 0.5;
    ui.painter().text(
        Pos2::new(name_rect.min.x + 8.0, ty),
        &display,
        style.fonts.body,
        name_col,
        Some(name_w - 30.0),
    );
    if missing {
        let nw = ui
            .painter()
            .measure_text(&display, style.fonts.body, None)
            .x;
        ui.painter().text_family(
            Pos2::new(
                name_rect.min.x + 8.0 + nw.min(name_w - 60.0) + 6.0,
                ty + 2.0,
            ),
            "missing",
            9.0,
            style.palette.text_disabled,
            None,
            FontFamily::Mono,
        );
    }
    let caret = if open { "\u{25B2}" } else { "\u{25BC}" };
    let csz = ui.painter().measure_text(caret, 8.0, None);
    ui.painter().text(
        Pos2::new(
            name_rect.max.x - 8.0 - csz.x,
            name_rect.min.y + (FIELD_H - csz.y) * 0.5,
        ),
        caret,
        8.0,
        style.palette.text_secondary,
        None,
    );
    if trigger.clicked {
        Popup::toggle(ui, pid);
        if !open {
            // Fresh open: clear search, focus it next frame.
            ui.ctx_mut()
                .memory
                .data_insert(pid.with("search"), String::new());
            ui.ctx_mut().memory.data_insert(pid.with("focus"), true);
        }
    }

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
        |ui: &mut Ui, key: &str, icon: Option<TextureId>, mono: Option<&str>, enabled: bool| {
            let r = Rect::from_min_size(Pos2::new(bx, strip_y), Vec2::new(22.0, 18.0));
            bx += 26.0;
            let resp = ui.named(label, |ui| {
                ui.name_next(match key {
                    "use_sel" => "use selection",
                    other => other,
                });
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
            } else if let Some(t) = mono {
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
            resp.clicked && enabled
        };
    if strip_btn(
        ui,
        "use_sel",
        icons.get("eyedropper").copied(),
        Some("\u{2299}"),
        browser_pick.is_some(),
    ) {
        if let Some(p) = browser_pick {
            *path = p;
        }
    }
    if strip_btn(
        ui,
        "locate",
        icons.get("locate").copied(),
        Some("\u{25A4}"),
        meta.is_some(),
    ) {
        if let Some(m) = &meta {
            asset_browser.selection.select(m.id);
            if let Some(parent) = m.path.parent() {
                asset_browser.current_folder = parent.to_path_buf();
            }
        }
    }
    if strip_btn(ui, "reset", None, Some("R"), !path.is_empty()) {
        path.clear();
    }

    // Picker popover (E3): search + type chip, list, actions, mono footer.
    if Popup::is_open(ui, pid) {
        ui.named(label, |ui| {
            asset_ref_picker(
                ui,
                pid,
                path,
                allowed_types,
                asset_browser,
                icons,
                name_rect,
            )
        });
    }
    ui.add_space(4.0);
}

/// The picker popover body. Search is auto-focused and pre-filtered to the
/// property's type; current value = selection-fill row; actions for the
/// reference sit under the list; footer = mono count + Esc.
fn asset_ref_picker(
    ui: &mut Ui,
    pid: Id,
    path: &mut String,
    allowed_types: &[AssetType],
    asset_browser: &mut AssetBrowserPanel,
    icons: &std::collections::HashMap<String, TextureId>,
    anchor: Rect,
) {
    use super::asset_browser_crusty::{type_color, type_icon_stem};
    use crate::engine::rendering::rendering_3d::mesh::PRIMITIVE_PATHS;
    use crusty_gui::paint::PaintCmd;
    use crusty_gui::text::FontFamily;
    use crusty_gui::widgets::Popup;

    let primary_type = allowed_types[0];
    let tcol = type_color(primary_type);
    let type_icon = icons.get(type_icon_stem(primary_type)).copied();
    let type_label = primary_type.display_name().to_uppercase();
    let pop_w = anchor.width().max(220.0);

    // Gather entries up front (borrow of asset_browser ends before the UI).
    let sid = pid.with("search");
    let search = ui
        .ctx()
        .memory
        .data_get::<String>(sid)
        .cloned()
        .unwrap_or_default();
    let search_lower = search.to_lowercase();

    let include_prims =
        allowed_types.contains(&AssetType::Mesh) || allowed_types.contains(&AssetType::Model);
    let mut entries: Vec<PickerEntry> = Vec::new();
    if include_prims {
        for prim in PRIMITIVE_PATHS {
            if search.is_empty() || prim.to_lowercase().contains(&search_lower) {
                entries.push(PickerEntry {
                    path: prim.to_string(),
                    name: prim.rsplit('/').next().unwrap_or(prim).to_string(),
                    thumb: None,
                });
            }
        }
    }
    let filter = AssetFilter {
        search_text: (!search.is_empty()).then(|| search.clone()),
        asset_types: Some(allowed_types.to_vec()),
        include_subfolders: true,
        ..Default::default()
    };
    let registry = &asset_browser.registry;
    let mut metas = registry.query(&filter);
    metas.retain(|m| registry.can_be_picked(m, allowed_types));
    let metas: Vec<_> = metas.into_iter().cloned().collect();
    let prim_total = if include_prims {
        PRIMITIVE_PATHS.len()
    } else {
        0
    };
    let total = prim_total
        + if search.is_empty() {
            metas.len()
        } else {
            let all = registry.query(&AssetFilter {
                asset_types: Some(allowed_types.to_vec()),
                include_subfolders: true,
                ..Default::default()
            });
            let all = all.iter();
            all.filter(|m| registry.can_be_picked(m, allowed_types))
                .count()
        };
    for m in &metas {
        entries.push(PickerEntry {
            path: with_slashes(&m.path),
            name: m.display_name.clone(),
            thumb: asset_browser.thumbnails.crusty_texture_id(m),
        });
    }
    let shown = entries.len();

    let mut chosen: Option<String> = None;
    Popup::new(pid, anchor, pop_w).show(ui, |ui| {
        let inner_w = ui.available().width();

        // Search + locked type chip.
        let chip_w = ui
            .painter()
            .measure_text_family(&type_label, 9.5, None, FontFamily::Mono)
            .x
            + 14.0;
        let mut search_text = search.clone();
        let focus = ui
            .ctx()
            .memory
            .data_get::<bool>(pid.with("focus"))
            .copied()
            .unwrap_or(false);
        ui.horizontal(|ui| {
            ui.name_next("search");
            TextEdit::new(&mut search_text)
                .width(inner_w - chip_w - 6.0)
                .height(FIELD_H)
                .hint("Search...")
                .request_focus(focus)
                .show_full(ui);
            let chip = ui.allocate(Vec2::new(chip_w, 20.0));
            ui.painter().rect_filled(chip, 3.0, tcol.with_alpha(0.12));
            ui.painter()
                .rect_stroke(chip, 3.0, 1.0, tcol.with_alpha(0.45));
            let sz = ui
                .painter()
                .measure_text_family(&type_label, 9.5, None, FontFamily::Mono);
            ui.painter().text_family(
                Pos2::new(chip.center().x - sz.x * 0.5, chip.center().y - sz.y * 0.5),
                &type_label,
                9.5,
                tcol,
                None,
                FontFamily::Mono,
            );
        });
        if focus {
            ui.ctx_mut().memory.data_insert(pid.with("focus"), false);
        }
        ui.ctx_mut().memory.data_insert(sid, search_text);

        // Entry rows: None first, then primitives + registry assets.
        let row_h = 24.0;
        let entry_row = |ui: &mut Ui,
                         key: usize,
                         name: &str,
                         thumb: Option<TextureId>,
                         is_current: bool,
                         show_well: bool|
         -> bool {
            let r = ui.allocate(Vec2::new(inner_w, row_h));
            let entry_id = pid.with(("entry", key));
            let resp = ui.interact(entry_id, r);
            if let Some(node) = ui.record(entry_id, WidgetKind::Selectable, name, r) {
                node.checked = Some(is_current);
            }
            let style = ui.style();
            if is_current {
                ui.painter().selected_row(r, 3.0, &style);
            } else if resp.hovered {
                ui.painter().rect_filled(r, 3.0, style.palette.hover);
            }
            let mut x = r.min.x + 6.0;
            if show_well {
                let well =
                    Rect::from_center_size(Pos2::new(x + 9.0, r.center().y), Vec2::splat(18.0));
                ui.painter().rect_filled(well, 2.0, style.palette.window);
                ui.painter()
                    .rect_stroke(well, 2.0, 1.0, style.palette.stroke);
                if let Some(tex) = thumb {
                    ui.ctx_mut().paint.push(PaintCmd::Image {
                        rect: well,
                        uv_min: Pos2::new(0.0, 0.0),
                        uv_max: Pos2::new(1.0, 1.0),
                        tint: Color::WHITE,
                        texture: tex,
                    });
                } else if let Some(tex) = type_icon {
                    paint_icon(ui, tex, well.center(), 16.0, own_colors(false));
                }
                ui.painter().rect_filled(
                    Rect::from_min_max(
                        Pos2::new(well.min.x, well.max.y - 2.0),
                        Pos2::new(well.max.x, well.max.y),
                    ),
                    0.0,
                    tcol,
                );
                x = well.max.x + 7.0;
            }
            let col = if is_current {
                style.palette.selection_text
            } else {
                style.palette.text
            };
            let tsz = ui.painter().measure_text(name, style.fonts.body, None);
            ui.painter().text(
                Pos2::new(x, r.center().y - tsz.y * 0.5),
                name,
                style.fonts.body,
                col,
                Some(r.max.x - x - 50.0),
            );
            if is_current {
                let tag = "current";
                let sz = ui
                    .painter()
                    .measure_text_family(tag, 9.0, None, FontFamily::Mono);
                ui.painter().text_family(
                    Pos2::new(r.max.x - 6.0 - sz.x, r.center().y - sz.y * 0.5),
                    tag,
                    9.0,
                    style.palette.selection_text.with_alpha(0.75),
                    None,
                    FontFamily::Mono,
                );
            }
            resp.clicked
        };

        let list = |ui: &mut Ui, chosen: &mut Option<String>| {
            if entry_row(ui, 0, "None", None, path.is_empty(), false) {
                *chosen = Some(String::new());
            }
            for (i, e) in entries.iter().enumerate() {
                // An asset by its path: two of them can share a name.
                ui.name_next(&e.path);
                if entry_row(ui, i + 1, &e.name, e.thumb, path.as_str() == e.path, true) {
                    *chosen = Some(e.path.clone());
                }
            }
            if entries.is_empty() {
                Label::new("No assets found")
                    .color(ui.style().palette.text_secondary)
                    .show(ui);
            }
        };
        if shown > 9 {
            ScrollArea::new(9.0 * row_h).show(ui, |ui| list(ui, &mut chosen));
        } else {
            list(ui, &mut chosen);
        }

        // Reference actions.
        ui.separator();
        let clip = ui
            .ctx()
            .memory
            .data_get::<String>(asset_ref_clipboard_id())
            .cloned();
        let action_row = |ui: &mut Ui, key: &str, label: &str, enabled: bool| -> bool {
            let r = ui.allocate(Vec2::new(inner_w, row_h));
            let resp = ui.interact(pid.with(key), r);
            if let Some(node) = ui.record(pid.with(key), WidgetKind::MenuItem, label, r) {
                node.enabled = enabled;
            }
            let style = ui.style();
            if resp.hovered && enabled {
                ui.painter().rect_filled(r, 3.0, style.palette.hover);
            }
            let col = if enabled {
                style.palette.text
            } else {
                style.palette.text_disabled
            };
            let sz = ui.painter().measure_text(label, style.fonts.body, None);
            ui.painter().text(
                Pos2::new(r.min.x + 8.0, r.center().y - sz.y * 0.5),
                label,
                style.fonts.body,
                col,
                None,
            );
            resp.clicked && enabled
        };
        if action_row(ui, "copy_ref", "Copy Reference", !path.is_empty()) {
            let p = path.clone();
            ui.ctx_mut().memory.data_insert(asset_ref_clipboard_id(), p);
        }
        if action_row(ui, "paste_ref", "Paste Reference", clip.is_some()) {
            if let Some(c) = clip {
                chosen = Some(c);
            }
        }
        if action_row(ui, "clear_ref", "Clear", !path.is_empty()) {
            chosen = Some(String::new());
        }

        // Footer: mono count + keys.
        ui.separator();
        let f = ui.allocate(Vec2::new(inner_w, 18.0));
        let style = ui.style();
        let plural = match primary_type {
            AssetType::Mesh | AssetType::Model => "meshes",
            AssetType::Material => "materials",
            AssetType::Texture => "textures",
            AssetType::Audio => "audio clips",
            _ => "assets",
        };
        let count = format!("{shown} of {total} {plural}");
        ui.painter().text_family(
            Pos2::new(f.min.x + 6.0, f.min.y + 3.0),
            &count,
            9.5,
            style.palette.text_disabled,
            None,
            FontFamily::Mono,
        );
        let esc = "Esc";
        let sz = ui
            .painter()
            .measure_text_family(esc, 9.5, None, FontFamily::Mono);
        ui.painter().text_family(
            Pos2::new(f.max.x - 6.0 - sz.x, f.min.y + 3.0),
            esc,
            9.5,
            style.palette.text_disabled,
            None,
            FontFamily::Mono,
        );
    });
    if let Some(c) = chosen {
        *path = c;
        ui.ctx_mut().memory.get_or_default(pid).bool_state = false;
    }
}

// ── Component editors ────────────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
fn render_components(
    ui: &mut Ui,
    registry: &ComponentRegistry,
    panel: &mut InspectorPanel,
    world: &mut World,
    entity: Entity,
    asset_browser: &mut AssetBrowserPanel,
    picker_icon: Option<TextureId>,
    icons: &std::collections::HashMap<String, TextureId>,
    graph_editors: &std::collections::HashMap<String, GraphEditorState>,
) {
    // The key of the one that goes.
    let mut remove: Option<&schema::Name> = None;
    macro_rules! picker {
        () => {
            &mut Picker {
                swatches: &mut panel.crusty_swatches,
                eye: &mut panel.crusty_eyedropper,
                icon: picker_icon,
            }
        };
    }

    if panel.matches_filter("name") && has::<Name>(world, entity) {
        edit_name(ui, world, entity);
    }
    if (panel.matches_filter("transform")
        || panel.matches_filter("position")
        || panel.matches_filter("rotation")
        || panel.matches_filter("scale"))
        && has::<Transform>(world, entity)
    {
        edit_transform(ui, panel, world, entity);
    }
    if (panel.matches_filter("camera") || panel.matches_filter("fov"))
        && has::<Camera>(world, entity)
        && edit_camera(ui, world, entity, picker!())
    {
        remove = Some(&Camera::describe().key);
    }
    if (panel.matches_filter("mesh")
        || panel.matches_filter("renderer")
        || panel.matches_filter("material"))
        && has::<MeshRenderer>(world, entity)
        && edit_mesh_renderer(ui, registry, world, entity, asset_browser, icons)
    {
        remove = Some(&MeshRenderer::describe().key);
    }
    if (panel.matches_filter("directional")
        || panel.matches_filter("light")
        || panel.matches_filter("sun"))
        && has::<DirectionalLight>(world, entity)
        && edit_directional_light(ui, world, entity, picker!())
    {
        remove = Some(&DirectionalLight::describe().key);
    }
    if (panel.matches_filter("point") || panel.matches_filter("light"))
        && has::<PointLight>(world, entity)
        && edit_point_light(ui, world, entity, picker!())
    {
        remove = Some(&PointLight::describe().key);
    }
    if (panel.matches_filter("spot") || panel.matches_filter("light"))
        && has::<SpotLight>(world, entity)
        && edit_spot_light(ui, world, entity, picker!())
    {
        remove = Some(&SpotLight::describe().key);
    }
    if (panel.matches_filter("sky") || panel.matches_filter("sun") || panel.matches_filter("light"))
        && has::<Sky>(world, entity)
        && edit_sky(ui, world, entity)
    {
        remove = Some(&Sky::describe().key);
    }
    if (panel.matches_filter("rigid")
        || panel.matches_filter("body")
        || panel.matches_filter("physics"))
        && has::<RigidBody>(world, entity)
        && edit_rigidbody(ui, world, entity, panel.physics_inactive)
    {
        remove = Some(&RigidBody::describe().key);
    }
    if (panel.matches_filter("collider")
        || panel.matches_filter("physics")
        || panel.matches_filter("collision"))
        && has::<Collider>(world, entity)
        && edit_collider(ui, world, entity, panel.physics_inactive)
    {
        remove = Some(&Collider::describe().key);
    }
    if (panel.matches_filter("graph")
        || panel.matches_filter("script")
        || panel.matches_filter("runner"))
        && has::<GraphRunner>(world, entity)
        && edit_graph_runner(
            ui,
            registry,
            panel,
            world,
            entity,
            asset_browser,
            icons,
            graph_editors,
        )
    {
        remove = Some(&GraphRunner::describe().key);
    }
    if panel.matches_filter("claw script")
        && has::<ClawScript>(world, entity)
        && edit_claw_script(ui, world, entity, panel.claw_inactive)
    {
        remove = Some(&ClawScript::describe().key);
    }
    if (panel.matches_filter("skeleton")
        || panel.matches_filter("bone")
        || panel.matches_filter("animation"))
        && has::<SkeletonInstance>(world, entity)
    {
        edit_skeleton(ui, world, entity);
    }
    if (panel.matches_filter("animation")
        || panel.matches_filter("playback")
        || panel.matches_filter("clip"))
        && has::<AnimationPlayer>(world, entity)
    {
        edit_animation_player(ui, world, entity);
    }
    if (panel.matches_filter("animation")
        || panel.matches_filter("graph")
        || panel.matches_filter("runner"))
        && has::<AnimGraphRunner>(world, entity)
        && edit_anim_graph_runner(ui, world, entity, asset_browser, icons)
    {
        remove = Some(&AnimGraphRunner::describe().key);
    }
    if (panel.matches_filter("audio")
        || panel.matches_filter("emitter")
        || panel.matches_filter("sound")
        || panel.matches_filter("clip"))
        && has::<AudioEmitter>(world, entity)
        && edit_audio_emitter(ui, world, entity, asset_browser, icons)
    {
        remove = Some(&AudioEmitter::describe().key);
    }
    if (panel.matches_filter("audio") || panel.matches_filter("listener"))
        && has::<AudioListener>(world, entity)
        && edit_audio_listener(ui, world, entity)
    {
        remove = Some(&AudioListener::describe().key);
    }
    if (panel.matches_filter("plankton")
        || panel.matches_filter("vfx")
        || panel.matches_filter("particle"))
        && has::<ParticleEffect>(world, entity)
        && edit_particle_effect(ui, registry, world, entity, picker!())
    {
        remove = Some(&ParticleEffect::describe().key);
    }
    if (panel.matches_filter("static")
        || panel.matches_filter("collision")
        || panel.matches_filter("physics"))
        && has::<StaticCollision>(world, entity)
        && edit_static_collision(ui, world, entity)
    {
        remove = Some(&StaticCollision::describe().key);
    }
    if (panel.matches_filter("character")
        || panel.matches_filter("movement")
        || panel.matches_filter("player"))
        && has::<CharacterMovement>(world, entity)
        && edit_character_movement(ui, world, entity)
    {
        remove = Some(&CharacterMovement::describe().key);
    }
    if (panel.matches_filter("player") || panel.matches_filter("input"))
        && has::<PlayerInput>(world, entity)
        && edit_player_input(ui, world, entity)
    {
        remove = Some(&PlayerInput::describe().key);
    }
    if (panel.matches_filter("orbit") || panel.matches_filter("camera"))
        && has::<OrbitCamera>(world, entity)
        && edit_orbit_camera(ui, world, entity)
    {
        remove = Some(&OrbitCamera::describe().key);
    }

    if let Some(component) = remove.and_then(|key| registry.get(key)) {
        component.remove(world, entity);
    }
}

fn edit_name(ui: &mut Ui, world: &mut World, entity: Entity) {
    if let Ok(mut name) = world.get::<&mut Name>(entity) {
        component_section(ui, "Name", cat("geometry"), false, |ui| {
            property_row(ui, "Name:", |ui| {
                let field_bg = ui.style().palette.input;
                // text_edit_width
                let w = (ui.available_size().x - 8.0).clamp(60.0, 280.0);
                TextEdit::new(&mut name.0)
                    .width(w)
                    .height(18.0)
                    .fill(field_bg)
                    .show_full(ui);
            });
        });
    }
}

fn edit_transform(ui: &mut Ui, panel: &mut InspectorPanel, world: &mut World, entity: Entity) {
    let snapshot = world.get::<&Transform>(entity).ok().map(|t| *t);

    if let Ok(mut transform) = world.get::<&mut Transform>(entity) {
        let euler_cache = &mut panel.euler_cache;
        component_section(ui, "Transform", cat("geometry"), false, |ui| {
            let mut position = [
                transform.position.x,
                transform.position.y,
                transform.position.z,
            ];

            let entity_id = entity.id() as u64;
            let needs_recompute = match euler_cache.get(&entity_id) {
                Some((cached_quat, _)) => {
                    !quaternions_approximately_equal(cached_quat, &transform.rotation)
                }
                None => true,
            };
            if needs_recompute {
                let new_euler = quaternion_to_euler_degrees(&transform.rotation);
                euler_cache.insert(entity_id, (transform.rotation, new_euler));
            }
            let mut euler = euler_cache.get(&entity_id).unwrap().1;
            for item in &mut euler {
                if !item.is_finite() {
                    *item = 0.0;
                } else {
                    *item = clean_display_degrees(*item);
                }
            }
            let euler_before = euler;

            let mut scale = [transform.scale.x, transform.scale.y, transform.scale.z];

            ui.add_space(2.0);
            let reset_pos = vec3_row(
                ui,
                "Position",
                &mut position,
                0.1,
                f32::MIN..=f32::MAX,
                None,
            );
            let reset_rot = vec3_row(ui, "Rotation", &mut euler, 1.0, -180.0..=180.0, Some("°"));
            let reset_scale = vec3_row(ui, "Scale", &mut scale, 0.01, 0.001..=1000.0, None);
            ui.add_space(2.0);

            transform.position = Vec3::new(position[0], position[1], position[2]);
            transform.scale = Vec3::new(scale[0], scale[1], scale[2]);

            if euler != euler_before {
                let new_quat = euler_degrees_to_quaternion(&euler);
                transform.rotation = new_quat;
                euler_cache.insert(entity_id, (new_quat, euler));
            }
            if reset_pos {
                transform.position = Vec3::ZERO;
            }
            if reset_rot {
                transform.rotation = Quat::IDENTITY;
                euler_cache.insert(entity_id, (Quat::IDENTITY, [0.0, 0.0, 0.0]));
            }
            if reset_scale {
                transform.scale = Vec3::ONE;
            }
        });
    }

    if let Some(before) = snapshot {
        // As values, where a NaN is no change.
        let now = world.get::<&Transform>(entity).map(|now| now.to_value());
        if now.is_ok_and(|now| now != before.to_value()) {
            crate::engine::ecs::hierarchy::mark_transform_dirty(world, entity);
        }
    }
}

fn edit_camera(ui: &mut Ui, world: &mut World, entity: Entity, picker: &mut Picker) -> bool {
    let Ok(mut camera) = world.get::<&mut Camera>(entity) else {
        return false;
    };
    component_section(ui, "Camera", cat("cameras"), true, |ui| {
        checkbox_row(ui, "Active", &mut camera.active);

        #[derive(PartialEq, Copy, Clone)]
        enum Proj {
            Perspective,
            Orthographic,
        }
        let mut kind = match camera.projection {
            CameraProjection::Perspective => Proj::Perspective,
            CameraProjection::Orthographic { .. } => Proj::Orthographic,
        };
        let before = kind;
        property_row(ui, "Projection", |ui| {
            let label = match kind {
                Proj::Perspective => "Perspective",
                Proj::Orthographic => "Orthographic",
            };
            ComboBox::new("cam_projection")
                .selected_text(label)
                .width(100.0)
                .show_ui(ui, |ui| {
                    SelectableValue::new(&mut kind, Proj::Perspective, "Perspective").show(ui);
                    SelectableValue::new(&mut kind, Proj::Orthographic, "Orthographic").show(ui);
                });
        });
        if kind != before {
            camera.projection = match kind {
                Proj::Perspective => CameraProjection::Perspective,
                Proj::Orthographic => CameraProjection::Orthographic { size: 10.0 },
            };
        }

        match &mut camera.projection {
            CameraProjection::Perspective => {
                slider_row(ui, "FOV", &mut camera.fov, 30.0..=120.0, "°");
            }
            CameraProjection::Orthographic { size } => {
                drag_row(ui, "Ortho Size", size, 0.1, 0.1..=1000.0, "");
            }
        }

        let near_max = (camera.far - 0.001).max(0.002);
        let far_min = (camera.near + 0.001).min(99999.0);
        drag_row(ui, "Near", &mut camera.near, 0.01, 0.001..=near_max, "");
        drag_row(ui, "Far", &mut camera.far, 1.0, far_min..=100000.0, "");

        color_row(
            ui,
            "cam_clear_color",
            "Clear Color",
            &mut camera.clear_color,
            picker,
        );

        let shown = camera.priority as f32;
        let mut priority = shown;
        property_row(ui, "Priority", |ui| {
            let field_bg = ui.style().palette.input;
            DragValue::new(&mut priority)
                .speed(0.5)
                .range(-100.0..=100.0)
                .decimals(0)
                .width(60.0)
                .height(FIELD_H)
                .fill(field_bg)
                .show(ui);
        });
        // An `f32` cannot hold each whole number.
        if priority != shown {
            camera.priority = priority.round() as i32;
        }
    })
}

fn edit_mesh_renderer(
    ui: &mut Ui,
    registry: &ComponentRegistry,
    world: &mut World,
    entity: Entity,
    asset_browser: &mut AssetBrowserPanel,
    icons: &std::collections::HashMap<String, TextureId>,
) -> bool {
    let Ok(mut renderer) = world.get::<&mut MeshRenderer>(entity) else {
        return false;
    };
    let mut chosen = None;
    let remove = component_section(ui, "Mesh Renderer", cat("materials"), true, |ui| {
        checkbox_row(ui, "Visible", &mut renderer.visible);

        asset_ref_field(
            ui,
            "mesh_slot",
            "Mesh",
            &mut renderer.mesh_path,
            &[AssetType::Mesh, AssetType::Model],
            asset_browser,
            icons,
        );

        // The mesh's own materials while the entity names none, and a slot for
        // each submesh. They are only stored once one is chosen: drawing must not
        // change the scene.
        let own = renderer.own_materials().map_or(0, <[String]>::len);
        let mut slots = renderer.materials().to_vec();
        slots.resize(slots.len().max(own).max(1), String::new());
        let shown = slots.clone();
        let slot_count = slots.len();
        for (i, path) in slots.iter_mut().enumerate() {
            let label = if slot_count == 1 {
                "Material".to_string()
            } else {
                format!("Material {i}")
            };
            asset_ref_field(
                ui,
                &format!("material_slot_{i}"),
                &label,
                path,
                &[AssetType::Material],
                asset_browser,
                icons,
            );
        }
        if slots != shown {
            chosen = Some((slots, shown));
        }

        ui.add_space(2.0);
        Checkbox::new(&mut renderer.cast_shadows, "Cast Shadows").show(ui);
        Checkbox::new(&mut renderer.receive_shadows, "Receive Shadows").show(ui);
    });
    drop(renderer);
    if let Some((slots, shown)) = chosen {
        choose_materials(registry, world, entity, slots, &shown);
    }
    remove
}

/// Stores `slots`, of which the user changed those that are not as `shown`. One of
/// the others whose material this build does not know stays as it is: `shown` has
/// that of the mesh there.
fn choose_materials(
    registry: &ComponentRegistry,
    world: &World,
    entity: Entity,
    mut slots: Vec<String>,
    shown: &[String],
) {
    if let Ok(renderer) = world.get::<&MeshRenderer>(entity) {
        // There can be more than the mesh has parts.
        slots.resize(
            slots.len().max(renderer.material_paths.len()),
            String::new(),
        );
    }
    let component = registry.get(&MeshRenderer::describe().key);
    let value = component.and_then(|component| component.read(world, entity));
    if let Some(Value::List(paths)) = value.as_ref().and_then(|v| v.field("material_paths")) {
        for ((slot, shown), path) in slots.iter_mut().zip(shown).zip(paths) {
            if slot == shown && path.as_text().is_none() {
                slot.clear();
            }
        }
    }
    if let Ok(mut renderer) = world.get::<&mut MeshRenderer>(entity) {
        renderer.material_paths = slots;
    }
}

fn direction_row(ui: &mut Ui, dir: &mut [f32; 3]) {
    property_row(ui, "Direction", |ui| {
        let field_bg = ui.style().palette.input;
        for (prefix, v) in ["X: ", "Y: ", "Z: "].into_iter().zip(dir.iter_mut()) {
            // `Direction/x`, as a position's fields are named.
            ui.name_next(&prefix[..1].to_lowercase());
            DragValue::new(v)
                .prefix(prefix)
                .speed(0.01)
                .range(-1.0..=1.0)
                .width(62.0)
                .height(FIELD_H)
                .fill(field_bg)
                .show(ui);
            ui.add_space(4.0);
        }
    });
}

fn edit_directional_light(
    ui: &mut Ui,
    world: &mut World,
    entity: Entity,
    picker: &mut Picker,
) -> bool {
    let has_sky = sky::sky(world).is_some();
    let Ok(mut light) = world.get::<&mut DirectionalLight>(entity) else {
        return false;
    };
    component_section(ui, "Directional Light", cat("lights"), true, |ui| {
        let mut dir = [light.direction.x, light.direction.y, light.direction.z];
        if has_sky {
            let dim = ui.style().palette.text_secondary;
            property_row(ui, "Direction", |ui| {
                Label::new("From the hour of the Sky").color(dim).show(ui);
            });
            Label::new("Color and intensity are those of a high sun on a clear day")
                .color(dim)
                .show(ui);
        } else {
            direction_row(ui, &mut dir);
        }
        // Normalized on an edit only: drawing must not change the scene.
        let edited = Vec3::new(dir[0], dir[1], dir[2]);
        if edited != light.direction {
            let len = edited.length();
            light.direction = if len > 0.001 { edited / len } else { edited };
        }

        let mut color = [light.color.x, light.color.y, light.color.z];
        if color_row(ui, "dir_light_color", "Color", &mut color, picker) {
            light.color = Vec3::new(color[0], color[1], color[2]);
        }

        slider_row(ui, "Intensity", &mut light.intensity, 0.0..=10.0, "");

        Checkbox::new(&mut light.shadow_enabled, "Cast Shadows").show(ui);
        if light.shadow_enabled {
            drag_row(
                ui,
                "Normal Offset",
                &mut light.shadow_normal_offset,
                0.05,
                0.0..=10.0,
                " texels",
            );
        }
    })
}

fn edit_point_light(ui: &mut Ui, world: &mut World, entity: Entity, picker: &mut Picker) -> bool {
    let Ok(mut light) = world.get::<&mut PointLight>(entity) else {
        return false;
    };
    component_section(ui, "Point Light", cat("lights"), true, |ui| {
        let mut color = [light.color.x, light.color.y, light.color.z];
        if color_row(ui, "point_light_color", "Color", &mut color, picker) {
            light.color = Vec3::new(color[0], color[1], color[2]);
        }

        slider_row(ui, "Intensity", &mut light.intensity, 0.0..=100.0, "");
        drag_row(ui, "Radius", &mut light.radius, 0.1, 0.1..=1000.0, "");

        falloff_row(ui, "pl_falloff", &mut light.falloff);
    })
}

fn edit_spot_light(ui: &mut Ui, world: &mut World, entity: Entity, picker: &mut Picker) -> bool {
    let Ok(mut light) = world.get::<&mut SpotLight>(entity) else {
        return false;
    };
    component_section(ui, "Spot Light", cat("lights"), true, |ui| {
        let light = &mut *light;
        let mut color = light.color.to_array();
        if color_row(ui, "spot_light_color", "Color", &mut color, picker) {
            light.color = Vec3::from(color);
        }
        slider_row(ui, "Intensity", &mut light.intensity, 0.0..=100.0, "");
        drag_row(ui, "Radius", &mut light.radius, 0.1, 0.1..=1000.0, "");

        // The one that is edited takes the other along.
        let (inner, outer) = (light.inner_angle, light.outer_angle);
        slider_row(ui, "Inner Angle", &mut light.inner_angle, 0.0..=90.0, "°");
        slider_row(ui, "Outer Angle", &mut light.outer_angle, 0.0..=90.0, "°");
        if light.inner_angle != inner {
            light.outer_angle = light.outer_angle.max(light.inner_angle);
        } else if light.outer_angle != outer {
            light.inner_angle = light.inner_angle.min(light.outer_angle);
        }

        falloff_row(ui, "spot_falloff", &mut light.falloff);
    })
}

fn edit_sky(ui: &mut Ui, world: &mut World, entity: Entity) -> bool {
    let is_used = sky::sky_entity(world) == Some(entity);
    let Ok(mut sky) = world.get::<&mut Sky>(entity) else {
        return false;
    };
    component_section(ui, "Sky", cat("lights"), true, |ui| {
        if !is_used {
            let warning = super::theme::Palette::invariant_status().warning;
            Label::new("The scene has another Sky, which is the one that counts")
                .color(warning)
                .show(ui);
        }
        // To look at a sky does not change it.
        let shown = checked_sky(&sky);
        let mut edited = shown;

        slider_row(ui, "Hour", &mut edited.hour, 0.0..=24.0, " h");
        // How long a day is in Play; at 0 the hour stands still.
        drag_row(
            ui,
            "Day Length",
            &mut edited.day_minutes,
            0.1,
            0.0..=shown.day_minutes.max(1440.0),
            " min",
        );
        slider_row(ui, "Sun Tilt", &mut edited.tilt, -90.0..=90.0, "°");
        slider_row(ui, "Air", &mut edited.air, 0.0..=SKY_MAX_AMOUNT, "");
        slider_row(ui, "Haze", &mut edited.haze, 0.0..=SKY_MAX_AMOUNT, "");
        drag_row(ui, "Fog", &mut edited.fog, 0.02, 0.0..=SKY_MAX_FOG, " /km");
        drag_row(
            ui,
            "Fog Base",
            &mut edited.fog_base,
            0.5,
            SKY_FOG_BASE_RANGE,
            " m",
        );
        drag_row(
            ui,
            "Fog Falloff",
            &mut edited.fog_falloff,
            0.5,
            SKY_FOG_FALLOFF_RANGE,
            " m",
        );
        store_sky(&mut sky, &shown, &edited);
    })
}

/// Stores what was edited, and nothing else: another value that is out of its range
/// stays.
fn store_sky(sky: &mut Sky, shown: &Sky, edited: &Sky) {
    macro_rules! store {
        ($($field:ident)*) => {
            $(if edited.$field != shown.$field {
                sky.$field = edited.$field;
            })*
        };
    }
    store!(hour day_minutes tilt air haze fog fog_base fog_falloff);
}

fn falloff_row(ui: &mut Ui, id: &str, falloff: &mut LightFalloff) {
    property_row(ui, "Falloff", |ui| {
        ComboBox::new(id)
            .selected_text(format!("{falloff:?}"))
            .width(140.0)
            .show_ui(ui, |ui| {
                for (value, label) in [
                    (LightFalloff::Linear, "Linear"),
                    (LightFalloff::Quadratic, "Quadratic"),
                    (LightFalloff::InverseSquare, "Inverse Square"),
                ] {
                    SelectableValue::new(falloff, value, label).show(ui);
                }
            });
    });
}

/// The passive note shown on physics components when `physics_rapier` is not
/// running (39.8 D7): the values still edit, save and load — nothing moves.
fn physics_inert_note(ui: &mut Ui) {
    let color = super::theme::Palette::invariant_status().warning;
    Label::new("physics_rapier disabled \u{2014} components inert")
        .color(color)
        .show(ui);
    ui.add_space(2.0);
}

fn edit_rigidbody(ui: &mut Ui, world: &mut World, entity: Entity, physics_inactive: bool) -> bool {
    let Ok(mut rb) = world.get::<&mut RigidBody>(entity) else {
        return false;
    };
    component_section(ui, "Rigid Body", cat("physics"), true, |ui| {
        if physics_inactive {
            physics_inert_note(ui);
        }

        property_row(ui, "Type", |ui| {
            ComboBox::new("rb_type")
                .selected_text(format!("{:?}", rb.body_type))
                .width(140.0)
                .show_ui(ui, |ui| {
                    SelectableValue::new(&mut rb.body_type, RigidBodyType::Dynamic, "Dynamic")
                        .show(ui);
                    SelectableValue::new(&mut rb.body_type, RigidBodyType::Kinematic, "Kinematic")
                        .show(ui);
                    SelectableValue::new(&mut rb.body_type, RigidBodyType::Static, "Static")
                        .show(ui);
                });
        });

        if rb.body_type == RigidBodyType::Dynamic {
            drag_row(ui, "Mass", &mut rb.mass, 0.1, 0.001..=10000.0, "");
        }

        slider_row(ui, "Linear Damp", &mut rb.linear_damping, 0.0..=10.0, "");
        slider_row(ui, "Angular Damp", &mut rb.angular_damping, 0.0..=10.0, "");

        Checkbox::new(&mut rb.can_sleep, "Can Sleep").show(ui);

        if rb.body_type == RigidBodyType::Dynamic {
            drag_row(
                ui,
                "Gravity Scale",
                &mut rb.gravity_scale,
                0.1,
                -10.0..=10.0,
                "",
            );
        }

        Checkbox::new(&mut rb.continuous_collision, "CCD (Continuous)").show(ui);

        let mut lock = rb.lock_rotation;
        property_row(ui, "Lock Rotation", |ui| {
            let style = ui.style();
            let font = style.fonts.body;
            let ax = crate::engine::editor::theme::Palette::invariant_axis();
            for ((axis, color), v) in [("X", ax.x), ("Y", ax.y), ("Z", ax.z)]
                .into_iter()
                .zip(lock.iter_mut())
            {
                let p = ui.cursor();
                ui.painter()
                    .text(Pos2::new(p.x, p.y + 1.0), axis, font, color, None);
                let axis_w = ui.painter().measure_text(axis, font, None).x;
                ui.add_space(axis_w + 3.0);
                ui.name_next(&axis.to_lowercase());
                Checkbox::new(v, "").show(ui);
                ui.add_space(8.0);
            }
        });
        rb.lock_rotation = lock;
    })
}

/// The `GraphRunner` rows: which graph, whether it runs, and what this object
/// sets the variables to that the graph leaves to each object.
#[allow(clippy::too_many_arguments)]
fn edit_graph_runner(
    ui: &mut Ui,
    registry: &ComponentRegistry,
    panel: &mut InspectorPanel,
    world: &mut World,
    entity: Entity,
    asset_browser: &mut AssetBrowserPanel,
    icons: &std::collections::HashMap<String, TextureId>,
    graph_editors: &std::collections::HashMap<String, GraphEditorState>,
) -> bool {
    use crate::engine::scripting::{normalize_graph_path, GraphRunner};

    let Ok(runner) = world.get::<&GraphRunner>(entity) else {
        return false;
    };
    panel.variables.refresh(&runner.graph, graph_editors);
    let variables = &panel.variables.list;
    let choices = &mut panel.object_choices;
    let rows = ObjectRows::new(ui, world, variables, &runner.values, choices, icons);
    drop(runner);
    let Ok(mut runner) = world.get::<&mut GraphRunner>(entity) else {
        return false;
    };
    let (mut request, mut other_graph) = (None, None);
    let remove = component_section(ui, "Graph Runner", cat("scripting"), true, |ui| {
        if panel.scripting_inactive {
            ui.label("The Graph Scripting plugin is disabled - this component is inert.");
        }
        let mut graph = runner.graph.clone();
        asset_ref_field(
            ui,
            "graph_slot",
            "Graph",
            &mut graph,
            &[AssetType::Graph],
            asset_browser,
            icons,
        );
        if runner.graph != graph {
            // With forward slashes: a path of the registry has `\` on Windows, and
            // may be that of the same graph.
            let graph = normalize_graph_path(&graph);
            other_graph = Some(graph).filter(|graph| *graph != runner.graph);
        }
        checkbox_row(ui, "Enabled", &mut runner.enabled);
        let pick = panel.object_pick.as_ref();
        request = object_value_rows(ui, variables, &mut runner.values, &rows, pick, icons);
    });
    drop(runner);
    if let Some(graph) = other_graph {
        panel.object_pick = None;
        set_graph(registry, world, entity, graph);
        return remove;
    }
    match request {
        Some(ObjectRequest::Set { slug, object }) => {
            set_object(world, entity, &slug, object);
        }
        Some(ObjectRequest::Pick { slug }) => {
            panel.object_pick = Some(ObjectPick::new(entity, slug));
        }
        Some(ObjectRequest::StopPicking) => panel.object_pick = None,
        None => {}
    }
    remove
}

/// Another graph for the runner of `entity`. The values are for the variables of
/// the old one, also those that nobody knows.
fn set_graph(registry: &ComponentRegistry, world: &mut World, entity: Entity, graph: String) {
    let key = &crate::engine::scripting::GraphRunner::describe().key;
    edit_value(registry, world, entity, key, |_, runner| {
        runner.set("graph", Value::Text(graph));
        runner.set("values", Value::Map(Default::default()));
    });
}

/// The `ClawScript` row: which script, and whether it runs.
fn edit_claw_script(ui: &mut Ui, world: &mut World, entity: Entity, inert: bool) -> bool {
    let Ok(mut script) = world.get::<&mut crate::engine::scripting::ClawScript>(entity) else {
        return false;
    };
    let (mut path, mut enabled) = (script.script().to_string(), script.enabled());
    component_section(ui, "Claw Script", cat("scripting"), true, |ui| {
        if !cfg!(feature = "claw") {
            ui.label("This build has no Claw scripting - this component is inert.");
        } else if inert {
            ui.label("Scripts run only in the startup scene, with the Claw Scripting plugin on.");
        }
        property_row(ui, "Script", |ui| {
            let field_bg = ui.style().palette.input;
            let w = (ui.available_size().x - 8.0).clamp(60.0, 280.0);
            TextEdit::new(&mut path)
                .width(w)
                .fill(field_bg)
                .show_full(ui);
        });
        checkbox_row(ui, "Enabled", &mut enabled);
        if (path.as_str(), enabled) != (script.script(), script.enabled()) {
            script.set(&path, enabled);
        }
    })
}

fn edit_collider(ui: &mut Ui, world: &mut World, entity: Entity, physics_inactive: bool) -> bool {
    let Ok(mut collider) = world.get::<&mut Collider>(entity) else {
        return false;
    };
    component_section(ui, "Collider", cat("physics"), true, |ui| {
        if physics_inactive {
            physics_inert_note(ui);
        }
        #[derive(PartialEq, Copy, Clone)]
        enum Shape {
            Cuboid,
            Ball,
            Capsule,
        }
        let mut kind = match &collider.shape {
            ColliderShape::Cuboid { .. } => Shape::Cuboid,
            ColliderShape::Ball { .. } => Shape::Ball,
            ColliderShape::Capsule { .. } => Shape::Capsule,
        };
        let before = kind;
        property_row(ui, "Shape", |ui| {
            let label = match kind {
                Shape::Cuboid => "Cuboid",
                Shape::Ball => "Ball",
                Shape::Capsule => "Capsule",
            };
            ComboBox::new("collider_shape")
                .selected_text(label)
                .width(140.0)
                .show_ui(ui, |ui| {
                    SelectableValue::new(&mut kind, Shape::Cuboid, "Cuboid").show(ui);
                    SelectableValue::new(&mut kind, Shape::Ball, "Ball").show(ui);
                    SelectableValue::new(&mut kind, Shape::Capsule, "Capsule").show(ui);
                });
        });
        if kind != before {
            collider.shape = match kind {
                Shape::Cuboid => ColliderShape::Cuboid {
                    half_extents: Vec3::new(0.5, 0.5, 0.5),
                },
                Shape::Ball => ColliderShape::Ball { radius: 0.5 },
                Shape::Capsule => ColliderShape::Capsule {
                    half_height: 0.5,
                    radius: 0.25,
                },
            };
        }

        match &mut collider.shape {
            ColliderShape::Cuboid { half_extents } => {
                let mut he = [half_extents.x, half_extents.y, half_extents.z];
                vec3_row(ui, "Extents", &mut he, 0.01, 0.001..=1000.0, None);
                *half_extents = Vec3::new(he[0], he[1], he[2]);
            }
            ColliderShape::Ball { radius } => {
                drag_row(ui, "Radius", radius, 0.01, 0.001..=1000.0, "");
            }
            ColliderShape::Capsule {
                half_height,
                radius,
            } => {
                drag_row(ui, "Half Height", half_height, 0.01, 0.001..=1000.0, "");
                drag_row(ui, "Radius", radius, 0.01, 0.001..=1000.0, "");
            }
        }

        slider_row(ui, "Friction", &mut collider.friction, 0.0..=2.0, "");
        slider_row(ui, "Restitution", &mut collider.restitution, 0.0..=1.0, "");

        Checkbox::new(&mut collider.is_sensor, "Is Sensor (Trigger)").show(ui);
        Checkbox::new(&mut collider.debug_draw_visible, "Debug Draw").show(ui);
    })
}

/// Small dim group caption inside a section (Speeds / Boom / ...).
fn group_label(ui: &mut Ui, text: &str) {
    let style = ui.style();
    Label::new(text)
        .size(style.fonts.small)
        .color(style.palette.text_secondary)
        .show(ui);
}

/// Read-only runtime line for a `CharacterMovement` entity, drawn in play
/// mode (the sections themselves are locked then).
fn movement_status(ui: &mut Ui, world: &World, entity: Entity) {
    let Ok(cm) = world.get::<&CharacterMovement>(entity) else {
        return;
    };
    let dim = ui.style().palette.text_secondary;
    ui.add_space(4.0);
    let status = format!(
        "Character: {}, {:.2} m/s",
        if cm.grounded { "grounded" } else { "airborne" },
        cm.horizontal_speed
    );
    let line = Label::new(&status).color(dim).show(ui);
    let id = ui.alloc_id("Character");
    ui.name_next("Character");
    ui.record(id, WidgetKind::Label, &status, line.rect);
}

fn edit_character_movement(ui: &mut Ui, world: &mut World, entity: Entity) -> bool {
    let Ok(mut cm) = world.get::<&mut CharacterMovement>(entity) else {
        return false;
    };
    let cm = &mut *cm;
    component_section(ui, "Character Movement", cat("physics"), true, |ui| {
        group_label(ui, "Speeds");
        drag_row(ui, "Walk", &mut cm.walk_speed, 0.01, 0.0..=50.0, " m/s");
        drag_row(ui, "Run", &mut cm.run_speed, 0.01, 0.0..=50.0, " m/s");
        group_label(ui, "Response");
        drag_row(ui, "Accel", &mut cm.accel, 0.1, 0.0..=500.0, " m/s\u{b2}");
        drag_row(ui, "Decel", &mut cm.decel, 0.1, 0.0..=500.0, " m/s\u{b2}");
        drag_row(
            ui,
            "Turn Rate",
            &mut cm.turn_rate_deg,
            1.0,
            0.0..=3600.0,
            " \u{b0}/s",
        );
        group_label(ui, "Traversal");
        drag_row(
            ui,
            "Jump Height",
            &mut cm.jump_height,
            0.01,
            0.0..=20.0,
            " m",
        );
        drag_row(
            ui,
            "Step Height",
            &mut cm.step_height,
            0.01,
            0.0..=2.0,
            " m",
        );
        slider_row(
            ui,
            "Stand Friction",
            &mut cm.standing_friction,
            0.0..=2.0,
            "",
        );
    })
}

fn edit_player_input(ui: &mut Ui, world: &mut World, entity: Entity) -> bool {
    let Ok(mut pi) = world.get::<&mut PlayerInput>(entity) else {
        return false;
    };
    component_section(ui, "Player Input", cat("physics"), true, |ui| {
        let text_row = |ui: &mut Ui, label: &str, value: &mut String| {
            property_row(ui, label, |ui| {
                let field_bg = ui.style().palette.input;
                let w = (ui.available_size().x - 8.0).clamp(60.0, 280.0);
                TextEdit::new(value)
                    .width(w)
                    .height(18.0)
                    .fill(field_bg)
                    .show_full(ui);
            });
        };
        text_row(ui, "Context", &mut pi.mapping_context);
        text_row(ui, "Move", &mut pi.move_action);
        text_row(ui, "Look", &mut pi.look_action);
        text_row(ui, "Jump", &mut pi.jump_action);
        text_row(ui, "Sprint", &mut pi.sprint_action);
    })
}

fn edit_orbit_camera(ui: &mut Ui, world: &mut World, entity: Entity) -> bool {
    // Resolve the target's display name before taking the `&mut` row.
    let target_label = world
        .get::<&OrbitCamera>(entity)
        .ok()
        .and_then(|oc| oc.target)
        .map(|guid| {
            world
                .query::<(&crate::engine::ecs::EntityGuid, Option<&Name>)>()
                .iter()
                .find(|(_, (g, _))| g.0 == guid)
                .map(|(_, (_, name))| name.map_or_else(|| "(unnamed)".to_string(), |n| n.0.clone()))
                .unwrap_or_else(|| "(missing entity)".to_string())
        });
    let Ok(mut oc) = world.get::<&mut OrbitCamera>(entity) else {
        return false;
    };
    let oc = &mut *oc;
    component_section(ui, "Orbit Camera", cat("cameras"), true, |ui| {
        property_row(ui, "Target", |ui| {
            let dim = ui.style().palette.text_secondary;
            match &target_label {
                Some(name) => {
                    Label::new(name.clone()).show(ui);
                    ui.add_space(6.0);
                    if Button::new("Clear").show(ui).clicked {
                        oc.target = None;
                    }
                }
                None => {
                    Label::new("auto \u{2014} first character")
                        .color(dim)
                        .show(ui);
                }
            }
        });
        group_label(ui, "Boom");
        drag_row(ui, "Distance", &mut oc.distance, 0.01, 0.0..=100.0, " m");
        drag_row(ui, "Min", &mut oc.min_distance, 0.01, 0.0..=100.0, " m");
        drag_row(ui, "Max", &mut oc.max_distance, 0.01, 0.0..=100.0, " m");
        group_label(ui, "Framing");
        drag_row(
            ui,
            "Pivot Height",
            &mut oc.pivot_height,
            0.01,
            -10.0..=10.0,
            " m",
        );
        drag_row(ui, "Shoulder", &mut oc.shoulder, 0.01, -10.0..=10.0, " m");
        group_label(ui, "Look");
        drag_row(
            ui,
            "Sensitivity",
            &mut oc.sensitivity,
            0.0001,
            0.0..=1.0,
            "",
        );
        drag_row(
            ui,
            "Pitch Min",
            &mut oc.pitch_min_deg,
            0.5,
            -89.0..=89.0,
            " \u{b0}",
        );
        drag_row(
            ui,
            "Pitch Max",
            &mut oc.pitch_max_deg,
            0.5,
            -89.0..=89.0,
            " \u{b0}",
        );
    })
}

fn edit_skeleton(ui: &mut Ui, world: &mut World, entity: Entity) {
    if let Ok(mut skeleton) = world.get::<&mut SkeletonInstance>(entity) {
        component_section(ui, "Skeleton", cat("animation"), false, |ui| {
            property_row(ui, "Bones", |ui| {
                Label::new(format!("{}", skeleton.bones.len())).show(ui);
            });
            Checkbox::new(&mut skeleton.debug_draw_visible, "Debug Draw").show(ui);

            if !skeleton.bones.is_empty() {
                CollapsingHeader::new("Bone List").show(ui, |ui| {
                    let bones = &skeleton.bones;
                    // Children per bone, in index order.
                    let mut children = vec![Vec::new(); bones.len()];
                    for (i, bone) in bones.iter().enumerate() {
                        if let Some(p) = bone.parent_index.filter(|&p| p < i) {
                            children[p].push(i);
                        }
                    }
                    for (i, bone) in bones.iter().enumerate() {
                        if bone.parent_index.filter(|&p| p < i).is_none() {
                            bone_tree_row(ui, bones, &children, i);
                        }
                    }
                });
            }
        });
    }
}

/// One row of the skeleton tree: a collapsing header for bones with
/// children, a plain label (aligned with sibling headers) for leaves.
fn bone_tree_row(ui: &mut Ui, bones: &[BoneData], children: &[Vec<usize>], i: usize) {
    let style = ui.style();
    let (font, dim) = (style.fonts.small, style.palette.text_secondary);
    let label = format!("{}  [{i}]", bones[i].name);
    if children[i].is_empty() {
        ui.horizontal(|ui| {
            ui.add_space(font + style.spacing.box_label_gap);
            Label::new(label).size(font).color(dim).show(ui);
        });
        return;
    }
    CollapsingHeader::new(label)
        .default_open(true)
        .text_size(font)
        .text_color(dim)
        .show(ui, |ui| {
            for &c in &children[i] {
                bone_tree_row(ui, bones, children, c);
            }
        });
}

fn edit_animation_player(ui: &mut Ui, world: &mut World, entity: Entity) {
    if let Ok(mut player) = world.get::<&mut AnimationPlayer>(entity) {
        component_section(ui, "Animation Player", cat("animation"), false, |ui| {
            property_row(ui, "Clip", |ui| {
                Label::new(player.clip.name.clone()).show(ui);
            });
            property_row(ui, "Duration", |ui| {
                Label::new(format!("{:.2}s", player.clip.duration_seconds)).show(ui);
            });

            ui.horizontal(|ui| {
                let is_playing = player.state == PlaybackState::Playing;
                // One name for the button's two labels.
                ui.name_next("play");
                if Button::new(if is_playing { "Stop" } else { "Play" })
                    .show(ui)
                    .clicked
                {
                    if is_playing {
                        player.stop();
                    } else {
                        player.play();
                    }
                }
                ui.add_space(4.0);
                if Button::new("Reset").show(ui).clicked {
                    player.reset();
                }
            });

            let duration = player.clip.duration_seconds.max(0.001);
            drag_row(ui, "Time", &mut player.time, 0.01, 0.0..=duration, "s");
            let w = ui.available_size().x - 8.0;
            Slider::new(&mut player.time, 0.0..=duration)
                .width(w.max(40.0))
                .show(ui);

            drag_row(ui, "Speed", &mut player.speed, 0.01, 0.0..=10.0, "");
            Checkbox::new(&mut player.looping, "Loop").show(ui);
        });
    }
}

/// The `AnimGraphRunner` row: which `.animgraph`, and whether it runs —
/// the animation twin of [`edit_graph_runner`]. Edits land directly on the component; the
/// system notices a re-pointed path or a cleared `enabled` on its next tick
/// and drops/re-arms the runtime (the same lifecycle hot-reload rides).
fn edit_anim_graph_runner(
    ui: &mut Ui,
    world: &mut World,
    entity: Entity,
    asset_browser: &mut AssetBrowserPanel,
    icons: &std::collections::HashMap<String, TextureId>,
) -> bool {
    let Ok(mut runner) = world.get::<&mut crate::engine::animation::graph::AnimGraphRunner>(entity)
    else {
        return false;
    };
    component_section(ui, "Anim Graph Runner", cat("animation"), true, |ui| {
        let mut graph = runner.graph.clone();
        asset_ref_field(
            ui,
            "anim_graph_slot",
            "Graph",
            &mut graph,
            &[AssetType::AnimGraph],
            asset_browser,
            icons,
        );
        if runner.graph != graph {
            // The component's contract is forward slashes (registry paths can
            // carry `\` on Windows); normalize so the runtime's stale check and
            // the saved scene both see the canonical form.
            runner.graph = crate::engine::scripting::normalize_graph_path(&graph);
        }
        checkbox_row(ui, "Enabled", &mut runner.enabled);
    })
}

fn edit_audio_emitter(
    ui: &mut Ui,
    world: &mut World,
    entity: Entity,
    asset_browser: &mut AssetBrowserPanel,
    icons: &std::collections::HashMap<String, TextureId>,
) -> bool {
    let Ok(mut emitter) = world.get::<&mut AudioEmitter>(entity) else {
        return false;
    };
    let mut remove_button = false;
    let remove_menu = component_section(ui, "Audio Emitter", cat("audio"), true, |ui| {
        asset_ref_field(
            ui,
            "audio_clip_slot",
            "Clip",
            &mut emitter.clip_path,
            &[AssetType::Audio],
            asset_browser,
            icons,
        );

        property_row(ui, "Bus", |ui| {
            ComboBox::new("audio_bus")
                .selected_text(emitter.bus.display_name())
                .width(140.0)
                .show_ui(ui, |ui| {
                    for &bus in AudioBus::ALL {
                        SelectableValue::new(&mut emitter.bus, bus, bus.display_name()).show(ui);
                    }
                });
        });

        drag_row(
            ui,
            "Volume (dB)",
            &mut emitter.volume_db,
            0.1,
            -80.0..=12.0,
            " dB",
        );
        drag_row(ui, "Pitch", &mut emitter.pitch, 0.01, 0.1..=4.0, "");

        ui.horizontal(|ui| {
            Checkbox::new(&mut emitter.looping, "Loop").show(ui);
            ui.add_space(12.0);
            Checkbox::new(&mut emitter.auto_play, "Auto-play").show(ui);
        });

        Checkbox::new(&mut emitter.spatial, "Spatial (3D)").show(ui);
        if emitter.spatial {
            drag_row(
                ui,
                "Max Distance",
                &mut emitter.max_distance,
                0.5,
                1.0..=1000.0,
                " m",
            );
            Checkbox::new(&mut emitter.hide_range_in_game, "Hidden in Game").show(ui);
        }

        ui.add_space(4.0);
        if Button::new("Remove")
            .text_color(ui.style().palette.danger)
            .show(ui)
            .clicked
        {
            remove_button = true;
        }
    });
    remove_menu || remove_button
}

fn edit_audio_listener(ui: &mut Ui, world: &mut World, entity: Entity) -> bool {
    let Ok(mut listener) = world.get::<&mut AudioListener>(entity) else {
        return false;
    };
    let mut remove_button = false;
    let remove_menu = component_section(ui, "Audio Listener", cat("audio"), true, |ui| {
        Checkbox::new(&mut listener.active, "Active").show(ui);
        ui.add_space(4.0);
        if Button::new("Remove")
            .text_color(ui.style().palette.danger)
            .show(ui)
            .clicked
        {
            remove_button = true;
        }
    });
    remove_menu || remove_button
}

fn edit_static_collision(ui: &mut Ui, world: &mut World, entity: Entity) -> bool {
    if world.get::<&StaticCollision>(entity).is_err() {
        return false;
    }
    let mut remove_button = false;
    let remove_menu = component_section(ui, "Static Collision", cat("physics"), true, |ui| {
        Label::new("Static collision source (cooked)").show(ui);
        ui.add_space(4.0);
        if Button::new("Remove")
            .text_color(ui.style().palette.danger)
            .show(ui)
            .clicked
        {
            remove_button = true;
        }
    });
    remove_menu || remove_button
}

fn edit_particle_effect(
    ui: &mut Ui,
    registry: &ComponentRegistry,
    world: &mut World,
    entity: Entity,
    picker: &mut Picker,
) -> bool {
    let Ok(mut effect) = world.get::<&mut ParticleEffect>(entity) else {
        return false;
    };
    let mut remove_button = false;
    let mut remove_module: Option<usize> = None;
    let mut chosen: Option<fn() -> ParticleEffect> = None;
    let remove_menu = component_section(ui, "Particle Effect", cat("vfx"), true, |ui| {
        property_row(ui, "Preset", |ui| {
            ComboBox::new("pe_preset")
                .selected_text("Select preset...")
                .width(140.0)
                .show_ui(ui, |ui| {
                    for (label, preset_fn) in [
                        ("Fire", ParticleEffect::fire as fn() -> ParticleEffect),
                        ("Smoke", ParticleEffect::smoke),
                        ("Sparks", ParticleEffect::sparks),
                        ("Dust", ParticleEffect::dust),
                    ] {
                        let mut dummy = false;
                        if SelectableValue::new(&mut dummy, true, label)
                            .show(ui)
                            .clicked
                        {
                            chosen = Some(preset_fn);
                        }
                    }
                });
        });

        CollapsingHeader::new("Lifecycle")
            .default_open(true)
            .show(ui, |ui| {
                Checkbox::new(&mut effect.enabled, "Enabled").show(ui);
                let shown = effect.capacity as f32;
                let mut capacity = shown;
                slider_row(ui, "Capacity", &mut capacity, 256.0..=4096.0, "");
                if capacity != shown {
                    effect.capacity = capacity.round() as u32;
                }
            });

        CollapsingHeader::new("Emission")
            .default_open(true)
            .show(ui, |ui| {
                #[derive(PartialEq, Copy, Clone)]
                enum Shape {
                    Point,
                    Sphere,
                    Cone,
                    Box,
                }
                let mut kind = match effect.spawn_shape {
                    SpawnShape::Point => Shape::Point,
                    SpawnShape::Sphere { .. } => Shape::Sphere,
                    SpawnShape::Cone { .. } => Shape::Cone,
                    SpawnShape::Box { .. } => Shape::Box,
                };
                let before = kind;
                property_row(ui, "Shape", |ui| {
                    let label = match kind {
                        Shape::Point => "Point",
                        Shape::Sphere => "Sphere",
                        Shape::Cone => "Cone",
                        Shape::Box => "Box",
                    };
                    ComboBox::new("pe_shape")
                        .selected_text(label)
                        .width(120.0)
                        .show_ui(ui, |ui| {
                            SelectableValue::new(&mut kind, Shape::Point, "Point").show(ui);
                            SelectableValue::new(&mut kind, Shape::Sphere, "Sphere").show(ui);
                            SelectableValue::new(&mut kind, Shape::Cone, "Cone").show(ui);
                            SelectableValue::new(&mut kind, Shape::Box, "Box").show(ui);
                        });
                });
                if kind != before {
                    effect.spawn_shape = match kind {
                        Shape::Point => SpawnShape::Point,
                        Shape::Sphere => SpawnShape::Sphere { radius: 1.0 },
                        Shape::Cone => SpawnShape::Cone {
                            angle_rad: 0.5,
                            radius: 0.5,
                        },
                        Shape::Box => SpawnShape::Box {
                            half_extents: [0.5, 0.5, 0.5],
                        },
                    };
                }

                match &mut effect.spawn_shape {
                    SpawnShape::Point => {}
                    SpawnShape::Sphere { radius } => {
                        drag_row(ui, "Radius", radius, 0.05, f32::MIN..=f32::MAX, "");
                    }
                    SpawnShape::Cone { angle_rad, radius } => {
                        drag_row(ui, "Angle", angle_rad, 0.01, f32::MIN..=f32::MAX, "");
                        drag_row(ui, "Radius", radius, 0.05, f32::MIN..=f32::MAX, "");
                    }
                    SpawnShape::Box { half_extents } => {
                        vec3_row(ui, "Extents", half_extents, 0.05, f32::MIN..=f32::MAX, None);
                    }
                }

                drag_row(ui, "Rate", &mut effect.emission_rate, 0.5, 0.0..=1000.0, "");
                let shown = effect.burst_count as f32;
                let mut burst = shown;
                property_row(ui, "Burst Count", |ui| {
                    let field_bg = ui.style().palette.input;
                    DragValue::new(&mut burst)
                        .speed(1.0)
                        .range(0.0..=100000.0)
                        .decimals(0)
                        .width(60.0)
                        .height(FIELD_H)
                        .fill(field_bg)
                        .show(ui);
                });
                if burst != shown {
                    effect.burst_count = burst.round().max(0.0) as u32;
                }
                drag_row(
                    ui,
                    "Burst Interval",
                    &mut effect.burst_interval,
                    0.01,
                    f32::MIN..=f32::MAX,
                    "",
                );
            });

        CollapsingHeader::new("Lifetime")
            .default_open(true)
            .show(ui, |ui| {
                let before = (effect.lifetime_min, effect.lifetime_max);
                drag_row(
                    ui,
                    "Min",
                    &mut effect.lifetime_min,
                    0.01,
                    0.01..=f32::MAX,
                    "",
                );
                drag_row(
                    ui,
                    "Max",
                    &mut effect.lifetime_max,
                    0.01,
                    0.01..=f32::MAX,
                    "",
                );
                let is_edited = (effect.lifetime_min, effect.lifetime_max) != before;
                if is_edited && effect.lifetime_min > effect.lifetime_max {
                    effect.lifetime_max = effect.lifetime_min;
                }
            });

        CollapsingHeader::new("Velocity")
            .default_open(true)
            .show(ui, |ui| {
                vec3_row(
                    ui,
                    "Initial",
                    &mut effect.initial_velocity,
                    0.1,
                    f32::MIN..=f32::MAX,
                    None,
                );
                drag_row(
                    ui,
                    "Variance",
                    &mut effect.velocity_variance,
                    0.05,
                    0.0..=f32::MAX,
                    "",
                );
            });

        CollapsingHeader::new("Modules")
            .default_open(true)
            .show(ui, |ui| {
                for (idx, module) in effect.update_modules.iter_mut().enumerate() {
                    let title = format!("{} [{idx}]", module.display_name());
                    CollapsingHeader::new(title)
                        .default_open(true)
                        .show(ui, |ui| {
                            match module {
                                UpdateModule::Gravity(v) | UpdateModule::Wind(v) => {
                                    vec3_row(ui, "Vector", v, 0.1, f32::MIN..=f32::MAX, None);
                                }
                                UpdateModule::Drag(v) => {
                                    drag_row(ui, "Drag", v, 0.01, 0.0..=f32::MAX, "");
                                }
                                UpdateModule::CurlNoise {
                                    strength,
                                    scale,
                                    speed,
                                } => {
                                    drag_row(ui, "Strength", strength, 0.05, 0.0..=f32::MAX, "");
                                    drag_row(ui, "Scale", scale, 0.05, 0.01..=f32::MAX, "");
                                    drag_row(ui, "Speed", speed, 0.01, f32::MIN..=f32::MAX, "");
                                }
                                UpdateModule::ColorOverLife { start, end } => {
                                    // Stored floats are sRGB-encoded; round-trip u8.
                                    for (label, chan, salt) in
                                        [("Start", start, "col_start"), ("End", end, "col_end")]
                                    {
                                        property_row(ui, label, |ui| {
                                            let before = [
                                                (chan[0] * 255.0) as u8,
                                                (chan[1] * 255.0) as u8,
                                                (chan[2] * 255.0) as u8,
                                                (chan[3] * 255.0) as u8,
                                            ];
                                            let mut c = Color::from_srgb_u8(
                                                before[0], before[1], before[2], before[3],
                                            );
                                            let mut cp =
                                                ColorPicker::new(format!("{salt}_{idx}"), &mut c)
                                                    .swatches(picker.swatches)
                                                    .eyedropper(picker.eye);
                                            if let Some(icon) = picker.icon {
                                                cp = cp.eyedropper_icon(icon);
                                            }
                                            cp.show(ui);
                                            let after = c.to_srgb_u8();
                                            if after != before {
                                                *chan = [
                                                    after[0] as f32 / 255.0,
                                                    after[1] as f32 / 255.0,
                                                    after[2] as f32 / 255.0,
                                                    after[3] as f32 / 255.0,
                                                ];
                                            }
                                        });
                                    }
                                }
                                UpdateModule::SizeOverLife { start, end } => {
                                    drag_row(ui, "Start", start, 0.005, 0.0..=f32::MAX, "");
                                    drag_row(ui, "End", end, 0.005, 0.0..=f32::MAX, "");
                                }
                            }
                            if Button::new("Remove Module")
                                .text_color(ui.style().palette.danger)
                                .show(ui)
                                .clicked
                            {
                                remove_module = Some(idx);
                            }
                        });
                }
                ui.add_space(4.0);
                let mut add: Option<UpdateModule> = None;
                ComboBox::new("pe_add_module")
                    .selected_text("Add Module...")
                    .width(160.0)
                    .show_ui(ui, |ui| {
                        let entries: [(&str, fn() -> UpdateModule); 6] = [
                            ("Gravity", || UpdateModule::Gravity([0.0, 0.0, -9.8])),
                            ("Drag", || UpdateModule::Drag(0.5)),
                            ("Wind", || UpdateModule::Wind([1.0, 0.0, 0.0])),
                            ("Curl Noise", || UpdateModule::CurlNoise {
                                strength: 1.0,
                                scale: 1.0,
                                speed: 0.5,
                            }),
                            ("Color Over Life", || UpdateModule::ColorOverLife {
                                start: [1.0, 1.0, 1.0, 1.0],
                                end: [1.0, 1.0, 1.0, 0.0],
                            }),
                            ("Size Over Life", || UpdateModule::SizeOverLife {
                                start: 0.1,
                                end: 0.0,
                            }),
                        ];
                        for (label, make) in entries {
                            let mut dummy = false;
                            if SelectableValue::new(&mut dummy, true, label)
                                .show(ui)
                                .clicked
                            {
                                add = Some(make());
                            }
                        }
                    });
                if let Some(module) = add {
                    effect.update_modules.push(module);
                }
            });

        CollapsingHeader::new("Rendering").show(ui, |ui| {
            property_row(ui, "Texture", |ui| {
                let field_bg = ui.style().palette.input;
                let w = (ui.available_size().x - 8.0).clamp(60.0, 280.0);
                TextEdit::new(&mut effect.texture_path)
                    .width(w)
                    .fill(field_bg)
                    .show_full(ui);
            });
            slider_row(
                ui,
                "Soft Fade",
                &mut effect.soft_fade_distance,
                0.0..=5.0,
                "",
            );
        });

        Checkbox::new(&mut effect.show_gizmos, "Show Gizmos").show(ui);

        ui.add_space(4.0);
        if Button::new("Remove")
            .text_color(ui.style().palette.danger)
            .show(ui)
            .clicked
        {
            remove_button = true;
        }
    });
    drop(effect);
    let key = &ParticleEffect::describe().key;
    if let Some(module) = remove_module {
        let list = [Step::Field("update_modules".into())];
        edit_value(registry, world, entity, key, |place_of, effect| {
            let place = place_of(&list, module);
            if let Some(Value::List(modules)) = effect.field_mut("update_modules") {
                if place < modules.len() {
                    modules.remove(place);
                }
            }
        });
    }
    if let Some(preset) = chosen {
        edit_value(registry, world, entity, key, |_, effect| {
            apply_preset(effect, &preset());
        });
    }
    remove_menu || remove_button
}

/// Gives `effect` all that makes the look of `preset`.
fn apply_preset(effect: &mut Value, preset: &ParticleEffect) {
    let Value::Struct(fields) = preset.to_value() else {
        return;
    };
    for (key, value) in fields {
        if !matches!(&*key, "capacity" | "show_gizmos" | "texture_path") {
            effect.set(key, value);
        }
    }
}

/// An edit of the component `key` that replaces a whole list or map, or takes an
/// item out. It is made on the value, so that what nobody knows of the others stays
/// with them, and that of the old ones goes. `edit` gets [`ComponentType::place_of_item`]
/// as well.
///
/// [`ComponentType::place_of_item`]: crate::engine::ecs::ComponentType::place_of_item
fn edit_value(
    registry: &ComponentRegistry,
    world: &mut World,
    entity: Entity,
    key: &str,
    edit: impl FnOnce(&dyn Fn(&[Step], usize) -> usize, &mut Value),
) {
    let Some(component) = registry.get(key) else {
        return;
    };
    let Some(mut value) = component.read(world, entity) else {
        return;
    };
    let place_of = |list: &[Step], index| component.place_of_item(world, entity, list, index);
    edit(&place_of, &mut value);
    component.insert(world, entity, &value);
}

// ── Add Component ────────────────────────────────────────────────────────

/// A light without a place is not drawn, and what held a sun may have none.
fn ensure_transform(world: &mut World, entity: Entity) {
    if !world.satisfies::<&Transform>(entity).unwrap_or(true) {
        let _ = world.insert_one(entity, Transform::default());
    }
}

fn render_add_component(ui: &mut Ui, world: &mut World, entity: Entity) {
    let has_rigidbody = has::<RigidBody>(world, entity);
    let has_collider = has::<Collider>(world, entity);
    let has_camera = has::<Camera>(world, entity);
    let has_dir_light = has::<DirectionalLight>(world, entity);
    let has_point_light = has::<PointLight>(world, entity);
    let has_spot_light = has::<SpotLight>(world, entity);
    // An entity is a camera or one light.
    let taken = has_camera || has_dir_light || has_point_light || has_spot_light;
    let has_sky = sky::sky(world).is_some();

    let warning = super::theme::Palette::invariant_status().warning;
    if has_rigidbody && !has_collider {
        Label::new("Warning: RigidBody without Collider")
            .color(warning)
            .show(ui);
    } else if !has_rigidbody && has_collider {
        Label::new("Warning: Collider without RigidBody")
            .color(warning)
            .show(ui);
    }

    ui.add_space(8.0);

    let dim = ui.style().palette.text_secondary;
    ui.name_next("add component");
    ComboBox::new("add_component")
        .selected_text("Add Component...")
        .width(150.0)
        .show_ui(ui, |ui| {
            let entry = |ui: &mut Ui, label: &str, conflict: bool| -> bool {
                if conflict {
                    Label::new(format!("{label} (conflicts)"))
                        .color(dim)
                        .show(ui);
                    return false;
                }
                let mut dummy = false;
                SelectableValue::new(&mut dummy, true, label)
                    .show(ui)
                    .clicked
            };

            if !has_camera && entry(ui, "Camera", taken) {
                let _ = world.insert_one(entity, Camera::default());
            }
            if !has_dir_light && entry(ui, "Directional Light", taken) {
                let _ = world.insert_one(entity, DirectionalLight::default());
            }
            if !has_point_light && entry(ui, "Point Light", taken) {
                let _ = world.insert_one(entity, PointLight::default());
                ensure_transform(world, entity);
            }
            if !has_spot_light && entry(ui, "Spot Light", taken) {
                let _ = world.insert_one(entity, SpotLight::default());
                ensure_transform(world, entity);
            }
            // A scene has one.
            if !has::<Sky>(world, entity) && entry(ui, "Sky", has_sky) {
                let _ = world.insert_one(entity, Sky::default());
            }
            if !has::<MeshRenderer>(world, entity) && entry(ui, "Mesh Renderer", false) {
                let _ = world.insert_one(entity, MeshRenderer::default());
            }
            if !has_rigidbody && entry(ui, "Rigid Body", false) {
                let _ = world.insert_one(entity, RigidBody::default());
            }
            if !has_collider && entry(ui, "Collider", false) {
                let _ = world.insert_one(entity, Collider::default());
            }
            if !has::<GraphRunner>(world, entity) && entry(ui, "Graph Runner", false) {
                let _ = world.insert_one(entity, GraphRunner::default());
            }
            if !has::<ClawScript>(world, entity) && entry(ui, "Claw Script", false) {
                let _ = world.insert_one(entity, ClawScript::default());
            }
            if !has::<AnimGraphRunner>(world, entity) && entry(ui, "Anim Graph Runner", false) {
                let _ = world.insert_one(entity, AnimGraphRunner::default());
            }
            if !has::<AudioEmitter>(world, entity) && entry(ui, "Audio Emitter", false) {
                let _ = world.insert_one(entity, AudioEmitter::default());
            }
            if !has::<AudioListener>(world, entity) && entry(ui, "Audio Listener", false) {
                let _ = world.insert_one(entity, AudioListener::default());
            }
            if !has::<StaticCollision>(world, entity) && entry(ui, "Static Collision", false) {
                let _ = world.insert_one(entity, StaticCollision);
            }

            ui.separator();
            Label::new("Gameplay")
                .size(ui.style().fonts.small)
                .color(dim)
                .show(ui);
            if !has::<CharacterMovement>(world, entity) && entry(ui, "Character Movement", false) {
                let _ = world.insert_one(entity, CharacterMovement::default());
            }
            if !has::<PlayerInput>(world, entity) && entry(ui, "Player Input", false) {
                let _ = world.insert_one(entity, PlayerInput::default());
            }
            if !has::<OrbitCamera>(world, entity) && entry(ui, "Orbit Camera", false) {
                let _ = world.insert_one(entity, OrbitCamera::default());
            }

            ui.separator();
            Label::new("VFX")
                .size(ui.style().fonts.small)
                .color(dim)
                .show(ui);
            if !has::<ParticleEffect>(world, entity) && entry(ui, "Particle Effect", false) {
                let _ = world.insert_one(entity, ParticleEffect::default());
                if world
                    .get::<&crate::engine::ecs::EntityGuid>(entity)
                    .is_err()
                {
                    let _ = world.insert_one(entity, crate::engine::ecs::EntityGuid::new());
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::{EntityGuid, ModelMaterials, TransformDirty};
    use crate::engine::rendering::GpuContext;
    use crusty_gui::context::Context;
    use crusty_gui::input::{Modifiers, RawInput};
    use crusty_gui::text::TextRenderer;
    use schema::sample::Dice;
    use schema::Node;

    /// To look at an object changes nothing, whatever a file has in it.
    #[test]
    fn a_look_at_an_object_is_no_edit() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let registry = ComponentRegistry::engine();
        let odd = [
            r#"(type: "Transform", position: (NaN, inf, -inf), scale: (0.0, -5.0, 1e30))"#,
            r#"(type: "Transform", rotation: (NaN, 0.0, 0.0, 0.0))"#,
            r#"(type: "Transform", rotation: (0.0, 0.0, 0.0, 0.0), more: 1)"#,
            r#"(type: "Camera", fov: 500.0, near: 9.0, far: 2.0, priority: 16777217)"#,
            r#"(type: "Camera", fov: NaN, near: NaN, far: NaN, priority: 2147483647)"#,
            r#"(type: "RigidBody", mass: -1.0, linear_damping: NaN)"#,
            r#"(type: "ParticleEffect", capacity: 4294967295, burst_count: 16777217)"#,
            r#"(type: "ParticleEffect", capacity: 1, lifetime_min: 5.0, lifetime_max: 1.0)"#,
            r#"(type: "ParticleEffect", update_modules: [{"module": "Vortex"}])"#,
            r#"(type: "Sky", hour: 99.0, fog: NaN, fog_falloff: -1.0)"#,
            r#"(type: "SpotLight", inner_angle: 80.0, outer_angle: 10.0)"#,
            r#"(type: "OrbitCamera", min_distance: 9.0, max_distance: 1.0)"#,
            r#"(type: "GraphRunner", graph: Some("graphs\\a.graph"), values: {"a": (type: "Int", value: 1)})"#,
            r#"(type: "AnimGraphRunner", graph: Some(".\\a.animgraph"))"#,
        ];
        let mut looks = Vec::new();
        for text in odd {
            let node = Node::parse(text).expect("a component");
            let key = node.field("type").and_then(Node::as_text).expect("a type");
            let component = registry.get(key).expect("known");
            looks.push((component, component.ty.read(&node, "type")));
        }
        let mut dice = Dice::new(7);
        for component in registry.iter() {
            looks.extend((0..10).map(|_| (component, dice.of_type(component.ty, 0))));
        }

        let folder = std::env::temp_dir().join("rust_engine_inspector_look");
        std::fs::create_dir_all(&folder).expect("a folder");
        let mut asset_browser = AssetBrowserPanel::new(folder, None);
        let mut text = TextRenderer::new(gpu.device.clone(), [1024, 1024]);
        let mut ctx = Context::new();
        let mut time = 0.0;
        for (component, value) in looks {
            let mut world = World::new();
            let mut parts = registry.build([(&component.ty.key, &value)]);
            parts.add(Name::new("e")).add(EntityGuid::new());
            let entity = world.spawn(parts.build());
            let before = registry.read(&world, entity);
            assert_eq!(before.len(), 1);
            let mut panel = InspectorPanel::new();
            let mut selection = Selection::new();
            selection.select(entity);
            // A panel that is high enough for all of it.
            let screen_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 4000.0));
            for _ in 0..3 {
                time += 1.0 / 60.0;
                ctx.begin_frame(RawInput {
                    screen_rect,
                    pixels_per_point: 1.0,
                    time,
                    predicted_dt: 1.0 / 60.0,
                    modifiers: Modifiers::empty(),
                    events: vec![],
                });
                ctx.run_root(&mut text, screen_rect, |ui| {
                    let ctx = InspectorPanelCtx {
                        panel: &mut panel,
                        world: &mut world,
                        registry: &registry,
                        selection: &selection,
                        play_mode: PlayMode::Edit,
                        asset_browser: &mut asset_browser,
                        icons: &Default::default(),
                        graph_editors: &Default::default(),
                        world_object: None,
                        physics_inactive: false,
                        scripting_inactive: false,
                        claw_inactive: false,
                        scene: SceneSettings {
                            name: "s",
                            file: "",
                            gravity_z: -9.81,
                            collision: CookedCollision::Missing,
                        },
                    };
                    inspector_panel(ui, screen_rect, ctx);
                });
                ctx.end_frame();
                assert_eq!(registry.read(&world, entity), before);
                // Else the hierarchy is worked out anew in each frame.
                assert!(world.get::<&TransformDirty>(entity).is_err(), "{value:?}");
            }
            assert!(!panel.edited_scene, "{value:?}");
        }
    }

    /// An entity with the component of `text`, whose key is `key`.
    fn spawn(registry: &ComponentRegistry, key: &str, text: &str) -> (World, Entity) {
        let component = registry.get(key).expect("known");
        let value = component
            .ty
            .read(&Node::parse(text).expect("a text"), "type");
        let mut world = World::new();
        let entity = world.spawn(registry.build([(&component.ty.key, &value)]).build());
        (world, entity)
    }

    #[test]
    fn a_choice_of_one_material_keeps_the_others() {
        let registry = ComponentRegistry::engine();
        let texts = |all: [&str; 3]| all.map(String::from).to_vec();
        let own = texts(["own0", "own1", "own2"]);
        // The second one is of a later version. The mesh's own one is shown for it.
        let text = r#"(mesh_path: "m", material_paths: ["", New("a")])"#;
        for (place, expected) in [
            (0, r#"["new", New("a"), "own2"]"#),
            (1, r#"["own0", "new", "own2"]"#),
        ] {
            let (world, entity) = spawn(&registry, "MeshRenderer", text);
            world
                .get::<&mut MeshRenderer>(entity)
                .expect("there")
                .model_materials = Some(std::sync::Arc::new(ModelMaterials {
                mesh_path: "m".into(),
                material_paths: own.clone(),
            }));
            let mut slots = own.clone();
            slots[place] = "new".into();
            choose_materials(&registry, &world, entity, slots, &own);
            registry.settle(&world, entity);
            let text = format!("(material_paths: {expected})");
            let (other, one) = spawn(&registry, "MeshRenderer", &text);
            let paths = |world, entity| {
                let value = registry.read(world, entity).remove(0).1;
                value.field("material_paths").cloned()
            };
            assert_eq!(paths(&world, entity), paths(&other, one));
        }
    }

    /// A list can be longer than the mesh has parts.
    #[test]
    fn a_choice_of_a_material_does_not_shorten_the_list() {
        let registry = ComponentRegistry::engine();
        let text = r#"(material_paths: ["", New("a")])"#;
        let (world, entity) = spawn(&registry, "MeshRenderer", text);
        let slots = vec!["new".to_string()];
        choose_materials(&registry, &world, entity, slots, &["own".to_string()]);
        registry.settle(&world, entity);
        let value = registry.read(&world, entity).remove(0).1;
        let paths = vec![Value::Text("new".into()), Value::Raw(r#"New("a")"#.into())];
        assert_eq!(value.field("material_paths"), Some(&Value::List(paths)));
    }

    #[test]
    fn an_edit_of_a_sky_leaves_its_other_odd_values() {
        let mut sky = Sky {
            hour: 99.0,
            haze: -5.0,
            ..Sky::default()
        };
        let shown = checked_sky(&sky);
        let mut edited = shown;
        edited.fog = 1.0;
        store_sky(&mut sky, &shown, &edited);
        assert_eq!((sky.hour, sky.haze, sky.fog), (99.0, -5.0, 1.0));
    }

    /// Else they would belong to the variables and modules of the new one.
    #[test]
    fn another_graph_or_preset_takes_the_unknown_parts_of_the_old_one_along() {
        let registry = ComponentRegistry::engine();
        let text = r#"(graph: "a.graph", later: 1, values: {
            "a": (type: "Int", value: 1), "b": (type: "Colour", value: "red")})"#;
        let (mut world, entity) = spawn(&registry, "GraphRunner", text);
        set_graph(&registry, &mut world, entity, "b.graph".into());
        let (other, one) = spawn(&registry, "GraphRunner", r#"(graph: "b.graph", later: 1)"#);
        assert_eq!(registry.read(&world, entity), registry.read(&other, one));

        let text = r#"(capacity: 99999999999, texture_path: "t", later: 1,
            render_mode: Ribbon, update_modules: [{"module": "Vortex"}])"#;
        let (mut world, entity) = spawn(&registry, "ParticleEffect", text);
        edit_value(
            &registry,
            &mut world,
            entity,
            "ParticleEffect",
            |_, effect| {
                apply_preset(effect, &ParticleEffect::fire());
            },
        );
        let effect = registry.read(&world, entity).remove(0).1;
        let unknown = |text: &str| Some(Value::Raw(text.into()));
        assert_eq!(effect.field("capacity").cloned(), unknown("99999999999"));
        assert_eq!(effect.field("later").cloned(), unknown("1"));
        let fire = ParticleEffect::fire().to_value();
        for key in ["update_modules", "render_mode", "emission_rate"] {
            assert!(fire.field(key).is_some());
            assert_eq!(effect.field(key), fire.field(key), "{key}");
        }
        let texture = effect.field("texture_path").and_then(Value::as_text);
        assert_eq!(texture, Some("t"));
    }
}
