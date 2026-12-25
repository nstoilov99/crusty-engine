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

/// Whether the engine can run on a device, or why not.
pub fn check(device: &PhysicalDevice) -> Result<(), String> {
    check_support(
        device.api_version(),
        device.properties().api_version,
        device.supported_features(),
    )
}

/// `usable` is [`PhysicalDevice::api_version`]: the driver's version, but at
/// most the newest one vulkano knows (1.3.281 for vulkano 0.35.2), and at most
/// 1.0 when the Vulkan loader is a 1.0 one.
fn check_support(
    usable: Version,
    driver: Version,
    supported: &DeviceFeatures,
) -> Result<(), String> {
    // Below 1.2 vulkano reads only some of the features, so do not list them.
    if usable < MIN_VULKAN {
        return Err(format!(
            "needs Vulkan {}.{}, usable is {}.{} (the driver offers {}.{})",
            MIN_VULKAN.major,
            MIN_VULKAN.minor,
            usable.major,
            usable.minor,
            driver.major,
            driver.minor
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
    /// The driver's own version, not the usable one that `check` looks at.
    pub vulkan: Version,
    pub ray_query: bool,
    pub acceleration_structure: bool,
    pub mesh_shader: bool,
    pub sparse_binding: bool,
    /// Upper bound for the combined image samplers of an update-after-bind
    /// set. The other sets of the pipeline layout count too, so ask
    /// `Device::descriptor_set_layout_support` about the real layout.
    pub max_bindless_textures: u32,
    pub max_samplers: u32,
    pub max_draw_indirect_count: u32,
    /// Bytes one descriptor can cover. The buffer itself may be larger.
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
            properties.max_update_after_bind_descriptors_in_all_pools,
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
            "  Limits: at most {} bindless textures, {} samplers, {} indirect draws per call, {} bytes per storage buffer descriptor",
            self.max_bindless_textures,
            self.max_samplers,
            self.max_draw_indirect_count,
            self.max_storage_buffer_range
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const V1_0: Version = Version::V1_0;
    const V1_2: Version = Version::V1_2;

    #[test]
    fn a_device_with_the_required_features_passes() {
        let more = DeviceFeatures {
            ray_query: true,
            ..REQUIRED
        };
        assert_eq!(check_support(V1_2, V1_2, &more), Ok(()));
    }

    #[test]
    fn missing_features_are_named() {
        assert_eq!(
            check_support(V1_2, V1_2, &DeviceFeatures::empty()).unwrap_err(),
            "lacks [descriptorBindingPartiallyBound, \
             descriptorBindingSampledImageUpdateAfterBind, \
             descriptorBindingVariableDescriptorCount, drawIndirectCount, \
             drawIndirectFirstInstance, multiDrawIndirect, runtimeDescriptorArray, \
             shaderDrawParameters, shaderSampledImageArrayDynamicIndexing, \
             shaderSampledImageArrayNonUniformIndexing]"
        );
        let supported = DeviceFeatures {
            draw_indirect_count: false,
            ..REQUIRED
        };
        assert_eq!(
            check_support(V1_2, V1_2, &supported).unwrap_err(),
            "lacks [drawIndirectCount]"
        );
    }

    #[test]
    fn an_old_version_is_the_only_thing_reported() {
        assert_eq!(
            check_support(V1_0, V1_2, &DeviceFeatures::empty()).unwrap_err(),
            "needs Vulkan 1.2, usable is 1.0 (the driver offers 1.2)"
        );
    }
}
