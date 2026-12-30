//! What a world has before a scene is in it, in one place: the world that the
//! program starts with, that of each scene the editor opens, and that of the
//! game. A system skips in silence what its world lacks.

use rust_engine::engine::animation::graph::{AnimClipCache, AnimGraphPlanCache, BlendSpaceCache};
use rust_engine::engine::ecs::components::Transform;
use rust_engine::engine::ecs::events::Events;
use rust_engine::engine::ecs::game_world::GameWorld;
use rust_engine::engine::ecs::hierarchy::{Parent, TransformCache};
use rust_engine::engine::ecs::resources::Time;
use rust_engine::engine::ecs::schedule::Schedule;
use rust_engine::engine::ecs::ComponentRegistry;
use rust_engine::engine::input::enhanced_action::InputActionSet;
use rust_engine::engine::input::event::InputEvent;
use rust_engine::engine::input::gamepad::GamepadState;
use rust_engine::engine::input::subsystem::{read_input, InputSubsystem};
use rust_engine::engine::node_graph::NodeRegistry;
use rust_engine::engine::physics::PhysicsSettings;
use rust_engine::engine::plugins::{PluginEntry, PluginSet, PluginTargets};
use rust_engine::InputManager;
use std::sync::Arc;

/// What every host does first in a frame, before multiplayer's step and the schedule: both
/// read the actions of this frame, and those need its time.
pub fn start_frame(world: &mut GameWorld, seconds: f32) {
    if let Some(time) = world.resource_mut::<Time>() {
        time.advance(seconds);
    }
    read_input(world.resources_mut());
}

/// A world with what the game's schedule reads. `devices` is whether it hears a
/// gamepad: one would feed a headless run input it did not ask for. `input` is the
/// project's actions. Follow with [`build_plugins`] or [`add_plugins`].
pub fn game_world(physics: &PhysicsSettings, devices: bool, input: InputActionSet) -> GameWorld {
    let mut world = GameWorld::new();
    let resources = world.resources_mut();
    resources.insert(physics.world());
    resources.insert(TransformCache::new());
    resources.insert(InputManager::new());
    let mut input = InputSubsystem::new(input);
    input.add_context("global");
    resources.insert(input);
    resources.insert(Events::<InputEvent>::new());
    if let Some(gamepad) = devices.then(GamepadState::try_new).flatten() {
        resources.insert(gamepad);
    }
    // `AnimGraphSystem` arms its machines against these.
    resources.insert(AnimGraphPlanCache::new());
    resources.insert(AnimClipCache::new());
    resources.insert(BlendSpaceCache::new());
    world
}

/// [`game_world`], and what only the editor keeps there: its schedule plays
/// sounds, and `CollisionWorld`, which the game has beside its world.
#[cfg(feature = "editor")]
pub fn editor_world(
    physics: &PhysicsSettings,
    devices: bool,
    assets: &Arc<rust_engine::assets::AssetManager>,
    input: InputActionSet,
) -> GameWorld {
    use rust_engine::engine::audio::{AudioEngine, AudioReloadQueue};
    use rust_engine::engine::collision::CollisionWorld;

    let mut world = game_world(physics, devices, input);
    let resources = world.resources_mut();
    // `AudioSystem` does nothing without it.
    if let Some(audio) = devices.then(AudioEngine::new).flatten() {
        resources.insert(audio);
    }
    resources.insert(AudioReloadQueue::new());
    resources.insert(assets.clone());
    // Filled when the scene is.
    resources.insert(CollisionWorld::new());
    world
}

/// Build the plugins into the first world and the schedule. Returns the node
/// types and the components they registered, which nothing changes from then on:
/// that a plugin is on or off is decided at the start.
pub fn build_plugins(
    world: &mut GameWorld,
    plugins: &mut PluginSet,
    schedule: &mut Schedule,
    active: Option<&[PluginEntry]>,
) -> (Arc<NodeRegistry>, Arc<ComponentRegistry>) {
    let mut nodes = NodeRegistry::new();
    let targets = PluginTargets {
        schedule,
        resources: world.resources_mut(),
        node_registry: &mut nodes,
    };
    plugins.build_all(targets, active);
    let nodes = Arc::new(nodes);
    world.resources_mut().insert(nodes.clone());
    let components = Arc::new(plugins.component_registry());
    world.resources_mut().insert(components.clone());
    (nodes, components)
}

