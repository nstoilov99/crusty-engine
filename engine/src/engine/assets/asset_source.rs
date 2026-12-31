//! Where the game's files are read from: the `content` folder, or the one
//! `game.pak` of a packaged game.
//!
//! Set once at startup with [`init_game`] or [`init_filesystem`]. Whatever loads
//! an asset at run time reads it here, by its path below `content`, or a
//! packaged game cannot find it. So the folder's own path is only given out
//! with the feature `asset-disk`, which the editor and the tools turn on.

use super::pak::PakReader;
use crate::engine::utils::save_together::{self, NoSaves};
use content_format::Content;
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;
#[cfg(feature = "asset-disk")]
use std::{
    collections::BTreeMap,
    sync::{Arc, RwLock},
};

/// The project's settings, beside its `content` folder. A pak has one of this name
/// at its top, with only what the game reads of it.
pub const PROJECT_FILE: &str = "project.ron";
/// Its kind in a pak. Each reader takes other fields of it.
pub const PROJECT_KIND: &str = "project";

static ASSET_SOURCE: OnceLock<AssetSource> = OnceLock::new();

/// What was read and is not in the pak.
static MISSING: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

enum AssetSource {
    Filesystem { content_root: PathBuf },
    Pak(PakReader),
}

/// Read from this folder.
///
/// Panics if a source has been set already.
pub fn init_filesystem(content_root: PathBuf) {
    set(AssetSource::Filesystem { content_root });
}

/// Initialize the filesystem source **if nothing has claimed it yet**.
///
/// Tests share one process, so the first one to touch an asset wins and the
/// rest must not panic for having lost the race. Production code calls
/// [`init_filesystem`], which is loud about a double init on purpose.
pub fn init_filesystem_if_unset(content_root: PathBuf) {
    let _ = ASSET_SOURCE.set(AssetSource::Filesystem { content_root });
}

/// Read from `game.pak`, beside the program or in the current folder, or from
/// the `content` folder if there is none.
///
/// Panics if a source has been set already.
pub fn init_game() -> io::Result<()> {
    let Some(path) = beside_program_or_here("game.pak").find(|path| path.is_file()) else {
        let root = find_content_root();
        println!("Using content dir: {}", root.display());
        init_filesystem(root);
        return Ok(());
    };
    let pak = PakReader::open(&path)
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    println!("Using pak: {} ({} files)", path.display(), pak.len());
    set(AssetSource::Pak(pak));
    Ok(())
}

/// Where the game's files may be, the better place first.
fn beside_program_or_here(name: &str) -> impl Iterator<Item = PathBuf> {
    let program = std::env::current_exe().ok();
    let beside = program.and_then(|program| Some(program.parent()?.join(name)));
    let here = std::env::current_dir().map(|dir| dir.join(name));
    beside.into_iter().chain(here)
}

fn set(source: AssetSource) {
    let set = ASSET_SOURCE.set(source);
    assert!(set.is_ok(), "AssetSource already initialized");
}

fn source() -> &'static AssetSource {
    ASSET_SOURCE
        .get()
        .expect("AssetSource not initialized — call asset_source::init_* at startup")
}

/// Read a content-relative file as raw bytes.
///
/// `relative` does NOT start with `content/`.
/// Example: `"models/Duck.glb"`, `"scenes/main.scene"`.
pub fn read_bytes(relative: &str) -> io::Result<Vec<u8>> {
    AssetFiles::game().read_bytes(relative)
}

/// Reads a content-relative file of either form.
pub fn read_content<T: Content>(relative: &str) -> Result<T, String> {
    AssetFiles::game().read_content(relative)
}

/// To be called before reading files that belong together, as a world and its heights: see
/// [`save_together::finish_saves`]. A pak has none that are half saved.
pub fn finish_saves() -> io::Result<NoSaves> {
    AssetFiles::game().finish_saves()
}

/// Check if a content-relative file exists.
pub fn exists(relative: &str) -> bool {
    AssetFiles::game().exists(relative)
}

