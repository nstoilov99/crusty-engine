// Physical device selection - picks the best GPU

use super::device_caps;
use std::sync::Arc;
use vulkano::device::physical::{PhysicalDevice, PhysicalDeviceType};
use vulkano::instance::Instance;
use vulkano::swapchain::Surface;

/// Selects the best GPU that passes [`device_caps::check`], preferring a
/// discrete one. With a `surface` the device must have the swapchain
/// extension and a graphics queue that can present to it; without one
/// (headless) a graphics queue is enough. The error says what each device
/// lacks.
pub fn select_physical_device(
    instance: Arc<Instance>,
    surface: Option<&Arc<Surface>>,
) -> Result<Arc<PhysicalDevice>, String> {
    let devices = instance
        .enumerate_physical_devices()
        .map_err(|e| format!("Failed to enumerate devices: {}", e))?;

    let mut report = String::new();
    let mut usable = Vec::new();
    for device in devices {
        let can_draw = super::logical_device::graphics_queue_family(&device, surface).is_some()
            && (surface.is_none() || device.supported_extensions().khr_swapchain);
        let verdict = if can_draw {
            device_caps::check(&device)
        } else if surface.is_some() {
            Err("cannot present to the window".to_string())
        } else {
            Err("has no graphics queue".to_string())
        };
        let properties = device.properties();
        report += &format!("\n  - {}", properties.device_name);
        if let Err(problem) = &verdict {
            report += &format!(": {problem}");
        }
        if can_draw {
            usable.push((device.clone(), properties.device_type, verdict.is_ok()));
        }
    }
    println!("📊 Available GPUs:{report}");

    let kinds: Vec<_> = usable.iter().map(|(_, kind, ok)| (*kind, *ok)).collect();
    match choose(&kinds) {
        Some(index) => Ok(usable.swap_remove(index).0),
        None if report.is_empty() => Err("No Vulkan device found".to_string()),
        None if kinds.iter().any(|(_, ok)| *ok) => Err(format!(
            "No suitable GPU found:{report}\nA CPU device does not stand in for a GPU."
        )),
        None => Err(format!("No suitable GPU found:{report}")),
    }
}

/// The index of the device to use, given each one's type and whether it
/// passes the check. A CPU device counts only where there is no GPU: many
/// Linux desktops have one installed, and a GPU that is too old should be an
/// error, not a few frames per second.
fn choose(devices: &[(PhysicalDeviceType, bool)]) -> Option<usize> {
    // `Other` says nothing about what the device is, so it does not count.
    let has_gpu = devices.iter().any(|(kind, _)| {
        matches!(
            kind,
            PhysicalDeviceType::DiscreteGpu
                | PhysicalDeviceType::IntegratedGpu
                | PhysicalDeviceType::VirtualGpu
        )
    });
    devices
        .iter()
        .enumerate()
        .filter(|(_, (kind, ok))| *ok && (*kind != PhysicalDeviceType::Cpu || !has_gpu))
        .min_by_key(|(_, (kind, _))| match kind {
            PhysicalDeviceType::DiscreteGpu => 0,
            PhysicalDeviceType::IntegratedGpu => 1,
            _ => 2,
        })
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::choose;
    use vulkano::device::physical::PhysicalDeviceType::{
        Cpu, DiscreteGpu, IntegratedGpu, Other, VirtualGpu,
    };

    #[test]
    fn a_discrete_gpu_comes_first() {
        let devices = [(Cpu, true), (IntegratedGpu, true), (DiscreteGpu, true)];
        assert_eq!(choose(&devices), Some(2));
    }

    #[test]
    fn a_gpu_that_fails_the_check_gives_way_to_another_gpu() {
        let devices = [(DiscreteGpu, false), (IntegratedGpu, true)];
        assert_eq!(choose(&devices), Some(1));
    }

    #[test]
    fn a_cpu_device_is_used_only_without_a_gpu() {
        assert_eq!(choose(&[(Cpu, true)]), Some(0));
        assert_eq!(choose(&[(Other, false), (Cpu, true)]), Some(1));
        for gpu in [DiscreteGpu, IntegratedGpu, VirtualGpu] {
            assert_eq!(choose(&[(gpu, false), (Cpu, true)]), None);
        }
    }
}
