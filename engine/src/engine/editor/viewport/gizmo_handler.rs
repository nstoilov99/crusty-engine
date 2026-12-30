//! Transform gizmo integration using transform-gizmo
//!
//! The fork draws and drags in the world's own axes with Z up, so transforms go
//! in and out as they are. It takes the world for right-handed, though, and ours
//! is left-handed: the view vectors it is given have the right-hand side turned
//! round (see `view_right`). CRU-98 replaces the fork with our own gizmo.

use glam::{DVec3, Mat4, Quat, Vec3};
use hecs::{Entity, World};
use transform_gizmo::{
    mint::{Quaternion, RowMatrix4, Vector3, Vector4},
    EnumSet, Gizmo, GizmoConfig, GizmoMode as TGMode, GizmoOrientation as TGOrientation,
    GizmoResult,
};

type TGTransform = transform_gizmo::math::Transform;

use crate::engine::ecs::components::Transform;

use super::camera_controller::EditorCamera;
use super::settings::{GizmoMode, GizmoOrientation, ToolMode};

/// Result from gizmo interaction
pub enum GizmoInteractionResult {
    /// No interaction
    None,
    /// Transform is being actively modified
    Transforming {
        entity: Entity,
        new_transform: Transform,
    },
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
    /// On-screen gizmo size in pixels (library default 75).
    pub gizmo_size: f32,
    /// Whether gizmo is currently being dragged
    is_dragging: bool,
    /// See [`take_released`](Self::take_released).
    released: bool,
    /// Entity being manipulated
    drag_entity: Option<Entity>,
    /// Where in the world the library's origin is.
    origin: Vec3,
    /// Where the drag has brought the object, as it stands and before that was rounded.
    /// The next step goes on from there: far from the origin the rounding would swallow
    /// every small one.
    dragged_to: Option<(Vec3, DVec3)>,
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
            gizmo_size: 75.0,
            is_dragging: false,
            released: false,
            drag_entity: None,
            origin: Vec3::ZERO,
            dragged_to: None,
        }
    }

    /// Returns true if the gizmo is currently being dragged
    pub fn is_dragging(&self) -> bool {
        self.is_dragging
    }

    /// Whether there is a handle at a point of the screen, as last drawn.
    pub fn has_handle_at(&self, x: f32, y: f32) -> bool {
        self.gizmo.pick_preview((x, y))
    }

    /// Update, interact with and paint the gizmo. The pointer comes from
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
        selected_entity: Option<Entity>,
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
        self.update_impl(
            camera,
            viewport_rect,
            selected_entity,
            world,
            |gizmo, targets| {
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
                result
            },
        )
    }

    fn update_impl(
        &mut self,
        camera: &EditorCamera,
        viewport_rect: transform_gizmo::math::Rect,
        selected_entity: Option<Entity>,
        world: &World,
        interact: impl FnOnce(&mut Gizmo, &[TGTransform]) -> Option<(GizmoResult, Vec<TGTransform>)>,
    ) -> GizmoInteractionResult {
        // No entity selected - nothing to do
        let Some(entity) = selected_entity else {
            self.cancel_drag();
            return GizmoInteractionResult::None;
        };

        // Get transform component
        let Ok(transform_ref) = world.get::<&Transform>(entity) else {
            self.cancel_drag();
            return GizmoInteractionResult::None;
        };

        // Clone the transform to avoid borrow issues
        let transform: Transform = *transform_ref;
        drop(transform_ref);

        // The library computes around where the camera was at the start of a drag: far
        // from the origin its view matrix would round what is close to the camera.
        if !self.is_dragging {
            self.origin = camera.position();
        }
        let moved = Mat4::from_translation(self.origin - camera.position());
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
            // Use default visuals from the forked library (already has correct Z-up colors)
            ..Default::default()
        };
        let mut config = config;
        config.visuals.gizmo_size = self.gizmo_size;

        // Update gizmo config
        self.gizmo.update_config(config);

        // Convert ECS transform to gizmo transform - direct pass-through for Z-up
        let gizmo_transform = self.ecs_to_gizmo_transform(&transform);

        // Run gizmo interaction
        let interaction_result = interact(&mut self.gizmo, &[gizmo_transform]);

        // Handle result
        if let Some((_result, new_transforms)) = interaction_result {
            // Gizmo is being manipulated
            if !self.is_dragging {
                // Drag just started
                self.is_dragging = true;
                self.drag_entity = Some(entity);
            }

            // Convert new transform back to ECS space
            if let Some(new_gizmo_transform) = new_transforms.first() {
                let new_transform = self.gizmo_to_ecs_transform(new_gizmo_transform, &transform);
                return GizmoInteractionResult::Transforming {
                    entity,
                    new_transform,
                };
            }
        }

        GizmoInteractionResult::None
    }

    /// The entity that is dragged.
    pub fn dragged(&self) -> Option<Entity> {
        self.drag_entity.filter(|_| self.is_dragging)
    }

    /// Ends the drag. If the button is still down, it moves nothing until it is pressed
    /// on a handle again.
    pub fn cancel_drag(&mut self) {
        if self.is_dragging {
            // It holds the handle, and would go on with the next selected entity.
            self.gizmo = Gizmo::default();
            self.released = true;
        }
        self.is_dragging = false;
        self.drag_entity = None;
        self.dragged_to = None;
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

    /// Convert gizmo orientation to library type
    fn get_gizmo_orientation(&self) -> TGOrientation {
        match self.orientation {
            GizmoOrientation::Local => TGOrientation::Local,
            GizmoOrientation::World => TGOrientation::Global,
        }
    }

    /// Convert ECS Transform (Z-up) to gizmo transform
    /// Direct pass-through since the forked gizmo uses Z-up natively
    fn ecs_to_gizmo_transform(&self, t: &Transform) -> transform_gizmo::math::Transform {
        let position = match self.dragged_to {
            Some((stands, exact)) if stands == t.position => exact,
            _ => t.position.as_dvec3(),
        };
        let [x, y, z] = (position - self.origin.as_dvec3()).into();
        transform_gizmo::math::Transform {
            translation: Vector3 { x, y, z },
            rotation: Quaternion {
                v: Vector3 {
                    x: t.rotation.x as f64,
                    y: t.rotation.y as f64,
                    z: t.rotation.z as f64,
                },
                s: t.rotation.w as f64,
            },
            scale: Vector3 {
                x: t.scale.x as f64,
                y: t.scale.y as f64,
                z: t.scale.z as f64,
            },
        }
    }

    /// Convert gizmo transform back to ECS Transform
    /// Direct pass-through since the forked gizmo uses Z-up natively
    /// Only updates the component(s) that match the current gizmo mode.
    fn gizmo_to_ecs_transform(
        &mut self,
        gizmo_transform: &transform_gizmo::math::Transform,
        original: &Transform,
    ) -> Transform {
        match self.mode {
            ToolMode::Select => {
                // Select mode doesn't modify transforms
                *original
            }
            ToolMode::Translate => {
                // Only update position, keep original rotation and scale
                let Vector3 { x, y, z } = gizmo_transform.translation;
                let exact = self.origin.as_dvec3() + DVec3::new(x, y, z);
                self.dragged_to = Some((exact.as_vec3(), exact));
                Transform {
                    position: exact.as_vec3(),
                    rotation: original.rotation,
                    scale: original.scale,
                }
            }
            ToolMode::Rotate => {
                // Only update rotation, keep original position and scale
                // A mint quaternion is (v.xyz, s = w).
                Transform {
                    position: original.position,
                    rotation: Quat::from_xyzw(
                        gizmo_transform.rotation.v.x as f32,
                        gizmo_transform.rotation.v.y as f32,
                        gizmo_transform.rotation.v.z as f32,
                        gizmo_transform.rotation.s as f32,
                    ),
                    scale: original.scale,
                }
            }
            ToolMode::Scale => {
                // Only update scale, keep original position and rotation
                Transform {
                    position: original.position,
                    rotation: original.rotation,
                    scale: Vec3::new(
                        gizmo_transform.scale.x as f32,
                        gizmo_transform.scale.y as f32,
                        gizmo_transform.scale.z as f32,
                    ),
                }
            }
        }
    }
}