/// Give a later world what [`build_plugins`] gave the first.
#[cfg(feature = "editor")]
pub fn add_plugins(
    world: &mut GameWorld,
    plugins: &PluginSet,
    nodes: &Arc<NodeRegistry>,
    components: &Arc<ComponentRegistry>,
) {
    plugins.insert_resources(world.resources_mut());
    world.resources_mut().insert(nodes.clone());
    world.resources_mut().insert(components.clone());
}

/// Drop what a world has cached of a content file that changed. A machine or a
/// script that runs starts over on its next tick; in a scene that is not
/// active, that is when it is active again.
///
/// The caches of plans are cleared whole: a plan has other files compiled into
/// it, and does not say which.
#[cfg(feature = "editor")]
pub fn content_changed(world: &mut GameWorld, relative: &str) {
    use rust_engine::assets::{import, AssetType};
    use rust_engine::engine::animation::graph::invalidate_blend_space;
    if import::is_import_file(relative) {
        return crate::asset_resolve::import_file_changed(world.hecs_mut(), relative);
    }
    let resources = world.resources_mut();
    let extension = relative.rsplit_once('.').map_or("", |(_, ext)| ext);
    let asset_type = match import::is_clip(relative) {
        // Also one in a source: `Defeated.fbx#Walk`.
        true => AssetType::Animation,
        false => AssetType::from_extension(extension),
    };
    match asset_type {
        AssetType::BlendSpace => invalidate_blend_space(resources, relative),
        AssetType::AnimGraph => {
            if let Some(plans) = resources.get_mut::<AnimGraphPlanCache>() {
                plans.invalidate(relative);
            }
        }
        #[cfg(feature = "graph-scripting")]
        AssetType::Graph | AssetType::Curve => {
            use rust_engine::engine::scripting::{CurveCache, GraphPlanCache};
            if let Some(curves) = resources.get_mut::<CurveCache>() {
                curves.invalidate(relative);
            }
            if let Some(plans) = resources.get_mut::<GraphPlanCache>() {
                plans.invalidate(relative);
            }
        }
        AssetType::Animation => {
            if let Some(clips) = resources.get_mut::<AnimClipCache>() {
                clips.invalidate(relative);
            }
            if let Some(plans) = resources.get_mut::<AnimGraphPlanCache>() {
                plans.invalidate(relative);
            }
        }
        _ => {}
    }
}

