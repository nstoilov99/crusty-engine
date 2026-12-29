//! `game.pak`: all files of a packaged game in one.
//!
//! Little-endian, every part at a multiple of 16 bytes:
//!
//! ```text
//! header   magic b"RPAK", version u32, then of the table: offset, size and hash (u64 each)
//! entries  the bytes of each file
//! table    the scene the game starts with (none: empty), as length u32 and UTF-8; then
//!          for each entry its path (the same way, with `/`), offset, size and hash (u64 each)
//! ```
//!
//! The hashes are FNV-1a, against damage and not against intent; that of an entry
//! is checked when it is read. A pak is made by the build that reads it, so there
//! is one version and no older one to read.
//!
//! A path is found whatever its case, as on Windows: a game made there may name
//! `duck.mesh` and have `Duck.mesh`. So two paths may not differ by case alone.

#[cfg(feature = "asset-disk")]
use super::{
    asset_source::AssetFiles,
    import::{self, ImportFile},
};
use game_shared::hash::fnv1a_64;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 4] = b"RPAK";
const VERSION: u32 = 3;
const HEADER_SIZE: usize = 32;
const ALIGNMENT: u64 = 16;

/// Where the bytes of an entry come from.
pub enum Source {
    File(PathBuf),
    Bytes(Vec<u8>),
}

/// Packs all files below a folder, as [`files_for`] finds them, with the imports of
/// its sources. Returns the size of the pak.
#[cfg(feature = "asset-disk")]
pub fn pack_directory(content_dir: &Path, output_path: &Path) -> io::Result<u64> {
    let mut files = files_for(content_dir, output_path)?;
    import_sources(content_dir, &mut files)?;
    write(output_path, &files, None)
}

