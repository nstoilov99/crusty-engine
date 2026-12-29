//! `cargo xtask package <scene>`: the game without the editor and its files, as
//! a player gets them. The work is done by the program of `crates/cook`, which
//! is made with the engine; xtask is not.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::at;
use crate::project::{build_tool, root};

pub fn run(args: &[String]) -> Result<bool, String> {
    let cook = build_tool("cook", "cook", false)?;
    let mut command = Command::new(&cook);
    command.current_dir(root()).arg("package").args(args);
    let status = command
        .status()
        .map_err(|e| format!("{}: {e}", cook.display()))?;
    Ok(status.success())
}

/// A package in a folder for temporary files, where no folder above it has the
/// project's content. Removed when dropped.
pub struct Packaged {
    folder: PathBuf,
}

impl Packaged {
    /// Compiled as `cargo run` does, which takes a fraction of the time.
    pub fn make(scene: &str) -> Result<Self, String> {
        let name = format!("crusty-packaged-{}", std::process::id());
        let temporary = std::env::temp_dir();
        let real = |dir: &Path| dir.canonicalize().map_err(at(dir));
        if real(&temporary)?.starts_with(real(root())?) {
            return Err("the folder for temporary files is in the project".into());
        }
        let folder = std::path::absolute(temporary.join(name)).map_err(at(&temporary))?;
        // An error if it is there: dropping this removes it with all it holds.
        std::fs::create_dir(&folder).map_err(at(&folder))?;
        let packaged = Self { folder };
        let empty = packaged.empty_folder();
        std::fs::create_dir(&empty).map_err(at(&empty))?;
        let output = packaged.game_folder().to_string_lossy().into_owned();
        let args = [scene, "--profile", "dev", "--output", &output].map(String::from);
        match run(&args)? {
            true => Ok(packaged),
            false => Err("packaging the game failed".into()),
        }
    }

    pub fn game(&self) -> PathBuf {
        let name = format!("game{}", std::env::consts::EXE_SUFFIX);
        self.game_folder().join(name)
    }

    /// To start it in, so that it finds nothing by where it was started.
    pub fn empty_folder(&self) -> PathBuf {
        self.folder.join("empty")
    }

    fn game_folder(&self) -> PathBuf {
        self.folder.join("game")
    }
}

impl Drop for Packaged {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(Path::new(&self.folder));
    }
}
