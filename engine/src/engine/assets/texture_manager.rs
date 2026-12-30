use super::asset_source::{below_content_root, clean, content_key, AssetFiles};
use super::texture::{in_the_pak, Holds, Texels};
use crate::engine::rendering::common::TextureUploads;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::error::Error;
use std::sync::{Arc, Weak};
use vulkano::image::view::ImageView;

/// The path as [`content_key`] gives it, and what the texture holds.
type Key = (String, Holds);

/// A picture as a file that can be opened, and what the texture holds.
#[derive(Clone)]
struct Wanted {
    path: String,
    holds: Holds,
}

impl Wanted {
    fn key(&self) -> Key {
        (content_key(&self.path), self.holds)
    }
}

struct Loaded {
    from: Wanted,
    view: Weak<ImageView>,
}

/// Loads the textures of the materials, each once. They belong to the materials: one that
/// none has any more is gone, and is loaded again when it is asked for.
pub struct TextureManager {
    uploads: Arc<TextureUploads>,
    cache: Mutex<HashMap<Key, Loaded>>,
    #[cfg(feature = "asset-disk")]
    background: Option<Background>,
}

/// What a texture that was cooked in the background came to.
#[cfg(feature = "asset-disk")]
pub struct Finished {
    /// The picture, by its [`content_key`].
    pub path: String,
    /// The error leaves what is shown as it is.
    pub result: Result<(), String>,
}

/// Cooks while the editor shows the pictures as they are.
#[cfg(feature = "asset-disk")]
struct Background {
    threads: rayon::ThreadPool,
    /// Each that is cooked now, and whether its picture has changed since.
    running: Mutex<HashMap<Key, bool>>,
    /// What the last [`TextureManager::finished`] made. No material has it yet.
    new: Mutex<Vec<Arc<ImageView>>>,
    sender: std::sync::mpsc::Sender<(Wanted, Result<Texels, String>)>,
    cooked: Mutex<std::sync::mpsc::Receiver<(Wanted, Result<Texels, String>)>>,
}

impl TextureManager {
    pub fn new(uploads: Arc<TextureUploads>) -> Self {
        Self {
            uploads,
            cache: Mutex::default(),
            #[cfg(feature = "asset-disk")]
            background: None,
        }
    }

    /// Shows a picture as it is until it is cooked, instead of waiting for that. What a
    /// frame shows then depends on the time, so only the editor in its window does it.
    /// [`Self::finished`] has to be asked every frame.
    #[cfg(feature = "asset-disk")]
    pub fn cook_in_the_background(&mut self) -> Result<(), Box<dyn Error>> {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let threads = rayon::ThreadPoolBuilder::new()
            // The others are for the editor.
            .num_threads((cores / 2).max(1))
            .thread_name(|index| format!("textures {index}"))
            .build()?;
        let (sender, cooked) = std::sync::mpsc::channel();
        self.background = Some(Background {
            threads,
            running: Mutex::default(),
            new: Mutex::default(),
            sender,
            cooked: Mutex::new(cooked),
        });
        Ok(())
    }

    /// The texture of the picture at this path below the content folder.
    pub fn load(&self, path: &str, holds: Holds) -> Result<Arc<ImageView>, Box<dyn Error>> {
        let from = Wanted {
            path: clean(&below_content_root(path)),
            holds,
        };
        if let Some(view) = self.shown(&from) {
            return Ok(view);
        }
        println!("Loading texture: {path}");
        let view = self.uploads.add(&self.read(&from)?)?;
        self.remember(from, &view);
        Ok(view)
    }

    fn shown(&self, from: &Wanted) -> Option<Arc<ImageView>> {
        self.cache.lock().get(&from.key())?.view.upgrade()
    }

    fn remember(&self, from: Wanted, view: &Arc<ImageView>) {
        let view = Arc::downgrade(view);
        let loaded = Loaded { from, view };
        let mut cache = self.cache.lock();
        cache.retain(|_, loaded| loaded.view.strong_count() > 0);
        cache.insert(loaded.from.key(), loaded);
    }

