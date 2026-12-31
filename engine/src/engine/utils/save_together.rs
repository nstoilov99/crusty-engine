//! Files of the content folder that belong together, as the sectors of a world that share their
//! edges and the scene on them. After a crash, a power cut or with a full disk there are all of
//! the new ones or all of the old ones.
//!
//! The new files are written beside the content folder first, and a list of them with their hashes
//! last: with that the save has happened. Then each is put into its place, and the list goes. If
//! that does not come to its end, whoever wants to read or write such files next has to end it.
//! On Unix each of the four steps is on the disk before the next begins. On Windows no program
//! can ask for that, and it is up to NTFS to keep their order when the power is cut.

use super::atomic_file::atomic_write;
use game_shared::hash::fnv1a_64;
use game_shared::world_manifest::is_below_the_root;
use std::collections::BTreeSet;
use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Beside the content folder. In it each content folder has one of its own, by its name.
const FOLDER: &str = ".saving";
/// How long a save waits for those who read. A cook takes far less for the heights.
const WAIT: Duration = Duration::from_secs(10);

/// As long as somebody has it, nobody saves files that belong together.
#[must_use]
pub struct NoSaves(#[allow(dead_code, reason = "it lets go when it is dropped")] Option<File>);

impl NoSaves {
    /// Of files that nobody can save, as those of a pak.
    pub fn needed() -> Self {
        Self(None)
    }
}

/// Ends a save that was cut short. To be called before such files are read, and what it gives is
/// to be kept until that is done, and no longer: the editor waits for it when it saves. Two can
/// have it, also in one program.
pub fn finish_saves(content: &Path) -> io::Result<NoSaves> {
    if !content.try_exists()? {
        return Ok(NoSaves::needed());
    }
    let place = Place::beside(content)?;
    loop {
        let lock = place.lock_to_read()?;
        if !place.list().try_exists()? {
            return Ok(NoSaves(lock));
        }
        drop(lock);
        drop(Saving::start(content)?);
    }
}

/// What became of a save. An error is that nothing was saved.
#[derive(Debug)]
#[must_use]
pub enum Saved {
    InPlace,
    /// It is safe, and not in its place yet for this reason. The next one to read or write such
    /// files puts it there.
    Later(io::Error),
}

/// As long as somebody has it, nobody else reads or saves files that belong together.
#[must_use]
pub struct Saving {
    place: Place,
    /// Lets go when it is dropped.
    _lock: File,
}

impl Saving {
    /// Waits a while for those who read such files. It ends a save that was cut short.
    pub fn start(content: &Path) -> io::Result<Self> {
        let place = Place::beside(content)?;
        let lock = place.lock_file()?;
        let end = Instant::now() + WAIT;
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                // Some network folders have no locks. There it is as it would be without them.
                Err(TryLockError::Error(e)) if e.kind() == ErrorKind::Unsupported => break,
                Err(TryLockError::WouldBlock) if Instant::now() < end => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(TryLockError::WouldBlock) => {
                    let text = format!("another program still reads {}", content.display());
                    return Err(io::Error::new(ErrorKind::WouldBlock, text));
                }
                Err(TryLockError::Error(e)) => return Err(e),
            }
        }
        place.end_save()?;
        Ok(Self { place, _lock: lock })
    }

    /// Writes all of these files or none, each with its path below the content folder.
    pub fn save(&mut self, files: &[(String, Vec<u8>)]) -> io::Result<Saved> {
        let place = &self.place;
        // The one before may still need its new files.
        place.end_save()?;
        // Whatever would stop it later is better found now.
        let mut folders = BTreeSet::new();
        for (path, _) in files {
            let file = place.target(path)?;
            match fs::OpenOptions::new().write(true).open(&file) {
                Ok(open) if open.metadata()?.permissions().readonly() => {
                    return Err(about(&file)(ErrorKind::PermissionDenied.into()));
                }
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(about(&file)(e)),
                _ => {}
            }
            folders.extend(file.parent().map(Path::to_path_buf));
        }
        for folder in folders {
            let probe = folder.join(format!("{FOLDER}.{}.tmp", std::process::id()));
            fs::create_dir_all(&folder).map_err(about(&folder))?;
            File::create_new(&probe).map_err(about(&folder))?;
            fs::remove_file(&probe)?;
        }
        fs::create_dir_all(place.files())?;
        for (i, (_, bytes)) in files.iter().enumerate() {
            atomic_write(&place.file(i), bytes)?;
        }
        sync_folder(&place.files())?;
        sync_folder(&place.folder)?;
        let entry = |(path, bytes): &(String, Vec<u8>)| (path.clone(), fnv1a_64(bytes));
        let list: List = files.iter().map(entry).collect();
        let list = ron::to_string(&list).map_err(io::Error::other)?;
        atomic_write(&place.list(), list)?;
        Ok(place
            .install()
            .map_or_else(Saved::Later, |()| Saved::InPlace))
    }
}

