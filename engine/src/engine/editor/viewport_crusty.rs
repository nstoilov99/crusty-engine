//! Viewport panel rendered with crusty-gui: the scene image over the whole
//! panel, and on it the tools in small groups along the top and the compass in
//! the corner.

use std::collections::HashMap;
use std::ops::RangeInclusive;

use crusty_gui::context::{CursorIcon, Direction, Ui, UiOptions};
use crusty_gui::dock::SHOW_TABS_CORNER;
use crusty_gui::id::Id;
use crusty_gui::input::{DragTracker, GestureEnd, Key, Modifiers, DRAG_THRESHOLD};
use crusty_gui::math::{Color, Pos2, Rect, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::text::FontFamily;
use crusty_gui::widgets::{
    format_number, paint_chevron, segmented_width, show_tooltip_for, with_unit_of, Button,
    ChevronDirection, DragValue, HintStrip, Label, SegmentedControl, Tooltip,
};

use super::asset_browser_crusty::{carries_prefab, DragAsset};
use super::hints::leave_hints;
use super::icons::{paint_icon, row_colors, MARK_PREFIX};
use super::menu_bar::MenuAction;
use super::play_changes_crusty::{keep_button, ChangesAnswer, DISCARD};
use super::play_edits::AfterPlay;
use super::play_mode::PlayView;
use super::sculpt_mode::{brush, BrushInput, BrushSummary, Ground, SculptMode};
use super::snap::{
    focus_ring, paint_icon_centered, popup, split_button_chrome, split_width, tool_tooltip, Face,
    Opens, SnapTool, SNAP_GAP, TOOL_H,
};
use super::viewport::{
    fan_out, mark_at, mark_names, marks, reach_of, seen_parts, CameraControlMode, EditorCamera,
    GizmoHandler, GizmoInteractionResult, GizmoOrientation, Mark, Shading, ToolMode,
    ViewportSettings, GRID_SNAP_RANGE, GRID_SNAP_VALUES, MARK_HIT, RENDER_SCALE_VALUES,
    ROTATION_SNAP_RANGE, ROTATION_SNAP_VALUES, SCALE_SNAP_RANGE, SCALE_SNAP_VALUES,
};
use super::viewport_compass_crusty::{self as viewport_compass, compass};
use super::widgets::{bar_button, play_color, play_dot, PLAY_DOT};
use super::{ObjectPick, Selection};
use crate::engine::assets::asset_source::with_slashes;
use crate::engine::ecs::components::Transform;
use crate::engine::ecs::hierarchy::is_editor_visible;
use crate::engine::ecs::resources::PlayMode;
use crate::engine::ecs::SceneView;
use hecs::Entity;

/// Between the edge of the picture and what floats on it.
const MARGIN: f32 = 8.0;
/// Between two groups of tools.
const GROUP_GAP: f32 = 6.0;
/// Around the buttons of a group.
pub(super) const GROUP_PAD: f32 = 3.0;
const GROUP_H: f32 = BUTTON_H + 2.0 * GROUP_PAD;
const BUTTON_GAP: f32 = 2.0;
const SEPARATOR_W: f32 = 11.0;
const BUTTON_W: f32 = 26.0;
const BUTTON_H: f32 = TOOL_H;
/// That of the box that somebody drags around objects.
const BOX_ALPHA: f32 = 0.06;
/// How much of a tool is left to see while it cannot be used.
const OFF_ALPHA: f32 = 0.4;
/// Why the tools are faded while the game has the mouse and the keys.
const TOOLS_OFF: &str = "Eject (F8) to use the tools";
/// The line around the picture while the game runs.
const PLAY_FRAME: f32 = 2.0;

/// Everything the viewport panel reads/writes.
pub struct ViewportPanelCtx<'a> {
    /// Crusty texture id of the viewport render target (None until ready).
    pub texture: Option<TextureId>,
    /// Output: desired render size in physical pixels (drives texture resize).
    pub viewport_size: &'a mut (u32, u32),
    /// Output: image rect in points (camera input gating).
    pub viewport_rect: &'a mut Rect,
    /// Output: pointer is over the scene image.
    pub viewport_hovered: &'a mut bool,
    pub settings: &'a mut ViewportSettings,
    pub gizmo: &'a mut GizmoHandler,
    pub grid_visible: &'a mut bool,
    pub camera: &'a EditorCamera,
    pub selection: &'a Selection,
    pub scene: SceneView<'a>,
    pub play: PlayView,
    /// What was changed while it ran, until somebody keeps it or lets it go.
    pub changes: Option<&'a AfterPlay>,
    /// SVG file stem → crusty texture id.
    pub icons: &'a HashMap<String, TextureId>,
    /// The host leaf's tab strip is hidden — the corner triangle occupies
    /// the top-left corner, so the tools step past it.
    pub strip_hidden: bool,
    /// The device can draw meshes as lines.
    pub can_show_wireframe: bool,
    /// The viewport has the whole dock to itself.
    pub full_size: bool,
    /// The chord that switches `full_size`.
    pub full_size_key: Option<&'a str>,
    /// The chord of Frame Selection.
    pub focus_key: Option<&'a str>,
    /// The game has the mouse and the keys, so none of them are for the tools.
    pub game_has_mouse: bool,
    /// The next click picks an object for a field of the inspector, and does
    /// not select it.
    pub picks: Option<&'a ObjectPick>,
    /// To sculpt it. `None` for a scene that has no world, and while it plays.
    pub ground: Option<Ground<'a>>,
    pub show_stat_fps: bool,
    pub fps: f32,
    pub delta_ms: f32,
    /// World-streaming stats; `None` when the scene has no world manifest.
    pub streaming: Option<StreamingOverlay>,
    /// Net connection status line (M5); `None` when no net session exists.
    pub net_status: Option<String>,
}

/// Snapshot of world-streamer state for the stat overlay.
#[derive(Clone, Copy)]
pub struct StreamingOverlay {
    pub cells: usize,
    pub chunks: usize,
    pub in_flight: usize,
    pub ready: usize,
    pub worst_ms: f32,
}

/// What the user asked for that the panel cannot do itself.
#[derive(Default)]
pub struct ViewportAction {
    /// Turn the camera to look from this side ([`EditorCamera::look_from`]).
    pub look_from: Option<glam::Vec3>,
    pub toggle_full_size: bool,
    /// A step of the drag of a handle. The whole drag is one entry of the undo history.
    pub moved: Vec<(Entity, Transform)>,
    /// A click as far as the pointer tells. It stands still while the camera
    /// has the mouse: ask [`EditorCamera::has_dragged`] too.
    pub click: Option<PictureClick>,
    /// A box that was drawn on the picture.
    pub boxed: Option<PictureBox>,
    /// While the mouse button is down in the Landscape mode.
    pub brush: Option<BrushInput>,
    /// Where the pointer is while an object is being picked.
    pub picks_at: Option<PicturePoint>,
    /// A prefab, by its path, was dropped on the picture, at a place as [`PicturePoint::at`].
    pub dropped: Option<(String, glam::Vec2)>,
    /// Bring what is selected into view, as Frame Selection does.
    pub frame_selection: bool,
    /// What is to become of what was changed while the game ran.
    pub changes: Option<ChangesAnswer>,
    /// A key of the chip that says how the game runs was clicked.
    pub play: Option<MenuAction>,
}

/// A place on the picture itself, not on a tool or a handle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PicturePoint {
    /// From (0, 0) at the top left of the picture to (1, 1).
    pub at: glam::Vec2,
    /// What has its mark there, which is in front of all that the scene draws.
    pub mark: Option<Entity>,
}

/// A click on the picture itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PictureClick {
    pub on: PicturePoint,
    /// Ctrl is down: add to the selection, or take out of it.
    pub toggle: bool,
}

/// A box on the picture, its corners as [`PicturePoint::at`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PictureBox {
    pub area: [glam::Vec2; 2],
    /// Shift is down: what is in it comes to what is selected.
    pub adds: bool,
}

/// Render the viewport panel into `tab_rect`.
pub fn viewport_panel(ui: &mut Ui, tab_rect: Rect, ctx: ViewportPanelCtx) -> ViewportAction {
    let mut action = ViewportAction::default();
    let rect = tab_rect;
    let opts = UiOptions {
        padding: Vec2::ZERO,
        spacing: 0.0,
    };
    ui.run_at(
        rect,
        Direction::TopDown,
        Id::new("engine_viewport_panel"),
        opts,
        |ui| {
            panel_body(ui, rect, ctx, &mut action);
        },
    );
    action
}

/// Where the things that float on the picture are. What does not fit beside
/// the rest is left out, the camera speed first and the View menu last: all of
/// it is in the preferences, on a key or in the command palette too.
struct Overlay {
    tools: Rect,
    /// How wide the switch of the axes is, which is one of the tools.
    space: Option<f32>,
    /// The three kinds of snapping side by side.
    snap: Option<Rect>,
    /// The one button that has them in its menu, where there is no room for that.
    snap_menu: Option<Rect>,
    view: Option<Rect>,
    /// The View button says that a step is on in its menu: there is not even room for that one.
    says_snap: bool,
    speed: Option<Rect>,
    full_size: Rect,
    /// Its centre.
    compass: Option<Pos2>,
    /// Where the dock takes the pointer while the tab strip is hidden.
    show_tabs: Option<Rect>,
    /// The arrow to a selection that is out of view, and which way that is.
    arrow: Option<(Rect, Vec2)>,
    /// The chip about what was changed while the game ran.
    changes: Option<Rect>,
    /// The chip that says how the game runs.
    play: Option<Rect>,
}

/// How wide the groups are whose width comes from their text.
#[derive(Clone, Copy)]
struct Widths {
    /// The switch of the axes that the handles follow.
    space: f32,
    /// The three kinds of snapping, each with its value.
    snaps: [f32; 3],
    snap_menu: f32,
    view: f32,
    /// The same button while it says that there is a step in it.
    view_snap: f32,
    snaps_on: bool,
    speed: f32,
}

