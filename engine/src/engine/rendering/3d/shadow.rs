use crate::engine::camera::view_matrix;
use crate::engine::rendering::common::GpuAllocator;
use glam::{DMat4, DVec3, Mat4, Vec3};
use std::sync::Arc;
use vulkano::device::Device;
use vulkano::format::Format;
use vulkano::image::sampler::{
    BorderColor, Filter, Sampler, SamplerAddressMode, SamplerCreateInfo,
};
use vulkano::image::view::ImageView;
use vulkano::image::{Image, ImageCreateInfo, ImageType, ImageUsage};
use vulkano::memory::allocator::AllocationCreateInfo;
use vulkano::pipeline::graphics::depth_stencil::CompareOp;
use vulkano::render_pass::RenderPass;

/// Creates a depth-only render pass for shadow mapping
pub fn create_shadow_render_pass(
    device: Arc<Device>,
) -> Result<Arc<RenderPass>, Box<dyn std::error::Error>> {
    vulkano::single_pass_renderpass!(
        device,
        attachments: {
            depth: {
                format: Format::D32_SFLOAT,
                samples: 1,
                load_op: Clear,
                store_op: Store,
            }
        },
        pass: {
            color: [],
            depth_stencil: {depth}
        }
    )
    .map_err(|e| e.into())
}

/// Creates a shadow map (depth texture) - typically 2048x2048
pub fn create_shadow_map(
    _device: Arc<Device>,
    allocator: Arc<GpuAllocator>,
    size: u32,
) -> Result<Arc<ImageView>, Box<dyn std::error::Error>> {
    let image = Image::new(
        allocator,
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: Format::D32_SFLOAT,
            extent: [size, size, 1],
            usage: ImageUsage::DEPTH_STENCIL_ATTACHMENT | ImageUsage::SAMPLED,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )?;

    ImageView::new_default(image).map_err(|e| e.into())
}

/// Creates a sampler for shadow map with depth comparison
pub fn create_shadow_sampler(
    device: Arc<Device>,
) -> Result<Arc<Sampler>, Box<dyn std::error::Error>> {
    Sampler::new(
        device,
        SamplerCreateInfo {
            mag_filter: Filter::Linear,
            min_filter: Filter::Linear,
            address_mode: [SamplerAddressMode::ClampToBorder; 3],
            border_color: BorderColor::FloatOpaqueWhite,
            compare: Some(CompareOp::LessOrEqual), // Enable shadow comparison
            ..Default::default()
        },
    )
    .map_err(|e| e.into())
}

/// Texels along each side of the shadow map.
pub const SHADOW_MAP_SIZE: u32 = 2048;
/// What the shadow map covers, in metres: this much across the light, and this
/// much to either side of the camera along it.
const SHADOW_BOX: f64 = 100.0;

/// Camera-relative position to the clip space of the shadow map, for light that
/// falls along `direction`.
///
/// The box follows the camera in whole texels of a grid that is anchored at the
/// world's origin, so shadow edges stand still while the camera moves.
pub fn shadow_from_relative(direction: Vec3, camera_position: Vec3) -> Mat4 {
    let direction = direction.normalize();
    let up = if direction.z.abs() > 0.99 {
        Vec3::Y
    } else {
        Vec3::Z
    };
    // Looks along the light. In f64: this is where the camera's distance from
    // the origin cancels out.
    let light = view_matrix(Vec3::ZERO, direction, up).as_dmat4();
    let camera = light.transform_point3(camera_position.as_dvec3());
    let texel = SHADOW_BOX / f64::from(SHADOW_MAP_SIZE);
    let past_texel = camera - (camera / texel).round() * texel;
    let half = SHADOW_BOX / 2.0;
    let box_from_relative = DMat4::from_translation(DVec3::new(past_texel.x, past_texel.y, 0.0));
    let clip_from_box = DMat4::orthographic_rh(-half, half, -half, half, -SHADOW_BOX, SHADOW_BOX);
    (clip_from_box * box_from_relative * light).as_mat4()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIGHT: Vec3 = Vec3::new(0.48, 0.36, -0.8);

    /// In texels of the map, from its middle.
    fn texel(world: Vec3, camera: Vec3) -> Vec3 {
        let clip = shadow_from_relative(LIGHT, camera).project_point3(world - camera);
        clip * SHADOW_MAP_SIZE as f32 / 2.0
    }

    #[test]
    fn a_moving_camera_shifts_the_map_by_whole_texels() {
        for start in [Vec3::ZERO, Vec3::new(4000.0, 4000.0, 20.0)] {
            let world = start + Vec3::new(2.0, 3.0, 0.5);
            let still = texel(world, start);
            for step in 1..100 {
                let camera = start + Vec3::new(-0.037, 0.071, 0.013) * step as f32;
                let moved = texel(world, camera);
                for shift in [moved.x - still.x, moved.y - still.y] {
                    assert!((shift - shift.round()).abs() < 0.01, "{camera}: {shift}");
                }
            }
        }
    }

    #[test]
    fn the_camera_is_in_the_middle_wherever_it_is() {
        for at in [Vec3::ZERO, Vec3::new(4000.0, 4000.0, 20.0)] {
            let middle = texel(at, at);
            assert!(
                middle.x.abs() <= 0.501 && middle.y.abs() <= 0.501,
                "{middle}"
            );
            let depth = shadow_from_relative(LIGHT, at).project_point3(Vec3::ZERO).z;
            assert!((depth - 0.5).abs() < 1e-6);
        }
    }
}