impl Default for GizmoHandler {
    fn default() -> Self {
        Self::new()
    }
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
    use transform_gizmo::math::{Pos2, Rect};
    use transform_gizmo::GizmoInteraction;

    /// Drags what stands at `place` by the first handle, this many pixels in each of so
    /// many frames, as the editor does: the object goes along. `camera_moves` in the first.
    /// Returns the points of the gizmo on the screen and how far the object went.
    fn drag(place: Vec3, eye: Vec3, pixels: f32, frames: u32, camera_moves: Vec3) -> Dragged {
        let mut world = World::new();
        let entity = world.spawn((Transform::new(place),));
        let mut camera = EditorCamera::new(800.0, 600.0);
        camera.look_at(eye, Vec3::ZERO);
        camera.move_by(place);
        let mut handler = GizmoHandler::new();
        let rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(800.0, 600.0));
        let mut points = Vec::new();
        let mut frame = |handler: &mut GizmoHandler, camera: &EditorCamera, at, started, down| {
            let result =
                handler.update_impl(camera, rect, Some(entity), &world, |gizmo, targets| {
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
                        points = gizmo.draw().vertices;
                    }
                    result
                });
            if let GizmoInteractionResult::Transforming { new_transform, .. } = result {
                *world.get::<&mut Transform>(entity).expect("its own") = new_transform;
            }
        };
        frame(&mut handler, &camera, (0.0, 0.0), false, false);
        // Beside the middle, where the handles of all axes meet.
        let mut along = (20..80).map(|i| (400.0 + i as f32, 300.0));
        let (x, y) = along
            .find(|&(x, y)| handler.has_handle_at(x, y))
            .expect("a handle");
        frame(&mut handler, &camera, (x, y), false, false);
        frame(&mut handler, &camera, (x, y), true, true);
        camera.move_by(camera_moves);
        for i in 1..=frames {
            let at = (x + pixels * i as f32, y);
            frame(&mut handler, &camera, at, false, true);
        }
        assert!(handler.is_dragging());
        let position = world.get::<&Transform>(entity).expect("its own").position;
        Dragged {
            points,
            by: position - place,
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
}