impl Overlay {
    fn new(image: Rect, strip_hidden: bool, widths: Widths, turns: bool, can_sculpt: bool) -> Self {
        let padded = |w: f32| w + 2.0 * GROUP_PAD;
        let sculpt_w = match can_sculpt {
            true => SEPARATOR_W + BUTTON_W,
            false => 0.0,
        };
        let tools_w = padded(4.0 * BUTTON_W + 3.0 * BUTTON_GAP + sculpt_w);
        let snap_w = padded(widths.snaps.iter().sum::<f32>() + 2.0 * SNAP_GAP);
        let snap_menu_w = padded(widths.snap_menu);
        let view_w = padded(widths.view);
        let speed_w = padded(widths.speed);
        let full_w = padded(BUTTON_W);

        let left = image.min.x
            + if strip_hidden {
                SHOW_TABS_CORNER
            } else {
                MARGIN
            };
        let mut room = image.max.x - MARGIN - left - tools_w - full_w - GROUP_GAP;
        // It is in the View menu too, which is the last to go. Snapping goes after it.
        let space_w = SEPARATOR_W + widths.space;
        let others_w = view_w + snap_menu_w + 2.0 * GROUP_GAP;
        let space = (room >= space_w + others_w).then_some(widths.space);
        let tools_w = tools_w + space.map_or(0.0, |_| space_w);
        room -= space.map_or(0.0, |_| space_w);
        let mut fits = |w: f32| {
            let yes = room >= w + GROUP_GAP;
            if yes {
                room -= w + GROUP_GAP;
            }
            yes
        };
        let view_fits = fits(view_w);
        let snap_fits = fits(snap_w);
        let snap_menu_fits = !snap_fits && fits(snap_menu_w);
        // Steps that are on and not in sight.
        let more = widths.view_snap - widths.view - GROUP_GAP;
        let is_hidden = !snap_fits && !snap_menu_fits;
        let says_snap = view_fits && is_hidden && widths.snaps_on && fits(more);
        let view_w = if says_snap {
            padded(widths.view_snap)
        } else {
            view_w
        };
        let speed_fits = fits(speed_w);

        let top = image.min.y + MARGIN;
        let group = |x: f32, w: f32| Rect::from_min_size(Pos2::new(x, top), Vec2::new(w, GROUP_H));
        let tools = group(left, tools_w);
        let mut x = tools.max.x + GROUP_GAP;
        let snap = snap_fits.then(|| group(x, snap_w));
        let snap_menu = snap_menu_fits.then(|| group(x, snap_menu_w));
        if let Some(snap) = snap.or(snap_menu) {
            x = snap.max.x + GROUP_GAP;
        }
        let view = view_fits.then(|| group(x, view_w));
        let full_size = group(image.max.x - MARGIN - full_w, full_w);
        let speed = speed_fits.then(|| group(full_size.min.x - GROUP_GAP - speed_w, speed_w));

        let reach = viewport_compass::RADIUS + MARGIN;
        let compass_fits = turns && image.width() > 4.0 * reach && image.height() > 4.0 * reach;
        let compass = compass_fits.then(|| Pos2::new(image.max.x - reach, image.max.y - reach));
        let corner = Vec2::splat(SHOW_TABS_CORNER);
        let show_tabs = strip_hidden.then(|| Rect::from_min_size(image.min, corner));
        Self {
            tools,
            space,
            snap,
            snap_menu,
            view,
            says_snap,
            speed,
            full_size,
            compass,
            show_tabs,
            arrow: None,
            changes: None,
            play: None,
        }
    }

    /// Under the tools, at their left edge: for what is there as long as a tool is.
    fn chip_under_tools(&self, image: Rect, width: f32) -> Option<Rect> {
        let at = Pos2::new(self.tools.min.x, self.tools.max.y + GROUP_GAP);
        self.chip_at(image, at, width)
    }

    /// Under the row of the tools, in the middle of the picture: for what is said while the game
    /// runs and after it. It has one place, whatever there is room for in that row.
    fn chip_below(&self, image: Rect, width: f32) -> Option<Rect> {
        let x = (image.center().x - width * 0.5).round();
        self.chip_at(image, Pos2::new(x, self.tools.max.y + GROUP_GAP), width)
    }

    fn chip_at(&self, image: Rect, at: Pos2, width: f32) -> Option<Rect> {
        let rect = Rect::from_min_size(at, Vec2::new(width, GROUP_H));
        let fits = rect.min.x >= image.min.x + MARGIN && rect.max.y <= image.max.y - MARGIN;
        fits.then_some(rect)
    }

    /// Whether the pointer at `at` is on one of them, and not on the picture.
    fn covers(&self, at: Pos2, camera: &EditorCamera) -> bool {
        let arrow = self.arrow.map(|(rect, _)| rect);
        let groups = [
            self.snap,
            self.snap_menu,
            self.view,
            self.speed,
            self.show_tabs,
            arrow,
            self.changes,
            self.play,
        ];
        let on_compass = self
            .compass
            .is_some_and(|center| viewport_compass::covers(center, camera, at));
        let mut groups = groups
            .into_iter()
            .flatten()
            .chain([self.tools, self.full_size]);
        on_compass || groups.any(|group| group.contains(at))
    }
}

