//! Copies of unsaved work, for the next start if the editor does not get to close itself.
//!
//! Each running editor has a folder of its own in [`FOLDER`] and holds a lock on a file in it.
//! The system lets go of that when the process ends, however it does. So a folder without a lock
//! is what an editor left that crashed, and two editors on one project leave each other alone.
//! In there a copy has the path of what it is of, so that it can also be taken by hand.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::project_config::PROJECT_FILE;
use super::secondary_kind::{AssetDocKind, SecondaryWindowKind};
use crate::engine::assets::import::{is_source, ImportFile};
use crate::engine::assets::AssetType;
use crate::engine::input::input_file::INPUT_FILE;
use crate::engine::scene::is_prefab;
use crate::engine::utils::atomic_file::atomic_write;

/// In the folder of the project, and not in Git.
pub const FOLDER: &str = ".autosave";
const LOCK: &str = "lock";

/// What a copy is of. Paths are those in the content folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyOf {
    /// Or of a prefab.
    Scene(String),
    /// A scene that has no file yet, by the number of its tab.
    NewScene(u32),
    /// Of a mesh it is its material slots.
    Document(SecondaryWindowKind, String),
    /// The events of the clips in this file.
    AnimEvents(String),
    ProjectSettings,
    Input,
}

impl CopyOf {
    /// Where the copy is, in the folder of its editor.
    fn place(&self) -> String {
        match self {
            Self::NewScene(tab) => format!("new/{tab}.scene"),
            Self::Document(SecondaryWindowKind::Mesh, path) => format!("content/{path}.slots"),
            Self::Scene(path) | Self::Document(_, path) => format!("content/{path}"),
            Self::AnimEvents(path) => format!("content/{path}.events"),
            Self::ProjectSettings => PROJECT_FILE.into(),
            Self::Input => format!("content/{INPUT_FILE}"),
        }
    }

    /// `None` for a file that is no copy.
    fn at(place: &str) -> Option<Self> {
        use SecondaryWindowKind as Kind;
        if place == PROJECT_FILE {
            return Some(Self::ProjectSettings);
        }
        if let Some(tab) = place.strip_prefix("new/") {
            let tab = tab.strip_suffix(".scene")?;
            return tab.parse().ok().map(Self::NewScene);
        }
        let path = place.strip_prefix("content/")?;
        if path == INPUT_FILE {
            return Some(Self::Input);
        }
        if let Some(mesh) = path.strip_suffix(".slots") {
            return Some(Self::Document(Kind::Mesh, mesh.into()));
        }
        if let Some(clips) = path.strip_suffix(".events") {
            return Some(Self::AnimEvents(clips.into()));
        }
        let kind = match AssetType::from_path(path.as_ref()) {
            AssetType::Scene | AssetType::Prefab => return Some(Self::Scene(path.into())),
            AssetType::Graph | AssetType::AnimGraph => Kind::Graph,
            AssetType::Curve => Kind::Curve,
            AssetType::BlendSpace => Kind::BlendSpace,
            AssetType::Table => Kind::Table,
            AssetType::Material => Kind::Asset(AssetDocKind::Material),
            _ => return None,
        };
        Some(Self::Document(kind, path.into()))
    }

    /// Whether its place is in the folder of its editor. `--scene` takes a file from anywhere.
    fn is_inside(&self) -> bool {
        let (Self::Scene(path) | Self::Document(_, path) | Self::AnimEvents(path)) = self else {
            return true;
        };
        let mut parts = Path::new(path).components();
        parts.all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
    }

    /// The file of the project that a save would write.
    fn original(&self) -> Option<PathBuf> {
        let path = match self {
            Self::NewScene(_) => return None,
            Self::ProjectSettings => return Some(PROJECT_FILE.into()),
            Self::Input => INPUT_FILE.into(),
            // The model itself is never written.
            Self::Document(SecondaryWindowKind::Mesh, path) => ImportFile::path(path),
            Self::AnimEvents(path) if is_source(path) => ImportFile::path(path),
            Self::Scene(path) | Self::Document(_, path) | Self::AnimEvents(path) => path.clone(),
        };
        Some(Path::new("content").join(path))
    }
}

