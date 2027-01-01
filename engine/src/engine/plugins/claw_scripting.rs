//! `ClawScriptingPlugin`: runs `.claw` scripts (M21.1, prototype).
//!
//! Behind the `claw` Cargo feature, which is off by default. The nodes that
//! scripts offer to graphs are registered by [`GraphScriptingPlugin`], since
//! the graph runner is what executes them; hence the dependency.
//!
//! [`GraphScriptingPlugin`]: super::GraphScriptingPlugin

use std::path::PathBuf;

use crate::engine::ecs::access::SystemDescriptor;
use crate::engine::ecs::components::{Name, Transform, TransformDirty};
use crate::engine::ecs::resources::Time;
use crate::engine::ecs::schedule::{RunIfPlaying, Stage};
use crate::engine::scripting::claw::{ClawInstance, ClawRuntime, ClawScriptSystem};
use crate::engine::scripting::{ClawScript, GraphLogSink};

use super::{
    EnginePlugin, PluginContext, PluginError, PluginKind, PluginManifest, PluginOrigin,
    GRAPH_SCRIPTING_ID,
};

pub struct ClawScriptingPlugin {
    content_root: PathBuf,
    /// Where compiled scripts go. Safe to delete.
    cache: PathBuf,
}

impl ClawScriptingPlugin {
    pub fn new(content_root: impl Into<PathBuf>, cache: impl Into<PathBuf>) -> Self {
        Self {
            content_root: content_root.into(),
            cache: cache.into(),
        }
    }
}

impl EnginePlugin for ClawScriptingPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("claw_scripting", "Claw Scripting")
            .with_description(
                "Runs the .claw scripts of your objects. A script that you save is used at once. \
                 This is a prototype: it needs the Rust compiler on this computer.",
            )
            .with_stops("The .claw scripts of your objects do nothing any more.")
            .with_author("rust-engine")
            .with_origin(PluginOrigin::Engine)
            // Until exported games carry their scripts compiled in.
            .with_kind(PluginKind::EditorOnly)
            .with_cargo_feature("claw")
            .with_module_path("engine/src/engine/plugins/claw_scripting.rs")
            .depends_on([GRAPH_SCRIPTING_ID])
    }

    fn build(&self, ctx: &mut PluginContext) -> Result<(), PluginError> {
        let (content_root, cache) = (self.content_root.clone(), self.cache.clone());
        ctx.add_resource(move || ClawRuntime::new(&content_root, &cache));
        ctx.add_system_with_criteria(
            ClawScriptSystem::default(),
            Stage::Update,
            SystemDescriptor::new("ClawScriptSystem")
                .structural()
                .reads_resource::<Time>()
                .writes_resource::<ClawRuntime>()
                .writes_resource::<GraphLogSink>()
                .reads::<ClawScript>()
                .reads::<Name>()
                .writes::<ClawInstance>()
                .writes::<Transform>()
                .writes::<TransformDirty>()
                .after(crate::engine::ecs::system_names::PLAYER_INPUT)
                .after(crate::engine::ecs::system_names::CHARACTER_MOVEMENT)
                // The camera sees where scripts put things this frame.
                .before(crate::engine::ecs::system_names::ORBIT_CAMERA)
                // A graph's calls into scripts land on the frame it makes them.
                .after(crate::engine::ecs::system_names::GRAPH_SCRIPT_RUNNER),
            RunIfPlaying,
        );
        Ok(())
    }
}
