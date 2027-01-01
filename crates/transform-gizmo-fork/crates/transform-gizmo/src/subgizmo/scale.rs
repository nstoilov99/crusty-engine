use glam::DVec3;
use std::f64::consts::FRAC_1_SQRT_2;

use crate::math::{Pos2, round_to_interval, world_to_screen};

use crate::subgizmo::common::{gizmo_local_normal, plane_bitangent, plane_tangent};
use crate::subgizmo::{SubGizmoConfig, SubGizmoKind, common::TransformKind};
use crate::{GizmoDirection, GizmoDrawData, GizmoMode, GizmoResult, gizmo::Ray};

use super::handles::{HandleName, Handles, PickResult};

pub(crate) type ScaleSubGizmo = SubGizmoConfig<Scale>;

#[derive(Debug, Copy, Clone, Hash)]
pub(crate) struct ScaleParams {
    pub mode: GizmoMode,
    pub direction: GizmoDirection,
    pub transform_kind: TransformKind,
}

/// How far the pointer goes, in points, for twice the size with the handle of all axes.
const DOUBLE: f64 = 100.0;

#[derive(Default, Debug, Copy, Clone)]
pub(crate) struct ScaleState {
    /// Where the pointer was pressed, and how far from the middle that is.
    start: Pos2,
    start_delta: f64,
}

#[derive(Default, Debug, Copy, Clone)]
pub(crate) struct Scale;

impl SubGizmoKind for Scale {
    type Params = ScaleParams;
    type State = ScaleState;
    type PickPreview = PickResult;

    fn pick_preview(subgizmo: &ScaleSubGizmo, ray: Ray) -> PickResult {
        let all = Handles::of(&subgizmo.config, subgizmo.mode);
        all.pick(ray, subgizmo.direction, is_axis(subgizmo))
    }

    fn pick(subgizmo: &mut ScaleSubGizmo, ray: Ray) -> Option<f64> {
        let pick_result = Self::pick_preview(subgizmo, ray);

        let start_delta = distance_from_origin_2d(subgizmo, ray.screen_pos)?;

        subgizmo.state.start = ray.screen_pos;
        subgizmo.state.start_delta = start_delta;

        if pick_result.picked {
            Some(pick_result.t)
        } else {
            None
        }
    }

    fn update(subgizmo: &mut ScaleSubGizmo, ray: Ray) -> Option<GizmoResult> {
        // What the pointer did since the press, so a press alone is no change, also with a step
        // that 1 is no multiple of.
        let ScaleState { start, start_delta } = subgizmo.state;
        let mut delta = if subgizmo.direction == GizmoDirection::View {
            grown_by_all(start, ray.screen_pos)
        } else {
            let to = distance_from_origin_2d(subgizmo, ray.screen_pos)?;
            grown_by_one(start_delta, to, subgizmo.config.visuals.gizmo_size as f64)
        };

        if subgizmo.config.snapping {
            delta = round_to_interval(delta, subgizmo.config.snap_scale as f64);
        }
        delta = delta.max(1e-4 - 1.0);

        let direction = match (subgizmo.transform_kind, subgizmo.direction) {
            (TransformKind::Axis, _) => gizmo_local_normal(&subgizmo.config, subgizmo.direction),
            (TransformKind::Plane, GizmoDirection::View) => DVec3::ONE,
            (TransformKind::Plane, _) => (plane_bitangent(subgizmo.direction)
                + plane_tangent(subgizmo.direction))
            .normalize(),
        };

        let scale = DVec3::ONE + (direction * delta);

        Some(GizmoResult::Scale {
            total: scale.into(),
        })
    }

    fn draw(subgizmo: &ScaleSubGizmo) -> GizmoDrawData {
        let all = Handles::of(&subgizmo.config, subgizmo.mode);
        all.draw(subgizmo.direction, is_axis(subgizmo), subgizmo.focused)
    }

    fn order(subgizmo: &ScaleSubGizmo) -> f64 {
        let all = Handles::of(&subgizmo.config, subgizmo.mode);
        all.order(subgizmo.direction, is_axis(subgizmo))
    }

    fn name(subgizmo: &ScaleSubGizmo) -> Option<HandleName> {
        let all = Handles::of(&subgizmo.config, subgizmo.mode);
        all.name(subgizmo.direction, is_axis(subgizmo))
    }
}

/// What all axes grow by. They are pressed in the middle, which no distance can be a part of: the
/// way counts, up and to the right for larger and back for smaller.
fn grown_by_all(from: Pos2, to: Pos2) -> f64 {
    let (right, up) = ((to.x - from.x) as f64, (from.y - to.y) as f64);
    let way = (right + up) * FRAC_1_SQRT_2;
    (way / DOUBLE).exp2() - 1.0
}

/// What one axis or two grow by while the pointer goes this far from the middle. Pressed close to
/// it, it is as if at the end of a handle: a few points must not be many times the size.
fn grown_by_one(from: f64, to: f64, handle: f64) -> f64 {
    (to - from) / from.max(handle)
}

fn is_axis(subgizmo: &ScaleSubGizmo) -> bool {
    subgizmo.transform_kind == TransformKind::Axis
}

fn distance_from_origin_2d<T: SubGizmoKind>(
    subgizmo: &SubGizmoConfig<T>,
    cursor_pos: Pos2,
) -> Option<f64> {
    let viewport = subgizmo.config.viewport;
    let gizmo_pos = world_to_screen(viewport, subgizmo.config.mvp, DVec3::new(0.0, 0.0, 0.0))?;

    Some(cursor_pos.distance(gizmo_pos) as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_axes_grow_up_and_to_the_right_and_shrink_the_other_way() {
        let from = Pos2::new(400.0, 300.0);
        let side = 100.0 * std::f32::consts::FRAC_1_SQRT_2;
        let size = |x: f32, y: f32| 1.0 + grown_by_all(from, Pos2::new(400.0 + x, 300.0 + y));
        assert!((size(side, -side) - 2.0).abs() < 1e-5);
        assert!((size(-side, side) - 0.5).abs() < 1e-5);
        assert!(size(40.0, 0.0) > 1.0 && size(0.0, -40.0) > 1.0);
        assert!(size(-40.0, 0.0) < 1.0 && size(0.0, 40.0) < 1.0);
        assert_eq!(size(0.0, 0.0), 1.0);
        // The 50 px that made it 50 times as large.
        assert!((1.3..1.5).contains(&size(40.0, -30.0)));
    }

    #[test]
    fn one_axis_grows_by_its_handle_when_pressed_close_to_the_middle() {
        assert_eq!(grown_by_one(2.0, 47.0, 90.0), 0.5);
        assert_eq!(grown_by_one(180.0, 270.0, 90.0), 0.5);
        assert_eq!(grown_by_one(2.0, 2.0, 90.0), 0.0);
    }
}
