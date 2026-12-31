//! `cargo xtask big-world`: makes the world of M16's gate in cargo's target directory. The
//! work is done by the program of `tools/big_world`, which is made with the engine; xtask
//! is not.

use std::path::PathBuf;
use std::process::Command;

use crate::at;
use crate::project::{build_tool, root, target_dir};

pub fn run(args: &[String]) -> Result<bool, String> {
    let program = build_tool("big_world", "big_world", false)?;
    let mut command = Command::new(&program);
    command
        .arg(target_dir(root())?.join("big-world"))
        .args(args);
    let status = command.status().map_err(at(&program))?;
    Ok(status.success())
}

/// Makes the small one, if it is not there, and gives its folder.
pub fn small() -> Result<PathBuf, String> {
    if !run(&["--cells", "32", "--no-pak"].map(String::from))? {
        return Err("making the small world failed".into());
    }
    Ok(target_dir(root())?.join("big-world/32"))
}
