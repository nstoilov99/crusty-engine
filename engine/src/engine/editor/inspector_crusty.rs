//! Inspector panel rendered with crusty-gui.
//!
//! The rows of a component come from its description, see `rows`; what is special
//! about some of them is in `component_looks`. The panel writes nothing that a file has:
//! its edits are commands in [`InspectorPanel::edits`], which the host does and can undo.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crusty_gui::context::{Direction, Ui, UiOptions};
use crusty_gui::id::Id;
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::TextureId;
use crusty_gui::text::{Elide, FontFamily};
use crusty_gui::ui_tree::WidgetKind;
use crusty_gui::widgets::{
    context_menu_at, format_number, group_digits, show_tooltip_for, Button, Checkbox,
    CollapsingHeader, ComboBox, DragValue, EmptyState, Label, Popup, ScrollArea, SectionTitle,
    SelectableValue, TextEdit, Tooltip,
};
use hecs::Entity;
use schema::{Field, Kind, Schema, Step, Type, Value};
use uuid::Uuid;

use super::asset_browser::AssetBrowserPanel;
use super::asset_browser_crusty::type_color;
use super::asset_field_crusty::asset_name;
use super::commands::ChangeCommand;
use super::component_looks::{
    color_of, has_no_effect, icon_of, look_of, notes, other_names, Note, PRESETS,
};
use super::edits::Targets;
use super::graph_editor::GraphEditorState;
use super::icons::{own_colors, paint_icon};
use super::inspector_panel::{InspectorPanel, InspectorRequest};
use super::instance_strip_crusty::{instance_strip, InstanceEdit};
use super::instances::Target;
use super::keymap::{Action, Keymap};
use super::landscape_crusty::landscape_section;
use super::object_values::ObjectPick;
use super::object_values_crusty::{object_value_rows, read_object_values, SceneObjects};
use super::pick_list::{self, Pick, PickList, Picked, Picture};
use super::picture::{PictureChange, Playback};
use super::play_edits::{PlayEdits, WasBefore};
use super::prefab_apply::Applied;
use super::property_panel::{
    header, rows_area, section, whole_row, Bar, Header, Tile, BAR_H, BODY_X,
};
use super::read_rows::{
    number_slot, path_text, read_out, slot, summary, word, Pictures, Piece, ReadRows, SLOT_PAD,
};
use super::row_layout::{
    center_checkbox, cut_path, draw_label, label_of, label_width, note_start, End, LabelOf, END_W,
    FIELD_H, LABEL_ABOVE_H, MARGIN,
};
use super::rows::{
    field_label, is_hidden, is_pointed, unknown, Back, Colors, Edit, OfPrefab, Request, Rows, Was,
};
use super::sculpt_mode::Landscape;
use super::search_field::{search_field, SEARCH_H};
use super::theme;
use super::{HierarchyPanel, Selection};
use crate::engine::animation::{AnimationPlayer, PlaybackState, SkeletonInstance};
use crate::engine::assets::asset_type::AssetType;
use crate::engine::assets::model_loader::BoneData;
use crate::engine::ecs::resources::PlayMode;
use crate::engine::ecs::{
    sky, ComponentRegistry, ComponentType, KeptData, MeshRenderer, Name, ParticleEffect, SceneView,
};
use crate::engine::input::enhanced_action::InputActionSet;
use crate::engine::physics::Collider;
use crate::engine::scene::instance::{part_of, without_case, Instance};
use crate::engine::scene::is_prefab;
use crate::engine::scene::links::{Override, Part, TRANSFORM};

/// The section with what the game does right now, and what it is called while that stands still.
const LIVE: &str = "Live";
const PAUSED: &str = "Paused values";
/// Why nothing can be changed while the game runs.
const OF_SERVER: &str = "The server has the values while you are joined to it";
const OF_GAME: &str = "The game made this, so there is nothing to change in the scene";
const OF_PROJECT: &str = "Stop the game to change the scene and its settings";
const GRAPH_RUNNER: &str = "GraphRunner";
const STARTS_AGAIN: &str = "A change here starts the graph again";
/// Of what it says when the search finds nothing.
const NOTHING_H: f32 = 150.0;
/// What a search field needs beside its hint: the glass, the edges and the \u{d7}.
const HINT_ROOM: f32 = 56.0;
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
    /// The game that runs is joined to a server, which has the values.
    pub is_online: bool,
    pub asset_browser: &'a mut AssetBrowserPanel,
    /// GPU-uploaded icon set (same map as the hierarchy panel); the color
    /// pickers use the `color-picker` stem for the eyedropper button.
    pub icons: &'a HashMap<String, TextureId>,
    pub keymap: &'a Keymap,
    /// The open graphs, by path: they can have variables their files do not.
    pub graph_editors: &'a HashMap<String, GraphEditorState>,
    /// Streamed-world object info, shown read-only when the world row is
    /// selected in the hierarchy.
    pub world_object: Option<&'a super::world_object::WorldObjectInfo>,
    /// The brush for the ground of that. `None` while it cannot be sculpted.
    pub landscape: Option<Landscape<'a>>,
    /// `true` when `physics_rapier` is not running this session (39.8 D7).
    /// Physics components still edit, save and load exactly as before — they
    /// just do nothing — so the inspector says so rather than pretending.
    pub physics_inactive: bool,
    pub scripting_inactive: bool,
    /// Claw scripts do not run in this world: the plugin is off, or it is not
    /// the world the editor started with.
    pub claw_inactive: bool,
    pub settings: SceneSettings<'a>,
    /// Of the project, as they are saved.
    pub input: &'a InputActionSet,
    /// What was applied to a prefab that is not saved since.
    pub waiting: &'a [Applied],
    /// What was changed while the game runs.
    pub in_game: &'a PlayEdits,
}

/// Draw the inspector into the dock tab's content rect (physical pixels).
pub fn inspector_panel(ui: &mut Ui, tab_rect: Rect, mut ctx: InspectorPanelCtx) {
    let selected = ctx.scene.ids_of(ctx.selection.all());
    ctx.panel.show_objects(selected);
    ctx.panel.pointed = None;
    draw_panel(ui, tab_rect, &mut ctx);
    ctx.panel.edits.after_drawing(ui);
}

fn draw_panel(ui: &mut Ui, tab_rect: Rect, ctx: &mut InspectorPanelCtx) {
    let rect = tab_rect;
    let opts = crusty_gui::context::UiOptions {
        padding: Vec2::new(0.0, 4.0),
        spacing: 0.0,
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
                is_online,
                asset_browser,
                icons,
                keymap,
                graph_editors,
                world_object,
                landscape,
                physics_inactive,
                scripting_inactive,
                claw_inactive,
                settings,
                input,
                waiting,
                in_game,
            } = ctx;
            panel.physics_inactive = *physics_inactive;
            panel.scripting_inactive = *scripting_inactive;
            panel.claw_inactive = *claw_inactive;
            let read_only = *play_mode != PlayMode::Edit;

            if selection.world_selected() {
                match world_object {
                    Some(info) => render_world_info(
                        ui,
                        info,
                        icons,
                        landscape.as_mut(),
                        asset_browser,
                        keymap,
                    ),
                    None => render_empty_state(ui),
                }
                return;
            }

            let Some(entity) = selection.primary() else {
                let request = render_scene_settings(ui, *scene, settings, icons, *play_mode);
                if request.is_some() {
                    panel.request = request;
                }
                return;
            };

            // Each object of a scene has one: `SceneDocument::sync`.
            let ids = scene.ids_of(selection.all());
            // The game makes some without one.
            if ids.len() != selection.count() && !read_only {
                return;
            }
            // Why nothing of it can be changed while the game runs.
            let fixed = match read_only {
                true if *is_online => Some(OF_SERVER),
                true if ids.len() != selection.count() => Some(OF_GAME),
                _ => None,
            };
            let shown = Shown {
                scene: *scene,
                fixed,
                icons,
                help_key: keymap
                    .chord_label(Action::COMPONENT_HELP)
                    .unwrap_or_default(),
                search: panel.search_filter.clone(),
                graph_editors,
                input,
                entity,
                ids: &ids,
                targets: Targets {
                    scene: *scene,
                    registry,
                    entities: selection.all(),
                },
                was: match read_only {
                    true => in_game.was_before(*scene, registry, selection.all()),
                    false => Vec::new(),
                },
                parts: match fixed.is_some() {
                    true => Vec::new(),
                    false => {
                        let all = selection.all().iter();
                        all.map(|it| ShownPart::of(*scene, *it)).collect()
                    }
                },
            };
            // A link in the help leads to a field: nothing may hide it.
            panel.goes_to = panel.help.shows_in_panel.take();
            if panel.goes_to.is_some() {
                panel.search_filter.clear();
            }
            render_header(ui, panel, &shown, *play_mode);
            render_tools(ui, panel, &shown, read_only);

            rows_area(ui, None, |ui| {
                let top = ui.cursor().y;
                if read_only {
                    let paused = *play_mode == PlayMode::Paused;
                    running_components(ui, panel, &shown, asset_browser, paused);
                    say_nothing_found(ui, panel, top);
                    return;
                }
                if panel.matches_filter("Prefab") {
                    let is_open = &mut panel.shows_changes;
                    let edit =
                        instance_strip(ui, &shown.targets, asset_browser, icons, waiting, is_open);
                    if let Some(edit) = edit {
                        panel.instance_edit = Some(edit);
                    }
                }
                render_components(ui, panel, &shown, asset_browser);
                say_nothing_found(ui, panel, top);
            });
        },
    );
}

/// Instead of the components, when the search left none since the cursor was at `top`:
/// what was searched for, and the way back to all of them.
fn say_nothing_found(ui: &mut Ui, panel: &mut InspectorPanel, top: f32) {
    if panel.search_filter.is_empty() || ui.cursor().y > top {
        return;
    }
    let room = ui.available();
    let rect = Rect::from_min_size(room.min, Vec2::new(room.width(), NOTHING_H));
    ui.allocate(rect.size());
    let state = EmptyState::nothing_matches(&panel.search_filter);
    let state = state.hint("Components and their fields are searched by name.");
    if state.show(ui, rect) {
        panel.search_filter.clear();
    }
}

/// What is selected: its picture, its name and how much there is of it.
fn render_header(ui: &mut Ui, panel: &mut InspectorPanel, shown: &Shown<'_>, mode: PlayMode) {
    let read_only = mode != PlayMode::Edit;
    let style = ui.style();
    let instance_of = shown.instance_of();
    let icon = match shown.is_one() {
        true if instance_of.is_some() => "prefab",
        true => HierarchyPanel::entity_icon_stem(shown.scene, shown.entity),
        false => "group",
    };
    let color = match shown.is_one() {
        true => color_of(icon),
        false => theme::neutral().bright,
    };
    let icon = shown.icon(icon);
    let Header { line, small } = header(ui, Tile { icon, color });
    let (left, right) = (line.min.x, line.max.x);
    let scene = shown.scene;
    if shown.is_one() && !read_only {
        edit_name(ui, line, panel, shown);
    } else {
        let name = match shown.targets.entities {
            [entity] => scene.name_of(*entity),
            all => format!("{} Entities", all.len()),
        };
        // Where the field of the name is, on the ground of what can only be read.
        let room = match read_only && shown.is_one() {
            true => slot(ui, line),
            false => line,
        };
        let color = style.palette.text;
        pick_list::line_text(ui, room.min.x, line, room.width(), &name, color);
    }

    let entities = shown.targets.entities;
    let (font, dim) = (style.fonts.small, style.palette.text_secondary);
    let y = small.min.y;
    let mut end = right;
    let about = match entities {
        [entity] => {
            let id = format!("ID {}", entity.id());
            let mono = FontFamily::Mono;
            end -= ui.painter().measure_text_family(&id, font, None, mono).x;
            let at = Pos2::new(end, y);
            ui.painter().text_family(at, &id, font, dim, None, mono);
            if read_only {
                let small = Rect::from_min_max(small.min, Pos2::new(end - 6.0, small.max.y));
                say_playing(ui, small, shown.fixed, shown.changed_values());
                return;
            }
            let registry = shown.targets.registry.iter();
            let count = registry.filter(|it| it.is_in(scene.world(), *entity));
            match (instance_of, count.count()) {
                (Some(prefab), _) => format!("Instance of {prefab}"),
                (None, 1) => "1 component".to_string(),
                (None, count) => format!("{count} components"),
            }
        }
        _ if read_only => {
            say_playing(ui, small, shown.fixed, shown.changed_values());
            return;
        }
        // More than there is room for.
        all => {
            let names = all.iter().take(30).map(|it| scene.name_of(*it));
            names.collect::<Vec<_>>().join(", ")
        }
    };
    let about = ui
        .painter()
        .elide(&about, font, end - left - 6.0, Elide::End);
    ui.painter()
        .text(Pos2::new(left, y), &about, font, dim, None);
}

/// The search, and the button that adds a component.
fn render_tools(ui: &mut Ui, panel: &mut InspectorPanel, shown: &Shown<'_>, read_only: bool) {
    let room = ui.available();
    let row = ui.allocate(Vec2::new(room.width(), SEARCH_H + 6.0));
    let row = Rect::from_min_max(
        Pos2::new(row.min.x + MARGIN, row.min.y),
        Pos2::new(row.max.x - MARGIN, row.min.y + SEARCH_H),
    );
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 4.0,
    };
    let id = Id::new("inspector tools");
    ui.run_at(row, Direction::LeftToRight, id, options, |ui| {
        let add = Button::add(ui, "Add");
        let add_w = add.desired_size(ui).x + 4.0;
        let width = (row.width() - add_w).max(40.0);
        // It finds both. The list of Add Component has "Search components": only those.
        let long = "Search components and fields";
        let font = ui.style().fonts.body;
        let long_w = ui.painter().measure_text(long, font, None).x;
        let hint = match long_w + HINT_ROOM <= width {
            true => long,
            false => "Search fields",
        };
        let search = &mut panel.search_filter;
        search_field(ui, "filter", search, hint, width);
        let at = Pos2::new(row.max.x - add_w + 4.0, row.min.y);
        let rect = Rect::from_min_max(at, row.max);
        if read_only {
            // It stays where it is, so that the search is as wide as before.
            let why = "The game is running. Stop it to add components";
            ui.name_next("add component");
            add.blocked(Some(why)).at(rect).show(ui);
        } else {
            add_component(ui, panel, shown, add, rect);
        }
    });
}

/// The scene the way the game sees it: which camera it starts with, the gravity, and
/// whether its collision is cooked. In the rows of a component, but none of it is set
/// here: the button at the end of a row leads to where it is.
fn render_scene_settings(
    ui: &mut Ui,
    scene: SceneView<'_>,
    settings: &SceneSettings,
    icons: &HashMap<String, TextureId>,
    mode: PlayMode,
) -> Option<InspectorRequest> {
    let read_only = mode != PlayMode::Edit;
    let mut request = None;
    let name = match settings.name {
        "" => "Untitled Scene",
        name => name,
    };
    let in_prefab = is_prefab(settings.file);
    let kind = if in_prefab { "Prefab" } else { "Scene" };
    let icon = |name: &str| icons.get(name).copied();
    let picture = icon(&kind.to_lowercase());

    let about = match in_prefab {
        true => "The light and the sky here are not saved",
        false => "Select an entity to edit its components",
    };
    let tile = Tile {
        icon: picture,
        color: type_color(match in_prefab {
            true => AssetType::Prefab,
            false => AssetType::Scene,
        }),
    };
    let header = header(ui, tile);
    if read_only {
        header.say(ui, name, "");
        say_playing(ui, header.small, Some(OF_PROJECT), 0);
    } else {
        header.say(ui, name, about);
    }
    ui.add_space(4.0);

    // In the same frame as the components of an entity, so that the rows are where
    // those are.
    rows_area(ui, None, |ui| {
        scene_rows(ui, scene, settings, icons, read_only, &mut request);
    });
    request
}

