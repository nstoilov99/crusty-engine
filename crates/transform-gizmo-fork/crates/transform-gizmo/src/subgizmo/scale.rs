use glam::DVec3;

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

#[derive(Default, Debug, Copy, Clone)]
pub(crate) struct ScaleState {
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

        subgizmo.state.start_delta = start_delta;

        if pick_result.picked {
            Some(pick_result.t)
        } else {
            None
        }
    }

    fn update(subgizmo: &mut ScaleSubGizmo, ray: Ray) -> Option<GizmoResult> {
        // What the pointer did since the press, so a press alone is no change: also at the very
        // centre, and with a step that 1 is no multiple of.
        let start = subgizmo.state.start_delta;
        let moved = distance_from_origin_2d(subgizmo, ray.screen_pos)? - start;
        let mut delta = moved / start.max(1.0);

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
