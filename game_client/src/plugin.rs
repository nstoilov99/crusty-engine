//! Game client plugin — registers gameplay systems with the engine.
//!
//! Runs through `PluginSet` like every other plugin, but is flagged
//! `internal`: no engine lists the game's own module as a toggleable plugin,
//! so it never appears in the Plugin Manager and the manifest cannot switch it
//! off. (Its `depends_on: ["physics_rapier"]` arrives with the Rapier plugin.)

use game_shared::commands::GameCommandBuffer;
use rust_engine::assets::asset_source::AssetFiles;
use rust_engine::engine::ecs::access::SystemDescriptor;
use rust_engine::engine::ecs::schedule::{RunIfPlaying, Stage};
use rust_engine::engine::plugins::{
    EnginePlugin, PluginContext, PluginError, PluginKind, PluginManifest, PluginOrigin, PluginSet,
};

use crate::anim_bridge::CharacterAnimBridgeSystem;
use crate::systems::{
    CharacterMovementSystem, GameCommandExecutor, OrbitCameraSystem, PlayerInputSystem,
};

/// Client-side game plugin that registers player input, movement, and command systems.
pub struct ClientGamePlugin;

/// The project module's plugin id. Permanent, and referenced by the editor's
/// "gameplay disabled" hint, so it lives here rather than as a loose literal.
pub const GAME_CLIENT_ID: &str = "game_client";

impl EnginePlugin for ClientGamePlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new(GAME_CLIENT_ID, "Game Client")
            .with_module_path("game_client/src/plugin.rs")
            .with_description("Player input, character movement and game command execution.")
            .with_origin(PluginOrigin::Project)
            .with_kind(PluginKind::Runtime)
            // The honest truth of this codebase (D7 cascade):
            // CharacterMovementSystem declares `.before(PhysicsStepSystem)`,
            // writes `PhysicsWorld` and consumes Rapier handles. Turning
            // physics off therefore turns gameplay off with it — "physics off"
            // is a scene-editing configuration, not a playable one.
            .depends_on([rust_engine::engine::plugins::PHYSICS_RAPIER_ID])
            .internal()
    }

    fn build(&self, ctx: &mut PluginContext) -> Result<(), PluginError> {
        ctx.add_resource(GameCommandBuffer::new);

        // Task 41.6 D11: PreUpdate, ahead of the anim stack and the physics
        // step, so this frame's velocity reaches the step and the anim
        // bridge sees this frame's state.
        ctx.add_system_with_criteria(
            PlayerInputSystem,
            Stage::PreUpdate,
            PlayerInputSystem::descriptor(),
            RunIfPlaying,
        );
        ctx.add_system_with_criteria(
            CharacterMovementSystem,
            Stage::PreUpdate,
            CharacterMovementSystem::descriptor(),
            RunIfPlaying,
        );
        // D5/D11: this frame's controller state onto the rig's blackboard,
        // before foot placement and the graph tick read it.
        ctx.add_system_with_criteria(
            CharacterAnimBridgeSystem::default(),
            Stage::PreUpdate,
            CharacterAnimBridgeSystem::descriptor(),
            RunIfPlaying,
        );
        // D3/D11: Update, after the step moved the target and before the
        // propagation that the viewport reads this frame.
        ctx.add_system_with_criteria(
            OrbitCameraSystem,
            Stage::Update,
            OrbitCameraSystem::descriptor(),
            RunIfPlaying,
        );
        ctx.add_system_with_criteria(
            GameCommandExecutor,
            Stage::PostUpdate,
            SystemDescriptor::new("GameCommandExecutor").writes_resource::<GameCommandBuffer>(),
            RunIfPlaying,
        );
        // The Task 41 tracer demo writer (ticket 01) is retired: the net
        // parameter bridge lives in `anim_bridge` too (`AnimBridge`, driven
        // by the net session rather than the schedule — ADR 0002).

        Ok(())
    }
}

