//! Where the rules that turn the project's files into what the engine reads keep their
//! results: `.cache/import`, beside the content folder.

use rules::Cache;
use std::path::{Path, PathBuf};

pub(super) fn cache_of(content: &Path) -> Cache {
    Cache::new(cache_folder(content), content)
}

pub(super) fn cache_folder(content: &Path) -> PathBuf {
    let project = content.parent().unwrap_or(Path::new(""));
    project.join(".cache/import")
}