    fn read(&self, from: &Wanted) -> Result<Texels, Box<dyn Error>> {
        let Wanted { path, holds } = from;
        let files = AssetFiles::game();
        #[cfg(feature = "asset-disk")]
        if let Some(folder) = files.folder() {
            use super::texture::{cooked, kept, picture_of};
            let Some(background) = &self.background else {
                return Texels::from_file(cooked(&folder, path, *holds)?.file);
            };
            if let Some(texels) = kept(&folder, path, *holds) {
                return Ok(texels);
            }
            let texels = Texels::of_picture(picture_of(path, &files.read_bytes(path)?)?, *holds);
            background.cook(from.clone(), folder);
            return Ok(texels);
        }
        Texels::from_file(files.read_bytes(&in_the_pak(path, *holds))?)
    }

    /// The picture is another one now. In the background it is cooked first, and until then
    /// what is shown stays; else the next [`Self::load`] reads it.
    #[cfg(feature = "asset-disk")]
    pub fn picture_changed(&self, path: &str) {
        let path = content_key(path);
        let mut cache = self.cache.lock();
        match (&self.background, AssetFiles::game().folder()) {
            (Some(background), Some(folder)) => {
                cache.retain(|_, loaded| loaded.view.strong_count() > 0);
                for (_, loaded) in cache.iter().filter(|(key, _)| key.0 == path) {
                    background.cook(loaded.from.clone(), folder.clone());
                }
            }
            _ => cache.retain(|key, _| key.0 != path),
        }
    }

    /// Takes what was cooked since the last call. What shows a picture that is among them
    /// has to load it again before the next call.
    #[cfg(feature = "asset-disk")]
    pub fn finished(&self) -> Vec<Finished> {
        let Some(background) = &self.background else {
            return Vec::new();
        };
        let mut finished = Vec::new();
        let mut new = background.new.lock();
        new.clear();
        let cooked = background.cooked.lock();
        while let Ok((from, result)) = cooked.try_recv() {
            let changed = background.running.lock().remove(&from.key());
            if self.shown(&from).is_none() {
                continue;
            }
            if changed == Some(true) {
                if let Some(folder) = AssetFiles::game().folder() {
                    background.cook(from, folder);
                }
                continue;
            }
            let view = result.and_then(|texels| {
                let view = self.uploads.add(&texels);
                view.map_err(|e| e.to_string())
            });
            finished.push(Finished {
                path: from.key().0,
                result: view.map(|view| {
                    self.remember(from, &view);
                    new.push(view);
                }),
            });
        }
        finished
    }

    /// Whether some is cooked in the background, or is not yet [`Self::finished`].
    #[cfg(feature = "asset-disk")]
    pub fn is_cooking(&self) -> bool {
        let background = self.background.as_ref();
        background.is_some_and(|background| !background.running.lock().is_empty())
    }

    /// How many textures are in use.
    pub fn cache_size(&self) -> usize {
        let cache = self.cache.lock();
        let alive = cache.values().filter(|l| l.view.strong_count() > 0);
        alive.count()
    }
}

#[cfg(feature = "asset-disk")]
impl Background {
    /// Cooks it once more if that is going on already: the picture may have changed.
    fn cook(&self, from: Wanted, folder: std::path::PathBuf) {
        let mut running = self.running.lock();
        let key = from.key();
        if let Some(changed) = running.get_mut(&key) {
            *changed = true;
            return;
        }
        running.insert(key, false);
        let sender = self.sender.clone();
        self.threads.spawn(move || {
            let cooked = super::texture::cooked(&folder, &from.path, from.holds);
            let texels = cooked.and_then(|cooked| Texels::from_file(cooked.file));
            // Nobody hears it when the editor closes.
            let _ = sender.send((from, texels.map_err(|e| e.to_string())));
        });
    }
}