fn panel_body(ui: &mut Ui, rect: Rect, ctx: ViewportPanelCtx, action: &mut ViewportAction) {
    // ── scene image (raw paint, NOT a widget — camera input must pass through)
    // On whole points: at a scale of 1 the paint list is not snapped, so this
    // is what lands the image on whole pixels there.
    let w = rect.width().floor().max(1.0);
    let h = rect.height().floor().max(1.0);
    let image_rect = Rect::from_min_size(
        Pos2::new(rect.min.x.floor(), rect.min.y.floor()),
        Vec2::new(w, h),
    );
    *ctx.viewport_size = ui.ctx().pixel_size(image_rect);

    if let Some(texture) = ctx.texture {
        ui.painter().paint_mut().push(PaintCmd::Image {
            rect: image_rect,
            uv_min: Pos2::new(0.0, 0.0),
            uv_max: Pos2::new(1.0, 1.0),
            tint: Color::WHITE,
            texture,
        });
    } else {
        placeholder(ui, image_rect);
    }

    *ctx.viewport_rect = image_rect;
    // The scene image: where the camera, the gizmo and world clicks act.
    ui.record(
        Id::new("vp_scene_view"),
        crusty_gui::ui_tree::WidgetKind::Image,
        "view",
        image_rect,
    );
    let speed = speed_text(ctx.settings.camera_speed);
    let snaps_by = snap_tools_of(ctx.settings)
        .map(|(tool, on, step)| on.then(|| format!("{} {}", tool.word, tool.text(*step))));
    let snaps_by: Vec<String> = snaps_by.into_iter().flatten().collect();
    let widths = Widths {
        space: space_width(ui),
        snaps: snap_tools_of(ctx.settings).map(|(tool, _, step)| tool.width(ui, *step)),
        snap_menu: snap_button(&snaps_by, None).desired_size(ui).x,
        view: view_button(ctx.settings.shading, &[], false)
            .desired_size(ui)
            .x,
        view_snap: view_button(ctx.settings.shading, &[], true)
            .desired_size(ui)
            .x,
        snaps_on: !snaps_by.is_empty(),
        speed: split_width(ui, SPEED_ICON_W, &speed),
    };
    // In play mode the camera is the game's, and there is nothing to turn.
    let turns = ctx.play.camera_is_the_editors();
    let can_sculpt = ctx.ground.is_some();
    let sculpts = ctx.ground.as_ref().is_some_and(|it| it.mode.is_on());
    let mut overlay = Overlay::new(image_rect, ctx.strip_hidden, widths, turns, can_sculpt);
    // What is selected is out of view: an arrow at the edge leads to it, but not to what is
    // hidden there too.
    if ctx.play.mode == PlayMode::Edit && turns && !ctx.selection.world_selected() {
        let world = ctx.scene.world();
        let mut selected = ctx.selection.topmost(world);
        selected.retain(|&it| is_editor_visible(world, it));
        let middle = super::viewport::middle_of(world, &selected);
        let away = middle.and_then(|at| out_of_view(ctx.camera, at));
        overlay.arrow = away.and_then(|away| Some((arrow_rect(image_rect, away)?, away)));
    }
    if ctx.play.mode != PlayMode::Edit {
        let width = play_chip(ctx.play).width(ui);
        overlay.play = overlay.chip_below(image_rect, width);
    }
    let changes = ctx.changes.filter(|_| ctx.play.mode == PlayMode::Edit);
    if let Some(changes) = changes {
        overlay.changes = changes_rect(ui, &overlay, image_rect, changes);
    }
    let in_panel = ui.contains_pointer(image_rect);
    let pointer = ui.ctx().input.pointer_pos;
    let hovered = in_panel && !pointer.is_some_and(|at| overlay.covers(at, ctx.camera));
    // A press or a wheel turn that closed a menu is used up, and buttons that
    // went down elsewhere are not the camera's when the pointer comes here.
    let used_up = ui.ctx().modal_any_dismissed();
    let input = &ui.ctx().input;
    let pressed = input.pointer_down || input.right_down || input.middle_down;
    let went_down = !input.button_presses.is_empty() || used_up;
    let elsewhere = ui
        .ctx_mut()
        .memory
        .data_get_or_insert_with(Id::new("vp_press_is_elsewhere"), || false);
    *elsewhere = pressed && (*elsewhere || went_down && (!hovered || used_up));
    *ctx.viewport_hovered = hovered && !used_up && !*elsewhere;

    // ── keyboard shortcuts (blocked while a camera drag is active: WASD flies)
    let camera_dragging = ctx.camera.current_mode() != CameraControlMode::None;
    let typing = ui.ctx().text_has_keys();
    let dragging = camera_dragging || ctx.gizmo.is_dragging();
    // The keys that fly do not leave the Landscape mode when they are held a little longer.
    if in_panel && !dragging && !ctx.game_has_mouse && !typing && !sculpts {
        if key_pressed(ui, 'q') {
            ctx.settings.tool_mode = ToolMode::Select;
        }
        if key_pressed(ui, 'w') {
            ctx.settings.tool_mode = ToolMode::Translate;
        }
        if key_pressed(ui, 'e') {
            ctx.settings.tool_mode = ToolMode::Rotate;
        }
        if key_pressed(ui, 'r') {
            ctx.settings.tool_mode = ToolMode::Scale;
        }
        // The keys of the View menu's "Show".
        let held = ui.ctx().input.modifiers;
        if key_pressed(ui, 'g') {
            let shown = match held.contains(Modifiers::SHIFT) {
                true => &mut ctx.settings.gizmos_visible,
                false => &mut ctx.settings.grid_visible,
            };
            *shown = !*shown;
        }
        if held.contains(Modifiers::ALT) && key_pressed(ui, 'c') {
            ctx.settings.collision_visible = !ctx.settings.collision_visible;
        }
    }

    // ── the marks of what has no mesh, and how far the selected ones reach. A game that runs
    // has its picture for itself.
    let is_edited = ctx.play.mode == PlayMode::Edit;
    let shows_marks = is_edited && ctx.settings.icons_visible && !sculpts;
    let marks = match shows_marks {
        true => {
            let world = ctx.scene.world();
            let mut marks = marks(world, &ctx.camera.view(), &ctx.selection.outlined(world));
            fan_out(&mut marks, glam::Vec2::new(w, h));
            marks
        }
        false => Vec::new(),
    };
    if is_edited && ctx.settings.gizmos_visible {
        let marked = marks.iter().map(|mark| {
            let at = image_rect.min + Vec2::new(mark.at.x * w, mark.at.y * h);
            (at, MARK_HIT * 0.5 + REACH_GAP)
        });
        let compass = overlay.compass;
        let compass = compass.map(|at| (at, viewport_compass::RADIUS + REACH_GAP));
        let taken: Vec<_> = marked.chain(compass).collect();
        let world = ctx.scene.world();
        draw_reach(ui, image_rect, ctx.camera, world, ctx.selection, &taken);
    }
    let on_picture = |at: Pos2, with_locked: bool| {
        let at = at - image_rect.min;
        let at = glam::Vec2::new(at.x / w, at.y / h);
        let mark = mark_at(&marks, at, glam::Vec2::new(w, h), with_locked);
        PicturePoint {
            at,
            mark: mark.map(|it| it.entity),
        }
    };
    let on_handle = pointer.is_some_and(|at| ctx.gizmo.has_handle_at(at.x, at.y));
    let pointed = pointer.filter(|_| *ctx.viewport_hovered && !dragging && !on_handle);
    let pointed = pointed.and_then(|at| on_picture(at, ctx.picks.is_some()).mark);
    draw_marks(ui, image_rect, &marks, pointed, ctx.scene, ctx.icons);

    // ── gizmo (sync + result handling)
    ctx.gizmo.mode = ctx.settings.tool_mode;
    ctx.gizmo.orientation = ctx.settings.gizmo_orientation;
    ctx.gizmo.snap_translate = ctx.settings.snap_translate;
    ctx.gizmo.snap_rotate = ctx.settings.snap_rotate;
    ctx.gizmo.snap_scale = ctx.settings.snap_scale;
    // Ctrl is the other way round for as long as it is held.
    let ctrl = ui.ctx().input.modifiers.contains(Modifiers::CTRL);
    ctx.gizmo.snapping_enabled = ctx.settings.current_snap_enabled() != ctrl;
    *ctx.grid_visible = ctx.settings.grid_visible;

    // Hidden during a drag, the handles stay until it is over.
    let wanted = ctx.settings.gizmos_visible && ctx.picks.is_none() || ctx.gizmo.is_dragging();
    let handles = wanted && ctx.gizmo.should_show_gizmo();
    let mut has_gizmo = false;
    let is_box = {
        let held = ui.ctx().input.modifiers;
        held.contains(Modifiers::CTRL) && held.contains(Modifiers::ALT)
    };
    let mut selected = Vec::new();
    if ctx.play.mode == PlayMode::Edit && handles {
        selected = ctx.selection.topmost(ctx.scene.world());
        // Others wait until the drag is a step of the history.
        let dragged = ctx.gizmo.dragged();
        if !selected.is_empty() && dragged.is_none_or(|dragged| dragged == selected) {
            let result = ctx.gizmo.update_crusty(
                ui,
                hovered && !is_box,
                ctx.camera,
                image_rect,
                &selected,
                ctx.scene.world(),
            );
            has_gizmo = true;
            if let GizmoInteractionResult::Transforming(moved) = result {
                action.moved = moved;
            }
        }
    }
    // Over also when the handles or the selection went away under it.
    let is_same = ctx.gizmo.dragged() == Some(&selected[..]);
    let goes_on = has_gizmo && ui.ctx().input.pointer_down && is_same;
    if !goes_on {
        ctx.gizmo.cancel_drag();
    }

    // ── click on the picture
    let input = &ui.ctx().input;
    let (pressed, released) = (input.pointer_pressed, input.pointer_released);
    let alt = input.modifiers.contains(Modifiers::ALT);
    let press = input.press_pos;
    let gesture = ui
        .ctx_mut()
        .memory
        .data_get_or_insert_with(Id::new("vp_click"), DragTracker::default);
    if pressed {
        let on_picture = image_rect.contains(press) && !overlay.covers(press, ctx.camera);
        // The gizmo took the press where the pointer is by now.
        let on_handle =
            has_gizmo && (ctx.gizmo.is_dragging() || ctx.gizmo.has_handle_at(press.x, press.y));
        match *ctx.viewport_hovered && on_picture && !on_handle && !alt && turns && !sculpts {
            true => gesture.press(press),
            false => gesture.cancel(),
        }
    }
    match pointer {
        Some(at) => _ = gesture.update(at, DRAG_THRESHOLD),
        None => gesture.cancel(),
    }
    if released {
        if let Some(GestureEnd::Click(at)) = gesture.release() {
            action.click = Some(PictureClick {
                on: on_picture(at, false),
                toggle: ctrl,
            });
        }
    }

    // ── a box around objects, with Ctrl and Alt: a drag without them turns the camera
    let is_free = *ctx.viewport_hovered && turns && !sculpts;
    let may_begin = pressed && is_box && is_free && ctx.picks.is_none();
    if may_begin && image_rect.contains(press) && !overlay.covers(press, ctx.camera) {
        drag_of_box(ui).press(press);
    }
    match pointer {
        Some(at) => _ = drag_of_box(ui).update(at, DRAG_THRESHOLD),
        None => drag_of_box(ui).cancel(),
    }
    let dragged = *drag_of_box(ui);
    if let Some(at) = pointer.filter(|_| dragged.is_dragging()) {
        let to = Pos2::new(
            at.x.clamp(image_rect.min.x, image_rect.max.x),
            at.y.clamp(image_rect.min.y, image_rect.max.y),
        );
        let from = dragged.origin();
        let area = Rect::from_min_max(
            Pos2::new(from.x.min(to.x), from.y.min(to.y)),
            Pos2::new(from.x.max(to.x), from.y.max(to.y)),
        );
        let style = ui.style();
        let accent = style.palette.accent_active;
        ui.painter()
            .rect_filled_translucent(area, 0.0, accent.with_alpha(BOX_ALPHA));
        ui.painter()
            .rect_stroke(area, 0.0, style.metrics.border, accent);
        if released {
            action.boxed = Some(PictureBox {
                area: [area.min, area.max].map(|at| on_picture(at, false).at),
                adds: ui.ctx().input.modifiers.contains(Modifiers::SHIFT),
            });
        }
    }
    if released {
        drag_of_box(ui).cancel();
    }

    if let Some(ground) = ctx.ground.as_ref().filter(|_| sculpts) {
        let is_free = *ctx.viewport_hovered && !camera_dragging;
        action.brush = brush(ui, image_rect, ctx.camera, ground, is_free);
    }

    // ── a prefab from the asset browser
    if carries_prefab(ui) && hovered && ctx.play.mode == PlayMode::Edit {
        let (style, edge) = (ui.style(), image_rect);
        let accent = style.palette.accent_active;
        ui.painter()
            .rect_stroke(edge, 0.0, style.metrics.border, accent);
        let dropped = ui.dnd_drop_target::<DragAsset>(image_rect);
        action.dropped = dropped
            .zip(pointer)
            .map(|(asset, at)| (with_slashes(&asset.path), on_picture(at, false).at));
    }

    if let Some(pick) = ctx.picks.filter(|_| hovered && !camera_dragging) {
        ui.ctx_mut().set_cursor_icon(CursorIcon::Crosshair);
        if let Some(name) = &pick.under_pointer {
            Tooltip::new(name.as_str()).show_now(ui);
        }
        // The eyedropper takes what is locked too.
        action.picks_at = pointer.map(|at| on_picture(at, true));
    }

    // ── stat fps overlay (Unreal style)
    if ctx.show_stat_fps {
        let padding = 8.0;
        let line_height = 18.0;
        // The chip of the brush is there.
        let top = overlay.tools.max.y + if sculpts { GROUP_H + GROUP_GAP } else { 0.0 };
        let extra_lines = if ctx.streaming.is_some() { 2.0 } else { 0.0 }
            + if ctx.net_status.is_some() { 1.0 } else { 0.0 };
        let wide = ctx.streaming.is_some() || ctx.net_status.is_some();
        let pos = Pos2::new(image_rect.min.x + padding, top + padding);
        let bg = Rect::from_min_size(
            pos,
            Vec2::new(
                if wide { 190.0 } else { 120.0 },
                line_height * (2.0 + extra_lines) + padding,
            ),
        );
        let style = ui.style();
        let stat_status = super::theme::Palette::invariant_status();
        ui.painter()
            .rect_filled(bg, 4.0, style.palette.window.with_alpha(0.85));
        let fps_color = if ctx.fps >= 60.0 {
            stat_status.success
        } else if ctx.fps >= 30.0 {
            stat_status.warning
        } else {
            stat_status.error
        };
        ui.painter().text(
            Pos2::new(pos.x + padding * 0.5, pos.y + padding * 0.5),
            &format!("FPS: {:.1}", ctx.fps),
            13.0,
            fps_color,
            None,
        );
        ui.painter().text(
            Pos2::new(pos.x + padding * 0.5, pos.y + padding * 0.5 + line_height),
            &format!("Frame: {:.2} ms", ctx.delta_ms),
            13.0,
            style.palette.text,
            None,
        );
        if let Some(st) = &ctx.streaming {
            ui.painter().text(
                Pos2::new(
                    pos.x + padding * 0.5,
                    pos.y + padding * 0.5 + line_height * 2.0,
                ),
                &format!("Stream: {} cells, {} chunks", st.cells, st.chunks),
                13.0,
                style.palette.text,
                None,
            );
            ui.painter().text(
                Pos2::new(
                    pos.x + padding * 0.5,
                    pos.y + padding * 0.5 + line_height * 3.0,
                ),
                &format!(
                    "IO: {} in-flight, {} ready, {:.2} ms worst",
                    st.in_flight, st.ready, st.worst_ms
                ),
                13.0,
                style.palette.text,
                None,
            );
        }
        if let Some(net) = &ctx.net_status {
            let line = if ctx.streaming.is_some() { 4.0 } else { 2.0 };
            ui.painter().text(
                Pos2::new(
                    pos.x + padding * 0.5,
                    pos.y + padding * 0.5 + line_height * line,
                ),
                net,
                13.0,
                style.palette.text,
                None,
            );
        }
    }

    if let Some((rect, away)) = overlay.arrow {
        let key = ctx.focus_key.map(|key| format!("  {key}"));
        let tooltip = format!("Frame selection{}", key.unwrap_or_default());
        action.frame_selection = selection_arrow(ui, rect, away, &tooltip);
    }

    action.play = play_frame(ui, image_rect, &overlay, ctx.play);
    if let Some((changes, rect)) = changes.zip(overlay.changes) {
        action.changes = changes_chip(ui, rect, changes);
    }
    // With the pointer over the picture, Tab starts at its tools.
    if *ctx.viewport_hovered {
        ui.ctx_mut().memory.tab_starts_here();
    }
    ui.tab_group("viewport tools", |ui| {
        draw_overlay(ui, image_rect, &overlay, (&snaps_by, &speed), ctx, action)
    });
}

