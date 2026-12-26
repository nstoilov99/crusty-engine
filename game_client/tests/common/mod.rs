//! Shared by the tests that run the built client headless.

#![allow(dead_code)] // not every test binary uses every helper

pub mod project;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("game_client sits in the workspace root")
        .to_path_buf()
}

/// `Some(layer installed)` when this machine can run the client at all.
pub fn vulkan_support() -> Option<bool> {
    let found = (|| {
        let library = vulkano::VulkanLibrary::new().ok()?;
        let validation = library
            .layer_properties()
            .ok()?
            .any(|layer| layer.name() == "VK_LAYER_KHRONOS_validation");
        let instance = vulkano::instance::Instance::new(library, Default::default()).ok()?;
        instance.enumerate_physical_devices().ok()?.next()?;
        Some(validation)
    })();
    if std::env::var_os("CRUSTY_REQUIRE_GPU_TESTS").is_some() {
        assert_eq!(
            found,
            Some(true),
            "CRUSTY_REQUIRE_GPU_TESTS is set, so this machine must have a Vulkan device \
             and the validation layer"
        );
    }
    if found.is_none() {
        eprintln!("skipping: no Vulkan device on this machine");
    }
    found
}

/// The client, headless, started in the repository root with lavapipe's
/// vector width pinned as `verify` pins it.
pub fn client() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_game"));
    command
        // The content directory is found from the working directory.
        .current_dir(repo_root())
        .env("LP_NATIVE_VECTOR_WIDTH", "256")
        .arg("--headless");
    command
}

/// A fresh directory for one test's files.
pub fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    dir
}

pub fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}
