//! `cargo xtask big-world`: makes the world of M16's gate in cargo's target directory. The
//! work is done by the program of `tools/big_world`, which is made with the engine; xtask
//! is not.

use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;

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

/// Makes one with a pak, and gives the folder of that.
pub fn packaged(args: &[&str]) -> Result<PathBuf, String> {
    let folder = match args {
        [] => "128",
        ["--painted"] => "128-painted",
        ["--village"] => "16-village",
        _ => return Err(format!("no big world is made with {args:?}")),
    };
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    if !run(&args)? {
        return Err("making the big world failed".into());
    }
    let worlds = target_dir(root())?.join("big-world");
    Ok(worlds.join(folder).join("game"))
}

/// The small ones that a scenario can be about.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub enum Small {
    /// The middle of the large one.
    Smooth,
    /// With bumps on it, which the ground of far away has not.
    Rough,
    /// With four materials on its ground.
    Painted,
}

/// Makes it, if it is not there, and gives its folder.
pub fn small(world: Small) -> Result<PathBuf, String> {
    let (args, folder) = match world {
        Small::Smooth => (vec!["--cells", "32", "--no-pak"], "big-world/32"),
        Small::Rough => (
            vec!["--cells", "32", "--no-pak", "--rough"],
            "big-world/32-rough",
        ),
        Small::Painted => (
            vec!["--cells", "32", "--no-pak", "--painted"],
            "big-world/32-painted",
        ),
    };
    let args: Vec<String> = args.into_iter().map(String::from).collect();
    if !run(&args)? {
        return Err("making the small world failed".into());
    }
    Ok(target_dir(root())?.join(folder))
}
