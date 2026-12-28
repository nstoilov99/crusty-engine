// Vulkan instance - entry point to Vulkan API

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use vulkano::instance::debug::{
    DebugUtilsMessageSeverity, DebugUtilsMessageType, DebugUtilsMessenger,
    DebugUtilsMessengerCallback, DebugUtilsMessengerCreateInfo,
};
use vulkano::instance::{Instance, InstanceCreateInfo, InstanceExtensions};
use vulkano::library::LoadingError;
use vulkano::{VulkanError, VulkanLibrary};

const VALIDATION_LAYER: &str = "VK_LAYER_KHRONOS_validation";

static VALIDATION_ERRORS: AtomicU32 = AtomicU32::new(0);

/// Validation errors reported since startup. Always 0 without `validate`.
/// `game_client` exits non-zero when this is not 0 at shutdown.
pub fn validation_error_count() -> u32 {
    VALIDATION_ERRORS.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct InstanceOptions {
    /// No window: enable no surface extension, so the instance is created
    /// on a machine with no display server.
    pub headless: bool,
    /// Enable `VK_LAYER_KHRONOS_validation`; every error it reports is
    /// printed and counted (see [`validation_error_count`]).
    pub validate: bool,
}

pub struct VulkanContext {
    pub instance: Arc<Instance>,
}

impl VulkanContext {
    pub fn new(
        app_name: &str,
        options: InstanceOptions,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let library = load_vulkan_library()?;

        let enabled_extensions = if options.headless {
            InstanceExtensions {
                ext_debug_utils: options.validate,
                ..InstanceExtensions::empty()
            }
        } else {
            // Enable all supported extensions (surface, win32_surface, etc.)
            *library.supported_extensions()
        };

        let mut enabled_layers = Vec::new();
        if options.validate {
            if !library
                .layer_properties()?
                .any(|layer| layer.name() == VALIDATION_LAYER)
            {
                return Err(format!(
                    "--validate needs {VALIDATION_LAYER}, which is not installed \
                     (Ubuntu: vulkan-validationlayers; Windows: the Vulkan SDK)"
                )
                .into());
            }
            if !library
                .supported_extensions_with_layers([VALIDATION_LAYER])?
                .ext_debug_utils
            {
                return Err("--validate needs VK_EXT_debug_utils".into());
            }
            enabled_layers.push(VALIDATION_LAYER.to_string());
        }

        let instance = Instance::new(
            library,
            InstanceCreateInfo {
                application_name: Some(app_name.to_string()),
                application_version: vulkano::Version::V1_0,
                engine_name: Some("Rust Engine".to_string()),
                engine_version: vulkano::Version::V1_0,
                enabled_extensions,
                enabled_layers,
                ..Default::default()
            },
        )?;

        if options.validate {
            // Never dropped: the device is destroyed after everything that
            // could own the callback, and its teardown errors must count too.
            std::mem::forget(install_validation_callback(instance.clone())?);
        }

        Ok(Self { instance })
    }
}

const LOAD_TRIES: u32 = 5;
const VK_INCOMPLETE: i32 = 5;

/// `VulkanLibrary::new`, but it tries again when the loader answers
/// `VK_INCOMPLETE`. On Windows that happens at random at the start of a
/// process, and the next try works (CRU-165). `crusty-gui` has its own
/// copy (`backend/library.rs`): the engine also builds without that crate.
pub fn load_vulkan_library() -> Result<Arc<VulkanLibrary>, LoadingError> {
    retry_incomplete(VulkanLibrary::new)
}

fn retry_incomplete<T>(
    mut load: impl FnMut() -> Result<T, LoadingError>,
) -> Result<T, LoadingError> {
    for _ in 1..LOAD_TRIES {
        match load() {
            Err(LoadingError::VulkanError(VulkanError::Unnamed(e)))
                if e.as_raw() == VK_INCOMPLETE => {}
            done => return done,
        }
    }
    load()
}

fn install_validation_callback(
    instance: Arc<Instance>,
) -> Result<DebugUtilsMessenger, Box<dyn std::error::Error>> {
    // Safety: the callback only prints and bumps a counter; it makes no
    // Vulkan call.
    let callback = unsafe {
        DebugUtilsMessengerCallback::new(|severity, _ty, data| {
            let is_error = severity.intersects(DebugUtilsMessageSeverity::ERROR);
            if is_error {
                VALIDATION_ERRORS.fetch_add(1, Ordering::Relaxed);
            }
            eprintln!(
                "vulkan validation {}: [{}] {}",
                if is_error { "ERROR" } else { "warning" },
                data.message_id_name.unwrap_or("?"),
                data.message
            );
        })
    };
    Ok(DebugUtilsMessenger::new(
        instance,
        DebugUtilsMessengerCreateInfo {
            message_severity: DebugUtilsMessageSeverity::ERROR | DebugUtilsMessageSeverity::WARNING,
            message_type: DebugUtilsMessageType::GENERAL
                | DebugUtilsMessageType::VALIDATION
                | DebugUtilsMessageType::PERFORMANCE,
            ..DebugUtilsMessengerCreateInfo::user_callback(callback)
        },
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::core::device_caps::REQUIRED;
    use crate::engine::core::{create_logical_device, select_physical_device};
    use crate::engine::rendering::common::gpu_context::skip_device_test;
    use ash::vk;

    /// What loading gives, and after how many tries, when it fails with
    /// `error` the first `failures` times.
    fn load(error: vk::Result, failures: u32) -> (bool, u32) {
        let mut tries = 0;
        let loaded = retry_incomplete(|| {
            tries += 1;
            if tries > failures {
                Ok(())
            } else {
                Err(VulkanError::from(error).into())
            }
        });
        (loaded.is_ok(), tries)
    }

    #[test]
    fn only_an_incomplete_answer_is_asked_for_again() {
        assert_eq!(load(vk::Result::INCOMPLETE, 0), (true, 1));
        assert_eq!(load(vk::Result::INCOMPLETE, 1), (true, 2));
        assert_eq!(
            load(vk::Result::INCOMPLETE, u32::MAX),
            (false, LOAD_TRIES),
            "it gives up"
        );
        assert_eq!(
            load(vk::Result::ERROR_INITIALIZATION_FAILED, 1),
            (false, 1),
            "a real error is not hidden"
        );
    }

    /// `--validate` must notice a real mistake. Needs the layer
    /// (`skip_device_test`).
    #[test]
    fn a_validation_error_is_counted() {
        let options = InstanceOptions {
            headless: true,
            validate: true,
        };
        let vulkan = match VulkanContext::new("validation test", options) {
            Ok(vulkan) => vulkan,
            Err(e) => return skip_device_test(e),
        };
        let physical_device = match select_physical_device(vulkan.instance.clone(), None) {
            Ok(device) => device,
            Err(e) => return skip_device_test(e),
        };
        let device = create_logical_device(physical_device, None)
            .expect("device")
            .device;
        assert!(device.enabled_features().contains(&REQUIRED));

        let before = validation_error_count();
        // A buffer with no usage is invalid. vulkano refuses to create one,
        // so go around its checks.
        let buffer = unsafe {
            vulkano::buffer::sys::RawBuffer::new_unchecked(
                device,
                vulkano::buffer::BufferCreateInfo {
                    size: 16,
                    ..Default::default()
                },
            )
        };
        drop(buffer);
        assert!(validation_error_count() > before);
    }
}