/// As a list names it.
impl std::fmt::Display for CopyOf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Scene(path) if is_prefab(path) => write!(f, "Prefab: {path}"),
            Self::Scene(path) => write!(f, "Scene: {path}"),
            Self::NewScene(_) => f.write_str("Scene without a file"),
            Self::Document(kind, path) => {
                write!(f, "{}: {path}", kind.document_name().unwrap_or("Document"))
            }
            Self::AnimEvents(path) => write!(f, "Anim Events: {path}"),
            Self::ProjectSettings => f.write_str("Project settings"),
            Self::Input => f.write_str("Input actions"),
        }
    }
}

/// The copies that this editor keeps.
pub struct Autosave {
    root: PathBuf,
    /// Made with the first copy, and gone with the last one.
    own: Option<(PathBuf, File)>,
    /// The hash of each text, by its place.
    written: BTreeMap<String, u64>,
}

impl Autosave {
    /// `root` is the project's [`FOLDER`].
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            own: None,
            written: BTreeMap::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.written.is_empty()
    }

    /// Writes the copies that say something else than before. The error is the first one: the
    /// others are written all the same.
    pub fn write(&mut self, copies: &[(CopyOf, String)]) -> Result<(), String> {
        let mut result = Ok(());
        for (of, text) in copies {
            if !of.is_inside() {
                result = result.and(Err(format!("{of}: it is not in the content folder")));
                continue;
            }
            let mut hash = DefaultHasher::new();
            text.hash(&mut hash);
            let (place, hash) = (of.place(), hash.finish());
            if self.written.get(&place) == Some(&hash) {
                continue;
            }
            match self.write_one(&place, text) {
                Ok(()) => _ = self.written.insert(place, hash),
                Err(error) => result = result.and(Err(format!("{of}: {error}"))),
            }
        }
        result
    }

    fn write_one(&mut self, place: &str, text: &str) -> io::Result<()> {
        let folder = match &self.own {
            Some((folder, _)) => folder,
            None => &self.own.insert(new_folder(&self.root)?).0,
        };
        let file = folder.join(place);
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        atomic_write(&file, text)
    }

    /// Removes the copies of everything else: that is saved now, or closed.
    pub fn keep_only(&mut self, unsaved: &[CopyOf]) {
        // A folder without a copy is there when the first one could not be written.
        if self.own.is_none() {
            return;
        }
        let unsaved: Vec<String> = unsaved.iter().map(CopyOf::place).collect();
        let folder = self.own.as_ref().map(|(folder, _)| folder);
        self.written.retain(|place, _| {
            let stays = unsaved.contains(place);
            if let Some(folder) = folder.filter(|_| !stays) {
                let _ = fs::remove_file(folder.join(place));
            }
            stays
        });
        if self.is_empty() {
            if let Some((folder, lock)) = self.own.take() {
                remove(&folder, lock);
            }
        }
    }
}

fn new_folder(root: &Path) -> io::Result<(PathBuf, File)> {
    let folder = root.join(format!("{}-{}", seconds_now(), std::process::id()));
    fs::create_dir_all(&folder)?;
    let lock = File::create(folder.join(LOCK))?;
    // Another editor that starts now may look at it for a moment.
    lock.lock()?;
    Ok((folder, lock))
}

fn seconds_now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_secs())
}

/// Windows removes no file that is open.
fn remove(folder: &Path, lock: File) {
    drop(lock);
    let _ = fs::remove_dir_all(folder);
}

/// What an editor left that did not close itself. As long as this is there no other one is
/// offered it.
pub struct Left {
    folder: PathBuf,
    lock: File,
    pub copies: Vec<LeftCopy>,
    /// All of the folder could be read, so there are no other copies in it.
    is_whole: bool,
}

pub struct LeftCopy {
    pub of: CopyOf,
    pub file: PathBuf,
    pub written: SystemTime,
    /// Its original was written after it.
    pub is_older: bool,
}