/// Across the icon of a mark.
const MARK_ICON: f32 = 16.0;
/// How dark the round ground of a mark is, at rest and under the pointer: an icon is seen on
/// fire and on a bright sky.
const MARK_GROUND: [f32; 2] = [0.85, 0.95];
/// The lines that show how far the selected light, camera or sound reaches: weaker than the
/// line around what is selected.
const REACH_LINE: f32 = 1.5;
/// Of the dark line under it, without which it is lost on a bright ground.
const REACH_EDGE: f32 = 3.0;
const REACH_EDGE_ALPHA: f32 = 0.4;
/// Of a ring that is seen from its edge.
const REACH_FAINT_ALPHA: f32 = 0.3;
/// Between those lines and a mark or the compass, through which none goes.
const REACH_GAP: f32 = 4.0;

fn draw_reach(
    ui: &mut Ui,
    image: Rect,
    camera: &EditorCamera,
    world: &hecs::World,
    selection: &Selection,
    // Round places with their radius, where something else is drawn.
    taken: &[(Pos2, f32)],
) {
    let view = camera.view();
    let yellow = super::theme::Palette::invariant_selection().outline;
    let size = image.size();
    // Those seen from their edge are below the others.
    let (mut faint, mut free) = (Vec::new(), Vec::new());
    for &entity in selection.all() {
        if !is_editor_visible(world, entity) {
            continue;
        }
        for reach in reach_of(world, entity, view.position) {
            let lines = if reach.is_faint {
                &mut faint
            } else {
                &mut free
            };
            for part in seen_parts(&reach.line, &view) {
                let to_picture =
                    |at: glam::Vec2| image.min + Vec2::new(at.x * size.x, at.y * size.y);
                let part: Vec<Pos2> = part.into_iter().map(to_picture).collect();
                lines.extend(around(&part, taken));
            }
        }
    }
    let edge = Color::BLACK.with_alpha(REACH_EDGE_ALPHA);
    for line in &faint {
        let color = yellow.with_alpha(REACH_FAINT_ALPHA);
        ui.painter().polyline(line, REACH_LINE, color);
    }
    for (width, color) in [(REACH_EDGE, edge), (REACH_LINE, yellow)] {
        for line in &free {
            ui.painter().polyline(line, width, color);
        }
    }
}

/// What of a line is in none of the round places `taken`.
fn around(line: &[Pos2], taken: &[(Pos2, f32)]) -> Vec<Vec<Pos2>> {
    let mut parts: Vec<Vec<Pos2>> = Vec::new();
    for pair in line.windows(2) {
        let (from, way) = (pair[0], pair[1] - pair[0]);
        let length = way.x.hypot(way.y);
        if length < 1e-3 {
            continue;
        }
        // The shares of this piece that are taken, in the order of where they begin.
        let mut inside: Vec<[f32; 2]> = Vec::new();
        for &(middle, radius) in taken {
            let to = middle - from;
            let nearest = (to.x * way.x + to.y * way.y) / (length * length);
            let beside = (to.x * way.y - to.y * way.x).abs() / length;
            if beside < radius {
                let half = (radius * radius - beside * beside).sqrt() / length;
                inside.push([nearest - half, nearest + half]);
            }
        }
        inside.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut add = |begin: f32, end: f32| {
            if end <= begin {
                return;
            }
            let [begin, end] = [begin, end].map(|share| from + way * share);
            match parts.last_mut().filter(|part| part.last() == Some(&begin)) {
                Some(part) => part.push(end),
                None => parts.push(vec![begin, end]),
            }
        };
        let mut at = 0.0_f32;
        for [begin, end] in inside {
            add(at, begin.min(1.0));
            at = at.max(end);
        }
        add(at, 1.0);
    }
    parts
}

/// Quiet on a soft dark ground, and in the colour of the selection when it is selected. `pointed`
/// is the one that a click would take.
fn draw_marks(
    ui: &mut Ui,
    image: Rect,
    marks: &[Mark],
    pointed: Option<Entity>,
    scene: SceneView<'_>,
    icons: &HashMap<String, TextureId>,
) {
    let palette = ui.style().palette;
    let yellow = super::theme::Palette::invariant_selection().outline;
    let size = image.size();
    let names = mark_names(scene, marks);
    ui.named("marks", |ui| {
        for (mark, name) in marks.iter().zip(&names) {
            let at = image.min + Vec2::new(mark.at.x * size.x, mark.at.y * size.y);
            let rect = Rect::from_center_size(at, Vec2::splat(MARK_HIT));
            let id = Id::new(("vp_mark", mark.entity));
            ui.name_next(name);
            let kind = crusty_gui::ui_tree::WidgetKind::Button;
            if let Some(node) = ui.record(id, kind, name, rect) {
                node.checked = Some(mark.is_selected);
                node.enabled = !mark.is_locked;
            }
            let is_pointed = pointed == Some(mark.entity);
            let [rest, lit] = MARK_GROUND;
            let ground = if is_pointed { lit } else { rest };
            let ground = palette.window.with_alpha(ground * mark.alpha);
            ui.painter().circle_filled(at, MARK_HIT * 0.5, ground);
            let color = match mark.is_selected {
                true => yellow,
                false if is_pointed => palette.text,
                false if mark.is_locked => palette.text_disabled,
                false => palette.text_secondary,
            };
            if let Some(&icon) = icons.get(&format!("{MARK_PREFIX}{}", mark.icon)) {
                paint_icon(ui, icon, at, MARK_ICON, color.with_alpha(mark.alpha));
            }
            if is_pointed {
                show_tooltip_for(ui, rect, name);
            }
        }
    });
}

/// Which way from the middle of the picture the place `at` of the world is
/// when it is not in the picture: x to the right and y down, of length 1.
fn out_of_view(camera: &EditorCamera, at: glam::DVec3) -> Option<Vec2> {
    let view = camera.view();
    let clip = view.clip_from_relative() * (at.as_vec3() - view.position).extend(1.0);
    let behind = clip.w <= 0.0;
    // What is behind the camera is mirrored there.
    let flat = glam::Vec2::new(clip.x, clip.y) / clip.w.abs().max(1e-6);
    if !behind && flat.x.abs() <= 1.0 && flat.y.abs() <= 1.0 {
        return None;
    }
    let way = flat.try_normalize().unwrap_or(glam::Vec2::Y);
    Some(Vec2::new(way.x, way.y))
}

/// Where the arrow to a selection on the side `away` goes: at the edge of
/// the picture, below the row of the tools. `None` in a picture too small.
fn arrow_rect(image: Rect, away: Vec2) -> Option<Rect> {
    let room = Rect::from_min_max(
        Pos2::new(
            image.min.x + ARROW_INSET,
            image.min.y + GROUP_H + ARROW_INSET,
        ),
        Pos2::new(image.max.x - ARROW_INSET, image.max.y - ARROW_INSET),
    );
    if room.width() <= 0.0 || room.height() <= 0.0 {
        return None;
    }
    let half = room.size() * 0.5;
    let reach = (half.x / away.x.abs().max(1e-3)).min(half.y / away.y.abs().max(1e-3));
    let center = room.center() + away * reach;
    Some(Rect::from_center_size(center, Vec2::splat(ARROW)))
}

/// A round button at `rect`, with an arrow to the side `away` where the
/// selection is. Returns whether it was pressed.
fn selection_arrow(ui: &mut Ui, rect: Rect, away: Vec2, tooltip: &str) -> bool {
    let style = ui.style();
    let center = rect.center();
    let id = ui.alloc_id("vp_selection_arrow");
    ui.name_next("frame selection");
    let (resp, focused) = ui.interact_tab_stop(id, rect);
    ui.record(id, crusty_gui::ui_tree::WidgetKind::Button, tooltip, rect);
    let radius = ARROW * 0.5;
    let fill = match resp.hovered {
        true => style.palette.hover,
        false => style.palette.window,
    };
    ui.painter().circle_filled(center, radius, fill);
    // The arrow has the colour of the line around what is selected, its button the look of
    // the tools: on one more yellow ring in the picture it would be taken for an object.
    let color = super::theme::Palette::invariant_selection().outline;
    let (width, line) = match focused {
        true => (2.0, style.palette.focus_ring),
        false => (1.0, style.palette.stroke),
    };
    ui.painter()
        .circle_stroke(center, radius - width * 0.5, width, line);
    let toward = match away.x.abs() > away.y.abs() {
        true if away.x > 0.0 => ChevronDirection::Right,
        true => ChevronDirection::Left,
        false if away.y > 0.0 => ChevronDirection::Down,
        false => ChevronDirection::Up,
    };
    paint_chevron(ui.painter().paint_mut(), center, 5.0, 2.0, toward, color);
    tool_tooltip(ui, rect, tooltip, focused);
    resp.clicked
}

/// From the edge of the picture to the middle of the arrow to the selection.
const ARROW_INSET: f32 = 26.0;
/// Across the round button of that arrow.
const ARROW: f32 = 28.0;

/// While the game runs: a green line around the picture, gray dashes while it is paused, and a chip
/// that names the state and the keys that leave it. Returns what a click on one of those asks for.
fn play_frame(ui: &mut Ui, image: Rect, overlay: &Overlay, play: PlayView) -> Option<MenuAction> {
    if play.mode == PlayMode::Edit {
        return None;
    }
    let color = play_color(ui, play.mode);
    let inside = image.shrink(PLAY_FRAME * 0.5);
    match play.mode {
        PlayMode::Paused => dashed_frame(ui, image, color),
        _ => ui.painter().rect_stroke(inside, 0.0, PLAY_FRAME, color),
    }

    let clicked = play_chip(play).show_at(ui, overlay.play?)?;
    let pause = match play.mode {
        PlayMode::Paused => MenuAction::Resume,
        _ => MenuAction::Pause,
    };
    [MenuAction::Stop, pause, MenuAction::ToggleEject]
        .into_iter()
        .nth(clicked)
}

/// What goes on in the picture, in one box of the look of the tools: the state in words with a
/// dot in its colour, and the keys that change it.
struct Chip<'a> {
    /// Its path in the UI tree.
    name: &'a str,
    dot: Option<ChipDot>,
    state: Slot<'a>,
    /// The keys, and what each of them does now.
    keys: Vec<(&'a str, Slot<'a>)>,
    /// Each key is a button, too.
    is_clickable: bool,
}

#[derive(Clone, Copy)]
enum ChipDot {
    Color(Color),
    /// How the game runs, as everywhere.
    Play(PlayMode),
}

/// Words with the room for all that can stand in their place: what comes after them does not
/// move when they change.
struct Slot<'a> {
    now: &'a str,
    others: &'a [&'a str],
}

