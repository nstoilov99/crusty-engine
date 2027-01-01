//! Transform gizmo integration using transform-gizmo
//!
//! The fork draws and drags in the world's own axes with Z up, so transforms go
//! in and out as they are. It takes the world for right-handed, though, and ours
//! is left-handed: the view vectors it is given have the right-hand side turned
//! round (see `view_right`). CRU-98 replaces the fork with our own gizmo.
//!
//! It only ever knows of one thing, the [`Handle`] in the middle of the selected entities, and
//! these go along with that as a group.

use crusty_gui::math::{Color, Pos2};
use glam::{DMat4, DQuat, DVec3, Mat4, Quat, Vec3};
use hecs::{Entity, World};
use transform_gizmo::{
    mint::{Quaternion, RowMatrix4, Vector3, Vector4},
    Color32, EnumSet, Gizmo, GizmoConfig, GizmoMode as TGMode, GizmoOrientation as TGOrientation,
    GizmoResult, GizmoVisuals,
};

type TGTransform = transform_gizmo::math::Transform;

use crate::engine::ecs::components::Transform;
use crate::engine::ecs::hierarchy::parent_of;

use super::super::theme::Palette;
use super::camera_controller::EditorCamera;
use super::settings::{GizmoMode, GizmoOrientation, ToolMode};

/// How long the arrows are unless somebody chose another size.
pub const GIZMO_SIZE: f32 = 90.0;
const LINE_W: f32 = 3.0;
const OUTLINE_W: f32 = 1.0;
const OUTLINE_ALPHA: f32 = 0.6;
/// The letter of an axis beside its handle, across its dark ground, and how far from the pointer
/// that of a ring is.
const LETTER: f32 = 12.0;
const LETTER_GROUND: f32 = 16.0;
const LETTER_OFF: f32 = 18.0;
/// How much of the colour of its normal the square of a plane has.
const PLANE_ALPHA: f32 = 0.35;
/// How much lighter a handle is under the pointer: it keeps its colour.
const HIGHLIGHT_MIX: f32 = 0.45;

/// Result from gizmo interaction
pub enum GizmoInteractionResult {
    /// No interaction
    None,
    /// What the drag makes of the entities.
    Transforming(Vec<(Entity, Transform)>),
}

/// What the library drags.
#[derive(Debug, Clone, Copy)]
struct Handle {
    position: DVec3,
    /// The axes that it is drawn with.
    rotation: DQuat,
}

/// An entity as it is, or was when the drag began.
#[derive(Debug, Clone, Copy)]
struct Held {
    entity: Entity,
    local: Transform,
    /// Out of the world into the space of its parent.
    into_parent: DMat4,
    above: Turned,
    position: DVec3,
    rotation: DQuat,
}

/// How the parent of an entity is turned, by the convention of
/// [`WorldPlace`](crate::engine::ecs::hierarchy::WorldPlace): what a matrix with a negative
/// scale in it cannot tell.
#[derive(Debug, Clone, Copy)]
struct Turned {
    rotation: DQuat,
    /// The signs of all scales down to it.
    mirror: DVec3,
}

struct Drag {
    /// Where in the world the library's origin is.
    origin: Vec3,
    from: Handle,
    /// Where it has gone. The entities are rounded to where they stand: far from the origin
    /// that would swallow every small step.
    at: Handle,
    /// By how much it has grown, along the axes of `from`.
    scaled: DVec3,
    entities: Vec<Entity>,
    held: Vec<Held>,
}

/// Gizmo handler wrapping transform-gizmo
pub struct GizmoHandler {
    gizmo: Gizmo,
    /// Current manipulation mode
    pub mode: GizmoMode,
    /// Local or world orientation
    pub orientation: GizmoOrientation,
    /// Whether snapping is enabled
    pub snapping_enabled: bool,
    /// Translation snap increment (units)
    pub snap_translate: f32,
    /// Rotation snap increment (degrees)
    pub snap_rotate: f32,
    /// Scale snap increment
    pub snap_scale: f32,
    /// From the middle to the tip of an arrow, in points.
    pub gizmo_size: f32,
    /// Of the one in the middle.
    ink: Color,
    drag: Option<Drag>,
    /// See [`take_released`](Self::take_released).
    released: bool,
}

impl GizmoHandler {
    /// Create a new gizmo handler
    pub fn new() -> Self {
        Self {
            gizmo: Gizmo::default(),
            mode: GizmoMode::Translate,
            orientation: GizmoOrientation::World,
            snapping_enabled: false,
            snap_translate: 1.0,
            snap_rotate: 15.0,
            snap_scale: 0.1,
            gizmo_size: GIZMO_SIZE,
            ink: Color::WHITE,
            drag: None,
            released: false,
        }
    }

    /// Returns true if the gizmo is currently being dragged
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Whether there is a handle at a point of the screen, as last drawn.
    pub fn has_handle_at(&self, x: f32, y: f32) -> bool {
        self.gizmo.pick_preview((x, y))
    }

