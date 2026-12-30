use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::Arc;

use super::asset_manager::AssetManager;

/// Hot-reload event messages
#[derive(Debug, Clone)]
pub enum ReloadEvent {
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
    /// Any file was modified. The event for its kind follows, if there is one: a model
    /// can name files of every kind.
    FileChanged {
        path: String,
    },
}

/// Watches asset files and triggers hot-reload
pub struct HotReloadWatcher {
    assets: Arc<AssetManager>,
    _watcher: Option<RecommendedWatcher>,
    reload_sender: mpsc::Sender<ReloadEvent>,
}

impl HotReloadWatcher {
    pub fn new(assets: Arc<AssetManager>, reload_sender: mpsc::Sender<ReloadEvent>) -> Self {
        Self {
            assets,
            _watcher: None,
            reload_sender,
        }
    }

    /// Start watching these directories for changes
    pub fn watch(&mut self, directories: &[PathBuf]) -> Result<(), Box<dyn std::error::Error>> {
        let assets = self.assets.clone();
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

                                let path =
                                    super::asset_source::below_content_root(&normalized_path);
                                let _ = reload_sender
                                    .send(ReloadEvent::FileChanged { path: path.clone() });

                                // Shader source files trigger a rebuild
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

                                if super::import::is_import_file(&lower_case) {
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

                                if [".wav", ".ogg", ".mp3", ".flac"]
                                    .iter()
                                    .any(|ext| lower_case.ends_with(ext))
                                {
                                    let _ = reload_sender.send(ReloadEvent::AudioChanged { path });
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
}
