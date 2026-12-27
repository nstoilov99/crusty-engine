//! GPU bootstrap: instance/device/swapchain creation.
//!
//! `Renderer` is intentionally thin — it owns the Vulkan bootstrap
//! (`GpuContext`: device, queue, allocators) and the window swapchain
//! (`SwapchainState`), plus the editor/game camera state that call sites
//! mutate on the main thread. All actual rendering happens on the render
//! thread (`DeferredRenderer` via `RenderThread`); the legacy immediate-mode
//! `render_*` methods were removed in Refactor Checkpoint #6.

use crate::engine::camera::Camera3D;
use crate::engine::core::swapchain::{
    create_swapchain, create_swapchain_with_present_mode, SwapchainPresentModePreference,
};
use crate::engine::core::{
    create_logical_device, select_physical_device, InstanceOptions, LogicalDeviceContext,
    VulkanContext,
};
use std::sync::Arc;
use vulkano::image::Image;
use vulkano::swapchain::{Surface, Swapchain};
use winit::window::Window;

/// Swapchain and associated resources (transferred to the render thread at
/// startup; the main thread keeps this copy for recreation bookkeeping).
pub struct SwapchainState {
    pub swapchain: Arc<Swapchain>,
    pub images: Vec<Arc<Image>>,
    pub surface: Arc<Surface>,
    pub recreate_swapchain: bool,
}

pub struct Renderer {
    #[allow(dead_code)] // Kept alive for Vulkan instance lifetime
    instance: Arc<vulkano::instance::Instance>,
    pub gpu: Arc<super::gpu_context::GpuContext>,
    /// `None` in headless mode: there is no window to present to.
    pub swapchain_state: Option<SwapchainState>,
    pub camera_3d: Camera3D,
}

impl Renderer {
    pub fn new(window: Arc<Window>) -> Result<Self, Box<dyn std::error::Error>> {
        Self::new_with_present_mode(window, SwapchainPresentModePreference::Default, false)
    }

    /// No window, surface or swapchain: the device needs only a graphics
    /// queue, and frames go to an offscreen image `size` pixels large.
    pub fn new_headless(
        size: [u32; 2],
        validate: bool,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let vulkan_context = VulkanContext::new(
            "Rust Engine",
            InstanceOptions {
                headless: true,
                validate,
            },
        )?;
        let physical_device = select_physical_device(vulkan_context.instance.clone(), None)?;
        let device_context = create_logical_device(physical_device, None)?;
        Ok(Self::assemble(
            vulkan_context,
            device_context,
            None,
            [size[0] as f32, size[1] as f32],
        ))
    }

    pub fn new_with_present_mode(
        window: Arc<Window>,
        present_mode_preference: SwapchainPresentModePreference,
        validate: bool,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let vulkan_context = VulkanContext::new(
            "Rust Engine",
            InstanceOptions {
                headless: false,
                validate,
            },
        )?;

        let surface = Surface::from_window(vulkan_context.instance.clone(), window.clone())?;

        let physical_device =
            select_physical_device(vulkan_context.instance.clone(), Some(&surface))?;
        let device_context = create_logical_device(physical_device, Some(&surface))?;
        let (swapchain, images) = if matches!(
            present_mode_preference,
            SwapchainPresentModePreference::Default
        ) {
            create_swapchain(device_context.device.clone(), surface.clone())?
        } else {
            create_swapchain_with_present_mode(
                device_context.device.clone(),
                surface.clone(),
                present_mode_preference,
            )?
        };

        let window_size = window.inner_size();
        Ok(Self::assemble(
            vulkan_context,
            device_context,
            Some(SwapchainState {
                swapchain,
                images,
                surface,
                recreate_swapchain: false,
            }),
            [window_size.width as f32, window_size.height as f32],
        ))
    }

    fn assemble(
        vulkan_context: VulkanContext,
        device_context: LogicalDeviceContext,
        swapchain_state: Option<SwapchainState>,
        size: [f32; 2],
    ) -> Self {
        Self {
            instance: vulkan_context.instance,
            gpu: Arc::new(super::gpu_context::GpuContext::new(device_context)),
            swapchain_state,
            camera_3d: Camera3D::new(size[0], size[1]),
        }
    }

    /// The window swapchain; an error in headless mode, which has none.
    pub fn swapchain_mut(&mut self) -> Result<&mut SwapchainState, &'static str> {
        self.swapchain_state
            .as_mut()
            .ok_or("no swapchain: the renderer is headless")
    }
}
