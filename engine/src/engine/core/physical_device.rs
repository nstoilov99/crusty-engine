// Physical device selection - picks the best GPU

use std::sync::Arc;
use vulkano::device::physical::PhysicalDevice;
use vulkano::device::DeviceExtensions;
use vulkano::instance::Instance;
use vulkano::swapchain::Surface;

/// Selects best GPU, preferring a discrete one. With a `surface` the device
/// must have the swapchain extension and a graphics queue that can present
/// to it; without one (headless) a graphics queue is enough.
pub fn select_physical_device(
    instance: Arc<Instance>,
    surface: Option<&Arc<Surface>>,
) -> Result<Arc<PhysicalDevice>, String> {
    let devices: Vec<_> = instance
        .enumerate_physical_devices()
        .map_err(|e| format!("Failed to enumerate devices: {}", e))?
        .collect();

    println!("📊 Available GPUs:");
    for device in &devices {
        let props = device.properties();
        println!("  - {}", props.device_name);
    }

    let device = devices
        .into_iter()
        .filter(|d| super::logical_device::graphics_queue_family(d, surface).is_some())
        .filter(|d| {
            // Must support swapchain extension, unless nothing is presented
            surface.is_none()
                || d.supported_extensions().contains(&DeviceExtensions {
                    khr_swapchain: true,
                    ..DeviceExtensions::empty()
                })
        })
        .min_by_key(|d| {
            // Prefer discrete GPU over integrated
            match d.properties().device_type {
                vulkano::device::physical::PhysicalDeviceType::DiscreteGpu => 0,
                vulkano::device::physical::PhysicalDeviceType::IntegratedGpu => 1,
                _ => 2,
            }
        })
        .ok_or("No suitable GPU found")?;

    let props = device.properties();
    println!("✓ Selected GPU: {}", props.device_name);

    Ok(device)
}
