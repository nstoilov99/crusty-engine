//! What a new scene starts with, and what is around a prefab in its own tab.

use glam::{Quat, Vec3};
use hecs::World;

use crate::engine::assets::asset_source::AssetFiles;
use crate::engine::ecs::components::{
    Camera, DirectionalLight, EntityGuid, MeshRenderer, Sky, Transform,
};
use crate::engine::ecs::hierarchy::NotInScene;
use crate::engine::ecs::ComponentRegistry;
use crate::engine::physics::{Collider, ColliderShape, RigidBody, RigidBodyType};
use crate::engine::rendering::rendering_3d::mesh::PRIMITIVE_CUBE;
use crate::engine::scene::scene_serializer::{spawn_scene, LoadedScene};
use crate::engine::scene::{read_prefab_with, EntityData};

/// The floor's edge, in metres, and its thickness.
const FLOOR: Vec3 = Vec3::new(200.0, 200.0, 1.0);
/// Darker than an object without a material, so that one stands out on it.
const FLOOR_MATERIAL: &str = "materials/floor.material";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SceneTemplate {
    /// Enough to see something and to stand on it.
    Basic,
    Empty,
}

impl SceneTemplate {
    pub const ALL: [Self; 2] = [Self::Basic, Self::Empty];

    pub fn name(self) -> &'static str {
        match self {
            Self::Basic => "Basic",
            Self::Empty => "Empty",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Basic => "Lit floor and cube",
            Self::Empty => "No entities",
        }
    }

    /// Its key in [`scene_pictures`](super::scene_pictures).
    pub fn picture(self) -> &'static str {
        match self {
            Self::Basic => "__template__/basic",
            Self::Empty => "__template__/empty",
        }
    }

    /// Where the editor looks at it from, and at what.
    pub const VIEW: [Vec3; 2] = [Vec3::new(-3.8, -2.9, 1.7), Vec3::new(0.0, 0.0, 0.65)];

    /// Ready to spawn into an empty world: one list for each root.
    pub fn entities(self) -> Vec<Vec<EntityData>> {
        if self == Self::Empty {
            return Vec::new();
        }
        let entity = |name: &str| EntityData::new(name).with_id(EntityGuid::new().0);
        let floor = entity("Floor")
            .with(&Transform {
                position: Vec3::NEG_Z * FLOOR.z * 0.5,
                scale: FLOOR,
                ..Default::default()
            })
            .with(&MeshRenderer {
                mesh_path: PRIMITIVE_CUBE.to_string(),
                material_paths: vec![FLOOR_MATERIAL.to_string()],
                ..Default::default()
            })
            .with(&RigidBody {
                body_type: RigidBodyType::Static,
                ..Default::default()
            })
            .with(&Collider {
                shape: ColliderShape::Cuboid {
                    half_extents: FLOOR * 0.5,
                },
                ..Default::default()
            });
        let cube = entity("Cube")
            .with(&Transform::new(Vec3::Z * 0.5))
            .with(&MeshRenderer {
                mesh_path: PRIMITIVE_CUBE.to_string(),
                metallic_factor: 0.0,
                ..Default::default()
            });
        let sky = entity("Sky")
            .with(&Transform::new(Vec3::Z * 4.0))
            .with(&Sky {
                hour: 9.5,
                ..Default::default()
            });
        let sun = entity("Sun")
            .with(&Transform::new(Vec3::Z * 5.0))
            .with(&DirectionalLight {
                intensity: 4.0,
                shadow_enabled: true,
                ..Default::default()
            });
        let camera = entity("Camera")
            .with(&Transform {
                position: Vec3::new(-5.0, -3.9, 2.1),
                rotation: Quat::from_rotation_z(38f32.to_radians())
                    * Quat::from_rotation_y(14f32.to_radians()),
                ..Default::default()
            })
            .with(&Camera {
                active: true,
                ..Default::default()
            });
        vec![vec![sky], vec![sun], vec![floor], vec![cube], vec![camera]]
    }
}

/// Puts a light and a sky around the prefab in `world`, to see it by. A light or a sky of its
/// own is used instead.
// Not undone: they are no part of what is edited.
fn light_prefab(world: &mut World) {
    let sun = DirectionalLight {
        intensity: 4.0,
        shadow_enabled: true,
        ..Default::default()
    };
    let sky = Sky {
        hour: 9.5,
        ..Default::default()
    };
    world.spawn((NotInScene, Transform::new(Vec3::Z * 5.0), sun));
    world.spawn((NotInScene, Transform::new(Vec3::Z * 4.0), sky));
}

/// Spawns the prefab at `relative` into `world`, with a light to see it by.
// Not undone: a new tab.
pub fn load_prefab(
    registry: &ComponentRegistry,
    world: &mut World,
    files: &AssetFiles,
    relative: &str,
) -> Result<LoadedScene, Box<dyn std::error::Error>> {
    let file = files.read_bytes(relative)?;
    load_prefab_from(registry, world, files, relative, file)
}

/// The same with a `file` that is somewhere else than the prefab, which is at `relative`.
// Not undone: a new tab.
pub fn load_prefab_from(
    registry: &ComponentRegistry,
    world: &mut World,
    files: &AssetFiles,
    relative: &str,
    file: Vec<u8>,
) -> Result<LoadedScene, Box<dyn std::error::Error>> {
    let read = &mut |path: &str| files.read_bytes(path);
    let scene = read_prefab_with(registry, file, relative, read)?;
    let mut loaded = spawn_scene(registry, world, scene);
    light_prefab(world);
    // The tab has the name of the file, as the browser shows it.
    let file = std::path::Path::new(relative).file_name();
    loaded.name = file.map_or(relative.into(), |name| name.to_string_lossy().into());
    Ok(loaded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_basic_scene_has_a_camera_that_looks_at_its_cube() {
        let entities = SceneTemplate::Basic.entities().concat();
        let names: Vec<_> = entities.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Sky", "Sun", "Floor", "Cube", "Camera"]);
        let place = |name: &str| {
            let entity = entities.iter().find(|e| e.name == name).expect(name);
            let place = entity.get::<Transform>().expect(name);
            (place.position, place.rotation)
        };
        let (eye, turn) = place("Camera");
        let to_cube = (place("Cube").0 - eye).normalize();
        assert!((turn * Vec3::X).dot(to_cube) > 0.99);
        assert!(SceneTemplate::Empty.entities().is_empty());
    }
}