/// The plugin set both binaries run. Plugin *inclusion* is Rust code plus
/// Cargo features; *activation* is the `project.ron` manifest.
///
/// Insertion order here is the "manifest order" tie-break for dependency
/// sorting, so engine plugins go in before the project's own module.
///
/// `files` are those that scripts are read from.
#[cfg_attr(not(feature = "graph-scripting"), allow(unused_variables))]
pub fn client_plugin_set(files: AssetFiles) -> PluginSet {
    let mut set = PluginSet::new();
    set.add(rust_engine::engine::plugins::RapierPhysicsPlugin);
    #[cfg(feature = "graph-scripting")]
    set.add(rust_engine::engine::plugins::GraphScriptingPlugin::new(
        files.clone(),
    ));
    #[cfg(feature = "claw")]
    if let Some(content) = files.folder() {
        let cache = content.join("../.claw-cache");
        set.add(rust_engine::engine::plugins::ClawScriptingPlugin::new(
            content, cache,
        ));
    }
    #[cfg(feature = "dev_nodes")]
    set.add(rust_engine::engine::plugins::DevNodesPlugin);
    set.add(ClientGamePlugin);
    set
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_engine::engine::ecs::commands::CommandBuffer;
    use rust_engine::engine::ecs::resources::{EditorState, Resources};
    use rust_engine::engine::ecs::schedule::{Schedule, System};
    use rust_engine::engine::plugins::PluginTargets;

    /// F1 in the editor shows them, and none is for programmers.
    #[test]
    fn each_component_and_field_has_a_help_text() {
        let set = client_plugin_set(AssetFiles::in_folder("no scripts"));
        let all = set.component_registry().without_help();
        assert!(
            all.is_empty(),
            "These need a doc comment without marks such as ` or [:\n{}",
            all.join("\n")
        );
    }

    struct Stub(String);
    impl System for Stub {
        fn run(&mut self, _w: &hecs::World, _r: &mut Resources, _c: &mut CommandBuffer) {}
        fn name(&self) -> &str {
            &self.0
        }
    }

    /// Only a launch builds the runtime schedule, so this puts together what
    /// `app.rs` and `standalone.rs` do, with the stages and descriptors they
    /// use, and runs the validator over the real plugin set: every
    /// overlapping access must be declared and ordered, and every
    /// `.after`/`.before` name must exist.
    #[test]
    fn gameplay_systems_validate_against_the_host_schedule() {
        use rust_engine::engine::animation::graph::AnimGraphSystem;
        use rust_engine::engine::animation::{AnimationUpdateSystem, FootPlacementSystem};
        use rust_engine::engine::audio::AudioSystem;
        use rust_engine::engine::ecs::hierarchy::TransformPropagationSystem;
        use rust_engine::engine::ecs::sky::SkyClockSystem;
        use rust_engine::engine::physics::PhysicsWorld;

        let mut schedule = Schedule::new();
        for (stage, descriptor) in [
            (SkyClockSystem::stage(), SkyClockSystem::descriptor()),
            (
                AnimationUpdateSystem::stage(),
                AnimationUpdateSystem::descriptor(),
            ),
            (
                FootPlacementSystem::stage(),
                FootPlacementSystem::descriptor(),
            ),
            (AnimGraphSystem::stage(), AnimGraphSystem::descriptor()),
            (
                TransformPropagationSystem::stage(),
                TransformPropagationSystem::descriptor(),
            ),
            // The editor only.
            (AudioSystem::stage(), AudioSystem::descriptor()),
        ] {
            schedule.add_system_described(Stub(descriptor.name.clone()), stage, descriptor);
        }

        let mut resources = Resources::new();
        resources.insert(PhysicsWorld::new());
        resources.insert(EditorState::new());
        let mut registry = rust_engine::engine::node_graph::NodeRegistry::new();

        let mut set = client_plugin_set(AssetFiles::in_folder("no scripts"));
        set.build_all(
            PluginTargets {
                schedule: &mut schedule,
                resources: &mut resources,
                node_registry: &mut registry,
            },
            None,
        );
        assert!(set.failures().is_empty(), "{:?}", set.failures());

        let errors = schedule.validate();
        assert!(errors.is_empty(), "schedule validation: {errors:?}");
    }
}
