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
    context_menu_at, context_menu_opens, format_number, group_digits, show_tooltip_for, Button,
    Checkbox, CollapsingHeader, ComboBox, DragValue, EmptyState, HintStrip, Label, Popup,
    ScrollArea, SelectableValue, TextEdit, Tooltip,
};
use hecs::Entity;
use schema::{Field, Kind, Schema, Step, Type, Value};
use uuid::Uuid;

use super::asset_browser::AssetBrowserPanel;
use super::commands::ChangeCommand;
use super::component_looks::{has_no_effect, icon_of, look_of, notes, other_names, Note, PRESETS};
use super::edits::Targets;
use super::graph_editor::GraphEditorState;
use super::hierarchy_crusty::CHANGED_DOT;
use super::icons::{own_colors, paint_icon};
use super::inspector_panel::{InspectorPanel, InspectorRequest};
use super::instance_strip_crusty::{instance_strip, InstanceEdit};
use super::instances::Target;
use super::keymap::{Action, Keymap};
use super::object_values::ObjectPick;
use super::object_values_crusty::{object_value_rows, read_object_values, SceneObjects};
use super::pick_list::{self, Pick, PickList, Picked, Picture};
use super::picture::{PictureChange, Playback};
use super::prefab_apply::Applied;
use super::read_rows::{number_slot, read_out, slot, word, Pictures, Piece, ReadRows};
use super::row_layout::{
    center_checkbox, draw_label, label_of, label_width, End, LabelOf, END_W, FIELD_H, MARGIN,
};
use super::rows::{
    field_label, is_hidden, is_pointed, unknown, Back, Colors, Edit, OfPrefab, Request, Rows,
};
use super::sculpt_mode::{SculptMode, RADIUS_RANGE, TOOLS};
use super::search_field::{search_field, SEARCH_H};
use super::theme::Palette;
use super::widgets::segmented_control;
use super::{HierarchyPanel, Selection};
use crate::engine::animation::{AnimationPlayer, PlaybackState, SkeletonInstance};
use crate::engine::assets::model_loader::BoneData;
use crate::engine::ecs::resources::PlayMode;
use crate::engine::ecs::{
    sky, ComponentRegistry, KeptData, MeshRenderer, Name, ParticleEffect, SceneView, Transform,
};
use crate::engine::physics::Collider;
use crate::engine::scene::instance::{part_of, without_case, Instance};
use crate::engine::scene::is_prefab;
use crate::engine::scene::links::{Override, Part, TRANSFORM};
use game_shared::sculpt::Tool;

