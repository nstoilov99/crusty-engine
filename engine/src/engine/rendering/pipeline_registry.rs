//! Central pipeline registry for hot-reloadable graphics pipelines.
//!
//! Only Geometry and Lighting pipelines are registered here — other passes
//! keep their own `Arc<GraphicsPipeline>` fields unchanged.

use std::collections::HashMap;
use std::sync::Arc;
use vulkano::pipeline::GraphicsPipeline;

#[cfg(feature = "editor")]
use std::path::{Path, PathBuf};

/// Where the shaders' sources are on the machine that built the editor.
#[cfg(feature = "editor")]
pub fn shader_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/engine/rendering/shaders")
}

/// The files a pipeline is compiled from. A change to any of them rebuilds it.
#[cfg(feature = "editor")]
pub struct ShaderSources {
    pub vertex: PathBuf,
    pub fragment: PathBuf,
    /// What the two include.
    pub includes: Vec<PathBuf>,
}

#[cfg(feature = "editor")]
impl ShaderSources {
    /// Paths relative to [`shader_dir`].
    pub fn new(vertex: &str, fragment: &str, includes: &[&str]) -> Self {
        let dir = shader_dir();
        Self {
            vertex: dir.join(vertex),
            fragment: dir.join(fragment),
            includes: includes.iter().map(|include| dir.join(include)).collect(),
        }
    }

    fn paths(&self) -> impl Iterator<Item = &Path> {
        [&self.vertex, &self.fragment]
            .into_iter()
            .chain(&self.includes)
            .map(PathBuf::as_path)
    }
}

/// Identifies a registered pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PipelineId {
    Geometry,
    Lighting,
}

/// Error during pipeline rebuild.
#[derive(Debug)]
pub enum PipelineError {
    #[cfg(feature = "editor")]
    Shader(super::shader_compiler::ShaderError),
    Vulkan(String),
}

impl std::fmt::Display for PipelineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            #[cfg(feature = "editor")]
            PipelineError::Shader(e) => write!(f, "{}", e),
            PipelineError::Vulkan(msg) => write!(f, "{}", msg),
        }
    }
}

/// Result of a single pipeline rebuild attempt.
pub struct RebuildResult {
    pub id: PipelineId,
    pub outcome: Result<(), PipelineError>,
}

/// Makes the pipeline from the compiled vertex and fragment shaders.
#[cfg(feature = "editor")]
type BuildFn = Box<
    dyn Fn(
            &Arc<vulkano::device::Device>,
            &[u32],
            &[u32],
        ) -> Result<Arc<GraphicsPipeline>, PipelineError>
        + Send
        + Sync,
>;

struct RegistryEntry {
    current: arc_swap::ArcSwap<GraphicsPipeline>,
    #[cfg(feature = "editor")]
    sources: ShaderSources,
    #[cfg(feature = "editor")]
    build: BuildFn,
}

#[cfg(feature = "editor")]
impl RegistryEntry {
    /// Compiles the sources and swaps the pipeline in. On failure the old
    /// pipeline stays in place.
    fn rebuild(
        &self,
        compiler: &super::shader_compiler::ShaderCompiler,
        device: &Arc<vulkano::device::Device>,
    ) -> Result<(), PipelineError> {
        use super::shader_compiler::ShaderKind;
        let vs = compiler
            .compile(&self.sources.vertex, ShaderKind::Vertex)
            .map_err(PipelineError::Shader)?;
        let fs = compiler
            .compile(&self.sources.fragment, ShaderKind::Fragment)
            .map_err(PipelineError::Shader)?;
        let pipeline = (self.build)(device, &vs, &fs)?;
        // Atomic swap: the old pipeline stays alive until all in-flight frames
        // that reference it have completed.
        self.current.store(pipeline);
        Ok(())
    }
}

/// Central registry that owns Geometry and Lighting pipelines behind `ArcSwap`.
///
/// On editor builds, each entry also stores its shader sources and a closure
/// that makes a fresh pipeline from their compiled SPIR-V.
pub struct PipelineRegistry {
    entries: HashMap<PipelineId, RegistryEntry>,
}

impl Default for PipelineRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl PipelineRegistry {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    /// Register a pipeline. Called during `DeferredRenderer::new`.
    #[allow(unused_variables)]
    pub fn register(
        &mut self,
        id: PipelineId,
        pipeline: Arc<GraphicsPipeline>,
        #[cfg(feature = "editor")] sources: ShaderSources,
        #[cfg(feature = "editor")] build: BuildFn,
    ) {
        self.entries.insert(
            id,
            RegistryEntry {
                current: arc_swap::ArcSwap::new(pipeline),
                #[cfg(feature = "editor")]
                sources,
                #[cfg(feature = "editor")]
                build,
            },
        );
    }

    /// Load the current pipeline for a given ID.
    ///
    /// Panics if the ID is not registered (the registry is internally consistent).
    pub fn get(&self, id: PipelineId) -> Arc<GraphicsPipeline> {
        self.entries
            .get(&id)
            .unwrap_or_else(|| panic!("Pipeline {:?} not registered", id))
            .current
            .load_full()
    }

    /// Rebuild all registered pipelines from their shader source files.
    ///
    /// Returns a result for each pipeline. On success, the `ArcSwap::store` atomically
    /// replaces the pipeline. On failure, the old pipeline remains in place.
    #[cfg(feature = "editor")]
    pub fn rebuild_all(
        &self,
        compiler: &super::shader_compiler::ShaderCompiler,
        device: &Arc<vulkano::device::Device>,
    ) -> Vec<RebuildResult> {
        self.entries
            .iter()
            .map(|(&id, entry)| RebuildResult {
                id,
                outcome: entry.rebuild(compiler, device),
            })
            .collect()
    }

    /// Rebuild the pipelines that use one of these shader files, each once. A
    /// file that is not there is left out: an editor may move the old one away
    /// before it writes the new one.
    #[cfg(feature = "editor")]
    pub fn rebuild_for_shaders<'a>(
        &self,
        paths: impl IntoIterator<Item = &'a Path>,
        compiler: &super::shader_compiler::ShaderCompiler,
        device: &Arc<vulkano::device::Device>,
    ) -> Vec<RebuildResult> {
        let changed: Vec<PathBuf> = paths
            .into_iter()
            .filter_map(|path| std::fs::canonicalize(path).ok())
            .collect();

        self.entries
            .iter()
            .filter(|(_, entry)| {
                entry
                    .sources
                    .paths()
                    .filter_map(|path| std::fs::canonicalize(path).ok())
                    .any(|path| changed.contains(&path))
            })
            .map(|(&id, entry)| RebuildResult {
                id,
                outcome: entry.rebuild(compiler, device),
            })
            .collect()
    }
}