    /// Update, interact with and paint the gizmo of `entities`, none of which may be under
    /// another one. The pointer comes from
    /// crusty input and the draw data is painted via `Painter::mesh`.
    /// `hovered` = pointer is over the viewport image and not captured by
    /// a floating crusty layer — the caller decides.
    #[cfg(feature = "editor")]
    pub fn update_crusty(
        &mut self,
        ui: &mut crusty_gui::context::Ui,
        hovered: bool,
        camera: &EditorCamera,
        viewport_rect: crusty_gui::math::Rect,
        entities: &[Entity],
        world: &World,
    ) -> GizmoInteractionResult {
        use transform_gizmo::GizmoInteraction;

        // transform-gizmo's `GizmoConfig::viewport` takes an `emath::Rect`
        // (re-exported as `transform_gizmo::math::Rect`); convert once here
        // so the rest of the editor works in crusty screen-space coords.
        let viewport_rect = crusty_to_emath_rect(viewport_rect);

        let cursor = ui.ctx().input.pointer_pos.unwrap_or_default();
        let pointer_pressed = ui.ctx().input.pointer_pressed;
        let pointer_down = ui.ctx().input.pointer_down;
        self.ink = ui.style().palette.text;
        let (mut name, mut marks) = (None, Vec::new());
        let result = self.update_impl(camera, viewport_rect, entities, world, |gizmo, targets| {
            let result = gizmo.update(
                GizmoInteraction {
                    cursor_pos: (cursor.x, cursor.y),
                    hovered,
                    drag_started: pointer_pressed,
                    dragging: pointer_down,
                },
                targets,
            );
            let draw = gizmo.draw();
            let vertices = draw
                .vertices
                .iter()
                .zip(&draw.colors)
                .map(|(&[x, y], &[r, g, b, a])| {
                    // GizmoDrawData is premultiplied linear; crusty
                    // blends straight-alpha linear.
                    let c = if a > 0.0 {
                        crusty_gui::math::Color::rgba(r / a, g / a, b / a, a)
                    } else {
                        crusty_gui::math::Color::TRANSPARENT
                    };
                    (crusty_gui::math::Pos2::new(x, y), c)
                })
                .collect();
            ui.painter().mesh(vertices, draw.indices);
            (name, marks) = (gizmo.handle_name(), gizmo.axis_marks());
            result
        });
        let on_screen = |at: transform_gizmo::math::Pos2| crusty_gui::math::Pos2::new(at.x, at.y);
        let axes = name.map_or("", |name| name.axes);
        for mark in marks.iter().filter(|mark| mark.axis != axes) {
            draw_letter(ui, on_screen(mark.at), mark.axis, mark.is_end_on);
        }
        let beside = cursor + crusty_gui::math::Vec2::new(LETTER_OFF, -LETTER_OFF);
        let at = name.and_then(|name| name.at).map_or(beside, on_screen);
        let end = draw_letters(ui, at, axes);
        if let Some(amount) = self.amount(axes) {
            let picture = crusty_gui::math::Rect::from_min_max(
                on_screen(viewport_rect.min),
                on_screen(viewport_rect.max),
            );
            // A letter at the left of a handle has it at its own left: not over the handle.
            let is_left = at.x < cursor.x - LETTER_OFF;
            draw_amount(ui, picture, at, (end, is_left), &amount);
        }
        result
    }

    /// How far the drag went, along those of the axes of the handle that it goes along.
    fn amount(&self, axes: &str) -> Option<String> {
        let drag = self.drag.as_ref()?;
        let along = |by: DVec3| {
            let each = [("X", by.x), ("Y", by.y), ("Z", by.z)].into_iter();
            each.filter(|(axis, _)| axes.contains(axis)).map(|it| it.1)
        };
        // As it is printed, so that there is no "-0.00".
        let rounded = |value: f64, by: f64| (value * by).round() / by + 0.0;
        let text = match self.mode {
            ToolMode::Select => return None,
            ToolMode::Translate => {
                let by = drag.at.position - drag.from.position;
                let by = drag.from.rotation.inverse() * by;
                let each: Vec<String> = along(by)
                    .map(|it| format!("{:+.2}", rounded(it, 100.0)))
                    .collect();
                match each.is_empty() {
                    true => format!("{:.2} m", by.length()),
                    false => format!("{} m", each.join("  ")),
                }
            }
            ToolMode::Rotate => {
                let by = drag.at.rotation * drag.from.rotation.inverse();
                let unit = match axes {
                    "X" => DVec3::X,
                    "Y" => DVec3::Y,
                    "Z" => DVec3::Z,
                    // Around no axis of its own.
                    _ => drag.from.rotation.inverse() * by.xyz().normalize_or_zero(),
                };
                let angle = 2.0 * by.xyz().dot(drag.from.rotation * unit).atan2(by.w);
                let angle = angle.to_degrees();
                // Half a turn to each side.
                let angle = angle - 360.0 * (angle / 360.0).round();
                let angle = rounded(angle, 10.0);
                match axes {
                    "" => format!("Free {}\u{b0}", angle.abs()),
                    // Its letter is right before it.
                    _ => format!("{angle:+}\u{b0}"),
                }
            }
            ToolMode::Scale => {
                let by = along(drag.scaled).next().unwrap_or(drag.scaled.x);
                format!("\u{d7}{:.2}", rounded(by, 100.0))
            }
        };
        Some(text.replace('-', "\u{2212}"))
    }

