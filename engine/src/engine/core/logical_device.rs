// Logical device - interface to GPU for creating resources and submitting commands

use super::device_caps::{DeviceCaps, REQUIRED};
use std::sync::Arc;
use vulkano::device::physical::PhysicalDevice;
use vulkano::device::{
    Device, DeviceCreateInfo, DeviceExtensions, DeviceFeatures, Queue, QueueCreateInfo, QueueFlags,
};
use vulkano::swapchain::Surface;

pub struct LogicalDeviceContext {
    pub device: Arc<Device>, // For creating resources
    pub queue: Arc<Queue>,   // For submitting commands
    pub caps: DeviceCaps,
}

/// The first queue family that supports graphics and, when there is a
/// `surface`, presenting to it. Device selection and device creation share
/// this rule, so a device is only chosen if it can be created.
pub(super) fn graphics_queue_family(
    physical_device: &PhysicalDevice,
    surface: Option<&Arc<Surface>>,
) -> Option<u32> {
    physical_device
        .queue_family_properties()
        .iter()
        .enumerate()
        .position(|(i, q)| {
            let has_graphics = q.queue_flags.intersects(QueueFlags::GRAPHICS);
            let has_present = surface.is_none_or(|surface| {
                physical_device
                    .surface_support(i as u32, surface)
                    .unwrap_or(false)
            });
            has_graphics && has_present
        })
        .map(|index| index as u32)
}

/// Creates logical device with queue that supports graphics + present, and
/// with the features in [`REQUIRED`].
/// With no `surface` (headless) the queue only needs graphics, and
/// `khr_swapchain` is not enabled.
pub fn create_logical_device(
    physical_device: Arc<PhysicalDevice>,
    surface: Option<&Arc<Surface>>,
) -> Result<LogicalDeviceContext, Box<dyn std::error::Error>> {
    let queue_family_index =
        graphics_queue_family(&physical_device, surface).ok_or("No suitable queue family found")?;

    let caps = DeviceCaps::new(&physical_device);
    let (device, mut queues) = Device::new(
        physical_device,
        DeviceCreateInfo {
            queue_create_infos: vec![QueueCreateInfo {
                queue_family_index,
                ..Default::default()
            }],
            enabled_extensions: DeviceExtensions {
                khr_swapchain: surface.is_some(), // Required for presenting to screen
                ..DeviceExtensions::empty()
            },
            enabled_features: DeviceFeatures {
                fill_mode_non_solid: cfg!(feature = "editor") && caps.fill_mode_non_solid,
                ..REQUIRED
            },
            ..Default::default()
        },
    )
    // `{e}` alone leaves out what went wrong.
    .map_err(|e| format!("making the Vulkan device: {e:?}"))?;

    let queue = queues.next().ok_or("No queue created")?;

    println!("✓ Selected GPU: {caps}");

    Ok(LogicalDeviceContext {
        device,
        queue,
        caps,
    })
}
