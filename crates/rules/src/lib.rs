//! Files that are made from other files, and kept until those change.
//!
//! A rule turns input files into outputs. [`Cache::run`] notes what the rule read
//! and hashes it, so the rule runs again only when one of those files or the rule
//! itself is another. The cache can be deleted at any time.
//!
//! One folder for each rule and job, which one process at a time works in:
//!
//! ```text
//! lock          held while the folder is read or written
//! record.ron    what was read, and what was made of it, each with its hash
//! <hash>        an output
//! ```
//!
//! The record is written last. A file that was cut off, or that somebody changed,
//! has not the hash that the record names, and then the rule runs again.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// A kind of work. A new version makes everything again.
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    pub name: &'static str,
    pub version: u32,
}

/// Gives an input by its name. `None` for one that is missing.
type Reader = Arc<dyn Fn(&str) -> io::Result<Option<Vec<u8>>> + Send + Sync>;

/// Keeps what is made of the files below one root.
#[derive(Clone)]
pub struct Cache {
    folder: PathBuf,
    reader: Reader,
}

/// What a rule made of its inputs.
#[derive(Debug)]
pub struct Made {
    /// The hash of every output, by its name.
    pub outputs: BTreeMap<String, u64>,
    /// The outputs that were asked for.
    pub files: BTreeMap<String, Vec<u8>>,
    /// Whether the rule had to run for it.
    pub ran: bool,
    /// The outputs that this run wrote to the disk: those that came out as they were the
    /// last time stay there.
    pub written: BTreeSet<String>,
    /// The hash of each input, as in the record.
    hashes: BTreeMap<String, Option<u64>>,
}

impl Made {
    /// The files that were read, those that are missing too.
    pub fn inputs(&self) -> impl Iterator<Item = &str> {
        self.hashes.keys().map(String::as_str)
    }
}

/// What a rule reads and writes, which is how the cache knows of it.
pub struct Work<'a> {
    reader: &'a Reader,
    /// With what the record notes of each.
    read: BTreeMap<String, (io::Result<Option<Vec<u8>>>, Option<u64>)>,
    /// Goes to the disk when the rule is done, so that one that fails leaves nothing.
    written: BTreeMap<String, Vec<u8>>,
}

#[derive(Serialize, Deserialize)]
struct Record {
    /// Whose folder it is, which the name of that does not tell.
    rule: String,
    job: String,
    version: u32,
    /// What [`noted`] gives for each file that was read.
    inputs: BTreeMap<String, Option<u64>>,
    outputs: BTreeMap<String, u64>,
}

const RECORD: &str = "record.ron";

impl Cache {
    /// A cache in `folder`, for rules that read below `root`. Each root needs a
    /// folder of its own: a record names the files it read from the root down, so
    /// two roots with the same bytes there share what was made.
    pub fn new(folder: impl Into<PathBuf>, root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self::with_reader(folder, move |path| read_if_there(&root.join(path)))
    }

    /// A cache for rules whose inputs are not files as they lie on the disk: `read`
    /// gives the bytes of one, or `None` if it is missing.
    pub fn with_reader(
        folder: impl Into<PathBuf>,
        read: impl Fn(&str) -> io::Result<Option<Vec<u8>>> + Send + Sync + 'static,
    ) -> Self {
        let (folder, reader) = (folder.into(), Arc::new(read));
        Self { folder, reader }
    }