/// All files below a folder, by their path in it with `/`, for a pak that goes to
/// `output` or into it. An error if that is in the folder, also through a link,
/// or has the folder in it: the next pak would hold this one, or the game that is
/// run from the project would read it.
#[cfg(feature = "asset-disk")]
pub fn files_for(content_dir: &Path, output: &Path) -> io::Result<BTreeMap<String, Source>> {
    let refused = || io::Error::other("what it packs and where it goes are in one another");
    let output = std::path::absolute(output)?;
    // Not all of it need exist yet.
    let mut above = output.ancestors();
    let (there, known) = loop {
        let dir = above.next().ok_or(io::ErrorKind::NotFound)?;
        match dir.canonicalize() {
            Ok(known) => break (dir, known),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    };
    let new = output.strip_prefix(there).map_err(io::Error::other)?;
    if new
        .components()
        .any(|part| part == std::path::Component::ParentDir)
    {
        return Err(io::Error::other(
            "it has `..` after a folder that is not there",
        ));
    }
    if known.starts_with(content_dir.canonicalize()?) {
        return Err(refused());
    }
    let mut files = BTreeMap::new();
    collect_files(content_dir, "", &mut files)?;
    if there == output {
        for source in files.values() {
            // A link that leads nowhere is an error when it is read.
            let file = match source {
                Source::File(file) => file.canonicalize(),
                Source::Bytes(_) => continue,
            };
            if file.is_ok_and(|file| file.starts_with(&known)) {
                return Err(refused());
            }
        }
    }
    Ok(files)
}

/// Puts what the game reads for a model in the place of its source, for all of them.
/// It is imported if it has to be.
#[cfg(feature = "asset-disk")]
pub fn import_sources(content: &Path, files: &mut BTreeMap<String, Source>) -> io::Result<()> {
    let folder = AssetFiles::in_folder(content);
    let sources = files.keys().filter(|path| import::is_source(path));
    for source in sources.cloned().collect::<Vec<_>>() {
        let packed = import::for_the_pak(&folder, &source);
        files.remove(&source);
        for (path, bytes) in packed.map_err(|e| io::Error::other(e.to_string()))? {
            let other = files.insert(path.clone(), Source::Bytes(bytes));
            if other.is_some() && path != ImportFile::path(&source) {
                return Err(invalid(format!("'{path}' is also what '{source}' becomes")));
            }
        }
    }
    Ok(())
}

/// Writes a pak of these entries, by their path. The game starts with
/// `start_scene`, which is one of them. Returns the size of the pak.
pub fn write(
    output_path: &Path,
    files: &BTreeMap<String, Source>,
    start_scene: Option<&str>,
) -> io::Result<u64> {
    // Under another name until it is whole: a pack that fails leaves the old pak,
    // and a game that runs from it keeps the file it opened.
    let unfinished = output_path.with_extension("pak.tmp");
    let size = write_entries(&unfinished, files, start_scene)
        .and_then(|size| std::fs::rename(&unfinished, output_path).map(|()| size));
    if size.is_err() {
        let _ = std::fs::remove_file(&unfinished);
    }
    size
}

fn write_entries(
    output_path: &Path,
    files: &BTreeMap<String, Source>,
    start_scene: Option<&str>,
) -> io::Result<u64> {
    if let Some(scene) = start_scene.filter(|scene| !files.contains_key(*scene)) {
        return Err(invalid(format!("'{scene}' is not in it")));
    }
    let mut out = BufWriter::new(File::create(output_path)?);
    // The header comes last, when the table is known.
    out.write_all(&[0; HEADER_SIZE])?;
    let mut at = HEADER_SIZE as u64;
    let mut table = Vec::new();
    write_text(&mut table, start_scene.unwrap_or_default());
    let mut keys = HashMap::new();
    for (path, source) in files {
        if let Some(other) = keys.insert(key(path), path) {
            return Err(invalid(format!("'{other}' and '{path}' are one path")));
        }
        let read;
        let data = match source {
            Source::File(file) => {
                read = std::fs::read(file)
                    .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", file.display())))?;
                &read
            }
            Source::Bytes(bytes) => bytes,
        };
        write_text(&mut table, path);
        for number in [at, data.len() as u64, fnv1a_64(data)] {
            table.extend(number.to_le_bytes());
        }
        at += write_aligned(&mut out, data)?;
    }
    let size = at + write_aligned(&mut out, &table)?;

    out.seek(SeekFrom::Start(0))?;
    out.write_all(MAGIC)?;
    out.write_all(&VERSION.to_le_bytes())?;
    for number in [at, table.len() as u64, fnv1a_64(&table)] {
        out.write_all(&number.to_le_bytes())?;
    }
    out.flush()?;
    Ok(size)
}

fn write_text(table: &mut Vec<u8>, text: &str) {
    table.extend((text.len() as u32).to_le_bytes());
    table.extend(text.as_bytes());
}

/// Writes `data` and zeros up to where the next part may begin.
fn write_aligned(out: &mut impl Write, data: &[u8]) -> io::Result<u64> {
    let size = (data.len() as u64).next_multiple_of(ALIGNMENT);
    out.write_all(data)?;
    out.write_all(&[0; ALIGNMENT as usize][..size as usize - data.len()])?;
    Ok(size)
}

#[cfg(feature = "asset-disk")]
fn collect_files(dir: &Path, prefix: &str, out: &mut BTreeMap<String, Source>) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path.file_name().and_then(|name| name.to_str());
        let name = name.ok_or_else(|| invalid(format!("{}: not UTF-8", path.display())))?;
        let relative = format!("{prefix}{name}");
        if path.is_dir() {
            collect_files(&path, &format!("{relative}/"), out)?;
        } else {
            out.insert(relative, Source::File(path));
        }
    }
    Ok(())
}

/// What a path is found by, with `\\` or `/`.
fn key(path: &str) -> String {
    super::asset_source::clean(path).to_lowercase()
}

/// An open pak. It keeps the table in memory and reads an entry when asked, from
/// as many threads as ask.
pub struct PakReader {
    file: File,
    start_scene: String,
    /// By their [`key`], with the path as it was packed.
    entries: HashMap<String, (String, Entry)>,
}

struct Entry {
    offset: u64,
    size: u64,
    hash: u64,
}

/// Whether this file is a pak, of any version.
pub fn is_pak(path: &Path) -> bool {
    let mut magic = [0; MAGIC.len()];
    let read = File::open(path).and_then(|file| read_exact_at(&file, &mut magic, 0));
    read.is_ok() && magic == *MAGIC
}

