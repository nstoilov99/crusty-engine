use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::RwLock;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;

use super::asset_manager::AssetManager;

use super::model_loader::Model;

/// Hot-reload event messages
#[derive(Debug, Clone)]
pub enum ReloadEvent {
    ModelChanged {
        path: String,
        mesh_indices: Vec<usize>,
        model: std::sync::Arc<Model>,
    },
    TextureChanged {
        path: String,
    },
    AudioChanged {
        path: String,
    },
    ReloadFailed {
        path: String,
        error: String,
    },
    /// A shader source file (.vert, .frag, .comp, .glsl) was modified.
    ShaderChanged {
        path: String,
    },
    /// A material (.material, .matinst) was modified.
    MaterialChanged {
        path: String,
    },
    /// What people decided about a model (.import), such as its materials, was
    /// written, here by the Mesh editor or by an import.
    ImportFileChanged {
        path: String,
    },
    /// A node graph document (.graph / .subgraph) was modified.
    GraphChanged {
        path: String,
    },
    /// A `.curve` asset was modified (45-A P8b). Separate from
    /// `GraphChanged` because the consumer's response differs: a curve reload
    /// refreshes an open curve editor and drops the cached curve *and* every
    /// compiled plan, since a track is a Timeline pin.
    CurveChanged {
        path: String,
    },
    /// A `.blendspace` asset was modified (Task 41.5): the consumer drops the
    /// compiled space and every animation plan (a state compiles the space
    /// into its plan).
    BlendSpaceChanged {
        path: String,
    },
}

/// Watches asset files and triggers hot-reload
pub struct HotReloadWatcher {
    assets: Arc<AssetManager>,
    watched_paths: Arc<RwLock<HashSet<String>>>,
    _watcher: Option<RecommendedWatcher>,
    reload_sender: mpsc::Sender<ReloadEvent>,
}

impl HotReloadWatcher {
    pub fn new(assets: Arc<AssetManager>, reload_sender: mpsc::Sender<ReloadEvent>) -> Self {
        Self {
            assets,
            watched_paths: Arc::new(RwLock::new(HashSet::new())),
            _watcher: None,
            reload_sender,
        }
    }

