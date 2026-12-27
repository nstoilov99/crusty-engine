//! Abstracts where game content is loaded from.
//!
//! - **Filesystem**: used by the editor and development builds; reads loose files.
//! - **Pak**: used by shipping/release builds; reads from a single `.pak` archive.
//!
//! A global `AssetSource` is set once at startup via [`init`] and queried via
//! [`read_bytes`] / [`read_string`] / [`exists`].

use super::pak::PakReader;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static ASSET_SOURCE: OnceLock<AssetSource> = OnceLock::new();

enum AssetSource {
    Filesystem { content_root: PathBuf },
    Pak(PakReader),
}

/// Initialize the global asset source.
///
/// Call exactly once at startup before any assets are loaded.
/// In the editor or dev builds, pass the content root directory.
/// In shipping builds, pass the path to `game.pak`.
///
/// Panics if called more than once.
pub fn init_filesystem(content_root: PathBuf) {
    ASSET_SOURCE
        .set(AssetSource::Filesystem { content_root })
        .unwrap_or_else(|_| panic!("AssetSource already initialized"));
}

/// Initialize the filesystem source **if nothing has claimed it yet**.
///
/// Tests share one process, so the first one to touch an asset wins and the
/// rest must not panic for having lost the race. Production code calls
/// [`init_filesystem`], which is loud about a double init on purpose.
pub fn init_filesystem_if_unset(content_root: PathBuf) {
    let _ = ASSET_SOURCE.set(AssetSource::Filesystem { content_root });
}

pub fn init_pak(pak_path: &Path) {
    let reader = PakReader::open(pak_path)
        .unwrap_or_else(|e| panic!("Failed to open pak file {}: {}", pak_path.display(), e));
    println!(
        "Loaded pak: {} ({} files)",
        pak_path.display(),
        reader.entry_count()
    );
    ASSET_SOURCE
        .set(AssetSource::Pak(reader))
        .unwrap_or_else(|_| panic!("AssetSource already initialized"));
}

fn source() -> &'static AssetSource {
    ASSET_SOURCE
        .get()
        .expect("AssetSource not initialized — call asset_source::init_* at startup")
}

/// Read a content-relative file as raw bytes.
///
/// `relative` uses forward slashes and does NOT start with `content/`.
/// Example: `"models/Duck.glb"`, `"scenes/main.scene"`.
pub fn read_bytes(relative: &str) -> Result<Vec<u8>, std::io::Error> {
    match source() {
        AssetSource::Filesystem { content_root } => {
            let path = content_root.join(relative);
            std::fs::read(&path)
        }
        AssetSource::Pak(reader) => reader.read(relative).map(|b| b.to_vec()).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("not found in pak: {}", relative),
            )
        }),
    }
}

/// Read a content-relative file as a UTF-8 string.
pub fn read_string(relative: &str) -> Result<String, std::io::Error> {
    match source() {
        AssetSource::Filesystem { content_root } => {
            let path = content_root.join(relative);
            std::fs::read_to_string(&path)
        }
        AssetSource::Pak(reader) => reader.read_string(relative).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("not found in pak: {}", relative),
            )
        }),
    }
}

/// Check if a content-relative file exists.
pub fn exists(relative: &str) -> bool {
    match source() {
        AssetSource::Filesystem { content_root } => content_root.join(relative).exists(),
        AssetSource::Pak(reader) => reader.contains(relative),
    }
}

/// Returns the filesystem content root, if using filesystem source.
/// Used by editor-only code that needs to write files (save scene, hot-reload).
pub fn content_root_path() -> Option<PathBuf> {
    match source() {
        AssetSource::Filesystem { content_root } => Some(content_root.clone()),
        AssetSource::Pak(_) => None,
    }
}

/// Returns true if running from a pak file.
pub fn is_pak() -> bool {
    matches!(source(), AssetSource::Pak(_))
}

/// Resolve a content-relative path to an absolute filesystem path.
///
/// Only meaningful in filesystem mode; in pak mode this still returns a path
/// based on a fallback `"content"` prefix (useful for logging / error messages).
pub fn resolve(relative: &str) -> PathBuf {
    match source() {
        AssetSource::Filesystem { content_root } => content_root.join(relative),
        AssetSource::Pak(_) => PathBuf::from("content").join(relative),
    }
}

/// Extract the content-relative portion from a path.
///
/// Handles absolute paths (`C:/foo/content/models/Duck.glb` -> `models/Duck.glb`),
/// relative paths (`content/models/Duck.glb` -> `models/Duck.glb`),
/// and already-relative paths (`models/Duck.glb` -> `models/Duck.glb`).
///
/// This is a path: it keeps `.`, `..` and the case, so [`read_bytes`] and
/// [`resolve`] open the file it names. For a key to a cache or a watcher's
/// event, which two spellings of one file must share, use [`content_key`].
pub fn to_content_relative(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    if let Some(idx) = normalized.find("/content/") {
        normalized[idx + "/content/".len()..].to_string()
    } else if let Some(stripped) = normalized.strip_prefix("content/") {
        stripped.to_string()
    } else {
        normalized
    }
}

/// What a content file is known by, however its path is spelled: absolute as
/// the file watcher reports it, or relative with `..` as a material names it.
///
/// This is an identity, not a path: it resolves `.` and `..` and, on Windows,
/// lowercases, so never open a file by it. To get at the file, keep the path
/// or use [`below_content_root`].
pub fn content_key(path: &str) -> String {
    key(&below_content_root(path))
}

/// The path that [`resolve`] opens for one the file watcher reports, which
/// starts with the content root as the watcher was given it. Unlike
/// [`to_content_relative`] it cuts at that root, not at the first directory
/// named `content`.
pub fn below_content_root(path: &str) -> String {
    let root = match ASSET_SOURCE.get() {
        Some(AssetSource::Filesystem { content_root }) => content_root.to_string_lossy(),
        _ => "".into(),
    };
    below(&root, path)
}

fn below(root: &str, path: &str) -> String {
    let path = path.replace('\\', "/");
    let root = root.replace('\\', "/") + "/";
    path.strip_prefix(&root).unwrap_or(&path).to_owned()
}

fn key(path: &str) -> String {
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    let key = parts.join("/");
    // Windows opens a file whatever the case.
    if cfg!(windows) {
        key.to_lowercase()
    } else {
        key
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_has_one_key_however_its_path_is_spelled() {
        let key = |path| key(&below("c:/content/game/content", path));
        for path in [
            "textures/a.png",
            "materials/../textures/a.png",
            "./textures//a.png",
            "textures\\a.png",
            "c:\\content\\game\\content\\textures\\a.png",
        ] {
            assert_eq!(key(path), "textures/a.png", "{path}");
        }
        assert_eq!(key("../a.png"), "../a.png");
        assert_eq!(key("x/content/a.png"), "x/content/a.png");
        assert_eq!(key("A.png") == key("a.png"), cfg!(windows));
    }

    #[test]
    fn a_watchers_path_is_cut_at_the_content_root() {
        let cut = |root| below(root, &format!("{root}\\Walls\\a.png"));
        for root in ["c:/content/game/content", "c:\\game\\content", "content"] {
            assert_eq!(cut(root), "Walls/a.png", "{root}");
        }
    }
}