fn scene_rows(
    ui: &mut Ui,
    scene: SceneView<'_>,
    settings: &SceneSettings,
    icons: &HashMap<String, TextureId>,
    read_only: bool,
    request: &mut Option<InspectorRequest>,
) {
    let style = ui.style();
    let (dim, text) = (style.palette.text_secondary, style.palette.text);
    let in_prefab = is_prefab(settings.file);
    let kind = if in_prefab { "Prefab" } else { "Scene" };
    let icon = |name: &str| icons.get(name).copied();
    section(ui, Bar::new(None, kind), |ui| {
        let file = settings.file.rsplit('/').next().unwrap_or_default();
        let font = ui.style().fonts.body;
        let file_w = ui.painter().measure_text(file, font, None).x.ceil() + 2.0 * SLOT_PAD;
        row_with_room(ui, "File", "", file_w, |ui| {
            let room = slot(ui, ui.available());
            match settings.file {
                "" => {
                    read_out(ui, room, &[word("Not saved yet", dim)], "");
                }
                // Always the path below the content folder, with its ending.
                file => path_text(ui, room, file),
            }
        });
        if in_prefab {
            return;
        }

        let camera = crate::engine::camera::active_camera(scene.world());
        property_row(ui, "Start camera", |ui| {
            let all = ui.available();
            let room = slot(ui, all);
            let Some(entity) = camera else {
                state_text(ui, room, Some(false), "No active camera", "", icons);
                return;
            };
            let name = scene.name_of(entity);
            read_out(ui, room, &[word(&name, text)], &name);
            let tip = format!("Select {name}\nThe game starts with this camera.");
            if row_action(ui, all, icon("locate"), "Select", &tip) {
                *request = Some(InspectorRequest::Select(entity));
            }
        });

        group_label(ui, "Physics");
        property_row(ui, "Gravity", |ui| {
            let number = format_number(settings.gravity_z, 1, 2);
            number_slot(ui, ui.available(), &number, "m/s\u{b2}");
        });
        if !read_only {
            // It leads to where the number is set.
            let edit = Button::new("Project Settings\u{2026}").tooltip(
                "Opens Project Settings \u{25b8} Physics\nGravity is the same in every scene.",
            );
            let width = edit.desired_size(ui).x.ceil();
            let row = ui.allocate(Vec2::new(ui.available_size().x, FIELD_H));
            // Below the number, or to where that ends if it is wider.
            let left = row.min.x + label_width(row.width());
            let left = left.min(row.max.x - END_W - width).max(row.min.x);
            let at = Rect::from_min_size(Pos2::new(left, row.min.y), Vec2::new(width, FIELD_H));
            let clicked = ui.named("Gravity", |ui| {
                ui.name_next("Change\u{2026}");
                edit.at(at).show(ui).clicked
            });
            if clicked {
                *request = Some(InspectorRequest::OpenPhysicsSettings);
            }
        }

        let needs_cook = settings.collision == CookedCollision::Missing && !read_only;
        let cooks = property_row(ui, "Collision", |ui| {
            let all = ui.available();
            let room = slot(ui, all);
            // Short enough for a narrow panel: the tooltip has the sentence.
            let (state, text, tip) = match settings.collision {
                CookedCollision::Current => (
                    Some(true),
                    "Up to date",
                    "The game's collision is built from the scene as it is saved.",
                ),
                CookedCollision::Missing => (
                    Some(false),
                    "Needs a build",
                    "The scene has no collision for the game yet.",
                ),
                CookedCollision::Unsaved => (
                    None,
                    "Built on save",
                    "The collision is built when you save the scene.",
                ),
                CookedCollision::Cooking => (
                    None,
                    "Building\u{2026}",
                    "The game's collision is being built.",
                ),
            };
            state_text(ui, room, state, text, tip, icons);
            if !needs_cook {
                return false;
            }
            // Below its state, as the buttons of an asset: both side by side have room in
            // no narrow panel.
            let cook = Button::new("Build").name("Cook").tooltip(
                "Build the game's collision from this scene's meshes. \
                 Saving the scene does it too.",
            );
            let size = Vec2::new(cook.desired_size(ui).x, FIELD_H);
            let at = Pos2::new(all.min.x, all.max.y + 4.0);
            cook.at(Rect::from_min_size(at, size)).show(ui).clicked
        });
        if needs_cook {
            ui.allocate(Vec2::new(0.0, FIELD_H));
        }
        if cooks {
            *request = Some(InspectorRequest::CookCollision);
        }
    });
}

/// A state in a row that cannot be changed. Only a bad one, `Some(false)`, has a picture:
/// it warns. `None` is one that is neither good nor bad. `tip` says more about it to
/// somebody who points at it.
fn state_text(
    ui: &mut Ui,
    room: Rect,
    state: Option<bool>,
    text: &str,
    tip: &str,
    icons: &HashMap<String, TextureId>,
) {
    let palette = ui.style().palette;
    let words = match state {
        Some(_) => palette.text,
        None => palette.text_secondary,
    };
    let words = [word(text, words)];
    let (all, mut room) = (room, room);
    if let Some(&icon) = icons.get("warning").filter(|_| state == Some(false)) {
        let at = Pos2::new(room.min.x + 8.0, room.center().y);
        paint_icon(ui, icon, at, 16.0, own_colors(false));
        room.min.x += 20.0;
    }
    // What a narrow panel cuts is whole in the tooltip.
    let is_cut = read_out(ui, room, &words, text);
    let tip = match (is_cut, tip) {
        (false, "") => return,
        (true, "") => text.to_string(),
        (true, tip) => format!("{text}\n{tip}"),
        (false, tip) => tip.to_string(),
    };
    if ui.contains_pointer(all) {
        show_tooltip_for(ui, all, &tip);
    }
}

/// A button at the end of a row, where the arrow of a field is: it leads to where the
/// value of the row is set. Only the row under the pointer shows it.
fn row_action(ui: &mut Ui, room: Rect, icon: Option<TextureId>, name: &str, tip: &str) -> bool {
    let at = Pos2::new(room.max.x + 4.0, room.min.y + 2.0);
    let rect = Rect::from_min_size(at, Vec2::splat(FIELD_H - 4.0));
    let row = Rect::from_min_max(room.min, Pos2::new(rect.max.x, room.max.y));
    let icon = icon.filter(|_| ui.contains_pointer(row));
    let button = Button::new("").icon(icon).ghost();
    ui.name_next(name);
    button.tooltip(tip).at(rect).show(ui).clicked
}

/// When the world is selected, but there is nothing to say about it.
fn render_empty_state(ui: &mut Ui) {
    let room = ui.available();
    let rect = Rect::from_min_size(ui.cursor(), Vec2::new(room.width(), 140.0));
    ui.allocate(rect.size());
    EmptyState::new("Nothing to show")
        .hint("Select an entity in the Hierarchy.")
        .show(ui, rect);
}

/// Read-only streamed-world details (UE Landscape "Information" style).
fn render_world_info(
    ui: &mut Ui,
    info: &super::world_object::WorldObjectInfo,
    icons: &HashMap<String, TextureId>,
    landscape: Option<&mut Landscape<'_>>,
    assets: &mut AssetBrowserPanel,
    keymap: &Keymap,
) {
    let text = ui.style().palette.text;
    let icon = |name: &str| icons.get(name).copied();
    let tile = Tile {
        icon: icon("terrain"),
        color: type_color(AssetType::Scene),
    };
    header(ui, tile).say(ui, &info.name, "Streamed world");
    ui.add_space(4.0);

    let zones = match info.current_zone {
        Some(zone) => format!("{}, now in zone {zone}", info.zone_count),
        None => info.zone_count.to_string(),
    };
    let of = |now: usize, all: usize| format!("{now} of {all}");
    let (worst, worst_unit) = match info.worst_ms {
        Some(ms) => (format_number(ms, 2, 2), "ms"),
        None => ("Not measured yet".to_string(), ""),
    };
    let chunks = of(info.chunks_resident, info.chunks_total);
    // What each row is called, its value and unit, and what it means.
    let rows = [
        (
            "Cell size",
            format_number(info.cell_size, 1, 3),
            "m",
            "How long each side of a cell of the world is.",
        ),
        (
            "Detailed cells",
            of(info.cells_shown, info.cells_total),
            "",
            "The cells near the camera, which are shown in full detail.",
        ),
        (
            "Collision loaded",
            chunks,
            "",
            "The pieces of the collision that are loaded now.",
        ),
        ("Zones", zones, "", "The zones of the world."),
        (
            "Loading now",
            info.in_flight.to_string(),
            "",
            "The pieces that are being read from the disk.",
        ),
        (
            "Waiting to show",
            info.ready.to_string(),
            "",
            "The pieces that are read and not yet in the scene.",
        ),
        (
            "Slowest load",
            worst,
            worst_unit,
            "The most time that loading took in one frame.",
        ),
    ];
    rows_area(ui, None, |ui| {
        if let Some(landscape) = landscape {
            landscape_section(ui, landscape, assets, icons, keymap);
        }
        // Nobody sets anything there.
        let information = Bar {
            is_open: false,
            ..Bar::new(None, "Information")
        };
        section(ui, information, |ui| {
            for (label, value, unit, help) in rows {
                help_row(ui, label, help, |ui| match unit {
                    "" => {
                        let room = slot(ui, ui.available());
                        let family = match value.contains(char::is_alphabetic) {
                            true => FontFamily::Ui,
                            false => FontFamily::Mono,
                        };
                        read_out(ui, room, &[Piece::new(&value, family, text)], &value);
                    }
                    unit => number_slot(ui, ui.available(), &value, unit),
                });
            }
        });
    });
}

// ── Section / row helpers ────────────────────────────────────────────────

/// What the menu of a component's bar has.
#[derive(Default)]
struct ComponentMenu<'a> {
    /// The key of its help, for one that has any.
    help: Option<&'a str>,
    removable: bool,
    /// Why it cannot be removed now, although it is `removable`.
    why_kept: Option<&'static str>,
    /// What it does with the values.
    values: Option<ValuesMenu>,
}

/// What the menu of a component does with its values, and why it cannot: `None` if it can.
#[derive(Clone, Copy)]
enum ValuesMenu {
    Edit {
        no_reset: Option<&'static str>,
        no_copy: Option<&'static str>,
        no_paste: Option<&'static str>,
    },
    /// While the game runs: they are pasted after it.
    Live { no_copy: Option<&'static str> },
}

/// What was chosen in the menu of a bar, which its button and a right-click open.
#[derive(Clone, Copy, PartialEq)]
enum Chosen {
    Help,
    Remove,
    Reset,
    Copy,
    Paste,
}

/// A link leads to a field of this component, or to all of it: its section opens, and comes
/// into view.
fn open_if_asked(ui: &mut Ui, panel: &InspectorPanel, key: &str, title: &str) {
    let asked = panel.goes_to.as_ref();
    if asked.is_some_and(|(component, _)| &**component == key) {
        Bar::open(ui, title);
        let size = Vec2::new(ui.available().width(), 4.0 * BAR_H);
        ui.scroll_to(Rect::from_min_size(ui.cursor(), size));
    }
}

/// The section of a component: its bar has a menu.
fn component_section(
    ui: &mut Ui,
    bar: Bar<'_>,
    menu: ComponentMenu<'_>,
    body: impl FnOnce(&mut Ui),
) -> Option<Chosen> {
    let title = bar.title;
    let section = bar.show(ui);
    let mut chosen = None;
    let at = section.opens_menu(ui);
    context_menu_at(ui, ("inspector_section_ctx", title), at, |ui| {
        ui.named(title, |ui| {
            chosen = section_menu(ui, menu).or(chosen);
        });
    });
    section.body(ui, body);
    chosen
}

/// The menu of a section: what can be done with the values of the component, the way to
/// take it away, and its help.
fn section_menu(ui: &mut Ui, menu: ComponentMenu<'_>) -> Option<Chosen> {
    let ComponentMenu {
        help,
        removable,
        why_kept,
        values,
    } = menu;
    let mut chosen = None;
    let items = match values {
        Some(ValuesMenu::Edit {
            no_reset,
            no_copy,
            no_paste,
        }) => vec![
            ("Reset to Defaults", no_reset, Chosen::Reset),
            ("Copy Values", no_copy, Chosen::Copy),
            ("Paste Values", no_paste, Chosen::Paste),
        ],
        Some(ValuesMenu::Live { no_copy }) => vec![("Copy Live Values", no_copy, Chosen::Copy)],
        None => Vec::new(),
    };
    for (label, why, does) in items {
        if ui.menu_item_blocked(label, None, why) {
            chosen = Some(does);
        }
    }
    if let Some(key) = help {
        if values.is_some() {
            ui.separator();
        }
        if ui.menu_item_shortcut("Component Help", key, true) {
            chosen = Some(Chosen::Help);
        }
    }
    if removable {
        if help.is_some() || values.is_some() {
            ui.separator();
        }
        if ui.menu_item_danger("Remove Component", None, why_kept) {
            chosen = Some(Chosen::Remove);
        }
    }
    chosen
}

/// A row that is no field of a component: its label, then what `value` draws.
pub(super) fn property_row<R>(ui: &mut Ui, label: &str, value: impl FnOnce(&mut Ui) -> R) -> R {
    help_row(ui, label, "", value)
}

/// The same, with what the row is for in the tooltip of its label.
pub(super) fn help_row<R>(
    ui: &mut Ui,
    label: &str,
    help: &str,
    value: impl FnOnce(&mut Ui) -> R,
) -> R {
    row_with_room(ui, label, help, 0.0, value)
}

/// The same for a value that needs a room as wide as `least`: if there is less beside the
/// label, the value is below it.
pub(super) fn row_with_room<R>(
    ui: &mut Ui,
    label: &str,
    help: &str,
    least: f32,
    value: impl FnOnce(&mut Ui) -> R,
) -> R {
    let width = ui.available_size().x;
    let beside = label_width(width);
    // As `rows::line` does it for numbers side by side.
    let above = match width - beside - END_W < least {
        true => LABEL_ABOVE_H,
        false => 0.0,
    };
    let all = ui.allocate(Vec2::new(width, above + FIELD_H));
    let line = Rect::from_min_max(Pos2::new(all.min.x, all.min.y + above), all.max);
    let (start, label_w, name_y) = match above > 0.0 {
        true => (0.0, width - END_W, all.min.y + above - FIELD_H + 2.0),
        false => (beside, beside, all.min.y),
    };
    let name = Rect::from_min_size(Pos2::new(all.min.x, name_y), Vec2::new(width, FIELD_H));
    let text = LabelOf {
        text: label,
        help,
        ..Default::default()
    };
    draw_label(ui, name, all, text, label_w);
    let room = Rect::from_min_max(
        Pos2::new(line.min.x + start, line.min.y),
        Pos2::new((line.max.x - END_W).max(line.min.x + start), line.max.y),
    );
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 4.0,
    };
    let id = ui.alloc_id(("row", label));
    let across = Direction::LeftToRight;
    // The row is its value: `Rigid Body/Mass`.
    ui.named_field(label, |ui| ui.run_at(room, across, id, options, value).0)
}

/// A switch as the value of a row. Returns whether it was clicked.
fn row_checkbox(ui: &mut Ui, on: &mut bool, mixed: bool) -> bool {
    center_checkbox(ui);
    Checkbox::new(on, "").mixed(mixed).show(ui).clicked
}

/// Text as a row's value, on the line of the row's label. A button may
/// follow it.
fn row_text(ui: &mut Ui, text: &str, color: Option<Color>) {
    let at = ui.cursor();
    ui.set_cursor(Pos2::new(at.x, at.y + 4.0));
    let color = color.unwrap_or(ui.style().palette.text);
    Label::new(text).color(color).show(ui);
    ui.set_cursor(Pos2::new(ui.cursor().x, at.y));
}

/// A path as a row's value. One that does not fit loses its folders, not the
/// file name, and shows whole in a tooltip.
fn row_path(ui: &mut Ui, path: &str) {
    let (font, room) = (ui.style().fonts.body, ui.available_size().x);
    let shown = cut_path(ui, path, font, room);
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
    /// Why all of it is only to read: it is of a game that runs.
    fixed: Option<&'static str>,
    icons: &'a HashMap<String, TextureId>,
    /// That of [`Action::COMPONENT_HELP`].
    help_key: String,
    /// What the panel is searched for.
    search: String,
    graph_editors: &'a HashMap<String, GraphEditorState>,
    input: &'a InputActionSet,
    /// The first of them, whose values the rows show.
    entity: Entity,
    ids: &'a [Uuid],
    targets: Targets<'a>,
    /// Which part of an instance each of them is.
    parts: Vec<Option<ShownPart>>,
    /// What somebody changed of them while the game runs.
    was: Vec<WasBefore>,
}

struct ShownPart {
    root: Entity,
    at: Vec<Uuid>,
    /// What is different about it, as far as the prefab has a place for that.
    changes: Vec<Override>,
}

impl ShownPart {
    /// `None` also for a part of one whose prefab is missing.
    fn of(scene: SceneView<'_>, entity: Entity) -> Option<Self> {
        let (root, at) = part_of(scene.world(), entity)?;
        let instance = scene.get::<&Instance>(root).ok()?;
        instance.base.as_ref()?;
        let changes = instance.used_at(&at);
        Some(Self { root, at, changes })
    }

    fn changes_of<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a Override> {
        let all = self.changes.iter();
        all.filter(move |it| matches!(&it.part, Part::Component(it) if it == key))
    }
}