    /// What `rule` makes for this job, with those outputs that are `wanted`. `make`
    /// runs if there is nothing, or if a file that it read is another by now. A job
    /// is anything that the rule makes one thing of, such as the path of a file.
    /// What fails is not kept.
    pub fn run(
        &self,
        rule: Rule,
        job: &str,
        wanted: impl Fn(&str) -> bool,
        make: impl FnOnce(&mut Work) -> Result<(), Error>,
    ) -> Result<Made, Error> {
        let (folder, lock) = self.open(rule, job)?;
        lock.lock().map_err(at(&folder))?;
        if let Some(made) = self.kept_in(&folder, rule, job, &wanted) {
            return Ok(made);
        }

        let mut work = Work {
            reader: &self.reader,
            read: BTreeMap::new(),
            written: BTreeMap::new(),
        };
        make(&mut work)?;
        let (mut outputs, mut written) = (BTreeMap::new(), BTreeSet::new());
        for (name, bytes) in work.written {
            let hash = fnv1a_64(&bytes);
            if read_whole(&folder, hash).is_none() {
                let file = folder.join(file_name(hash));
                fs::write(&file, bytes).map_err(at(&file))?;
                written.insert(name.clone());
            }
            outputs.insert(name, hash);
        }
        let inputs = work.read.into_iter();
        let record = Record {
            rule: rule.name.to_string(),
            job: job.to_string(),
            version: rule.version,
            inputs: inputs.map(|(path, (_, noted))| (path, noted)).collect(),
            outputs,
        };
        let text = ron::ser::to_string_pretty(&record, Default::default())?;
        let file = folder.join(RECORD);
        fs::write(&file, text).map_err(at(&file))?;
        remove_older(&folder, &record);
        let made = record.into_made(&folder, wanted);
        let made = made.ok_or_else(|| format!("{}: cannot be read", folder.display()))?;
        Ok(Made {
            ran: true,
            written,
            ..made
        })
    }

    /// What [`Self::run`] would give without running the rule. `None` too while
    /// somebody else works on this job, so it does not wait.
    pub fn kept(&self, rule: Rule, job: &str, wanted: impl Fn(&str) -> bool) -> Option<Made> {
        let (folder, lock) = self.open(rule, job).ok()?;
        lock.try_lock().ok()?;
        self.kept_in(&folder, rule, job, wanted)
    }

    /// Whether the inputs are still those that this was made of. What is in the cache by
    /// now, which somebody else may have made, does not matter.
    pub fn is_current(&self, made: &Made) -> bool {
        are_current(&made.hashes, &self.reader)
    }

    fn kept_in(
        &self,
        folder: &Path,
        rule: Rule,
        job: &str,
        wanted: impl Fn(&str) -> bool,
    ) -> Option<Made> {
        let record = read_record(folder)?;
        let is_ours = (record.rule.as_str(), record.job.as_str()) == (rule.name, job)
            && record.version == rule.version;
        if !is_ours || !are_current(&record.inputs, &self.reader) {
            return None;
        }
        record.into_made(folder, wanted)
    }

    /// Makes the rule run the next time, whether something changed or not.
    pub fn forget(&self, rule: Rule, job: &str) -> Result<(), Error> {
        let (folder, lock) = self.open(rule, job)?;
        lock.lock().map_err(at(&folder))?;
        let file = folder.join(RECORD);
        match fs::remove_file(&file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(at(&file)(e)),
            _ => Ok(()),
        }
    }

    /// The folder of a job, and the file to lock while something is done in it.
    fn open(&self, rule: Rule, job: &str) -> Result<(PathBuf, File), Error> {
        let key = fnv1a_64(format!("{}\n{job}", rule.name).as_bytes());
        let folder = self.folder.join(file_name(key));
        fs::create_dir_all(&folder).map_err(at(&folder))?;
        // Left as it is: another process may hold it.
        let mut lock = File::options();
        let lock = lock.create(true).write(true).truncate(false);
        let lock = lock.open(folder.join("lock")).map_err(at(&folder))?;
        Ok((folder, lock))
    }
}

/// Removes what an earlier run made. It does no harm if it stays.
fn remove_older(folder: &Path, record: &Record) {
    let kept = record.outputs.values().map(|hash| file_name(*hash).into());
    let kept: HashSet<OsString> = kept.collect();
    for file in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = file.file_name();
        let is_ours = name == RECORD || name == "lock";
        if !is_ours && !kept.contains(&name) {
            let _ = fs::remove_file(file.path());
        }
    }
}

fn are_current(inputs: &BTreeMap<String, Option<u64>>, reader: &Reader) -> bool {
    let mut inputs = inputs.iter();
    inputs.all(|(path, hash)| noted(&reader(path)) == *hash)
}

/// The hash of a file, or `None` if it is missing. One that cannot be read is neither, so
/// it has that of the reason.
fn noted(read: &io::Result<Option<Vec<u8>>>) -> Option<u64> {
    match read {
        Ok(bytes) => bytes.as_deref().map(fnv1a_64),
        Err(e) => Some(fnv1a_64(format!("cannot be read: {e}").as_bytes())),
    }
}