/// [`Saving::save`] for whoever saves once.
pub fn save_together(content: &Path, files: &[(String, Vec<u8>)]) -> io::Result<Saved> {
    Saving::start(content)?.save(files)
}

fn about(path: &Path) -> impl FnOnce(io::Error) -> io::Error + '_ {
    move |e| io::Error::new(e.kind(), format!("{}: {e}", path.display()))
}

/// Which files are in it, not what is in them. Windows keeps the order of such changes itself.
#[cfg(unix)]
fn sync_folder(folder: &Path) -> io::Result<()> {
    match File::open(folder)?.sync_all() {
        // Not every file system can.
        Err(e) if matches!(e.kind(), ErrorKind::InvalidInput | ErrorKind::Unsupported) => Ok(()),
        synced => synced.map_err(about(folder)),
    }
}

#[cfg(not(unix))]
fn sync_folder(_: &Path) -> io::Result<()> {
    Ok(())
}

/// Each file with its path below the content folder and the hash of what is to be in it.
type List = Vec<(String, u64)>;

struct Place {
    content: PathBuf,
    folder: PathBuf,
}

impl Place {
    fn beside(content: &Path) -> io::Result<Self> {
        // So that it has a name and one place, also if it is given as `.` or as a link.
        let content = fs::canonicalize(content).map_err(about(content))?;
        let name = content.file_name().unwrap_or_default();
        Ok(Self {
            folder: content.with_file_name(FOLDER).join(name),
            content,
        })
    }

    fn lock_file(&self) -> io::Result<File> {
        if !self.folder.try_exists()? {
            fs::create_dir_all(&self.folder).map_err(about(&self.folder))?;
            // It and the one around it, or a list could be lost with them.
            let around = self.folder.ancestors().skip(1).take(2);
            around.into_iter().try_for_each(sync_folder)?;
        }
        let path = self.folder.join("lock");
        let mut options = fs::OpenOptions::new();
        let options = options.read(true).write(true).create(true).truncate(false);
        options.open(&path).map_err(about(&path))
    }