    fn update_impl(
        &mut self,
        camera: &EditorCamera,
        viewport_rect: transform_gizmo::math::Rect,
        entities: &[Entity],
        world: &World,
        interact: impl FnOnce(&mut Gizmo, &[TGTransform]) -> Option<(GizmoResult, Vec<TGTransform>)>,
    ) -> GizmoInteractionResult {
        if self.drag.as_ref().is_some_and(|it| it.entities != entities) {
            self.cancel_drag();
        }
        let (handle, origin) = match &self.drag {
            Some(drag) => (drag.at, drag.origin),
            None => match self.handle_of(&hold(world, entities)) {
                // The library computes around where the camera was at the start of a drag: far
                // from the origin its view matrix would round what is close to the camera.
                Some(handle) => (handle, camera.position()),
                None => return GizmoInteractionResult::None,
            },
        };
        let moved = Mat4::from_translation(origin - camera.position());
        let view_matrix = camera.camera_from_relative() * moved;
        let view = mat4_to_row_matrix4(view_matrix);
        let proj = mat4_to_row_matrix4(camera.projection_matrix_for_gizmo());

        // The rows of the view matrix are right, up and back.
        let view_up = view_matrix.row(1).truncate();
        let view_forward = -view_matrix.row(2).truncate();
        // Points left, unlike `camera::right_of`: the library computes with the
        // cross products of a right-handed world, and this is its right.
        let view_right = view_forward.cross(view_up);

        // Configure gizmo with explicit view vector overrides for correct view-aligned elements
        let config = GizmoConfig {
            view_matrix: view,
            projection_matrix: proj,
            // Override view vectors so view-aligned elements (half circles, rotation rings) work correctly
            view_forward_override: Some(Vector3 {
                x: view_forward.x as f64,
                y: view_forward.y as f64,
                z: view_forward.z as f64,
            }),
            view_up_override: Some(Vector3 {
                x: view_up.x as f64,
                y: view_up.y as f64,
                z: view_up.z as f64,
            }),
            view_right_override: Some(Vector3 {
                x: view_right.x as f64,
                y: view_right.y as f64,
                z: view_right.z as f64,
            }),
            viewport: viewport_rect,
            modes: self.get_gizmo_modes(),
            orientation: self.get_gizmo_orientation(),
            snapping: self.snapping_enabled,
            snap_distance: self.snap_translate,
            snap_angle: self.snap_rotate.to_radians(),
            snap_scale: self.snap_scale,
            visuals: self.visuals(),
            ..Default::default()
        };

        // Update gizmo config
        self.gizmo.update_config(config);

        let given = handle.for_library(origin);
        let Some((_, moved)) = interact(&mut self.gizmo, &[given]) else {
            return GizmoInteractionResult::None;
        };
        let Some(moved) = moved.first() else {
            return GizmoInteractionResult::None;
        };
        let drag = self.drag.get_or_insert_with(|| Drag {
            origin,
            from: handle,
            at: handle,
            scaled: DVec3::ONE,
            entities: entities.to_vec(),
            held: hold(world, entities),
        });
        let vector = |Vector3 { x, y, z }: Vector3<f64>| DVec3::new(x, y, z);
        if self.mode == ToolMode::Scale {
            drag.scaled = vector(moved.scale);
        }
        let (from, at) = (drag.from, &mut drag.at);
        let held = drag.held.iter();
        let to = match self.mode {
            ToolMode::Select => return GizmoInteractionResult::None,
            ToolMode::Translate => {
                at.position = origin.as_dvec3() + vector(moved.translation);
                let by = at.position - from.position;
                held.map(|it| (it.entity, it.moved(it.position + by)))
                    .collect()
            }
            ToolMode::Rotate => {
                // A mint quaternion is (v.xyz, s = w).
                let Quaternion { v, s } = moved.rotation;
                at.rotation = DQuat::from_xyzw(v.x, v.y, v.z, s);
                let by = at.rotation * from.rotation.inverse();
                held.map(|it| (it.entity, it.turned(by, from.position)))
                    .collect()
            }
            ToolMode::Scale => {
                let by = vector(moved.scale);
                held.map(|it| (it.entity, it.scaled(by, from))).collect()
            }
        };
        GizmoInteractionResult::Transforming(to)
    }

    /// The colours of the compass and of the fields X, Y and Z, with a thin dark edge, so that
    /// a handle is seen on a bright ground too.
    fn visuals(&self) -> GizmoVisuals {
        let color = |color: Color| {
            let [r, g, b, a] = color.to_srgb_u8();
            Color32::from_rgba_unmultiplied(r, g, b, a)
        };
        let axis = Palette::invariant_axis();
        let middle = self.ink;
        GizmoVisuals {
            x_color: color(axis.x),
            y_color: color(axis.y),
            z_color: color(axis.z),
            s_color: color(middle),
            inactive_alpha: 1.0,
            highlight_alpha: 1.0,
            highlight_color: Some(color(middle)),
            highlight_mix: HIGHLIGHT_MIX,
            stroke_width: LINE_W,
            outline_color: color(Color::BLACK.with_alpha(OUTLINE_ALPHA)),
            outline_width: OUTLINE_W,
            plane_alpha: PLANE_ALPHA,
            gizmo_size: self.gizmo_size,
        }
    }

    /// In the middle of them. None if there is nothing to drag.
    fn handle_of(&self, held: &[Held]) -> Option<Handle> {
        Some(Handle {
            rotation: match self.axes() {
                GizmoOrientation::Local => held.first()?.rotation,
                GizmoOrientation::World => DQuat::IDENTITY,
            },
            position: center(held)?,
        })
    }

    /// The entities that are dragged.
    pub fn dragged(&self) -> Option<&[Entity]> {
        self.drag.as_ref().map(|drag| &drag.entities[..])
    }

    /// Ends the drag. If the button is still down, it moves nothing until it is pressed
    /// on a handle again.
    pub fn cancel_drag(&mut self) {
        if self.drag.take().is_some() {
            // It holds the handle, and would go on with the next selected entity.
            self.gizmo = Gizmo::default();
            self.released = true;
        }
    }

    /// Whether a drag ended since the last call.
    pub fn take_released(&mut self) -> bool {
        std::mem::take(&mut self.released)
    }

    /// Convert gizmo mode to library EnumSet
    fn get_gizmo_modes(&self) -> EnumSet<TGMode> {
        match self.mode {
            ToolMode::Select => {
                // No gizmo modes for selection tool
                EnumSet::empty()
            }
            ToolMode::Translate => {
                TGMode::TranslateX
                    | TGMode::TranslateY
                    | TGMode::TranslateZ
                    | TGMode::TranslateXY
                    | TGMode::TranslateXZ
                    | TGMode::TranslateYZ
                    | TGMode::TranslateView
            }
            ToolMode::Rotate => {
                TGMode::RotateX
                    | TGMode::RotateY
                    | TGMode::RotateZ
                    | TGMode::RotateView
                    | TGMode::Arcball
            }
            ToolMode::Scale => {
                TGMode::ScaleX | TGMode::ScaleY | TGMode::ScaleZ | TGMode::ScaleUniform
            }
        }
    }

