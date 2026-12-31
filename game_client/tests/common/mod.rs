//! Shared by the tests that run the built client headless.

#![allow(dead_code)] // not every test binary uses every helper

pub mod hills;
pub mod project;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("game_client sits in the workspace root")
        .to_path_buf()
}

/// `Some(layer installed)` when this machine can run the client at all. Where
/// device tests are required, the layer must be installed too.
pub fn vulkan_support() -> Option<bool> {
    use rust_engine::engine::core::load_vulkan_library;
    use rust_engine::engine::rendering::common::gpu_context::{
        device_tests_required, skip_device_test,
    };
    let found = (|| {
        let library = load_vulkan_library().ok()?;
        let validation = library
            .layer_properties()
            .ok()?
            .any(|layer| layer.name() == "VK_LAYER_KHRONOS_validation");
        let instance = vulkano::instance::Instance::new(library, Default::default()).ok()?;
        instance.enumerate_physical_devices().ok()?.next()?;
        Some(validation)
    })();
    match found {
        None => skip_device_test("no Vulkan device on this machine"),
        Some(false) => assert!(
            !device_tests_required(),
            "CRUSTY_REQUIRE_GPU_TESTS is set, but there is no validation layer"
        ),
        Some(true) => {}
    }
    found
}

/// Holds lavapipe to what `verify` does (`use_lavapipe`), so that it draws the
/// same on every CPU.
pub fn pin_lavapipe(command: &mut Command) -> &mut Command {
    command
        .env("GALLIUM_OVERRIDE_CPU_CAPS", "avx")
        .env_remove("LP_NATIVE_VECTOR_WIDTH")
}

/// The client, headless, started in the repository root, with lavapipe as
/// `verify` has it.
pub fn client() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_game"));
    pin_lavapipe(&mut command)
        // The content directory is found from the working directory.
        .current_dir(repo_root())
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

pub fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("writable");
    for entry in std::fs::read_dir(from).expect("a folder") {
        let entry = entry.expect("readable");
        let to = to.join(entry.file_name());
        if entry.file_type().expect("readable").is_dir() {
            copy_folder(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).expect("copied");
        }
    }
}

pub fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}