impl Shown<'_> {
    fn icon(&self, name: &str) -> Option<TextureId> {
        self.icons.get(name).copied()
    }

    /// Where the arrows in the rows of the component `key` lead.
    fn back_of(&self, key: &str) -> Back {
        let of_prefab = |part: &ShownPart| {
            let instance = self.scene.get::<&Instance>(part.root).ok()?;
            let own = part.changes_of(key);
            Some(OfPrefab {
                value: (instance.base.as_ref()?.part(&part.at)?.component(key)?).clone(),
                own: own.map(|it| without_case(&it.path).to_vec()).collect(),
                is_place: part.at.is_empty() && key == TRANSFORM,
            })
        };
        let each = self.parts.iter();
        let each = each.filter_map(|part| of_prefab(part.as_ref()?));
        let prefabs: Vec<OfPrefab> = each.collect();
        match prefabs.len() {
            0 if self.parts.iter().all(Option::is_none) => Back::ToDefault,
            // Not of a component that its prefab does not have.
            0 => Back::Nowhere,
            some if some == self.parts.len() => Back::ToPrefab(prefabs.into()),
            _ => Back::Nowhere,
        }
    }

    /// How many values somebody changed while the game runs. The axes of a position and the parts
    /// of a color are one.
    fn changed_values(&self) -> usize {
        let mut all = Vec::new();
        for it in &self.was {
            let parts = it.path.iter().rev();
            let parts = parts.take_while(|step| matches!(step, Step::Index(_)));
            let whole = &it.path[..it.path.len() - parts.count()];
            let value = (it.id, &it.component, whole);
            if !all.contains(&value) {
                all.push(value);
            }
        }
        all.len()
    }

    /// What was in the component `key` before somebody changed it while the game runs.
    fn was_of(&self, key: &str) -> Vec<Was> {
        let mut all: Vec<(Was, usize)> = Vec::new();
        for it in self.was.iter().filter(|it| *it.component == *key) {
            match all.iter_mut().find(|(was, _)| was.path == it.path) {
                Some((was, count)) => {
                    was.old.take_if(|old| *old != it.old);
                    *count += 1;
                }
                None => {
                    let (path, old) = (it.path.clone(), Some(it.old.clone()));
                    all.push((Was { path, old }, 1));
                }
            }
        }
        // Those that nobody changed have the value of now, which is another one.
        let count_of_all = self.ids.len();
        let all = all.into_iter().map(|(was, count)| Was {
            old: was.old.filter(|_| count == count_of_all),
            ..was
        });
        all.collect()
    }

    /// Whether something in the rows of this component is not as in the prefab.
    fn is_changed(&self, ty: &Type) -> bool {
        let is_shown = |it: &Override| match it.path.first() {
            Some(Step::Field(key)) => {
                let field = ty.fields().iter().find(|field| field.key == *key);
                !field.is_some_and(is_hidden)
            }
            _ => true,
        };
        let mut parts = self.parts.iter().flatten();
        parts.any(|part| part.changes_of(&ty.key).any(is_shown))
    }

    /// The prefab that the first of them is an instance of, also one inside another.
    fn instance_of(&self) -> Option<String> {
        let (root, at) = part_of(self.scene.world(), self.entity)?;
        let instance = self.scene.get::<&Instance>(root).ok()?;
        let prefab = match &at[..] {
            [] => &*instance.link.prefab,
            at => instance.prefab_at(at)?.0,
        };
        Some(asset_name(prefab).to_string())
    }

    /// If the name of the first one is not that of its prefab: the instance, the change, and
    /// the name there.
    fn name_change(&self) -> Option<(Uuid, &Override, Value)> {
        let part = self.parts.first()?.as_ref()?;
        let change = part.changes.iter().find(|it| it.part == Part::Name)?;
        let instance = self.scene.get::<&Instance>(part.root).ok()?;
        let name = instance.base.as_ref()?.part(&part.at)?.name.clone();
        Some((self.scene.id_of(part.root)?, change, Value::Text(name)))
    }

    fn is_one(&self) -> bool {
        self.targets.entities.len() == 1
    }

    /// Whether some of them have it, and whether all do.
    fn have(&self, has: impl Fn(Entity) -> bool) -> (bool, bool) {
        let count = self.targets.entities.iter().filter(|it| has(**it)).count();
        (count > 0, count == self.targets.entities.len())
    }
}

fn render_components(
    ui: &mut Ui,
    panel: &mut InspectorPanel,
    shown: &Shown<'_>,
    assets: &mut AssetBrowserPanel,
) {
    let scene = shown.scene;
    // Those that only some of them have.
    let mut left_out = Vec::new();
    for component in shown.targets.registry.iter() {
        let (some, all) = shown.have(|entity| component.is_in(scene.world(), entity));
        if some && !all {
            left_out.push(label_of(&component.ty.key));
        }
        if !all {
            continue;
        }
        let entities = shown.targets.entities.iter();
        let values = entities.filter_map(|it| component.read(scene.world(), *it));
        let values: Vec<Value> = values.collect();
        let (ty, key) = (component.ty, &component.ty.key);
        let title = label_of(key);
        let all = is_asked_for(panel, ty, &title);
        refresh_variables(panel, shown, ty, &values);
        let Some(mut fields) = shown_fields(panel, shown, ty, &title, &values, false) else {
            continue;
        };
        in_groups(&mut fields);
        let back = shown.back_of(key);
        let bar = Bar {
            is_changed: shown.is_changed(ty),
            mark: &shown.search,
            more: Some(shown.icon("more")),
            ..Bar::new(shown.icon(icon_of(key)), &title)
        };
        let menu = ComponentMenu {
            help: Some(&shown.help_key),
            removable: true,
            why_kept: shown.targets.why_kept(key),
            values: Some(values_menu(panel, shown, ty, &values, &back)),
        };
        let top = ui.cursor();
        open_if_asked(ui, panel, key, &title);
        let chosen = component_section(ui, bar, menu, |ui| {
            if let Some(entity) = note_strips(ui, shown, &notes_of_all(key, panel, shown)) {
                panel.request = Some(InspectorRequest::Select(entity));
            }
            if component.is::<ParticleEffect>() && all {
                preset_row(ui, panel, shown);
            }
            component_rows(
                ui, panel, shown, assets, key, &fields, &values, &back, false,
            );
            if all {
                extra_rows(ui, panel, shown, component, &values);
            }
        });
        let whole = |value: &Value| vec![(Vec::new(), value.clone())];
        let names = shown.targets.names();
        match chosen {
            Some(Chosen::Remove) => panel.edits.extend(shown.targets.remove(key)),
            Some(Chosen::Reset) => {
                let what = format!("Reset {title} of {names}");
                let new = whole(&ty.default_value());
                panel.edits.push(shown.targets.set_all(key, new, what));
            }
            Some(Chosen::Copy) => {
                panel.copied = component
                    .read_known(scene.world(), shown.entity)
                    .map(|it| (key.clone(), it))
            }
            Some(Chosen::Paste) => {
                if let Some((_, copied)) = &panel.copied {
                    let what = format!("Paste Values of {title} to {names}");
                    let edit = shown.targets.set_all(key, whole(copied), what);
                    panel.edits.push(edit);
                }
            }
            Some(Chosen::Help) | None => {}
        }
        after_section(ui, panel, key, top, chosen);
    }
    other_sections(ui, panel, shown, left_out, false);
}

/// Rows that are outside the component schema in both modes.
fn extra_rows(
    ui: &mut Ui,
    panel: &mut InspectorPanel,
    shown: &Shown<'_>,
    component: &ComponentType,
    values: &[Value],
) {
    unknown_fields(ui, component.ty, values);
    if !component.is::<Collider>() {
        return;
    }
    let is_drawn = |entity: Entity| {
        let collider = shown.scene.get::<&Collider>(entity);
        collider.is_ok_and(|collider| collider.debug_draw_visible)
    };
    let (some, all) = shown.have(is_drawn);
    let mut now = all;
    let clicked = property_row(ui, "Debug draw", |ui| {
        row_checkbox(ui, &mut now, some && !all)
    });
    if clicked {
        for &entity in shown.targets.entities {
            let change = PictureChange::ColliderLines(now);
            panel.edits.change_picture(entity, change);
        }
    }
}

fn other_sections(
    ui: &mut Ui,
    panel: &mut InspectorPanel,
    shown: &Shown<'_>,
    mut left_out: Vec<String>,
    playing: bool,
) {
    let scene = shown.scene;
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
            kept_component(ui, panel, shown, key, is_same.then_some(value), playing);
        } else {
            left_out.push(label_of(key));
        }
    }
    if !left_out.is_empty() {
        let text = format!("Only on some: {}", left_out.join(", "));
        let style = ui.style();
        let (font, dim) = (style.fonts.body, style.palette.text_secondary);
        let width = ui.available_size().x;
        let wrap = Some(width - BODY_X - MARGIN);
        let height = ui.painter().measure_text(&text, font, wrap).y;
        let at = ui.allocate(Vec2::new(width, height + 8.0)).min;
        let at = Pos2::new(at.x + BODY_X, at.y + 4.0);
        ui.painter().text(at, &text, font, dim, wrap);
    }
    if !shown.is_one() {
        return;
    }
    let animated = panel.matches_filter("Animation");
    if animated || panel.matches_filter("Skeleton") || panel.matches_filter("Bones") {
        show_skeleton(ui, panel, shown);
    }
    if animated || panel.matches_filter("Animation Player") || panel.matches_filter("Clip") {
        show_animation_player(ui, panel, shown);
    }
}

/// What the menu of the component `ty` can do with these values, one of each object.
fn values_menu(
    panel: &InspectorPanel,
    shown: &Shown<'_>,
    ty: &Type,
    values: &[Value],
    back: &Back,
) -> ValuesMenu {
    // A reset leaves each object what this build does not know of it.
    let is_default = |(entity, value): (&Entity, &Value)| {
        let mut default = ty.default_value();
        KeptData::put_back(shown.scene.world(), *entity, &ty.key, &mut default);
        *value == default
    };
    let mut each = shown.targets.entities.iter().zip(values);
    let is_copied = |(key, _): &(schema::Name, Value)| *key == ty.key;
    ValuesMenu::Edit {
        no_reset: match back {
            Back::ToDefault if each.all(is_default) => Some("All of it is as in a new one"),
            Back::ToDefault => None,
            _ => Some("It follows its prefab: the arrows of the rows lead back to that"),
        },
        no_copy: cannot_copy(values),
        no_paste: match &panel.copied {
            Some(copied) if is_copied(copied) => None,
            Some(_) => Some("The values that were copied are of another component"),
            None => Some("Copy the values of such a component first"),
        },
    }
}

/// Why the values of several objects are not one thing to copy.
fn cannot_copy(values: &[Value]) -> Option<&'static str> {
    let first = values.first();
    match values.iter().all(|it| Some(it) == first) {
        true => None,
        false => Some("They do not have the same values. Select one entity"),
    }
}

/// Notes that the pointer is in the section of the component `key`, which began at `top`, if
/// it is in none of its fields. Opens its help if that was chosen.
fn after_section(
    ui: &Ui,
    panel: &mut InspectorPanel,
    key: &schema::Name,
    top: Pos2,
    chosen: Option<Chosen>,
) {
    if chosen == Some(Chosen::Help) {
        panel.help.show(key.clone(), &[]);
    }
    if panel.pointed.is_none() && is_pointed(ui, top) {
        panel.pointed = Some((key.clone(), Vec::new()));
    }
}

/// What the game does with one component right now.
struct Live<'a> {
    ty: &'a Type,
    title: String,
    fields: Vec<&'a Field>,
    values: Vec<Value>,
}

/// The components while the game runs: what the game does with them first, under one
/// title, then what they are set to, in the rows and the places that they have while the
/// game does not run. Values can be changed until Stop, but not if they are `Shown::fixed`.
fn running_components(
    ui: &mut Ui,
    panel: &mut InspectorPanel,
    shown: &Shown<'_>,
    assets: &mut AssetBrowserPanel,
    paused: bool,
) {
    let scene = shown.scene;
    let objects = SceneObjects::new(shown.scene, shown.targets.registry, shown.icons);
    let mut all = Vec::new();
    let mut lives = Vec::new();
    let mut left_out = Vec::new();
    for component in shown.targets.registry.iter() {
        let all_of = |read: &dyn Fn(Entity) -> Option<Value>| {
            let values = shown.targets.entities.iter().map(|it| read(*it));
            values.collect::<Option<Vec<Value>>>()
        };
        let Some(values) = all_of(&|it| component.read(scene.world(), it)) else {
            if !shown.is_one() && shown.have(|it| component.is_in(scene.world(), it)).0 {
                left_out.push(label_of(&component.ty.key));
            }
            continue;
        };
        let live = all_of(&|it| component.live(scene.world(), it).map(Value::Struct));
        let live = live.unwrap_or_default();
        let title = label_of(&component.ty.key);
        refresh_variables(panel, shown, component.ty, &values);
        let fields = shown_fields(panel, shown, component.ty, &title, &live, true);
        let fields = fields.unwrap_or_default();
        if !fields.is_empty() && !live.is_empty() {
            let mut fields = fields;
            fields.sort_by_key(|it| live_place(it));
            lives.push(Live {
                ty: component.ty,
                title: title.clone(),
                fields,
                values: live,
            });
        }
        if let Some(saved) = shown_fields(panel, shown, component.ty, &title, &values, false) {
            all.push((component, title, saved, values));
        }
    }
    // What it is doing is at the top, whatever components were before that one.
    lives.sort_by_key(|live| live.fields.first().map(|it| live_place(it)));
    if !lives.is_empty() {
        // The same section in both: it stays open or closed.
        let shows_all = shows_all_live(ui);
        let more = live_more(shown, &lives).map(|more| match shows_all {
            true => "Show fewer".to_string(),
            false => format!("Show {more} more"),
        });
        let bar = Bar {
            name: LIVE,
            id: Some(Id::new("inspector live")),
            button: more.as_deref(),
            stays: true,
            ..Bar::new(None, if paused { PAUSED } else { LIVE })
        };
        let bar = bar.show(ui);
        if bar.is_asked {
            let memory = &mut ui.ctx_mut().memory;
            memory.data_insert(Id::new(ALL_LIVE), !shows_all);
            if shows_all {
                // What can be changed comes up below the few that are left.
                bar.show_all(ui);
            }
        }
        bar.body(ui, |ui| {
            live_section(ui, panel, shown, &objects, &mut lives, paused)
        });
    }
    for (component, title, mut fields, values) in all {
        let ty = component.ty;
        let Some((value, others)) = values.split_first() else {
            return;
        };
        let key = &ty.key;
        in_groups(&mut fields);
        let say = || summary(&objects, &fields, &values);
        let bar = Bar {
            is_changed: shown.is_changed(ty),
            summary: Some(&say),
            mark: &shown.search,
            more: Some(shown.icon("more")),
            ..Bar::new(shown.icon(icon_of(key)), &title)
        };
        // What the game itself has found can be kept, too.
        let menu = ComponentMenu {
            help: Some(&shown.help_key),
            values: Some(ValuesMenu::Live {
                no_copy: cannot_copy(&values),
            }),
            ..Default::default()
        };
        let top = ui.cursor();
        open_if_asked(ui, panel, key, &title);
        let chosen = component_section(ui, bar, menu, |ui| {
            // What the rows say while the game does not run is true now, too.
            if let Some(entity) = note_strips(ui, shown, &notes_of_all(key, panel, shown)) {
                panel.request = Some(InspectorRequest::Select(entity));
            }
            let whole = is_asked_for(panel, ty, &title);
            if shown.fixed.is_none() {
                if whole && component.is::<ParticleEffect>() {
                    preset_row(ui, panel, shown);
                }
                if key == GRAPH_RUNNER {
                    note_strips(ui, shown, &[Note::Dim(STARTS_AGAIN)]);
                }
                let back = shown.back_of(key);
                component_rows(ui, panel, shown, assets, key, &fields, &values, &back, true);
            } else {
                let mut rows = ReadRows::new(&objects, others);
                rows.help_key = &shown.help_key;
                rows.mark = &shown.search;
                rows.is_moving = key == TRANSFORM && !paused;
                rows.pictures = Some(Pictures {
                    assets: &mut *assets,
                    icons: shown.icons,
                });
                let mut group = "";
                for &field in &fields {
                    if field.group != group {
                        group = &field.group;
                        group_label(ui, group);
                    }
                    let now = value.field(&field.key);
                    let top = ui.cursor();
                    match rows_of(key, field) {
                        RowsOf::Materials => {
                            let all = materials_of(shown, field, &values);
                            read_materials(ui, &mut rows, field, &all);
                        }
                        RowsOf::Variables if have_several_graphs(&values) => several_graphs(ui),
                        RowsOf::Variables => {
                            let all: Vec<_> =
                                values.iter().map(|it| it.field(&field.key)).collect();
                            read_object_values(ui, &mut rows, &panel.variables.list, &all);
                        }
                        RowsOf::Field => rows.field(ui, field, now),
                    }
                    if is_pointed(ui, top) {
                        let path = path_in(field, rows.pointed.take());
                        panel.pointed = Some((key.clone(), path));
                    }
                }
            }
            if whole {
                extra_rows(ui, panel, shown, component, &values);
            }
        });
        if chosen == Some(Chosen::Copy) {
            panel.copied = component
                .read_known(scene.world(), shown.entity)
                .map(|it| (key.clone(), it));
        }
        after_section(ui, panel, key, top, chosen);
    }
    other_sections(ui, panel, shown, left_out, true);
}