    /// Check if gizmo should be shown (not in select mode)
    pub fn should_show_gizmo(&self) -> bool {
        self.mode != ToolMode::Select
    }

    /// An object only has a scale along its own axes, so as in Unreal it is always scaled along
    /// these; a group along those of the first one.
    fn axes(&self) -> GizmoOrientation {
        match self.mode {
            ToolMode::Scale => GizmoOrientation::Local,
            _ => self.orientation,
        }
    }

    /// Convert gizmo orientation to library type
    fn get_gizmo_orientation(&self) -> TGOrientation {
        match self.axes() {
            GizmoOrientation::Local => TGOrientation::Local,
            GizmoOrientation::World => TGOrientation::Global,
        }
    }
}

impl Handle {
    fn for_library(self, origin: Vec3) -> TGTransform {
        let [x, y, z] = (self.position - origin.as_dvec3()).into();
        let r = self.rotation;
        TGTransform {
            translation: Vector3 { x, y, z },
            rotation: Quaternion {
                v: Vector3 {
                    x: r.x,
                    y: r.y,
                    z: r.z,
                },
                s: r.w,
            },
            // So that what comes back is by how much.
            scale: DVec3::ONE.into(),
        }
    }
}

/// The middle of `entities` in the world, where their handles are. `None`
/// when none of them has a place.
pub fn middle_of(world: &World, entities: &[Entity]) -> Option<DVec3> {
    center(&hold(world, entities))
}

fn center(held: &[Held]) -> Option<DVec3> {
    match held {
        [] => None,
        [one] => Some(one.position),
        all => Some(all.iter().map(|it| it.position).sum::<DVec3>() / all.len() as f64),
    }
}

/// Those of `entities` that have a place, in the world. One whose parent is flat to nothing is
/// not among them: there is no place in it that would be another one in the world.
fn hold(world: &World, entities: &[Entity]) -> Vec<Held> {
    let local = |entity| world.get::<&Transform>(entity).ok().map(|it| *it);
    let held = entities.iter().filter_map(|&entity| {
        let above = std::iter::successors(parent_of(world, entity), |&it| parent_of(world, it));
        let above: Vec<Transform> = above.filter_map(local).collect();
        let from_top = || above.iter().rev();
        let parent = from_top().fold(DMat4::IDENTITY, |parent, it| parent * matrix_of(it));
        let above = from_top().fold(Turned::NOT, |parent, it| parent.below(it));
        let into_parent = parent.inverse();
        let local = local(entity)?;
        into_parent.is_finite().then(|| Held {
            entity,
            local,
            into_parent,
            above,
            position: parent.transform_point3(local.position.as_dvec3()),
            rotation: above.to_world(local.rotation),
        })
    });
    held.collect()
}

/// [`Transform::local_matrix`] in `f64`: there, too, a rotation that is not of unit length
/// scales.
fn matrix_of(it: &Transform) -> DMat4 {
    let rotation = it.rotation.as_dquat();
    DMat4::from_scale_rotation_translation(
        it.scale.as_dvec3() * rotation.length_squared(),
        rotation.normalize(),
        it.position.as_dvec3(),
    )
}

impl Turned {
    const NOT: Self = Self {
        rotation: DQuat::IDENTITY,
        mirror: DVec3::ONE,
    };

    fn below(self, own: &Transform) -> Self {
        let sign = |scale: f64| if scale < 0.0 { -1.0 } else { 1.0 };
        Self {
            rotation: self.to_world(own.rotation),
            mirror: self.mirror * own.scale.as_dvec3().map(sign),
        }
    }

    fn to_world(self, local: Quat) -> DQuat {
        (self.rotation * self.mirrored(local.as_dquat())).normalize()
    }

    fn to_local(self, world: DQuat) -> Quat {
        let local = self.mirrored(self.rotation.inverse() * world);
        local.normalize().as_quat()
    }

    /// A turn as it looks in the mirror. Twice is the same turn again.
    fn mirrored(self, turn: DQuat) -> DQuat {
        let axis = turn.xyz() * self.mirror * self.mirror.element_product();
        DQuat::from_xyzw(axis.x, axis.y, axis.z, turn.w)
    }
}

/// Less than this is no step but what computing it back and forth leaves: a click on a handle
/// is to change nothing.
const NO_STEP: f64 = 1e-7;

impl Held {
    /// To this place in the world.
    fn moved(&self, to: DVec3) -> Transform {
        // Only what goes somewhere is rounded.
        let position = match to.distance(self.position) < NO_STEP {
            true => self.local.position,
            false => self.into_parent.transform_point3(to).as_vec3(),
        };
        Transform {
            position,
            ..self.local
        }
    }

    fn turned(&self, by: DQuat, around: DVec3) -> Transform {
        if by.xyz().length() < NO_STEP {
            return self.local;
        }
        Transform {
            rotation: self.above.to_local(by * self.rotation),
            ..self.moved(around + by * (self.position - around))
        }
    }

