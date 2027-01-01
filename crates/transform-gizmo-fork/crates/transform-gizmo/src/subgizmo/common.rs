use crate::math::ray_to_plane_origin;
use ecolor::Color32;
use std::ops::Add;

use crate::shape::ShapeBuilder;
use crate::{GizmoDirection, GizmoDrawData, config::PreparedGizmoConfig, gizmo::Ray};
use glam::{DMat3, DMat4, DQuat, DVec3};

use super::handles::PickResult;

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub(crate) enum TransformKind {
    Axis,
    Plane,
}

pub(crate) fn pick_circle(
    config: &PreparedGizmoConfig,
    ray: Ray,
    radius: f64,
    filled: bool,
) -> PickResult {
    let origin = config.translation;
    let normal = -config.view_forward();

    let (t, dist_from_gizmo_origin) =
        ray_to_plane_origin(normal, origin, ray.origin, ray.direction);

    let hit_pos = ray.origin + ray.direction * t;

    let picked = if filled {
        dist_from_gizmo_origin <= radius + config.focus_distance as f64
    } else {
        (dist_from_gizmo_origin - radius).abs() <= config.focus_distance as f64
    };

    PickResult {
        subgizmo_point: hit_pos,
        picked,
        t,
    }
}

pub(crate) fn draw_circle(
    config: &PreparedGizmoConfig,
    color: Color32,
    radius: f64,
    filled: bool,
) -> GizmoDrawData {
    if color.a() == 0 {
        return GizmoDrawData::default();
    }

    let rotation = {
        let forward = config.view_forward();
        let right = config.view_right();
        let up = config.view_up();

        // Circle is drawn in YZ plane (X=0). For screen-aligned circle:
        // - Column 0 (local X) = -camera forward (circle normal points toward camera)
        // - Column 1 (local Y) = camera right → circle's Y extends right on screen
        // - Column 2 (local Z) = camera up → circle's Z extends up on screen
        DQuat::from_mat3(&DMat3::from_cols(-forward, right, up))
    };

    let transform = DMat4::from_rotation_translation(rotation, config.translation);

    let shape_builder = ShapeBuilder::new(
        config.view_projection * transform,
        config.viewport,
        config.pixels_per_point,
    );

    let mut draw_data = GizmoDrawData::default();
    if filled {
        draw_data = draw_data.add(
            shape_builder
                .filled_circle(radius, color, (0.0, Color32::TRANSPARENT))
                .into(),
        );
    } else {
        let outline = outline_color(config);
        if outline.a() > 0 {
            let width = config.visuals.stroke_width + 2.0 * config.visuals.outline_width;
            draw_data += shape_builder.circle(radius, (width, outline)).into();
        }
        draw_data = draw_data.add(
            shape_builder
                .circle(radius, (config.visuals.stroke_width, color))
                .into(),
        );
    }
    draw_data
}

/// Transparent if the strokes have no line around them.
pub(crate) fn outline_color(config: &PreparedGizmoConfig) -> Color32 {
    match config.visuals.outline_width > 0.0 {
        true => config.visuals.outline_color,
        false => Color32::TRANSPARENT,
    }
}

// Z-up fork: Plane tangent/bitangent adjusted for Z-up coordinate system
// In Z-up: X=forward, Y=right, Z=up
pub(crate) const fn plane_bitangent(direction: GizmoDirection) -> DVec3 {
    match direction {
        GizmoDirection::X => DVec3::Y,  // YZ plane: bitangent = Y
        GizmoDirection::Y => DVec3::X,  // XZ plane: bitangent = X
        GizmoDirection::Z => DVec3::X,  // XY plane: bitangent = X
        GizmoDirection::View => DVec3::ZERO, // Unused
    }
}

pub(crate) const fn plane_tangent(direction: GizmoDirection) -> DVec3 {
    match direction {
        GizmoDirection::X => DVec3::Z,  // YZ plane: tangent = Z
        GizmoDirection::Y => DVec3::Z,  // XZ plane: tangent = Z
        GizmoDirection::Z => DVec3::Y,  // XY plane: tangent = Y
        GizmoDirection::View => DVec3::ZERO, // Unused
    }
}

/// Radius to use for outer circle subgizmos
pub(crate) fn outer_circle_radius(config: &PreparedGizmoConfig) -> f64 {
    (config.scale_factor * (config.visuals.gizmo_size + config.visuals.stroke_width + 5.0)) as f64
}

pub(crate) fn gizmo_local_normal(config: &PreparedGizmoConfig, direction: GizmoDirection) -> DVec3 {
    match direction {
        GizmoDirection::X => DVec3::X,
        GizmoDirection::Y => DVec3::Y,
        GizmoDirection::Z => DVec3::Z,
        GizmoDirection::View => -config.view_forward(),
    }
}

pub(crate) fn gizmo_normal(config: &PreparedGizmoConfig, direction: GizmoDirection) -> DVec3 {
    let mut normal = gizmo_local_normal(config, direction);

    if config.local_space() && direction != GizmoDirection::View {
        normal = config.rotation * normal;
    }

    normal
}

pub(crate) fn gizmo_color(
    config: &PreparedGizmoConfig,
    focused: bool,
    direction: GizmoDirection,
) -> Color32 {
    let color = match direction {
        GizmoDirection::X => config.visuals.x_color,
        GizmoDirection::Y => config.visuals.y_color,
        GizmoDirection::Z => config.visuals.z_color,
        GizmoDirection::View => config.visuals.s_color,
    };

    let color = if focused {
        let toward = config.visuals.highlight_color.unwrap_or(color);
        color.lerp_to_gamma(toward, config.visuals.highlight_mix)
    } else {
        color
    };

    let alpha = if focused {
        config.visuals.highlight_alpha
    } else {
        config.visuals.inactive_alpha
    };

    color.linear_multiply(alpha)
}
