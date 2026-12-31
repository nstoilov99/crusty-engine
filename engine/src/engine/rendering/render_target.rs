//! Unified render target abstraction
//!
//! Allows the deferred renderer to output to either a swapchain image
//! (standalone build) or a texture (editor viewport, headless target).

use std::sync::Arc;
use vulkano::image::Image;

#[derive(Clone)]
pub enum RenderTarget {
    /// Direct swapchain output (standalone game)
    Swapchain { image: Arc<Image> },
    /// Offscreen texture output (editor viewport, headless target)
    Texture { image: Arc<Image> },
}

impl RenderTarget {
    pub fn image(&self) -> &Arc<Image> {
        match self {
            RenderTarget::Swapchain { image } => image,
            RenderTarget::Texture { image } => image,
        }
    }
}