/// The scene that the game was packaged to start with. `None` for a folder.
pub fn start_scene() -> Option<&'static str> {
    match source() {
        AssetSource::Filesystem { .. } => None,
        AssetSource::Pak(pak) => pak.start_scene(),
    }
}

/// The fields of `T` in the project's [`PROJECT_FILE`], which may say more; the
/// default if there is none. A pak without one is a mistake that
/// [`missing_from_pak`] tells.
pub fn read_project<T: serde::de::DeserializeOwned + Default>() -> Result<T, String> {
    let file = match source() {
        AssetSource::Filesystem { content_root } => {
            std::fs::read(content_root.with_file_name(PROJECT_FILE))
        }
        AssetSource::Pak(_) => read_bytes(PROJECT_FILE),
    };
    match file {
        Ok(file) => {
            content_format::read_as(PROJECT_KIND, &file).map_err(|e| format!("{PROJECT_FILE}: {e}"))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(format!("{PROJECT_FILE}: {e}")),
    }
}

/// The paths that were read and are not in the pak, in order. Asking whether
/// one [`exists`] does not count. Empty for a folder.
pub fn missing_from_pak() -> Vec<String> {
    missing().iter().cloned().collect()
}

#[cfg(feature = "asset-disk")]
type MadeFiles = Arc<BTreeMap<String, Vec<u8>>>;

/// Files that were made of others, by the folder that they stand for and their names. In
/// memory, because another process may make them anew on the disk while the game reads.
#[cfg(feature = "asset-disk")]
static MADE: RwLock<BTreeMap<String, MadeFiles>> = RwLock::new(BTreeMap::new());

/// From now on the game reads these files as those of `folder`, which is below the
/// content folder. They go before files with the same names that are there, for all that
/// [`AssetFiles::game`] and the functions here read. [`AssetFiles::in_folder`] still gives
/// what is on the disk.
#[cfg(feature = "asset-disk")]
pub fn use_made(folder: &str, files: Arc<BTreeMap<String, Vec<u8>>>) {
    let mut made = MADE.write().unwrap_or_else(|e| e.into_inner());
    made.insert(clean(folder), files);
}

/// What `get` makes of the file, if it is one that [`use_made`] was given.
#[cfg(feature = "asset-disk")]
fn of_made<T>(relative: &str, get: impl Fn(&Vec<u8>) -> T) -> Option<T> {
    let made = MADE.read().unwrap_or_else(|e| e.into_inner());
    if made.is_empty() {
        return None;
    }
    let path = clean(relative);
    let (folder, name) = path.rsplit_once('/')?;
    made.get(folder)?.get(name).map(get)
}

#[cfg(not(feature = "asset-disk"))]
fn of_made<T>(_: &str, _: impl Fn(&Vec<u8>) -> T) -> Option<T> {
    None
}

fn missing() -> std::sync::MutexGuard<'static, BTreeSet<String>> {
    MISSING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where a loader reads from: the game's own files, or a folder that a test, a
/// tool or the editor names.
#[derive(Clone, Debug)]
pub struct AssetFiles {
    folder: Option<PathBuf>,
}

/// Where some files are.
enum Place<'a> {
    Folder(&'a Path),
    Pak(&'static PakReader),
}

impl AssetFiles {
    /// The files of the running game, from the source set at startup.
    pub fn game() -> Self {
        Self { folder: None }
    }

    /// The files in this folder.
    #[cfg(feature = "asset-disk")]
    pub fn in_folder(folder: impl Into<PathBuf>) -> Self {
        let folder = Some(folder.into());
        Self { folder }
    }

    /// The folder they are in. `None` for those of a pak.
    #[cfg(feature = "asset-disk")]
    pub fn folder(&self) -> Option<PathBuf> {
        self.folder.clone().or_else(content_root_path)
    }

    /// [`finish_saves`] for these.
    pub fn finish_saves(&self) -> io::Result<NoSaves> {
        match self.place() {
            Place::Folder(folder) => save_together::finish_saves(folder),
            Place::Pak(_) => Ok(NoSaves::needed()),
        }
    }

    fn place(&self) -> Place<'_> {
        match &self.folder {
            Some(folder) => Place::Folder(folder),
            None => match source() {
                AssetSource::Filesystem { content_root } => Place::Folder(content_root),
                AssetSource::Pak(pak) => Place::Pak(pak),
            },
        }
    }

    fn made<T>(&self, relative: &str, get: impl Fn(&Vec<u8>) -> T) -> Option<T> {
        self.folder.is_none().then(|| of_made(relative, get))?
    }

    pub fn exists(&self, relative: &str) -> bool {
        match self.place() {
            Place::Folder(folder) => {
                self.made(relative, |_| ()).is_some() || below_folder(folder, relative).exists()
            }
            Place::Pak(pak) => pak.contains(relative),
        }
    }

    /// When a file on the disk was written and its size, which differ once it has another
    /// content. `None` for one that is not there, and in a pak, where none changes.
    pub fn stamp(&self, relative: &str) -> Option<(SystemTime, u64)> {
        let Place::Folder(folder) = self.place() else {
            return None;
        };
        let file = below_folder(folder, relative).metadata().ok()?;
        Some((file.modified().ok()?, file.len()))
    }

    pub(super) fn is_pak(&self) -> bool {
        matches!(self.place(), Place::Pak(_))
    }

    /// Read a file by its path below the content folder. An error names it.
    pub fn read_bytes(&self, relative: &str) -> io::Result<Vec<u8>> {
        let read = match self.place() {
            Place::Folder(folder) => match self.made(relative, Vec::clone) {
                Some(bytes) => Ok(bytes),
                None => std::fs::read(below_folder(folder, relative)),
            },
            Place::Pak(pak) => pak.read(relative).inspect_err(|e| {
                if e.kind() == io::ErrorKind::NotFound {
                    missing().insert(relative.to_string());
                }
            }),
        };
        read.map_err(|e| io::Error::new(e.kind(), format!("'{relative}': {e}")))
    }

    /// Reads a file of either form.
    pub fn read_content<T: Content>(&self, relative: &str) -> Result<T, String> {
        let file = self.read_bytes(relative).map_err(|e| e.to_string())?;
        content_format::read(&file)
    }
}

/// The file on disk, on every system also for a path with `\\` in it.
pub(crate) fn below_folder(folder: &Path, relative: &str) -> PathBuf {
    folder.join(relative.replace('\\', "/"))
}

fn find_content_root() -> PathBuf {
    let found = beside_program_or_here("content").find(|dir| dir.is_dir());
    found.unwrap_or_else(|| PathBuf::from("content"))
}

/// Where the `content` folder is: beside the program, else in the current folder.
/// For a program that has no source yet. Later, [`content_root_path`] is the
/// folder that the game reads.
#[cfg(feature = "asset-disk")]
pub fn content_folder_on_disk() -> PathBuf {
    find_content_root()
}

/// The folder that the source reads. `None` for a pak.
#[cfg(feature = "asset-disk")]
pub fn content_root_path() -> Option<PathBuf> {
    match source() {
        AssetSource::Filesystem { content_root } => Some(content_root.clone()),
        AssetSource::Pak(_) => None,
    }
}

/// The file on disk that has this content-relative path; for a pak only a name
/// for a message.
#[cfg(feature = "asset-disk")]
pub fn resolve(relative: &str) -> PathBuf {
    let root = content_root_path().unwrap_or_else(|| "content".into());
    below_folder(&root, relative)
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

/// A path as the content names it, also on Windows.
pub fn with_slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// The last part of a path that has `/` in it.
pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `base.ext`, or the first of `base_1.ext`, `base_2.ext` and so on that is not taken.
pub fn free_file_name(base: &str, ext: &str, is_taken: impl Fn(&str) -> bool) -> String {
    let mut name = format!("{base}.{ext}");
    let mut next = 1;
    while is_taken(&name) {
        name = format!("{base}_{next}.{ext}");
        next += 1;
    }
    name
}

/// A filename without an extension for something with this name: in lower case, and with
/// underscores for spaces.
pub fn filename_of(name: &str) -> String {
    let same = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let name: String = name
        .chars()
        .map(|c| if same(c) { c.to_ascii_lowercase() } else { '_' })
        .collect();
    match name.is_empty() {
        true => "untitled".into(),
        false => name,
    }
}

/// What somebody typed for a file in a certain folder, which can be in one below that. `None`
/// while it is blank or leads out of the folder.
pub fn name_in_folder(typed: &str) -> Option<&str> {
    let name = typed.trim();
    let mut parts = name.split(['/', '\\']);
    let file = parts.next_back()?;
    // `..` leads out of the folder, also with the dots and spaces after it
    // that Windows drops.
    let inside = parts.all(|part| part == "." || !part.ends_with(['.', ' ']));
    (inside && !file.is_empty()).then_some(name)
}

/// What the content folder itself is called wherever the user reads it.
pub const CONTENT_NAME: &str = "Content";

/// A folder below the content folder as a field shows it. The content folder has its name:
/// nobody understands an empty field or a dot.
pub fn folder_shown(folder: &str) -> String {
    match folder {
        "" => CONTENT_NAME.into(),
        folder => folder.replace('\\', "/"),
    }
}

/// A folder below the content folder as somebody typed it, `models/trees` or
/// `Content/models/trees`, which is empty for the content folder itself. `None` for one that
/// is somewhere else.
pub fn folder_in_content(typed: &str) -> Option<String> {
    let typed = typed.trim().replace('\\', "/");
    if typed.starts_with('/') || typed.contains(':') {
        return None;
    }
    let parts = typed.split('/').filter(|part| !matches!(*part, "" | "."));
    let mut parts: Vec<&str> = parts.collect();
    let has_name = |part: &&str| part.eq_ignore_ascii_case(CONTENT_NAME);
    if parts.first().is_some_and(has_name) {
        parts.remove(0);
    }
    let inside = parts.iter().all(|part| !part.ends_with(['.', ' ']));
    inside.then(|| parts.join("/"))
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

/// The one name of a file below `content`: `/` between folders, whatever system
/// wrote the path, and no `.` or `..` as far as it can be.
///
/// The ids of entities that have none in their scene file are computed from it.
/// Another result for a scene's path would give them others, and what refers to
/// them would find nobody.
pub fn clean(path: &str) -> String {
    let path = path.replace('\\', "/");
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
    parts.join("/")
}

/// `name` in the folder that the file `path` is in.
#[cfg(feature = "asset-disk")]
pub(crate) fn beside(path: &str, name: &str) -> String {
    match path.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/{name}"),
        None => name.to_string(),
    }
}

/// `Duck` of `models/Duck.glb`.
pub(crate) fn stem(path: &str) -> &str {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

fn key(path: &str) -> String {
    let key = clean(path);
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
    fn a_typed_folder_is_in_the_content_folder_or_none() {
        for (typed, folder) in [
            ("", Some("")),
            (".", Some("")),
            ("Content", Some("")),
            ("content/models", Some("models")),
            (" models/ ", Some("models")),
            ("models\\trees", Some("models/trees")),
            ("../other", None),
            ("models/..", None),
            ("/home/me", None),
            ("C:/me", None),
        ] {
            assert_eq!(folder_in_content(typed).as_deref(), folder, "{typed:?}");
        }
    }

    #[test]
    fn a_file_has_one_name() {
        for path in [
            "curves/a.curve",
            "./curves/a.curve",
            "curves/./a.curve",
            "curves/../curves//a.curve",
            "curves\\a.curve",
        ] {
            assert_eq!(clean(path), "curves/a.curve", "{path}");
        }
        assert_eq!(clean(""), "");
    }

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