impl Slot<'_> {
    fn width(&self, ui: &mut Ui, family: FontFamily) -> f32 {
        let font = ui.style().fonts.body;
        let all = self.others.iter().chain([&self.now]);
        let widths = all.map(|it| ui.painter().measure_text_family(it, font, None, family).x);
        widths.fold(0.0, f32::max).ceil()
    }
}

const CHIP_GAP: f32 = 6.0;
const CHIP_PAD: f32 = 8.0;
/// Between the state and each of the keys.
const CHIP_PART: f32 = 14.0;
/// Of the question about the changed values, which has two lines.
const QUESTION_H: f32 = 44.0;

impl Chip<'_> {
    fn width(&self, ui: &mut Ui) -> f32 {
        let dot = self.dot.map_or(0.0, |_| PLAY_DOT + CHIP_GAP);
        let mut width = CHIP_PAD + dot + self.state.width(ui, FontFamily::Medium);
        for (key, does) in &self.keys {
            width += CHIP_PART + does.width(ui, FontFamily::Ui) + cap_width(ui, key);
        }
        (width + CHIP_PAD).ceil()
    }

    /// Returns which of its keys was clicked.
    fn show_at(&self, ui: &mut Ui, rect: Rect) -> Option<usize> {
        let style = ui.style();
        let id = ui.alloc_id(("vp_chip", self.name));
        ui.name_next(self.name);
        let kind = crusty_gui::ui_tree::WidgetKind::Label;
        ui.record(id, kind, self.state.now, rect);
        group(ui, rect);
        let mut clicked = None;
        let mid = rect.center().y;
        let mut x = rect.min.x + CHIP_PAD;
        if let Some(dot) = self.dot {
            let radius = PLAY_DOT * 0.5;
            let at = Pos2::new(x + radius, mid);
            match dot {
                ChipDot::Color(color) => ui.painter().circle_filled(at, radius, color),
                ChipDot::Play(mode) => play_dot(ui, at, mode),
            }
            x += PLAY_DOT + CHIP_GAP;
        }
        let font = style.fonts.body;
        let y = mid - font * 1.25 * 0.5;
        let medium = FontFamily::Medium;
        let color = style.palette.text;
        let at = Pos2::new(x, y);
        ui.painter()
            .text_family(at, self.state.now, font, color, None, medium);
        x += self.state.width(ui, medium) + CHIP_PART;
        for (i, (key, does)) in self.keys.iter().enumerate() {
            let width = cap_width(ui, key) + does.width(ui, FontFamily::Ui);
            if self.is_clickable {
                let size = Vec2::new(width + CHIP_PART - 2.0, BUTTON_H);
                let middle = Pos2::new(x + width * 0.5, mid);
                if chip_key(ui, Rect::from_center_size(middle, size), key, does.now) {
                    clicked = Some(i);
                }
            }
            let from = Pos2::new(x, rect.min.y);
            HintStrip::new(&[(key, does.now)]).show_in(ui, Rect::from_min_max(from, rect.max));
            x += width + CHIP_PART;
        }
        clicked
    }
}

/// The ground of a key of a [`Chip`] that can be clicked. Returns whether it was.
fn chip_key(ui: &mut Ui, rect: Rect, key: &str, does: &str) -> bool {
    let style = ui.style();
    let id = ui.alloc_id(("vp_chip_key", key));
    ui.name_next(key);
    let (resp, focused) = ui.interact_tab_stop(id, rect);
    ui.record(id, crusty_gui::ui_tree::WidgetKind::Button, does, rect);
    let rounding = style.rounding.small;
    if resp.hovered {
        ui.painter()
            .rect_filled(rect, rounding, style.palette.hover);
    }
    if focused {
        focus_ring(ui, rect, rounding);
    }
    resp.clicked
}

/// The state while the game runs. It is as wide while it is paused, and each key has one place.
fn play_chip(play: PlayView) -> Chip<'static> {
    let pause = match play.mode {
        PlayMode::Paused => "Resume",
        _ => "Pause",
    };
    let (state, eject) = match (play.ejected, play.mode) {
        (true, PlayMode::Paused) => ("Paused \u{b7} Ejected", "Return"),
        (true, _) => ("Playing \u{b7} Ejected", "Return"),
        (false, PlayMode::Paused) => ("Paused", "Eject"),
        (false, _) => ("Playing", "Eject"),
    };
    let slot = |now, others| Slot { now, others };
    let states: &[&str] = match play.ejected {
        true => &["Playing \u{b7} Ejected", "Paused \u{b7} Ejected"],
        false => &["Playing", "Paused"],
    };
    Chip {
        name: "play state",
        dot: Some(ChipDot::Play(play.mode)),
        state: slot(state, states),
        keys: vec![
            ("F5", slot("Stop", &[])),
            ("F6", slot(pause, &["Pause", "Resume"])),
            ("F8", slot(eject, &["Eject", "Return"])),
        ],
        is_clickable: true,
    }
}

/// What is said about the values that were changed while the game ran.
struct ChangesSay {
    text: String,
    /// Under it.
    more: &'static str,
    /// The text where there is no room for that.
    short: String,
    buttons: Vec<(Button, ChangesAnswer)>,
}

impl ChangesSay {
    fn new(after: &AfterPlay) -> Self {
        let values = |count: usize| match count {
            1 => "1 value".to_string(),
            count => format!("{count} values"),
        };
        let count = after.changes.len();
        let answered = match after.kept() {
            Some(count) => Some((
                format!("{} kept", values(count)),
                "Takes out of the scene again what you kept",
            )),
            None if after.is_discarded() => Some((
                format!("{} discarded", values(count)),
                "Brings back what you discarded",
            )),
            None => None,
        };
        if let Some((text, tip)) = answered {
            let undo = Button::new("Undo").tooltip(tip);
            return Self {
                short: text.clone(),
                text,
                more: "",
                buttons: vec![(undo, ChangesAnswer::BringBack)],
            };
        }
        let show = Button::new("Review\u{2026}").name("Show");
        let show = show.tooltip("Each value, before and while playing");
        let discard = Button::new(format!("Discard {count}")).name("Discard");
        let discard = discard.tooltip(format!("Discard  Esc\n{DISCARD}"));
        let keep = match count {
            1 => "Keep 1 changed value?".to_string(),
            count => format!("Keep {count} changed values?"),
        };
        Self {
            text: match count {
                1 => "You changed 1 value while playing. Keep it?".into(),
                n => format!("You changed {n} values while playing. Keep them?"),
            },
            more: "The next Play discards them",
            short: keep,
            buttons: vec![
                (discard.danger_outline(), ChangesAnswer::Discard),
                (show, ChangesAnswer::Show),
                (keep_button(&after.changes).primary(), ChangesAnswer::Keep),
            ],
        }
    }

    /// With the whole text, or the short one.
    fn width(&self, ui: &mut Ui, is_short: bool) -> f32 {
        let font = ui.style().fonts.body;
        let text = if is_short { &self.short } else { &self.text };
        let mut painter = ui.painter();
        let text = painter.measure_text_family(text, font, None, FontFamily::Medium);
        let buttons = self.buttons.iter();
        let buttons = buttons.map(|(it, _)| it.desired_size(ui).x + CHIP_GAP);
        (CHIP_PAD + text.x + CHIP_PART - CHIP_GAP + buttons.sum::<f32>() + GROUP_PAD).ceil()
    }
}

/// The question is under the tools, where the state of the game was, and the answer where every
/// editor says what it has just done: at the middle of the bottom.
fn changes_rect(ui: &mut Ui, overlay: &Overlay, image: Rect, after: &AfterPlay) -> Option<Rect> {
    const FROM_BOTTOM: f32 = 12.0;
    let say = ChangesSay::new(after);
    if !after.waits() {
        let width = say.width(ui, false);
        let x = (image.center().x - width * 0.5).round();
        let at = Pos2::new(x, image.max.y - FROM_BOTTOM - GROUP_H);
        return overlay.chip_at(image, at, width);
    }
    let mut rect = overlay.chip_below(image, say.width(ui, false));
    if let Some(rect) = &mut rect {
        rect.max.y = rect.min.y + QUESTION_H;
    }
    rect.or_else(|| overlay.chip_below(image, say.width(ui, true)))
}

fn changes_chip(ui: &mut Ui, rect: Rect, after: &AfterPlay) -> Option<ChangesAnswer> {
    let style = ui.style();
    let say = ChangesSay::new(after);
    let has_more = rect.height() > GROUP_H;
    let text = if has_more || !after.waits() {
        &say.text
    } else {
        &say.short
    };
    let id = ui.alloc_id("vp_changes");
    ui.name_next(match after.kept() {
        Some(_) => "kept changes",
        None if after.is_discarded() => "discarded changes",
        None => "play changes",
    });
    ui.record(id, crusty_gui::ui_tree::WidgetKind::Label, text, rect);
    group(ui, rect);
    let font = style.fonts.body;
    let line = font * 1.25;
    let lines = if has_more { 2.0 * line + 2.0 } else { line };
    let at = Pos2::new(rect.min.x + CHIP_PAD, rect.center().y - lines * 0.5);
    let (color, medium) = (style.palette.text, FontFamily::Medium);
    let used = ui
        .painter()
        .text_family(at, text, font, color, None, medium);
    if has_more {
        let at = at + Vec2::new(0.0, line + 2.0);
        let color = style.palette.text_secondary;
        ui.painter().text(at, say.more, font, color, None);
    }
    let mut x = at.x + used.x + CHIP_PART;
    // As far from the right edge as from the two others.
    let top = rect.center().y - BUTTON_H * 0.5;
    let mut answer = None;
    for (button, does) in say.buttons {
        let size = Vec2::new(button.desired_size(ui).x, BUTTON_H);
        let at = Rect::from_min_size(Pos2::new(x, top), size);
        if button.at(at).show(ui).clicked {
            answer = Some(does);
        }
        x += size.x + CHIP_GAP;
    }
    answer
}

/// A key with the gap to what it does.
fn cap_width(ui: &mut Ui, key: &str) -> f32 {
    HintStrip::new(&[(key, "")]).width(ui)
}

/// The keys of the brush, and what each of them does now.
fn brush_keys(brush: &BrushSummary) -> impl Iterator<Item = (&'static str, &'static str)> {
    let esc = match brush.has_stroke {
        true => "Cancel",
        false => "Exit",
    };
    let shift = brush.with_shift.map(|does| ("Shift", does));
    shift.into_iter().chain([("Esc", esc)])
}

