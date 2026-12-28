//! Loading the Vulkan library.

use std::sync::Arc;

use vulkano::library::LoadingError;
use vulkano::{VulkanError, VulkanLibrary};

const LOAD_TRIES: u32 = 5;
const VK_INCOMPLETE: i32 = 5;

/// `VulkanLibrary::new`, but it tries again when the loader answers
/// `VK_INCOMPLETE`. On Windows that happens at random at the start of a
/// process, and the next try works (CRU-165). The engine has its own copy
/// (`core/vulkan_context.rs`): it builds without this crate.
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

#[cfg(test)]
mod tests {
    use super::*;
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
}
