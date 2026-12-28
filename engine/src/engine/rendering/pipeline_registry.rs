//! Central pipeline registry for hot-reloadable graphics pipelines.
//!
//! Only the Geometry (filled and wireframe) and Lighting pipelines are registered here — other passes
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

/// The files a pipeline is compiled from. A change to one of them, or to a
/// file that they include, rebuilds it.
#[cfg(feature = "editor")]
pub struct ShaderSources {
    pub vertex: PathBuf,
    pub fragment: PathBuf,
    /// Files that a shader which is not rebuilt shares with these, and what was in them
    /// when the editor was built: with another content the two would not agree.
    fixed: Vec<(PathBuf, &'static str)>,
}

#[cfg(feature = "editor")]
impl ShaderSources {
    /// Paths relative to [`shader_dir`].
    pub fn new(vertex: &str, fragment: &str) -> Self {
        let dir = shader_dir();
        Self {
            vertex: dir.join(vertex),
            fragment: dir.join(fragment),
            fixed: Vec::new(),
        }
    }

    /// `built` is what the editor was built with (`include_str!`).
    pub fn with_fixed(mut self, file: &str, built: &'static str) -> Self {
        self.fixed.push((shader_dir().join(file), built));
        self
    }

    fn check_fixed(&self) -> Result<(), super::shader_compiler::ShaderError> {
        for (path, built) in &self.fixed {
            let now = std::fs::read_to_string(path);
            if !now.is_ok_and(|now| now.lines().eq(built.lines())) {
                return Err(super::shader_compiler::ShaderError {
                    path: path.clone(),
                    line: None,
                    column: None,
                    message: "a change here needs a rebuild of the editor".to_string(),
                });
            }
        }
        Ok(())
    }

    /// Whether one of these files is in it, as the files are now.
    fn uses(&self, changed: &[PathBuf]) -> bool {
        let mut files = Vec::new();
        add_with_includes(&self.vertex, &mut files);
        add_with_includes(&self.fragment, &mut files);
        files.iter().any(|file| changed.contains(file))
    }
}

/// Adds the file and what it includes, each once. One that is not there is left
/// out: the compiler reports it.
#[cfg(feature = "editor")]
fn add_with_includes(path: &Path, files: &mut Vec<PathBuf>) {
    let Ok(path) = std::fs::canonicalize(path) else {
        return;
    };
    if files.contains(&path) {
        return;
    }
    let source = std::fs::read_to_string(&path).unwrap_or_default();
    files.push(path.clone());
    for line in source.lines() {
        let include = line.trim().strip_prefix("#include");
        if let Some(name) = include.and_then(|rest| rest.split('"').nth(1)) {
            add_with_includes(&path.with_file_name(name), files);
        }
    }
}

/// Identifies a registered pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PipelineId {
    Geometry,
    /// The same meshes as lines, on a device that can.
    GeometryWireframe,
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
        self.sources.check_fixed().map_err(PipelineError::Shader)?;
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

/// Central registry that owns the pipelines of [`PipelineId`] behind `ArcSwap`.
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
        self.try_get(id)
            .unwrap_or_else(|| panic!("Pipeline {:?} not registered", id))
    }

    /// The current pipeline of an ID that not every device has.
    pub fn try_get(&self, id: PipelineId) -> Option<Arc<GraphicsPipeline>> {
        Some(self.entries.get(&id)?.current.load_full())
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
            .filter(|(_, entry)| entry.sources.uses(&changed))
            .map(|(&id, entry)| RebuildResult {
                id,
                outcome: entry.rebuild(compiler, device),
            })
            .collect()
    }
}

#[cfg(all(test, feature = "editor"))]
mod tests {
    use super::*;

    #[test]
    fn a_shader_uses_what_its_includes_include() {
        let dir = std::env::temp_dir().join("rust_engine_shader_sources");
        std::fs::create_dir_all(dir.join("shared")).expect("a folder");
        let write = |name: &str, text: &str| {
            let path = dir.join(name);
            std::fs::write(&path, text).expect("written");
            std::fs::canonicalize(path).expect("there")
        };
        let inner = write("shared/inner.glsl", "// #include \"unused.glsl\"\n");
        // Back to the start, which must end.
        let outer = "#include \"inner.glsl\"\n#include \"../main.frag\"\n";
        let outer = write("shared/outer.glsl", outer);
        let main = write(
            "main.frag",
            "#version 460\n  #include \"shared/outer.glsl\"\n",
        );
        let vertex = write("main.vert", "#version 460\n");
        let unused = write("shared/unused.glsl", "");

        let sources = ShaderSources {
            vertex: vertex.clone(),
            fragment: main.clone(),
            fixed: Vec::new(),
        };
        for file in [vertex, main, outer, inner] {
            assert!(sources.uses(&[unused.clone(), file.clone()]), "{file:?}");
        }
        assert!(!sources.uses(&[unused]));
        std::fs::remove_dir_all(dir).expect("removed");
    }

    #[test]
    fn a_file_that_others_were_built_with_must_not_change() {
        let sources = || ShaderSources::new("deferred/lighting.vert", "deferred/lighting.frag");
        let file = "deferred/local_lights.glsl";
        let built = include_str!("shaders/deferred/local_lights.glsl");
        assert!(sources().with_fixed(file, built).check_fixed().is_ok());
        let error = sources().with_fixed(file, "another").check_fixed();
        let error = error
            .expect_err("it is not what it was built with")
            .to_string();
        assert!(
            error.contains("local_lights.glsl") && error.contains("rebuild"),
            "{error}"
        );
    }
}