/// The brush and its keys, while the Landscape mode is on. The Inspector has its settings.
/// Returns whether there was room for it.
fn brush_chip(ui: &mut Ui, image: Rect, overlay: &Overlay, brush: &BrushSummary) -> bool {
    let keys = brush_keys(brush).map(|(key, now)| match key {
        // It stays where it is when a stroke begins.
        "Esc" => (
            key,
            Slot {
                now,
                others: &["Cancel", "Exit"],
            },
        ),
        _ => (key, Slot { now, others: &[] }),
    });
    let chip = Chip {
        name: "brush",
        dot: None,
        state: Slot {
            now: &brush.what,
            others: &[],
        },
        keys: keys.collect(),
        is_clickable: false,
    };
    let width = chip.width(ui);
    let place = overlay.chip_under_tools(image, width);
    if let Some(rect) = place {
        chip.show_at(ui, rect);
    }
    place.is_some()
}

/// What the mouse does with the brush, and the keys where the chip does not name them.
fn brush_hints(ui: &mut Ui, image: Rect, brush: &BrushSummary, has_chip: bool) {
    let mut hints = vec![("", "Drag to use the brush")];
    if !has_chip {
        hints.extend(brush_keys(brush));
    }
    leave_hints(ui, image, &hints);
}

/// How to move in the scene. `focus` is the key of Frame Selection.
fn camera_hints(ui: &mut Ui, image: Rect, focus: Option<&str>) {
    let mut hints = vec![
        ("", "Right-drag to look around"),
        ("WASD", "Fly as you look"),
    ];
    hints.extend(focus.map(|key| (key, "Frame the selection")));
    leave_hints(ui, image, &hints);
}

/// The line around the picture, broken into dashes.
fn dashed_frame(ui: &mut Ui, image: Rect, color: Color) {
    const DASH: f32 = 12.0;
    const BETWEEN: f32 = 6.0;
    let mut painter = ui.painter();
    let mut x = image.min.x;
    while x < image.max.x {
        let size = Vec2::new(DASH.min(image.max.x - x), PLAY_FRAME);
        for y in [image.min.y, image.max.y - PLAY_FRAME] {
            painter.rect_filled(Rect::from_min_size(Pos2::new(x, y), size), 0.0, color);
        }
        x += DASH + BETWEEN;
    }
    let mut y = image.min.y;
    while y < image.max.y {
        let size = Vec2::new(PLAY_FRAME, DASH.min(image.max.y - y));
        for x in [image.min.x, image.max.x - PLAY_FRAME] {
            painter.rect_filled(Rect::from_min_size(Pos2::new(x, y), size), 0.0, color);
        }
        y += DASH + BETWEEN;
    }
}

fn drag_of_box<'a>(ui: &'a mut Ui) -> &'a mut DragTracker {
    let memory = &mut ui.ctx_mut().memory;
    memory.data_get_or_insert_with(Id::new("vp_box"), DragTracker::default)
}

/// The groups of tools along the top of the picture, and the compass.
fn draw_overlay(
    ui: &mut Ui,
    image: Rect,
    overlay: &Overlay,
    (snaps_by, speed): (&[String], &str),
    ctx: ViewportPanelCtx,
    action: &mut ViewportAction,
) {
    let (settings, icons) = (ctx.settings, ctx.icons);
    let is_in_view = overlay.snap.or(overlay.snap_menu).is_none();
    let in_view = if is_in_view { snaps_by } else { &[] };
    let view_button = view_button(settings.shading, in_view, overlay.says_snap);
    // The game has the mouse and the keys: the tools are not for it.
    let off = (!ctx.play.camera_is_the_editors()).then_some(TOOLS_OFF);
    let shift = ui.ctx().input.modifiers.contains(Modifiers::SHIFT);
    let mut ground = ctx.ground;
    let sculpt = ground.as_mut().map(|it| &mut *it.mode);
    transform_tools(
        ui,
        overlay.tools,
        overlay.space,
        settings,
        icons,
        off,
        sculpt,
    );
    if let Some(rect) = overlay.snap {
        snap_tools(ui, rect, settings, icons, off);
    }
    if let Some(rect) = overlay.snap_menu {
        snap_menu(ui, rect, settings, icons, snap_button(snaps_by, off));
    }
    if let Some(rect) = overlay.view {
        // What has no place of its own is in this menu.
        let has = ViewMenuHas {
            wireframe: ctx.can_show_wireframe,
            space: overlay.space.is_none() && off.is_none(),
            snap: is_in_view && off.is_none(),
            speed: overlay.speed.is_none(),
        };
        view_menu(ui, rect, view_button, settings, icons, has);
    }
    if let Some(rect) = overlay.speed {
        let icon = icons.get("camera-speed").copied();
        let at = group(ui, rect);
        let size = Vec2::new(rect.width() - 2.0 * GROUP_PAD, BUTTON_H);
        camera_speed_button(ui, Rect::from_min_size(at, size), icon, speed, settings);
    }
    let brush = ground.and_then(|it| it.summary(shift));
    match brush {
        Some(brush) => {
            // The changes made while playing want the same place, and the brush says less.
            let has_chip = overlay.changes.is_none() && brush_chip(ui, image, overlay, &brush);
            brush_hints(ui, image, &brush, has_chip);
        }
        // The keys of the game are its own, and the chip has those that leave it.
        None if ctx.gizmo.is_dragging() => {
            // What Ctrl does is the other of what happens without it.
            let does = match settings.current_snap_enabled() {
                true => "Without steps",
                false => "In steps",
            };
            leave_hints(ui, image, &[("Ctrl", does)]);
        }
        None if off.is_none() => camera_hints(ui, image, ctx.focus_key),
        None => {}
    }
    let mode = ctx.camera.current_mode();
    camera_mode_chip(ui, overlay.full_size, mode, settings.camera_speed);

    let key = ctx.full_size_key.map(|key| format!("  {key}"));
    let tooltip = format!(
        "{}{}",
        if ctx.full_size {
            "Leave full size"
        } else {
            "Full size"
        },
        key.unwrap_or_default()
    );
    let at = group(ui, overlay.full_size);
    action.toggle_full_size = pill_button(
        ui,
        Rect::from_min_size(at, Vec2::new(BUTTON_W, BUTTON_H)),
        icons.get("fullscreen").copied(),
        "⛶",
        ctx.full_size,
        None,
        "full size",
        &tooltip,
        None,
    );

    if let Some(center) = overlay.compass {
        action.look_from = compass(ui, center, ctx.camera);
    }
}

/// `Key::Char` may arrive upper- or lowercase depending on shift state.
fn key_pressed(ui: &Ui, c: char) -> bool {
    let input = &ui.ctx().input;
    input.key_pressed(Key::Char(c)) || input.key_pressed(Key::Char(c.to_ascii_uppercase()))
}

fn placeholder(ui: &mut Ui, rect: Rect) {
    let style = ui.style();
    let center = rect.center();
    let heading = "3D Viewport";
    let hw = ui.painter().measure_text(heading, 20.0, None).x;
    ui.painter().text(
        Pos2::new(center.x - hw * 0.5, center.y - 40.0),
        heading,
        20.0,
        style.palette.text,
        None,
    );
    let size_text = format!("Size: {:.0} x {:.0}", rect.width(), rect.height());
    let sw = ui.painter().measure_text(&size_text, 14.0, None).x;
    ui.painter().text(
        Pos2::new(center.x - sw * 0.5, center.y - 12.0),
        &size_text,
        14.0,
        style.palette.text_secondary,
        None,
    );
    let init = "Initializing viewport texture...";
    let iw = ui.painter().measure_text(init, 14.0, None).x;
    ui.painter().text(
        Pos2::new(center.x - iw * 0.5, center.y + 14.0),
        init,
        14.0,
        style.palette.text_disabled,
        None,
    );
}

// ── toolbar ─────────────────────────────────────────────────────────────────

/// The background of a group of tools. Returns where its first button goes.
pub(super) fn group(ui: &mut Ui, rect: Rect) -> Pos2 {
    let style = ui.style();
    ui.painter()
        .rect_filled(rect, style.rounding.widget, style.palette.window);
    ui.painter()
        .rect_stroke(rect, style.rounding.widget, 1.0, style.palette.stroke);
    Pos2::new(rect.min.x + GROUP_PAD, rect.min.y + GROUP_PAD)
}

fn transform_tools(
    ui: &mut Ui,
    rect: Rect,
    // How wide the switch of the axes is, if there is room for it.
    space_w: Option<f32>,
    settings: &mut ViewportSettings,
    icons: &HashMap<String, TextureId>,
    off: Option<&str>,
    mut sculpt: Option<&mut SculptMode>,
) {
    let Pos2 { mut x, y } = group(ui, rect);
    let sculpts = sculpt.as_ref().is_some_and(|it| it.is_on());
    let tools = [
        (ToolMode::Select, "select", "select", "Q", "Select  Q"),
        (ToolMode::Translate, "translate", "move", "W", "Move  W"),
        (ToolMode::Rotate, "rotate", "rotation", "E", "Rotate  E"),
        (ToolMode::Scale, "scale", "scale", "R", "Scale  R"),
    ];
    for (mode, name, stem, fallback, tooltip) in tools {
        let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(BUTTON_W, BUTTON_H));
        let selected = settings.tool_mode == mode && !sculpts;
        if pill_button(
            ui,
            r,
            icons.get(stem).copied(),
            fallback,
            selected,
            Some(row_colors(false, selected || ui.contains_pointer(r))),
            name,
            tooltip,
            off,
        ) {
            settings.tool_mode = mode;
            if let Some(sculpt) = &mut sculpt {
                sculpt.turn_off();
            }
        }
        x = r.max.x + BUTTON_GAP;
    }

    x = separator(ui, rect, x - BUTTON_GAP);

    let mut end = x - SEPARATOR_W;
    if let Some(width) = space_w {
        let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, BUTTON_H));
        space_switch(ui, r, &mut settings.gizmo_orientation, off);
        end = r.max.x;
    }

    if let Some(sculpt) = sculpt {
        x = separator(ui, rect, end);
        let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(BUTTON_W, BUTTON_H));
        let icon = icons.get("terrain").copied();
        let tooltip = "Sculpt or Paint Ground\nRaise, lower and flatten the ground, or paint it \
                       with materials. Esc takes a stroke back, then ends the brush.";
        let colors = Some(row_colors(false, sculpts || ui.contains_pointer(r)));
        if pill_button(
            ui, r, icon, "\u{25b2}", sculpts, colors, "sculpt", tooltip, off,
        ) {
            sculpt.toggle();
        }
    }
}

const SPACES: [&str; 2] = ["World", "Local"];

/// Both words of it, and the one that is on has the look of all that is on.
fn space_width(ui: &mut Ui) -> f32 {
    segmented_width(ui, &SPACES)
}