/// Where a value of the game is in the list: how somebody moves is what most look for, and then
/// what it is doing, before how much.
fn live_place(field: &Field) -> usize {
    const FIRST: [&str; 3] = ["grounded", "horizontal_speed", "velocity"];
    let first = FIRST.iter().position(|key| *key == &*field.key);
    first.unwrap_or(FIRST.len() + usize::from(field.kind != Kind::Bool))
}

/// What the game does with the components, of which the first rows are enough for most: what
/// can be changed is below them, and should be in view.
fn live_section(
    ui: &mut Ui,
    panel: &mut InspectorPanel,
    shown: &Shown<'_>,
    objects: &SceneObjects<'_>,
    lives: &mut Vec<Live<'_>>,
    paused: bool,
) {
    if live_more(shown, lives).is_some() && !shows_all_live(ui) {
        let mut room = FIRST_LIVE;
        for live in lives.iter_mut() {
            live.fields.truncate(room);
            room -= live.fields.len();
        }
        lives.retain(|live| !live.fields.is_empty());
    }
    // Which component it is of, where there are several.
    let has_titles = lives.len() > 1;
    for live in lives.iter() {
        if has_titles {
            whole_row(ui, |ui| group_label(ui, &live.title));
        }
        live_rows(ui, panel, shown, objects, live, paused);
    }
}

/// So many rows of the live block are there at first.
const FIRST_LIVE: usize = 3;
const ALL_LIVE: &str = "inspector live rows";

fn shows_all_live(ui: &mut Ui) -> bool {
    // What nobody asks for to be kept is forgotten after some frames.
    let all = ui.ctx_mut().memory.data_get_mut(Id::new(ALL_LIVE));
    all.copied().unwrap_or(false)
}

/// How many more rows the live block has than it shows at first. What somebody searched for is
/// there always.
fn live_more(shown: &Shown<'_>, lives: &[Live<'_>]) -> Option<usize> {
    let count: usize = lives.iter().map(|live| live.fields.len()).sum();
    let more = count.checked_sub(FIRST_LIVE).filter(|more| *more > 0);
    more.filter(|_| shown.search.is_empty())
}

/// The values of one component in the live block.
fn live_rows(
    ui: &mut Ui,
    panel: &mut InspectorPanel,
    shown: &Shown<'_>,
    objects: &SceneObjects<'_>,
    live: &Live<'_>,
    paused: bool,
) {
    let Some((value, others)) = live.values.split_first() else {
        return;
    };
    let start = ui.cursor();
    let mut rows = ReadRows::new(objects, others);
    rows.help_key = &shown.help_key;
    rows.mark = &shown.search;
    rows.is_live = true;
    // At rest its numbers have the decimals that their fields have.
    rows.is_moving = !paused;
    ui.named(&live.title, |ui| {
        for field in &live.fields {
            rows.field(ui, field, value.field(&field.key));
        }
    });
    let key = &live.ty.key;
    panel.pointed = panel
        .pointed
        .take()
        .or(rows.pointed.map(|path| (key.clone(), path)));
    after_section(ui, panel, key, start, None);
}

/// Whether the search finds a field with this value, or one of those in it.
fn is_found(panel: &InspectorPanel, field: &Field, value: Option<&Value>) -> bool {
    let names = [&field_label(field), &*field.key, &*field.group];
    if names.iter().any(|name| panel.matches_filter(name)) {
        return true;
    }
    value.is_some_and(|value| is_found_in(panel, &field.kind, value))
}

/// Whether the search finds something that has a row of its own in this value.
fn is_found_in(panel: &InspectorPanel, kind: &Kind, value: &Value) -> bool {
    let fields = match (kind, value) {
        (_, Value::None) => return false,
        (Kind::Optional(inner), value) => return is_found_in(panel, inner, value),
        (Kind::List(item) | Kind::Array(item, _), Value::List(items)) => {
            return items.iter().any(|it| is_found_in(panel, item, it));
        }
        (Kind::Map(item), Value::Map(map)) => {
            let mut entries = map.iter();
            return entries
                .any(|(key, it)| panel.matches_filter(key) || is_found_in(panel, item, it));
        }
        (Kind::Type(ty), Value::Choice(key, _)) => {
            if panel.matches_filter(&label_of(key)) {
                return true;
            }
            let case = ty.cases().iter().find(|case| case.key == *key);
            case.map_or(&[][..], |case| &case.fields)
        }
        (Kind::Type(ty), _) => ty.fields(),
        _ => &[],
    };
    let mut fields = fields.iter().filter(|field| !field.is_flagged_hidden());
    fields.any(|field| is_found(panel, field, value.field(&field.key)))
}

/// What the rows of a field show, while it can be edited and while the game runs.
#[derive(PartialEq)]
enum RowsOf {
    Field,
    /// A slot for each material of the mesh.
    Materials,
    /// A value for each variable that the graph leaves to its objects.
    Variables,
}

fn rows_of(component: &str, field: &Field) -> RowsOf {
    match (component, &*field.key) {
        ("MeshRenderer", "material_paths") => RowsOf::Materials,
        ("GraphRunner", "values") => RowsOf::Variables,
        _ => RowsOf::Field,
    }
}

/// Where the pointer is in the rows of `field`: `inner` if that is about it. The rows of
/// its materials, for one, are of no field.
fn path_in(field: &Field, inner: Option<Vec<Step>>) -> Vec<Step> {
    let start = Step::Field(field.key.clone());
    let inner = inner.filter(|path| path.first() == Some(&start));
    inner.unwrap_or_else(|| vec![start])
}

fn have_several_graphs(values: &[Value]) -> bool {
    let mut graphs = values.iter().map(|value| value.field("graph"));
    let first = graphs.next();
    graphs.any(|graph| Some(graph) != first)
}

/// Says so in the place of the values.
fn several_graphs(ui: &mut Ui) {
    let text = "They have several graphs, each with its own values";
    let words = [word(text, ui.style().palette.text_secondary)];
    let room = ui.allocate(Vec2::new(ui.available_size().x, FIELD_H));
    ui.name_next("Values");
    read_out(ui, room, &words, text);
}

/// Looks up which variables the graph of the first of `values` leaves to its objects, if it
/// is a component that has one.
fn refresh_variables(panel: &mut InspectorPanel, shown: &Shown<'_>, ty: &Type, values: &[Value]) {
    if &*ty.key == "GraphRunner" {
        let graph = values.first().and_then(|value| value.field("graph"));
        let graph = graph.and_then(Value::as_text).unwrap_or_default();
        panel.variables.refresh(graph, shown.graph_editors);
    }
}

/// The ground from `top` to here, in this colour. It is below what was drawn since there were
/// `below` commands.
pub(super) fn ground(ui: &mut Ui, top: f32, below: usize, color: Color) {
    if ui.cursor().y <= top {
        return;
    }
    ui.add_space(4.0);
    let room = ui.available();
    let ground = Rect::from_min_max(
        Pos2::new(room.min.x, top),
        Pos2::new(room.max.x + ScrollArea::GUTTER, ui.cursor().y),
    );
    let content = ui.ctx_mut().paint.split_off(below);
    let palette = ui.style().palette;
    ui.painter().rect_filled(ground, 0.0, color);
    let from = ground.min;
    let to = Pos2::new(ground.max.x, from.y);
    ui.painter().line_segment(from, to, 1.0, palette.stroke);
    ui.ctx_mut().paint.extend(content);
}

/// Whether the search is for all of the component, and not for single rows of it.
fn is_asked_for(panel: &InspectorPanel, ty: &Type, title: &str) -> bool {
    let names = [title, &*ty.key, &*ty.group, other_names(&ty.key)];
    names.iter().any(|name| panel.matches_filter(name))
}

/// The fields of a component with these values that have rows: those that somebody asked
/// for, or all if that is the component. `None`: it is not shown. `live`: those that
/// only a running game has, and otherwise the others.
fn shown_fields<'a>(
    panel: &InspectorPanel,
    shown: &Shown<'_>,
    ty: &'a Type,
    title: &str,
    values: &[Value],
    live: bool,
) -> Option<Vec<&'a Field>> {
    let key = &ty.key;
    let all = is_asked_for(panel, ty, title);
    let has_effect = |field: &Field| {
        let mut values = values.iter();
        values.any(|value| !has_no_effect(key, &field.key, value, shown.scene))
    };
    let is_wanted = |field: &Field| {
        let mut values = values.iter();
        let has_variables = rows_of(key, field) == RowsOf::Variables;
        let mut variables = panel.variables.list.iter().filter(|_| has_variables);
        all || values.any(|value| is_found(panel, field, value.field(&field.key)))
            || variables.any(|it| panel.matches_filter(&it.label))
    };
    let fields = ty.fields().iter();
    let fields = fields.filter(|it| it.transient == live);
    let fields = fields.filter(|it| !it.is_flagged_hidden() && has_effect(it));
    let fields: Vec<_> = fields.filter(|field| is_wanted(field)).collect();
    (all || !fields.is_empty()).then_some(fields)
}

/// Says once for the whole panel what becomes of the `changed` values while the game runs, or
/// `fixed`, why there can be none: in the small line of the header, where the number of the
/// components is otherwise. It is what one has to know here, and so as large as the rows.
fn say_playing(ui: &mut Ui, line: Rect, fixed: Option<&str>, changed: usize) {
    let style = ui.style();
    let (font, color) = (style.fonts.body, style.palette.text);
    let (name, text) = match (fixed, changed) {
        (Some(OF_PROJECT), _) => ("read-only", "Can be changed after Stop".to_string()),
        (Some(_), _) => ("read-only", "Read only".to_string()),
        (None, 0) => ("playing", "Changes last until Stop".to_string()),
        (None, count) => (
            "playing",
            format!("{count} changed \u{b7} Stop asks what to keep"),
        ),
    };
    let mut painter = ui.painter();
    let shown = painter.elide(&text, font, line.width(), Elide::End);
    let high = painter.measure_text(&shown, font, None).y;
    let at = Pos2::new(line.min.x, (line.center().y - high * 0.5).round());
    let size = painter.text(at, &shown, font, color, None);
    let all = Rect::from_min_size(at, size);
    ui.name_next(name);
    let id = Id::new("inspector playing");
    ui.record(id, WidgetKind::Label, &text, all);
    if ui.contains_pointer(all) {
        let why = fixed.unwrap_or("Not in the scene yet\nStop asks which values to keep");
        // Beside the panel: the search and the first rows are right below.
        let panel = ui.clip_rect();
        Tooltip::new(why).beside(panel).show_for(ui, all);
    }
}

/// Above the rows of a component: why it does nothing, or where its values come from. What
/// is only to know is one strip, and each thing that is wrong has its own. Returns the
/// object that a button in them leads to, when it was clicked.
fn note_strips(ui: &mut Ui, shown: &Shown<'_>, notes: &[Note]) -> Option<Entity> {
    let text_of = |note: &Note| match note {
        Note::Dim(text) | Note::OfSky(text) | Note::Warning(text) => *text,
    };
    let is_dim = |note: &&Note| !matches!(note, Note::Warning(_));
    let dim: Vec<&str> = notes.iter().filter(is_dim).map(text_of).collect();
    let sky = match notes.iter().any(|note| matches!(note, Note::OfSky(_))) {
        true => sky::sky_entity(shown.scene.world()),
        false => None,
    };
    let mut leads_to = None;
    if !dim.is_empty() && note_strip(ui, None, &dim, sky.map(|_| "Select Sky")) {
        leads_to = sky;
    }
    for note in notes.iter().filter(|note| !is_dim(note)) {
        note_strip(ui, shown.icon("warning"), &[text_of(note)], None);
    }
    leads_to
}

