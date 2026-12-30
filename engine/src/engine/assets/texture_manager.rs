use super::asset_source::{content_key, AssetFiles};
use super::texture::{in_the_pak, Holds, Texels, TextureUploads};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::error::Error;
use std::sync::Arc;
use vulkano::image::view::ImageView;

/// The path as [`content_key`] gives it, and what the texture holds.
type Key = (String, Holds);

/// Loads the textures of the materials, each once.
pub struct TextureManager {
    uploads: Arc<TextureUploads>,
    cache: Mutex<HashMap<Key, Arc<ImageView>>>,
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
    sender: std::sync::mpsc::Sender<(Key, Result<Texels, String>)>,
    cooked: Mutex<std::sync::mpsc::Receiver<(Key, Result<Texels, String>)>>,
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
            sender,
            cooked: Mutex::new(cooked),
        });
        Ok(())
    }

    /// The texture of the picture at this path below the content folder.
    pub fn load(&self, path: &str, holds: Holds) -> Result<Arc<ImageView>, Box<dyn Error>> {
        let key = (content_key(path), holds);
        if let Some(view) = self.cache.lock().get(&key) {
            return Ok(view.clone());
        }
        println!("Loading texture: {path}");
        let view = self.uploads.add(&self.read(&key)?)?;
        self.cache.lock().insert(key, view.clone());
        Ok(view)
    }

    fn read(&self, key: &Key) -> Result<Texels, Box<dyn Error>> {
        let (path, holds) = key;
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
            background.cook(key.clone(), folder);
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
                for key in cache.keys().filter(|key| key.0 == path) {
                    background.cook(key.clone(), folder.clone());
                }
            }
            _ => cache.retain(|key, _| key.0 != path),
        }
    }

    /// Takes what was cooked since the last call. What shows a picture that is among them
    /// has to load it again.
    #[cfg(feature = "asset-disk")]
    pub fn finished(&self) -> Vec<Finished> {
        let Some(background) = &self.background else {
            return Vec::new();
        };
        let mut finished = Vec::new();
        let cooked = background.cooked.lock();
        while let Ok((key, result)) = cooked.try_recv() {
            let changed = background.running.lock().remove(&key);
            if changed == Some(true) {
                if let Some(folder) = AssetFiles::game().folder() {
                    background.cook(key, folder);
                }
                continue;
            }
            let view = result.and_then(|texels| {
                let view = self.uploads.add(&texels);
                view.map_err(|e| e.to_string())
            });
            finished.push(Finished {
                path: key.0.clone(),
                result: view.map(|view| {
                    self.cache.lock().insert(key, view);
                }),
            });
        }
        finished
    }

    /// Clear all cached textures
    pub fn clear_cache(&self) {
        self.cache.lock().clear();
    }

    /// Get number of cached textures
    pub fn cache_size(&self) -> usize {
        self.cache.lock().len()
    }
}

#[cfg(feature = "asset-disk")]
impl Background {
    /// Cooks it once more if that is going on already: the picture may have changed.
    fn cook(&self, key: Key, folder: std::path::PathBuf) {
        let mut running = self.running.lock();
        if let Some(changed) = running.get_mut(&key) {
            *changed = true;
            return;
        }
        running.insert(key.clone(), false);
        let sender = self.sender.clone();
        self.threads.spawn(move || {
            let cooked = super::texture::cooked(&folder, &key.0, key.1);
            let texels = cooked.and_then(|cooked| Texels::from_file(cooked.file));
            // Nobody hears it when the editor closes.
            let _ = sender.send((key, texels.map_err(|e| e.to_string())));
        });
    }
}