/// Whose axes the handles follow.
fn space_switch(ui: &mut Ui, rect: Rect, space: &mut GizmoOrientation, off: Option<&str>) {
    let active = usize::from(*space == GizmoOrientation::Local);
    let picked = ui.named("space", |ui| {
        SegmentedControl::new("vp_space", &SPACES)
            .enabled(off.is_none())
            .show(ui, rect, active)
    });
    match picked {
        Some(0) => *space = GizmoOrientation::World,
        Some(_) => *space = GizmoOrientation::Local,
        None => {}
    }
    let half = Vec2::new(rect.width() * 0.5, rect.height());
    for (at, word) in SPACES.iter().enumerate() {
        let left = rect.min + Vec2::new(half.x * at as f32, 0.0);
        let whose = ["the world", "the entity"][at];
        let tooltip = format!("{word}\nThe handles follow the axes of {whose}.");
        let segment = Rect::from_min_size(left, half);
        tool_tooltip(ui, segment, off.unwrap_or(&tooltip), false);
    }
}

/// The three kinds of snapping, each with what switches it and its step.
fn snap_tools_of(settings: &mut ViewportSettings) -> [(SnapTool, &mut bool, &mut f32); 3] {
    let grid = SnapTool {
        id: Id::new(("vp_snap", "grid snap")),
        name: "grid snap",
        tooltip: "Grid snapping",
        icon: "snap-grid",
        word: "Move",
        unit: "m",
        steps: GRID_SNAP_VALUES,
        range: GRID_SNAP_RANGE,
        speed: 0.01,
    };
    let rotation = SnapTool {
        id: Id::new(("vp_snap", "rotation snap")),
        name: "rotation snap",
        tooltip: "Rotation snapping",
        icon: "snap-angle",
        word: "Rotate",
        unit: "\u{b0}",
        steps: ROTATION_SNAP_VALUES,
        range: ROTATION_SNAP_RANGE,
        speed: 0.5,
    };
    let scale = SnapTool {
        id: Id::new(("vp_snap", "scale snap")),
        name: "scale snap",
        tooltip: "Scale snapping",
        icon: "snap-scale",
        word: "Scale",
        unit: "\u{d7}",
        steps: SCALE_SNAP_VALUES,
        range: SCALE_SNAP_RANGE,
        speed: 0.01,
    };
    let s = settings;
    [
        (grid, &mut s.grid_snap_enabled, &mut s.snap_translate),
        (rotation, &mut s.rotation_snap_enabled, &mut s.snap_rotate),
        (scale, &mut s.scale_snap_enabled, &mut s.snap_scale),
    ]
}

fn snap_tools(
    ui: &mut Ui,
    rect: Rect,
    settings: &mut ViewportSettings,
    icons: &HashMap<String, TextureId>,
    off: Option<&str>,
) {
    let mut at = group(ui, rect);
    for (tool, on, step) in snap_tools_of(settings) {
        at.x += tool.show(ui, at, icons, on, step, off) + SNAP_GAP;
    }
}

/// On as soon as one of the three is: `snaps_by` has the steps that are.
fn snap_button(snaps_by: &[String], off: Option<&str>) -> Button {
    let steps = match snaps_by.is_empty() {
        true => "Off".to_string(),
        false => snaps_by.join(", "),
    };
    let button = bar_button(None, "Snap").caret().ghost();
    button
        .toggled(!snaps_by.is_empty())
        .blocked(off)
        .tooltip(format!("Snap: {steps}\nHold Ctrl for the opposite."))
}

/// The three kinds of snapping in the menu of one button.
fn snap_menu(
    ui: &mut Ui,
    rect: Rect,
    settings: &mut ViewportSettings,
    icons: &HashMap<String, TextureId>,
    button: Button,
) {
    let at = group(ui, rect);
    let size = Vec2::new(rect.width() - 2.0 * GROUP_PAD, BUTTON_H);
    ui.name_next("snap menu");
    let button = button.at(Rect::from_min_size(at, size)).show(ui);
    let opens = Opens::by(ui, button.clicked);
    let id = Id::new("vp_snap_menu");
    popup(ui, id, &button, VIEW_MENU_W, opens, |ui, _| {
        ui.named("snap menu", |ui| snap_rows(ui, settings, icons, 4.0));
    });
}

/// Each kind of snapping as a checkbox with its word, and its step at the right. `left`: free
/// before the boxes, which are in line with those of the menu that they stand in.
fn snap_rows(
    ui: &mut Ui,
    settings: &mut ViewportSettings,
    icons: &HashMap<String, TextureId>,
    left: f32,
) {
    let widths = snap_tools_of(settings).map(|(tool, _, step)| tool.list_width(ui, *step));
    let list_w = widths.into_iter().fold(0.0, f32::max);
    for (tool, on, step) in snap_tools_of(settings) {
        let tool = SnapTool { icon: "", ..tool };
        let row = ui.allocate(Vec2::new(ui.available().width(), BUTTON_H + 4.0));
        let row = Rect::from_min_max(
            row.min + Vec2::new(left, 2.0),
            row.max - Vec2::new(4.0, 2.0),
        );
        tool.show_row(ui, row, list_w, icons, on, step);
    }
}

/// Its tooltip says how the scene is drawn now: the menu has more than the
/// shading, so the button is not called by that. `snaps_by`: the steps that are on and only in
/// the menu, which the line of a tool that is on says, and with `says_snap` the button too.
fn view_button(shading: Shading, snaps_by: &[String], says_snap: bool) -> Button {
    let shading = match shading {
        Shading::Lit => "Lit",
        Shading::Wireframe => "Wireframe",
    };
    let word = match says_snap {
        true => "View \u{b7} Snap",
        false => "View",
    };
    let steps = match snaps_by.is_empty() {
        true => String::new(),
        false => format!("Snaps to: {}\n", snaps_by.join(", ")),
    };
    let button = bar_button(None, word).caret().ghost();
    button.toggled(!snaps_by.is_empty()).tooltip(format!(
        "View: {shading}\n{steps}Shading, render scale, and what is drawn over the scene"
    ))
}

#[derive(Clone, Copy)]
struct ViewMenuHas {
    /// The device can draw meshes as lines.
    wireframe: bool,
    space: bool,
    snap: bool,
    speed: bool,
}

/// The words of the render scale side by side.
const VIEW_MENU_W: f32 = 172.0;

/// The View button and its menu: how the scene is drawn, and what is drawn
/// with it.
fn view_menu(
    ui: &mut Ui,
    rect: Rect,
    button: Button,
    settings: &mut ViewportSettings,
    icons: &HashMap<String, TextureId>,
    has: ViewMenuHas,
) {
    let at = group(ui, rect);
    let size = Vec2::new(rect.width() - 2.0 * GROUP_PAD, BUTTON_H);
    let id = Id::new("vp_view_menu");
    ui.name_next("view menu");
    let button = button.at(Rect::from_min_size(at, size)).show(ui);
    let opens = Opens::by(ui, button.clicked);
    let width = if has.speed { SPEED_MENU_W } else { VIEW_MENU_W };
    popup(ui, id, &button, width, opens, |ui, _| {
        ui.named("view menu", |ui| {
            ui.menu_group_header("Shading");
            ui.menu_radio("Lit", &mut settings.shading, Shading::Lit);
            if has.wireframe {
                ui.menu_radio("Wireframe", &mut settings.shading, Shading::Wireframe);
            }
            ui.menu_group_header("Render scale");
            let picked = &mut settings.render_scale_percent;
            render_scale_row(ui, picked);
            ui.menu_group_header("Show");
            ui.menu_check("Grid", Some("G"), &mut settings.grid_visible);
            ui.menu_check("Gizmos", Some("Shift+G"), &mut settings.gizmos_visible);
            ui.menu_check("Icons", None, &mut settings.icons_visible);
            ui.menu_check("Collision", Some("Alt+C"), &mut settings.collision_visible);
            let top = ui.cursor();
            ui.menu_check(
                "Collision parts",
                None,
                &mut settings.collision_grid_visible,
            );
            let end = Pos2::new(ui.available().max.x, ui.cursor().y);
            let tip = "The blocks that built collision is cut into, which load one by one";
            show_tooltip_for(ui, Rect::from_min_max(top, end), tip);
            if has.space {
                ui.menu_group_header("Axes of the handles");
                let space = &mut settings.gizmo_orientation;
                for (word, one) in SPACES
                    .into_iter()
                    .zip([GizmoOrientation::World, GizmoOrientation::Local])
                {
                    ui.menu_radio(word, space, one);
                }
            }
            if has.snap {
                ui.menu_group_header("Snap");
                snap_rows(ui, settings, icons, 10.0);
            }
            if has.speed {
                ui.menu_group_header("Camera speed");
                speed_rows(ui, settings);
            }
        });
    });
}

/// In one line: with all that can be here the menu is as high as a small window.
fn render_scale_row(ui: &mut Ui, picked: &mut u32) {
    let words: Vec<String> = RENDER_SCALE_VALUES
        .iter()
        .map(|percent| format!("{percent}%"))
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let active = RENDER_SCALE_VALUES.iter().position(|it| it == picked);
    let row = ui.allocate(Vec2::new(ui.available().width(), BUTTON_H + 4.0));
    let row = Rect::from_min_max(
        row.min + Vec2::new(10.0, 2.0),
        row.max - Vec2::new(4.0, 2.0),
    );
    let active = active.unwrap_or(words.len());
    if let Some(at) = SegmentedControl::new("render scale", &words).show(ui, row, active) {
        *picked = RENDER_SCALE_VALUES[at];
    }
}

/// What a drag does to the camera now, under the right end of the tools.
fn camera_mode_chip(ui: &mut Ui, above: Rect, mode: CameraControlMode, speed: f32) {
    // Small typed marks: the assets map's bright tone, same slots the modes
    // always used (cameras / vfx / materials).
    let (state, color) = match mode {
        CameraControlMode::Fly => {
            let status = super::theme::Palette::invariant_status();
            (format!("Fly {}", speed_text(speed)), status.success)
        }
        CameraControlMode::Orbit => ("Orbit".into(), super::theme::asset_color("cameras")),
        CameraControlMode::Pan => ("Pan".into(), super::theme::asset_color("vfx")),
        CameraControlMode::LookDrag => ("Look".into(), super::theme::asset_color("materials")),
        CameraControlMode::None => return,
    };
    let chip = Chip {
        name: "camera mode",
        dot: Some(ChipDot::Color(color)),
        state: Slot {
            now: &state,
            others: &[],
        },
        keys: Vec::new(),
        is_clickable: false,
    };
    // Below the row of the other chips, so that it is on none of them.
    let y = above.max.y + 2.0 * GROUP_GAP + GROUP_H;
    let width = chip.width(ui);
    let at = Pos2::new(above.max.x - width, y);
    chip.show_at(ui, Rect::from_min_size(at, Vec2::new(width, GROUP_H)));
}

/// Vertical separator line; returns the next cursor x.
fn separator(ui: &mut Ui, group: Rect, x: f32) -> f32 {
    let stroke = ui.style().palette.stroke;
    let line_x = x + (SEPARATOR_W * 0.5).floor();
    ui.painter().line_segment(
        Pos2::new(line_x, group.min.y + 7.0),
        Pos2::new(line_x, group.max.y - 7.0),
        1.0,
        stroke,
    );
    x + SEPARATOR_W
}