    /// None where no save can be: nobody ever saved there, and this user cannot write there, or
    /// the folder has no locks.
    fn lock_to_read(&self) -> io::Result<Option<File>> {
        let lock = match self.lock_file() {
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem
                ) =>
            {
                match File::open(self.folder.join("lock")) {
                    Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
                    lock => lock?,
                }
            }
            lock => lock?,
        };
        Ok(lock.lock_shared().is_ok().then_some(lock))
    }

    fn list(&self) -> PathBuf {
        self.folder.join("list.ron")
    }

    fn files(&self) -> PathBuf {
        self.folder.join("files")
    }

    fn file(&self, i: usize) -> PathBuf {
        self.files().join(i.to_string())
    }

    /// Where a file of the list goes. The list may have come with somebody else's project.
    fn target(&self, path: &str) -> io::Result<PathBuf> {
        if !is_below_the_root(path) {
            let folder = self.content.display();
            return Err(io::Error::other(format!("'{path}' is not in {folder}")));
        }
        Ok(self.content.join(path))
    }

    fn end_save(&self) -> io::Result<()> {
        self.install().map_err(|e| {
            let list = self.list();
            let text = format!("the save before cannot be ended ({}): {e}", list.display());
            io::Error::new(e.kind(), text)
        })
    }

    /// Puts what the list names into its place, as often as it takes. Without a list there was
    /// no save, only its beginning.
    fn install(&self) -> io::Result<()> {
        let list = match fs::read_to_string(self.list()) {
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            list => Some(list.map_err(about(&self.list()))?),
        };
        if let Some(list) = list {
            self.install_all(&list)?;
        }
        // What stays is in nobody's way: the next save writes over it.
        let _ = fs::remove_dir_all(self.files());
        Ok(())
    }

    fn install_all(&self, list: &str) -> io::Result<()> {
        // The list itself is on the disk before anything that it names is replaced.
        sync_folder(&self.folder)?;
        let list: List = ron::from_str(list).map_err(io::Error::other)?;
        // Nothing is replaced before all of it is known to be whole.
        let is_whole =
            |file: &Path, hash: u64| fs::read(file).is_ok_and(|bytes| fnv1a_64(&bytes) == hash);
        let mut to_do = Vec::new();
        let (mut lost, mut are_some_new) = (None, false);
        for (i, (path, hash)) in list.iter().enumerate() {
            let file = self.target(path)?;
            let is_new = is_whole(&file, *hash);
            are_some_new |= is_new;
            if !is_new && !is_whole(&self.file(i), *hash) {
                lost = Some(path);
            }
            to_do.push((i, file, is_new));
        }
        match lost {
            Some(path) if are_some_new => {
                let text = format!("{path} is not whole, and others of that save are in place");
                return Err(io::Error::other(text));
            }
            // All is as before it.
            Some(_) => to_do.clear(),
            None => {}
        }
        let mut folders = BTreeSet::new();
        for (i, file, is_new) in &to_do {
            if !is_new {
                fs::create_dir_all(file.parent().unwrap_or(&self.content))?;
                atomic_write(file, fs::read(self.file(*i))?).map_err(about(file))?;
            }
            let above = file.ancestors().skip(1);
            folders.extend(above.take_while(|it| it.starts_with(&self.content)));
        }
        folders.into_iter().try_for_each(sync_folder)?;
        fs::remove_file(self.list())?;
        // Or an old list could come back with the files of the next save.
        sync_folder(&self.folder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project of its own, removed when dropped.
    struct Project(PathBuf);

    impl Project {
        fn new(test: &str) -> Self {
            let name = format!("crusty_save_together_{test}_{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(folder.join("content")).expect("a folder of its own");
            Self(folder)
        }

        fn content(&self) -> PathBuf {
            self.0.join("content")
        }

        fn read(&self) -> [Option<String>; 2] {
            ["a.heights", "deep/b.heights"]
                .map(|it| fs::read_to_string(self.content().join(it)).ok())
        }
    }

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn both(text: &str) -> Vec<(String, Vec<u8>)> {
        let files = ["a.heights", "deep/b.heights"];
        files.map(|path| (path.to_string(), text.into())).into()
    }

    fn place_of(project: &Project) -> Place {
        Place::beside(&project.content()).expect("it is there")
    }

    fn list_of(files: &[(String, Vec<u8>)]) -> String {
        let entry = |(path, bytes): &(String, Vec<u8>)| (path.clone(), fnv1a_64(bytes));
        ron::to_string(&files.iter().map(entry).collect::<List>()).expect("a list")
    }

    fn save(content: &Path, text: &str) {
        let saved = save_together(content, &both(text)).expect("saved");
        assert!(matches!(saved, Saved::InPlace), "{saved:?}");
    }

    fn are(text: &str) -> [Option<String>; 2] {
        [Some(text.to_string()), Some(text.to_string())]
    }

    #[test]
    fn all_files_are_written() {
        let project = Project::new("all");
        drop(finish_saves(&project.content()).expect("there is nothing"));
        for text in ["1", "2"] {
            save(&project.content(), text);
            assert_eq!(project.read(), are(text));
            assert!(!place_of(&project).files().exists());
        }
    }

    /// Cut short before each step, and then ended by the next reader.
    #[test]
    fn a_save_that_is_cut_short_is_ended_or_was_none() {
        let project = Project::new("cut");
        let content = project.content();
        save(&content, "old");
        let place = place_of(&project);
        let begin = || {
            fs::create_dir_all(place.files()).expect("made");
            for i in 0..2 {
                fs::write(place.file(i), "new").expect("written");
            }
        };
        // Before the list is there.
        begin();
        drop(finish_saves(&content).expect("nothing to end"));
        assert_eq!(project.read(), are("old"));
        save(&content, "old");

        for installed in 0..=2 {
            save(&content, "old");
            begin();
            fs::write(place.list(), list_of(&both("new"))).expect("written");
            for (path, bytes) in &both("new")[..installed] {
                fs::write(content.join(path), bytes).expect("written");
            }
            drop(finish_saves(&content).expect("ended"));
            assert_eq!(project.read(), are("new"), "{installed}");
            assert!(!place.list().exists());
        }
    }

    #[test]
    fn what_cannot_be_written_is_said_before_anything_is() {
        let project = Project::new("refused");
        let content = project.content();
        save(&content, "old");
        let file = content.join("deep/b.heights");
        fs::remove_file(&file).expect("removed");
        fs::create_dir(&file).expect("a folder in its place");
        let error = save_together(&content, &both("new")).expect_err("refused");
        assert!(error.to_string().contains("b.heights"), "{error}");
        assert_eq!(project.read(), [Some("old".into()), None]);
    }

    #[test]
    fn a_save_that_cannot_go_on_is_kept_until_it_can() {
        let project = Project::new("kept");
        let content = project.content();
        let place = place_of(&project);
        fs::create_dir_all(place.files()).expect("made");
        for i in 0..2 {
            fs::write(place.file(i), "new").expect("written");
        }
        fs::write(place.list(), list_of(&both("new"))).expect("written");
        // A file where its folder should be.
        fs::write(content.join("deep"), "").expect("written");
        for _ in 0..2 {
            let error = finish_saves(&content).err().expect("it cannot");
            assert!(error.to_string().contains("the save before"), "{error}");
            let error = save_together(&content, &both("newer")).expect_err("not saved");
            assert!(error.to_string().contains("the save before"), "{error}");
        }
        fs::remove_file(content.join("deep")).expect("removed");
        drop(finish_saves(&content).expect("ended"));
        assert_eq!(project.read(), are("new"));
    }

    /// Also not the first save of a project.
    #[test]
    fn nobody_saves_while_another_reads() {
        let project = Project::new("reads");
        let content = project.content();
        let reading = finish_saves(&content).expect("nothing to end");
        let also = finish_saves(&content).expect("two can read");
        let lock = place_of(&project).lock_file().expect("a lock");
        assert!(lock.try_lock().is_err());
        drop(reading);
        assert!(lock.try_lock().is_err());
        drop(also);
        let mut saving = Saving::start(&content).expect("nobody reads");
        assert!(lock.try_lock_shared().is_err());
        let saved = saving.save(&both("new")).expect("saved");
        assert!(matches!(saved, Saved::InPlace), "{saved:?}");
        drop(saving);
        assert!(lock.try_lock_shared().is_ok());
        assert_eq!(project.read(), are("new"));
    }

    #[test]
    fn a_list_reaches_only_its_own_content_folder() {
        let project = Project::new("own");
        let content = project.content();
        let place = place_of(&project);
        fs::create_dir_all(place.files()).expect("made");
        fs::write(place.file(0), "new").expect("written");
        let list = list_of(&[("../outside".into(), b"new".into())]);
        fs::write(place.list(), list).expect("written");
        let error = finish_saves(&content).err().expect("refused").to_string();
        assert!(
            error.contains("list.ron") && error.contains("../outside"),
            "{error}"
        );
        assert!(!project.0.join("outside").exists());

        let other = project.0.join("other");
        fs::create_dir(&other).expect("made");
        drop(finish_saves(&other).expect("it has nothing to end"));
        assert!(place.list().exists());
        let error = save_together(&other, &[("/a".into(), Vec::new())]).expect_err("refused");
        assert!(error.to_string().contains("'/a'"), "{error}");
    }

    /// One of the new files is cut off or gone.
    #[test]
    fn a_save_that_is_not_whole_changes_nothing() {
        let project = Project::new("cut_off");
        let content = project.content();
        let place = place_of(&project);
        for second in [Some("ne"), None] {
            save(&content, "old");
            fs::create_dir_all(place.files()).expect("made");
            fs::write(place.file(0), "new").expect("written");
            if let Some(second) = second {
                fs::write(place.file(1), second).expect("written");
            }
            fs::write(place.list(), list_of(&both("new"))).expect("written");
            // Not so if another of its files is in place.
            fs::write(content.join("a.heights"), "new").expect("written");
            let error = finish_saves(&content).err().expect("nobody can end it");
            assert!(error.to_string().contains("deep/b.heights"), "{error}");
            fs::write(content.join("a.heights"), "old").expect("written");
            drop(finish_saves(&content).expect("as if there was none"));
            assert_eq!(project.read(), are("old"));
            assert!(!place.list().exists());
        }
        // Gone, and in place already.
        fs::create_dir_all(place.files()).expect("made");
        fs::write(place.file(0), "new").expect("written");
        fs::write(place.list(), list_of(&both("new"))).expect("written");
        fs::write(content.join("deep/b.heights"), "new").expect("written");
        drop(finish_saves(&content).expect("ended"));
        assert_eq!(project.read(), are("new"));
    }

    /// The new files of the first are still needed then.
    #[test]
    fn a_second_save_ends_the_first() {
        let project = Project::new("second");
        let content = project.content();
        save(&content, "old");
        let mut saving = Saving::start(&content).expect("nobody reads");
        fs::create_dir_all(place_of(&project).files()).expect("made");
        for (i, (_, bytes)) in both("new").iter().enumerate() {
            fs::write(place_of(&project).file(i), bytes).expect("written");
        }
        fs::write(place_of(&project).list(), list_of(&both("new"))).expect("written");
        let one = [("a.heights".to_string(), b"newer".to_vec())];
        assert!(matches!(saving.save(&one), Ok(Saved::InPlace)));
        let is = project.read().map(|text| text.expect("there"));
        assert_eq!(is, ["newer", "new"]);
    }

    /// What each step needs is not there: nothing of a later one has happened then.
    #[test]
    fn the_steps_of_a_save_are_in_order() {
        let project = Project::new("order");
        let content = project.content();
        save(&content, "old");
        let place = place_of(&project);
        // No room for the new files.
        fs::write(place.files(), "in the way").expect("written");
        assert!(save_together(&content, &both("new")).is_err());
        assert!(!place.list().exists());
        fs::remove_file(place.files()).expect("removed");
        // None for the list.
        let mut saving = Saving::start(&content).expect("nobody reads");
        let mut unfinished = place.list();
        let ending = format!(".{}.tmp", std::process::id());
        unfinished.as_mut_os_string().push(ending);
        fs::create_dir(&unfinished).expect("made");
        assert!(saving.save(&both("new")).is_err());
        assert_eq!(project.read(), are("old"));
        fs::remove_dir(&unfinished).expect("removed");
        drop(saving);
        save(&content, "new");
    }

    #[cfg(unix)]
    #[test]
    fn a_project_that_nobody_can_write_can_be_read() {
        use std::os::unix::fs::PermissionsExt;
        let project = Project::new("read_only");
        let allow = |mode| {
            let mode = fs::Permissions::from_mode(mode);
            fs::set_permissions(&project.0, mode).expect("allowed");
        };
        allow(0o555);
        // Root can write all the same.
        let read = finish_saves(&project.content());
        allow(0o755);
        drop(read.expect("it can be read"));
        // With the lock of somebody else.
        save(&project.content(), "old");
        let lock = place_of(&project).folder.join("lock");
        fs::set_permissions(&lock, fs::Permissions::from_mode(0o444)).expect("allowed");
        let read = finish_saves(&project.content()).expect("it can be read");
        assert!(read.0.is_some());
        assert!(File::open(&lock).expect("there").try_lock().is_err());
    }
}