impl PakReader {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let file_size = file.metadata()?.len();
        let mut header = [0; HEADER_SIZE];
        read_exact_at(&file, &mut header, 0).map_err(|_| invalid("not a pak"))?;
        let mut header = Bytes(&header);
        if header.take(4)? != MAGIC {
            return Err(invalid("not a pak"));
        }
        let version = header.u32()?;
        if version != VERSION {
            return Err(invalid(format!(
                "a pak of version {version}, and this build reads version {VERSION}: package the game again"
            )));
        }
        let table = header.entry(HEADER_SIZE as u64..file_size)?;
        let parts = HEADER_SIZE as u64..table.offset;
        let table = read_entry(&file, &table)?;

        let mut entries = HashMap::new();
        let mut table = Bytes(&table);
        let start_scene = table.text()?.to_string();
        while !table.0.is_empty() {
            let path = table.text()?;
            let entry = (path.to_string(), table.entry(parts.clone())?);
            if entries.insert(key(path), entry).is_some() {
                return Err(invalid(format!("'{path}' is in it twice")));
            }
        }
        Ok(Self {
            file,
            start_scene,
            entries,
        })
    }

    /// The scene that the game was packaged to start with.
    pub fn start_scene(&self) -> Option<&str> {
        Some(self.start_scene.as_str()).filter(|scene| !scene.is_empty())
    }

    /// The bytes of a file, by its path below the content folder.
    pub fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let entry = self.entries.get(&key(path));
        let entry = entry.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not in the pak"));
        read_entry(&self.file, &entry?.1)
    }

    pub fn contains(&self, path: &str) -> bool {
        self.entries.contains_key(&key(path))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The paths of all files, in no order.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.entries.values().map(|(path, _)| path.as_str())
    }
}

fn read_entry(file: &File, entry: &Entry) -> io::Result<Vec<u8>> {
    let size = usize::try_from(entry.size).map_err(invalid)?;
    let mut data = Vec::new();
    data.try_reserve_exact(size).map_err(io::Error::other)?;
    data.resize(size, 0);
    read_exact_at(file, &mut data, entry.offset)?;
    if fnv1a_64(&data) != entry.hash {
        return Err(invalid("damaged: its hash is another one"));
    }
    Ok(data)
}

/// Reads from this offset, and not from the file's cursor, which the threads share.
fn read_exact_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<()> {
    #[cfg(test)]
    tests::READS.with_borrow_mut(|reads| reads.push(offset..offset + buffer.len() as u64));
    #[cfg(unix)]
    return std::os::unix::fs::FileExt::read_exact_at(file, buffer, offset);
    #[cfg(windows)]
    {
        let (mut buffer, mut offset) = (buffer, offset);
        while !buffer.is_empty() {
            let read = std::os::windows::fs::FileExt::seek_read(file, buffer, offset)?;
            if read == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            buffer = &mut buffer[read..];
            offset += read as u64;
        }
        Ok(())
    }
}

/// What is left to read of a header or a table.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, size: usize) -> io::Result<&'a [u8]> {
        let split = self.0.split_at_checked(size);
        let (taken, rest) = split.ok_or_else(|| invalid("cut off"))?;
        self.0 = rest;
        Ok(taken)
    }

    fn text(&mut self) -> io::Result<&'a str> {
        let size = self.u32()? as usize;
        std::str::from_utf8(self.take(size)?).map_err(invalid)
    }

    fn u32(&mut self) -> io::Result<u32> {
        let bytes = self.take(4)?.try_into().map_err(invalid)?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn u64(&mut self) -> io::Result<u64> {
        let bytes = self.take(8)?.try_into().map_err(invalid)?;
        Ok(u64::from_le_bytes(bytes))
    }

    /// Where a part is, which must be `within` these bytes of the file. So the
    /// size of the file bounds what a read allocates.
    fn entry(&mut self, within: Range<u64>) -> io::Result<Entry> {
        let (offset, size, hash) = (self.u64()?, self.u64()?, self.u64()?);
        let end = offset.checked_add(size);
        if end.is_none_or(|end| end > within.end) {
            return Err(invalid("cut off"));
        }
        if offset < within.start || !offset.is_multiple_of(ALIGNMENT) {
            return Err(invalid("a part where none can be"));
        }
        Ok(Entry { offset, size, hash })
    }
}

