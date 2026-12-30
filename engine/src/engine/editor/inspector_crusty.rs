//! Inspector panel rendered with crusty-gui.
//!
//! The rows of a component come from its description, see `rows`; what is special
//! about some of them is in `component_looks`. The panel writes nothing that a file has:
//! its edits are commands in [`InspectorPanel::edits`], which the host does and can undo.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crusty_gui::context::Ui;
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::Elide;
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    show_tooltip_for, Button, Checkbox, CollapsingHeader, ComboBox, DragValue, Label, Popup,
    ScrollArea, SelectableValue, Slider, TextEdit,
};
use hecs::Entity;
use schema::{Field, Kind, Schema, Step, Type, Value};
use uuid::Uuid;

use super::asset_browser::AssetBrowserPanel;
use super::commands::ChangeCommand;
use super::component_looks::{has_no_effect, look_of, notes, other_names, Note, PRESETS};
use super::edits::Targets;
use super::graph_editor::GraphEditorState;
use super::inspector_panel::{InspectorPanel, InspectorRequest};
use super::object_values::ObjectPick;
use super::object_values_crusty::{object_value_rows, SceneObjects};
use super::pick_list::{Pick, PickField, PickList, Picked, Picture};
use super::picture::{PictureChange, Playback};
use super::row_layout::{draw_label, label_of, FIELD_H, LABEL_W};
use super::rows::{field_label, is_hidden, unknown, Colors, Edit, Request, Rows};
use super::theme::Palette;
use super::Selection;
use crate::engine::animation::{AnimationPlayer, PlaybackState, SkeletonInstance};
use crate::engine::assets::model_loader::BoneData;
use crate::engine::ecs::resources::PlayMode;
use crate::engine::ecs::{
    ComponentRegistry, KeptData, MeshRenderer, Name, ParticleEffect, SceneView, Transform,
};
use crate::engine::physics::Collider;
use game_shared::components::CharacterMovement;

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
    pub scene: SceneView<'a>,
    pub registry: &'a ComponentRegistry,
    pub selection: &'a Selection,
    pub play_mode: PlayMode,
    pub asset_browser: &'a mut AssetBrowserPanel,
    /// GPU-uploaded icon set (same map as the hierarchy panel); the color
    /// pickers use the `color-picker` stem for the eyedropper button.
    pub icons: &'a HashMap<String, TextureId>,
    /// The open graphs, by path: they can have variables their files do not.
    pub graph_editors: &'a HashMap<String, GraphEditorState>,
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
    pub settings: SceneSettings<'a>,
}

/// Draw the inspector into the dock tab's content rect (physical pixels).
pub fn inspector_panel(ui: &mut Ui, tab_rect: Rect, mut ctx: InspectorPanelCtx) {
    let selected = ctx.scene.ids_of(ctx.selection.all());
    ctx.panel.show_objects(selected);
    draw_panel(ui, tab_rect, &mut ctx);
    ctx.panel.edits.after_drawing(ui);
}

fn draw_panel(ui: &mut Ui, tab_rect: Rect, ctx: &mut InspectorPanelCtx) {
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
                scene,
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
                settings,
            } = ctx;
            panel.physics_inactive = *physics_inactive;
            panel.scripting_inactive = *scripting_inactive;
            panel.claw_inactive = *claw_inactive;
            let read_only = *play_mode != PlayMode::Edit;

            render_header(ui, read_only);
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
                    render_scene_settings(ui, *scene, settings, read_only)
                });
                if request.is_some() {
                    panel.request = request;
                }
                return;
            };

            render_filter(ui, panel);
            ui.separator();

            let avail_h = ui.available_size().y;
            ScrollArea::new(avail_h)
                .auto_shrink(false)
                .inset(2.0)
                .spacing(4.0)
                .show(ui, |ui| {
                    ui.add_space(6.0);
                    render_entity_info(ui, *scene, selection.all());
                    ui.separator();
                    if read_only {
                        let dim = ui.style().palette.text_secondary;
                        Label::new("Properties are locked during play mode")
                            .color(dim)
                            .show(ui);
                        movement_status(ui, *scene, entity);
                        return;
                    }
                    // Each object of a scene has one: `SceneDocument::sync`.
                    let ids = scene.ids_of(selection.all());
                    if ids.len() != selection.count() {
                        return;
                    }
                    let shown = Shown {
                        scene: *scene,
                        icons,
                        graph_editors,
                        entity,
                        ids: &ids,
                        targets: Targets {
                            scene: *scene,
                            registry,
                            entities: selection.all(),
                        },
                    };
                    render_components(ui, panel, &shown, asset_browser);
                    ui.separator();
                    render_add_component(ui, panel, &shown);
                });
        },
    );
}

