use crate::engine::camera::view_matrix;
use crate::engine::rendering::common::GpuAllocator;
use glam::{DMat4, DVec4, Mat4, Vec3, Vec4};
use std::sync::Arc;
use vulkano::device::Device;
use vulkano::format::Format;
use vulkano::image::sampler::{
    BorderColor, Filter, Sampler, SamplerAddressMode, SamplerCreateInfo,
};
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

/// The shadow map: a layer for each cascade.
pub fn create_shadow_map(
    allocator: Arc<GpuAllocator>,
) -> Result<Arc<Image>, Box<dyn std::error::Error>> {
    let image = Image::new(
        allocator,
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format: Format::D32_SFLOAT,
            extent: [SHADOW_MAP_SIZE, SHADOW_MAP_SIZE, 1],
            array_layers: CASCADES as u32,
            usage: ImageUsage::DEPTH_STENCIL_ATTACHMENT | ImageUsage::SAMPLED,
            ..Default::default()
        },
        AllocationCreateInfo::default(),
    )?;
    Ok(image)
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

/// The boxes around the camera that the sun's shadows are drawn for, each into
/// a layer of its own.
pub const CASCADES: usize = 4;
/// Texels along each side of a layer.
pub const SHADOW_MAP_SIZE: u32 = 2048;
/// How far a cascade reaches past its box towards the sun, in metres: what is there
/// casts a shadow into the box. What is farther does not.
pub const CASTER_REACH: f32 = 1000.0;

/// In metres. A texel is three of the one before.
pub const DEFAULT_CASCADE_SIZES: [f32; CASCADES] = [40.0, 120.0, 360.0, 1080.0];

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShadowSettings {
    /// How wide the cubes around the camera are, in metres, the smallest first.
    pub cascade_sizes: [f32; CASCADES],
}

impl Default for ShadowSettings {
    fn default() -> Self {
        Self {
            cascade_sizes: DEFAULT_CASCADE_SIZES,
        }
    }
}

impl ShadowSettings {
    pub fn check(&self) -> Result<(), String> {
        let sizes = self.cascade_sizes;
        let rising = sizes.windows(2).all(|pair| pair[0] < pair[1]);
        if sizes[0] > 0.0 && rising && sizes[CASCADES - 1].is_finite() {
            return Ok(());
        }
        Err(format!(
            "the cascade sizes {sizes:?} must rise from above 0"
        ))
    }
}

/// One of the [`CASCADES`], for a frame.
#[derive(Clone, Copy, Debug)]
pub struct Cascade {
    /// Camera-relative position to the clip space of its layer. That space goes
    /// [`CASTER_REACH`] past the box.
    pub clip_from_relative: Mat4,
    /// From that clip space to texels from the middle of the box: `clip * xyz`, and
    /// `w` more in depth. The box ends at 1 in clip space, so `x` and `y` are half the
    /// map's width, the same for every cascade.
    pub texels_from_clip: Vec4,
    /// How wide a texel is, in metres.
    pub texel: f32,
}

#[cfg(test)]
impl Cascade {
    /// Where a point is, in texels from the middle of the box.
    pub(crate) fn texels_from_middle(&self, relative: Vec3) -> Vec3 {
        let clip = self.clip_from_relative.project_point3(relative);
        clip * self.texels_from_clip.truncate() + Vec3::Z * self.texels_from_clip.w
    }
}

/// What is up in the shadow maps of light that falls along `direction`, when nothing
/// says how that will move.
pub fn shadow_up(direction: Vec3) -> Vec3 {
    if direction.normalize().z.abs() > 0.99 {
        Vec3::Y
    } else {
        Vec3::Z
    }
}