/// All that is left in the project's [`FOLDER`].
pub fn left(root: &Path) -> Vec<Left> {
    let folders = fs::read_dir(root).into_iter().flatten().flatten();
    folders.filter_map(|entry| left_in(entry.path())).collect()
}

fn left_in(folder: PathBuf) -> Option<Left> {
    if !folder.is_dir() {
        return None;
    }
    // Somebody may have tidied up in there.
    let mut lock = File::options();
    let lock = lock.write(true).create(true).truncate(false);
    let lock = lock.open(folder.join(LOCK)).ok()?;
    lock.try_lock().ok()?;
    let mut places = Vec::new();
    let is_whole = find_files(&folder, "", &mut places).is_ok();
    places.sort();
    let copies = places.iter().filter_map(|place| {
        let of = CopyOf::at(place)?;
        let file = folder.join(place);
        let written = |file: &Path| fs::metadata(file).and_then(|it| it.modified()).ok();
        let own = written(&file).unwrap_or(UNIX_EPOCH);
        let original = of.original().and_then(|it| written(&it));
        Some(LeftCopy {
            is_older: original.is_some_and(|it| it > own),
            written: own,
            of,
            file,
        })
    });
    let copies: Vec<_> = copies.collect();
    // Without one it can be that of an editor that is about to lock it.
    (!copies.is_empty()).then_some(Left {
        folder,
        lock,
        copies,
        is_whole,
    })
}

fn find_files(folder: &Path, path: &str, places: &mut Vec<String>) -> io::Result<()> {
    let mut result = Ok(());
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let (name, kind) = (entry.file_name(), entry.file_type()?);
        // No copy: those have the names of texts.
        let Some(name) = name.to_str() else {
            continue;
        };
        if kind.is_dir() {
            let inside = find_files(&entry.path(), &format!("{path}{name}/"), places);
            result = result.and(inside);
        } else if kind.is_file() {
            places.push(format!("{path}{name}"));
        }
    }
    result
}