impl Record {
    /// `None` if a wanted output is not whole.
    fn into_made(self, folder: &Path, wanted: impl Fn(&str) -> bool) -> Option<Made> {
        Some(Made {
            files: self.read_outputs(folder, wanted)?,
            outputs: self.outputs,
            hashes: self.inputs,
            ran: false,
            written: BTreeSet::new(),
        })
    }

    /// The wanted outputs, if they are whole.
    fn read_outputs(
        &self,
        folder: &Path,
        wanted: impl Fn(&str) -> bool,
    ) -> Option<BTreeMap<String, Vec<u8>>> {
        let outputs = self.outputs.iter().filter(|(name, _)| wanted(name));
        outputs
            .map(|(name, hash)| Some((name.clone(), read_whole(folder, *hash)?)))
            .collect()
    }
}

impl Work<'_> {
    /// Reads a file by its path below the root, such as `models/Duck.glb`. One that
    /// cannot be read is noted too: the rule runs again when it can. A path has one
    /// spelling and stays below the root, so one with `..` in it is an error.
    pub fn read(&mut self, path: &str) -> io::Result<Vec<u8>> {
        if !is_below_the_root(path) {
            let refused = format!("'{path}' is not a path below the root");
            return Err(io::Error::new(io::ErrorKind::InvalidInput, refused));
        }
        if !self.read.contains_key(path) {
            let bytes = (self.reader)(path);
            let noted = noted(&bytes);
            self.read.insert(path.to_string(), (bytes, noted));
        }
        match &self.read[path].0 {
            Ok(Some(bytes)) => Ok(bytes.clone()),
            Ok(None) => {
                let missing = format!("'{path}' is missing");
                Err(io::Error::new(io::ErrorKind::NotFound, missing))
            }
            Err(e) => Err(io::Error::new(e.kind(), e.to_string())),
        }
    }

    /// Writes an output.
    pub fn write(&mut self, name: impl Into<String>, bytes: Vec<u8>) {
        self.written.insert(name.into(), bytes);
    }
}

/// `game_shared::world_manifest::is_below_the_root`, as with [`fnv1a_64`].
fn is_below_the_root(path: &str) -> bool {
    let is_name = |part: &str| !matches!(part, "" | "." | "..") && !part.contains(['\\', ':']);
    path.split('/').all(is_name)
}

/// An output, if it is there and nothing cut it short.
fn read_whole(folder: &Path, hash: u64) -> Option<Vec<u8>> {
    let bytes = fs::read(folder.join(file_name(hash))).ok()?;
    (fnv1a_64(&bytes) == hash).then_some(bytes)
}

fn read_record(folder: &Path) -> Option<Record> {
    ron::from_str(&fs::read_to_string(folder.join(RECORD)).ok()?).ok()
}

fn read_if_there(file: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(file) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io::Error::new(e.kind(), format!("{}: {e}", file.display()))),
    }
}

/// `game_shared::hash::fnv1a_64`, without the physics that crate brings along.
fn fnv1a_64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

fn file_name(hash: u64) -> String {
    format!("{hash:016x}")
}