/// The cascades for light that falls along `direction`, with `up` in the maps, which
/// must not be along the light.
///
/// A box follows the camera in whole texels of a grid that is anchored at the
/// world's origin, across the light and along it. So shadows stand still while the
/// camera moves.
pub fn cascades_around(
    direction: Vec3,
    up: Vec3,
    camera_position: Vec3,
    settings: &ShadowSettings,
) -> [Cascade; CASCADES] {
    let direction = direction.normalize();
    // Looks along the light. In f64: this is where the camera's distance from
    // the origin cancels out.
    let light = view_matrix(Vec3::ZERO, direction, up).as_dmat4();
    let camera = light.transform_point3(camera_position.as_dvec3());
    settings.cascade_sizes.map(|size| {
        let half = f64::from(size) / 2.0;
        let texel = f64::from(size) / f64::from(SHADOW_MAP_SIZE);
        let past_texel = camera - (camera / texel).round() * texel;
        let box_from_relative = DMat4::from_translation(past_texel) * light;
        let near = -half - f64::from(CASTER_REACH);
        let clip_from_box = DMat4::orthographic_rh(-half, half, -half, half, near, half);
        // The clip space's depth goes from 0 at `near` to 1 at `half`.
        let texels_from_clip = DVec4::new(half, half, half - near, near) / texel;
        Cascade {
            clip_from_relative: (clip_from_box * box_from_relative).as_mat4(),
            texels_from_clip: texels_from_clip.as_vec4(),
            texel: texel as f32,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIGHT: Vec3 = Vec3::new(0.48, 0.36, -0.8);

    /// In texels of each cascade, from the middle of its box.
    fn texels(world: Vec3, camera: Vec3) -> [Vec3; CASCADES] {
        cascades_around(LIGHT, Vec3::Z, camera, &ShadowSettings::default())
            .map(|cascade| cascade.texels_from_middle(world - camera))
    }

    #[test]
    fn a_moving_camera_shifts_the_map_by_whole_texels() {
        for start in [Vec3::ZERO, Vec3::new(4000.0, 4000.0, 20.0)] {
            let world = start + Vec3::new(2.0, 3.0, 0.5);
            let still = texels(world, start);
            for step in 1..100 {
                let camera = start + Vec3::new(-0.037, 0.071, 0.013) * step as f32;
                for (moved, still) in texels(world, camera).iter().zip(still) {
                    let shift = *moved - still;
                    let off = (shift - shift.round()).abs();
                    assert!(off.max_element() < 0.015, "{camera}: {shift}");
                }
            }
        }
    }

    #[test]
    fn the_camera_is_in_the_middle_wherever_it_is() {
        for at in [Vec3::ZERO, Vec3::new(4000.0, 4000.0, 20.0)] {
            for middle in texels(at, at) {
                assert!(middle.abs().max_element() <= 0.51, "{middle}");
            }
        }
    }

    /// A minute of a sky's day turns the map a little, at noon as well.
    #[test]
    fn the_map_does_not_flip_when_the_sun_passes_overhead() {
        use crate::engine::ecs::components::Sky;
        use crate::engine::rendering::rendering_3d::Atmosphere;
        let air = Atmosphere::new(&Sky::default());
        let map = |minute: i32| {
            let hour = 12.0 + minute as f32 / 60.0;
            let sky = Sky {
                hour,
                tilt: 0.0,
                ..Sky::default()
            };
            let light = air.light(&sky, Vec3::ONE);
            let settings = ShadowSettings::default();
            cascades_around(-light.path.to_sun, light.path.axis, Vec3::ZERO, &settings)[0]
                .texels_from_middle(Vec3::new(10.0, 5.0, 0.0))
        };
        for minute in -30..30 {
            let moved = (map(minute + 1) - map(minute)).truncate().length();
            // Of 572 from the middle: 0.25 degrees are 2.5.
            assert!(moved < 4.0, "{minute}: {moved}");
        }
    }

    #[test]
    fn sizes_that_do_not_rise_are_refused() {
        let check = |cascade_sizes| ShadowSettings { cascade_sizes }.check();
        assert_eq!(ShadowSettings::default().check(), Ok(()));
        for wrong in [
            [0.0, 1.0, 2.0, 3.0],
            [1.0, 1.0, 2.0, 3.0],
            [1.0, 2.0, f32::NAN, 3.0],
            [1.0, 2.0, 3.0, f32::INFINITY],
        ] {
            assert!(check(wrong).is_err(), "{wrong:?}");
        }
    }
}