    /// Start watching these directories for changes
    pub fn watch(&mut self, directories: &[PathBuf]) -> Result<(), Box<dyn std::error::Error>> {
        let assets = self.assets.clone();
        let watched_paths = self.watched_paths.clone();
        let reload_sender = self.reload_sender.clone();

        let watcher = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
            if let Ok(event) = res {
                match event.kind {
                    EventKind::Modify(_)
                    | EventKind::Create(_)
                    | EventKind::Remove(_)
                    | EventKind::Any => {
                        for path in event.paths {
                            if let Some(path_str) = path.to_str() {
                                // Normalize path separators to forward slashes
                                let normalized_path = path_str.replace('\\', "/");

                                // Shader source files trigger rebuild regardless of tracking
                                let lower_case = normalized_path.to_lowercase();
                                {
                                    let ext = Path::new(&lower_case)
                                        .extension()
                                        .and_then(|e| e.to_str())
                                        .unwrap_or("");
                                    if matches!(ext, "vert" | "frag" | "comp" | "glsl") {
                                        let _ = reload_sender.send(ReloadEvent::ShaderChanged {
                                            path: normalized_path.clone(),
                                        });
                                        continue;
                                    }
                                }

                                // So do materials
                                if [".material", ".matinst", ".material.ron", ".matinst.ron"]
                                    .iter()
                                    .any(|ext| lower_case.ends_with(ext))
                                {
                                    let _ = reload_sender.send(ReloadEvent::MaterialChanged {
                                        path: normalized_path.clone(),
                                    });
                                    continue;
                                }

                                if lower_case.ends_with(".import") {
                                    let _ = reload_sender.send(ReloadEvent::ImportFileChanged {
                                        path: normalized_path.clone(),
                                    });
                                    continue;
                                }

                                // And textures: whoever shows one gets it anew
                                if [".png", ".jpg", ".jpeg"]
                                    .iter()
                                    .any(|ext| lower_case.ends_with(ext))
                                {
                                    // The watcher's may be relative to the working
                                    // directory, and the content root is joined to
                                    // what a texture is opened by.
                                    let path =
                                        super::asset_source::below_content_root(&normalized_path);
                                    let _ = reload_sender.send(
                                        match assets.textures.reload_if_loaded(&path) {
                                            Ok(()) => ReloadEvent::TextureChanged { path },
                                            Err(e) => ReloadEvent::ReloadFailed {
                                                path,
                                                error: e.to_string(),
                                            },
                                        },
                                    );
                                    continue;
                                }

                                // Node graph documents likewise (open editors and
                                // subgraph hosts refresh; consumer filters echoes
                                // from its own saves).
                                if normalized_path.ends_with(".graph")
                                    || normalized_path.ends_with(".subgraph")
                                    || normalized_path.ends_with(".animgraph")
                                {
                                    let _ = reload_sender.send(ReloadEvent::GraphChanged {
                                        path: normalized_path.clone(),
                                    });
                                    continue;
                                }

                                // `.curve` assets, on the same terms.
                                if normalized_path.ends_with(".curve") {
                                    let _ = reload_sender.send(ReloadEvent::CurveChanged {
                                        path: normalized_path.clone(),
                                    });
                                    continue;
                                }

                                // `.blendspace` assets likewise.
                                if normalized_path.ends_with(".blendspace") {
                                    let _ = reload_sender.send(ReloadEvent::BlendSpaceChanged {
                                        path: normalized_path.clone(),
                                    });
                                    continue;
                                }

                                // Check if we're tracking this asset (check both absolute and relative paths)
                                let watched = watched_paths.read();
                                let is_tracked = watched.iter().any(|tracked| {
                                    // Check if the normalized path ends with the tracked path
                                    normalized_path.ends_with(tracked)
                                });

                                if is_tracked {
                                    // Find the matching tracked path
                                    let tracked_path = watched
                                        .iter()
                                        .find(|tracked| normalized_path.ends_with(*tracked))
                                        .unwrap()
                                        .clone();

                                    // Determine asset type and reload (use tracked_path for consistency)
                                    let ext = Path::new(&tracked_path)
                                        .extension()
                                        .and_then(|e| e.to_str())
                                        .unwrap_or("")
                                        .to_lowercase();
                                    if super::import::is_source(&tracked_path) {
                                        // As a scene names it.
                                        let path =
                                            super::asset_source::below_content_root(&tracked_path);
                                        match assets.reload_model_gpu(&path) {
                                            Ok((new_indices, model_handle)) => {
                                                let _ =
                                                    reload_sender.send(ReloadEvent::ModelChanged {
                                                        path,
                                                        mesh_indices: new_indices,
                                                        model: model_handle.get_arc(),
                                                    });
                                            }
                                            Err(e) => {
                                                eprintln!("Failed to reload model: {}", e);
                                                let _ =
                                                    reload_sender.send(ReloadEvent::ReloadFailed {
                                                        path,
                                                        error: e.to_string(),
                                                    });
                                            }
                                        }
                                    } else if matches!(ext.as_str(), "wav" | "ogg" | "mp3" | "flac")
                                    {
                                        // Audio files are reloaded lazily by AudioSystem
                                        let _ = reload_sender.send(ReloadEvent::AudioChanged {
                                            path: tracked_path.clone(),
                                        });
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        })?;

        // Store watcher to keep it alive
        self._watcher = Some(watcher);

        if let Some(watcher) = &mut self._watcher {
            for directory in directories {
                watcher.watch(directory, RecursiveMode::Recursive)?;
            }
        }

        Ok(())
    }

    /// Track an asset path for hot-reload
    pub fn track_asset(&self, path: &str) {
        let normalized_path = path.replace('\\', "/");
        let mut watched = self.watched_paths.write();
        watched.insert(normalized_path.clone());
    }

    /// Untrack an asset path
    pub fn untrack_asset(&self, path: &str) {
        let normalized_path = path.replace('\\', "/");
        let mut watched = self.watched_paths.write();
        watched.remove(&normalized_path);
    }

    /// Get list of tracked assets
    pub fn tracked_assets(&self) -> Vec<String> {
        let watched = self.watched_paths.read();
        watched.iter().cloned().collect()
    }

    /// Clear all tracked assets
    pub fn clear_tracked(&self) {
        let mut watched = self.watched_paths.write();
        watched.clear();
    }
}
