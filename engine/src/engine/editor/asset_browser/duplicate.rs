//! Duplicate a source with its import settings. A name collision must
//! never overwrite another file, even between choosing and writing.
use crate::engine::assets::{asset_source::with_slashes, import::ImportFile};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

fn sidecar(path: &Path) -> PathBuf {
    ImportFile::path(&with_slashes(path)).into()
}

fn copy_new(from: &Path, to: &Path) -> io::Result<()> {
    let mut source = File::open(from)?;
    let mut dest = File::create_new(to)?;
    if let Err(e) = io::copy(&mut source, &mut dest) {
        drop(dest);
        let _ = fs::remove_file(to);
        return Err(e);
    }
    Ok(())
}

pub(crate) struct Duplicate {
    source: PathBuf,
    pub path: PathBuf,
}

impl Duplicate {
    pub fn make(root: &Path, path: &Path) -> io::Result<Self> {
        // Legacy assets keep their complete type suffix, e.g. .scene.ron.
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let base = name.strip_suffix(".ron").unwrap_or(&name);
        let stem = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
        let ext = &name[stem.len()..];
        let source = root.join(path);
        for n in 1..=1000 {
            let suffix = if n == 1 {
                String::new()
            } else {
                format!(" {n}")
            };
            let new = path.with_file_name(format!("{stem} Copy{suffix}{ext}"));
            let dest = root.join(&new);
            if dest.try_exists()? || sidecar(&dest).try_exists()? {
                continue;
            }
            let settings = sidecar(&source);
            let has_settings = settings.try_exists()?;
            if has_settings {
                copy_new(&settings, &sidecar(&dest))?;
            }
            if let Err(err) = copy_new(&source, &dest) {
                if has_settings {
                    let _ = fs::remove_file(sidecar(&dest));
                }
                return Err(err);
            }
            return Ok(Self {
                source: path.into(),
                path: new,
            });
        }
        Err(io::Error::other("No free name for the copy"))
    }

    pub fn undo(self, root: &Path) -> io::Result<()> {
        let source = root.join(self.source);
        let dest = root.join(self.path);
        let settings = sidecar(&dest);
        // Never remove a copy after someone edited it or its settings.
        if fs::read(&source)? != fs::read(&dest)?
            || (settings.try_exists()? && fs::read(sidecar(&source))? != fs::read(&settings)?)
        {
            return Err(io::Error::other("The copy has changed"));
        }
        fs::remove_file(dest)?;
        if settings.try_exists()? {
            fs::remove_file(settings)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_existing_files_and_import_settings() -> io::Result<()> {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&root)?;
        let path = Path::new("source.fbx");
        fs::write(root.join(path), "mesh")?;
        fs::write(sidecar(&root.join(path)), "settings")?;
        fs::write(root.join("source Copy.fbx"), "keep")?;
        let copy = Duplicate::make(&root, path)?;
        assert_eq!(copy.path, Path::new("source Copy 2.fbx"));
        let dest = root.join(&copy.path);
        assert_eq!(fs::read_to_string(sidecar(&dest))?, "settings");
        copy.undo(&root)?;
        assert!(!dest.exists() && !sidecar(&dest).exists());
        let again = Duplicate::make(&root, path)?;
        fs::write(&dest, "edited")?;
        assert!(again.undo(&root).is_err());
        assert_eq!(fs::read_to_string(root.join("source Copy.fbx"))?, "keep");
        let legacy = Path::new("level.one.scene.ron");
        fs::write(root.join(legacy), "scene")?;
        let copy = Duplicate::make(&root, legacy)?;
        assert_eq!(copy.path, Path::new("level.one Copy.scene.ron"));
        fs::remove_dir_all(root)
    }
}