impl Left {
    /// Removes the copies that `is_done` is said of, and the folder with the last one.
    pub fn remove(self, is_done: impl Fn(&LeftCopy) -> bool) {
        let (done, rest): (Vec<_>, Vec<_>) = self.copies.into_iter().partition(is_done);
        if rest.is_empty() && self.is_whole {
            remove(&self.folder, self.lock);
            return;
        }
        for copy in done {
            let _ = fs::remove_file(copy.file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("autosave-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        root
    }

    fn of_all_kinds() -> Vec<CopyOf> {
        use SecondaryWindowKind as Kind;
        let document = |kind, path: &str| CopyOf::Document(kind, path.into());
        vec![
            CopyOf::Scene("scenes/a.scene".into()),
            CopyOf::Scene("a.prefab".into()),
            CopyOf::NewScene(7),
            document(Kind::Mesh, "models/a.glb"),
            document(Kind::Graph, "a.graph"),
            document(Kind::Graph, "a.subgraph"),
            document(Kind::Graph, "a.animgraph"),
            document(Kind::Curve, "a.curve"),
            document(Kind::BlendSpace, "a.blendspace"),
            document(Kind::Table, "data/a.table"),
            CopyOf::AnimEvents("models/a.glb".into()),
            CopyOf::ProjectSettings,
            CopyOf::Input,
        ]
    }

    #[test]
    fn a_place_says_what_the_copy_is_of() {
        let all = of_all_kinds();
        for of in &all {
            assert_eq!(CopyOf::at(&of.place()).as_ref(), Some(of));
        }
        let mut places: Vec<_> = all.iter().map(CopyOf::place).collect();
        places.sort();
        places.dedup();
        assert_eq!(places.len(), all.len());
        for no_copy in ["lock", "new/x.scene", "content/a.scene.12.tmp", "a.scene"] {
            assert_eq!(CopyOf::at(no_copy), None, "{no_copy}");
        }
    }

    #[test]
    fn what_an_editor_left_is_found_once_it_is_gone() {
        let root = root("left");
        let copies: Vec<_> = of_all_kinds()
            .into_iter()
            .map(|of| (of, "text".to_string()))
            .collect();
        let mut editor = Autosave::new(root.clone());
        editor.write(&copies).expect("written");
        assert!(left(&root).is_empty(), "it still runs");
        // As when it is killed: nothing of it is called any more.
        drop(editor);
        let mut found = left(&root);
        assert_eq!(found.len(), 1);
        let found = found.remove(0);
        assert_eq!(found.copies.len(), copies.len());
        for copy in &found.copies {
            assert!(copies.iter().any(|(of, _)| *of == copy.of));
            assert_eq!(fs::read_to_string(&copy.file).expect("a copy"), "text");
        }
        assert!(left(&root).is_empty(), "somebody is being asked about it");

        // One that could not be opened stays for another try.
        found.remove(|copy| copy.of != CopyOf::Input);
        let mut found = left(&root);
        let found = found.remove(0);
        assert_eq!(found.copies.len(), 1);
        found.remove(|_| true);
        assert!(left(&root).is_empty());
        assert_eq!(fs::read_dir(&root).expect("the folder").count(), 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn nothing_is_written_beside_the_folder() {
        let root = root("inside");
        let mut editor = Autosave::new(root.clone());
        for path in ["../a.scene", "scenes/../../a.scene", "/a.scene"] {
            let copy = (CopyOf::Scene(path.into()), String::new());
            assert!(editor.write(&[copy]).is_err(), "{path}");
        }
        assert!(!root.exists());
    }

    #[test]
    fn a_folder_does_not_stay_when_no_copy_could_be_written() {
        let root = root("failed");
        let mut editor = Autosave::new(root.clone());
        let copy = (CopyOf::Scene("no\0name.scene".into()), String::new());
        assert!(editor.write(&[copy]).is_err());
        assert_eq!(fs::read_dir(&root).expect("the folder").count(), 1);
        editor.keep_only(&[]);
        assert_eq!(fs::read_dir(&root).expect("the folder").count(), 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_original_is_what_a_save_writes() {
        let events = |path: &str| CopyOf::AnimEvents(path.into());
        let slots = CopyOf::Document(SecondaryWindowKind::Mesh, "a.glb".into());
        for (of, file) in [
            (slots, "content/a.glb.import"),
            (events("a.fbx"), "content/a.fbx.import"),
            (events("a.anim"), "content/a.anim"),
            (CopyOf::Scene("a.scene".into()), "content/a.scene"),
        ] {
            assert_eq!(of.original().as_deref(), Some(Path::new(file)));
        }
    }

    #[test]
    fn a_copy_goes_with_the_save_of_its_original() {
        let root = root("saved");
        let [a, b] = ["a.curve", "b.curve"]
            .map(|path| CopyOf::Document(SecondaryWindowKind::Curve, path.into()));
        let mut editor = Autosave::new(root.clone());
        editor.keep_only(&[]);
        assert!(!root.exists(), "nothing is made for nothing");
        let of = |of: &CopyOf, text: &str| (of.clone(), text.to_string());
        editor.write(&[of(&a, "1"), of(&b, "1")]).expect("written");
        let file = |of: &CopyOf| {
            let (folder, _) = editor.own.as_ref().expect("its folder");
            folder.join(of.place())
        };
        let (a_file, b_file) = (file(&a), file(&b));
        editor.write(&[of(&a, "2")]).expect("written");
        assert_eq!(fs::read_to_string(&a_file).expect("a copy"), "2");
        editor.keep_only(std::slice::from_ref(&b));
        assert!(!a_file.exists() && b_file.exists());
        // It is written again, though its text is one that was there before.
        editor.write(&[of(&a, "2")]).expect("written");
        assert!(a_file.exists());
        editor.keep_only(&[]);
        assert_eq!(fs::read_dir(&root).expect("the folder").count(), 0);
        editor.write(&[of(&a, "2")]).expect("written");
        assert_eq!(fs::read_dir(&root).expect("the folder").count(), 1);
        drop(editor);
        let _ = fs::remove_dir_all(&root);
    }
}