const HEADER_H: f32 = 40.0;
/// The section with what the game does right now.
const LIVE: &str = "Live";
/// Of what it says when the search finds nothing.
const NOTHING_H: f32 = 150.0;
/// Of the line that says that the game runs: that of the bar of a section.
const STRIP_H: f32 = 26.0;
/// What a search field needs beside its hint: the glass, the edges and the \u{d7}.
const HINT_ROOM: f32 = 56.0;
/// Below the last row, so that the edge of the panel does not touch it.
const END_PAD: f32 = 8.0;
/// How far right the rows of a section begin, below its picture.
pub(super) const BODY_X: f32 = 24.0;
/// Where the mark is that opens and closes one.
pub(super) const CHEVRON_X: f32 = 13.0;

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
    pub keymap: &'a Keymap,
    /// The open graphs, by path: they can have variables their files do not.
    pub graph_editors: &'a HashMap<String, GraphEditorState>,
    /// Streamed-world object info, shown read-only when the world row is
    /// selected in the hierarchy.
    pub world_object: Option<&'a super::world_object::WorldObjectInfo>,
    /// The brush for the ground of that. `None` while it cannot be sculpted.
    pub sculpt: Option<&'a mut SculptMode>,
    /// `true` when `physics_rapier` is not running this session (39.8 D7).
    /// Physics components still edit, save and load exactly as before — they
    /// just do nothing — so the inspector says so rather than pretending.
    pub physics_inactive: bool,
    pub scripting_inactive: bool,
    /// Claw scripts do not run in this world: the plugin is off, or it is not
    /// the world the editor started with.
    pub claw_inactive: bool,
    pub settings: SceneSettings<'a>,
    /// What was applied to a prefab that is not saved since.
    pub waiting: &'a [Applied],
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
                asset_browser,
                icons,
                keymap,
                graph_editors,
                world_object,
                sculpt,
                physics_inactive,
                scripting_inactive,
                claw_inactive,
                settings,
                waiting,
            } = ctx;
            panel.physics_inactive = *physics_inactive;
            panel.scripting_inactive = *scripting_inactive;
            panel.claw_inactive = *claw_inactive;
            let read_only = *play_mode != PlayMode::Edit;

            if selection.world_selected() {
                match world_object {
                    Some(info) => render_world_info(ui, info, icons, sculpt.as_deref_mut(), keymap),
                    None => render_empty_state(ui),
                }
                return;
            }

            if read_only {
                live_strip(ui, *play_mode);
            }
            let Some(entity) = selection.primary() else {
                let request = render_scene_settings(ui, *scene, settings, icons, read_only);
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
            let shown = Shown {
                scene: *scene,
                icons,
                help_key: keymap
                    .chord_label(Action::COMPONENT_HELP)
                    .unwrap_or_default(),
                graph_editors,
                entity,
                ids: &ids,
                targets: Targets {
                    scene: *scene,
                    registry,
                    entities: selection.all(),
                },
                parts: match read_only {
                    true => Vec::new(),
                    false => {
                        let all = selection.all().iter();
                        all.map(|it| ShownPart::of(*scene, *it)).collect()
                    }
                },
            };
            render_header(ui, panel, &shown, read_only);
            render_tools(ui, panel, &shown, read_only);

            let avail_h = ui.available_size().y;
            ScrollArea::new(avail_h)
                .auto_shrink(false)
                .keep_gutter()
                .inset(0.0)
                // Also while the game runs: the rows stay where they are.
                .spacing(4.0)
                .show(ui, |ui| {
                    let top = ui.cursor().y;
                    if read_only {
                        let paused = *play_mode == PlayMode::Paused;
                        read_components(ui, panel, &shown, asset_browser, paused);
                        say_nothing_found(ui, panel, top);
                        ui.add_space(END_PAD);
                        return;
                    }
                    if panel.matches_filter("Prefab") {
                        let is_open = &mut panel.shows_changes;
                        let edit = instance_strip(
                            ui,
                            &shown.targets,
                            asset_browser,
                            icons,
                            waiting,
                            is_open,
                        );
                        if let Some(edit) = edit {
                            panel.instance_edit = Some(edit);
                        }
                    }
                    render_components(ui, panel, &shown, asset_browser);
                    say_nothing_found(ui, panel, top);
                    ui.add_space(END_PAD);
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
fn render_header(ui: &mut Ui, panel: &mut InspectorPanel, shown: &Shown<'_>, read_only: bool) {
    let style = ui.style();
    let icon = match shown.is_one() {
        true if shown.is_instance() => "prefab",
        true => HierarchyPanel::entity_icon_stem(shown.scene, shown.entity),
        false => "group",
    };
    let (tile, line) = header_tile(ui, shown.icon(icon));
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
    let y = tile.max.y - font - 3.0;
    let mut end = right;
    let about = match entities {
        [entity] => {
            let id = format!("ID {}", entity.id());
            let mono = FontFamily::Mono;
            end -= ui.painter().measure_text_family(&id, font, None, mono).x;
            let at = Pos2::new(end, y);
            ui.painter().text_family(at, &id, font, dim, None, mono);
            let registry = shown.targets.registry.iter();
            let count = registry.filter(|it| it.is_in(scene.world(), *entity));
            match count.count() {
                1 => "1 component".to_string(),
                count => format!("{count} components"),
            }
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
        let add = Button::new("Add").icon(shown.icons.get("add").copied());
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

/// The picture of what the panel shows, in its tile. Returns the tile, and the line of the
/// name beside it.
fn header_tile(ui: &mut Ui, icon: Option<TextureId>) -> (Rect, Rect) {
    let style = ui.style();
    let room = ui.available();
    let at = Pos2::new(room.min.x + MARGIN, ui.cursor().y + 4.0);
    ui.allocate(Vec2::new(room.width(), HEADER_H + 10.0));
    let tile = Rect::from_min_size(at, Vec2::splat(HEADER_H));
    ui.painter()
        .rect_filled(tile, style.rounding.widget, style.palette.window);
    let (border, color) = (style.metrics.border, style.palette.stroke);
    ui.painter()
        .rect_stroke(tile, style.rounding.widget, border, color);
    if let Some(icon) = icon {
        paint_icon(ui, icon, tile.center(), 24.0, own_colors(false));
    }
    let left = tile.max.x + 8.0;
    let right = (room.max.x - MARGIN).max(left);
    let line = Rect::from_min_max(
        Pos2::new(left, tile.min.y),
        Pos2::new(right, tile.min.y + FIELD_H),
    );
    (tile, line)
}

/// The scene the way the game sees it: which camera it starts with, the gravity, and
/// whether its collision is cooked. In the rows of a component, but none of it is set
/// here: the button at the end of a row leads to where it is.
fn render_scene_settings(
    ui: &mut Ui,
    scene: SceneView<'_>,
    settings: &SceneSettings,
    icons: &HashMap<String, TextureId>,
    read_only: bool,
) -> Option<InspectorRequest> {
    let mut request = None;
    let name = match settings.name {
        "" => "Untitled Scene",
        name => name,
    };
    let style = ui.style();
    let (dim, text) = (style.palette.text_secondary, style.palette.text);
    let in_prefab = is_prefab(settings.file);
    let kind = if in_prefab { "Prefab" } else { "Scene" };
    let icon = |name: &str| icons.get(name).copied();
    let picture = icon(&kind.to_lowercase());

    let (tile, line) = header_tile(ui, picture);
    pick_list::line_text(ui, line.min.x, line, line.width(), name, text);
    let small = style.fonts.small;
    let about = match (in_prefab, read_only) {
        (true, _) => "The light and the sky here are not saved",
        (false, true) => "Select an entity to see its values",
        (false, false) => "Select an entity to edit its components",
    };
    let about = ui.painter().elide(about, small, line.width(), Elide::End);
    let at = Pos2::new(line.min.x, tile.max.y - small - 3.0);
    ui.painter().text(at, &about, small, dim, None);
    ui.add_space(4.0);

    // In the same frame as the components of an entity, so that the rows are where
    // those are.
    let area = ScrollArea::new(ui.available_size().y).auto_shrink(false);
    let area = area.keep_gutter().inset(0.0).spacing(4.0);
    area.show(ui, |ui| {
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
    component_section(ui, Bar::new(icon(&kind.to_lowercase()), kind), |ui| {
        property_row(ui, "File", |ui| {
            let room = slot(ui, ui.available());
            match settings.file {
                "" => read_out(ui, room, &[word("Not saved yet", dim)], ""),
                file => {
                    // Always the path below the content folder, with its ending. Of one
                    // that does not fit, the end is what counts.
                    let font = ui.style().fonts.body;
                    let shown = ui.painter().elide(file, font, room.width(), Elide::Start);
                    read_out(ui, room, &[word(&shown, text)], file);
                    if shown != file && ui.contains_pointer(room) {
                        show_tooltip_for(ui, room, file);
                    }
                    false
                }
            };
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
            let left = room.min.x + 20.0;
            if let Some(icon) = icon("camera") {
                let at = Pos2::new(room.min.x + 8.0, room.center().y);
                paint_icon(ui, icon, at, 16.0, own_colors(false));
            }
            let room = Rect::from_min_max(Pos2::new(left, room.min.y), room.max);
            read_out(ui, room, &[word(&name, text)], &name);
            let tip = format!("Select {name}\nThe game starts with this camera.");
            if row_action(ui, all, icon("locate"), "Select", &tip) {
                *request = Some(InspectorRequest::Select(entity));
            }
        });

        group_label(ui, "Physics");
        property_row(ui, "Gravity", |ui| {
            let all = ui.available();
            let number = format_number(settings.gravity_z, 1, 2);
            number_slot(ui, all, &number, "m/s\u{b2}");
            let tip = "Open Project Settings \u{25b8} Physics\nGravity is the same in every scene.";
            if !read_only && row_action(ui, all, icon("settings"), "Change\u{2026}", tip) {
                *request = Some(InspectorRequest::OpenPhysicsSettings);
            }
        });

        let needs_cook = settings.collision == CookedCollision::Missing && !read_only;
        let cooks = property_row(ui, "Collision", |ui| {
            let all = ui.available();
            let room = slot(ui, all);
            // Short enough for a narrow panel: the tooltip has the sentence.
            let (state, text, tip) = match settings.collision {
                CookedCollision::Current => (
                    Some(true),
                    "Cooked",
                    "The game's collision is built from the scene as it is saved.",
                ),
                CookedCollision::Missing => (
                    Some(false),
                    "Needs cooking",
                    "The scene has no collision for the game yet.",
                ),
                CookedCollision::Unsaved => (
                    None,
                    "On save",
                    "The collision is cooked when you save the scene.",
                ),
                CookedCollision::Cooking => (
                    None,
                    "Cooking\u{2026}",
                    "The game's collision is being built.",
                ),
            };
            state_text(ui, room, state, text, tip, icons);
            if !needs_cook {
                return false;
            }
            // Below its state, as the buttons of an asset: both side by side have room in
            // no narrow panel.
            let cook = Button::new("Cook").tooltip(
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

/// A state in a row that cannot be changed: its picture and its word, so that the colour
/// is not all that says it. `None` is one that is neither good nor bad. `tip` says more
/// about it to somebody who points at it.
fn state_text(
    ui: &mut Ui,
    room: Rect,
    state: Option<bool>,
    text: &str,
    tip: &str,
    icons: &HashMap<String, TextureId>,
) {
    let palette = ui.style().palette;
    let (icon, words) = match state {
        Some(true) => ("success", palette.text),
        Some(false) => ("warning", palette.text),
        None => ("info", palette.text_secondary),
    };
    if let Some(&icon) = icons.get(icon) {
        let at = Pos2::new(room.min.x + 8.0, room.center().y);
        paint_icon(ui, icon, at, 16.0, own_colors(false));
    }
    let words = [word(text, words)];
    let all = room;
    let room = Rect::from_min_max(Pos2::new(room.min.x + 20.0, room.min.y), room.max);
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
/// value of the row is set.
fn row_action(ui: &mut Ui, room: Rect, icon: Option<TextureId>, name: &str, tip: &str) -> bool {
    let at = Pos2::new(room.max.x + 4.0, room.min.y + 2.0);
    let rect = Rect::from_min_size(at, Vec2::splat(FIELD_H - 4.0));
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

/// The tools that shape the ground.
fn render_brush(ui: &mut Ui, icon: Option<TextureId>, mode: &mut SculptMode, keymap: &Keymap) {
    component_section(ui, Bar::new(icon, "Landscape"), |ui| {
        let line = ui.allocate(Vec2::new(ui.available_size().x - END_W, FIELD_H));
        let labels = TOOLS.map(|(_, label)| label);
        let at = TOOLS.iter().position(|(tool, _)| *tool == mode.tool);
        let active = at.filter(|_| mode.is_on()).unwrap_or(usize::MAX);
        if let Some(clicked) = segmented_control(ui, "sculpt tool", line, &labels, active, true) {
            match clicked == active {
                true => mode.turn_off(),
                false => mode.turn_on(),
            }
            mode.tool = TOOLS[clicked].0;
        }
        ui.add_space(4.0);
        let radius = "How far the brush reaches from its middle.";
        let falloff = "How much of the brush fades out towards its edge.";
        let strength = "How much it does each time that it comes down. It does so while it \
                        moves, and while the button is held.";
        let percent = 0.0..=100.0;
        // Metres with one decimal, as everywhere. A share of the whole has its line: the
        // reach of the brush is no part of anything.
        for (label, value, range, unit, tip, less, more) in [
            (
                "Radius",
                &mut mode.radius,
                RADIUS_RANGE,
                "m",
                radius,
                Action::BRUSH_SMALLER,
                Action::BRUSH_LARGER,
            ),
            (
                "Falloff",
                &mut mode.falloff,
                percent.clone(),
                "%",
                falloff,
                Action::BRUSH_HARDER,
                Action::BRUSH_SOFTER,
            ),
            (
                "Strength",
                &mut mode.strength,
                percent,
                "%",
                strength,
                Action::BRUSH_WEAKER,
                Action::BRUSH_STRONGER,
            ),
        ] {
            let is_share = unit == "%";
            property_row(ui, label, |ui| {
                let width = ui.available_size().x;
                let field = DragValue::new(value).range(range).speed(0.5).unit(unit);
                // Metres have their digits from the unit; a share is whole.
                let field = if is_share { field.decimals(0) } else { field };
                let field = field.width(width).height(FIELD_H);
                let field = field.range_line(is_share).fill(ui.style().palette.input);
                let field = field.show(ui);
                if field.hovered {
                    let key = |action| keymap.chord_label(action).unwrap_or_default();
                    let text = format!("{label} ({} and {})\n{tip}", key(less), key(more));
                    Tooltip::new(text).show_for(ui, field.rect);
                }
            });
            ui.add_space(4.0);
        }
        brush_hints(ui, mode);
        crusty_gui::widgets::Note::new("Objects on the ground stay where they are.").show(ui);
    });
}

/// What the mouse does with the brush that is on, as the keys of every other view are said.
fn brush_hints(ui: &mut Ui, mode: &SculptMode) {
    if !mode.is_on() {
        crusty_gui::widgets::Note::new("Choose a tool to sculpt the ground.").show(ui);
        return;
    }
    let back = ("Esc", "Take back");
    let hints: &[(&str, &str)] = match mode.tool {
        Tool::Raise => &[("Drag", "Raise"), ("Shift", "Lower"), back],
        Tool::Lower => &[("Drag", "Lower"), ("Shift", "Raise"), back],
        Tool::Smooth => &[("Drag", "Even out"), back],
        Tool::Flatten => &[("Drag", "Level to where it begins"), back],
    };
    let width = ui.available_size().x - END_W;
    let line = ui.allocate(Vec2::new(width, HintStrip::HEIGHT));
    HintStrip::new(hints).show_in(ui, line);
}

/// Read-only streamed-world details (UE Landscape "Information" style).
fn render_world_info(
    ui: &mut Ui,
    info: &super::world_object::WorldObjectInfo,
    icons: &HashMap<String, TextureId>,
    sculpt: Option<&mut SculptMode>,
    keymap: &Keymap,
) {
    let style = ui.style();
    let (text, dim) = (style.palette.text, style.palette.text_secondary);
    let icon = |name: &str| icons.get(name).copied();
    let (tile, line) = header_tile(ui, icon("terrain"));
    pick_list::line_text(ui, line.min.x, line, line.width(), &info.name, text);
    let small = style.fonts.small;
    let at = Pos2::new(line.min.x, tile.max.y - small - 3.0);
    ui.painter().text(at, "Streamed world", small, dim, None);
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
    let area = ScrollArea::new(ui.available_size().y).auto_shrink(false);
    let area = area.keep_gutter().inset(0.0).spacing(4.0);
    area.show(ui, |ui| {
        if let Some(sculpt) = sculpt {
            render_brush(ui, icon("terrain"), sculpt, keymap);
        }
        component_section(ui, Bar::new(icon("info"), "Information"), |ui| {
            for (label, value, unit, help) in rows {
                help_row(ui, label, help, |ui| match unit {
                    "" => {
                        let room = slot(ui, ui.available());
                        read_out(ui, room, &[word(&value, text)], &value);
                    }
                    unit => number_slot(ui, ui.available(), &value, unit),
                });
            }
        });
    });
}

// ── Section / row helpers ────────────────────────────────────────────────

/// The bar at the top of a component section.
struct Bar<'a> {
    icon: Option<TextureId>,
    title: &'a str,
    /// With the dot of something that is not as in the prefab.
    is_changed: bool,
    /// Behind the title, quieter: the state that it is in.
    state: Option<&'a str>,
    /// The key of its help, for one that has any.
    help: Option<&'a str>,
    removable: bool,
    /// What its menu does with the values of a component.
    values: Option<Values>,
    /// Its menu has a button, with this picture. Without one a right-click opens it.
    more: Option<Option<TextureId>>,
}

/// Why the menu of a component cannot do something with its values: `None` if it can.
#[derive(Clone, Copy, Default)]
struct Values {
    no_reset: Option<&'static str>,
    no_copy: Option<&'static str>,
    no_paste: Option<&'static str>,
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

impl<'a> Bar<'a> {
    fn new(icon: Option<TextureId>, title: &'a str) -> Self {
        Self {
            icon,
            title,
            is_changed: false,
            state: None,
            help: None,
            removable: false,
            values: None,
            more: None,
        }
    }
}

/// Component section: header bar with chevron, picture and title, collapsible body.
fn component_section(ui: &mut Ui, bar: Bar<'_>, body: impl FnOnce(&mut Ui)) -> Option<Chosen> {
    let Bar {
        icon,
        title,
        is_changed,
        state,
        help,
        removable,
        values,
        more,
    } = bar;
    let style = ui.style();
    let panel_rect = ui.available();
    let (left, right) = (panel_rect.min.x, panel_rect.max.x);

    let header_h = 26.0;
    let header_rect = ui.allocate(Vec2::new(panel_rect.width(), header_h));
    let sid = Id::new("inspector_section").with(title);
    // The button of the menu is where the arrows of the rows are, and no part of what
    // opens and closes the section.
    let has_menu = removable || help.is_some() || values.is_some();
    let menu_rect = Rect::from_min_size(
        Pos2::new(right - END_W + 4.0, header_rect.min.y + 3.0),
        Vec2::splat(FIELD_H - 4.0),
    );
    let title_end = match more {
        Some(_) => menu_rect.min.x - 2.0,
        None => right - MARGIN,
    };
    let fold = Rect::from_min_max(header_rect.min, Pos2::new(title_end, header_rect.max.y));
    // Before `interact`, which itself creates the memory entry.
    let first_time = ui.ctx().memory.get(sid).is_none();
    ui.name_next(title);
    let resp = ui.interact(sid, fold);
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
    if let Some(node) = ui.record(sid, WidgetKind::Header, title, header_rect) {
        node.checked = Some(open);
    }

    let bg = if resp.hovered {
        style.palette.hover
    } else {
        style.palette.header
    };
    // To the edge of the panel, below the scroll bar: all bars end at one edge.
    let edge = ui.clip_rect().max.x.max(right);
    let header_bg_rect = Rect::from_min_max(
        Pos2::new(left, header_rect.min.y),
        Pos2::new(edge, header_rect.max.y),
    );
    ui.painter().rect_filled(header_bg_rect, 0.0, bg);
    for y in [header_rect.min.y, header_rect.max.y] {
        ui.painter().line_segment(
            Pos2::new(left, y),
            Pos2::new(edge, y),
            1.0,
            style.palette.stroke,
        );
    }

    let center = Pos2::new(
        left + CHEVRON_X,
        (header_rect.min.y + header_rect.max.y) * 0.5,
    );
    chevron(ui, center, open, resp.hovered);

    let mut x = left + BODY_X;
    if let Some(icon) = icon {
        let center = Pos2::new(x + 8.0, header_rect.center().y);
        paint_icon(ui, icon, center, 16.0, own_colors(false));
        x += 22.0;
    }
    let dot = match is_changed {
        true => CHANGED_DOT + 8.0,
        false => 0.0,
    };
    let (room, color) = (title_end - dot - x, style.palette.text);
    pick_list::line_text(ui, x, header_rect, room, title, color);
    if let Some(state) = state {
        let font = style.fonts.body;
        let x = x + ui.painter().measure_text(title, font, None).x + 8.0;
        let dim = style.palette.text_secondary;
        pick_list::line_text(ui, x, header_rect, title_end - x, state, dim);
        let id = ui.alloc_id(("state", title));
        ui.named(title, |ui| {
            ui.name_next("state");
            ui.record(id, WidgetKind::Label, state, header_rect);
        });
    }
    if is_changed {
        // Beside the button of the menu, above the arrows.
        let at = Pos2::new(title_end - CHANGED_DOT, header_rect.center().y);
        let color = style.palette.accent_active;
        ui.painter().circle_filled(at, CHANGED_DOT * 0.5, color);
    }

    let mut chosen = None;
    if has_menu {
        let clicked = more.is_some_and(|icon| {
            let button = Button::new("").icon(icon).ghost();
            // The keys stay where they are: Ctrl+Z must still undo.
            let button = button.tooltip("Component Menu").takes_focus(false);
            ui.named(title, |ui| {
                ui.name_next("menu");
                button.at(menu_rect).show(ui).clicked
            })
        });
        let below = Pos2::new(menu_rect.min.x, menu_rect.max.y);
        let at = context_menu_opens(ui, header_rect).or(clicked.then_some(below));
        context_menu_at(ui, ("inspector_section_ctx", title), at, |ui| {
            ui.named(title, |ui| {
                chosen = section_menu(ui, values, removable, help);
            });
        });
    }

    if open {
        ui.horizontal(|ui| {
            ui.add_space(BODY_X);
            // A section's rows are under its title: `Transform/Position/x`.
            ui.named(title, |ui| ui.vertical(|ui| body(ui)));
        });
        ui.add_space(2.0);
    }

    chosen
}

/// The menu of a section: what can be done with the values of the component, the way to
/// take it away, and its help.
fn section_menu(
    ui: &mut Ui,
    values: Option<Values>,
    removable: bool,
    help: Option<&str>,
) -> Option<Chosen> {
    let mut chosen = None;
    if let Some(values) = values {
        for (label, why, does) in [
            ("Reset to Defaults", values.no_reset, Chosen::Reset),
            ("Copy Values", values.no_copy, Chosen::Copy),
            ("Paste Values", values.no_paste, Chosen::Paste),
        ] {
            if ui.menu_item_blocked(label, None, why) {
                chosen = Some(does);
            }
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
        if ui.menu_item_danger("Remove Component", None, None) {
            chosen = Some(Chosen::Remove);
        }
    }
    chosen
}

/// What a click opens (▶) or closes (▼), drawn like in the hierarchy.
pub(super) fn chevron(ui: &mut Ui, center: Pos2, open: bool, hovered: bool) {
    let palette = ui.style().palette;
    let color = match hovered {
        true => palette.accent_active,
        false => palette.text_secondary,
    };
    let s = 3.5;
    let points = match open {
        true => [(-s, -s * 0.45), (0.0, s * 0.55), (s, -s * 0.45)],
        false => [(-s * 0.45, -s), (s * 0.55, 0.0), (-s * 0.45, s)],
    };
    let [a, m, b] = points.map(|(x, y)| Pos2::new(center.x + x, center.y + y));
    ui.painter().line_segment(a, m, 1.5, color);
    ui.painter().line_segment(m, b, 1.5, color);
}

/// A row that is no field of a component: its label, then what `value` draws.
fn property_row<R>(ui: &mut Ui, label: &str, value: impl FnOnce(&mut Ui) -> R) -> R {
    help_row(ui, label, "", value)
}

/// The same, with what the row is for in the tooltip of its label.
fn help_row<R>(ui: &mut Ui, label: &str, help: &str, value: impl FnOnce(&mut Ui) -> R) -> R {
    let width = ui.available_size().x;
    let line = ui.allocate(Vec2::new(width, FIELD_H));
    let start = label_width(width);
    let text = LabelOf {
        text: label,
        help,
        ..Default::default()
    };
    draw_label(ui, line, line, text, start);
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
    /// That of [`Action::COMPONENT_HELP`].
    help_key: String,
    graph_editors: &'a HashMap<String, GraphEditorState>,
    /// The first of them, whose values the rows show.
    entity: Entity,
    ids: &'a [Uuid],
    targets: Targets<'a>,
    /// Which part of an instance each of them is.
    parts: Vec<Option<ShownPart>>,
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

    /// Whether the first of them is one, also one inside another.
    fn is_instance(&self) -> bool {
        let Some((root, at)) = part_of(self.scene.world(), self.entity) else {
            return false;
        };
        let instance = self.scene.get::<&Instance>(root);
        at.is_empty() || instance.is_ok_and(|it| it.prefab_at(&at).is_some())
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
        // Each object has a place.
        let removable = !component.is::<Transform>();
        let back = shown.back_of(key);
        let bar = Bar {
            is_changed: shown.is_changed(ty),
            help: Some(&shown.help_key),
            removable,
            values: Some(values_menu(panel, ty, &values, &back)),
            more: Some(shown.icon("more")),
            ..Bar::new(shown.icon(icon_of(key)), &title)
        };
        let top = ui.cursor();
        let chosen = component_section(ui, bar, |ui| {
            if let Some(entity) = note_strips(ui, shown, &notes_of_all(key, panel, shown)) {
                panel.request = Some(InspectorRequest::Select(entity));
            }
            if component.is::<ParticleEffect>() && all {
                preset_row(ui, panel, shown);
            }
            component_rows(ui, panel, shown, assets, key, &fields, &values, &back);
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
            Some(Chosen::Copy) => panel.copied = values.first().map(|it| (key.clone(), it.clone())),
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
fn values_menu(panel: &InspectorPanel, ty: &Type, values: &[Value], back: &Back) -> Values {
    let default = ty.default_value();
    let first = values.first();
    let is_copied = |(key, _): &(schema::Name, Value)| *key == ty.key;
    Values {
        no_reset: match back {
            Back::ToDefault if values.iter().all(|it| *it == default) => {
                Some("All of it is as in a new one")
            }
            Back::ToDefault => None,
            _ => Some("It follows its prefab: the arrows of the rows lead back to that"),
        },
        no_copy: match values.iter().all(|it| Some(it) == first) {
            true => None,
            false => Some("They do not have the same values. Select one entity"),
        },
        no_paste: match &panel.copied {
            Some(copied) if is_copied(copied) => None,
            Some(_) => Some("The values that were copied are of another component"),
            None => Some("Copy the values of such a component first"),
        },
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
/// game does not run. Nothing here can be changed.
fn read_components(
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
    for component in shown.targets.registry.iter() {
        let all_of = |read: &dyn Fn(Entity) -> Option<Value>| {
            let values = shown.targets.entities.iter().map(|it| read(*it));
            values.collect::<Option<Vec<Value>>>()
        };
        let Some(values) = all_of(&|it| component.read(scene.world(), it)) else {
            continue;
        };
        let live = all_of(&|it| component.live(scene.world(), it).map(Value::Struct));
        let live = live.unwrap_or_default();
        let title = label_of(&component.ty.key);
        refresh_variables(panel, shown, component.ty, &values);
        let fields = shown_fields(panel, shown, component.ty, &title, &live, true);
        let fields = fields.unwrap_or_default();
        if !fields.is_empty() && !live.is_empty() {
            lives.push(Live {
                ty: component.ty,
                title: title.clone(),
                fields,
                values: live,
            });
        }
        if let Some(saved) = shown_fields(panel, shown, component.ty, &title, &values, false) {
            all.push((component.ty, title, saved, values));
        }
    }
    if !lives.is_empty() {
        // One name for what the game does right now, whether it runs or stands still: its
        // picture says which, and so does the line at the top of the panel.
        let icon = if paused { "pause" } else { "play" };
        component_section(ui, Bar::new(shown.icon(icon), LIVE), |ui| {
            for live in &lives {
                live_rows(ui, panel, shown, &objects, live);
            }
        });
    }
    for (ty, title, mut fields, values) in all {
        let Some((value, others)) = values.split_first() else {
            return;
        };
        let key = &ty.key;
        // Without the button of its menu: nothing of it can be changed now.
        let bar = Bar {
            help: Some(&shown.help_key),
            ..Bar::new(shown.icon(icon_of(key)), &title)
        };
        let top = ui.cursor();
        let chosen = component_section(ui, bar, |ui| {
            // What the rows say while the game does not run is true now, too.
            if let Some(entity) = note_strips(ui, shown, &notes_of_all(key, panel, shown)) {
                panel.request = Some(InspectorRequest::Select(entity));
            }
            let mut rows = ReadRows::new(&objects, others);
            rows.help_key = &shown.help_key;
            rows.pictures = Some(Pictures {
                assets: &mut *assets,
                icons: shown.icons,
            });
            in_groups(&mut fields);
            let mut group = "";
            for field in fields {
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
                        let all: Vec<_> = values.iter().map(|it| it.field(&field.key)).collect();
                        read_object_values(ui, &mut rows, &panel.variables.list, &all);
                    }
                    RowsOf::Field => rows.field(ui, field, now),
                }
                if is_pointed(ui, top) {
                    let path = path_in(field, rows.pointed.take());
                    panel.pointed = Some((key.clone(), path));
                }
            }
        });
        after_section(ui, panel, key, top, chosen);
    }
}

/// The name of one component in the live block, then its states and its numbers.
fn live_rows(
    ui: &mut Ui,
    panel: &mut InspectorPanel,
    shown: &Shown<'_>,
    objects: &SceneObjects<'_>,
    live: &Live<'_>,
) {
    let Some((value, others)) = live.values.split_first() else {
        return;
    };
    let start = ui.cursor();
    group_label(ui, &live.title);
    let mut rows = ReadRows::new(objects, others);
    rows.help_key = &shown.help_key;
    rows.is_live = true;
    let is_switch = |it: &&&Field| it.kind == Kind::Bool;
    let switches: Vec<&Field> = live.fields.iter().filter(is_switch).copied().collect();
    ui.named(&live.title, |ui| {
        if !switches.is_empty() {
            ui.add_space(2.0);
            rows.switches(ui, &switches, value);
        }
        for field in live.fields.iter().filter(|it| it.kind != Kind::Bool) {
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

/// Says once for the whole panel why nothing in it can be changed, and the key that ends
/// that: the same key at the same place, whether the game runs or stands still. A quiet
/// line: the frame of the viewport, its chip and the status bar say the state as well.
fn live_strip(ui: &mut Ui, mode: PlayMode) {
    let status = Palette::invariant_status();
    let (state, about, color) = match mode {
        PlayMode::Paused => ("Paused", "Read-only until you stop", status.warning),
        _ => ("Playing", "Read-only while the game runs", status.success),
    };
    let style = ui.style();
    let font = style.fonts.body;
    let width = ui.available_size().x;
    let strip = ui.allocate(Vec2::new(width, STRIP_H));
    ui.painter().rect_filled(strip, 0.0, style.palette.header);
    let (from, to) = (Pos2::new(strip.min.x, strip.max.y), strip.max);
    ui.painter()
        .line_segment(from, to, 1.0, style.palette.stroke);
    // The dot of the chip in the viewport and of the status bar.
    let dot = Pos2::new(strip.min.x + MARGIN + 4.0, strip.center().y);
    ui.painter().circle_filled(dot, 4.0, color);
    let left = dot.x + 4.0 + 8.0;
    // The key is not in the key map: it is the same in every project.
    let hint = HintStrip::new(&[("F5", "Stop")]);
    let hint_w = hint.width(ui);
    let mut end = strip.max.x - MARGIN;
    let medium = FontFamily::Medium;
    let state_w = ui
        .painter()
        .measure_text_family(state, font, None, medium)
        .x;
    // In a narrow panel the key goes first: the toolbar has it, too.
    if end - left >= state_w + hint_w + MARGIN {
        let at = Pos2::new(end - hint_w, strip.min.y);
        hint.show_in(ui, Rect::from_min_max(at, Pos2::new(end, strip.max.y)));
        end = at.x - MARGIN;
    }
    let about_w = ui.painter().measure_text(about, font, None).x;
    let about = match end - left >= state_w + 8.0 + about_w {
        true => about,
        false => "Read-only",
    };
    let room = Rect::from_min_max(Pos2::new(left, strip.min.y), Pos2::new(end, strip.max.y));
    let words = [
        Piece::new(state, medium, style.palette.text),
        word("  ", style.palette.text),
        word(about, style.palette.text_secondary),
    ];
    ui.name_next("state");
    read_out(ui, room, &words, state);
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
    if !dim.is_empty() && note_strip(ui, shown, "info", &dim, sky.map(|_| "Select Sky")) {
        leads_to = sky;
    }
    for note in notes.iter().filter(|note| !is_dim(note)) {
        note_strip(ui, shown, "warning", &[text_of(note)], None);
    }
    leads_to
}

/// Some lines on one quiet ground, with the picture that says what kind they are, and
/// below them a button if they name a place to go to. Returns whether it was clicked.
fn note_strip(
    ui: &mut Ui,
    shown: &Shown<'_>,
    icon: &str,
    lines: &[&str],
    button: Option<&str>,
) -> bool {
    const ICON: f32 = 16.0;
    const PAD: f32 = 6.0;
    let style = ui.style();
    let font = style.fonts.body;
    let color = match icon {
        "warning" => style.palette.text,
        _ => style.palette.text_secondary,
    };
    let width = ui.available_size().x - END_W;
    let left = PAD + ICON + PAD;
    let wrap = Some(width - left - PAD);
    let heights: Vec<f32> = lines
        .iter()
        .map(|line| ui.painter().measure_text(line, font, wrap).y)
        .collect();
    let gaps = 2.0 * lines.len().saturating_sub(1) as f32;
    let text_h = (heights.iter().sum::<f32>() + gaps).max(ICON);
    let button_h = button.map_or(0.0, |_| PAD + FIELD_H);
    let strip = ui.allocate(Vec2::new(width, text_h + button_h + 2.0 * PAD));
    ui.painter()
        .rect_filled(strip, style.rounding.widget, style.palette.header);
    if let Some(icon) = shown.icon(icon) {
        let at = Pos2::new(
            strip.min.x + PAD + ICON * 0.5,
            strip.min.y + PAD + ICON * 0.5,
        );
        paint_icon(ui, icon, at, ICON, own_colors(false));
    }
    let mut y = strip.min.y + PAD;
    for (line, height) in lines.iter().zip(heights) {
        let at = Pos2::new(strip.min.x + left, y);
        ui.painter().text(at, line, font, color, wrap);
        let row = Rect::from_min_size(at, Vec2::new(width - left, height));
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
    let at = Pos2::new(strip.min.x + left, strip.max.y - PAD - FIELD_H);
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
) {
    let title = label_of(key);
    if !panel.matches_filter(&title) && !panel.matches_filter(key) {
        return;
    }
    let why = match shown.targets.registry.get(key) {
        Some(_) => "This build cannot read it",
        None => "This build does not know it",
    };
    let bar = Bar {
        removable: true,
        more: Some(shown.icon("more")),
        ..Bar::new(shown.icon("file"), &title)
    };
    let chosen = component_section(ui, bar, |ui| {
        crusty_gui::widgets::Note::new(why).warning().show(ui);
        let dim = ui.style().palette.text_secondary;
        let stays = "It does nothing, and stays in the file of the scene as it is";
        Label::new(stays).color(dim).show(ui);
        if let Some(Value::Raw(text)) = value {
            property_row(ui, "In the file", |ui| row_path(ui, text));
        }
    });
    if chosen == Some(Chosen::Remove) {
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
    back: &Back,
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
    rows.help_key = &shown.help_key;
    rows.others = Cow::Borrowed(others);
    rows.back = back.clone();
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

/// The label and the description of one of `count` slots.
fn material_slot(field: &Field, place: usize, count: usize, own: Value) -> (String, Field) {
    let label = match count {
        1 => "Material".to_string(),
        _ => format!("Material {place}"),
    };
    let key = schema::Name::from(format!("material {place}"));
    let slot = Field {
        help: field.help.clone(),
        ..Field::new(key, Kind::Asset("material".into()), own)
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
        let (label, slot) = material_slot(field, place, count, shown(first));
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
    let mut request = None;
    for place in 0..count {
        let shown = |it: &Materials<'_>| Value::Text(it.shown(place).into());
        let (label, slot) = material_slot(field, place, count, shown(first));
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
            }));
        }
    }
    request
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

/// The name of a group of rows, with a line to the end of the section.
fn group_label(ui: &mut Ui, text: &str) {
    if text.is_empty() {
        return;
    }
    let style = ui.style();
    let (font, color) = (style.fonts.small, style.palette.text_secondary);
    let mono = FontFamily::Mono;
    let text = text.to_uppercase();
    let width = ui.available_size().x;
    let row = ui.allocate(Vec2::new(width, 18.0));
    let size = ui.painter().measure_text_family(&text, font, None, mono);
    let mid = row.center().y;
    let at = Pos2::new(row.min.x, mid - size.y * 0.5);
    ui.painter().text_family(at, &text, font, color, None, mono);
    let from = Pos2::new(row.min.x + size.x + 6.0, mid);
    let to = Pos2::new(row.max.x, mid);
    ui.painter()
        .line_segment(from, to, 1.0, style.palette.stroke);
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
        component_section(ui, bar, |ui| {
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
    component_section(ui, Bar::new(icon, "Animation Player"), |ui| {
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
        hint: "Search components",
        empty: "No component found",
        mixed: false,
        // As many as there is room for below it.
        rows: ((ui.ctx().screen_rect().max.y - rect.max.y - 60.0) / pick_list::ROW_H)
            .clamp(8.0, 24.0) as usize,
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
            picture: Picture::Icon(shown.icon(icon_of(key))),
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
    use crate::engine::ecs::DirectionalLight;
    use crate::engine::ecs::{
        Camera, EntityGuid, ModelMaterials, SpotLight, TransformDirty, UpdateModule,
    };
    use crate::engine::ecs::{Children, PointLight};
    use crate::engine::editor::document::{Roots, SceneDocument};
    use crate::engine::editor::graph_editor::GraphDomain;
    use crate::engine::editor::{Change, CommandHistory};
    use crate::engine::node_graph::{PinType, VarDecl};
    use crate::engine::physics::{ColliderShape, RigidBody};
    use crate::engine::rendering::GpuContext;
    use crate::engine::scene::links::{self, Link};
    use crate::engine::scene::scene_format::SceneFile;
    use crate::engine::scene::scene_serializer::spawn_scene;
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
        history: CommandHistory,
        said: Vec<String>,
        mode: PlayMode,
        width: f32,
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
                history: CommandHistory::new(1000),
                said: Vec::new(),
                mode: PlayMode::Edit,
                width: 400.0,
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
                asset_browser: &mut self.assets,
                icons: &Default::default(),
                keymap: &Default::default(),
                graph_editors: &self.graphs,
                world_object: None,
                sculpt: None,
                physics_inactive: false,
                scripting_inactive: false,
                claw_inactive: false,
                settings: SceneSettings {
                    name: "s",
                    file: "",
                    gravity_z: -9.81,
                    collision: CookedCollision::Missing,
                },
                waiting: &[],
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
        assert!(screen.has("Sky/Density") && !screen.has("Sky/Hour"));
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
        // Metres, said once, in the last of them.
        assert_eq!(axes(&mut screen, "Position"), ["10.0", "2.0", "3.0 m"]);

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
                for (field, kind) in &fields {
                    assert_eq!(*kind, WidgetKind::Label, "{field}");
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
            "code",
            "x",
            "y",
            "z",
        ];
        // They do something, and are no value of the component.
        let to_edit = ["Collider/Debug draw", "Particle Effect/Preset"];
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
            only_one.extend(read.iter().filter(|row| !is_in(row, &edit)).cloned());
            // The button of the bar is no row.
            let menu = format!("{title}/menu");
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
        movement.velocity = [1.6, 0.0, -0.25];
        let entity = screen.entity;
        screen.world.insert_one(entity, movement).expect("there");
        screen.at("filter");
        for (field, says) in [
            ("state", "Playing"),
            ("Live/Character Movement/Grounded", "Grounded"),
            ("Live/Character Movement/Speed", "1.6 m/s"),
            ("Live/Character Movement/Velocity/z", "-0.25"),
            ("Live/Character Movement/Climbing to", "Not now"),
            ("Character Movement/Walk speed", "1.6 m/s"),
            ("Character Movement/Turn rate", "720.0 °/s"),
        ] {
            assert_eq!(screen.says(field), says, "{field}");
        }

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
        assert_eq!(screen.says("Live/Character Movement/Grounded"), "Grounded");
        assert_eq!(screen.says("Live/Character Movement/Speed"), "1.6 m/s");
        assert_eq!(screen.says("Live/Character Movement/Velocity/x"), "0.0004");
        assert_eq!(screen.text(), text);

        screen.click("filter");
        screen.frame(vec![Event::Text("grounded".into())]);
        assert_eq!(screen.says("Live/Character Movement/Grounded"), "Grounded");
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
        assert_eq!(
            screen.says("Live/Character Movement/Grounded"),
            "Grounded: Mixed"
        );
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