/// `--offset`: move everything that stands on its own; what hangs on it follows. What
/// hangs on an object without a transform stands on its own too.
pub fn move_scene(world: &mut hecs::World, by: glam::Vec2) {
    let parent_of = |entity| world.get::<&Parent>(entity).ok().map(|parent| parent.0);
    let hangs = |entity| {
        std::iter::successors(parent_of(entity), |&above| parent_of(above))
            .any(|above| world.satisfies::<&Transform>(above).unwrap_or(false))
    };
    let mut query = world.query::<&Transform>();
    let entities = query.iter().map(|(entity, _)| entity);
    let own: Vec<_> = entities.filter(|&entity| !hangs(entity)).collect();
    drop(query);
    for entity in own {
        if let Ok(mut transform) = world.get::<&mut Transform>(entity) {
            transform.position += by.extend(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::client_plugin_set;
    use glam::{Vec2, Vec3};
    use rust_engine::assets::asset_source::AssetFiles;
    use std::collections::BTreeSet;

    /// What the editor's worlds have and the game's does not, and why.
    const NOT_IN_THE_GAME: [(&str, &str); 5] = [
        ("AudioEngine", "the game plays no sound yet"),
        ("AudioReloadQueue", "it watches no files"),
        ("AssetManager", "only `AudioSystem` reads it there"),
        ("CollisionWorld", "the game has it beside its world"),
        ("GraphLogSink", "it has no console, and prints"),
    ];

    fn names(world: &GameWorld) -> BTreeSet<&'static str> {
        world.resources().type_names()
    }

    #[test]
    fn an_offset_moves_roots_and_carries_their_children() {
        let mut world = hecs::World::new();
        let root = world.spawn((Transform::new(Vec3::ONE),));
        let child = world.spawn((Transform::new(Vec3::X), Parent(root)));
        let group = world.spawn(());
        let grouped = world.spawn((Transform::new(Vec3::X), Parent(group)));
        let below = world.spawn((Transform::new(Vec3::X), Parent(grouped)));
        move_scene(&mut world, Vec2::new(4000.0, -8.0));
        let at = |e| world.get::<&Transform>(e).expect("a transform").position;
        assert_eq!(at(root), Vec3::new(4001.0, -7.0, 1.0));
        assert_eq!(at(child), Vec3::X);
        assert_eq!(at(grouped), Vec3::new(4001.0, -8.0, 0.0));
        assert_eq!(at(below), Vec3::X);
    }

    #[test]
    fn a_world_of_the_game_has_no_part_of_the_editor() {
        let mut plugins = client_plugin_set(AssetFiles::in_folder("no scripts"));
        let mut world = game_world(&PhysicsSettings::default(), false, InputActionSet::new());
        build_plugins(&mut world, &mut plugins, &mut Schedule::new(), None);
        let only_there = |name: &&str| NOT_IN_THE_GAME.iter().any(|(part, _)| name.contains(part));
        let found: Vec<_> = names(&world).into_iter().filter(only_there).collect();
        // A plugin registers the sink for all worlds of the editor's build.
        let expected = usize::from(cfg!(all(feature = "editor", feature = "graph-scripting")));
        assert_eq!(found.len(), expected, "{found:?}");
    }

    #[cfg(feature = "editor")]
    mod editor {
        use super::*;
        use rust_engine::assets::AssetManager;
        use rust_engine::engine::physics::PhysicsWorld;
        use rust_engine::engine::rendering::common::gpu_context::skip_device_test;

        /// The editor's plugins and schedule, and how it makes a world.
        struct Editor {
            assets: Arc<AssetManager>,
            physics: PhysicsSettings,
            plugins: PluginSet,
            schedule: Schedule,
            nodes: Arc<NodeRegistry>,
            components: Arc<ComponentRegistry>,
            start: GameWorld,
        }

        impl Editor {
            fn new(files: AssetFiles, active: &[PluginEntry]) -> Option<Self> {
                let renderer = match rust_engine::Renderer::new_headless([64, 48], false) {
                    Ok(renderer) => renderer,
                    Err(e) => {
                        skip_device_test(e);
                        return None;
                    }
                };
                let assets = Arc::new(AssetManager::new(&renderer.gpu));
                let physics = PhysicsSettings {
                    gravity_z: -1.62,
                    fixed_timestep_hz: 120.0,
                };
                let mut plugins = client_plugin_set(files);
                let mut schedule = Schedule::new();
                let mut start = editor_world(&physics, false, &assets, InputActionSet::new());
                let (nodes, components) =
                    build_plugins(&mut start, &mut plugins, &mut schedule, Some(active));
                assert!(plugins.failures().is_empty(), "{:?}", plugins.failures());
                Some(Self {
                    assets,
                    physics,
                    plugins,
                    schedule,
                    nodes,
                    components,
                    start,
                })
            }

            fn tab(&self) -> GameWorld {
                let mut world =
                    editor_world(&self.physics, false, &self.assets, InputActionSet::new());
                add_plugins(&mut world, &self.plugins, &self.nodes, &self.components);
                world
            }
        }

        #[test]
        fn every_world_has_the_same() {
            let Some(editor) = Editor::new(AssetFiles::in_folder("no scripts"), &[]) else {
                return;
            };
            let tab = editor.tab();
            assert_eq!(names(&editor.start), names(&tab));

            let mut game = game_world(&editor.physics, false, InputActionSet::new());
            add_plugins(
                &mut game,
                &editor.plugins,
                &editor.nodes,
                &editor.components,
            );
            let shared = |world: &GameWorld| {
                let mut names = names(world);
                names.retain(|name| NOT_IN_THE_GAME.iter().all(|(part, _)| !name.contains(part)));
                names
            };
            assert_eq!(shared(&editor.start), shared(&game));

            for world in [&editor.start, &tab, &game] {
                let physics = world.resource::<PhysicsWorld>().expect("physics");
                assert_eq!(physics.gravity().z, -1.62);
                assert_eq!(physics.fixed_dt(), 1.0 / 120.0);
            }
        }

        #[cfg(feature = "graph-scripting")]
        #[test]
        fn a_plugin_that_is_off_adds_nothing_to_any_world() {
            use rust_engine::engine::plugins::GRAPH_SCRIPTING_ID;
            // Claw needs the other.
            let off = [GRAPH_SCRIPTING_ID, "claw_scripting"].map(|id| PluginEntry {
                id: id.into(),
                enabled: false,
            });
            let Some(editor) = Editor::new(AssetFiles::in_folder("no scripts"), &off) else {
                return;
            };
            let tab = names(&editor.tab());
            assert_eq!(names(&editor.start), tab);
            assert!(
                !tab.iter().any(|name| name.contains("scripting")),
                "{tab:?}"
            );
        }

        /// Failures are cached as plans are, so one stands for both.
        #[cfg(feature = "graph-scripting")]
        #[test]
        fn no_plan_outlives_a_file_that_may_be_compiled_into_it() {
            use rust_engine::assets::AssetType;
            use rust_engine::engine::scripting::GraphPlanCache;
            let mut world = game_world(&PhysicsSettings::default(), false, InputActionSet::new());
            world.resources_mut().insert(GraphPlanCache::new());
            let mut cleared = |kind: AssetType| {
                kind.extensions().iter().all(|extension| {
                    let resources = world.resources_mut();
                    let graphs = resources.get_mut::<GraphPlanCache>().expect("a cache");
                    graphs.store("graphs/a.graph", Err("old".into()));
                    let machines = resources.get_mut::<AnimGraphPlanCache>().expect("one");
                    machines.store("graphs/a.animgraph", Err("old".into()));
                    content_changed(&mut world, &format!("some/file.{extension}"));
                    let resources = world.resources();
                    match kind {
                        AssetType::Graph | AssetType::Curve => {
                            resources.get::<GraphPlanCache>().expect("one").is_empty()
                        }
                        _ => resources
                            .get::<AnimGraphPlanCache>()
                            .expect("one")
                            .is_empty(),
                    }
                })
            };
            for kind in [
                AssetType::Graph,
                AssetType::Curve,
                AssetType::AnimGraph,
                AssetType::BlendSpace,
                AssetType::Animation,
            ] {
                assert!(cleared(kind), "{kind:?}");
            }
        }

        /// The graphs, curves and scripts of the real content, to change.
        #[cfg(feature = "graph-scripting")]
        fn content(name: &str) -> std::path::PathBuf {
            let dir = std::env::temp_dir().join(format!("crusty_{name}_{}", std::process::id()));
            let content = dir.join("content");
            for folder in ["graphs", "graphs/lib", "curves", "scripts", "scenes"] {
                std::fs::create_dir_all(content.join(folder)).expect("a folder");
                let from = std::path::Path::new("../content").join(folder);
                for file in std::fs::read_dir(from).expect("the content") {
                    let file = file.expect("a file").path();
                    if file.is_file() {
                        let to = content.join(folder).join(file.file_name().expect("a name"));
                        std::fs::copy(&file, to).expect("copied");
                    }
                }
            }
            content
        }

        #[cfg(feature = "graph-scripting")]
        impl Editor {
            /// Presses Play, runs some frames, and stops. What was said.
            fn play(&mut self, world: &mut GameWorld, frames: u32) -> Vec<String> {
                use rust_engine::engine::ecs::resources::{EditorState, PlayMode};
                use rust_engine::engine::scripting::GraphLogSink;
                let mode = |world: &mut GameWorld, mode| {
                    let state = world.resource_mut::<EditorState>().expect("a state");
                    state.play_mode = mode;
                };
                mode(world, PlayMode::Playing);
                for _ in 0..frames {
                    world.run_schedule(&mut self.schedule);
                }
                mode(world, PlayMode::Edit);
                let said = world.resource_mut::<GraphLogSink>().expect("a sink");
                said.drain().map(|line| line.text).collect()
            }
        }

        #[cfg(feature = "graph-scripting")]
        #[test]
        fn a_graph_runs_in_a_tab_and_takes_over_what_changed_while_it_was_parked() {
            use rust_engine::engine::ecs::components::{Name, Transform};
            use rust_engine::engine::scripting::GraphRunner;

            const GRAPH: &str = "graphs/runner_demo.graph";
            const CURVE: &str = "curves/duck_hop.curve";
            let content = content("parked_graph");
            let curve = std::fs::read(content.join(CURVE)).expect(CURVE);
            std::fs::remove_file(content.join(CURVE)).expect("removed");

            let Some(mut editor) = Editor::new(AssetFiles::in_folder(&content), &[]) else {
                return;
            };
            let mut tab = editor.tab();
            let spawn = |world: &mut GameWorld| {
                // As Stop does.
                world.hecs_mut().clear();
                let runner = GraphRunner {
                    graph: GRAPH.into(),
                    ..Default::default()
                };
                let at = Transform::default();
                world.hecs_mut().spawn((Name("Demo".into()), at, runner));
            };
            spawn(&mut tab);
            let said = editor.play(&mut tab, 2);
            assert!(said.iter().any(|line| line.contains(CURVE)), "{said:?}");

            // Another scene is active meanwhile.
            std::fs::write(content.join(CURVE), curve).expect("written");
            content_changed(&mut tab, CURVE);
            spawn(&mut tab);
            let said = editor.play(&mut tab, 2);
            assert!(said.contains(&"3".to_string()), "{said:?}");
            assert!(!said.contains(&"4".to_string()), "{said:?}");

            let graph = std::fs::read_to_string(content.join(GRAPH)).expect(GRAPH);
            let longer = graph.replace("\"last\": Int(3)", "\"last\": Int(4)");
            assert_ne!(graph, longer);
            std::fs::write(content.join(GRAPH), longer).expect("written");
            content_changed(&mut tab, GRAPH);
            spawn(&mut tab);
            let said = editor.play(&mut tab, 2);
            assert!(said.contains(&"4".to_string()), "{said:?}");
            let _ = std::fs::remove_dir_all(content.parent().expect("a folder"));
        }

        #[cfg(feature = "claw")]
        #[test]
        fn a_script_runs_in_a_tab_and_takes_over_what_changed_while_it_was_parked() {
            use rust_engine::engine::scene::load_scene_from_string;
            use rust_engine::engine::scripting::claw::ClawRuntime;
            use std::time::{Duration, Instant};

            const SCRIPT: &str = "scripts/Door.claw";
            let content = content("parked_script");
            let door = std::fs::read_to_string(content.join(SCRIPT)).expect(SCRIPT);
            std::fs::write(content.join(SCRIPT), "component Door {").expect("written");

            let Some(mut editor) = Editor::new(AssetFiles::in_folder(&content), &[]) else {
                return;
            };
            let mut tab = editor.tab();
            let path = "scenes/claw_door.scene";
            let scene = std::fs::read_to_string(content.join(path)).expect("a scene");
            load_scene_from_string(&editor.components, tab.hecs_mut(), &scene, path)
                .expect("loaded");
            editor.play(&mut tab, 2);
            let runtime = |tab: &GameWorld| {
                let runtime = tab.resource::<ClawRuntime>().expect("a runtime");
                (runtime.loads, runtime.last_error.clone())
            };
            let (loads, error) = runtime(&tab);
            assert_eq!(loads, 0);
            assert!(error.is_some(), "it did not compile");

            // Runs it until that many builds are in place. What the script said.
            let run = |loads: u64, tab: &mut GameWorld, editor: &mut Editor, source: &str| {
                std::fs::write(content.join(SCRIPT), source).expect("written");
                let before = Instant::now();
                while runtime(tab).0 < loads {
                    assert!(
                        before.elapsed() < Duration::from_secs(60),
                        "{:?}",
                        runtime(tab)
                    );
                    std::thread::sleep(Duration::from_millis(50));
                    editor.play(tab, 1);
                }
                editor.play(tab, 2)
            };
            let speaks = |text: &str| {
                let update = "void Update(float dt) {";
                assert!(door.contains(update));
                door.replace(update, &format!("{update} Print(\"{text}\");"))
            };
            let said = run(1, &mut tab, &mut editor, &speaks("one"));
            assert!(said.contains(&"one".to_string()), "{said:?}");
            let said = run(2, &mut tab, &mut editor, &speaks("two"));
            assert!(said.contains(&"two".to_string()), "{said:?}");

            // The first entity of each world has the same id.
            for _ in 0..2 {
                let mut tab = editor.tab();
                let script = rust_engine::engine::scripting::ClawScript::new(SCRIPT, true);
                tab.hecs_mut().spawn((script,));
                let said = editor.play(&mut tab, 2);
                let told = said.iter().any(|line| line.contains("needs an entity"));
                assert!(told, "{said:?}");
            }
            let _ = std::fs::remove_dir_all(content.parent().expect("a folder"));
        }
    }
}