/// Some lines without a box, with the sign of a warning if they are one, and below them a button if
/// they name a place to go to. They begin where the fields do, or where the labels do if they are
/// too long for that. Returns whether the button was clicked.
fn note_strip(
    ui: &mut Ui,
    warning: Option<TextureId>,
    lines: &[&str],
    button: Option<&str>,
) -> bool {
    const ICON: f32 = 16.0;
    const PAD: f32 = 6.0;
    let style = ui.style();
    let font = style.fonts.body;
    let color = match warning {
        Some(_) => style.palette.text,
        None => style.palette.text_secondary,
    };
    let width = ui.available_size().x;
    let of_icon = warning.map_or(0.0, |_| ICON + PAD);
    let start = note_start(ui, lines, of_icon);
    let room = (width - END_W - start - of_icon).max(1.0);
    let high = |line: &&str| ui.painter().measure_text(line, font, Some(room)).y;
    let heights: Vec<f32> = lines.iter().map(high).collect();
    let gaps = 2.0 * lines.len().saturating_sub(1) as f32;
    let text_h = (heights.iter().sum::<f32>() + gaps).max(of_icon.min(ICON));
    let button_h = button.map_or(0.0, |_| PAD + FIELD_H);
    let all = ui.allocate(Vec2::new(width, text_h + button_h + PAD));
    let left = all.min.x + start;
    let mut y = all.min.y + PAD * 0.5;
    if let Some(icon) = warning {
        let at = Pos2::new(left + ICON * 0.5, y + ICON * 0.5);
        paint_icon(ui, icon, at, ICON, own_colors(false));
    }
    for (line, height) in lines.iter().zip(heights) {
        let at = Pos2::new(left + of_icon, y);
        ui.painter().text(at, line, font, color, Some(room));
        let row = Rect::from_min_size(at, Vec2::new(room, height));
        // Called by what it says: a component can have several.
        let id = ui.alloc_id(("note", line));
        ui.record(id, WidgetKind::Label, line, row);
        y += height + 2.0;
    }
    let Some(label) = button else {
        return false;
    };
    let button = Button::new(label);
    let size = Vec2::new(button.desired_size(ui).x.ceil(), FIELD_H);
    let at = Pos2::new(left + of_icon, all.max.y - PAD * 0.5 - FIELD_H);
    let at = Rect::from_min_size(at, size);
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    let id = ui.alloc_id(("note button", label));
    let (is_clicked, _) = ui.run_at(at, Direction::LeftToRight, id, options, |ui| {
        button.at(at).show(ui).clicked
    });
    is_clicked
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
    playing: bool,
) {
    let title = label_of(key);
    if !panel.matches_filter(&title) && !panel.matches_filter(key) {
        return;
    }
    let why = match shown.targets.registry.get(key) {
        Some(_) => "This build cannot read it",
        None => "This build does not know it",
    };
    let mut bar = Bar::new(shown.icon("file"), &title);
    let body = |ui: &mut Ui| {
        crusty_gui::widgets::Note::new(why).warning().show(ui);
        let dim = ui.style().palette.text_secondary;
        let stays = "It does nothing, and stays in the file of the scene as it is";
        Label::new(stays).color(dim).show(ui);
        if let Some(Value::Raw(text)) = value {
            property_row(ui, "In the file", |ui| row_path(ui, text));
        }
    };
    if playing {
        section(ui, bar, body);
    } else {
        bar.more = Some(shown.icon("more"));
        let menu = ComponentMenu {
            removable: true,
            ..Default::default()
        };
        if component_section(ui, bar, menu, body) == Some(Chosen::Remove) {
            panel.edits.extend(shown.targets.remove(key));
        }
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
    back: &Back,
    is_playing: bool,
) {
    let Some((value, others)) = values.split_first() else {
        return;
    };
    let objects = SceneObjects::new(shown.scene, shown.targets.registry, shown.icons);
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
    rows.input = Some(shown.input);
    rows.help_key = &shown.help_key;
    rows.mark = &shown.search;
    rows.others = Cow::Borrowed(others);
    rows.back = back.clone();
    rows.was = shown.was_of(key);
    rows.is_playing = is_playing;
    let goes_to = panel.goes_to.take_if(|(component, _)| component == key);
    rows.goes_to = goes_to.map(|(_, path)| path);
    let mut pointed = None;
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
        let top = ui.cursor();
        match rows_of(key, field) {
            RowsOf::Materials => {
                let all = materials_of(shown, field, values);
                requests.extend(material_rows(ui, &mut rows, field, &all));
            }
            RowsOf::Variables if have_several_graphs(values) => several_graphs(ui),
            RowsOf::Variables => {
                let all: Vec<_> = values.iter().map(|it| it.field(&field.key)).collect();
                let variables = &panel.variables.list;
                requests.extend(object_value_rows(ui, &mut rows, variables, field, &all));
            }
            RowsOf::Field => {
                rows.field(ui, &field_label(field), field, now);
                requests.extend(rows.take());
            }
        }
        if is_pointed(ui, top) {
            pointed = Some((key.clone(), path_in(field, rows.pointed.take())));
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
    if pointed.is_some() {
        panel.pointed = pointed;
    }
    if let Some(pick) = panel.object_pick.as_mut().filter(|_| is_drawn) {
        pick.is_drawn = true;
    }
    for (at, request) in requests.into_iter().enumerate() {
        match request {
            Request::Edit(edit) => {
                let each = std::iter::once(edit.after).chain(edit.others);
                let command = shown.targets.set_each(key, edit.path, each.collect());
                let command = command.map(|it| it.turned(edit.turn));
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
            Request::OpenInputSettings(link) => {
                panel.request = Some(InspectorRequest::OpenInputSettings(link));
            }
            Request::ToPrefab(path) => {
                if let Back::ToPrefab(prefabs) = back {
                    let each = prefabs.iter().map(|it| it.value.at(&path).cloned());
                    let command = shown
                        .targets
                        .set_as_in_prefab(key, path.clone(), each.collect());
                    panel.edits.extend(command);
                    panel.object_pick = None;
                }
            }
        }
    }
}

fn edit_name(ui: &mut Ui, rect: Rect, panel: &mut InspectorPanel, shown: &Shown<'_>) {
    let Ok(name) = shown.scene.get::<&Name>(shown.entity) else {
        return;
    };
    let mut now = name.0.clone();
    let id = Id::new("inspector name").with(panel.epoch);
    let id = id.with(shown.ids[0]);
    let mut rect = rect;
    if let Some((root, change, of_prefab)) = shown.name_change() {
        let end = End::Prefab {
            value: Some(&of_prefab),
            is_same: name.0 == of_prefab.as_text().unwrap_or_default(),
            is_one: true,
        };
        if ui.named("Name", |ui| end.show(ui, id, rect, shown.icons)) {
            let revert = InstanceEdit::Revert(root, vec![Target::of(change)]);
            panel.instance_edit = Some(revert);
        }
        rect.max.x -= END_W;
    }
    let edit = TextEdit::new(&mut now).id(id).width(rect.width());
    let edit = edit.height(rect.height()).fill(ui.style().palette.input);
    let options = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    ui.run_at(rect, Direction::TopDown, id.with("line"), options, |ui| {
        ui.named("Name", |ui| {
            ui.name_next("Name");
            edit.show_full(ui)
        });
    });
    if now != name.0 {
        panel.edits.push(ChangeCommand::rename(shown.ids[0], now));
    }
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

    /// Whether it shows the same everywhere.
    fn is_as(&self, other: &Self) -> bool {
        let count = self.count().max(other.count());
        (0..count).all(|place| self.shown(place) == other.shown(place))
    }

    /// The list with what `prefab` has at `place`: that one itself once nothing differs.
    /// `None` if there is no such list: one that names nothing has the materials of the mesh
    /// in all slots.
    fn slot_as_in(&self, place: usize, prefab: &Self) -> Option<Value> {
        let new = self.with(place, Some(Value::Text(prefab.shown(place).into())));
        let now = Materials {
            list: Some(&new),
            own: self.own.clone(),
        };
        let count = self.count().max(prefab.count());
        // What is no path is shown as nothing, and must stay all the same.
        let unknown = |it: &Materials<'_>, slot: usize| {
            let value = it.list().get(slot).filter(|it| it.as_text().is_none());
            value.cloned()
        };
        let is_right = |it: &Materials<'_>| {
            (0..count).all(|slot| {
                let from = if slot == place { prefab } else { self };
                it.shown(slot) == from.shown(slot) && unknown(it, slot) == unknown(from, slot)
            })
        };
        if let Some(list) = prefab.list.filter(|_| is_right(prefab)) {
            return Some(list.clone());
        }
        is_right(&now).then_some(new)
    }

    /// The list with `new` at `place`. `None`: the one of the mesh.
    fn with(&self, place: usize, new: Option<Value>) -> Value {
        let own = || self.own.get(place).cloned().unwrap_or_default();
        let new = new.unwrap_or_else(|| Value::Text(own()));
        let slots = choose_material(self.list(), &self.own, place, new, self.count());
        Value::List(slots)
    }
}

/// `field` has the list in these values, one of each object.
fn materials_of<'a>(shown: &Shown<'_>, field: &Field, values: &'a [Value]) -> Vec<Materials<'a>> {
    let entities = shown.targets.entities.iter().zip(values);
    let all = entities.map(|(entity, value)| {
        let mesh = shown.scene.get::<&MeshRenderer>(*entity).ok();
        let own = mesh.as_ref().and_then(|it| it.own_materials());
        Materials {
            list: value.field(&field.key),
            own: own.unwrap_or_default().to_vec(),
        }
    });
    all.collect()
}

/// What a slot of the materials shows: while the object names none, that of the mesh.
pub(super) fn material_of<'a>(list: &'a [Value], own: &'a [String], place: usize) -> &'a str {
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

/// The label and the description of one of `count` slots, where `all` show the first of them. One
/// that nobody chose says where it is from, small in the slot.
fn material_slot(
    field: &Field,
    place: usize,
    count: usize,
    all: &[Materials<'_>],
) -> (String, Field) {
    let own = all.first().map_or("", |it| it.shown(place));
    let is_of_mesh = !own.is_empty() && all.iter().all(|it| it.is_own(place));
    let label = match count {
        1 => "Material".to_string(),
        _ => format!("Material {place}"),
    };
    let key = schema::Name::from(format!("material {place}"));
    let slot = Field {
        help: field.help.clone(),
        unit: if is_of_mesh { "From mesh" } else { "" }.into(),
        ..Field::new(key, Kind::Asset("material".into()), Value::Text(own.into()))
    };
    (label, slot)
}

/// The same slots, to read.
fn read_materials(ui: &mut Ui, rows: &mut ReadRows<'_>, field: &Field, all: &[Materials<'_>]) {
    let Some((first, others)) = all.split_first() else {
        return;
    };
    let count = all.iter().map(Materials::count).min().unwrap_or(0);
    for place in 0..count {
        let shown = |it: &Materials<'_>| Value::Text(it.shown(place).into());
        let (label, slot) = material_slot(field, place, count, all);
        rows.stand_in(ui, &label, &slot, &shown(first), others.iter().map(shown));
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
    let path = [Step::Field(field.key.clone())];
    let back = rows.back.clone();
    let prefabs = match &back {
        Back::ToPrefab(prefabs) => &prefabs[..],
        _ => &[],
    };
    let in_prefabs = all.iter().zip(prefabs);
    let in_prefabs = in_prefabs.map(|(it, prefab)| Materials {
        list: prefab.value.at(&path),
        own: it.own.clone(),
    });
    let in_prefabs: Vec<Materials<'_>> = in_prefabs.collect();
    let has_way_back = |place| {
        let mut each = all.iter().zip(&in_prefabs);
        each.all(|(it, prefab)| it.slot_as_in(place, prefab).is_some())
    };
    let was = std::mem::take(&mut rows.was);
    let mut request = None;
    for place in 0..count {
        let shown = |it: &Materials<'_>| Value::Text(it.shown(place).into());
        let (label, slot) = material_slot(field, place, count, all);
        let is_set = !all.iter().all(|it| it.is_own(place));
        let now = is_set.then(|| shown(first));
        let others_shown = others.iter().map(shown);
        let back = match prefabs {
            [] => back.clone(),
            // Where one slot has no way back, the list of changes has one for all of them.
            _ if !has_way_back(place) => Back::Nowhere,
            prefabs => {
                let each = all.iter().zip(&in_prefabs).zip(prefabs);
                let each = each.map(|((it, in_prefab), prefab)| {
                    let differs = it.shown(place) != in_prefab.shown(place);
                    let is_own = prefab.has_own(&path) && (differs || it.is_as(in_prefab));
                    OfPrefab::of_stand_in(&slot, shown(in_prefab), is_own)
                });
                Back::ToPrefab(each.collect())
            }
        };
        rows.was = was_in_slot(&was, &path, place, &slot, first);
        for asked in rows.stand_in(ui, &label, &slot, now.as_ref(), others_shown, back) {
            let mut new = match asked {
                Request::Edit(edit) => {
                    let each = std::iter::once(edit.after).chain(edit.others);
                    let each = all.iter().zip(each).map(|(it, new)| it.with(place, new));
                    each.collect::<Vec<_>>()
                }
                Request::ToPrefab(_) => {
                    let each = all.iter().zip(&in_prefabs);
                    let each = each.map(|(it, prefab)| it.slot_as_in(place, prefab));
                    each.collect::<Option<_>>()?
                }
                _ => continue,
            };
            let others = new.split_off(1);
            request = Some(Request::Edit(Edit {
                path: path.to_vec(),
                before: first.list.cloned(),
                after: new.pop(),
                others: others.into_iter().map(Some).collect(),
                turn: None,
            }));
        }
    }
    rows.was = was;
    request
}

/// What one slot showed before somebody changed it while the game runs. `path`: of the list.
fn was_in_slot(
    was: &[Was],
    path: &[Step],
    place: usize,
    slot: &Field,
    now: &Materials<'_>,
) -> Vec<Was> {
    let slot_path = [path, &[Step::Index(place)]].concat();
    let old = was.iter().find_map(|it| {
        if it.path == slot_path {
            return Some(it.old.clone());
        }
        (it.path == path).then(|| {
            let old = it.old.as_ref()?;
            let old = Materials {
                list: old.as_ref(),
                own: now.own.clone(),
            };
            Some(Some(Value::Text(old.shown(place).into())))
        })
    });
    let path = vec![Step::Field(slot.key.clone())];
    old.map(|old| Was { path, old }).into_iter().collect()
}

/// What the effect looks like to begin with.
fn preset_row(ui: &mut Ui, panel: &mut InspectorPanel, shown: &Shown<'_>) {
    let key = &ParticleEffect::describe().key;
    property_row(ui, "Preset", |ui| {
        let list = ComboBox::new("preset");
        let list = list.selected_text("Select preset\u{2026}");
        let width = ui.available_size().x;
        list.width(width).height(FIELD_H).show_ui(ui, |ui| {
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

/// The name of a group of rows. Not all rows are in one.
fn group_label(ui: &mut Ui, text: &str) {
    if !text.is_empty() {
        SectionTitle::new(text).show(ui);
    }
}

/// Property row with a number from 0 to `most`.
fn drag_row(ui: &mut Ui, label: &str, value: &mut f32, most: f32, unit: &str) {
    property_row(ui, label, |ui| {
        let width = ui.available_size().x;
        DragValue::new(value)
            .speed(most / width.max(1.0))
            .range(0.0..=most)
            .range_line(true)
            .unit(unit)
            .width(width)
            .height(FIELD_H)
            .fill(ui.style().palette.input)
            .show(ui);
    });
}

fn show_skeleton(ui: &mut Ui, panel: &mut InspectorPanel, shown: &Shown<'_>) {
    if let Ok(skeleton) = shown.scene.get::<&SkeletonInstance>(shown.entity) {
        let bar = Bar::new(shown.icon("skeleton"), "Skeleton");
        section(ui, bar, |ui| {
            property_row(ui, "Bones", |ui| {
                let count = group_digits(skeleton.bones.len() as u64);
                number_slot(ui, ui.available(), &count, "");
            });
            let mut now = skeleton.debug_draw_visible;
            property_row(ui, "Debug draw", |ui| row_checkbox(ui, &mut now, false));
            if now != skeleton.debug_draw_visible {
                let change = PictureChange::SkeletonLines(now);
                panel.edits.change_picture(shown.entity, change);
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
fn show_animation_player(ui: &mut Ui, panel: &mut InspectorPanel, shown: &Shown<'_>) {
    let Ok(player) = shown.scene.get::<&AnimationPlayer>(shown.entity) else {
        return;
    };
    let before = Playback::of(&player);
    let mut now = before;
    let icon = shown.icon("animation");
    section(ui, Bar::new(icon, "Animation Player"), |ui| {
        property_row(ui, "Clip", |ui| {
            let room = slot(ui, ui.available());
            let name = &player.clip.name;
            read_out(ui, room, &[word(name, ui.style().palette.text)], name);
        });
        let duration = player.clip.duration_seconds;
        property_row(ui, "Length", |ui| {
            number_slot(ui, ui.available(), &format_number(duration, 3, 3), "s");
        });
        property_row(ui, "Playback", |ui| {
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
        drag_row(ui, "Time", &mut now.time, duration.max(0.001), "s");
        drag_row(ui, "Speed", &mut now.speed, 10.0, "\u{d7}");
        property_row(ui, "Loop", |ui| row_checkbox(ui, &mut now.looping, false));
    });
    if now != before {
        let change = PictureChange::Playback(now);
        panel.edits.change_picture(shown.entity, change);
    }
}

// ── Add Component ────────────────────────────────────────────────────────

fn add_component(
    ui: &mut Ui,
    panel: &mut InspectorPanel,
    shown: &Shown<'_>,
    button: Button,
    rect: Rect,
) {
    let targets = &shown.targets;
    let id = Id::new("add component").with(panel.epoch);
    let is_open = Popup::is_open(ui, id);
    ui.name_next("add component");
    let clicked = button
        .at(rect)
        .open(is_open)
        .tooltip("Add Component")
        .show(ui)
        .clicked;
    if clicked {
        pick_list::toggle(ui, id);
    }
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
        hint: "Search components to add",
        empty: "No component found",
        mixed: false,
        // As many as there is room for below it.
        rows: ((ui.ctx().screen_rect().max.y - rect.max.y - 40.0 - pick_list::FOOTER_H)
            / pick_list::ROW_H)
            .clamp(8.0, 24.0) as usize,
    };
    let picked = ui.named("add component", |ui| list.show(ui, &picks, None, |_, _| {}));
    if let Some(Picked::This(key)) = picked {
        panel.edits.extend(targets.add(&key).ok());
    }
}

type NewComponent = Pick<schema::Name>;

/// The components that one of the objects does not have, by group. Those that cannot be
/// added are gray in their group, as in the other menus that add something.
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
            picture: Picture::Icon(shown.icon(icon_of(key))),
            widget: name.to_string(),
            words: format!("{key}\n{group}\n{}", other_names(key)),
            group: group.into(),
            blocked,
            name: name.to_string(),
        };
        found.push((place, pick));
    }
    found.sort_by_key(|(place, _)| *place);
    found.into_iter().map(|(_, pick)| pick).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::DirectionalLight;
    use crate::engine::ecs::{
        Camera, EntityGuid, ModelMaterials, Player, SpotLight, Transform, TransformDirty,
        UpdateModule,
    };
    use crate::engine::ecs::{Children, PointLight};
    use crate::engine::editor::document::{Roots, SceneDocument};
    use crate::engine::editor::graph_editor::GraphDomain;
    use crate::engine::editor::{Change, CommandHistory};
    use crate::engine::input::enhanced_action::InputActionDefinition;
    use crate::engine::input::value::InputValueType;
    use crate::engine::node_graph::{PinType, VarDecl};
    use crate::engine::physics::{ColliderShape, RigidBody};
    use crate::engine::plugins::{
        EnginePlugin, PluginContext, PluginError, PluginManifest, PluginSet,
    };
    use crate::engine::rendering::GpuContext;
    use crate::engine::scene::links::{self, Link};
    use crate::engine::scene::scene_format::SceneFile;
    use crate::engine::scene::scene_serializer::{scene_text, spawn_scene};
    use crate::engine::scene::{read_scene_with, EntityData, ParentData, Prefab};
    use crusty_gui::context::Context;
    use crusty_gui::input::{Event, Key, Modifiers, MouseButton, RawInput};
    use crusty_gui::text::TextRenderer;
    use game_shared::components::CharacterMovement;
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
        /// Those that are open.
        graphs: HashMap<String, GraphEditorState>,
        input: InputActionSet,
        history: CommandHistory,
        said: Vec<String>,
        mode: PlayMode,
        is_online: bool,
        width: f32,
        in_game: PlayEdits,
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
                graphs: HashMap::new(),
                input: InputActionSet::new(),
                history: CommandHistory::new(1000),
                said: Vec::new(),
                mode: PlayMode::Edit,
                is_online: false,
                width: 400.0,
                in_game: PlayEdits::default(),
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
            let screen_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(self.width, 4000.0));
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
                play_mode: self.mode,
                is_online: self.is_online,
                asset_browser: &mut self.assets,
                icons: &Default::default(),
                keymap: &Default::default(),
                graph_editors: &self.graphs,
                world_object: None,
                landscape: None,
                physics_inactive: false,
                scripting_inactive: false,
                claw_inactive: false,
                settings: SceneSettings {
                    name: "s",
                    file: "",
                    gravity_z: -9.81,
                    collision: CookedCollision::Missing,
                },
                input: &self.input,
                waiting: &[],
                in_game: &self.in_game,
            };
            self.ctx.run_root(&mut self.text, screen_rect, |ui| {
                inspector_panel(ui, screen_rect, ctx);
            });
            self.ctx.end_frame();
            let mut doc = SceneDocument {
                world: &mut self.world,
                roots: &mut self.roots,
                registry: &self.registry,
                files: &crate::engine::assets::asset_source::AssetFiles::game(),
                path: "",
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
            self.panel.check_shown(registry, world, &selection);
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

        /// What a save would write.
        fn text(&self) -> String {
            let (order, editor) = (self.roots.order(), self.roots.editor());
            scene_text(&self.registry, &self.world, "s", order, editor)
        }

        fn step(&mut self, back: bool) {
            let mut doc = SceneDocument {
                world: &mut self.world,
                roots: &mut self.roots,
                registry: &self.registry,
                files: &crate::engine::assets::asset_source::AssetFiles::game(),
                path: "",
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
            looks.push((ty, ty.read(&node, "type"), 3));
        }
        let mut dice = Dice::new(7);
        for component in screen.registry.iter() {
            looks.push((component.ty, component.ty.default_value(), 120));
            looks.extend((0..10).map(|_| (component.ty, dice.of_type(component.ty, 0), 3)));
        }
        for (ty, value, frames) in looks {
            screen.show(&ty.key, &value);
            let before = screen.text();
            for _ in 0..frames {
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
        let at = screen.at("Spot Light/Intensity");
        let before = screen.text();
        screen.frame(vec![Event::PointerMoved(at)]);
        screen.press(at, true);
        let to = Pos2::new(at.x + 20.0, at.y);
        screen.frame(vec![Event::PointerMoved(to)]);
        assert_ne!(screen.text(), before);
        screen.panel.forget_input();
        screen.step(true);
        for step in 1..4 {
            let to = Pos2::new(to.x + step as f32 * 9.0, to.y);
            screen.frame(vec![Event::PointerMoved(to)]);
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
        // The filter has the keyboard before the number is dragged, or another number.
        for first in ["filter", "Spot Light/Radius"] {
            screen.click(first);
            let number = screen.at("Spot Light/Intensity");
            screen.frame(vec![Event::PointerMoved(number)]);
            screen.press(number, true);
            let to = |step: u8| Pos2::new(number.x + 8.0 * f32::from(step), number.y);
            for step in 1..5 {
                screen.frame(vec![Event::PointerMoved(to(step))]);
            }
            screen.press(to(4), false);
            screen.frame(vec![]);
            let intensity = |screen: &Screen| {
                let light = screen.world.get::<&SpotLight>(screen.entity);
                light.expect("there").intensity
            };
            assert_ne!(intensity(&screen), 20.0);
            screen.step(true);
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
        assert!(screen.has("Sky/Fog density") && !screen.has("Sky/Hour"));
        let effect = ParticleEffect::default().to_value();
        screen.show("ParticleEffect", &effect);
        screen.panel.search_filter = "plankton".into();
        screen.frame(vec![]);
        assert!(screen.has("Particle Effect"));

        // The variables of a graph have rows, too, also while nobody set one.
        let mut graph = GraphEditorState::from_doc(
            "graphs/t.graph".into(),
            Default::default(),
            GraphDomain::Script,
            &Default::default(),
        );
        graph.doc.variables.push(VarDecl {
            slug: "after".into(),
            label: "Door Delay".into(),
            ty: PinType::Float,
            default: None,
            group: None,
            per_object: true,
        });
        screen.graphs.insert("graphs/t.graph".into(), graph);
        screen.show_text("GraphRunner", r#"(graph: "graphs/t.graph")"#);
        for mode in [PlayMode::Edit, PlayMode::Playing] {
            screen.mode = mode;
            for (search, is_found) in [("delay", true), ("no such", false)] {
                screen.panel.search_filter = search.into();
                screen.frame(vec![]);
                assert_eq!(screen.has("Graph Runner/Door Delay"), is_found, "{search}");
            }
        }
        screen.mode = PlayMode::Edit;

        // Also what is in the items of a list.
        let effect = ParticleEffect {
            update_modules: vec![UpdateModule::CurlNoise {
                strength: 1.0,
                scale: 1.0,
                speed: 1.0,
            }],
            ..Default::default()
        };
        screen.show("ParticleEffect", &effect.to_value());
        for (search, is_found) in [("strength", true), ("curl", true), ("no such", false)] {
            screen.panel.search_filter = search.into();
            screen.frame(vec![]);
            assert_eq!(screen.has("Particle Effect"), is_found, "{search}");
        }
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
        screen.click("Spot Light/Inner angle");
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
        screen.click("Spot Light/Inner angle/reset");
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

    /// A plugin that is not switched on: its component is there all the same.
    struct IsOff;

    impl EnginePlugin for IsOff {
        fn manifest(&self) -> PluginManifest {
            PluginManifest::new("off", "Off")
        }

        fn components(&self, registry: &mut ComponentRegistry) {
            registry.add::<NobodyKnowsMe>();
        }

        fn build(&self, _: &mut PluginContext) -> Result<(), PluginError> {
            panic!("it is off")
        }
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
        /// assets, objects or input names: there are none here.
        fn change(&mut self, field: &str, kind: WidgetKind) -> bool {
            let before = self.text();
            match kind {
                WidgetKind::Checkbox => self.click(field),
                WidgetKind::ComboBox => {
                    self.click(field);
                    let list = (field.strip_suffix("/object")).or(field.strip_suffix("/name"));
                    let entries = self.fields(list.unwrap_or(field));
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
                    let texts = match field.ends_with("/code") {
                        true => ["336699", "000000"],
                        false => ["3", "0"],
                    };
                    for text in texts {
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

        /// As the menu of the section does it.
        fn remove(&mut self, title: &str) {
            let at = self.at(title);
            self.frame(vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton {
                    pos: at,
                    button: MouseButton::Secondary,
                    pressed,
                    modifiers: Modifiers::empty(),
                }]);
            }
            self.click(&format!("context/{title}/Remove Component"));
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
        let mut plugins = PluginSet::new();
        plugins.add(IsOff);
        screen.registry = plugins.component_registry();
        let keys: Vec<_> = screen.registry.iter().map(|it| it.ty.key.clone()).collect();
        // Whatever is registered there is in the panel.
        let mut shared = ComponentRegistry::default();
        game_shared::components::register(&mut shared);
        let shared: Vec<_> = shared.iter().map(|it| &it.ty.key).collect();
        assert!(shared.len() >= 3 && shared.iter().all(|it| keys.contains(it)));
        let mut not_edited = Vec::new();
        for key in keys {
            let title = label_of(&key);
            screen.show("Player", &Player.to_value());
            // Those are not selected, and come before and after it in the file.
            let place = Transform::new(Vec3::ONE).to_value();
            let [first, last] = ["before", "after"]
                .map(|name| screen.show_with(name, &[("Transform", place.clone())]));
            screen.more.clear();
            screen.roots = Roots::new(vec![first, screen.entity, last]);
            if key == "Player" {
                screen.remove(&title);
                screen.said();
            }
            let before = screen.text();
            screen.click("add component");
            screen.click_in_list("add component", &title);
            assert!(screen.value(&key).is_some(), "{key}");
            screen.is_one_entry(&before, &title);
            // A light brings the place that it needs, in the same entry.
            assert!(!key.ends_with("tLight") || screen.value("Transform").is_some());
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
            let mut edited = 0;
            for (field, kind) in fields {
                use WidgetKind::{Checkbox, ComboBox, DragValue, TextEdit};
                let is_field = matches!(kind, Checkbox | ComboBox | DragValue | TextEdit);
                // It is for the picture of the editor, and no part of the scene.
                let is_view = field == "Collider/Debug draw";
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
            if edited == 0 {
                not_edited.push(key.clone());
            }
            let before = screen.text();
            screen.remove(&title);
            assert!(screen.value(&key).is_none(), "{key}");
            screen.is_one_entry(&before, &format!("remove {title}"));
        }
        // Two have nothing to edit. The names of the input are picked from a list with a search,
        // which has a test of its own.
        assert_eq!(not_edited, ["Player", "StaticCollision", "PlayerInput"]);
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
            assert_eq!(screen.has("Camera/Field of view"), fov);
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
                "sun" => &["add component/Directional Light", "add component/Sky"],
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
        assert!(!screen.has("Camera/Far") && screen.has("Name/Name"));
        screen.panel.search_filter = "camera".into();
        screen.at("Camera/Far");
    }

    fn transform(x: f32, y: f32, z: f32) -> Transform {
        Transform::new(Vec3::new(x, y, z))
    }

    /// Also while the game runs, where nothing can be done about it.
    #[test]
    fn it_says_why_the_values_of_several_graphs_are_not_there() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        let runner = |graph: &str| crate::engine::scripting::GraphRunner::new(graph).to_value();
        screen.show("GraphRunner", &runner("a.graph"));
        screen.show_with("other", &[("GraphRunner", runner("b.graph"))]);
        for mode in [PlayMode::Edit, PlayMode::Playing] {
            screen.mode = mode;
            let says = screen.says("Graph Runner/Values");
            assert!(says.starts_with("They have several graphs"), "{says}");
        }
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
        // The unit is beside the label, not in a field.
        assert_eq!(axes(&mut screen, "Position"), ["10.0", "2.0", "3.0"]);

        assert_eq!(axes(&mut screen, "Rotation"), ["0.0", "Mixed", "Mixed"]);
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
                let is_view = field == "Collider/Debug draw";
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

    impl Screen {
        /// Another scene, with an instance of a prefab for each of `values`. Selected is the
        /// part that has this value of the component `key`.
        fn show_parts(&mut self, key: &str, values: &[Value]) {
            let id = |own: usize| Uuid::from_u128(own as u128);
            let root = || EntityData::new("root").with(&Transform::default());
            let mut files = HashMap::new();
            for (place, value) in values.iter().enumerate() {
                let mut part = EntityData::new("part").with_id(id(2));
                let key = &self.registry.get(key).expect("known").ty.key;
                part.components.push((key.clone(), value.clone()));
                part.parent = Some(ParentData {
                    name: "root".into(),
                    guid: Some(id(1).to_string()),
                    instance: None,
                });
                let prefab = Prefab {
                    entities: vec![root().with_id(id(1)), part],
                    name: String::new(),
                    description: String::new(),
                    editor: Default::default(),
                };
                files.insert(format!("{place}.prefab"), prefab.to_text(&self.registry));
            }
            let links = (0..values.len()).map(|place| {
                let mut entity = EntityData::new("e").with_id(id(place + 9));
                entity.link = Some(Link {
                    prefab: format!("{place}.prefab"),
                    ..Link::default()
                });
                entity
            });
            let scene = SceneFile {
                entities: links.collect(),
                name: "s".into(),
                editor: Default::default(),
            };
            let read = &mut |path: &str| Ok(files[path].clone().into_bytes());
            let text = scene.to_text(&self.registry);
            let read = read_scene_with(&self.registry, &text, "s.scene", read).expect("reads");
            self.world = World::new();
            let loaded = spawn_scene(&self.registry, &mut self.world, read);
            self.more = loaded
                .roots
                .iter()
                .map(|root| self.world.get::<&Children>(*root).expect("a part").0[0])
                .collect();
            self.entity = self.more.remove(0);
            self.roots = Roots::new(loaded.roots);
            self.history.clear();
            self.panel = InspectorPanel::new();
        }

        fn overrides(&self) -> usize {
            let mut all = self.world.query::<&Instance>();
            all.iter().map(|(_, it)| it.link.overrides.len()).sum()
        }

        /// The arrows at the ends of the rows.
        fn ways_back(&mut self, title: &str) -> Vec<String> {
            let fields = self.fields(title).into_iter().map(|(path, _)| path);
            fields.filter(|path| path.ends_with("/reset")).collect()
        }
    }

    /// Whatever somebody changes about a part: a row says so, and its arrow leads to what the
    /// prefab has, for one part and for several of several prefabs.
    #[test]
    fn each_row_of_a_part_goes_back_to_its_prefab() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.registry.add::<NobodyKnowsMe>();
        let keys: Vec<_> = screen.registry.iter().map(|it| it.ty.key.clone()).collect();
        let mut dice = Dice::new(3);
        let mut edited = 0;
        for (key, count) in keys.iter().flat_map(|key| [(key, 1), (key, 2)]) {
            let title = label_of(key);
            let ty = screen.registry.get(key).expect("known").ty;
            let values: Vec<_> = (0..count).map(|_| dice.of_type(ty, 0)).collect();
            screen.show_parts(key, &values);
            let first = screen.text();
            // They are not as in a new one, and that is no change.
            assert_eq!(screen.ways_back(&title), [""; 0]);
            for (field, kind) in screen.fields(&title) {
                use WidgetKind::{Checkbox, ComboBox, DragValue, TextEdit};
                let is_field = matches!(kind, Checkbox | ComboBox | DragValue | TextEdit);
                let is_view = field == "Collider/Debug draw";
                let is_name = field.ends_with("/new");
                if !is_field || is_view || is_name || !screen.has(&field) {
                    continue;
                }
                screen.change(&field, kind);
                let is_same = screen.text() == first;
                assert_eq!(screen.overrides() == 0, is_same, "{field}");
                while let Some(back) = screen.ways_back(&title).first().cloned() {
                    let before = screen.overrides();
                    screen.click(&back);
                    assert!(screen.overrides() < before, "{field}: {back}");
                    edited += 1;
                }
                assert_eq!(screen.text(), first, "{field}");
                assert_eq!(screen.overrides(), 0, "{field}");
            }
        }
        assert!(edited > 150, "{edited}");
    }

    /// An arrow is for its own row, and only where the prefab has something.
    #[test]
    fn an_arrow_takes_back_what_its_row_shows_and_no_more() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        let light = PointLight::default().to_value();
        screen.show_parts("PointLight", &[light]);
        let first = screen.text();
        for (row, value) in [("Intensity", "7"), ("Radius", "3")] {
            screen.type_in(&format!("Point Light/{row}"), value);
            screen.key(Key::Enter);
            screen.frame(vec![]);
        }
        let ways = ["Point Light/Intensity/reset", "Point Light/Radius/reset"];
        let mut there = screen.ways_back("Point Light");
        there.sort();
        assert_eq!(
            (&there[..], screen.overrides()),
            (&ways.map(String::from)[..], 2)
        );
        let both = screen.text();
        let light = |screen: &Screen| {
            let light = screen.world.get::<&PointLight>(screen.entity);
            light.map(|it| (it.intensity, it.radius)).expect("a light")
        };
        let of_prefab = PointLight::default().intensity;
        screen.click(ways[0]);
        assert_eq!(light(&screen), (of_prefab, 3.0));
        assert_eq!(screen.ways_back("Point Light"), ways[1..]);
        let one = screen.text();
        screen.step(true);
        assert_eq!((screen.text(), screen.overrides()), (both, 2));
        screen.step(false);
        assert_eq!((screen.text(), screen.overrides()), (one, 1));
        screen.click(ways[1]);
        assert_eq!((screen.text(), screen.overrides()), (first, 0));

        // The prefab knows nothing of a component that was added.
        let targets = Targets {
            scene: SceneView::new(&screen.world),
            registry: &screen.registry,
            entities: &[screen.entity],
        };
        let mut spot = SpotLight::default();
        spot.intensity += 1.0;
        let added = ChangeCommand::new(
            vec![Change {
                id: targets.scene.id_of(screen.entity).expect("an id"),
                part: crate::engine::editor::Part::Component("SpotLight".into()),
                path: Vec::new(),
                value: Some(spot.to_value()),
            }],
            "Add".to_string(),
        );
        screen.panel.edits.push(added);
        screen.frame(vec![]);
        screen.frame(vec![]);
        assert_eq!(screen.overrides(), 1);
        assert_eq!(screen.ways_back("Spot Light"), [""; 0]);
    }

    /// The prefab has another shape by now than the one that somebody changed: nothing in
    /// the rows is of that change.
    #[test]
    fn what_the_prefab_has_no_place_for_has_no_way_back_in_a_row() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        let ball = Collider {
            shape: ColliderShape::Ball { radius: 2.0 },
            ..Default::default()
        };
        screen.show_parts("Collider", &[ball.to_value()]);
        let radius = ["shape", "Capsule", "radius"];
        let [shape, case, field] = radius.map(schema::Name::from);
        let (root, at) = part_of(&screen.world, screen.entity).expect("a part");
        let old = Override {
            at,
            part: Part::Component("Collider".into()),
            path: vec![Step::Field(shape), Step::Case(case), Step::Field(field)],
            change: links::Change::Set(1.0_f32.to_value()),
            unknown: Vec::new(),
        };
        let mut instance = screen.world.get::<&mut Instance>(root).expect("one");
        instance.link.overrides.push(old);
        assert_eq!(instance.unused().len(), 1);
        drop(instance);
        assert_eq!(screen.ways_back("Collider"), [""; 0]);
    }

    /// The rows that are no fields of their own: slots for materials and variables of a graph.
    #[test]
    fn a_slot_and_a_variable_go_back_to_the_prefab_alone() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        let text = |text: &str| Value::Text(text.into());
        let list = |all: &[&str]| Value::List(all.iter().map(|it| text(it)).collect());
        let set = |screen: &mut Screen, key: &str, path: &[Step], value: Value| {
            let targets = Targets {
                scene: SceneView::new(&screen.world),
                registry: &screen.registry,
                entities: &[screen.entity],
            };
            let edit = targets.set(key, path.to_vec(), Some(value));
            screen.panel.edits.extend(edit.map(ChangeCommand::at_once));
            screen.frame(vec![]);
            screen.frame(vec![]);
        };
        let mut mesh = MeshRenderer::default().to_value();
        let path = [Step::Field("material_paths".into())];
        assert!(mesh.put(&path, Some(list(&["a", "", "c"]))));
        screen.show_parts("MeshRenderer", &[mesh]);
        set(&mut screen, "MeshRenderer", &path, list(&["x", "", "y"]));
        let title = "Mesh Renderer";
        let ways = [
            "Mesh Renderer/Material 0/reset",
            "Mesh Renderer/Material 2/reset",
        ];
        assert_eq!(screen.ways_back(title), ways);
        screen.click(ways[1]);
        assert_eq!(screen.ways_back(title), ways[..1]);
        assert_eq!(screen.overrides(), 1);
        screen.click(ways[0]);
        assert_eq!((screen.ways_back(title).len(), screen.overrides()), (0, 0));

        let mut graph = GraphEditorState::from_doc(
            "graphs/t.graph".into(),
            Default::default(),
            GraphDomain::Script,
            &Default::default(),
        );
        for slug in ["after", "before"] {
            graph.doc.variables.push(VarDecl {
                slug: slug.into(),
                label: slug.into(),
                ty: PinType::Float,
                default: None,
                group: None,
                per_object: true,
            });
        }
        screen.graphs.insert("graphs/t.graph".into(), graph);
        let mut runner = crate::engine::scripting::GraphRunner::new("graphs/t.graph").to_value();
        let entry = |slug: &str| [Step::Field("values".into()), Step::Key(slug.into())];
        let float = |value| crate::engine::scripting::ObjectValue::Float { value }.to_value();
        assert!(runner.put(&entry("after"), Some(float(2.0))));
        screen.show_parts("GraphRunner", &[runner]);
        let title = "Graph Runner";
        assert_eq!(screen.ways_back(title), [""; 0]);
        let first = screen.text();
        // One that the prefab has set, and one that it has not.
        for (name, value) in [("after", 7.0), ("before", 8.0)] {
            set(&mut screen, "GraphRunner", &entry(name), float(value));
            let way = format!("Graph Runner/{name}/reset");
            assert_eq!(screen.ways_back(title), [&*way]);
            screen.click(&way);
            assert_eq!((screen.text(), screen.overrides()), (first.clone(), 0));
        }
    }

    /// The root has a place of its own, and beside an object of the scene nobody knows where
    /// an arrow leads.
    #[test]
    fn the_place_of_an_instance_is_its_own() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        let place = transform(1.0, 2.0, 3.0).to_value();
        screen.show_parts("Transform", std::slice::from_ref(&place));
        let part = screen.entity;
        screen.entity = screen.roots.order()[0];
        for (row, count) in [("Position", 0), ("Scale", 1)] {
            screen.type_in(&format!("Transform/{row}/x"), "5");
            screen.key(Key::Enter);
            screen.frame(vec![]);
            assert_eq!(screen.overrides(), count, "{row}");
        }
        let ways = ["Transform/Position/reset", "Transform/Scale/reset"];
        assert_eq!(screen.ways_back("Transform"), ways);
        ways.iter().for_each(|way| screen.click(way));
        assert_eq!((screen.x(), screen.overrides()), (0.0, 0));

        screen.entity = part;
        screen.type_in("Transform/Scale/x", "5");
        screen.key(Key::Enter);
        assert_eq!(screen.ways_back("Transform"), [ways[1]]);
        screen.show_with("plain", &[("Transform", place)]);
        assert_eq!(screen.ways_back("Transform"), [""; 0]);
    }

    /// A list that names nothing shows the materials of the mesh in all slots, so there is not
    /// one for everything that slots can show.
    #[test]
    fn a_slot_has_a_way_back_if_the_others_stay_as_they_are() {
        let list = |all: &[&str]| {
            let all = all.iter().map(|it| Value::Text((*it).into()));
            Value::List(all.collect())
        };
        let own = ["a", "b"].map(String::from).to_vec();
        let [now, prefab] = [list(&["x", ""]), list(&["", "y"])];
        let of = |list| Materials {
            list: Some(list),
            own: own.clone(),
        };
        let [now, prefab] = [of(&now), of(&prefab)];
        assert_eq!(now.slot_as_in(0, &prefab), None);
        let one = now.slot_as_in(1, &prefab);
        assert_eq!(one, Some(list(&["x", "y"])));
        let both = of(one.as_ref().expect("a list")).slot_as_in(0, &prefab);
        assert_eq!(both, Some(list(&["", "y"])));
        let [now, prefab] = [list(&["", "", "x"]), list(&[])];
        assert_eq!(of(&now).slot_as_in(2, &of(&prefab)), None);

        // What this program does not know in another slot is not lost.
        let with = |text: &str, other| Value::List(vec![Value::Text(text.into()), other]);
        let [now, prefab] = [
            with("x", Value::Raw("odd(1)".into())),
            with("y", Value::Text("".into())),
        ];
        let one = of(&now).slot_as_in(0, &of(&prefab));
        assert_eq!(one, Some(with("y", Value::Raw("odd(1)".into()))));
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

    /// A key that is held repeats. The button that it pressed is gone, and the one in the
    /// next row is another.
    #[test]
    fn a_held_key_resets_one_field() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show_text(
            "RigidBody",
            r#"(type: "RigidBody", mass: 5.0, linear_damping: 3.0, angular_damping: 2.0)"#,
        );
        let changed = |screen: &Screen| {
            let value = screen.value("RigidBody").expect("it has one");
            let default = screen.registry.get("RigidBody").expect("known").ty;
            let default = default.default_value();
            let fields = ["mass", "linear_damping", "angular_damping"];
            fields.map(|it| value.field(it) != default.field(it))
        };
        assert_eq!(changed(&screen), [true; 3]);
        screen.click("Rigid Body/Linear damping/reset");
        assert_eq!(changed(&screen), [true, false, true]);
        for _ in 0..5 {
            screen.key(Key::Enter);
        }
        assert_eq!(changed(&screen), [true, false, true]);
    }

    /// Also in a panel that is narrower than the dock lets it be.
    #[test]
    fn nothing_is_cut_in_a_narrow_panel() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.width = 260.0;
        let mut dice = Dice::new(11);
        let types: Vec<_> = screen.registry.iter().map(|it| it.ty.clone()).collect();
        for (ty, mode) in types
            .iter()
            .flat_map(|ty| [(ty, PlayMode::Edit), (ty, PlayMode::Playing)])
        {
            screen.mode = mode;
            screen.show(&ty.key, &dice.of_type(ty, 0));
            screen.at("filter");
            let tree = screen.ctx.ui_tree().expect("recorded");
            for node in tree.widgets.iter().filter(|node| node.rect != Rect::ZERO) {
                let (left, right) = (node.rect.min.x, node.rect.max.x);
                // Only the bars go on to the edge, where also a part that is cut ends.
                let is_bar = matches!(node.kind, WidgetKind::Header | WidgetKind::Scrollbar);
                let room = if is_bar { 0.0 } else { 2.0 };
                assert!(
                    left >= 0.0 && right <= screen.width - room,
                    "{}: {right}",
                    node.path
                );
                assert!(right - left >= 14.0, "{}: {}", node.path, right - left);
            }
        }
    }

    /// While the game runs each field is a text, and the panel can change nothing.
    #[test]
    fn a_running_game_has_values_to_read() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        let mut dice = Dice::new(9);
        // The server has the values. Else most of them are fields: see below.
        screen.is_online = true;
        screen.mode = PlayMode::Playing;
        let types: Vec<_> = screen.registry.iter().map(|it| it.ty.clone()).collect();
        for ty in types {
            let value = dice.of_type(&ty, 0);
            screen.show(&ty.key, &value);
            let title = label_of(&ty.key);
            for mode in [PlayMode::Playing, PlayMode::Paused] {
                screen.mode = mode;
                screen.at("filter");
                let fields = screen.fields(&title);
                // The two buttons of the bar only copy.
                let bar = ["menu", "action"].map(|it| format!("{title}/{it}"));
                for (field, kind) in fields.iter().filter(|(field, _)| !bar.contains(field)) {
                    // The collider overlay belongs to this view, even on a server.
                    let expected = if field == "Collider/Debug draw" {
                        WidgetKind::Checkbox
                    } else {
                        WidgetKind::Label
                    };
                    assert_eq!(*kind, expected, "{field}");
                }
                // The first field that always has a row.
                let is_plain = |it: &&Field| {
                    let has_row = matches!(it.kind, Kind::F32 | Kind::Bool | Kind::Int(_));
                    has_row && !it.transient && !it.is_flagged_hidden()
                };
                if let Some(plain) = ty.fields().iter().find(is_plain) {
                    let name = format!("{title}/{}", field_label(plain));
                    let is_there = fields.iter().any(|(field, _)| *field == name);
                    let is_dead =
                        has_no_effect(&ty.key, &plain.key, &value, SceneView::new(&screen.world));
                    assert!(is_there || is_dead, "{name}: {fields:?}");
                }
                // The button stays where it is, and is off.
                let tree = screen.ctx.ui_tree().expect("recorded");
                let add = tree.find("add component").expect("there");
                assert!(!add.enabled && !screen.has("Name/Name"));
            }
        }
    }

    /// Also of what physics makes a body of.
    #[test]
    fn the_values_of_a_running_game_are_fields() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show_text("RigidBody", "(gravity_scale: 0.5)");
        let mut parts = screen.registry.build([]);
        parts.add(PointLight::default()).add(Transform::default());
        let entity = screen.entity;
        screen.world.insert(entity, parts.build()).expect("there");
        let kinds = |screen: &mut Screen, mode: PlayMode| {
            screen.mode = mode;
            screen.at("filter");
            ["Point Light", "Rigid Body", "Transform"].map(|title| {
                let fields = screen.fields(title);
                let mut fields = fields.iter().filter(|(name, _)| !name.ends_with("/menu"));
                fields.any(|(_, kind)| *kind != WidgetKind::Label)
            })
        };
        assert_eq!(kinds(&mut screen, PlayMode::Edit), [true; 3]);
        for mode in [PlayMode::Playing, PlayMode::Paused] {
            assert_eq!(kinds(&mut screen, mode), [true; 3], "{mode:?}");
        }
        assert_eq!(screen.says("playing"), "Changes last until Stop");

        screen.is_online = true;
        assert_eq!(kinds(&mut screen, PlayMode::Playing), [false; 3]);
        assert_eq!(screen.says("read-only"), "Read only");
        // One that the game made has no place in the scene.
        screen.is_online = false;
        screen
            .world
            .remove_one::<EntityGuid>(entity)
            .expect("there");
        assert_eq!(kinds(&mut screen, PlayMode::Playing), [false; 3]);
    }

    impl Screen {
        /// The object is one that the game made: no edit can name it.
        fn is_of_game(&mut self, of_game: bool) {
            let _ = self.world.remove_one::<EntityGuid>(self.entity);
            if !of_game {
                let id = EntityGuid::new();
                self.world.insert_one(self.entity, id).expect("there");
            }
        }
    }

    /// A closed component says the most important of it in its bar, but only while the game
    /// runs.
    #[test]
    fn a_closed_component_of_a_running_game_says_what_it_is() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show("Transform", &transform(1.0, 2.0, 0.5).to_value());
        let body = crate::engine::physics::RigidBody::dynamic().to_value();
        let of_game = screen.registry.get("RigidBody").expect("known");
        assert!(of_game.insert(&mut screen.world, screen.entity, &body));
        screen.click("Transform");
        screen.click("Rigid Body");
        assert!(!screen.has("Transform/state"));
        screen.mode = PlayMode::Playing;
        for of_game in [false, true] {
            screen.is_of_game(of_game);
            assert_eq!(screen.says("Transform/state"), "Position 1.0, 2.0, 0.5");
            let body = screen.says("Rigid Body/state");
            assert_eq!(body, "Dynamic");
        }
        screen.is_of_game(false);
        let other = transform(1.0, 2.0, 3.0).to_value();
        screen.show_with("other", &[("Transform", other), ("RigidBody", body)]);
        assert_eq!(screen.says("Transform/state"), "Position Mixed");
        screen.click("Transform");
        assert!(!screen.has("Transform/state"));
        assert!(screen.has("Transform/Position/x"));
    }

    /// What a panel may do to a running game: another value, and nothing else.
    #[test]
    fn only_values_are_changed_in_a_running_game() {
        use crate::engine::editor::commands::Part;
        let of = |part: &Part, path: &[Step]| Change {
            id: Uuid::from_u128(1),
            part: part.clone(),
            path: path.to_vec(),
            value: Some(Value::Bool(true)),
        };
        let is_ok = |changes| ChangeCommand::new(changes, "Edit").is_of_values();
        let body = Part::Component("RigidBody".into());
        let field = [Step::Field("can_sleep".into())];
        assert!(is_ok(vec![of(&body, &field)]));
        assert!(!is_ok(vec![of(&body, &[])]), "adds or removes it");
        assert!(!is_ok(vec![of(&Part::Kept, &field)]));
        assert!(!is_ok(vec![of(&Part::Name, &[])]));
        assert!(!ChangeCommand::rename(Uuid::from_u128(1), "Door").is_of_values());
        assert!(!is_ok(vec![of(&body, &field), of(&body, &[])]));
    }

    /// Each component has something to say.
    #[test]
    fn a_summary_is_of_what_tells_most() {
        let registry = ComponentRegistry::engine();
        let (scene, icons) = (World::new(), HashMap::new());
        let objects = SceneObjects::new(SceneView::new(&scene), &registry, &icons);
        let say = |key: &str, texts: &[&str]| {
            let ty = registry.get(key).expect("known").ty;
            let read = |text: &&str| ty.read(&Node::parse(text).expect("a text"), "type");
            let values: Vec<Value> = texts.iter().map(read).collect();
            let fields = ty.fields().iter().filter(|it| !it.transient);
            summary(&objects, &fields.collect::<Vec<_>>(), &values)
        };
        assert_eq!(say("PlayerInput", &["()"]), "Mapping context gameplay");
        assert_eq!(say("AudioListener", &["(active: true)"]), "Active on");
        let (none, duck) = ("(mesh_path: \"\")", "(mesh_path: \"a/Duck.glb\")");
        assert_eq!(say("MeshRenderer", &[duck]), "Duck.glb");
        assert_eq!(say("MeshRenderer", &[none, duck]), "Mixed");
        assert_eq!(say("MeshRenderer", &[duck, none]), "Mixed");
    }

    /// The head counts them.
    #[test]
    fn what_was_changed_while_playing_is_counted() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show_text("RigidBody", "(gravity_scale: 0.5)");
        let mut parts = screen.registry.build([]);
        parts.add(PointLight::default()).add(Transform::default());
        let entity = screen.entity;
        screen.world.insert(entity, parts.build()).expect("there");
        screen.mode = PlayMode::Playing;
        assert_eq!(screen.says("playing"), "Changes last until Stop");
        let set = |screen: &mut Screen, field: &str, value: Value| {
            let change = Change {
                id: screen.id(),
                part: crate::engine::editor::Part::Component("PointLight".into()),
                path: vec![Step::Field(field.to_string().into())],
                value: Some(value),
            };
            let mut doc = SceneDocument {
                world: &mut screen.world,
                roots: &mut screen.roots,
                registry: &screen.registry,
                files: &crate::engine::assets::asset_source::AssetFiles::game(),
                path: "",
            };
            let step = ChangeCommand::new(vec![change], "Set");
            screen.in_game.edit(step, &mut doc).expect("set");
            screen.in_game.finish();
        };
        set(&mut screen, "intensity", Value::F32(77.0));
        let one = "1 changed \u{b7} Stop asks what to keep";
        assert_eq!(screen.says("playing"), one);
        set(&mut screen, "radius", Value::F32(3.0));
        // Of its parts, two are others.
        let tint = [1.0, 0.5, 0.25].map(Value::F32).to_vec();
        set(&mut screen, "color", Value::List(tint));
        let three = "3 changed \u{b7} Stop asks what to keep";
        assert_eq!(screen.says("playing"), three);
    }

    /// Two walks go through a value, one for fields and one for texts. A row of the one is
    /// also a row of the other, with the same name.
    #[test]
    fn a_running_game_has_the_same_rows() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        // What a row to edit has beside its value, and the parts that are one text to read.
        let buttons = [
            "reset",
            "remove",
            "add",
            "new",
            "use selection",
            "locate",
            "pick",
            "object",
            "name",
            "missing",
            "code",
            "x",
            "y",
            "z",
        ];
        // A preset changes values, which are read only while online.
        let to_edit = ["Particle Effect/Preset"];
        let mut only_one = std::collections::BTreeSet::new();
        let mut dice = Dice::new(5);
        let types: Vec<_> = screen.registry.iter().map(|it| it.ty.clone()).collect();
        let rounds = (0..4).flat_map(|_| &types);
        for ty in rounds {
            let title = label_of(&ty.key);
            screen.mode = PlayMode::Edit;
            screen.show(&ty.key, &dice.of_type(ty, 0));
            let mut rows_in = |mode| {
                screen.mode = mode;
                screen.is_online = mode != PlayMode::Edit;
                screen.at("filter");
                let paths = screen.fields(&title).into_iter().map(|(path, _)| path);
                paths.collect::<Vec<_>>()
            };
            let (edit, read) = (rows_in(PlayMode::Edit), rows_in(PlayMode::Playing));
            // A row can have several widgets, each with a name below that of the row.
            let is_in = |row: &str, all: &[String]| {
                all.iter()
                    .filter_map(|it| it.strip_prefix(row))
                    .any(|rest| rest.is_empty() || rest.starts_with('/'))
            };
            // The button of the bar is no row.
            let menu = format!("{title}/menu");
            let of_read = read.iter().filter(|row| **row != menu);
            only_one.extend(of_read.filter(|row| !is_in(row, &edit)).cloned());
            for row in edit.iter().filter(|row| **row != menu) {
                // A button of the row, whose name is not one of a field.
                let row = match row.rsplit_once('/') {
                    Some((above, button)) if buttons.contains(&button) => above,
                    _ => row,
                };
                if !is_in(row, &read) && !to_edit.contains(&row) {
                    only_one.insert(row.to_string());
                }
            }
        }
        assert!(only_one.is_empty(), "in one of them only: {only_one:#?}");
    }

    #[test]
    fn the_values_of_the_game_can_be_copied_for_after_it() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show_text("RigidBody", "(gravity_scale: 0.5)");
        screen.mode = PlayMode::Playing;
        screen.at("filter");
        screen.click("Rigid Body/menu");
        screen.click("context/Rigid Body/Copy Live Values");
        screen.mode = PlayMode::Edit;
        for entry in ["Reset to Defaults", "Paste Values"] {
            screen.click("Rigid Body/menu");
            screen.click(&format!("context/Rigid Body/{entry}"));
        }
        let value = screen.value("RigidBody").expect("there");
        assert_eq!(value.field("gravity_scale"), Some(&Value::F32(0.5)));
    }

    #[test]
    fn the_button_of_a_component_resets_copies_and_pastes_it() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show_text("RigidBody", "(gravity_scale: 0.5)");
        let scale = |screen: &Screen| {
            let value = screen.value("RigidBody").expect("there");
            value.field("gravity_scale").cloned()
        };
        let default = RigidBody::default().gravity_scale;
        let choose = |screen: &mut Screen, entry: &str| {
            screen.click("Rigid Body/menu");
            screen.click(&format!("context/Rigid Body/{entry}"));
        };
        // Nothing is copied yet: the entry says so, and does nothing.
        choose(&mut screen, "Paste Values");
        assert_eq!(scale(&screen), Some(Value::F32(0.5)));
        screen.key(Key::Escape);

        choose(&mut screen, "Copy Values");
        let before = screen.text();
        choose(&mut screen, "Reset to Defaults");
        assert_eq!(scale(&screen), Some(Value::F32(default)));
        screen.is_one_entry(&before, "reset");
        choose(&mut screen, "Paste Values");
        assert_eq!(scale(&screen), Some(Value::F32(0.5)));
    }

    #[test]
    fn the_name_of_an_input_action_is_picked_from_a_list() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        for (name, ty) in [
            ("jump", InputValueType::Digital),
            ("move_around", InputValueType::Axis2D),
        ] {
            screen
                .input
                .add_action(name, InputActionDefinition::new(ty));
        }
        screen.show_text("PlayerInput", "(move_action: \"walk\")");
        let action = |screen: &Screen| {
            let value = screen.value("PlayerInput").expect("there");
            value.field("move_action").cloned()
        };
        let text = |name: &str| Some(Value::Text(name.into()));
        // The settings do not have it: it stays, and the field says so.
        let (field, missing) = (
            "Player Input/Move action/name",
            "Player Input/Move action/missing",
        );
        assert_eq!(screen.says(field), "walk");
        assert_eq!(
            screen.says(missing),
            "The input settings have no action \"walk\""
        );
        let before = screen.text();
        screen.click(field);
        screen.click("Player Input/Move action/move_around");
        assert_eq!(action(&screen), text("move_around"));
        assert_eq!(screen.says(field), "move_around");
        assert!(!screen.has(missing));
        screen.is_one_entry(&before, "picked");

        screen.click(field);
        screen.click("Player Input/Move action/Open Input Settings\u{2026}");
        let asked = screen.panel.request.take();
        let target = super::super::input_page::Selected::Action("move_around".into());
        let link = super::super::input_page::InputLink(Some(target));
        assert_eq!(asked, Some(InspectorRequest::OpenInputSettings(link)));
        assert_eq!(action(&screen), text("move_around"));
    }

    /// What was found while the game ran is kept: copied then, and pasted once it is over.
    #[test]
    fn a_live_value_is_copied_and_pasted_after_the_game() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        let before = Transform::new(glam::Vec3::X);
        screen.show(TRANSFORM, &before.to_value());
        screen.mode = PlayMode::Playing;
        let now = Transform::new(glam::Vec3::new(1.0, 2.0, 3.0));
        let entity = screen.entity;
        screen.world.insert_one(entity, now).expect("there");
        screen.click("Transform/menu");
        assert!(!screen.has("context/Transform/Paste Values"));
        screen.click("context/Transform/Copy Live Values");
        screen.world.insert_one(entity, before).expect("there");
        screen.mode = PlayMode::Edit;
        screen.click("Transform/menu");
        screen.click("context/Transform/Paste Values");
        assert_eq!(screen.value(TRANSFORM), Some(now.to_value()));
    }

    #[test]
    fn a_search_that_finds_nothing_says_so_and_leads_back() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show("RigidBody", &RigidBody::default().to_value());
        screen.panel.search_filter = "zzz".into();
        screen.at("filter");
        assert!(!screen.has("Rigid Body") && screen.has("nothing_found"));
        screen.click("clear_search");
        assert!(screen.panel.search_filter.is_empty() && screen.has("Rigid Body"));
    }

    #[test]
    fn the_note_of_a_sun_leads_to_the_sky_that_turns_it() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show("DirectionalLight", &DirectionalLight::default().to_value());
        screen.at("filter");
        assert!(!screen.has("Directional Light/Select Sky"));
        let sky = crate::engine::ecs::Sky::default();
        let sky = screen
            .world
            .spawn((sky, Name::new("sky"), EntityGuid::new()));
        screen.click("Directional Light/Select Sky");
        let asked = screen.panel.request.take();
        assert!(matches!(asked, Some(InspectorRequest::Select(it)) if it == sky));
    }

    #[test]
    fn a_running_game_shows_what_it_does_with_a_component() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        let mut movement = CharacterMovement::default();
        screen.show("CharacterMovement", &movement.to_value());
        screen.at("filter");
        assert!(!screen.has("Live/Character Movement/Speed"));
        screen.mode = PlayMode::Playing;
        (movement.grounded, movement.horizontal_speed) = (true, 1.6);
        movement.velocity = [1.6, 0.0, -1.26];
        let entity = screen.entity;
        screen.world.insert_one(entity, movement).expect("there");
        screen.at("filter");
        assert!(!screen.has("Live/Character Movement/Climbing to"));
        screen.click("Live/more");
        for (field, says) in [
            ("Live/Character Movement/Grounded", "Yes"),
            ("Live/Character Movement/Speed", "1.6 m/s"),
            // It has one decimal on the screen, and a script reads them all.
            ("Live/Character Movement/Velocity/z", "-1.26"),
            ("Live/Character Movement/Climbing to", "Not now"),
        ] {
            assert_eq!(screen.says(field), says, "{field}");
        }

        // They stay there until somebody folds them.
        for _ in 0..200 {
            screen.frame(vec![]);
        }
        assert!(screen.has("Live/Character Movement/Climbing to"));
        screen.click("Live/more");
        assert!(!screen.has("Live/Character Movement/Climbing to"));

        // The button that ends it is in the toolbar and the viewport: one is enough.
        assert!(!screen.has("stop"));

        // A file can have something with the name of what is live.
        screen.mode = PlayMode::Edit;
        screen.show_text(
            "CharacterMovement",
            "(grounded: false, horizontal_speed: 9.0)",
        );
        let text = screen.text();
        screen.at("filter");
        assert!(!screen.has("Character Movement/Grounded"));
        screen.mode = PlayMode::Playing;
        let mut now = CharacterMovement::default();
        (now.grounded, now.horizontal_speed) = (true, 1.6);
        now.velocity = [0.0004, 0.0, 0.0];
        let entity = screen.entity;
        let mut old = screen.world.get::<&mut CharacterMovement>(entity);
        *old.as_deref_mut().expect("there") = now;
        drop(old);
        assert_eq!(screen.says("Live/Character Movement/Grounded"), "Yes");
        assert_eq!(screen.says("Live/Character Movement/Speed"), "1.6 m/s");
        assert_eq!(screen.says("Live/Character Movement/Velocity/x"), "0.0004");
        assert_eq!(screen.text(), text);

        screen.click("filter");
        screen.frame(vec![Event::Text("grounded".into())]);
        assert_eq!(screen.says("Live/Character Movement/Grounded"), "Yes");
        assert!(!screen.has("Character Movement"), "nothing of it is there");
        for _ in 0..8 {
            screen.key(Key::Backspace);
        }
        assert!(screen.has("Character Movement"));

        // One that the game made has no id.
        let mut parts = screen.registry.build([]);
        parts.add(CharacterMovement::default());
        let other = screen.world.spawn(parts.build());
        screen.more.push(other);
        assert_eq!(screen.says("Live/Character Movement/Speed"), "Mixed");
        assert_eq!(screen.says("Live/Character Movement/Velocity/y"), "0.0");
        assert_eq!(screen.says("Live/Character Movement/Velocity/x"), "Mixed");
        assert_eq!(screen.says("Live/Character Movement/Grounded"), "Mixed");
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

    #[test]
    fn keyboard_opens_an_empty_search() {
        for key in [Key::Enter, Key::Space] {
            for field in ["add component", "Player Input/Move action/name"] {
                let Some(mut screen) = Screen::new() else {
                    return;
                };
                screen.show_text("PlayerInput", r#"(move_action: "walk")"#);
                let before = screen.text();
                screen.frame(vec![]);
                for _ in 0..40 {
                    screen.key(Key::Tab);
                    if screen.ctx.ui_tree().unwrap().find(field).unwrap().focused {
                        break;
                    }
                }
                assert!(
                    screen.ctx.ui_tree().unwrap().find(field).unwrap().focused,
                    "{field}"
                );
                let mut events = vec![Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::empty(),
                }];
                if key == Key::Space {
                    events.push(Event::Text(" ".into()));
                }
                screen.frame(events);
                screen.frame(vec![]);
                assert_eq!(screen.text(), before);
                let tree = screen.ctx.ui_tree().unwrap();
                let search = tree
                    .widgets
                    .iter()
                    .find(|it| it.focused && it.kind == WidgetKind::TextEdit);
                assert_eq!(
                    search.and_then(|it| it.value.as_deref()),
                    Some(""),
                    "{field} {key:?}"
                );
            }
        }
    }

    #[test]
    fn play_keeps_inspection_controls() {
        use crate::engine::assets::model_loader::RawAnimationClip;
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.mode = PlayMode::Playing;
        screen.show_text("Collider", "(future: 12)");
        let clip = RawAnimationClip {
            name: "Walk".into(),
            duration_seconds: 1.0,
            channels: vec![],
            events: vec![],
        };
        screen
            .world
            .insert(
                screen.entity,
                (
                    SkeletonInstance::from_bones(vec![]),
                    AnimationPlayer::new(clip),
                ),
            )
            .unwrap();
        KeptData::set_components(
            &mut screen.world,
            screen.entity,
            vec![("FuturePart".into(), Value::Raw("()".into()))],
        );
        screen.at("filter");
        for widget in [
            "Skeleton/Debug draw",
            "Animation Player/Time",
            "Collider/Debug draw",
            "Future Part",
        ] {
            assert!(screen.has(widget), "{widget}");
        }
        assert!(!screen.has("Future Part/menu"));
        let lines = |screen: &Screen| {
            screen
                .world
                .get::<&Collider>(screen.entity)
                .unwrap()
                .debug_draw_visible
        };
        let before = lines(&screen);
        screen.click("Collider/Debug draw");
        assert_ne!(before, lines(&screen));
        screen.click("Skeleton/Debug draw");
        assert!(
            screen
                .world
                .get::<&SkeletonInstance>(screen.entity)
                .unwrap()
                .debug_draw_visible
        );
        screen.click("Animation Player/Playback/play");
        assert_eq!(
            screen
                .world
                .get::<&AnimationPlayer>(screen.entity)
                .unwrap()
                .state,
            PlaybackState::Playing
        );
        screen.show("ParticleEffect", &ParticleEffect::default().to_value());
        screen.click("Particle Effect/Preset");
        screen.click("Particle Effect/Preset/Fire");
        assert_eq!(screen.said(), ["Apply Fire to e"]);
        screen.is_online = true;
        screen.frame(vec![]);
        assert!(!screen.has("Particle Effect/Preset"));
    }

    #[test]
    fn reset_and_paste_keep_each_targets_unknown_fields() {
        let Some(mut screen) = Screen::new() else {
            return;
        };
        screen.show_text("RigidBody", "(gravity_scale: 0.5, future: 1)");
        let choose = |screen: &mut Screen, entry: &str| {
            screen.click("Rigid Body/menu");
            screen.click(&format!("context/Rigid Body/{entry}"));
        };
        choose(&mut screen, "Copy Values");
        let body = screen.registry.get("RigidBody").unwrap();
        let other = body.ty.read(
            &Node::parse("(gravity_scale: 0.3, future: 2)").unwrap(),
            "type",
        );
        let second = screen.show_with("other", &[("RigidBody", other)]);
        for entry in ["Reset to Defaults", "Paste Values"] {
            choose(&mut screen, entry);
            if entry == "Reset to Defaults" {
                screen.click("Rigid Body/menu");
                screen.frame(vec![]);
                let tree = screen.ctx.ui_tree().expect("recorded");
                let path = "context/Rigid Body/Reset to Defaults";
                let reset = tree.widgets.iter().find(|it| it.path == path).unwrap();
                assert!(!reset.enabled, "there is nothing left to reset");
                screen.key(Key::Escape);
            }
            let body = screen.registry.get("RigidBody").unwrap();
            for (entity, value) in [(screen.entity, "1"), (second, "2")] {
                let now = body.read(&screen.world, entity).unwrap();
                let scale = if entry == "Paste Values" {
                    0.5
                } else {
                    RigidBody::default().gravity_scale
                };
                assert_eq!(now.field("gravity_scale"), Some(&Value::F32(scale)));
                assert_eq!(
                    now.field("future"),
                    Some(&Value::Raw(value.into())),
                    "{entry}"
                );
            }
        }
    }
}
