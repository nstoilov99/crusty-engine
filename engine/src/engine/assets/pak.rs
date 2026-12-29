//! `game.pak`: all files of a packaged game in one.
//!
//! Little-endian, every part at a multiple of 16 bytes:
//!
//! ```text
//! header   magic b"RPAK", version u32, then of the table: offset, size and hash (u64 each)
//! entries  the bytes of each file
//! table    for each entry: path length u32, path (UTF-8, `/`), offset, size and hash (u64 each)
//! ```
//!
//! The hashes are FNV-1a, against damage and not against intent; that of an entry
//! is checked when it is read. A pak is made by the build that reads it, so there
//! is one version and no older one to read.
//!
//! A path is found whatever its case, as on Windows: a game made there may name
//! `duck.mesh` and have `Duck.mesh`. So two paths may not differ by case alone.

use game_shared::hash::fnv1a_64;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 4] = b"RPAK";
const VERSION: u32 = 2;
const HEADER_SIZE: usize = 32;
const ALIGNMENT: u64 = 16;

/// The scene that the packaged game starts with, as an entry beside its files.
pub const START_SCENE: &str = "start_scene";

/// Where the bytes of an entry come from.
pub enum Source {
    File(PathBuf),
    Bytes(Vec<u8>),
}

/// Packs all files below a folder. Returns the size of the pak.
pub fn pack_directory(content_dir: &Path, output_path: &Path) -> io::Result<u64> {
    refuse_inside(content_dir, output_path)?;
    write(output_path, &files_below(content_dir)?)
}

/// An error if the pak, or the folder it goes to, is in the folder it packs: the
/// next one would hold it.
pub fn refuse_inside(content_dir: &Path, output: &Path) -> io::Result<()> {
    let output = std::path::absolute(output)?;
    // Not all of it need exist yet. What does may be a link, or have `..` in it.
    let known = output.ancestors().find_map(|dir| dir.canonicalize().ok());
    if known.is_some_and(|dir| content_dir.canonicalize().is_ok_and(|c| dir.starts_with(c))) {
        return Err(io::Error::other("a pak cannot be in the folder it packs"));
    }
    Ok(())
}

/// Writes a pak of these entries, by their path. Returns its size.
pub fn write(output_path: &Path, files: &BTreeMap<String, Source>) -> io::Result<u64> {
    // Under another name until it is whole: a pack that fails leaves the old pak,
    // and a game that runs from it keeps the file it opened.
    let unfinished = output_path.with_extension("pak.tmp");
    let size = write_entries(&unfinished, files)
        .and_then(|size| std::fs::rename(&unfinished, output_path).map(|()| size));
    if size.is_err() {
        let _ = std::fs::remove_file(&unfinished);
    }
    size
}

fn write_entries(output_path: &Path, files: &BTreeMap<String, Source>) -> io::Result<u64> {
    let mut out = BufWriter::new(File::create(output_path)?);
    // The header comes last, when the table is known.
    out.write_all(&[0; HEADER_SIZE])?;
    let mut at = HEADER_SIZE as u64;
    let mut table = Vec::new();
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
        table.extend((path.len() as u32).to_le_bytes());
        table.extend(path.as_bytes());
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

/// All files below a folder, by their path in it with `/`.
pub fn files_below(dir: &Path) -> io::Result<BTreeMap<String, Source>> {
    let mut files = BTreeMap::new();
    collect_files(dir, "", &mut files)?;
    Ok(files)
}

/// Writes `data` and zeros up to where the next part may begin.
fn write_aligned(out: &mut impl Write, data: &[u8]) -> io::Result<u64> {
    let size = (data.len() as u64).next_multiple_of(ALIGNMENT);
    out.write_all(data)?;
    out.write_all(&[0; ALIGNMENT as usize][..size as usize - data.len()])?;
    Ok(size)
}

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
    /// By their [`key`], with the path as it was packed.
    entries: HashMap<String, (String, Entry)>,
}

struct Entry {
    offset: u64,
    size: u64,
    hash: u64,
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
        while !table.0.is_empty() {
            let size = table.u32()? as usize;
            let path = std::str::from_utf8(table.take(size)?).map_err(invalid)?;
            let entry = (path.to_string(), table.entry(parts.clone())?);
            if entries.insert(key(path), entry).is_some() {
                return Err(invalid(format!("'{path}' is in it twice")));
            }
        }
        Ok(Self { file, entries })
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
        for inside in ["content/new/export", "content/../content/export"] {
            let inside = path.with_file_name(inside);
            assert!(refuse_inside(&content, &inside).is_err(), "{inside:?}");
        }
        let beside = path.with_file_name("content-export");
        assert!(refuse_inside(&content, &beside).is_ok());

        let twice = [("a.txt", "a.txt"), ("A.txt", "z.txt")];
        let twice = twice.map(|(path, file)| (path.into(), Source::File(content.join(file))));
        let refused =
            write(&path.with_file_name("twice.pak"), &twice.into()).expect_err("one path");
        assert!(refused.to_string().contains("'A.txt' and 'a.txt'"));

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
            for (path, offset, size) in entries {
                table.extend((path.len() as u32).to_le_bytes());
                table.extend(path.as_bytes());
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
