//! Viewport panel rendered with crusty-gui: the scene image over the whole
//! panel, and on it the tools in small groups along the top and the compass in
//! the corner.

use std::collections::HashMap;
use std::ops::RangeInclusive;

use crusty_gui::context::{CursorIcon, Direction, Ui, UiOptions};
use crusty_gui::dock::SHOW_TABS_CORNER;
use crusty_gui::id::Id;
use crusty_gui::input::{DragTracker, GestureEnd, Key, Modifiers, DRAG_THRESHOLD};
use crusty_gui::math::{Color, Pos2, Rect, Rounding, Vec2};
use crusty_gui::paint::{PaintCmd, TextureId};
use crusty_gui::response::Response;
use crusty_gui::text::FontFamily;
use crusty_gui::widgets::{
    format_number, paint_chevron, with_unit_of, Button, ChevronDirection, DragValue, HintStrip,
    Label, Popup, SelectableValue, Tooltip,
};

use super::asset_browser_crusty::{carries_prefab, DragAsset};
use super::hints::leave_hints;
use super::icons::{own_colors, paint_icon};
use super::play_changes_crusty::{keep_button, ChangesAnswer, DISCARD};
use super::play_edits::AfterPlay;
use super::play_mode::PlayView;
use super::sculpt_mode::{brush, BrushInput, BrushSummary, Ground, SculptMode};
use super::viewport::{
    CameraControlMode, EditorCamera, GizmoHandler, GizmoInteractionResult, GizmoOrientation,
    Shading, ToolMode, ViewportSettings, GRID_SNAP_RANGE, GRID_SNAP_VALUES, ROTATION_SNAP_RANGE,
    ROTATION_SNAP_VALUES, SCALE_SNAP_RANGE, SCALE_SNAP_VALUES,
};
use super::viewport_compass_crusty::{self as viewport_compass, compass};
use super::widgets::{bar_button, play_color};
use super::{ObjectPick, Selection};
use crate::engine::assets::asset_source::with_slashes;
use crate::engine::ecs::components::Transform;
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
const SPLIT_ICON_W: f32 = 24.0;
/// The least for the value of a split button and the arrow after it.
const SPLIT_DROPDOWN_W: f32 = 36.0;
const SPLIT_BUTTON_W: f32 = SPLIT_ICON_W + SPLIT_DROPDOWN_W;
/// Around the value of a split button: before it, and to and with the arrow.
const SPLIT_VALUE_PAD: [f32; 2] = [6.0, 16.0];
/// The size of the value in a split button: as the labels of the other tools.
const VALUE_FONT: f32 = 12.0;
/// The picture is this wide before the camera's speed says what it is.
const SPEED_WORD_FROM: f32 = 900.0;
const SNAP_MENU_W: f32 = 148.0;
const CUSTOM_STEP_W: f32 = 76.0;
const BUTTON_GAP: f32 = 2.0;
const SEPARATOR_W: f32 = 11.0;
const BUTTON_W: f32 = 26.0;
const BUTTON_H: f32 = 24.0;
/// That of the box that somebody drags around objects.
const BOX_ALPHA: f32 = 0.06;
const ICON_PX: f32 = 16.0; // uniform icon size, centered with padding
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
    /// The chord of Focus Selection.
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
    /// Where the pointer is while an object is being picked, as
    /// [`PictureClick::at`].
    pub picks_at: Option<glam::Vec2>,
    /// A prefab, by its path, was dropped on the picture, at a place as [`PictureClick::at`].
    pub dropped: Option<(String, glam::Vec2)>,
    /// Bring what is selected into view, as Focus Selection does.
    pub frame_selection: bool,
    /// What is to become of what was changed while the game ran.
    pub changes: Option<ChangesAnswer>,
}

/// A click on the picture itself, not on a tool or a handle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PictureClick {
    /// Where, from (0, 0) at the top left of the picture to (1, 1).
    pub at: glam::Vec2,
    /// Ctrl is down: add to the selection, or take out of it.
    pub toggle: bool,
}

/// A box on the picture, its corners as [`PictureClick::at`].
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
    snap: Option<Rect>,
    view: Option<Rect>,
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
}

/// How wide the groups are whose width comes from their text.
#[derive(Clone, Copy)]
struct Widths {
    /// The three kinds of snapping, each with its value.
    snaps: [f32; 3],
    view: f32,
    speed: f32,
}

impl Overlay {
    fn new(image: Rect, strip_hidden: bool, widths: Widths, turns: bool, can_sculpt: bool) -> Self {
        let padded = |w: f32| w + 2.0 * GROUP_PAD;
        let sculpt_w = match can_sculpt {
            true => SEPARATOR_W + BUTTON_W,
            false => 0.0,
        };
        let tools_w = padded(5.0 * BUTTON_W + 4.0 * BUTTON_GAP + SEPARATOR_W + sculpt_w);
        let snap_w = padded(widths.snaps.iter().sum::<f32>() + 2.0 * BUTTON_GAP);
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
        let mut fits = |w: f32| {
            let yes = room >= w + GROUP_GAP;
            if yes {
                room -= w + GROUP_GAP;
            }
            yes
        };
        let view_fits = fits(view_w);
        let snap_fits = fits(snap_w);
        let speed_fits = fits(speed_w);

        let top = image.min.y + MARGIN;
        let group = |x: f32, w: f32| Rect::from_min_size(Pos2::new(x, top), Vec2::new(w, GROUP_H));
        let tools = group(left, tools_w);
        let mut x = tools.max.x + GROUP_GAP;
        let snap = snap_fits.then(|| group(x, snap_w));
        if let Some(snap) = snap {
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
            snap,
            view,
            speed,
            full_size,
            compass,
            show_tabs,
            arrow: None,
            changes: None,
        }
    }