    /// `by`: along the axes of `from`. The entity can only be scaled along its own: each grows
    /// as much as a line along it does.
    fn scaled(&self, by: DVec3, from: Handle) -> Transform {
        if (by - DVec3::ONE).length() < NO_STEP {
            return self.local;
        }
        let stretch = |it: DVec3| from.rotation * (by * (from.rotation.inverse() * it));
        let factor = |axis: DVec3| {
            let axis = self.rotation * axis;
            let long = stretch(axis);
            long.length().copysign(long.dot(axis))
        };
        let factors = DVec3::new(factor(DVec3::X), factor(DVec3::Y), factor(DVec3::Z));
        Transform {
            scale: (self.local.scale.as_dvec3() * factors).as_vec3(),
            ..self.moved(from.position + stretch(self.position - from.position))
        }
    }
}

impl Default for GizmoHandler {
    fn default() -> Self {
        Self::new()
    }
}

/// The letters of a handle with their middle at `at`. Returns how far they go from there to
/// each side.
#[cfg(feature = "editor")]
fn draw_letters(ui: &mut crusty_gui::context::Ui, at: crusty_gui::math::Pos2, axes: &str) -> f32 {
    const APART: f32 = LETTER_GROUND + 2.0;
    let half = (axes.len() as f32 - 1.0) * APART * 0.5;
    for (i, letter) in axes.split_inclusive(|_| true).enumerate() {
        let x = at.x - half + i as f32 * APART;
        draw_letter(ui, crusty_gui::math::Pos2::new(x, at.y), letter, false);
    }
    half + LETTER_GROUND * 0.5
}

/// The letter of an axis in its colour on a dark round ground. In a ring it stands for the axis
/// itself, which points at the viewer.
#[cfg(feature = "editor")]
fn draw_letter(
    ui: &mut crusty_gui::context::Ui,
    at: crusty_gui::math::Pos2,
    letter: &str,
    is_end_on: bool,
) {
    use crusty_gui::{math::Rect, math::Vec2, text::FontFamily};
    let colors = Palette::invariant_axis();
    let color = match letter {
        "X" => colors.x,
        "Y" => colors.y,
        _ => colors.z,
    };
    let ground = ui.style().palette.window;
    let radius = LETTER_GROUND * 0.5;
    let at = Pos2::new(at.x.round(), at.y.round());
    let mut painter = ui.painter();
    if is_end_on {
        painter.circle_filled(at, radius + 2.0, ground);
        painter.circle_stroke(at, radius + 1.0, 1.5, color);
    } else {
        painter.circle_filled(at, radius, ground);
    }
    let font = FontFamily::Medium;
    let size = painter.measure_text_family(letter, LETTER, None, font);
    painter.text_family(at - size * 0.5, letter, LETTER, color, None, font);
    if is_end_on {
        let place = Rect::from_center_size(at, Vec2::splat(LETTER_GROUND + 4.0));
        let tip = format!("{letter} points at you\nTurn the view to use its handle");
        crusty_gui::widgets::show_tooltip_for(ui, place, &tip);
    }
}

/// How far a drag went, on the ground of a tooltip right behind the letters of its handle, which
/// go `beside` far from `at`. It is before them where that `is_left` of the handle, and at the
/// edge of the picture.
#[cfg(feature = "editor")]
fn draw_amount(
    ui: &mut crusty_gui::context::Ui,
    picture: crusty_gui::math::Rect,
    at: crusty_gui::math::Pos2,
    (beside, is_left): (f32, bool),
    amount: &str,
) {
    use crusty_gui::math::{Rect, Vec2};
    use crusty_gui::text::FontFamily;
    const FONT: f32 = 12.0;
    const PAD: f32 = 6.0;
    const GAP: f32 = 4.0;
    let style = ui.style();
    let mono = FontFamily::Mono;
    let text = ui.painter().measure_text_family(amount, FONT, None, mono);
    let size = Vec2::new(text.x.ceil() + 2.0 * PAD, 20.0);
    let mut x = at.x + beside + GAP;
    if is_left || x + size.x > picture.max.x - GAP {
        x = at.x - beside - GAP - size.x;
    }
    let min = Pos2::new(x.round(), (at.y - size.y * 0.5).round());
    let rect = Rect::from_min_size(min, size);
    let mut painter = ui.painter();
    painter.rect_filled(rect, style.rounding.small, style.palette.elevated);
    let line = style.metrics.border;
    painter.rect_stroke(rect, style.rounding.small, line, style.palette.stroke);
    let at = Pos2::new(min.x + PAD, rect.center().y - text.y * 0.5);
    painter.text_family(at, amount, FONT, style.palette.text, None, mono);
    let id = crusty_gui::id::Id::new("vp_drag_amount");
    ui.name_next("drag amount");
    ui.record(id, crusty_gui::ui_tree::WidgetKind::Label, amount, rect);
}

/// Convert a crusty screen-space [`Rect`](crusty_gui::math::Rect) into the
/// [`emath::Rect`] that `transform-gizmo`'s config takes.
#[cfg(feature = "editor")]
fn crusty_to_emath_rect(r: crusty_gui::math::Rect) -> transform_gizmo::math::Rect {
    transform_gizmo::math::Rect::from_min_max(
        transform_gizmo::math::Pos2::new(r.min.x, r.min.y),
        transform_gizmo::math::Pos2::new(r.max.x, r.max.y),
    )
}

