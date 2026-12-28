//! What a new scene starts with.

use glam::{Quat, Vec3};
use hecs::{DynamicBundle, World};

use crate::engine::ecs::components::{
    Camera, DirectionalLight, EntityGuid, MeshRenderer, Name, Sky, Transform,
};
use crate::engine::physics::{Collider, ColliderShape, RigidBody, RigidBodyType};
use crate::engine::rendering::rendering_3d::mesh::PRIMITIVE_CUBE;
use crate::engine::scene::scene_serializer::serialize_subtree;
use crate::engine::scene::EntityData;

/// The floor's edge, in metres, and its thickness.
const FLOOR: Vec3 = Vec3::new(40.0, 40.0, 1.0);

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
            Self::Basic => "Sky, sun, floor and cube",
            Self::Empty => "Nothing in it",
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
    pub const VIEW: [Vec3; 2] = [Vec3::new(-6.0, -4.7, 3.2), Vec3::new(0.0, 0.0, 0.5)];

    /// Ready to spawn into an empty world.
    pub fn entities(self) -> Vec<EntityData> {
        if self == Self::Empty {
            return Vec::new();
        }
        let floor = (
            Transform {
                position: Vec3::NEG_Z * FLOOR.z * 0.5,
                scale: FLOOR,
                ..Default::default()
            },
            MeshRenderer {
                mesh_path: PRIMITIVE_CUBE.to_string(),
                metallic_factor: 0.0,
                roughness_factor: 0.9,
                ..Default::default()
            },
            RigidBody {
                body_type: RigidBodyType::Static,
                ..Default::default()
            },
            Collider {
                shape: ColliderShape::Cuboid {
                    half_extents: FLOOR * 0.5,
                },
                ..Default::default()
            },
        );
        let cube = (
            at(Vec3::Z * 0.5),
            MeshRenderer {
                mesh_path: PRIMITIVE_CUBE.to_string(),
                metallic_factor: 0.0,
                ..Default::default()
            },
        );
        let sky = Sky {
            hour: 9.0,
            ..Default::default()
        };
        let sun = DirectionalLight {
            intensity: 2.5,
            shadow_enabled: true,
            ..Default::default()
        };
        let camera = (
            Transform {
                rotation: Quat::from_rotation_z(38f32.to_radians())
                    * Quat::from_rotation_y(14f32.to_radians()),
                ..at(Vec3::new(-5.0, -3.9, 2.1))
            },
            Camera {
                active: true,
                ..Default::default()
            },
        );
        let entities = [
            entity("Sky", (at(Vec3::Z * 4.0), sky)),
            entity("Sun", (at(Vec3::Z * 5.0), sun)),
            entity("Floor", floor),
            entity("Cube", cube),
            entity("Camera", camera),
        ];
        entities.concat()
    }
}

fn at(position: Vec3) -> Transform {
    Transform {
        position,
        ..Default::default()
    }
}

fn entity(name: &str, components: impl DynamicBundle) -> Vec<EntityData> {
    let mut world = World::new();
    let entity = world.spawn(components);
    let named = world.insert(entity, (Name::new(name), EntityGuid::new()));
    debug_assert!(named.is_ok(), "it was just spawned");
    serialize_subtree(&world, entity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::scene::scene_format::ComponentData;

    #[test]
    fn a_basic_scene_has_a_camera_that_looks_at_its_cube() {
        let entities = SceneTemplate::Basic.entities();
        let names: Vec<_> = entities.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Sky", "Sun", "Floor", "Cube", "Camera"]);
        let place = |name: &str| {
            let entity = entities.iter().find(|e| e.name == name).expect(name);
            let transform = entity.components.iter().find_map(|c| match c {
                ComponentData::Transform {
                    position, rotation, ..
                } => Some((Vec3::from(*position), Quat::from_array(*rotation))),
                _ => None,
            });
            transform.expect(name)
        };
        let (eye, turn) = place("Camera");
        let to_cube = (place("Cube").0 - eye).normalize();
        assert!((turn * Vec3::X).dot(to_cube) > 0.99);
        assert!(SceneTemplate::Empty.entities().is_empty());
    }
}
