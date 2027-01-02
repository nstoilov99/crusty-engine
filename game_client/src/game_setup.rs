//! Game setup functions for scene initialization, physics, and assets
//!
//! Extracts setup code from main.rs for better organization.

use glam::Vec3;
use hecs::World;
use rust_engine::assets::AssetManager;
#[cfg(feature = "editor")]
use rust_engine::assets::{HotReloadWatcher, ReloadEvent};
use rust_engine::engine::ecs::components::DirectionalLight as EcsDirectionalLight;
use rust_engine::engine::ecs::components::{Camera, MeshRenderer, Name, Transform};
use rust_engine::engine::ecs::ComponentRegistry;
use rust_engine::engine::physics::{Collider, RigidBody};
#[cfg(feature = "editor")]
use rust_engine::engine::rendering::pipeline_registry::shader_dir;
use rust_engine::engine::rendering::rendering_3d::mesh::{
    create_primitive, PREVIEW_BALL, PRIMITIVE_CUBE, PRIMITIVE_PLANE, PRIMITIVE_SPHERE,
};
use rust_engine::engine::scene::{load_scene, LoadedScene};
#[cfg(feature = "editor")]
use rust_engine::Renderer;
#[cfg(feature = "editor")]
use std::sync::mpsc::{self, Receiver, Sender};
#[cfg(feature = "editor")]
use std::sync::Arc;

/// Setup asset manager and hot-reload system (editor only)
#[cfg(feature = "editor")]
#[allow(clippy::type_complexity)]
pub fn setup_asset_system(
    renderer: &Renderer,
    watch_files: bool,
) -> Result<(Arc<AssetManager>, HotReloadWatcher, Receiver<ReloadEvent>), Box<dyn std::error::Error>>
{
    let mut asset_manager = AssetManager::new(&renderer.gpu);
    if watch_files {
        asset_manager.textures.cook_in_the_background()?;
    }

    // Setup hot-reload channel
    let (reload_tx, reload_rx): (Sender<ReloadEvent>, Receiver<ReloadEvent>) = mpsc::channel();

    // Setup hot-reload watcher
    // Without `watch_files` (headless) the watcher stays dormant: a file
    // saved mid-run must not change which frame a reload lands on. Nor may
    // the time that a texture takes.
    let mut hot_reload = HotReloadWatcher::new(reload_tx);
    if watch_files {
        let mut directories =
            Vec::from_iter(rust_engine::assets::asset_source::content_root_path());
        // Not there when the editor runs on another machine than it was built on.
        directories.extend(Some(shader_dir()).filter(|dir| dir.is_dir()));
        hot_reload.watch(&directories)?;
    }

    Ok((Arc::new(asset_manager), hot_reload, reload_rx))
}

/// Upload the meshes that no file holds, under their `__primitive__` paths.
pub fn add_primitives(asset_manager: &AssetManager) -> Result<(), Box<dyn std::error::Error>> {
    let ball = cfg!(feature = "editor").then_some(PREVIEW_BALL);
    let all = [PRIMITIVE_PLANE, PRIMITIVE_CUBE, PRIMITIVE_SPHERE];
    for path in all.into_iter().chain(ball) {
        let (verts, idx) = create_primitive(path).ok_or("unknown primitive")?;
        asset_manager.add_procedural_mesh(&verts, &idx, Some(path))?;
    }
    Ok(())
}

/// A camera and a light, for when there is no scene.
fn create_default_scene(world: &mut World) {
    world.spawn((
        Transform::new(Vec3::new(0.0, 5.0, 10.0)),
        Camera::default(),
        Name::new("Main Camera"),
    ));
    world.spawn((
        EcsDirectionalLight {
            direction: Vec3::new(0.0, -1.0, -1.0),
            color: Vec3::ONE,
            intensity: 1.0,
            ..Default::default()
        },
        Name::new("Sun"),
    ));
}