/// Convert glam Mat4 (column-major) to mint RowMatrix4<f64> (row-major)
fn mat4_to_row_matrix4(m: Mat4) -> RowMatrix4<f64> {
    RowMatrix4 {
        x: Vector4 {
            x: m.x_axis.x as f64,
            y: m.y_axis.x as f64,
            z: m.z_axis.x as f64,
            w: m.w_axis.x as f64,
        },
        y: Vector4 {
            x: m.x_axis.y as f64,
            y: m.y_axis.y as f64,
            z: m.z_axis.y as f64,
            w: m.w_axis.y as f64,
        },
        z: Vector4 {
            x: m.x_axis.z as f64,
            y: m.y_axis.z as f64,
            z: m.z_axis.z as f64,
            w: m.w_axis.z as f64,
        },
        w: Vector4 {
            x: m.x_axis.w as f64,
            y: m.y_axis.w as f64,
            z: m.z_axis.w as f64,
            w: m.w_axis.w as f64,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::hierarchy::{set_parent, WorldPlace};
    use std::f32::consts::FRAC_PI_2;
    use transform_gizmo::math::{Pos2, Rect};
    use transform_gizmo::GizmoInteraction;

    /// The gizmo is where the object is drawn.
    #[test]
    fn a_rotation_that_is_not_of_unit_length_scales_here_too() {
        let odd = Transform {
            position: Vec3::new(1.0, 2.0, 3.0),
            rotation: Quat::from_xyzw(0.0, 0.0, 1.0, 1.5),
            scale: Vec3::new(1.0, -2.0, 0.5),
        };
        let here = matrix_of(&odd).as_mat4();
        assert!(here.abs_diff_eq(odd.local_matrix(), 1e-5), "{here}");
    }

    /// Some objects and the pointer on their gizmo, as in the editor: they go along.
    struct Stage {
        world: World,
        entities: Vec<Entity>,
        camera: EditorCamera,
        handler: GizmoHandler,
        /// Those of the gizmo on the screen, as it is drawn first.
        points: Vec<[f32; 2]>,
    }

    impl Stage {
        /// The camera looks from `eye` at what stands at `place`, seen from there.
        fn new(world: World, entities: Vec<Entity>, place: Vec3, eye: Vec3) -> Self {
            let mut camera = EditorCamera::new(800.0, 600.0);
            camera.look_at(eye, Vec3::ZERO);
            camera.move_by(place);
            Self {
                world,
                entities,
                camera,
                handler: GizmoHandler::new(),
                points: Vec::new(),
            }
        }

        fn frame(&mut self, at: (f32, f32), started: bool, down: bool) {
            let rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(800.0, 600.0));
            let (world, points) = (&self.world, &mut self.points);
            let handler = &mut self.handler;
            let entities = &self.entities;
            let result =
                handler.update_impl(&self.camera, rect, entities, world, |gizmo, targets| {
                    let result = gizmo.update(
                        GizmoInteraction {
                            cursor_pos: at,
                            hovered: true,
                            drag_started: started,
                            dragging: down,
                        },
                        targets,
                    );
                    if points.is_empty() {
                        *points = gizmo.draw().vertices;
                    }
                    result
                });
            if let GizmoInteractionResult::Transforming(moved) = result {
                for (entity, to) in moved {
                    *self.world.get::<&mut Transform>(entity).expect("its own") = to;
                }
            }
        }

        /// Presses the button on the handle nearest to the middle, to the right of it if there
        /// is one, and says where that is.
        fn press(&mut self) -> (f32, f32) {
            self.frame((0.0, 0.0), false, false);
            // Beside the middle, where the handles of all axes meet.
            let along = |degrees: i32| {
                let to = glam::Vec2::from_angle((degrees as f32).to_radians());
                (20..160).map(move |i| (400.0 + to.x * i as f32, 300.0 + to.y * i as f32))
            };
            let mut all = (0..360).step_by(15).flat_map(along);
            let handle = all.find(|&(x, y)| self.handler.has_handle_at(x, y));
            let handle = handle.expect("a handle");
            self.frame(handle, false, false);
            self.frame(handle, true, true);
            handle
        }
    }

    /// Drags what stands at `place` by the first handle, this many pixels in each of so
    /// many frames. `camera_moves` in the first.
    /// Returns the points of the gizmo on the screen and how far the object went.
    fn drag(place: Vec3, eye: Vec3, pixels: f32, frames: u32, camera_moves: Vec3) -> Dragged {
        let mut world = World::new();
        let entity = world.spawn((Transform::new(place),));
        let mut stage = Stage::new(world, vec![entity], place, eye);
        let (x, y) = stage.press();
        stage.camera.move_by(camera_moves);
        for i in 1..=frames {
            stage.frame((x + pixels * i as f32, y), false, true);
        }
        assert!(stage.handler.is_dragging());
        let position = stage.world.get::<&Transform>(entity).expect("its own");
        Dragged {
            by: position.position - place,
            points: stage.points,
        }
    }

    struct Dragged {
        points: Vec<[f32; 2]>,
        by: Vec3,
    }

    const FAR: Vec3 = Vec3::new(16_000.0, 16_000.0, 0.0);

    #[test]
    fn the_gizmo_works_the_same_16_km_away() {
        let eye = Vec3::new(-10.0, 0.0, 5.0);
        let by = |place| drag(place, eye, 60.0, 1, Vec3::new(0.25, 0.5, 0.0));
        let (home, far) = (by(Vec3::ZERO), by(FAR));
        assert!(home.by.length() > 0.1, "{}", home.by);
        assert!(
            home.by.abs_diff_eq(far.by, 0.002),
            "{} and {}",
            home.by,
            far.by
        );
        assert!(!home.points.is_empty());
        assert_eq!(home.points, far.points);
    }

    /// Each of them is shorter than the step of a position there.
    #[test]
    fn many_small_steps_of_a_drag_add_up_16_km_away() {
        let eye = Vec3::new(-0.25, 0.0, 0.0);
        let by = |place| drag(place, eye, 1.0, 100, Vec3::ZERO).by;
        let (home, far) = (by(Vec3::ZERO), by(FAR));
        assert!((0.01..0.05).contains(&home.length()), "{home}");
        assert!(home.abs_diff_eq(far, 0.002), "{home} and {far}");
    }

    /// No bit of them, or the click would be an edit.
    #[test]
    fn a_click_on_a_handle_changes_nothing_nor_does_a_way_there_and_back() {
        for mode in [ToolMode::Translate, ToolMode::Rotate, ToolMode::Scale] {
            let mut world = World::new();
            let turned = Quat::from_rotation_z(FRAC_PI_2) * Quat::from_rotation_x(0.3);
            let top = world.spawn((Transform {
                rotation: turned,
                ..Transform::new(Vec3::new(0.1, 0.3, 0.7))
            },));
            let parent = world.spawn((Transform {
                position: Vec3::new(-0.3, 0.2, 0.1),
                rotation: turned,
                scale: Vec3::new(-1.3, 0.7, 2.1),
            },));
            let child = world.spawn((Transform {
                rotation: turned,
                scale: Vec3::new(0.3, 1.0, 1.7),
                ..Transform::new(Vec3::new(0.1, 0.0, 0.3))
            },));
            assert!(set_parent(&mut world, child, parent));
            let eye = Vec3::new(-10.0, 0.0, 5.0);
            let mut stage = Stage::new(world, vec![top, child], Vec3::ZERO, eye);
            stage.handler.mode = mode;
            let now = |stage: &Stage| {
                [top, child].map(|it| {
                    let it = *stage.world.get::<&Transform>(it).expect("its own");
                    (it.position, it.rotation, it.scale)
                })
            };
            let before = now(&stage);
            let (x, y) = stage.press();
            assert!(stage.handler.is_dragging());
            assert_eq!(now(&stage), before, "{mode:?}");
            for i in 1..=7 {
                stage.frame((x + 9.0 * i as f32, y + 5.0), false, true);
            }
            assert_ne!(now(&stage), before, "{mode:?}");
            if mode == ToolMode::Rotate {
                // The ball in the middle adds up small turns, and another way gives another sum.
                continue;
            }
            stage.frame((x, y), false, true);
            assert_eq!(now(&stage), before, "{mode:?}");
        }
    }

    /// Also with a step that 1 is no multiple of, and in the very middle.
    #[test]
    fn a_click_scales_nothing_whatever_the_step_is() {
        let eye = Vec3::new(-10.0, 0.0, 5.0);
        for (step, middle) in [(10.0, false), (0.3, false), (0.1, true), (10.0, true)] {
            let mut world = World::new();
            let entity = world.spawn((Transform::new(Vec3::ZERO),));
            let mut stage = Stage::new(world, vec![entity], Vec3::ZERO, eye);
            stage.handler.mode = ToolMode::Scale;
            stage.handler.snapping_enabled = true;
            stage.handler.snap_scale = step;
            if middle {
                for (started, down) in [(false, false), (false, false), (true, true)] {
                    stage.frame((400.0, 300.0), started, down);
                }
            } else {
                stage.press();
            }
            assert!(stage.handler.is_dragging());
            let scale = |stage: &Stage| stage.world.get::<&Transform>(entity).unwrap().scale;
            assert_eq!(scale(&stage), Vec3::ONE, "{step} {middle}");
            stage.frame((1200.0, 300.0), false, true);
            assert_ne!(scale(&stage), Vec3::ONE, "{step} {middle}");
        }
    }

    /// By the handle in the middle, pressed right at it.
    #[test]
    fn all_axes_scale_by_the_way_of_the_pointer() {
        let eye = Vec3::new(-10.0, 0.0, 5.0);
        let from = Vec3::new(1.0, 2.0, 0.5);
        let mut world = World::new();
        let entity = world.spawn((Transform {
            scale: from,
            ..Transform::new(Vec3::ZERO)
        },));
        let mut stage = Stage::new(world, vec![entity], Vec3::ZERO, eye);
        stage.handler.mode = ToolMode::Scale;
        let middle = (400.0, 300.0);
        for (started, down) in [(false, false), (false, false), (true, true)] {
            stage.frame(middle, started, down);
        }
        let mut size = |x: f32, y: f32| {
            stage.frame((middle.0 + x, middle.1 + y), false, true);
            let scale = stage.world.get::<&Transform>(entity).expect("its own");
            let by = scale.scale / from;
            assert!(by.abs_diff_eq(Vec3::splat(by.x), 1e-4), "{by}");
            by.x
        };
        assert!((size(70.71, -70.71) - 2.0).abs() < 1e-3);
        assert!((size(-70.71, 70.71) - 0.5).abs() < 1e-3);
        assert!((1.3..1.5).contains(&size(40.0, -30.0)));
        assert_eq!(size(0.0, 0.0), 1.0);
        // The step comes last: of what the way makes.
        stage.handler.snapping_enabled = true;
        stage.handler.snap_scale = 0.25;
        stage.frame((440.0, 270.0), false, true);
        let scale = stage.world.get::<&Transform>(entity).expect("its own");
        assert_eq!(scale.scale, from * 1.5);
    }

    /// What is below a mirrored one turns the same way as the rest. Where something is turned
    /// below one with several scales, it is turned as the rest of the engine has it.
    #[test]
    fn a_group_with_a_mirror_in_it_turns_as_one() {
        let turn = DQuat::from_rotation_z(1.2) * DQuat::from_rotation_x(0.4);
        for (scale, inner) in [
            (Vec3::new(-1.0, 1.0, 1.0), Vec3::ONE),
            (Vec3::new(-2.0, -2.0, -2.0), Vec3::ONE),
            (Vec3::new(1.0, -1.0, 1.0), Vec3::new(-1.0, 1.0, 1.0)),
            (Vec3::new(3.0, -1.0, 0.5), Vec3::new(1.0, 1.0, 2.0)),
        ] {
            let mut world = World::new();
            let mut below = None;
            for scale in [scale, inner, Vec3::ONE] {
                let entity = world.spawn((Transform {
                    position: Vec3::new(1.0, 2.0, 3.0),
                    rotation: Quat::from_rotation_y(0.7) * Quat::from_rotation_z(0.5),
                    scale,
                },));
                assert!(below.is_none_or(|it| set_parent(&mut world, entity, it)));
                below = Some(entity);
            }
            let entity = below.expect("three");
            let held = hold(&world, &[entity])[0];
            let place = WorldPlace::of(&world, entity).rotation().as_dquat();
            assert!(held.rotation.dot(place).abs() > 1.0 - 1e-6, "{scale}");

            let before = matrix(&world, entity);
            let to = held.turned(turn, DVec3::ZERO);
            *world.get::<&mut Transform>(entity).expect("its own") = to;
            let place = WorldPlace::of(&world, entity).rotation().as_dquat();
            assert!((turn * held.rotation).dot(place).abs() > 1.0 - 1e-6);
            if scale.abs().max_element() == scale.abs().min_element() {
                let (wanted, after) = (DMat4::from_quat(turn) * before, matrix(&world, entity));
                assert!(wanted.abs_diff_eq(after, 1e-5), "{after} is not {wanted}");
            }
        }
    }

    fn matrix(world: &World, entity: Entity) -> DMat4 {
        let all = std::iter::successors(Some(entity), |&it| parent_of(world, it));
        all.fold(DMat4::IDENTITY, |below, it| {
            matrix_of(&world.get::<&Transform>(it).expect("its own")) * below
        })
    }

    /// One at the top and one under a parent that is moved, turned and scaled: both go where
    /// the whole group would.
    #[test]
    fn a_group_goes_as_one() {
        let mut world = World::new();
        let top = world.spawn((Transform::new(Vec3::new(4.0, 0.0, 1.0)),));
        let parent = world.spawn((Transform {
            position: Vec3::new(-3.0, 2.0, 0.0),
            rotation: Quat::from_rotation_z(FRAC_PI_2),
            scale: Vec3::splat(2.0),
        },));
        let child = world.spawn((Transform::new(Vec3::new(1.0, 0.0, 0.0)),));
        assert!(set_parent(&mut world, child, parent));

        let held = hold(&world, &[top, child]);
        let [a, b] = held[..] else {
            panic!("both have a place");
        };
        assert!(b.position.abs_diff_eq(DVec3::new(-3.0, 4.0, 0.0), 1e-6));
        let mut handler = GizmoHandler::new();
        let middle = handler.handle_of(&held).expect("a handle");
        assert!(middle
            .position
            .abs_diff_eq((a.position + b.position) / 2.0, 1e-9));

        let check = |to: [Transform; 2], whole: DMat4| {
            let before = [top, child].map(|it| matrix(&world, it));
            let old = [top, child].map(|it| *world.get::<&Transform>(it).expect("its own"));
            for (entity, to) in [top, child].into_iter().zip(to) {
                *world.get::<&mut Transform>(entity).expect("its own") = to;
            }
            let after = [top, child].map(|it| matrix(&world, it));
            for (before, after) in before.into_iter().zip(after) {
                let wanted = whole * before;
                assert!(wanted.abs_diff_eq(after, 1e-5), "{after} is not {wanted}");
            }
            for (entity, old) in [top, child].into_iter().zip(old) {
                *world.get::<&mut Transform>(entity).expect("its own") = old;
            }
        };
        let by = DVec3::new(1.0, -2.0, 0.5);
        check(
            [a, b].map(|it| it.moved(it.position + by)),
            DMat4::from_translation(by),
        );
        let around = |it: DMat4| {
            let to = DMat4::from_translation(middle.position);
            to * it * to.inverse()
        };
        let turn = DQuat::from_rotation_x(0.8);
        check(
            [a, b].map(|it| it.turned(turn, middle.position)),
            around(DMat4::from_quat(turn)),
        );
        let scale = DVec3::new(3.0, 1.0, 0.5);
        check(
            [a, b].map(|it| it.scaled(scale, middle)),
            around(DMat4::from_scale(scale)),
        );

        // Without a step nothing changes, not even by rounding.
        let same = b.moved(b.position);
        assert_eq!(same.position, Vec3::X);
        // Along the axes of the first one.
        handler.orientation = GizmoOrientation::Local;
        let turned = handler.handle_of(&[b, a]).expect("a handle").rotation;
        assert!(turned.abs_diff_eq(DQuat::from_rotation_z(f64::from(FRAC_PI_2)), 1e-6));
        handler.orientation = GizmoOrientation::World;
        handler.mode = ToolMode::Scale;
        let along = handler.handle_of(&[b, a]).expect("a handle");
        assert_eq!(along.rotation, turned, "one pull is one field");
        let to = b.scaled(DVec3::new(2.0, 1.0, 1.0), along);
        assert_eq!(to.scale, Vec3::new(2.0, 1.0, 1.0));

        *world.get::<&mut Transform>(parent).expect("its own") = Transform {
            scale: Vec3::new(1.0, 1.0, 0.0),
            ..Default::default()
        };
        assert_eq!(hold(&world, &[top, child]).len(), 1);
    }

    #[test]
    fn handle_and_selection_share_a_center() {
        let mut world = World::new();
        let a = world.spawn((Transform::new(Vec3::X),));
        let b = world.spawn((Transform::new(Vec3::Z),));
        let empty = world.spawn(());
        for selection in [&[empty][..], &[a], &[a, empty, b]] {
            let handler = GizmoHandler::default();
            let handle = handler.handle_of(&hold(&world, selection));
            assert_eq!(middle_of(&world, selection), handle.map(|it| it.position));
        }
    }
}