fn invalid(why: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// The parts of files that this thread has read.
        pub(super) static READS: std::cell::RefCell<Vec<Range<u64>>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    const FILES: [(&str, &[u8]); 4] = [
        ("a.txt", b"first"),
        ("empty", b""),
        ("models/b.mesh", b"sixteen bytes...and more"),
        ("z.txt", b"last"),
    ];

    /// A pak of [`FILES`], in a folder of its own.
    fn pak(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("crusty_pak_{test}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (path, data) in FILES {
            let file = dir.join("content").join(path);
            std::fs::create_dir_all(file.parent().expect("a folder")).expect("created");
            std::fs::write(file, data).expect("written");
        }
        let pak = dir.join("game.pak");
        let size = pack_directory(&dir.join("content"), &pak).expect("packed");
        assert_eq!(size, std::fs::metadata(&pak).expect("there").len());
        pak
    }

    fn remove(pak: &Path) {
        std::fs::remove_dir_all(pak.parent().expect("a folder")).expect("removed");
    }

    #[test]
    fn a_pak_gives_back_what_went_in() {
        let path = pak("round");
        let reader = PakReader::open(&path).expect("opens");
        let mut paths: Vec<_> = reader.paths().collect();
        paths.sort();
        assert_eq!(paths, FILES.map(|(path, _)| path));
        for (path, data) in FILES {
            assert_eq!(reader.read(path).expect(path), data);
            assert_eq!(reader.entries[path].1.offset % ALIGNMENT, 0);
        }
        let missing = reader.read("b.mesh").expect_err("is not there");
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        assert_eq!(
            reader
                .read("Models\\.\\B.mesh")
                .expect("however it is spelled"),
            FILES[2].1
        );
        drop(reader);
        remove(&path);
    }

    #[test]
    fn reading_an_entry_reads_only_its_bytes() {
        let path = pak("range");
        READS.take();
        let reader = PakReader::open(&path).expect("opens");
        let entry = |path: &str| &reader.entries[path].1;
        // The header and the table, which is behind the last file.
        let reads = READS.take();
        assert_eq!(reads.len(), 2, "{reads:?}");
        assert_eq!(reads[0], 0..HEADER_SIZE as u64);
        assert!(reads[1].start > entry("z.txt").offset, "{reads:?}");

        assert_eq!(reader.read("models/b.mesh").expect("reads"), FILES[2].1);
        let entry = entry("models/b.mesh");
        let reads = READS.take();
        assert_eq!(reads.len(), 1, "{reads:?}");
        assert_eq!(reads[0], entry.offset..entry.offset + entry.size);
        drop(reader);
        remove(&path);
    }

    #[test]
    fn a_pack_that_fails_leaves_the_pak_that_was_there() {
        let path = pak("again");
        let content = path.with_file_name("content");
        let before = std::fs::read(&path).expect("reads");

        let inside = pack_directory(&content, &content.join("game.pak"));
        assert!(inside.is_err(), "it would pack itself the next time");
        let files_for = |output: &str| files_for(&content, &path.with_file_name(output));
        for inside in [
            "content/new/export",
            "content/../content/export",
            #[cfg(unix)] // Windows resolves the `..` before it looks.
            "new/../content/export",
        ] {
            assert!(files_for(inside).is_err(), "{inside}");
        }
        assert!(files_for("content-export").is_ok());
        #[cfg(unix)]
        {
            let export = path.with_file_name("export");
            std::fs::create_dir(&export).expect("created");
            std::fs::write(export.join("game.pak"), "").expect("written");
            std::os::unix::fs::symlink(&export, content.join("link")).expect("linked");
            assert!(
                files_for("export").is_err(),
                "it has the last one through a link"
            );
            std::fs::remove_file(content.join("link")).expect("removed");
        }

        let twice = [("a.txt", "a.txt"), ("A.txt", "z.txt")];
        let twice = twice.map(|(path, file)| (path.into(), Source::File(content.join(file))));
        let refused =
            write(&path.with_file_name("twice.pak"), &twice.into(), None).expect_err("one path");
        assert!(refused.to_string().contains("'A.txt' and 'a.txt'"));
        assert!(
            write(&path, &BTreeMap::new(), Some("a.scene")).is_err(),
            "no such scene"
        );

        // A name that is a file to the packer, and that it cannot read.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("nowhere", content.join("broken")).expect("linked");
            let failed = pack_directory(&content, &path).expect_err("cannot read it");
            assert!(failed.to_string().contains("broken"), "{failed}");
        }
        assert_eq!(std::fs::read(&path).expect("reads"), before);
        assert!(!path.with_extension("pak.tmp").exists());
        remove(&path);
    }

    /// The hashes are right, and the table still says what cannot be.
    #[test]
    fn a_table_that_cannot_be_is_refused() {
        let path = pak("table");
        let open = |table_at: u64, entries: &[(&str, u64, u64)]| {
            let mut table = Vec::new();
            write_text(&mut table, "");
            for (path, offset, size) in entries {
                write_text(&mut table, path);
                for number in [*offset, *size, fnv1a_64(&[])] {
                    table.extend(number.to_le_bytes());
                }
            }
            let mut bytes = MAGIC.to_vec();
            bytes.extend(VERSION.to_le_bytes());
            for number in [table_at, table.len() as u64, fnv1a_64(&table)] {
                bytes.extend(number.to_le_bytes());
            }
            bytes.extend(&table);
            overwrite(&path, &bytes);
            PakReader::open(&path).map(|pak| pak.len())
        };
        assert_eq!(open(32, &[]).expect("an empty pak"), 0);
        assert!(open(0, &[]).is_err(), "the table is in the header");
        assert_eq!(open(32, &[("a", 32, 0), ("b", 32, 0)]).expect("two"), 2);
        assert!(open(32, &[("a", 32, 0), ("A", 32, 0)]).is_err(), "twice");
        assert!(open(32, &[("a", 16, 0)]).is_err(), "in the header");
        assert!(open(32, &[("a", 32, 1)]).is_err(), "in the table");
        assert!(open(32, &[("a", u64::MAX - 15, 16)]).is_err(), "no end");
        remove(&path);
    }

    /// In place, so that a reader's open file sees it.
    fn overwrite(path: &Path, bytes: &[u8]) {
        let file = File::options().write(true).truncate(true).open(path);
        file.expect("opens").write_all(bytes).expect("written");
    }

    #[test]
    fn a_damaged_pak_is_an_error_wherever_it_is_damaged() {
        let path = pak("damaged");
        let whole = std::fs::read(&path).expect("reads");
        let read_all = |bytes: &[u8]| {
            overwrite(&path, bytes);
            let reader = PakReader::open(&path)?;
            let mut files = FILES.iter();
            files.try_for_each(|(path, _)| reader.read(path).map(drop))
        };
        assert!(read_all(&whole).is_ok());
        let number = |at: usize| {
            let bytes = whole[at..at + 8].try_into().expect("8 bytes");
            u64::from_le_bytes(bytes)
        };
        let table = number(8)..number(8) + number(16);
        let reader = PakReader::open(&path).expect("opens");
        let mut parts = vec![0..HEADER_SIZE as u64, table.clone()];
        let entries = reader.entries.values();
        parts.extend(entries.map(|(_, e)| e.offset..e.offset + e.size));
        drop(reader);
        for at in 0..whole.len() {
            let mut bytes = whole.clone();
            bytes[at] ^= 0x10;
            // The zeros between two parts mean nothing.
            let matters = parts.iter().any(|part| part.contains(&(at as u64)));
            assert_eq!(read_all(&bytes).is_err(), matters, "byte {at}");
        }
        for size in 0..table.end as usize {
            assert!(read_all(&whole[..size]).is_err(), "cut off at {size}");
        }
        remove(&path);
    }

    #[test]
    fn a_pak_of_another_version_is_refused() {
        let path = pak("version");
        let mut bytes = std::fs::read(&path).expect("reads");
        bytes[4] = 1;
        overwrite(&path, &bytes);
        let refused = PakReader::open(&path).err().expect("is refused");
        assert!(refused.to_string().contains("version 1"), "{refused}");
        remove(&path);
    }
}