/// The file of a scene: its own, or that of the main scene by its old name.
pub fn scene_file(scene_relative: &str) -> Option<&str> {
    const LEGACY: &str = "scenes/main.scene.ron";
    use rust_engine::assets::asset_source::exists;
    let has_legacy = || scene_relative == "scenes/main.scene" && exists(LEGACY);
    match exists(scene_relative) {
        true => Some(scene_relative),
        false => has_legacy().then_some(LEGACY),
    }
}

/// Load the scene, or create a default one and give `None` if there is no such
/// file.
pub fn load_or_create_scene(
    registry: &ComponentRegistry,
    world: &mut World,
    scene_relative: &str,
) -> Result<Option<LoadedScene>, Box<dyn std::error::Error>> {
    let Some(file) = scene_file(scene_relative) else {
        create_default_scene(world);
        return Ok(None);
    };
    if file != scene_relative {
        log::warn!("Loading legacy '{file}' — rename via tools/migrate_asset_extensions");
    }
    load_scene(registry, world, file).map(Some)
}

/// Configuration for spawning a physics test object
pub struct PhysicsObjectConfig {
    pub position: Vec3,
    pub scale: f32,
    pub mass: f32,
    pub restitution: f32,
    pub is_ball: bool,
    pub name: &'static str,
}

/// Spawn a physics test object (helper to avoid duplication)
fn spawn_physics_object(world: &mut World, config: PhysicsObjectConfig) {
    let half_extent = config.scale / 2.0;
    let collider = if config.is_ball {
        Collider::ball(half_extent).with_restitution(config.restitution)
    } else {
        Collider::cuboid(half_extent, half_extent, half_extent).with_restitution(config.restitution)
    };

    world.spawn((
        Transform::new(config.position).with_scale(Vec3::new(
            config.scale,
            config.scale,
            config.scale,
        )),
        MeshRenderer {
            mesh_path: PRIMITIVE_CUBE.into(),
            ..Default::default()
        },
        RigidBody::dynamic().with_mass(config.mass),
        collider,
        Name::new(config.name),
    ));
}

/// Spawn physics test objects (ground and falling cubes)
///
/// Now uses Z-up coordinates: objects spawn at Z heights and fall in -Z direction.
pub fn spawn_physics_test_objects(world: &mut World) {
    // Ground plane (static - never moves)
    // In Z-up: ground is at Z = -0.5
    world.spawn((
        Transform::new(Vec3::new(0.0, 0.0, -0.5)).with_scale(Vec3::new(10.0, 10.0, 1.0)),
        MeshRenderer {
            mesh_path: PRIMITIVE_PLANE.into(),
            ..Default::default()
        },
        RigidBody::fixed(),
        Collider::cuboid(5.0, 5.0, 0.01),
        Name::new("Ground"),
    ));

    // Falling cubes - use helper to avoid duplication
    // In Z-up: objects spawn at Z heights (3.0, 5.0, 7.0) and fall in -Z direction
    let cubes = [
        PhysicsObjectConfig {
            position: Vec3::new(0.0, 0.0, 3.0), // Z-up: height is Z
            scale: 0.5,
            mass: 1.0,
            restitution: 0.7,
            is_ball: false,
            name: "FallingCube1",
        },
        PhysicsObjectConfig {
            position: Vec3::new(1.0, 0.5, 5.0), // Z-up: height is Z
            scale: 0.4,
            mass: 0.5,
            restitution: 0.5,
            is_ball: false,
            name: "FallingCube2",
        },
        PhysicsObjectConfig {
            position: Vec3::new(-1.0, 0.0, 7.0), // Z-up: height is Z
            scale: 0.6,
            mass: 2.0,
            restitution: 0.9,
            is_ball: true,
            name: "BouncyBox",
        },
    ];

    for config in cubes {
        spawn_physics_object(world, config);
    }
}

// `register_physics_entities` lived here until 39.8 P2. Body registration is
// now `engine::physics::rebuild_bodies_from_world`, reached only through
// `world_population::after_world_populated`, so there is exactly one seam for
// P5 to move into `RapierPhysicsPlugin`.

#[cfg(feature = "editor")]
pub fn print_controls() {
    // Controls are now shown in the Engine Stats panel instead of console
}
