//! Shared by the tests that run the built client headless.

#![allow(dead_code)] // not every test binary uses every helper

pub mod hills;
pub mod project;

use std::ffi::OsStr;
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Condvar, Mutex};
use std::{fmt, io};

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

/// An editor commits about 1.2 GB. With one per test thread, a PC with 32 threads
/// ran out of memory to commit, and a client crashes where that happens to it: in
/// the driver, in a system library or in our code (CRU-235).
pub const CLIENTS_AT_ONCE: usize = 8;

static RUNNING: Mutex<usize> = Mutex::new(0);
static ONE_ENDED: Condvar = Condvar::new();

/// One of the [`CLIENTS_AT_ONCE`] places, from when it is taken until it is dropped.
struct Place;

impl Place {
    /// Waits for a free place.
    fn take() -> Place {
        let running = RUNNING.lock().expect("nothing panics with it");
        *ONE_ENDED
            .wait_while(running, |running| *running >= CLIENTS_AT_ONCE)
            .expect("nothing panics with it") += 1;
        Place
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        *RUNNING.lock().expect("nothing panics with it") -= 1;
        ONE_ENDED.notify_one();
    }
}

/// A command that starts the client. Building it takes nothing; [`Client::output`]
/// and [`Client::spawn`] wait for one of the [`CLIENTS_AT_ONCE`] places and have
/// it until the client ends ([`Client::output`]) or the [`Running`] is dropped ([`Client::spawn`]).
pub struct Client(Command);

impl Client {
    pub fn arg(&mut self, arg: impl AsRef<OsStr>) -> &mut Client {
        self.0.arg(arg);
        self
    }

    pub fn args(&mut self, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> &mut Client {
        self.0.args(args);
        self
    }

    pub fn env(&mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> &mut Client {
        self.0.env(key, value);
        self
    }

    pub fn env_remove(&mut self, key: impl AsRef<OsStr>) -> &mut Client {
        self.0.env_remove(key);
        self
    }

    pub fn current_dir(&mut self, dir: impl AsRef<Path>) -> &mut Client {
        self.0.current_dir(dir);
        self
    }

    pub fn stdout(&mut self, cfg: impl Into<Stdio>) -> &mut Client {
        self.0.stdout(cfg);
        self
    }

    pub fn stderr(&mut self, cfg: impl Into<Stdio>) -> &mut Client {
        self.0.stderr(cfg);
        self
    }

    /// Runs the client to its end, in one of the places.
    pub fn output(&mut self) -> io::Result<Output> {
        let _place = Place::take();
        self.0.output()
    }

    /// Starts the client in one of the places, which is the [`Running`]'s until
    /// it is dropped.
    pub fn spawn(&mut self) -> io::Result<Running> {
        let place = Place::take();
        let child = self.0.spawn()?;
        Ok(Running {
            child,
            _place: place,
        })
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A started client. It has its place until it is dropped.
pub struct Running {
    child: Child,
    _place: Place,
}

impl Running {
    pub fn wait_with_output(self) -> io::Result<Output> {
        // The place goes after the wait, with the rest of `self`.
        self.child.wait_with_output()
    }
}

impl Deref for Running {
    type Target = Child;
    fn deref(&self) -> &Child {
        &self.child
    }
}

impl DerefMut for Running {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.child
    }
}

/// The client, headless, started in the repository root with lavapipe's
/// vector width pinned as `verify` pins it, and like there without anti-aliasing: with it a
/// picture depends on the frames before it. Running it waits for a place.
pub fn client() -> Client {
    let mut client = client_with_anti_aliasing();
    client.arg("--no-anti-aliasing");
    client
}

/// [`client`] with the anti-aliasing that a player gets.
pub fn client_with_anti_aliasing() -> Client {
    let mut command = Command::new(env!("CARGO_BIN_EXE_game"));
    command
        // The content directory is found from the working directory.
        .current_dir(repo_root())
        .env("LP_NATIVE_VECTOR_WIDTH", "256")
        .arg("--headless");
    Client(command)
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
