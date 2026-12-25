//! What the engine needs of a Vulkan device, and what the chosen one offers.

use std::fmt;
use vulkano::device::physical::PhysicalDevice;
use vulkano::device::DeviceFeatures;
use vulkano::Version;

pub const MIN_VULKAN: Version = Version::V1_2;

/// Enabled on every device: indirect draws with a count, and one descriptor
/// set that holds every texture (M14).
pub const REQUIRED: DeviceFeatures = DeviceFeatures {
    multi_draw_indirect: true,
    draw_indirect_count: true,
    draw_indirect_first_instance: true,
    shader_draw_parameters: true,
    runtime_descriptor_array: true,
    // For an index that is not constant but the same for the whole draw. No
    // shader compiler or validation layer notices when this one is missing.
    shader_sampled_image_array_dynamic_indexing: true,
    shader_sampled_image_array_non_uniform_indexing: true,
    descriptor_binding_partially_bound: true,
    descriptor_binding_sampled_image_update_after_bind: true,
    descriptor_binding_variable_descriptor_count: true,
    ..DeviceFeatures::empty()
};

/// Whether the engine can run on a device, or why not. `version` is
/// [`PhysicalDevice::api_version`]: what the driver and the loader both offer.
pub fn check(version: Version, supported: &DeviceFeatures) -> Result<(), String> {
    // Below 1.2 vulkano reads only some of the features, so do not list them.
    if version < MIN_VULKAN {
        return Err(format!(
            "needs Vulkan {}.{}, and the driver and the Vulkan loader offer {}.{}",
            MIN_VULKAN.major, MIN_VULKAN.minor, version.major, version.minor
        ));
    }
    if supported.contains(&REQUIRED) {
        return Ok(());
    }
    // vulkano prints the names the Vulkan specification uses.
    Err(format!("lacks {:?}", REQUIRED.difference(supported)))
}

/// The chosen device: optional features, which are detected and not enabled,
/// and the limits that differ between the devices we support.
#[derive(Clone, Debug)]
pub struct DeviceCaps {
    pub name: String,
    pub driver: String,
    /// The driver's own version. vulkano uses at most the one it knows.
    pub vulkan: Version,
    pub ray_query: bool,
    pub acceleration_structure: bool,
    pub mesh_shader: bool,
    pub sparse_binding: bool,
    /// Combined image samplers in one update-after-bind descriptor set.
    pub max_bindless_textures: u32,
    pub max_samplers: u32,
    pub max_draw_indirect_count: u32,
    pub max_storage_buffer_range: u32,
}

impl DeviceCaps {
    pub fn new(device: &PhysicalDevice) -> Self {
        let properties = device.properties();
        let features = device.supported_features();
        // One such descriptor counts as an image, as a sampler and as a
        // resource.
        let max_bindless_textures = [
            properties.max_per_stage_descriptor_update_after_bind_sampled_images,
            properties.max_descriptor_set_update_after_bind_sampled_images,
            properties.max_per_stage_descriptor_update_after_bind_samplers,
            properties.max_descriptor_set_update_after_bind_samplers,
            properties.max_per_stage_update_after_bind_resources,
        ]
        .into_iter()
        .map(|limit| limit.unwrap_or(0))
        .min()
        .unwrap_or(0);
        Self {
            name: properties.device_name.clone(),
            driver: [&properties.driver_name, &properties.driver_info]
                .into_iter()
                .flatten()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(" "),
            vulkan: properties.api_version,
            ray_query: features.ray_query,
            acceleration_structure: features.acceleration_structure,
            // vulkano sets the feature for NVIDIA's older extension too.
            mesh_shader: features.mesh_shader && device.supported_extensions().ext_mesh_shader,
            sparse_binding: features.sparse_binding,
            max_bindless_textures,
            max_samplers: properties.max_sampler_allocation_count,
            max_draw_indirect_count: properties.max_draw_indirect_count,
            max_storage_buffer_range: properties.max_storage_buffer_range,
        }
    }
}

impl fmt::Display for DeviceCaps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let has = |feature: bool| if feature { "yes" } else { "no" };
        writeln!(f, "{} ({}), Vulkan {}", self.name, self.driver, self.vulkan)?;
        writeln!(
            f,
            "  Ray query: {}, acceleration structures: {}, mesh shaders: {}, sparse binding: {}",
            has(self.ray_query),
            has(self.acceleration_structure),
            has(self.mesh_shader),
            has(self.sparse_binding)
        )?;
        write!(
            f,
            "  Limits: {} bindless textures, {} samplers, {} indirect draws per call, {} MiB per storage buffer",
            self.max_bindless_textures,
            self.max_samplers,
            self.max_draw_indirect_count,
            self.max_storage_buffer_range >> 20
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_with_the_required_features_passes() {
        assert_eq!(check(Version::V1_2, &REQUIRED), Ok(()));
        let more = DeviceFeatures {
            ray_query: true,
            ..REQUIRED
        };
        assert_eq!(check(Version::V1_3, &more), Ok(()));
    }

    #[test]
    fn missing_features_are_named() {
        let supported = DeviceFeatures {
            draw_indirect_count: false,
            descriptor_binding_partially_bound: false,
            ..REQUIRED
        };
        assert_eq!(
            check(Version::V1_3, &supported).unwrap_err(),
            "lacks [descriptorBindingPartiallyBound, drawIndirectCount]"
        );
    }

    #[test]
    fn an_old_version_is_the_only_thing_reported() {
        assert_eq!(
            check(Version::V1_1, &DeviceFeatures::empty()).unwrap_err(),
            "needs Vulkan 1.2, and the driver and the Vulkan loader offer 1.1"
        );
    }
}