fn render_header(ui: &mut Ui, read_only: bool) {
    let style = ui.style();
    let dim = style.palette.text_secondary;
    if read_only {
        Label::new("(Playing)")
            .size(style.fonts.small)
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
    scene: SceneView<'_>,
    settings: &SceneSettings,
    read_only: bool,
) -> Option<InspectorRequest> {
    let mut request = None;
    let name = match settings.name {
        "" => "Untitled Scene",
        name => name,
    };
    let dim = ui.style().palette.text_secondary;
    let status = Palette::invariant_status();
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        ui.vertical(|ui| {
            title_row(ui, name, "Scene");
            ui.separator();
            ui.add_space(6.0);

            property_row(ui, "File", |ui| match settings.file {
                "" => row_text(ui, "Not saved yet", Some(dim)),
                file => row_path(ui, file),
            });

            let camera = crate::engine::camera::active_camera(scene.world()).map(|entity| {
                let name = scene.get::<&Name>(entity).ok().map(|n| n.0.clone());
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
                let gravity = format!("{:.2} m/s\u{b2}", settings.gravity_z);
                row_text(ui, &gravity, None);
                let tip = "The same in every scene. Opens Project Settings \u{25b8} Physics.";
                if button_with_tip(ui, "Change\u{2026}", tip) {
                    request = Some(InspectorRequest::OpenPhysicsSettings);
                }
            });

            property_row(ui, "Collision", |ui| {
                let (text, color) = match settings.collision {
                    CookedCollision::Current => ("Cooked", status.success),
                    CookedCollision::Missing => ("Needs cooking", status.warning),
                    CookedCollision::Unsaved => ("Cooked when you save", dim),
                    CookedCollision::Cooking => ("Cooking…", dim),
                };
                row_text(ui, text, Some(color));
                let tip = "Build the game's collision from this scene's meshes. \
                           Saving the scene does it too.";
                if settings.collision == CookedCollision::Missing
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

fn render_entity_info(ui: &mut Ui, scene: SceneView<'_>, entities: &[Entity]) {
    if let [entity] = entities {
        let note = format!("ID: {}", entity.id());
        return title_row(ui, &scene.name_of(*entity), &note);
    }
    title_row(ui, &format!("{} Entities", entities.len()), "");
    // More than there is room for.
    let names = entities.iter().take(30).map(|it| scene.name_of(*it));
    let names = names.collect::<Vec<_>>().join(", ");
    let style = ui.style();
    let (font, room) = (style.fonts.small, ui.available_size().x - 6.0);
    let shown = ui.painter().elide(&names, font, room, Elide::End);
    let line = Label::new(shown).size(font);
    line.color(style.palette.text_secondary).show(ui);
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
    let top = ui.cursor().y;
    let r = ui.horizontal(|ui| {
        let start = ui.cursor();
        draw_label(
            ui,
            Rect::from_min_size(start, Vec2::ZERO),
            label,
            "",
            LABEL_W,
        );
        ui.set_cursor(Pos2::new(start.x + LABEL_W, start.y));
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

// ── Components ───────────────────────────────────────────────────────────

/// The objects that the panel shows, and all that their rows need.
struct Shown<'a> {
    scene: SceneView<'a>,
    icons: &'a HashMap<String, TextureId>,
    graph_editors: &'a HashMap<String, GraphEditorState>,
    /// The first of them, whose values the rows show.
    entity: Entity,
    ids: &'a [Uuid],
    targets: Targets<'a>,
}

impl Shown<'_> {
    fn is_one(&self) -> bool {
        self.ids.len() == 1
    }

    /// Whether some of them have it, and whether all do.
    fn have(&self, has: impl Fn(Entity) -> bool) -> (bool, bool) {
        let count = self.targets.entities.iter().filter(|it| has(**it)).count();
        (count > 0, count == self.ids.len())
    }
}

/// The colour of a section is that of the assets it goes with.
fn accent_of(group: &str) -> Color {
    super::theme::asset_deep_color(match group {
        "Object" => "geometry",
        "Rendering" => "materials",
        "Effects" => "vfx",
        group => return super::theme::asset_deep_color(&group.to_lowercase()),
    })
}

fn render_components(
    ui: &mut Ui,
    panel: &mut InspectorPanel,
    shown: &Shown<'_>,
    assets: &mut AssetBrowserPanel,
) {
    let (scene, entity) = (shown.scene, shown.entity);
    if panel.matches_filter("Name") && shown.is_one() {
        edit_name(ui, panel, shown);
    }
    // Those that only some of them have.
    let mut left_out = 0;
    for component in shown.targets.registry.iter() {
        let (some, all) = shown.have(|entity| component.is_in(scene.world(), entity));
        left_out += usize::from(some && !all);
        if !all {
            continue;
        }
        let entities = shown.targets.entities.iter();
        let values = entities.filter_map(|it| component.read(scene.world(), *it));
        let values: Vec<Value> = values.collect();
        let has_effect = |key: &str, field: &Field| {
            let mut values = values.iter();
            values.any(|value| !has_no_effect(key, &field.key, value, scene))
        };
        let (ty, key) = (component.ty, &component.ty.key);
        let title = label_of(key);
        // The rows that are asked for, or all if that is the component.
        let names = [&*title, &**key, &*ty.group, other_names(key)];
        let all = names.iter().any(|name| panel.matches_filter(name));
        let mut fields: Vec<&Field> = ty
            .fields()
            .iter()
            .filter(|field| !is_hidden(field) && has_effect(key, field))
            .filter(|field| {
                let names = [&field_label(field), &*field.key, &*field.group];
                all || names.iter().any(|name| panel.matches_filter(name))
            })
            .collect();
        if !all && fields.is_empty() {
            continue;
        }
        in_groups(&mut fields);
        // Each object has a place.
        let removable = !component.is::<Transform>();
        let remove = component_section(ui, &title, accent_of(&ty.group), removable, |ui| {
            for note in notes_of_all(key, panel, shown) {
                let (text, color) = match note {
                    Note::Dim(text) => (text, ui.style().palette.text_secondary),
                    Note::Warning(text) => (text, Palette::invariant_status().warning),
                };
                Label::new(text).color(color).show(ui);
            }
            if component.is::<ParticleEffect>() && all {
                preset_row(ui, panel, shown);
            }
            component_rows(ui, panel, shown, assets, key, &fields, &values);
            if all {
                unknown_fields(ui, ty, &values);
            }
            if component.is::<Collider>() && all {
                let is_drawn = |entity: Entity| {
                    let collider = scene.get::<&Collider>(entity);
                    collider.is_ok_and(|collider| collider.debug_draw_visible)
                };
                let (some, all) = shown.have(is_drawn);
                let mut now = all;
                let clicked = property_row(ui, "Debug Draw", |ui| {
                    let mixed = some && !all;
                    Checkbox::new(&mut now, "").mixed(mixed).show(ui).clicked
                });
                if clicked {
                    for &entity in shown.targets.entities {
                        let change = PictureChange::ColliderLines(now);
                        panel.edits.change_picture(entity, change);
                    }
                }
            }
        });
        if remove {
            panel.edits.extend(shown.targets.remove(key));
        }
    }
    let kept = shown.targets.entities.iter();
    let kept = kept.map(|it| KeptData::components_of(scene.world(), *it));
    let kept: Vec<Value> = kept.collect();
    let mut seen = HashSet::new();
    for (key, value) in kept.iter().filter_map(Value::fields).flatten() {
        if !seen.insert(key) {
            continue;
        }
        if kept.iter().all(|kept| kept.field(key).is_some()) {
            let is_same = kept.iter().all(|kept| kept.field(key) == Some(value));
            kept_component(ui, panel, shown, key, is_same.then_some(value));
        } else {
            left_out += 1;
        }
    }
    if left_out > 0 {
        let text = match left_out {
            1 => "1 more component that only some of them have".to_string(),
            count => format!("{count} more components that only some of them have"),
        };
        let dim = ui.style().palette.text_secondary;
        Label::new(text).color(dim).show(ui);
    }
    if !shown.is_one() {
        return;
    }
    let animated = panel.matches_filter("Animation");
    if animated || panel.matches_filter("Skeleton") || panel.matches_filter("Bones") {
        show_skeleton(ui, panel, scene, entity);
    }
    if animated || panel.matches_filter("Animation Player") || panel.matches_filter("Clip") {
        show_animation_player(ui, panel, scene, entity);
    }
}

/// What there is to say about the component `key` of any of them.
fn notes_of_all(key: &str, panel: &InspectorPanel, shown: &Shown<'_>) -> Vec<Note> {
    let mut all = Vec::new();
    for &entity in shown.targets.entities {
        for note in notes(key, panel, shown.scene, entity) {
            if !all.contains(&note) {
                all.push(note);
            }
        }
    }
    all
}

/// A component of the file that this build cannot make. It stays as it is, or goes.
/// `value`: what it is, if it is the same in all.
fn kept_component(
    ui: &mut Ui,
    panel: &mut InspectorPanel,
    shown: &Shown<'_>,
    key: &str,
    value: Option<&Value>,
) {
    let title = label_of(key);
    if !panel.matches_filter(&title) && !panel.matches_filter(key) {
        return;
    }
    let why = match shown.targets.registry.get(key) {
        Some(_) => "This build cannot read it",
        None => "This build does not know it",
    };
    let remove = component_section(ui, &title, accent_of("Object"), true, |ui| {
        let status = Palette::invariant_status();
        Label::new(why).color(status.warning).show(ui);
        let dim = ui.style().palette.text_secondary;
        let stays = "It does nothing, and stays in the file of the scene as it is";
        Label::new(stays).color(dim).show(ui);
        if let Some(Value::Raw(text)) = value {
            property_row(ui, "In the file", |ui| row_path(ui, text));
        }
    });
    if remove {
        panel.edits.extend(shown.targets.remove(key));
    }
}

/// Each group in one piece, where its first field is. Files have the fields in the order
/// of the struct, which stays.
fn in_groups(fields: &mut [&Field]) {
    let mut groups: Vec<&str> = Vec::new();
    for field in fields.iter() {
        if !groups.contains(&&*field.group) {
            groups.push(&field.group);
        }
    }
    fields.sort_by_key(|field| groups.iter().position(|group| *group == field.group));
}

/// The fields in any of the `values` that this build does not know. The files keep them.
fn unknown_fields(ui: &mut Ui, ty: &Type, values: &[Value]) {
    let is_known = |key: &str| ty.fields().iter().any(|field| field.is_called(key));
    let mut seen = HashSet::new();
    let fields = values.iter().filter_map(Value::fields).flatten();
    for (key, value) in fields.filter(|(key, _)| !is_known(key)) {
        if !seen.insert(key) {
            continue;
        }
        let is_same = values.iter().all(|other| other.field(key) == Some(value));
        property_row(ui, &label_of(key), |ui| {
            let room = Rect::from_min_size(ui.cursor(), Vec2::new(ui.available_size().x, FIELD_H));
            let text = match value {
                Value::Raw(text) if is_same => text,
                _ => "",
            };
            unknown(ui, room, text);
        });
    }
}

/// The rows of `fields`, which are of the component `key` with these `values`, one of each
/// object.
fn component_rows(
    ui: &mut Ui,
    panel: &mut InspectorPanel,
    shown: &Shown<'_>,
    assets: &mut AssetBrowserPanel,
    key: &schema::Name,
    fields: &[&Field],
    values: &[Value],
) {
    let Some((value, others)) = values.split_first() else {
        return;
    };
    let objects = SceneObjects {
        scene: shown.scene,
        registry: shown.targets.registry,
        icons: shown.icons,
    };
    if &**key == "GraphRunner" {
        let graph = value.field("graph").and_then(Value::as_text);
        let graph = graph.unwrap_or_default();
        panel.variables.refresh(graph, shown.graph_editors);
    }
    let pick = panel.object_pick.as_ref();
    let waits = pick.filter(|pick| pick.component == *key);
    let waits = waits.map(|pick| pick.path.clone());
    let colors = Colors {
        swatches: &mut panel.crusty_swatches,
        eye: &mut panel.crusty_eyedropper,
        icon: shown.icons.get("eyedropper").copied(),
    };
    let id = Id::new("inspector").with(panel.epoch);
    let id = id.with(shown.ids[0]).with(&**key);
    let mut rows = Rows::new(id, shown.icons, assets, colors, &objects);
    rows.eyedropper_at = waits;
    rows.others = Cow::Borrowed(others);
    let mut requests = Vec::new();
    // Those of the fields that took what somebody typed.
    let mut typed = 0;
    // Not one of another panel.
    ui.ctx_mut().memory.took_typed = false;
    let mut group = "";
    for field in fields {
        if field.group != group {
            group = &field.group;
            group_label(ui, group);
        }
        let now = value.field(&field.key);
        let before = requests.len();
        match (&**key, &*field.key) {
            ("MeshRenderer", "material_paths") => {
                let entities = shown.targets.entities.iter().zip(values);
                let all = entities.map(|(entity, value)| {
                    let mesh = shown.scene.get::<&MeshRenderer>(*entity).ok();
                    let own = mesh.as_ref().and_then(|it| it.own_materials());
                    Materials {
                        list: value.field(&field.key),
                        own: own.unwrap_or_default().to_vec(),
                    }
                });
                let all: Vec<_> = all.collect();
                requests.extend(material_rows(ui, &mut rows, field, &all));
                rows.others = Cow::Borrowed(others);
            }
            ("GraphRunner", "values") => {
                let graph = value.field("graph");
                if others.iter().any(|other| other.field("graph") != graph) {
                    let text = "They have several graphs, each with its own values";
                    let dim = ui.style().palette.text_secondary;
                    Label::new(text).color(dim).show(ui);
                    continue;
                }
                let all: Vec<_> = values.iter().map(|it| it.field(&field.key)).collect();
                let variables = &panel.variables.list;
                requests.extend(object_value_rows(ui, &mut rows, variables, field, &all));
                rows.others = Cow::Borrowed(others);
            }
            _ => {
                rows.field(ui, &field_label(field), field, now);
                requests.extend(rows.take());
            }
        }
        // They were first: the pointer went down elsewhere after that.
        if std::mem::take(&mut ui.ctx_mut().memory.took_typed) {
            let new = requests.len() - before;
            requests[typed..].rotate_right(new);
            typed += new;
        }
    }
    let is_drawn = rows.waits_for_object;
    drop(rows);
    if let Some(pick) = panel.object_pick.as_mut().filter(|_| is_drawn) {
        pick.is_drawn = true;
    }
    for (at, request) in requests.into_iter().enumerate() {
        match request {
            Request::Edit(edit) => {
                let each = std::iter::once(edit.after).chain(edit.others);
                let command = shown.targets.set_each(key, edit.path, each.collect());
                let command = command.map(|it| if at < typed { it.at_once() } else { it });
                panel.edits.extend(command);
                // It may have been for something that is gone or moved now.
                panel.object_pick = None;
            }
            Request::SetObject(path, object) => {
                let pick = ObjectPick::new(shown.ids.to_vec(), key.clone(), path);
                panel.set_object(shown.targets.registry, shown.scene, &pick, object);
            }
            Request::StartEyedropper(path) => {
                let pick = ObjectPick::new(shown.ids.to_vec(), key.clone(), path);
                panel.object_pick = Some(pick);
            }
            Request::StopEyedropper => panel.object_pick = None,
        }
    }
}

fn edit_name(ui: &mut Ui, panel: &mut InspectorPanel, shown: &Shown<'_>) {
    let Ok(name) = shown.scene.get::<&Name>(shown.entity) else {
        return;
    };
    component_section(ui, "Name", accent_of("Object"), false, |ui| {
        property_row(ui, "Name:", |ui| {
            let fill = ui.style().palette.input;
            let width = (ui.available_size().x - 8.0).clamp(60.0, 280.0);
            let mut now = name.0.clone();
            let id = Id::new("inspector name").with(panel.epoch);
            let id = id.with(shown.ids[0]);
            let edit = TextEdit::new(&mut now).id(id);
            let edit = edit.width(width).height(FIELD_H);
            edit.fill(fill).show_full(ui);
            if now != name.0 {
                panel.edits.push(ChangeCommand::rename(shown.ids[0], now));
            }
        });
    });
}

/// The materials of one object: those that it names, and those of its mesh.
struct Materials<'a> {
    list: Option<&'a Value>,
    own: Vec<String>,
}

impl Materials<'_> {
    fn list(&self) -> &[Value] {
        match self.list {
            Some(Value::List(list)) => list,
            _ => &[],
        }
    }

    fn count(&self) -> usize {
        self.list().len().max(self.own.len()).max(1)
    }

    fn shown(&self, place: usize) -> &str {
        material_of(self.list(), &self.own, place)
    }

    fn is_own(&self, place: usize) -> bool {
        self.shown(place) == self.own.get(place).map_or("", |path| path)
    }

    /// The list with `new` at `place`. `None`: the one of the mesh.
    fn with(&self, place: usize, new: Option<Value>) -> Value {
        let own = || self.own.get(place).cloned().unwrap_or_default();
        let new = new.unwrap_or_else(|| Value::Text(own()));
        let slots = choose_material(self.list(), &self.own, place, new, self.count());
        Value::List(slots)
    }
}

/// What a slot of the materials shows: while the object names none, that of the mesh.
fn material_of<'a>(list: &'a [Value], own: &'a [String], place: usize) -> &'a str {
    let text = |place: usize| list.get(place).and_then(Value::as_text).unwrap_or("");
    match (0..list.len()).all(|place| text(place).is_empty()) {
        true => own.get(place).map_or("", |path| path),
        false => text(place),
    }
}

/// The list with `new` at `place`. The others are stored as they are shown, in `count`
/// slots at least.
fn choose_material(
    list: &[Value],
    own: &[String],
    place: usize,
    new: Value,
    count: usize,
) -> Vec<Value> {
    // There can be more than the mesh has parts.
    let slots = (0..count.max(list.len())).map(|other| match list.get(other) {
        _ if other == place => new.clone(),
        // One that this build does not know stays as it is.
        Some(unknown @ Value::Raw(_)) => unknown.clone(),
        _ => Value::Text(material_of(list, own, other).into()),
    });
    let slots: Vec<_> = slots.collect();
    let own = |place: usize| own.get(place).map_or("", |path| path);
    let mut all = slots.iter().enumerate();
    match all.all(|(place, slot)| slot.as_text() == Some(own(place))) {
        true => Vec::new(),
        false => slots,
    }
}

/// A slot for each submesh that all of them have. They are only stored once one is chosen.
fn material_rows(
    ui: &mut Ui,
    rows: &mut Rows<'_>,
    field: &Field,
    all: &[Materials<'_>],
) -> Option<Request> {
    let (first, others) = all.split_first()?;
    let count = all.iter().map(Materials::count).min()?;
    let mut request = None;
    rows.only_set = true;
    for place in 0..count {
        let label = match count {
            1 => "Material".to_string(),
            _ => format!("Material {place}"),
        };
        let key = schema::Name::from(format!("material {place}"));
        let shown = |it: &Materials<'_>| Value::Text(it.shown(place).into());
        let slot = Field {
            help: field.help.clone(),
            ..Field::new(key.clone(), Kind::Asset("material".into()), shown(first))
        };
        let alone = |it: &Materials<'_>| Value::Struct(vec![(key.clone(), shown(it))]);
        rows.others = Cow::Owned(others.iter().map(alone).collect());
        let is_set = !all.iter().all(|it| it.is_own(place));
        rows.field(ui, &label, &slot, is_set.then(|| shown(first)).as_ref());
        for asked in rows.take() {
            if let Request::Edit(edit) = asked {
                let new = others.iter().zip(edit.others);
                let new = new.map(|(it, new)| Some(it.with(place, new)));
                request = Some(Request::Edit(Edit {
                    path: vec![Step::Field(field.key.clone())],
                    before: first.list.cloned(),
                    after: Some(first.with(place, edit.after)),
                    others: new.collect(),
                }));
            }
        }
    }
    rows.only_set = false;
    request
}

/// What the effect looks like to begin with.
fn preset_row(ui: &mut Ui, panel: &mut InspectorPanel, shown: &Shown<'_>) {
    let key = &ParticleEffect::describe().key;
    property_row(ui, "Preset", |ui| {
        let list = ComboBox::new("preset").selected_text("Select preset...");
        list.width(140.0).height(FIELD_H).show_ui(ui, |ui| {
            for (label, preset) in PRESETS {
                let mut picked = false;
                if SelectableValue::new(&mut picked, true, label)
                    .show(ui)
                    .clicked
                {
                    let what = format!("Apply {label} to {}", shown.targets.names());
                    let edit = shown.targets.set_all(key, look_of(&preset()), what);
                    panel.edits.push(edit);
                }
            }
        });
    });
}

/// Small dim group caption inside a section (Speeds / Boom / ...).
fn group_label(ui: &mut Ui, text: &str) {
    if text.is_empty() {
        return;
    }
    let style = ui.style();
    Label::new(text)
        .size(style.fonts.small)
        .color(style.palette.text_secondary)
        .show(ui);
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

/// Read-only runtime line for a `CharacterMovement` entity, drawn in play
/// mode (the sections themselves are locked then).
fn movement_status(ui: &mut Ui, scene: SceneView<'_>, entity: Entity) {
    let Ok(cm) = scene.get::<&CharacterMovement>(entity) else {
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

fn show_skeleton(ui: &mut Ui, panel: &mut InspectorPanel, scene: SceneView<'_>, entity: Entity) {
    if let Ok(skeleton) = scene.get::<&SkeletonInstance>(entity) {
        component_section(ui, "Skeleton", accent_of("Animation"), false, |ui| {
            property_row(ui, "Bones", |ui| {
                Label::new(format!("{}", skeleton.bones.len())).show(ui);
            });
            let mut now = skeleton.debug_draw_visible;
            Checkbox::new(&mut now, "Debug Draw").show(ui);
            if now != skeleton.debug_draw_visible {
                let change = PictureChange::SkeletonLines(now);
                panel.edits.change_picture(entity, change);
            }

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

/// It plays while the editor runs, and no file has it.
fn show_animation_player(
    ui: &mut Ui,
    panel: &mut InspectorPanel,
    scene: SceneView<'_>,
    entity: Entity,
) {
    if let Ok(player) = scene.get::<&AnimationPlayer>(entity) {
        let shown = Playback::of(&player);
        let mut now = shown;
        component_section(
            ui,
            "Animation Player",
            accent_of("Animation"),
            false,
            |ui| {
                property_row(ui, "Clip", |ui| {
                    Label::new(player.clip.name.clone()).show(ui);
                });
                property_row(ui, "Duration", |ui| {
                    Label::new(format!("{:.2}s", player.clip.duration_seconds)).show(ui);
                });

                ui.horizontal(|ui| {
                    let is_playing = now.state == PlaybackState::Playing;
                    // One name for the button's two labels.
                    ui.name_next("play");
                    if Button::new(if is_playing { "Stop" } else { "Play" })
                        .show(ui)
                        .clicked
                    {
                        now.state = match is_playing {
                            true => PlaybackState::Stopped,
                            false => PlaybackState::Playing,
                        };
                    }
                    ui.add_space(4.0);
                    if Button::new("Reset").show(ui).clicked {
                        now.time = 0.0;
                    }
                });

                let duration = player.clip.duration_seconds.max(0.001);
                drag_row(ui, "Time", &mut now.time, 0.01, 0.0..=duration, "s");
                let w = ui.available_size().x - 8.0;
                Slider::new(&mut now.time, 0.0..=duration)
                    .width(w.max(40.0))
                    .show(ui);

                drag_row(ui, "Speed", &mut now.speed, 0.01, 0.0..=10.0, "");
                Checkbox::new(&mut now.looping, "Loop").show(ui);
            },
        );
        if now != shown {
            let change = PictureChange::Playback(now);
            panel.edits.change_picture(entity, change);
        }
    }
}

// ── Add Component ────────────────────────────────────────────────────────

fn render_add_component(ui: &mut Ui, panel: &mut InspectorPanel, shown: &Shown<'_>) {
    let targets = &shown.targets;
    let has_alone = |key: &str, without: &str| {
        let mut all = targets.entities.iter();
        all.any(|&it| targets.has(it, key) && !targets.has(it, without))
    };
    let color = Palette::invariant_status().warning;
    if has_alone("RigidBody", "Collider") {
        let text = "Warning: RigidBody without Collider";
        Label::new(text).color(color).show(ui);
    }
    if has_alone("Collider", "RigidBody") {
        let text = "Warning: Collider without RigidBody";
        Label::new(text).color(color).show(ui);
    }
    ui.add_space(8.0);

    let id = Id::new("add component").with(panel.epoch);
    let rect = ui.allocate(Vec2::new(150.0, FIELD_H));
    let field = PickField {
        id,
        rect,
        name: "add component",
        script_value: "",
        shown: "Add Component...",
        color: ui.style().palette.text,
        icon: None,
        note: None,
        waits: false,
    };
    let clicked = field.show(ui);
    if !Popup::is_open(ui, id) {
        return;
    }
    // Nothing else happens while the list is open.
    let memory = &mut ui.ctx_mut().memory;
    let earlier = memory.data_get_mut::<Rc<Vec<NewComponent>>>(id).cloned();
    let picks = match earlier.filter(|_| !clicked) {
        Some(picks) => picks,
        None => {
            let picks = Rc::new(new_components(shown));
            memory.data_insert(id, picks.clone());
            picks
        }
    };
    let list = PickList {
        id,
        anchor: rect,
        nothing: None,
        empty: "No component found",
        chip: None,
        mixed: false,
        rows: 16,
    };
    let picked = ui.named("add component", |ui| list.show(ui, &picks, None, |_, _| {}));
    if let Some(Picked::This(key)) = picked {
        panel.edits.extend(targets.add(&key).ok());
    }
}

type NewComponent = Pick<schema::Name>;

/// The components that one of the objects does not have, by group. Those that cannot be
/// added are the last.
fn new_components(shown: &Shown<'_>) -> Vec<NewComponent> {
    let targets = &shown.targets;
    let mut groups: Vec<&str> = Vec::new();
    let mut found = Vec::new();
    for component in targets.registry.iter() {
        let (key, group) = (&component.ty.key, &*component.ty.group);
        if shown.have(|entity| targets.has(entity, key)).1 {
            continue;
        }
        let place = groups.iter().position(|it| *it == group);
        let place = place.unwrap_or_else(|| {
            groups.push(group);
            groups.len() - 1
        });
        let blocked = targets.add(key).err();
        let name = label_of(key);
        let pick = Pick {
            key: key.clone(),
            note: None,
            picture: Picture::Icon(None),
            widget: name.to_string(),
            words: format!("{key}\n{group}\n{}", other_names(key)),
            group: match blocked {
                Some(_) => "Not possible here".into(),
                None => group.into(),
            },
            blocked,
            name: name.to_string(),
        };
        found.push(((blocked.is_some(), place), pick));
    }
    found.sort_by_key(|(place, _)| *place);
    found.into_iter().map(|(_, pick)| pick).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::{Camera, EntityGuid, ModelMaterials, SpotLight, TransformDirty};
    use crate::engine::editor::document::{Roots, SceneDocument};
    use crate::engine::editor::CommandHistory;
    use crate::engine::rendering::GpuContext;
    use crusty_gui::context::Context;
    use crusty_gui::input::{Event, Key, Modifiers, MouseButton, RawInput};
    use crusty_gui::text::TextRenderer;
    use crusty_gui::ui_tree::WidgetKind;
    use glam::Vec3;
    use hecs::World;
    use schema::sample::Dice;
    use schema::{Data, Node};

    /// The panel with a scene of one object, and the undo history behind it.
    struct Screen {
        ctx: Context,
        text: TextRenderer,
        time: f64,
        registry: ComponentRegistry,
        assets: AssetBrowserPanel,
        panel: InspectorPanel,
        world: World,
        roots: Roots,
        entity: Entity,
        /// They are selected with it.
        more: Vec<Entity>,
        history: CommandHistory,
        said: Vec<String>,
    }

    impl Screen {
        fn new() -> Option<Self> {
            let gpu = GpuContext::for_tests()?;
            let mut ctx = Context::new();
            ctx.record_ui_tree(true);
            Some(Self {
                ctx,
                text: TextRenderer::new(gpu.device.clone(), [1024, 1024]),
                time: 0.0,
                registry: ComponentRegistry::engine(),
                assets: AssetBrowserPanel::new("no such folder".into(), None),
                panel: InspectorPanel::new(),
                world: World::new(),
                roots: Roots::default(),
                entity: Entity::DANGLING,
                more: Vec::new(),
                history: CommandHistory::new(1000),
                said: Vec::new(),
            })
        }

        /// Another scene, whose object has this component.
        fn show(&mut self, key: &str, value: &Value) {
            let component = self.registry.get(key).expect("known");
            let mut parts = self.registry.build([(&component.ty.key, value)]);
            parts.add(Name::new("e")).add(EntityGuid::new());
            self.world = World::new();
            self.entity = self.world.spawn(parts.build());
            self.more.clear();
            self.roots = Roots::new(vec![self.entity]);
            self.history.clear();
            self.panel = InspectorPanel::new();
        }

        /// One more object in the scene, which is selected with the others.
        fn show_with(&mut self, name: &str, components: &[(&str, Value)]) -> Entity {
            let known = |key: &str| &self.registry.get(key).expect("known").ty.key;
            let components = components.iter().map(|(key, value)| (known(key), value));
            let mut parts = self.registry.build(components);
            parts.add(Name::new(name)).add(EntityGuid::new());
            let new = self.world.spawn(parts.build());
            self.more.push(new);
            let all = [self.entity].into_iter().chain(self.more.clone());
            self.roots = Roots::new(all.collect());
            new
        }

        fn show_text(&mut self, key: &str, text: &str) {
            let ty = self.registry.get(key).expect("known").ty;
            let value = ty.read(&Node::parse(text).expect("a text"), "type");
            self.show(key, &value);
        }

        /// One frame of the editor, as the app does it.
        fn frame(&mut self, events: Vec<Event>) {
            self.time += 1.0 / 60.0;
            // A panel that is high enough for all of it.
            let screen_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 4000.0));
            self.ctx.begin_frame(RawInput {
                screen_rect,
                pixels_per_point: 1.0,
                time: self.time,
                predicted_dt: 1.0 / 60.0,
                modifiers: Modifiers::empty(),
                events,
            });
            let mut selection = Selection::new();
            selection.select(self.entity);
            self.more.iter().for_each(|it| selection.add(*it));
            let ctx = InspectorPanelCtx {
                panel: &mut self.panel,
                scene: SceneView::new(&self.world),
                registry: &self.registry,
                selection: &selection,
                play_mode: PlayMode::Edit,
                asset_browser: &mut self.assets,
                icons: &Default::default(),
                graph_editors: &Default::default(),
                world_object: None,
                physics_inactive: false,
                scripting_inactive: false,
                claw_inactive: false,
                settings: SceneSettings {
                    name: "s",
                    file: "",
                    gravity_z: -9.81,
                    collision: CookedCollision::Missing,
                },
            };
            self.ctx.run_root(&mut self.text, screen_rect, |ui| {
                inspector_panel(ui, screen_rect, ctx);
            });
            self.ctx.end_frame();
            let mut doc = SceneDocument {
                world: &mut self.world,
                roots: &mut self.roots,
                registry: &self.registry,
            };
            let (edits, pictures) = self.panel.edits.take();
            for edit in edits {
                self.history.edit(edit, &mut doc).expect("it can be done");
            }
            for (entity, change) in pictures {
                change.make(&mut self.world, entity);
            }
            if !self.panel.edits.take_held() {
                self.history.finish();
            }
            let (registry, world) = (&self.registry, &self.world);
            self.panel.check_shown(registry, world, &selection, true);
            self.said.extend(self.history.take_ended());
        }

        fn at(&mut self, widget: &str) -> Pos2 {
            // A list that opens is in its place one frame later.
            self.frame(vec![]);
            self.frame(vec![]);
            let tree = self.ctx.ui_tree().expect("recorded");
            assert_eq!(tree.problems, [""; 0]);
            assert_eq!(tree.duplicates(), [""; 0]);
            let at = self.ctx.widget_point(widget);
            at.unwrap_or_else(|e| panic!("{widget}: {e:?}"))
        }

        fn press(&mut self, pos: Pos2, pressed: bool) {
            self.frame(vec![Event::PointerButton {
                pos,
                button: MouseButton::Primary,
                pressed,
                modifiers: Modifiers::empty(),
            }]);
        }

        fn click(&mut self, widget: &str) {
            let at = self.at(widget);
            self.frame(vec![Event::PointerMoved(at)]);
            self.press(at, true);
            self.press(at, false);
            self.frame(vec![]);
        }

        fn key(&mut self, key: Key) {
            let press = |pressed| Event::Key {
                key,
                pressed,
                repeat: false,
                modifiers: Modifiers::empty(),
            };
            self.frame(vec![press(true), press(false)]);
        }

        fn id(&self) -> Uuid {
            let id = self.world.get::<&EntityGuid>(self.entity);
            id.expect("each object has one").0
        }

        fn has(&self, widget: &str) -> bool {
            self.ctx.widget_point(widget).is_ok()
        }

        /// The component as a file has it.
        fn value(&self, key: &str) -> Option<Value> {
            let component = self.registry.get(key).expect("known");
            component.read(&self.world, self.entity)
        }

        fn text(&self) -> String {
            let text = |entity: &Entity| {
                let name = self.world.get::<&Name>(*entity).expect("named");
                let all = self.registry.read(&self.world, *entity);
                format!("{} {all:?}", name.0)
            };
            let all: Vec<_> = [&self.entity]
                .into_iter()
                .chain(&self.more)
                .map(text)
                .collect();
            all.join("\n")
        }

        fn step(&mut self, back: bool) {
            let mut doc = SceneDocument {
                world: &mut self.world,
                roots: &mut self.roots,
                registry: &self.registry,
            };
            let done = match back {
                true => self.history.undo(&mut doc),
                false => self.history.redo(&mut doc),
            };
            assert!(done.expect("it can be done").is_some());
        }

        fn said(&mut self) -> Vec<String> {
            std::mem::take(&mut self.said)
        }
    }

    /// To look at an object changes nothing, whatever a file has in it.
    #[test]
    fn a_look_at_an_object_is_no_edit() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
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
            let ty = screen.registry.get(key).expect("known").ty;
            looks.push((ty, ty.read(&node, "type")));
        }
        let mut dice = Dice::new(7);
        for component in screen.registry.iter() {
            looks.extend((0..10).map(|_| (component.ty, dice.of_type(component.ty, 0))));
        }
        for (ty, value) in looks {
            screen.show(&ty.key, &value);
            let before = screen.text();
            for _ in 0..3 {
                screen.frame(vec![]);
                assert_eq!(screen.text(), before);
                // Else the hierarchy is worked out anew in each frame.
                let dirty = screen.world.get::<&TransformDirty>(screen.entity);
                assert!(dirty.is_err(), "{value:?}");
            }
            assert!(!screen.history.is_dirty(), "{value:?}");
        }
    }

    impl Screen {
        /// Opens a number and types, without Enter.
        fn type_in(&mut self, field: &str, text: &str) {
            self.click(field);
            self.key(Key::End);
            for _ in 0..20 {
                self.key(Key::Backspace);
            }
            self.frame(vec![Event::Text(text.into())]);
        }

        fn x(&self) -> f32 {
            let transform = self.world.get::<&Transform>(self.entity);
            transform.expect("there").position.x
        }
    }

    /// Something else happens to the scene while a number is typed or a slider is held:
    /// neither goes into what is there by then.
    #[test]
    fn what_is_no_edit_yet_is_forgotten() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show("Transform", &Transform::default().to_value());
        screen.type_in("Transform/Position/x", "7");
        // Another tab, with a copy of the scene: the object has the same id.
        let id = screen.id();
        screen.show("Transform", &Transform::default().to_value());
        let _ = screen.world.insert_one(screen.entity, EntityGuid(id));
        screen.panel.forget_input();
        for _ in 0..3 {
            screen.frame(vec![]);
        }
        screen.click("filter");
        assert_eq!(screen.x(), 0.0);
        assert!(!screen.history.is_dirty() && !screen.history.can_undo());

        // An undo while the button is still down.
        screen.show("SpotLight", &SpotLight::default().to_value());
        let at = screen.at("Spot Light/Intensity/slider");
        let before = screen.text();
        screen.frame(vec![Event::PointerMoved(at)]);
        screen.press(at, true);
        screen.frame(vec![]);
        assert_ne!(screen.text(), before);
        screen.panel.forget_input();
        screen.step(true);
        for _ in 0..3 {
            screen.frame(vec![]);
        }
        screen.press(at, false);
        screen.frame(vec![]);
        assert_eq!(screen.text(), before);
        assert!(screen.history.can_redo());
    }

    /// The variable that it was for is not in the graph any more.
    #[test]
    fn the_eyedropper_goes_with_its_variable() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show_text("GraphRunner", "(graph: \"no such.graph\")");
        let id = screen.id();
        let path = vec![Step::Field("values".into()), Step::Key("door".into())];
        screen.frame(vec![]);
        screen.panel.object_pick = Some(ObjectPick::new(vec![id], "GraphRunner".into(), path));
        // The frame in which it was armed, and one that has no row for it.
        screen.frame(vec![]);
        screen.frame(vec![]);
        assert!(screen.panel.object_pick.is_none());

        // The row of a component is there until its section is closed.
        screen.show("Camera", &Camera::default().to_value());
        screen.registry.add::<Friend>();
        let id = screen.id();
        let friend = screen.registry.get("Friend").expect("known");
        let new = friend.ty.default_value();
        assert!(friend.insert(&mut screen.world, screen.entity, &new));
        screen.click("Friend/Who/pick");
        for _ in 0..3 {
            screen.frame(vec![]);
        }
        let pick = screen.panel.object_pick.as_ref();
        assert_eq!(pick.map(|it| &it.ids[..]), Some(&[id][..]));
        screen.click("Friend");
        for _ in 0..30 {
            screen.frame(vec![]);
        }
        assert!(screen.panel.object_pick.is_none());
    }

    #[derive(Debug, Default, schema::Schema)]
    struct Friend {
        #[schema(entity)]
        who: String,
    }

    /// A number that was typed is an edit of its own, whatever has the keyboard then.
    #[test]
    fn a_typed_number_and_a_drag_after_it_are_two_entries() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show("SpotLight", &SpotLight::default().to_value());
        let before = screen.text();
        screen.type_in("Spot Light/Intensity", "20");
        // The filter has the keyboard while the slider goes, or the slider comes first.
        for first in ["filter", "Spot Light/Intensity/slider"] {
            screen.click(first);
            let slider = screen.at("Spot Light/Intensity/slider");
            screen.frame(vec![Event::PointerMoved(slider)]);
            screen.press(slider, true);
            for step in 1..5 {
                let to = Pos2::new(slider.x + step as f32, slider.y);
                screen.frame(vec![Event::PointerMoved(to)]);
            }
            screen.press(slider, false);
            screen.frame(vec![]);
            let intensity = |screen: &Screen| {
                let light = screen.world.get::<&SpotLight>(screen.entity);
                light.expect("there").intensity
            };
            assert_ne!(intensity(&screen), 20.0);
            screen.step(true);
            // The click on the slider can be one, too.
            if first != "filter" && intensity(&screen) != 20.0 {
                screen.step(true);
            }
            assert_eq!(intensity(&screen), 20.0, "{first}");
            screen.step(true);
            assert_eq!(screen.text(), before);
            screen.type_in("Spot Light/Intensity", "20");
        }
    }

    /// Another window can select something else and come back, before the field was gone
    /// for long.
    #[test]
    fn a_number_that_is_typed_does_not_come_back_with_its_object() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show("Transform", &Transform::default().to_value());
        screen.type_in("Transform/Position/x", "7");
        let first = screen.entity;
        let mut parts = screen.registry.build([]);
        parts.add(Transform::default()).add(Name::new("other"));
        parts.add(EntityGuid::new());
        screen.entity = screen.world.spawn(parts.build());
        screen.frame(vec![]);
        screen.entity = first;
        screen.click("filter");
        assert_eq!(screen.x(), 0.0);
        assert!(!screen.history.can_undo());
    }

    /// Half a path would be another one when the scene comes back from its text.
    #[test]
    fn a_path_goes_in_as_a_whole() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show_text("ClawScript", "(script: \"a.claw\")");
        let script = |screen: &Screen| {
            let value = screen.value("ClawScript").expect("there");
            value
                .field("script")
                .and_then(Value::as_text)
                .map(String::from)
        };
        screen.type_in("Claw Script/Script", "scripts\\");
        assert_eq!(script(&screen).as_deref(), Some("a.claw"));
        screen.frame(vec![Event::Text(".".into())]);
        screen.frame(vec![Event::Text("/Door.claw".into())]);
        screen.click("filter");
        assert_eq!(script(&screen).as_deref(), Some("scripts/Door.claw"));
        assert_eq!(screen.said(), ["Set Script of e"]);
        // The section closes under the field.
        screen.type_in("Claw Script/Script", "b.claw");
        let header = screen.at("Claw Script");
        let press = |pressed| Event::PointerButton {
            pos: header,
            button: MouseButton::Primary,
            pressed,
            modifiers: Modifiers::empty(),
        };
        let moved = Event::PointerMoved(header);
        screen.frame(vec![moved, press(true), press(false)]);
        assert_eq!(script(&screen).as_deref(), Some("b.claw"));
        screen.frame(vec![]);
        screen.frame(vec![]);
        assert!(!screen.has("Claw Script/Script"));
        screen.click("Claw Script");
        screen.type_in("Claw Script/Script", "scripts/");
        screen.key(Key::Enter);
        assert_eq!(script(&screen).as_deref(), Some("scripts"));
    }

    /// People look for a group and for what it was called before, too.
    #[test]
    fn the_filter_knows_groups_and_other_names() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show("Sky", &crate::engine::ecs::Sky::default().to_value());
        screen.panel.search_filter = "fog".into();
        screen.frame(vec![]);
        assert!(screen.has("Sky/Density") && !screen.has("Sky/Hour"));
        let effect = ParticleEffect::default().to_value();
        screen.show("ParticleEffect", &effect);
        screen.panel.search_filter = "plankton".into();
        screen.frame(vec![]);
        assert!(screen.has("Particle Effect"));
    }

    /// Else an edit from outside the panel would never end while the filter has the
    /// keyboard.
    #[test]
    fn only_a_field_that_made_an_edit_holds_it_open() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show("Transform", &Transform::default().to_value());
        screen.click("filter");
        screen.frame(vec![Event::Text("n".into())]);
        assert!(screen.ctx.text_focused() && !screen.panel.edits.is_going_on());
        screen.click("Name/Name");
        screen.frame(vec![Event::Text("t".into())]);
        screen.frame(vec![]);
        assert!(screen.panel.edits.is_going_on());
        screen.click("filter");
        assert!(screen.ctx.text_focused() && !screen.panel.edits.is_going_on());
    }

    /// Whatever is done in the panel can be undone, one thing at a time.
    #[test]
    fn each_thing_that_somebody_does_is_one_entry() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show("Transform", &Transform::default().to_value());
        let mut texts = vec![screen.text()];

        // A drag of a number, over many frames.
        let from = screen.at("Transform/Position/x");
        screen.frame(vec![Event::PointerMoved(from)]);
        screen.press(from, true);
        for step in 1..20 {
            let to = Pos2::new(from.x + step as f32 * 3.0, from.y);
            screen.frame(vec![Event::PointerMoved(to)]);
        }
        assert_eq!(screen.said(), [""; 0], "not before it is over");
        screen.press(Pos2::new(from.x + 60.0, from.y), false);
        assert_eq!(screen.said(), ["Set Position of e"]);
        texts.push(screen.text());
        let dirty = screen.world.get::<&TransformDirty>(screen.entity).is_ok();
        assert!(dirty, "what is under it moves, too");

        // A name, letter by letter.
        screen.click("Name/Name");
        for letter in ["a", "b", "c"] {
            screen.frame(vec![Event::Text(letter.into())]);
        }
        assert_eq!(screen.said(), [""; 0]);
        screen.key(Key::Enter);
        screen.frame(vec![]);
        assert_eq!(screen.said().len(), 1);
        texts.push(screen.text());
        assert!(texts[2].contains("abc"));

        // A component that comes, an edit in it that takes another field along, and
        // the component goes.
        screen.click("add component");
        screen.click("add component/Spot Light");
        assert!(screen.world.get::<&SpotLight>(screen.entity).is_ok());
        texts.push(screen.text());
        screen.click("Spot Light/Inner Angle");
        screen.key(Key::End);
        for _ in 0..8 {
            screen.key(Key::Backspace);
        }
        screen.frame(vec![Event::Text("70".into())]);
        screen.key(Key::Enter);
        screen.frame(vec![]);
        let light = screen.world.get::<&SpotLight>(screen.entity).map(|it| *it);
        let light = light.expect("there");
        assert_eq!((light.inner_angle, light.outer_angle), (70.0, 70.0));
        texts.push(screen.text());
        screen.click("Spot Light/Inner Angle/reset");
        texts.push(screen.text());
        let name = screen.said();
        assert_eq!(name[0], "Add Spot Light to eabc", "{name:?}");
        assert_eq!(name.len(), 3, "{name:?}");

        let last = texts.len() - 1;
        for _ in 0..2 {
            for step in (0..last).rev() {
                screen.step(true);
                assert_eq!(screen.text(), texts[step], "undo to {step}");
                screen.frame(vec![]);
            }
            assert!(!screen.history.is_dirty() && !screen.history.can_undo());
            for (step, text) in texts.iter().enumerate().skip(1) {
                screen.step(false);
                assert_eq!(&screen.text(), text, "redo to {step}");
                screen.frame(vec![]);
            }
        }
    }

    /// A component that no file of the editor names.
    #[derive(Debug, Default, schema::Schema)]
    #[schema(group = "Tests")]
    struct NobodyKnowsMe {
        lives: u8,
        speed: f32,
        title: String,
        asleep: bool,
        mood: Mood,
        path: Vec<Vec3>,
    }

    #[derive(Debug, Default, schema::Schema)]
    enum Mood {
        #[default]
        Calm,
        Angry {
            how_much: f32,
        },
    }

    impl Screen {
        /// The widgets in a section with which a value is changed.
        fn fields(&mut self, section: &str) -> Vec<(String, WidgetKind)> {
            self.frame(vec![]);
            let tree = self.ctx.ui_tree().expect("recorded");
            let inside = |path: &str| {
                let rest = path.strip_prefix(section);
                rest.is_some_and(|rest| rest.starts_with('/'))
            };
            let all = tree.widgets.iter().filter(|it| inside(&it.path));
            all.map(|it| (it.path.clone(), it.kind)).collect()
        }

        fn rows_of(&mut self, list: &str) -> Vec<String> {
            let rows = self.fields(list).into_iter();
            let rows = rows.filter(|(_, kind)| *kind == WidgetKind::Selectable);
            rows.map(|(path, _)| path).collect()
        }

        /// What the widget says that it has.
        fn says(&mut self, widget: &str) -> String {
            self.frame(vec![]);
            let tree = self.ctx.ui_tree().expect("recorded");
            let node = tree.widgets.iter().find(|it| it.path == widget);
            let node = node.unwrap_or_else(|| panic!("no {widget}"));
            node.value.clone().unwrap_or_else(|| node.text.clone())
        }

        /// Looks for an entry in an open list and clicks it.
        fn click_in_list(&mut self, list: &str, entry: &str) {
            self.frame(vec![Event::Text(entry.into())]);
            self.click(&format!("{list}/{entry}"));
        }

        /// Changes the value of a widget, as somebody does it. False for a list of
        /// assets or objects: there are none here.
        fn change(&mut self, field: &str, kind: WidgetKind) -> bool {
            let before = self.text();
            match kind {
                WidgetKind::Checkbox => self.click(field),
                WidgetKind::ComboBox => {
                    self.click(field);
                    let entries = self.fields(field.trim_end_matches("/object"));
                    if entries.iter().any(|it| it.1 == WidgetKind::TextEdit) {
                        self.key(Key::Escape);
                        return false;
                    }
                    let is_entry = |it: &&(String, WidgetKind)| it.1 == WidgetKind::Selectable;
                    let entries: Vec<_> = entries.iter().filter(is_entry).collect();
                    self.click(&entries.last().expect("a choice").0);
                }
                _ => {
                    // One of them is not what it was.
                    for text in ["3", "0"] {
                        self.click(field);
                        self.key(Key::End);
                        for _ in 0..12 {
                            self.key(Key::Backspace);
                        }
                        self.frame(vec![Event::Text(text.into())]);
                        self.key(Key::Enter);
                        self.frame(vec![]);
                        if self.text() != before {
                            break;
                        }
                    }
                }
            }
            true
        }

        /// What was just done is one entry of the history, and can be undone and done
        /// again.
        fn is_one_entry(&mut self, before: &str, what: &str) {
            let said = self.said();
            assert_eq!(said.len(), 1, "{what}: {said:?}");
            let after = self.text();
            assert_ne!(after, before, "{what}");
            self.step(true);
            assert_eq!(self.text(), before, "{what}");
            self.step(false);
            assert_eq!(self.text(), after, "{what}");
        }
    }

    #[test]
    fn each_component_comes_is_edited_and_goes_through_the_panel() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.registry.add::<NobodyKnowsMe>();
        let keys: Vec<_> = screen.registry.iter().map(|it| it.ty.key.clone()).collect();
        let mut edited = 0;
        for key in keys {
            let title = label_of(&key);
            screen.show("Transform", &Transform::default().to_value());
            if key != "Transform" {
                let before = screen.text();
                screen.click("add component");
                screen.click_in_list("add component", &title);
                assert!(screen.value(&key).is_some(), "{key}");
                screen.is_one_entry(&before, &title);
            }
            let fields = screen.fields(&title);
            let ty = screen.registry.get(&key).expect("known").ty;
            let value = screen.value(&key).expect("there");
            for field in ty.fields() {
                let is_shown = !is_hidden(field)
                    && !has_no_effect(&key, &field.key, &value, SceneView::new(&screen.world))
                    // One for each variable of the graph, and it has none.
                    && (&*key, &*field.key) != ("GraphRunner", "values");
                let row = format!("{title}/{}", field_label(field));
                let is_there = fields.iter().any(|(path, _)| {
                    let rest = path.strip_prefix(&row);
                    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
                });
                assert_eq!(is_there, is_shown, "{row} among {fields:?}");
            }
            for (field, kind) in fields {
                use WidgetKind::{Checkbox, ComboBox, DragValue, TextEdit};
                let is_field = matches!(kind, Checkbox | ComboBox | DragValue | TextEdit);
                // It is for the picture of the editor, and no part of the scene.
                let is_view = field == "Collider/Debug Draw";
                // Another choice before it may have taken it away.
                if !is_field || is_view || !screen.has(&field) {
                    continue;
                }
                let before = screen.text();
                if screen.change(&field, kind) {
                    screen.is_one_entry(&before, &field);
                    edited += 1;
                }
            }
            if key != "Transform" {
                let before = screen.text();
                let at = screen.at(&title);
                screen.frame(vec![Event::PointerMoved(at)]);
                for pressed in [true, false] {
                    screen.frame(vec![Event::PointerButton {
                        pos: at,
                        button: MouseButton::Secondary,
                        pressed,
                        modifiers: Modifiers::empty(),
                    }]);
                }
                screen.click(&format!("context/{title}/Remove Component"));
                assert!(screen.value(&key).is_none(), "{key}");
                screen.is_one_entry(&before, &format!("remove {title}"));
            }
        }
        assert!(edited > 100, "{edited}");
    }

    #[test]
    fn only_the_rows_that_do_something_are_there() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        for (projection, fov, size) in [("Perspective", true, false), ("Orthographic", false, true)]
        {
            screen.show_text("Camera", &format!("(projection: (type: \"{projection}\"))"));
            screen.at("Camera/Near");
            assert_eq!(screen.has("Camera/FOV"), fov);
            assert_eq!(screen.has("Camera/Projection/Size"), size);
        }
        // An object has the camera or one light: the list says why, and does nothing.
        screen.click("add component");
        assert!(screen.has("add component/Mesh Renderer"));
        for text in ["sun", "nothing is called this"] {
            screen.frame(vec![Event::Text(text.into())]);
            screen.frame(vec![]);
            let rows = screen.rows_of("add component");
            let expected: &[&str] = match text {
                "sun" => &["add component/Sky", "add component/Directional Light"],
                _ => &[],
            };
            assert_eq!(rows, expected, "{text}");
        }
        let before = screen.text();
        screen.key(Key::Escape);
        screen.click("add component");
        screen.frame(vec![Event::Text("point li".into())]);
        screen.click("add component/Point Light");
        screen.key(Key::Enter);
        assert_eq!(screen.text(), before);
        assert!(screen.has("add component/search"), "still open");
        screen.key(Key::Escape);

        // The rows that are asked for.
        screen.show("Camera", &Camera::default().to_value());
        screen.panel.search_filter = "nea".into();
        screen.at("Camera/Near");
        assert!(!screen.has("Camera/Far") && !screen.has("Name/Name"));
        screen.panel.search_filter = "camera".into();
        screen.at("Camera/Far");
    }

    fn transform(x: f32, y: f32, z: f32) -> Transform {
        Transform::new(Vec3::new(x, y, z))
    }

    /// Of several objects the rows say what is not the same, and an edit is for all of
    /// them: one entry, or none.
    #[test]
    fn several_objects_are_edited_at_once() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        let turned = |mut transform: Transform, x: f32, y: f32, z: f32| {
            let turn = super::super::inspector_panel::euler_degrees_to_quaternion;
            transform.rotation = turn(&[x, y, z]);
            transform.to_value()
        };
        screen.show(
            "Transform",
            &turned(transform(1.0, 2.0, 3.0), 0.0, 0.0, 90.0),
        );
        let other = turned(transform(4.0, 2.0, 6.0), 0.0, 30.0, 0.0);
        let other = screen.show_with("other", &[("Transform", other)]);
        let places = |screen: &Screen| {
            let of = |entity| {
                screen
                    .world
                    .get::<&Transform>(entity)
                    .expect("there")
                    .position
            };
            [of(screen.entity).to_array(), of(other).to_array()]
        };
        let axes = |screen: &mut Screen, row: &str| {
            ["x", "y", "z"].map(|axis| screen.says(&format!("Transform/{row}/{axis}")))
        };
        assert_eq!(axes(&mut screen, "Position"), ["Mixed", "2.0", "Mixed"]);
        assert!(!screen.has("Name/Name"), "each has its own");
        let first = screen.text();

        // Only what somebody edits is new: each keeps its other axes.
        screen.type_in("Transform/Position/x", "10");
        screen.key(Key::Enter);
        screen.frame(vec![]);
        assert_eq!(places(&screen), [[10.0, 2.0, 3.0], [10.0, 2.0, 6.0]]);
        assert_eq!(screen.said(), ["Set Position of 2 Entities"]);
        // The number that the first one has already is an edit for the others.
        screen.type_in("Transform/Position/z", "3");
        screen.key(Key::Enter);
        screen.frame(vec![]);
        assert_eq!(places(&screen), [[10.0, 2.0, 3.0]; 2]);
        assert_eq!(axes(&mut screen, "Position"), ["10.0", "2.0", "3.0"]);

        assert_eq!(axes(&mut screen, "Rotation"), ["0\u{b0}", "Mixed", "Mixed"]);
        screen.type_in("Transform/Rotation/x", "20");
        screen.key(Key::Enter);
        screen.frame(vec![]);
        let angles = |entity: Entity| {
            let transform = screen.world.get::<&Transform>(entity).expect("there");
            super::super::inspector_panel::quaternion_to_euler_degrees(&transform.rotation)
                .map(f32::round)
        };
        assert_eq!(angles(screen.entity), [20.0, 0.0, 90.0]);
        assert_eq!(angles(other), [20.0, 30.0, 0.0]);

        // Nothing typed is no edit.
        let before = screen.text();
        screen.click("Transform/Rotation/z");
        screen.key(Key::Enter);
        screen.click("Transform/Rotation/z");
        screen.click("filter");
        assert_eq!(screen.text(), before);

        screen.click("Transform/Position/reset");
        assert_eq!(places(&screen), [[0.0; 3]; 2]);
        for _ in 0..4 {
            screen.step(true);
        }
        assert_eq!(screen.text(), first);
        assert!(!screen.history.can_undo());
    }

    /// Only what all of them have has a section, and Add Component gives it to the rest.
    #[test]
    fn what_only_some_have_can_be_given_to_all() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        let light = SpotLight {
            intensity: 7.0,
            ..Default::default()
        };
        screen.show("SpotLight", &light.to_value());
        screen.click("Spot Light/Intensity");
        let place = transform(1.0, 0.0, 0.0).to_value();
        let other = screen.show_with("other", &[("Transform", place)]);
        screen.at("filter");
        assert!(!screen.has("Spot Light"));
        screen.click("add component");
        // The last key and the Enter come in one frame when it took long.
        let enter = Event::Key {
            key: Key::Enter,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::empty(),
        };
        screen.frame(vec![Event::Text("SPOT".into()), enter]);
        screen.frame(vec![]);
        assert_eq!(screen.said(), ["Add Spot Light to 2 Entities"]);
        assert_eq!(screen.says("Spot Light/Intensity"), "Mixed");
        let intensity = |screen: &Screen, entity| {
            let light = screen.world.get::<&SpotLight>(entity);
            light.expect("there").intensity
        };
        assert_eq!(intensity(&screen, screen.entity), 7.0, "it had one");
        screen.click("Spot Light/Intensity/reset");
        let new = SpotLight::default().intensity;
        assert_eq!(intensity(&screen, screen.entity), new);
        assert_eq!(intensity(&screen, other), new);

        // Not if one of them cannot have it.
        let camera = screen.show_with("camera", &[("Camera", Camera::default().to_value())]);
        let before = screen.text();
        screen.click("add component");
        screen.frame(vec![Event::Text("spot".into())]);
        screen.key(Key::Enter);
        screen.click("add component/Spot Light");
        assert_eq!(screen.text(), before);
        assert!(screen.world.get::<&SpotLight>(camera).is_err());
    }

    /// Each row with two objects of any values: to look changes nothing, and after an edit
    /// both have the same there.
    #[test]
    fn each_row_can_be_edited_for_two_objects() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.registry.add::<NobodyKnowsMe>();
        let keys: Vec<_> = screen.registry.iter().map(|it| it.ty.key.clone()).collect();
        let mut dice = Dice::new(5);
        let mut edited = 0;
        for key in keys.iter().chain(&keys) {
            let title = label_of(key);
            let ty = screen.registry.get(key).expect("known").ty;
            screen.show(key, &dice.of_type(ty, 0));
            screen.show_with("other", &[(key, dice.of_type(ty, 0))]);
            let before = screen.text();
            for _ in 0..3 {
                screen.frame(vec![]);
            }
            assert_eq!(screen.text(), before, "{key}");
            assert!(!screen.history.is_dirty());
            for (field, kind) in screen.fields(&title) {
                use WidgetKind::{Checkbox, ComboBox, DragValue, TextEdit};
                let is_field = matches!(kind, Checkbox | ComboBox | DragValue | TextEdit);
                let is_view = field == "Collider/Debug Draw";
                // The name for a new entry of a map is no value.
                let is_name = field.ends_with("/new");
                if !is_field || is_view || is_name || !screen.has(&field) {
                    continue;
                }
                let before = screen.text();
                // Both may have the last of the choices already.
                if screen.change(&field, kind) && screen.text() != before {
                    let said = screen.said();
                    assert_eq!(said.len(), 1, "{field}: {said:?}");
                    // Its length stays 1, so the other axes count.
                    let is_direction = field.starts_with("Directional Light/Direction");
                    let says = screen.says(&field);
                    assert!(says != "Mixed" || is_direction, "{field}");
                    let after = screen.text();
                    screen.step(true);
                    assert_eq!(screen.text(), before, "{field}");
                    screen.step(false);
                    assert_eq!(screen.text(), after, "{field}");
                    edited += 1;
                }
            }
        }
        assert!(edited > 150, "{edited}");
    }

    /// Each has the materials of its own mesh: the way back is another one for each.
    #[test]
    fn the_materials_of_two_meshes_go_back_to_their_own() {
        let own = [&["a", "b"][..], &["c"]].map(|own| own.iter().map(|it| it.to_string()));
        let text = |text: &str| Value::Text(text.into());
        let set = Value::List(vec![text("x"), text("b")]);
        let [first, second] = own.map(Iterator::collect::<Vec<String>>);
        let first = Materials {
            list: Some(&set),
            own: first,
        };
        let second = Materials {
            list: None,
            own: second,
        };
        assert_eq!((first.shown(0), second.shown(0)), ("x", "c"));
        assert!(!first.is_own(0) && second.is_own(0));
        let new = |it: &Materials<'_>| it.with(0, Some(text("new")));
        assert_eq!(new(&first), Value::List(vec![text("new"), text("b")]));
        assert_eq!(new(&second), Value::List(vec![text("new")]));
        for it in [first, second] {
            assert_eq!(it.with(0, None), Value::List(vec![]));
        }
    }

    #[test]
    fn a_group_is_in_one_piece() {
        let ty = CharacterMovement::describe();
        let mut fields: Vec<_> = ty.fields().iter().filter(|it| !is_hidden(it)).collect();
        in_groups(&mut fields);
        let mut groups: Vec<_> = fields.iter().map(|field| &*field.group).collect();
        groups.dedup();
        assert_eq!(groups, ["Speeds", "Response", "Traversal"]);
        let keys: Vec<_> = fields.iter().map(|field| &*field.key).collect();
        assert_eq!(
            keys[2..6],
            ["accel", "decel", "turn_rate_deg", "jump_height"]
        );
    }

    #[test]
    fn a_choice_of_one_material_keeps_the_others() {
        let own = ["own0", "own1", "own2"].map(String::from).to_vec();
        let empty = Value::Text(String::new());
        let text = |text: &str| Value::Text(text.into());
        let later = Value::Raw(r#"New("a")"#.into());
        // The second one is of a later version.
        let list = [empty.clone(), later.clone()];
        let slots = |place, own: &[String]| {
            choose_material(&list, own, place, text("new"), 3.max(own.len()))
        };
        assert_eq!(slots(0, &own), [text("new"), later.clone(), text("own2")]);
        assert_eq!(slots(1, &own), [text("own0"), text("new"), text("own2")]);
        // There can be more than the mesh has parts.
        let one = choose_material(&list, &own[..1], 0, text("new"), 1);
        assert_eq!(one, [text("new"), later]);
        // All of them as the mesh has them is none.
        let list = ["own0", "x", "own2"].map(text);
        let none = choose_material(&list, &own, 1, text("own1"), 3);
        assert_eq!(none, [empty; 0]);
    }

    #[test]
    fn a_material_that_is_chosen_is_stored_with_those_of_the_mesh() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show_text(
            "MeshRenderer",
            r#"(mesh_path: "m", material_paths: ["", "x"])"#,
        );
        let own = ModelMaterials {
            mesh_path: "m".into(),
            material_paths: ["own0", "own1"].map(String::from).to_vec(),
        };
        let mut renderer = screen.world.get::<&mut MeshRenderer>(screen.entity);
        renderer.as_mut().expect("there").model_materials = Some(std::sync::Arc::new(own));
        drop(renderer);
        screen.click("Mesh Renderer/Material 1/reset");
        let value = screen.value("MeshRenderer").expect("there");
        let paths = value.field("material_paths");
        let expected = ["", "own1"].map(|path| Value::Text(path.into()));
        assert_eq!(paths, Some(&Value::List(expected.to_vec())));
        assert_eq!(screen.said(), ["Set Material of e"]);
        let renderer = screen.world.get::<&MeshRenderer>(screen.entity);
        let renderer = renderer.expect("there");
        assert!(renderer.model_materials.is_some(), "what is no value stays");
    }

    /// Else they would belong to the modules of the new one.
    #[test]
    fn a_preset_takes_the_unknown_parts_of_the_old_look_along() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        let text = r#"(capacity: 99999999999, texture_path: "t", later: 1,
            render_mode: Ribbon, update_modules: [{"module": "Vortex"}])"#;
        screen.show_text("ParticleEffect", text);
        let before = screen.text();
        screen.click("Particle Effect/Preset");
        screen.click("Particle Effect/Preset/Fire");
        assert_eq!(screen.said(), ["Apply Fire to e"]);
        let effect = screen.value("ParticleEffect").expect("there");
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
        screen.step(true);
        assert_eq!(screen.text(), before);
    }
}
