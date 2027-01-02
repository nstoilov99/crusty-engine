//! An explicit replacement is for one reviewed file. A queued import may run much later.
use super::{content::add_model, Added, AssetFiles, ImportFile, MeshImportSettings};
use crate::engine::utils::atomic_file::atomic_write;
use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Replacement {
    root: PathBuf,
    from: PathBuf,
    asset: String,
    original: Arc<[u8]>,
    settings: Option<Vec<u8>>,
}

impl Replacement {
    pub fn review(root: &Path, from: &Path, target: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let from = from.canonicalize()?;
        let target_path = target.canonicalize()?;
        if !target.symlink_metadata()?.is_file()
            || target_path == from
            || !from.is_file()
            || !target_path.starts_with(&root)
            || target_path.extension() != from.extension()
        {
            return Err(io::Error::other("Choose a different file inside Content"));
        }
        let asset = target_path
            .strip_prefix(&root)
            .ok()
            .and_then(Path::to_str)
            .ok_or_else(|| io::Error::other("Cannot read the file name"))?
            .replace('\\', "/");
        if root.join(&asset) != target_path {
            return Err(io::Error::other("Invalid file name"));
        }
        let original = fs::read(target)?.into();
        let settings = read_settings(&root.join(ImportFile::path(&asset)))?;
        Ok(Self {
            root,
            from,
            asset,
            original,
            settings,
        })
    }

    pub fn asset(&self) -> &str {
        &self.asset
    }

    pub fn copy(&self) -> io::Result<()> {
        let bytes = fs::read(&self.from)?;
        self.check()?;
        atomic_write(&self.root.join(&self.asset), bytes)
    }

    pub fn model(
        &self,
        files: &AssetFiles,
        settings: &MeshImportSettings,
    ) -> Result<Added, Box<dyn Error>> {
        let folder = files.folder().ok_or("Cannot change a packaged game")?;
        if folder.canonicalize()? != self.root || !super::is_source(&self.asset) {
            return Err("The import destination changed".into());
        }
        self.check()?;
        let to = self.asset.rsplit_once('/').map_or("", |(folder, _)| folder);
        add_model(files, &self.from, None, to, settings, Some(self))
    }

    fn check(&self) -> io::Result<()> {
        let path = self.root.join(&self.asset);
        let side = self.root.join(ImportFile::path(&self.asset));
        if path.canonicalize()? != path
            || !path.symlink_metadata()?.is_file()
            || fs::read(&path)? != *self.original
            || read_settings(&side)? != self.settings
        {
            return Err(io::Error::other(
                "The destination changed. Review it again before replacing it.",
            ));
        }
        Ok(())
    }

    pub(super) fn write_model(
        &self,
        bytes: &[u8],
        import: &ImportFile,
    ) -> Result<(), Box<dyn Error>> {
        let path = self.root.join(&self.asset);
        let side = self.root.join(ImportFile::path(&self.asset));
        let text = import.to_text()?;
        self.check()?;
        atomic_write(&side, &text)?;
        if let Err(error) = atomic_write(&path, bytes) {
            // Do not remove settings that were there before this attempt.
            if fs::read(&side)? == text.as_bytes() {
                match &self.settings {
                    Some(old) => atomic_write(&side, old)?,
                    None => fs::remove_file(side)?,
                }
            }
            return Err(error.into());
        }
        Ok(())
    }
}

fn read_settings(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => fs::read(path).map(Some),
        Ok(_) => Err(io::Error::other(
            "The import settings must be a regular file",
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