fn at(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |e| format!("{}: {e}", path.display()).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const JOIN: Rule = Rule {
        name: "join",
        version: 1,
    };

    /// A folder with `files/` and a cache. Removed when dropped.
    struct Project {
        dir: PathBuf,
        ran: AtomicUsize,
    }

    impl Project {
        fn new(test: &str) -> Self {
            let name = format!("crusty_rules_{test}_{}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            fs::create_dir(&dir).expect("a folder of its own");
            fs::create_dir(dir.join("files")).expect("created");
            let ran = AtomicUsize::new(0);
            Self { dir, ran }
        }

        fn write(&self, path: &str, text: &str) {
            fs::write(self.dir.join("files").join(path), text).expect("written");
        }

        /// Joins `a.txt` with the file that its first line names.
        fn join(&self, version: u32) -> Result<String, Error> {
            let rule = Rule { version, ..JOIN };
            let cache = Cache::new(self.dir.join("cache"), self.dir.join("files"));
            let made = cache.run(
                rule,
                "a.txt",
                |name| name == "joined",
                |work| {
                    self.ran.fetch_add(1, Ordering::Relaxed);
                    let text = String::from_utf8(work.read("a.txt")?)?;
                    let other = text.lines().next().unwrap_or_default();
                    let other = work.read(other).unwrap_or_else(|_| b"nothing".to_vec());
                    let joined = [text.as_bytes(), other.as_slice()].concat();
                    work.write("joined", joined);
                    work.write("more", b"not wanted".to_vec());
                    match text.starts_with("fail") {
                        true => Err("as asked".into()),
                        false => Ok(()),
                    }
                },
            )?;
            assert!(made.outputs.keys().eq(["joined", "more"]));
            assert_eq!(made.outputs["joined"], fnv1a_64(&made.files["joined"]));
            assert!(made.inputs().any(|path| path == "a.txt"));
            assert_eq!(made.files.len(), 1);
            Ok(String::from_utf8(made.files["joined"].clone())?)
        }

        /// What it gives, and how often the rule ran for that.
        fn joined(&self) -> (String, usize) {
            let before = self.ran.load(Ordering::Relaxed);
            let joined = self.join(1).expect("joined");
            (joined, self.ran.load(Ordering::Relaxed) - before)
        }
    }

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn the_hash_is_that_of_the_game() {
        for bytes in [b"".as_slice(), b"a", b"some more bytes"] {
            assert_eq!(fnv1a_64(bytes), game_shared::hash::fnv1a_64(bytes));
        }
    }

    #[test]
    fn a_path_is_below_the_root_as_the_shared_code_has_it() {
        use game_shared::world_manifest::is_below_the_root as shared;
        for path in [
            "a/b.c", "a..b", "", "/a", "a//b", "./a", "a/../b", "a\\b", "C:a",
        ] {
            assert_eq!(is_below_the_root(path), shared(path), "{path}");
        }
    }

    #[test]
    fn a_rule_runs_when_something_it_read_changed_and_only_then() {
        let project = Project::new("changes");
        project.write("a.txt", "b.txt\n");
        project.write("other.txt", "x");
        assert_eq!(project.joined(), ("b.txt\nnothing".into(), 1));
        assert_eq!(project.joined(), ("b.txt\nnothing".into(), 0));
        // There, but no file that can be read.
        fs::create_dir(project.dir.join("files/b.txt")).expect("created");
        assert_eq!(project.joined(), ("b.txt\nnothing".into(), 1));
        project.write("a.txt", "b.txt\n\n");
        assert_eq!(project.joined(), ("b.txt\n\nnothing".into(), 1));
        assert_eq!(project.joined().1, 0);
        fs::remove_dir(project.dir.join("files/b.txt")).expect("removed");
        project.write("b.txt", "readable");
        assert_eq!(project.joined(), ("b.txt\n\nreadable".into(), 1));
        fs::remove_file(project.dir.join("files/b.txt")).expect("removed");
        project.write("a.txt", "b.txt\n");
        project.joined();
        project.write("b.txt", "now it is there");
        assert_eq!(project.joined(), ("b.txt\nnow it is there".into(), 1));
        project.write("other.txt", "y");
        assert_eq!(project.joined().1, 0);
        project.write("a.txt", "other.txt\n");
        assert_eq!(project.joined(), ("other.txt\ny".into(), 1));
        project.write("b.txt", "nobody reads it now");
        assert_eq!(project.joined().1, 0);

        assert_eq!(project.join(2).expect("joined"), "other.txt\ny");
        assert_eq!(project.joined().1, 1, "another version");
        let cache = Cache::new(project.dir.join("cache"), project.dir.join("files"));
        for _ in 0..2 {
            cache.forget(JOIN, "a.txt").expect("forgotten");
        }
        assert_eq!(project.joined(), ("other.txt\ny".into(), 1));

        fs::remove_file(project.dir.join("files/a.txt")).expect("removed");
        let missing = project.join(2).expect_err("nothing to read");
        assert!(missing.to_string().contains("a.txt"), "{missing}");
    }

    #[test]
    fn an_output_that_stays_the_same_is_not_written_again() {
        let project = Project::new("written");
        let cache = Cache::new(project.dir.join("cache"), project.dir.join("files"));
        let write = |text: &str| {
            project.write("a.txt", text);
            let made = cache.run(
                JOIN,
                "lines",
                |_| true,
                |work| {
                    let text = String::from_utf8(work.read("a.txt")?)?;
                    for (i, line) in text.lines().enumerate() {
                        work.write(i.to_string(), line.into());
                    }
                    Ok(())
                },
            );
            let made = made.expect("made");
            assert_eq!(made.files.len(), text.lines().count());
            (made.ran, made.written.into_iter().collect::<String>())
        };
        assert_eq!(write("a\nb\nc"), (true, "012".into()));
        assert_eq!(write("a\nb\nc"), (false, "".into()));
        assert_eq!(write("a\nB\nc\nd"), (true, "13".into()));
        assert_eq!(write("a\nd"), (true, "".into()));
    }

    #[test]
    fn a_file_that_cannot_be_read_says_so_each_time() {
        let project = Project::new("unreadable");
        let read = |_: &str| Err(io::Error::other("no model"));
        let cache = Cache::with_reader(project.dir.join("cache"), read);
        let made = cache.run(
            JOIN,
            "all",
            |_| true,
            |work| {
                for _ in 0..2 {
                    let error = work.read("a.txt").expect_err("unreadable");
                    assert_eq!(error.to_string(), "no model");
                }
                Ok(())
            },
        );
        assert!(made.expect("made").inputs().eq(["a.txt"]));
    }

    #[test]
    fn a_rule_reads_nothing_outside_the_root() {
        let project = Project::new("outside");
        fs::write(project.dir.join("secret.txt"), "outside").expect("written");
        project.write("a.txt", "a.txt\n");
        let cache = Cache::new(project.dir.join("cache"), project.dir.join("files"));
        let rule = Rule {
            name: "look",
            version: 1,
        };
        let absolute = project.dir.join("secret.txt");
        let outside = ["../secret.txt", "./a.txt", "x/../a.txt", "x//a.txt", ""];
        let other = ["/a.txt", "x\\a.txt", "C:a.txt", &absolute.to_string_lossy()];
        let made = cache.run(
            rule,
            "all",
            |_| true,
            |work| {
                for path in outside.into_iter().chain(other) {
                    let refused = work.read(path).expect_err(path);
                    assert_eq!(refused.kind(), io::ErrorKind::InvalidInput, "{path}");
                }
                let inside = work.read("a.txt")?;
                work.write("seen", inside);
                Ok(())
            },
        );
        assert_eq!(made.expect("made").files["seen"], b"a.txt\n");
    }

    /// As a process that was killed leaves it, or a disk that was full.
    #[test]
    fn a_damaged_cache_is_made_again() {
        let project = Project::new("damage");
        project.write("a.txt", "b.txt\n");
        let whole = project.joined().0;
        let job = fs::read_dir(project.dir.join("cache")).expect("there");
        let job = job.last().expect("one job").expect("readable").path();
        let files = || -> Vec<PathBuf> {
            let files = fs::read_dir(&job).expect("there");
            files.map(|file| file.expect("readable").path()).collect()
        };
        assert_eq!(files().len(), 4, "a lock, a record and two outputs");
        for file in files().iter().filter(|file| !file.ends_with("lock")) {
            let bytes = fs::read(file).expect("reads");
            for size in 0..bytes.len() {
                fs::write(file, &bytes[..size]).expect("written");
                assert_eq!(project.joined().0, whole, "{file:?} cut at {size}");
            }
            fs::remove_file(file).expect("removed");
            assert_eq!(project.joined().0, whole, "without {file:?}");
        }
        project.write("a.txt", "c.txt\n");
        project.joined();
        assert_eq!(files().len(), 4, "the old outputs are gone");
        let before = files();
        project.write("a.txt", "fail\n");
        project.join(1).expect_err("as asked");
        assert_eq!(files(), before, "what failed left nothing");
        project.write("a.txt", "c.txt\n");
        fs::remove_dir_all(project.dir.join("cache")).expect("removed");
        assert_eq!(project.joined(), ("c.txt\nnothing".into(), 1));
    }

    /// Each with a file of its own for the lock, as processes have.
    #[test]
    fn many_at_once_run_it_once() {
        let project = Project::new("many");
        for text in ["b.txt\n", "c.txt\n"] {
            project.write("a.txt", text);
            let before = project.ran.load(Ordering::Relaxed);
            std::thread::scope(|threads| {
                for _ in 0..8 {
                    threads.spawn(|| {
                        let joined = project.join(1).expect("joined");
                        assert_eq!(joined, format!("{text}nothing"));
                    });
                }
            });
            assert_eq!(project.ran.load(Ordering::Relaxed) - before, 1);
        }
    }
}