/// Toolbar icon button (26×24, 3px radius), flat on the panel at rest. On, it has the gray
/// surface and the line of all that is on. `name` is its path in the UI tree.
#[allow(clippy::too_many_arguments)]
fn pill_button(
    ui: &mut Ui,
    rect: Rect,
    icon: Option<TextureId>,
    fallback: &str,
    selected: bool,
    // The tint, for an icon that does not take the button's state colour.
    tint: Option<Color>,
    name: &str,
    tooltip: &str,
    // Why it cannot be used now: it is faded then, and says this.
    off: Option<&str>,
) -> bool {
    let style = ui.style();
    let id = ui.alloc_id(("vp_toolbar_btn", name));
    // Named by `name`, not by the tooltip: a tooltip is copy that may be
    // reworded, and a path is what replays hold on to.
    ui.name_next(name);
    // Tab reaches it, and one that is off too: it says why.
    let (resp, focused) = ui.interact_tab_stop(id, rect);
    if let Some(node) = ui.record(id, crusty_gui::ui_tree::WidgetKind::Button, "", rect) {
        node.text = tooltip.to_string();
        node.checked = Some(selected);
        node.enabled = off.is_none();
    }
    let rounding = style.rounding.small;
    tool_tooltip(ui, rect, off.unwrap_or(tooltip), focused);
    if off.is_some() {
        let faded = match tint {
            Some(own) => own.with_alpha(OFF_ALPHA),
            None => style.palette.text_disabled,
        };
        paint_icon_centered(ui, rect, icon, fallback, faded);
        if focused {
            focus_ring(ui, rect, rounding);
        }
        return false;
    }
    let hovered = resp.hovered;
    if selected {
        ui.painter().selected_segment(rect, rounding, &style);
    } else if hovered {
        ui.painter()
            .rect_filled(rect, rounding, style.palette.hover);
    }

    let tint = tint.unwrap_or(if selected || hovered {
        style.palette.text
    } else {
        style.palette.text_secondary
    });
    paint_icon_centered(ui, rect, icon, fallback, tint);
    // Last, so that the fill of a tool that is selected does not cover it.
    if focused {
        focus_ring(ui, rect, rounding);
    }
    resp.clicked
}

/// The speed of the camera with its list: a line to drag, and the numbers.
fn camera_speed_button(
    ui: &mut Ui,
    rect: Rect,
    icon: Option<TextureId>,
    value_text: &str,
    settings: &mut ViewportSettings,
) {
    let id = Id::new("vp_camera_speed");
    let tooltip = "Camera speed\nHow fast the camera flies. Hold the right mouse button and turn \
                   the wheel to change it.";
    let split = split_button_chrome(
        ui,
        rect,
        Face::Icon(icon, "📷"),
        None,
        value_text,
        "camera speed",
        [tooltip, tooltip],
        id,
        None,
    );

    popup(ui, id, &split.list, SPEED_MENU_W, split.opens, |ui, _| {
        ui.named("camera speed", |ui| {
            ui.menu_group_header("Camera speed");
            speed_rows(ui, settings);
        });
    });
}

/// A line to drag, and the numbers.
fn speed_rows(ui: &mut Ui, settings: &mut ViewportSettings) {
    let camera_speed = &mut settings.camera_speed;
    let camera_speed_scalar = &mut settings.camera_speed_scalar;
    let style = ui.style();
    speed_row(ui, "Speed", |ui| {
        ui.name_next("speed");
        DragValue::new(camera_speed)
            .range(SPEED_RANGE)
            .speed(0.01)
            .unit("\u{d7}")
            .width(SPEED_FIELD_W)
            .show(ui);
    });

    // Logarithmic slider. With the keyboard: Left and Right.
    let slider_rect = ui.allocate(Vec2::new(ui.available().width(), 16.0));
    ui.name_next("slider");
    let slider = Id::new("vp_camera_speed_slider");
    let (resp, focused) = ui.interact_focusable(slider, slider_rect);
    let track = Rect::from_min_max(
        Pos2::new(slider_rect.min.x + 4.0, slider_rect.center().y - 2.0),
        Pos2::new(slider_rect.max.x - 4.0, slider_rect.center().y + 2.0),
    );
    let (least, most) = (*SPEED_RANGE.start(), *SPEED_RANGE.end());
    let (log_min, log_max) = (least.ln(), most.ln());
    if resp.pressed {
        if let Some(p) = ui.ctx().input.pointer_pos {
            let t = ((p.x - track.min.x) / track.width()).clamp(0.0, 1.0);
            *camera_speed = (log_min + t * (log_max - log_min)).exp();
        }
    }
    let key = |key| focused && ui.ctx().input.key_pressed(key);
    let step = f32::from(key(Key::ArrowRight)) - f32::from(key(Key::ArrowLeft));
    if step != 0.0 {
        let to = camera_speed.ln() + step * (log_max - log_min) / SPEED_STEPS;
        *camera_speed = to.exp().clamp(least, most);
    }
    let t = ((camera_speed.ln() - log_min) / (log_max - log_min)).clamp(0.0, 1.0);
    // As every other slider.
    ui.painter().rect_filled(track, 2.0, style.palette.stroke);
    let mut filled = track;
    filled.max.x = track.min.x + t * track.width();
    ui.painter()
        .rect_filled(filled, 2.0, style.palette.text_secondary);
    let handle_color = if resp.pressed {
        style.palette.accent_active
    } else if resp.hovered || focused {
        style.palette.text
    } else {
        style.palette.text_secondary
    };
    let knob = Pos2::new(track.min.x + t * track.width(), slider_rect.center().y);
    ui.painter().circle_filled(knob, 6.0, handle_color);
    if focused {
        focus_ring(ui, slider_rect, style.rounding.small);
    }

    speed_row(ui, "Speed with Shift", |ui| {
        ui.name_next("scalar");
        DragValue::new(camera_speed_scalar)
            .range(0.1..=10.0)
            .speed(0.1)
            .unit("\u{d7}")
            .width(SPEED_FIELD_W)
            .show(ui);
    });
}

/// Of the icon before the speed.
const SPEED_ICON_W: f32 = 24.0;
const SPEED_FIELD_W: f32 = 64.0;
const SPEED_MENU_W: f32 = 204.0;
const SPEED_RANGE: RangeInclusive<f32> = 0.03..=8.0;
/// Presses of an arrow key from the slowest to the fastest.
const SPEED_STEPS: f32 = 24.0;

/// A label and its field in the menu of the camera's speed, the field at the
/// right edge.
fn speed_row(ui: &mut Ui, label: &str, field: impl FnOnce(&mut Ui)) {
    let height = ui.style().metrics.control_height;
    ui.row(height, |ui| {
        // Where the heading over it starts.
        ui.add_space(10.0);
        let dim = ui.style().palette.text_secondary;
        let used = Label::new(label).color(dim).show(ui).rect.width();
        let room = ui.available().width() - SPEED_FIELD_W - 6.0;
        ui.add_space((room - used).max(4.0) - 6.0);
        field(ui);
    });
}

/// The speed of the camera as the button shows it: `×1`, `×0.5`.
fn speed_text(speed: f32) -> String {
    with_unit_of(&format_number(speed, 0, 2), "\u{d7}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever the width, nothing lies on top of something else, and full
    /// size is there.
    #[test]
    fn the_tools_fit_beside_each_other_or_are_left_out() {
        let both = [false, true].into_iter();
        let all = both.flat_map(|it| (230..900).map(move |width| (it, width)));
        for (can_sculpt, width) in all {
            let extra = if can_sculpt { 40 } else { 0 };
            let image = Rect::from_min_size(Pos2::ZERO, Vec2::new(width as f32, 400.0));
            let widths = Widths {
                space: 96.0,
                snaps: [76.0, 60.0, 60.0],
                snap_menu: 62.0,
                view: 78.0,
                view_snap: 118.0,
                snaps_on: true,
                speed: 60.0,
            };
            let overlay = Overlay::new(image, false, widths, true, can_sculpt);
            let groups = [
                Some(overlay.tools),
                overlay.snap.or(overlay.snap_menu),
                overlay.view,
                overlay.speed,
                Some(overlay.full_size),
            ];
            let groups: Vec<_> = groups.into_iter().flatten().collect();
            for pair in groups.windows(2) {
                assert!(pair[0].max.x + GROUP_GAP <= pair[1].min.x, "at {width}");
            }
            assert!(overlay.full_size.max.x <= image.max.x);
            assert!(width < 672 + extra || groups.len() == 5, "at {width}");
            let has_space = overlay.space.is_some();
            assert!(width < 480 + extra || has_space, "at {width}");
            // Snapping has a button of its own in every view that is not tiny.
            let has_snap = overlay.snap.or(overlay.snap_menu).is_some();
            assert!(width < 370 + extra || has_snap, "at {width}");
            assert!(!has_snap || !overlay.says_snap, "at {width}");
            // What is left out is in the View menu, which goes last.
            let is_left = overlay.snap.is_some() || overlay.view.is_some() || width < 300 + extra;
            assert!(is_left, "at {width}");
        }
    }

    #[test]
    fn a_line_goes_around_what_is_taken() {
        let line = [0.0, 50.0, 100.0].map(|x| Pos2::new(x, 0.0));
        assert_eq!(around(&line, &[]), [line.to_vec()]);
        let parts = around(&line, &[(Pos2::new(40.0, 0.0), 5.0)]);
        let ends = parts.iter().map(|part| (part[0].x, part[part.len() - 1].x));
        assert_eq!(ends.collect::<Vec<_>>(), [(0.0, 35.0), (45.0, 100.0)]);
        // Two that meet are one gap, also over a corner of the line.
        let two = [(Pos2::new(44.0, 0.0), 5.0), (Pos2::new(52.0, 0.0), 5.0)];
        let parts = around(&line, &two);
        let ends = parts.iter().map(|part| (part[0].x, part[part.len() - 1].x));
        assert_eq!(ends.collect::<Vec<_>>(), [(0.0, 39.0), (57.0, 100.0)]);
        // Beside it nothing is cut, and all of it can be in one.
        assert_eq!(around(&line, &[(Pos2::new(40.0, 6.0), 5.0)]).len(), 1);
        assert!(around(&line, &[(Pos2::new(50.0, 0.0), 80.0)]).is_empty());
    }

    #[test]
    fn the_speed_is_short_and_has_its_unit() {
        assert_eq!(speed_text(1.0), "\u{d7}1");
        assert_eq!(speed_text(0.5), "\u{d7}0.5");
        assert_eq!(speed_text(0.25), "\u{d7}0.25");
    }
}
