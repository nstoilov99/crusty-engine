//! The rule that cooks a texture, for the game that runs from a folder and for the pak.

use super::cook::cook;
use super::file::{Holds, Texels};
use super::picture_of;
use crate::engine::assets::asset_source::content_key;
use crate::engine::assets::import::rule::{cache_folder, cache_of};
use rules::{Cache, Rule};
use std::error::Error;
use std::path::Path;
use std::sync::Arc;

/// Another version cooks every texture again. It goes up with each change of what comes
/// out, also by another compressor.
const COOK: Rule = Rule {
    name: "texture",
    version: 1,
};
const COOKED: &str = "cooked";

/// A cooked texture: its file, and whether it had to be made for this.
pub struct Cooked {
    pub file: Vec<u8>,
    pub ran: bool,
}

/// Cooks the picture at `path` in this content folder, or takes what is kept of it.
pub fn cooked(content: &Path, path: &str, holds: Holds) -> Result<Cooked, Box<dyn Error>> {
    run(&cache_of(content), path, holds)
}

/// The same for one that was read already.
pub(super) fn cooked_of(
    content: &Path,
    path: &str,
    holds: Holds,
    picture: Arc<[u8]>,
) -> Result<Cooked, Box<dyn Error>> {
    let read = move |_: &str| Ok(Some(picture.to_vec()));
    run(
        &Cache::with_reader(cache_folder(content), read),
        path,
        holds,
    )
}

fn run(cache: &Cache, path: &str, holds: Holds) -> Result<Cooked, Box<dyn Error>> {
    let job = job(path, holds);
    let made = cache.run(
        COOK,
        &job,
        |_| true,
        |work| {
            let picture = work.read(path)?;
            let texels = picture_of(path, &picture).and_then(|picture| cook(&picture, holds));
            let texels = texels.map_err(|e| e.to_string())?;
            work.write(COOKED, texels.to_file().ok_or("it was not cooked")?);
            Ok(())
        },
    );
    let mut made = made.map_err(|e| e.to_string())?;
    let file = made.files.remove(COOKED).ok_or("nothing was made")?;
    Ok(Cooked {
        file,
        ran: made.ran,
    })
}

/// What is kept of it, if the picture is still the same.
pub(crate) fn kept(content: &Path, path: &str, holds: Holds) -> Option<Texels> {
    let mut made = cache_of(content).kept(COOK, &job(path, holds), |_| true)?;
    Texels::from_file(made.files.remove(COOKED)?).ok()
}

/// However the path is spelled, the same work.
fn job(path: &str, holds: Holds) -> String {
    format!("{}#{}", content_key(path), holds.name())
}