    /// Where a chip `width` wide goes: in the row of the tools, between those at the left and
    /// those at the right, in the middle of the picture if it is free there. Without the room
    /// under that row, in the middle. `None` in a picture too small.
    fn chip(&self, image: Rect, width: f32) -> Option<Rect> {
        let left = [Some(self.tools), self.snap, self.view]
            .into_iter()
            .flatten();
        let right = [self.speed, Some(self.full_size)].into_iter().flatten();
        let from = left.map(|group| group.max.x).fold(image.min.x, f32::max) + GROUP_GAP;
        let to = right.map(|group| group.min.x).fold(image.max.x, f32::min) - GROUP_GAP;
        let middle = image.center().x - width * 0.5;
        let at = match to - from >= width {
            true => Pos2::new(middle.clamp(from, to - width).round(), self.tools.min.y),
            false => Pos2::new(middle.round(), self.tools.max.y + GROUP_GAP),
        };
        let rect = Rect::from_min_size(at, Vec2::new(width, GROUP_H));
        let fits = rect.min.x >= image.min.x + MARGIN && rect.max.y <= image.max.y - MARGIN;
        fits.then_some(rect)
    }

    /// Whether the pointer at `at` is on one of them, and not on the picture.
    fn covers(&self, at: Pos2, camera: &EditorCamera) -> bool {
        let arrow = self.arrow.map(|(rect, _)| rect);
        let groups = [
            self.snap,
            self.view,
            self.speed,
            self.show_tabs,
            arrow,
            self.changes,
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
    let view_button = view_button(ctx.icons, ctx.settings.shading);
    let speed = speed_text(ctx.settings.camera_speed, image_rect.width());
    let widths = Widths {
        snaps: snap_tools_of(ctx.settings).map(|(tool, _, step)| tool.width_for(ui, *step)),
        view: view_button.desired_size(ui).x,
        speed: split_width(ui, SPLIT_ICON_W, &speed, SPLIT_BUTTON_W),
    };
    // In play mode the camera is the game's, and there is nothing to turn.
    let turns = ctx.play.camera_is_the_editors();
    let can_sculpt = ctx.ground.is_some();
    let sculpts = ctx.ground.as_ref().is_some_and(|it| it.mode.is_on());
    let mut overlay = Overlay::new(image_rect, ctx.strip_hidden, widths, turns, can_sculpt);
    // What is selected is out of view: an arrow at the edge leads to it.
    if ctx.play.mode == PlayMode::Edit && turns && !ctx.selection.world_selected() {
        let selected = ctx.selection.topmost(ctx.scene.world());
        let middle = super::viewport::middle_of(ctx.scene.world(), &selected);
        let away = middle.and_then(|at| out_of_view(ctx.camera, at));
        overlay.arrow = away.and_then(|away| Some((arrow_rect(image_rect, away)?, away)));
    }
    let changes = ctx.changes.filter(|_| ctx.play.mode == PlayMode::Edit);
    if let Some(changes) = changes {
        let width = changes_width(ui, changes);
        overlay.changes = overlay.chip(image_rect, width);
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
    let typing = ui.ctx().text_was_focused();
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
            let at = at - image_rect.min;
            action.click = Some(PictureClick {
                at: glam::Vec2::new(at.x / w, at.y / h),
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
            let on_picture = |at: Pos2| {
                let at = at - image_rect.min;
                glam::Vec2::new(at.x / w, at.y / h)
            };
            action.boxed = Some(PictureBox {
                area: [on_picture(area.min), on_picture(area.max)],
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
        action.dropped = dropped.zip(pointer).map(|(asset, at)| {
            let at = at - image_rect.min;
            let at = glam::Vec2::new(at.x / w, at.y / h);
            (with_slashes(&asset.path), at)
        });
    }

    if let Some(pick) = ctx.picks.filter(|_| hovered && !camera_dragging) {
        ui.ctx_mut().set_cursor_icon(CursorIcon::Crosshair);
        if let Some(name) = &pick.under_pointer {
            Tooltip::new(name.as_str()).show_now(ui);
        }
        let at = pointer.map(|at| at - image_rect.min);
        action.picks_at = at.map(|at| glam::Vec2::new(at.x / w, at.y / h));
    }

    // ── stat fps overlay (Unreal style)
    if ctx.show_stat_fps {
        let padding = 8.0;
        let line_height = 18.0;
        let extra_lines = if ctx.streaming.is_some() { 2.0 } else { 0.0 }
            + if ctx.net_status.is_some() { 1.0 } else { 0.0 };
        let wide = ctx.streaming.is_some() || ctx.net_status.is_some();
        let pos = Pos2::new(image_rect.min.x + padding, overlay.tools.max.y + padding);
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
        let key = ctx.focus_key.map(|key| format!(" ({key})"));
        let tooltip = format!("Frame selection{}", key.unwrap_or_default());
        action.frame_selection = selection_arrow(ui, rect, away, &tooltip);
    }

    play_frame(ui, image_rect, &overlay, ctx.play);
    if let Some((changes, rect)) = changes.zip(overlay.changes) {
        action.changes = changes_chip(ui, rect, changes);
    }
    // With the pointer over the picture, Tab starts at its tools.
    if *ctx.viewport_hovered {
        ui.ctx_mut().memory.tab_starts_here();
    }
    ui.tab_group("viewport tools", |ui| {
        draw_overlay(ui, image_rect, &overlay, (view_button, &speed), ctx, action)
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
        false => (1.0, style.palette.stroke_strong),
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

/// While the game runs: a line around the picture in the colour of the state,
/// and a chip that names the state and the keys that leave it. The colour
/// alone would not say it.
fn play_frame(ui: &mut Ui, image: Rect, overlay: &Overlay, play: PlayView) {
    if play.mode == PlayMode::Edit {
        return;
    }
    let color = play_color(play.mode);
    let inside = image.shrink(PLAY_FRAME * 0.5);
    match play.mode {
        // Yellow is also what is selected in the picture: broken, the line is
        // not taken for that, and says "paused" without its colour.
        PlayMode::Paused => dashed_frame(ui, image, color),
        _ => ui.painter().rect_stroke(inside, 0.0, PLAY_FRAME, color),
    }

    play_chip(play, color).show(ui, image, overlay);
}

/// What goes on in the picture, in one box of the look of the tools: the state in words with a
/// dot in its colour, and the keys that change it.
struct Chip<'a> {
    /// Its path in the UI tree.
    name: &'a str,
    dot: Option<Color>,
    state: Slot<'a>,
    settings: &'a str,
    /// The keys, and what each of them does now.
    keys: Vec<(&'a str, Slot<'a>)>,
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
const CHIP_DOT: f32 = 6.0;
/// Between the state, the settings and each of the keys.
const CHIP_PART: f32 = 14.0;

impl Chip<'_> {
    /// Under or beside the tools, wherever it is not in their way.
    fn show(mut self, ui: &mut Ui, image: Rect, overlay: &Overlay) {
        let mut place = overlay.chip(image, self.width(ui));
        // The Inspector has the settings too.
        if place.is_none() && !self.settings.is_empty() {
            self.settings = "";
            place = overlay.chip(image, self.width(ui));
        }
        if let Some(rect) = place {
            self.show_at(ui, rect);
        }
    }

    fn width(&self, ui: &mut Ui) -> f32 {
        let font = ui.style().fonts.body;
        let dot = self.dot.map_or(0.0, |_| CHIP_DOT + CHIP_GAP);
        let mut width = CHIP_PAD + dot + self.state.width(ui, FontFamily::Medium);
        if !self.settings.is_empty() {
            width += CHIP_PART + ui.painter().measure_text(self.settings, font, None).x;
        }
        for (key, does) in &self.keys {
            width += CHIP_PART + does.width(ui, FontFamily::Ui) + cap_width(ui, key);
        }
        (width + CHIP_PAD).ceil()
    }

    fn show_at(&self, ui: &mut Ui, rect: Rect) {
        let style = ui.style();
        let id = ui.alloc_id(("vp_chip", self.name));
        ui.name_next(self.name);
        let kind = crusty_gui::ui_tree::WidgetKind::Label;
        ui.record(id, kind, self.state.now, rect);
        group(ui, rect);
        let mid = rect.center().y;
        let mut x = rect.min.x + CHIP_PAD;
        if let Some(color) = self.dot {
            let radius = CHIP_DOT * 0.5;
            let at = Pos2::new(x + radius, mid);
            ui.painter().circle_filled(at, radius, color);
            x += CHIP_DOT + CHIP_GAP;
        }
        let font = style.fonts.body;
        let y = mid - font * 1.25 * 0.5;
        let medium = FontFamily::Medium;
        let color = style.palette.text;
        let at = Pos2::new(x, y);
        ui.painter()
            .text_family(at, self.state.now, font, color, None, medium);
        x += self.state.width(ui, medium) + CHIP_PART;
        if !self.settings.is_empty() {
            let at = Pos2::new(x, y);
            let used = ui.painter().text(at, self.settings, font, color, None);
            x += used.x + CHIP_PART;
        }
        for (key, does) in &self.keys {
            let from = Pos2::new(x, rect.min.y);
            HintStrip::new(&[(key, does.now)]).show_in(ui, Rect::from_min_max(from, rect.max));
            x += cap_width(ui, key) + does.width(ui, FontFamily::Ui) + CHIP_PART;
        }
    }
}

/// The state while the game runs. It is as wide in all states, and each key has one place.
fn play_chip(play: PlayView, color: Color) -> Chip<'static> {
    let pause = match play.mode {
        PlayMode::Paused => "Resume",
        _ => "Pause",
    };
    let (state, eject) = match (play.ejected, play.mode) {
        (true, PlayMode::Paused) => ("Paused \u{b7} Ejected", "Return"),
        (true, _) => ("Ejected", "Return"),
        (false, PlayMode::Paused) => ("Paused", "Eject"),
        (false, _) => ("Playing", "Eject"),
    };
    let slot = |now, others| Slot { now, others };
    Chip {
        name: "play state",
        dot: Some(color),
        state: slot(
            state,
            &["Playing", "Paused", "Ejected", "Paused \u{b7} Ejected"],
        ),
        settings: "",
        keys: vec![
            ("F5", slot("Stop", &[])),
            ("F6", slot(pause, &["Pause", "Resume"])),
            ("F8", slot(eject, &["Eject", "Return"])),
        ],
    }
}

/// What the chip says about the values that were changed while the game ran, and its buttons.
fn changes_parts(after: &AfterPlay) -> (String, Vec<(Button, ChangesAnswer)>) {
    let values = match after.changes.len() {
        1 => "1 value".to_string(),
        count => format!("{count} values"),
    };
    if after.is_discarded() {
        let undo = Button::new("Undo").tooltip("Brings back what you discarded");
        let text = format!("{values} discarded");
        return (text, vec![(undo, ChangesAnswer::BringBack)]);
    }
    let show = Button::new("Show").tooltip("Show what was changed");
    let discard = Button::new("Discard").tooltip(format!("{DISCARD} (Esc)"));
    let buttons = vec![
        (keep_button(&after.changes), ChangesAnswer::Keep),
        (show, ChangesAnswer::Show),
        (discard.danger_outline(), ChangesAnswer::Discard),
    ];
    (format!("{values} changed while playing"), buttons)
}

fn changes_width(ui: &mut Ui, after: &AfterPlay) -> f32 {
    let font = ui.style().fonts.body;
    let (text, buttons) = changes_parts(after);
    let mut painter = ui.painter();
    let text = painter.measure_text_family(&text, font, None, FontFamily::Medium);
    let buttons = buttons
        .iter()
        .map(|(it, _)| it.desired_size(ui).x + CHIP_GAP);
    (CHIP_PAD + text.x + CHIP_PART - CHIP_GAP + buttons.sum::<f32>() + GROUP_PAD).ceil()
}

/// After Stop, where the state of the game was: the way to keep what was changed.
fn changes_chip(ui: &mut Ui, rect: Rect, after: &AfterPlay) -> Option<ChangesAnswer> {
    let style = ui.style();
    let (text, buttons) = changes_parts(after);
    let id = ui.alloc_id("vp_changes");
    ui.name_next(match after.is_discarded() {
        true => "discarded changes",
        false => "play changes",
    });
    ui.record(id, crusty_gui::ui_tree::WidgetKind::Label, &text, rect);
    group(ui, rect);
    let font = style.fonts.body;
    let at = Pos2::new(rect.min.x + CHIP_PAD, rect.center().y - font * 1.25 * 0.5);
    let (color, medium) = (style.palette.text, FontFamily::Medium);
    let used = ui
        .painter()
        .text_family(at, &text, font, color, None, medium);
    let mut x = at.x + used.x + CHIP_PART;
    let mut answer = None;
    for (button, does) in buttons {
        let size = Vec2::new(button.desired_size(ui).x, BUTTON_H);
        let at = Rect::from_min_size(Pos2::new(x, rect.min.y + GROUP_PAD), size);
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

/// The brush, while the Landscape mode is on.
fn brush_chip(ui: &mut Ui, image: Rect, overlay: &Overlay, brush: &BrushSummary) {
    let slot = |now| Slot { now, others: &[] };
    let chip = Chip {
        name: "brush",
        dot: None,
        state: slot(&brush.what),
        settings: &brush.settings,
        keys: Vec::new(),
    };
    chip.show(ui, image, overlay);
}

/// What the mouse and the keys do with the brush.
fn brush_hints(ui: &mut Ui, image: Rect, brush: &BrushSummary) {
    let esc = match brush.has_stroke {
        true => "Cancel the stroke",
        false => "Exit",
    };
    let shift = brush.with_shift.map(|does| ("Shift", does));
    let hints: Vec<_> = [("", "Drag to use the brush")]
        .into_iter()
        .chain(shift)
        .chain([("Esc", esc)])
        .collect();
    leave_hints(ui, image, &hints);
}

/// How to move in the scene. `focus` is the key of Focus Selection.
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
    (view_button, speed): (Button, &str),
    ctx: ViewportPanelCtx,
    action: &mut ViewportAction,
) {
    let (settings, icons) = (ctx.settings, ctx.icons);
    // The game has the mouse and the keys: the tools are not for it.
    let off = (!ctx.play.camera_is_the_editors()).then_some(TOOLS_OFF);
    let shift = ui.ctx().input.modifiers.contains(Modifiers::SHIFT);
    let mut ground = ctx.ground;
    let sculpt = ground.as_mut().map(|it| &mut *it.mode);
    transform_tools(ui, overlay.tools, settings, icons, off, sculpt);
    if let Some(rect) = overlay.snap {
        snap_tools(ui, rect, settings, icons, off);
    }
    if let Some(rect) = overlay.view {
        view_menu(ui, rect, view_button, settings, ctx.can_show_wireframe);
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
            if overlay.changes.is_none() {
                brush_chip(ui, image, overlay, &brush);
            }
            brush_hints(ui, image, &brush);
        }
        // The keys of the game are its own, and the chip has those that leave it.
        None if off.is_none() => camera_hints(ui, image, ctx.focus_key),
        None => {}
    }
    let mode = ctx.camera.current_mode();
    camera_mode_chip(ui, overlay.full_size, mode, settings.camera_speed);

    let key = ctx.full_size_key.map(|key| format!(" ({key})"));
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
    settings: &mut ViewportSettings,
    icons: &HashMap<String, TextureId>,
    off: Option<&str>,
    mut sculpt: Option<&mut SculptMode>,
) {
    let Pos2 { mut x, y } = group(ui, rect);
    let sculpts = sculpt.as_ref().is_some_and(|it| it.is_on());
    let tools = [
        (ToolMode::Select, "select", "select", "Q", "Select (Q)"),
        (ToolMode::Translate, "translate", "move", "W", "Move (W)"),
        (ToolMode::Rotate, "rotate", "rotation", "E", "Rotate (E)"),
        (ToolMode::Scale, "scale", "scale", "R", "Scale (R)"),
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
            Some(own_colors(false)),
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

    // World/local orientation toggle
    let is_world = settings.gizmo_orientation == GizmoOrientation::World;
    let (stem, fallback, tooltip) = if is_world {
        (
            "space-world",
            "G",
            "Space: World\nThe handles follow the world's axes. Click for Local.",
        )
    } else {
        (
            "space-local",
            "L",
            "Space: Local\nThe handles follow the object's own axes. Click for World.",
        )
    };
    let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(BUTTON_W, BUTTON_H));
    // One name for both states of the toggle.
    let icon = icons.get(stem).copied();
    if pill_button(ui, r, icon, fallback, false, None, "space", tooltip, off) {
        settings.gizmo_orientation = if is_world {
            GizmoOrientation::Local
        } else {
            GizmoOrientation::World
        };
    }

    if let Some(sculpt) = sculpt {
        x = separator(ui, rect, r.max.x);
        let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(BUTTON_W, BUTTON_H));
        let icon = icons.get("terrain").copied();
        let tooltip = "Sculpt or Paint Ground\nRaise, lower and flatten the ground, or paint it \
                       with materials. Esc takes a stroke back, then ends the brush.";
        let colors = Some(own_colors(false));
        if pill_button(
            ui, r, icon, "\u{25b2}", sculpts, colors, "sculpt", tooltip, off,
        ) {
            sculpt.toggle();
        }
    }
}

/// The three kinds of snapping, each with what switches it and its step.
fn snap_tools_of(settings: &mut ViewportSettings) -> [(SnapTool, &mut bool, &mut f32); 3] {
    let grid = SnapTool {
        id: Id::new(("vp_snap", "grid snap")),
        name: "grid snap",
        tooltip: "Grid snapping",
        icon: "snap-grid",
        fallback: "▦",
        unit: "m",
        steps: GRID_SNAP_VALUES,
        range: GRID_SNAP_RANGE,
        speed: 0.01,
        switch_w: SPLIT_ICON_W,
        width: SPLIT_BUTTON_W,
    };
    let rotation = SnapTool {
        id: Id::new(("vp_snap", "rotation snap")),
        name: "rotation snap",
        tooltip: "Rotation snapping",
        icon: "snap-angle",
        fallback: "∠",
        unit: "\u{b0}",
        steps: ROTATION_SNAP_VALUES,
        range: ROTATION_SNAP_RANGE,
        speed: 0.5,
        switch_w: SPLIT_ICON_W,
        width: SPLIT_BUTTON_W,
    };
    let scale = SnapTool {
        id: Id::new(("vp_snap", "scale snap")),
        name: "scale snap",
        tooltip: "Scale snapping",
        icon: "snap-scale",
        fallback: "⊞",
        unit: "\u{d7}",
        steps: SCALE_SNAP_VALUES,
        range: SCALE_SNAP_RANGE,
        speed: 0.01,
        switch_w: SPLIT_ICON_W,
        width: SPLIT_BUTTON_W,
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
        let width = tool.width_for(ui, *step);
        tool.show(ui, at, width, icons, on, step, off);
        at.x += width + BUTTON_GAP;
    }
}

/// Its tooltip says how the scene is drawn now: the menu has more than the
/// shading, so the button is not called by that.
fn view_button(icons: &HashMap<String, TextureId>, shading: Shading) -> Button {
    let shading = match shading {
        Shading::Lit => "Lit",
        Shading::Wireframe => "Wireframe",
    };
    bar_button(icons.get("visible"), "View")
        .icon_tint(own_colors(false))
        .caret()
        .ghost()
        .tooltip(format!(
            "View: {shading}. The shading, and what is drawn over the scene"
        ))
}

/// The View button and its menu: how the scene is drawn, and what is drawn
/// with it.
fn view_menu(
    ui: &mut Ui,
    rect: Rect,
    button: Button,
    settings: &mut ViewportSettings,
    can_show_wireframe: bool,
) {
    let at = group(ui, rect);
    let size = Vec2::new(rect.width() - 2.0 * GROUP_PAD, BUTTON_H);
    let id = Id::new("vp_view_menu");
    ui.name_next("view menu");
    let button = button.at(Rect::from_min_size(at, size)).show(ui);
    let opens = Opens::by(ui, button.clicked);
    popup(ui, id, &button, 150.0, opens, |ui, _| {
        ui.named("view menu", |ui| {
            ui.menu_group_header("Shading");
            ui.menu_radio("Lit", &mut settings.shading, Shading::Lit);
            if can_show_wireframe {
                ui.menu_radio("Wireframe", &mut settings.shading, Shading::Wireframe);
            }
            ui.menu_group_header("Show");
            ui.menu_check("Grid", Some("G"), &mut settings.grid_visible);
            ui.menu_check("Gizmos", Some("Shift+G"), &mut settings.gizmos_visible);
            ui.menu_check("Collision", Some("Alt+C"), &mut settings.collision_visible);
        });
    });
}

/// What a drag does to the camera now, under the right end of the tools.
fn camera_mode_chip(ui: &mut Ui, above: Rect, mode: CameraControlMode, speed: f32) {
    // Small typed marks: the assets map's bright tone, same slots the modes
    // always used (cameras / vfx / materials).
    let (state, color) = match mode {
        CameraControlMode::Fly => {
            let status = super::theme::Palette::invariant_status();
            (format!("Fly {}", speed_text(speed, 0.0)), status.success)
        }
        CameraControlMode::Orbit => ("Orbit".into(), super::theme::asset_color("cameras")),
        CameraControlMode::Pan => ("Pan".into(), super::theme::asset_color("vfx")),
        CameraControlMode::LookDrag => ("Look".into(), super::theme::asset_color("materials")),
        CameraControlMode::None => return,
    };
    let chip = Chip {
        name: "camera mode",
        dot: Some(color),
        state: Slot {
            now: &state,
            others: &[],
        },
        settings: "",
        keys: Vec::new(),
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

/// Toolbar icon button (26×24, 3px radius), flat on the panel at rest. On, it
/// has the selection surface and an accent icon, or the line under an icon that
/// keeps its own colours. `name` is its path in the UI tree.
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
    if selected && tint.is_some() {
        ui.painter().selected_segment(rect, rounding, &style);
    } else if selected {
        ui.painter()
            .rect_filled(rect, rounding, style.palette.selection_fill);
    } else if hovered {
        ui.painter()
            .rect_filled(rect, rounding, style.palette.hover);
    }

    let tint = tint.unwrap_or(if selected {
        style.palette.accent_active
    } else if hovered {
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

/// The line around the tool that has the keyboard.
fn focus_ring(ui: &mut Ui, rect: Rect, rounding: Rounding) {
    let style = ui.style();
    ui.painter().focus_ring(rect, rounding, &style);
}

/// The name of a tool under it, for the pointer and for the keyboard.
fn tool_tooltip(ui: &mut Ui, rect: Rect, text: &str, focused: bool) {
    let tooltip = Tooltip::new(text);
    if ui.contains_pointer(rect) {
        tooltip.under(rect).show_for(ui, rect);
    } else if focused {
        tooltip.show_focused(ui, rect);
    }
}

/// How a button was asked to open its list.
#[derive(Clone, Copy, PartialEq)]
enum Opens {
    No,
    ByPointer,
    /// The list takes the keyboard then.
    ByKey,
}

impl Opens {
    /// For a button that says only that it was pressed.
    fn by(ui: &Ui, clicked: bool) -> Self {
        match (clicked, ui.ctx().input.pointer_released) {
            (false, _) => Self::No,
            (true, true) => Self::ByPointer,
            (true, false) => Self::ByKey,
        }
    }
}

fn paint_icon_centered(
    ui: &mut Ui,
    rect: Rect,
    icon: Option<TextureId>,
    fallback: &str,
    tint: Color,
) {
    if let Some(texture) = icon {
        paint_icon(ui, texture, rect.center(), ICON_PX, tint);
    } else {
        let font = 12.0;
        let size = ui.painter().measure_text(fallback, font, None);
        let c = rect.center();
        ui.painter().text(
            Pos2::new(c.x - size.x * 0.5, c.y - font * 1.25 * 0.5),
            fallback,
            font,
            tint,
            None,
        );
    }
}

/// One kind of snapping: a button that switches it, and the menu of its steps. Every
/// editor that snaps has this one.
pub(super) struct SnapTool {
    pub id: Id,
    /// Its path in the UI tree.
    pub name: &'static str,
    pub tooltip: &'static str,
    pub icon: &'static str,
    /// The word on the switch of one without an icon.
    pub fallback: &'static str,
    pub unit: &'static str,
    pub steps: &'static [f32],
    pub range: RangeInclusive<f32>,
    /// Of a drag over the custom step.
    pub speed: f64,
    /// How wide the switch is.
    pub switch_w: f32,
    /// The least: it is as wide as its value needs.
    pub width: f32,
}

impl SnapTool {
    /// How wide it is: as its longest step needs, whatever `step` is now, so that choosing
    /// another moves nothing beside it. Only a longer one that somebody typed makes it wider.
    pub fn width_for(&self, ui: &mut Ui, step: f32) -> f32 {
        let steps = self.steps.iter().copied().chain([step]);
        let widths = steps.map(|step| split_width(ui, self.switch_w, &self.text(step), self.width));
        widths.fold(self.width, f32::max)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &self,
        ui: &mut Ui,
        at: Pos2,
        width: f32,
        icons: &HashMap<String, TextureId>,
        on: &mut bool,
        step: &mut f32,
        off: Option<&str>,
    ) {
        let id = self.id;
        // The state in words too: the colour alone must not say it.
        let (state, click) = match *on {
            true => ("on", "Click to switch it off."),
            false => ("off", "Click to switch it on."),
        };
        let tooltip = format!(
            "{}: {state}\n{click} Hold Ctrl to turn it round.",
            self.tooltip
        );
        let hint = match *on {
            true => "Snapping is on. Choose another step here.",
            false => "Snapping is off. Click the icon to switch it on, or choose a step here.",
        };
        let steps = format!("{} step: {}\n{hint}", self.tooltip, self.text(*step));
        let split = split_button_chrome(
            ui,
            Rect::from_min_size(at, Vec2::new(width, BUTTON_H)),
            icons.get(self.icon).copied(),
            self.fallback,
            Some((*on, self.switch_w)),
            &self.text(*step),
            self.name,
            [&tooltip, &steps],
            id,
            off,
        );
        if split.switched {
            *on = !*on;
        }
        let before = *step;
        // A list that a key opened has the keyboard on the step that is chosen.
        popup(
            ui,
            id,
            &split.list,
            SNAP_MENU_W,
            split.opens,
            |ui, starts| {
                ui.named(self.name, |ui| {
                    for &offered in self.steps {
                        let is_current = *step == offered;
                        let row = SelectableValue::new(step, offered, self.text(offered)).show(ui);
                        if starts && is_current {
                            ui.ctx_mut().memory.focused_widget = Some(row.id);
                        }
                    }
                    ui.separator();
                    let height = ui.style().metrics.control_height;
                    if !self.steps.contains(step) {
                        let size = Vec2::new(ui.available().width(), height);
                        let row = Rect::from_min_size(ui.cursor(), size);
                        let style = ui.style();
                        let rounding = style.rounding.small;
                        ui.painter().selected_row(row, rounding, &style);
                    }
                    // A row, so that the word is level with the number in its field.
                    ui.row(height, |ui| {
                        // Under the numbers above it.
                        ui.add_space(8.0);
                        Label::new("Custom").show(ui);
                        ui.name_next("custom");
                        DragValue::new(step)
                            .range(self.range.clone())
                            .speed(self.speed)
                            .min_decimals(0)
                            .decimals(5)
                            .unit(self.unit)
                            .width(CUSTOM_STEP_W)
                            .show(ui);
                    });
                });
            },
        );
        // Somebody who chooses a step wants it used.
        if *step != before {
            *on = true;
        }
    }

    /// The step with its unit, short enough for the button. The field in the menu has all
    /// digits.
    fn text(&self, step: f32) -> String {
        with_unit_of(&format_number(step, 0, 2), self.unit)
    }
}

/// What happened to a split button, and where its list hangs.
struct Split {
    /// Its switch was pressed.
    switched: bool,
    opens: Opens,
    /// The part that opens the list, which gets the keyboard back from it.
    list: Response,
}

/// How wide a split button is for `value` beside a part of `switch_w`, and at least `least`.
fn split_width(ui: &mut Ui, switch_w: f32, value: &str, least: f32) -> f32 {
    let text = ui.painter().measure_text(value, VALUE_FONT, None).x;
    let [before, after] = SPLIT_VALUE_PAD;
    (switch_w + before + text.ceil() + after).max(least)
}

/// Shared chrome for split buttons: an icon that switches something and,
/// beside it, a value with the arrow of a list. Tab goes to each of the two:
/// Enter or Space presses it, and Alt+Down opens the list from either.
/// `switch` is the state and the width of one whose icon switches something, and `None` for one
/// that is only a value: its two parts are one button then. `tooltips` are
/// those of the switch and of the list. `off`: why it cannot be used now.
#[allow(clippy::too_many_arguments)]
fn split_button_chrome(
    ui: &mut Ui,
    total_rect: Rect,
    icon: Option<TextureId>,
    fallback: &str,
    switch: Option<(bool, f32)>,
    value_text: &str,
    name: &str,
    tooltips: [&str; 2],
    id: Id,
    off: Option<&str>,
) -> Split {
    let on = switch.map(|(on, _)| on);
    let enabled = on == Some(true);
    let between = total_rect.min.x + switch.map_or(SPLIT_ICON_W, |(_, width)| width);
    let icon_rect = Rect::from_min_max(total_rect.min, Pos2::new(between, total_rect.max.y));
    let dropdown_rect = match on {
        Some(_) => Rect::from_min_max(Pos2::new(between, total_rect.min.y), total_rect.max),
        None => total_rect,
    };
    let [switch_tip, list_tip] = tooltips;

    // The toggle is `name` and holds its dropdown, `<name>/value`. The
    // tooltip is only its text: copy may be reworded, a path may not.
    ui.name_next(name);
    let usable = off.is_none();
    // One that only shows a value has no switch to stop at.
    let switch = on.map(|_| ui.interact_tab_stop(id.with("icon"), icon_rect));
    ui.record_scope(
        id.with("icon"),
        crusty_gui::ui_tree::WidgetKind::Toggle,
        switch_tip,
        icon_rect,
        |node| {
            node.checked = Some(enabled);
            node.enabled = usable;
        },
    );
    ui.name_next("value");
    let (list, list_focused) = ui.interact_tab_stop(id.with("dd"), dropdown_rect);
    if let Some(node) = ui.record(
        id.with("dd"),
        crusty_gui::ui_tree::WidgetKind::ComboBox,
        list_tip,
        dropdown_rect,
    ) {
        node.value = Some(value_text.to_string());
        node.enabled = usable;
    }
    ui.end_scope();
    let switch_focused = switch.as_ref().is_some_and(|(_, focused)| *focused);
    let switch = switch.map(|(response, _)| response);
    let switch_hovered = switch.as_ref().is_some_and(|it| it.hovered);

    let style = ui.style();
    let r = style.rounding.small.nw;
    let rounding = Rounding::same(r);
    let (left, right) = (
        Rounding {
            nw: r,
            sw: r,
            ne: 0.0,
            se: 0.0,
        },
        Rounding {
            nw: 0.0,
            sw: 0.0,
            ne: r,
            se: r,
        },
    );
    let list_rounding = if on.is_some() { right } else { rounding };
    ui.painter()
        .rect_filled(total_rect, rounding, style.palette.header);
    // On: the look of every tool that is on, the fill and the line under both
    // parts, which are as bright as text. Off: no fill, and both gray, so that a
    // step beside a switch that is off does not look like one that is used.
    if enabled && usable {
        ui.painter().selected_segment(total_rect, rounding, &style);
    }
    if on.is_some() {
        ui.painter().line_segment(
            Pos2::new(icon_rect.max.x, icon_rect.min.y + 4.0),
            Pos2::new(icon_rect.max.x, icon_rect.max.y - 4.0),
            1.0,
            style.palette.stroke,
        );
    }

    // Only what cannot be used now is as dim as something disabled: the step of a
    // snapping that is switched off can still be read, and changed.
    let palette = style.palette;
    let tint = match (usable, enabled) {
        (false, _) => palette.text_disabled,
        (true, true) => palette.text,
        (true, false) => palette.text_secondary,
    };
    paint_icon_centered(ui, icon_rect, icon, fallback, tint);
    let value_color = match on {
        Some(_) => tint,
        None if usable => palette.text,
        None => palette.text_disabled,
    };
    let text_h = ui.painter().measure_text(value_text, VALUE_FONT, None).y;
    let value_at = Pos2::new(
        between + SPLIT_VALUE_PAD[0],
        (total_rect.center().y - text_h * 0.5).round(),
    );
    ui.painter()
        .text(value_at, value_text, VALUE_FONT, value_color, None);

    // The thin arrow of a list.
    let cc = Pos2::new(total_rect.max.x - 8.0, total_rect.center().y);
    let arrow = match usable {
        true => palette.text_secondary,
        false => palette.text_disabled,
    };
    let down = ChevronDirection::Down;
    paint_chevron(ui.painter().paint_mut(), cc, 3.0, 1.2, down, arrow);

    if usable && switch_hovered {
        ui.painter()
            .rect_stroke(icon_rect, left, 1.0, style.palette.stroke_strong);
    } else if usable && list.hovered {
        ui.painter().rect_stroke(
            dropdown_rect,
            list_rounding,
            1.0,
            style.palette.stroke_strong,
        );
    }
    if switch_focused {
        focus_ring(ui, icon_rect, left);
    }
    if list_focused {
        focus_ring(ui, dropdown_rect, list_rounding);
    }
    if on.is_some() {
        tool_tooltip(ui, icon_rect, off.unwrap_or(switch_tip), switch_focused);
    }
    tool_tooltip(ui, dropdown_rect, off.unwrap_or(list_tip), list_focused);

    // Alt+Down opens a list from its button, as in a form.
    let input = &ui.ctx().input;
    let alt_down = (switch_focused || list_focused)
        && input.modifiers.contains(Modifiers::ALT)
        && input.key_pressed(Key::ArrowDown);
    let opens = match (usable, alt_down) {
        (false, _) => Opens::No,
        (true, true) => Opens::ByKey,
        (true, false) => Opens::by(ui, list.clicked),
    };
    Split {
        switched: usable && switch.is_some_and(|it| it.clicked),
        opens,
        list,
    }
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
        icon,
        "📷",
        None,
        value_text,
        "camera speed",
        [tooltip, tooltip],
        id,
        None,
    );

    let camera_speed = &mut settings.camera_speed;
    let camera_speed_scalar = &mut settings.camera_speed_scalar;
    popup(ui, id, &split.list, 180.0, split.opens, |ui, _| {
        ui.named("camera speed", |ui| {
            let style = ui.style();
            ui.menu_group_header("Camera speed");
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
            ui.painter().rect_filled(track, 2.0, style.palette.header);
            let t = ((camera_speed.ln() - log_min) / (log_max - log_min)).clamp(0.0, 1.0);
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

            speed_row(ui, "Multiplier", |ui| {
                ui.name_next("scalar");
                DragValue::new(camera_speed_scalar)
                    .range(0.1..=10.0)
                    .speed(0.1)
                    .unit("\u{d7}")
                    .width(SPEED_FIELD_W)
                    .show(ui);
            });
        });
    });
}

const SPEED_FIELD_W: f32 = 64.0;
const SPEED_RANGE: RangeInclusive<f32> = 0.03..=8.0;
/// Presses of an arrow key from the slowest to the fastest.
const SPEED_STEPS: f32 = 24.0;

/// A label and its field in the menu of the camera's speed, the field at the
/// right edge.
fn speed_row(ui: &mut Ui, label: &str, field: impl FnOnce(&mut Ui)) {
    let height = ui.style().metrics.control_height;
    ui.row(height, |ui| {
        ui.add_space(6.0);
        let dim = ui.style().palette.text_secondary;
        let used = Label::new(label).color(dim).show(ui).rect.width();
        let room = ui.available().width() - SPEED_FIELD_W - 6.0;
        ui.add_space((room - used).max(4.0) - 6.0);
        field(ui);
    });
}

/// The speed of the camera as the button shows it: `1×`, `0.5×`, and with the
/// word where the picture is `picture_w` wide and has the room.
fn speed_text(speed: f32, picture_w: f32) -> String {
    let word = match picture_w >= SPEED_WORD_FROM {
        true => " speed",
        false => "",
    };
    format_number(speed, 0, 2) + "\u{d7}" + word
}

/// The list of the button `opener`, hanging under it: opened or closed as
/// `opens` says, then drawn if it is open. One that a key opened takes the
/// keyboard, and gives it back to its button when it closes.
/// `body` hears whether a key opened it in this frame: it may give the
/// keyboard to the widget of the value that is chosen. Else the first has it.
fn popup(
    ui: &mut Ui,
    id: Id,
    opener: &Response,
    width: f32,
    opens: Opens,
    body: impl FnOnce(&mut Ui, bool),
) {
    match opens {
        Opens::No | Opens::ByKey => {}
        Opens::ByPointer => Popup::toggle(ui, id),
    }
    let had_keys = ui.ctx().memory.focused_widget;
    if opens == Opens::ByKey {
        Popup::toggle(ui, id);
    }
    let starts = opens == Opens::ByKey && Popup::is_open(ui, id);
    Popup::new(id, opener.rect, width)
        .opener(opener.id)
        .show(ui, |ui| body(ui, starts));
    if starts && ui.ctx().memory.focused_widget == had_keys {
        ui.ctx_mut().memory.focus_scope_requested = Some(id.with("popup_area"));
    }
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
            if width < 230 + extra {
                continue;
            }
            let image = Rect::from_min_size(Pos2::ZERO, Vec2::new(width as f32, 400.0));
            let widths = Widths {
                snaps: [76.0, 60.0, 60.0],
                view: 78.0,
                speed: 60.0,
            };
            let overlay = Overlay::new(image, false, widths, true, can_sculpt);
            let groups = [
                Some(overlay.tools),
                overlay.snap,
                overlay.view,
                overlay.speed,
                Some(overlay.full_size),
            ];
            let groups: Vec<_> = groups.into_iter().flatten().collect();
            for pair in groups.windows(2) {
                assert!(pair[0].max.x + GROUP_GAP <= pair[1].min.x, "at {width}");
            }
            assert!(overlay.full_size.max.x <= image.max.x);
            assert!(width < 600 + extra || groups.len() == 5, "at {width}");
        }
    }

    #[test]
    fn the_speed_is_short_and_has_its_unit() {
        assert_eq!(speed_text(1.0, 600.0), "1\u{d7}");
        assert_eq!(speed_text(0.5, 600.0), "0.5\u{d7}");
        assert_eq!(speed_text(0.25, 600.0), "0.25\u{d7}");
        assert_eq!(speed_text(1.0, 1200.0), "1\u{d7} speed");
    }
}
