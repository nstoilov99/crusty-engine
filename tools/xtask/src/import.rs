//! `cargo xtask import-anim <source> <folder>`: a model file for its clips alone, which
//! the editor's import dialog does too.

use std::path::Path;

use crate::at;
use crate::project::cook;

pub fn run(args: &[String]) -> Result<bool, String> {
    // The program runs in the project's folder.
    let mut args = args.to_vec();
    if let Some(source) = args.first_mut() {
        let full = std::path::absolute(&*source).map_err(at(Path::new(source)))?;
        *source = full.to_string_lossy().into_owned();
    }
    cook("import-anim", &args)
}
