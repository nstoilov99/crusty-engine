//! Prefab system for reusable entity templates

use super::read::{parse_id, FileVersion};
use super::scene_format::{
    CameraProjectionData, ColliderShapeData, ComponentData, EntityData, RigidBodyTypeData,
};
use crate::engine::assets::asset_source::AssetFiles;
use crate::engine::audio::{AudioBus, AudioEmitter, AudioListener};
use crate::engine::ecs::components::*;
use crate::engine::physics::{
    Collider as PhysCollider, ColliderShape, RigidBody as PhysRigidBody, RigidBodyType,
    StaticCollision,
};
use crate::engine::scripting::{GraphRunner, ObjectValue};
use glam::{Quat, Vec3};
use hecs::{Entity, EntityBuilder, World};
use serde::{Deserialize, Serialize};

/// Prefab file format
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Prefab {
    #[serde(default)]
    pub version: FileVersion,
    pub name: String,
    pub description: String,
    pub template: EntityData,
}

/// Component override type
#[derive(Debug, Clone)]
pub enum ComponentOverride {
    Transform(Transform),
    Position(Vec3),
    Rotation(Quat),
    Scale(Vec3),
}

/// Prefab instance with overrides
#[derive(Debug, Clone)]
pub struct PrefabInstance {
    pub prefab_name: String,
    pub overrides: Vec<ComponentOverride>,
}

impl Prefab {
    /// Load a prefab by its content-relative path.
    pub fn load(files: &AssetFiles, path: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let ron_string = files.read_string(path)?;
        FileVersion::check(&ron_string)?;
        let prefab: Prefab = ron::from_str(&ron_string)?;
        println!("Loaded prefab: {} from {}", prefab.name, path);
        Ok(prefab)
    }

    /// Save prefab to file
    pub fn save(&self, path: &str) -> Result<(), Box<dyn std::error::Error>> {
        let ron_string = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())?;
        crate::engine::utils::atomic_file::atomic_write(path.as_ref(), ron_string)?;
        println!("💾 Saved prefab: {} to {}", self.name, path);
        Ok(())
    }

    /// Instantiate prefab into world
    pub fn instantiate(&self, world: &mut World) -> Entity {
        self.instantiate_with_overrides(world, Vec::new())
    }

    /// Instantiate prefab with component overrides
    pub fn instantiate_with_overrides(
        &self,
        world: &mut World,
        overrides: Vec<ComponentOverride>,
    ) -> Entity {
        let mut builder = EntityBuilder::new();

        // Apply template components
        for component_data in &self.template.components {
            match component_data {
                ComponentData::Transform {
                    position,
                    rotation,
                    scale,
                } => {
                    // rotation array is [x, y, z, w]
                    let mut transform = Transform {
                        position: Vec3::new(position[0], position[1], position[2]),
                        rotation: Quat::from_xyzw(
                            rotation[0],
                            rotation[1],
                            rotation[2],
                            rotation[3],
                        ),
                        scale: Vec3::new(scale[0], scale[1], scale[2]),
                    };

                    // Apply overrides
                    for override_item in &overrides {
                        match override_item {
                            ComponentOverride::Transform(t) => transform = *t,
                            ComponentOverride::Position(p) => transform.position = *p,
                            ComponentOverride::Rotation(r) => transform.rotation = *r,
                            ComponentOverride::Scale(s) => transform.scale = *s,
                        }
                    }

                    builder.add(transform);
                }
                ComponentData::MeshRenderer {
                    mesh_path,
                    material_paths,
                    material_path,
                    mesh_index,
                    material_index,
                    visible,
                    cast_shadows,
                    receive_shadows,
                    base_color_factor,
                    metallic_factor,
                    roughness_factor,
                    emissive_factor,
                } => {
                    let mut mr = MeshRenderer {
                        mesh_path: mesh_path.clone(),
                        material_paths: material_paths.clone(),
                        model_materials: None,
                        material_path: material_path.clone(),
                        // mesh_path is authoritative; legacy index only used when path is absent
                        mesh_index: if mesh_path.is_empty() { *mesh_index } else { 0 },
                        material_index: *material_index,
                        visible: *visible,
                        cast_shadows: *cast_shadows,
                        receive_shadows: *receive_shadows,
                        base_color_factor: *base_color_factor,
                        metallic_factor: *metallic_factor,
                        roughness_factor: *roughness_factor,
                        emissive_factor: *emissive_factor,
                    };
                    mr.migrate_legacy_material_path();
                    builder.add(mr);
                }
                ComponentData::Camera {
                    fov,
                    near,
                    far,
                    active,
                    projection,
                    clear_color,
                    priority,
                } => {
                    builder.add(Camera {
                        fov: *fov,
                        near: *near,
                        far: *far,
                        active: *active,
                        projection: match projection {
                            CameraProjectionData::Perspective => CameraProjection::Perspective,
                            CameraProjectionData::Orthographic { size } => {
                                CameraProjection::Orthographic { size: *size }
                            }
                        },
                        clear_color: *clear_color,
                        priority: *priority,
                    });
                }
                ComponentData::DirectionalLight {
                    direction,
                    color,
                    intensity,
                    shadow_enabled,
                    shadow_normal_offset,
                } => {
                    builder.add(DirectionalLight {
                        direction: Vec3::new(direction[0], direction[1], direction[2]),
                        color: Vec3::new(color[0], color[1], color[2]),
                        intensity: *intensity,
                        shadow_enabled: *shadow_enabled,
                        shadow_normal_offset: *shadow_normal_offset,
                    });
                }
                ComponentData::PointLight {
                    color,
                    intensity,
                    radius,
                    shadow_enabled,
                    falloff,
                } => {
                    builder.add(PointLight {
                        color: Vec3::new(color[0], color[1], color[2]),
                        intensity: *intensity,
                        radius: *radius,
                        shadow_enabled: *shadow_enabled,
                        falloff: (*falloff).into(),
                    });
                }
                ComponentData::SpotLight {
                    color,
                    intensity,
                    radius,
                    inner_angle,
                    outer_angle,
                    falloff,
                } => {
                    builder.add(SpotLight {
                        color: Vec3::from(*color),
                        intensity: *intensity,
                        radius: *radius,
                        inner_angle: *inner_angle,
                        outer_angle: *outer_angle,
                        falloff: (*falloff).into(),
                    });
                }
                ComponentData::Sky(sky) => {
                    builder.add(*sky);
                }
                ComponentData::RigidBody {
                    body_type,
                    mass,
                    linear_damping,
                    angular_damping,
                    can_sleep,
                    gravity_scale,
                    lock_rotation,
                    continuous_collision,
                } => {
                    builder.add(PhysRigidBody {
                        body_type: match body_type {
                            RigidBodyTypeData::Dynamic => RigidBodyType::Dynamic,
                            RigidBodyTypeData::Kinematic => RigidBodyType::Kinematic,
                            RigidBodyTypeData::Static => RigidBodyType::Static,
                        },
                        mass: *mass,
                        linear_damping: *linear_damping,
                        angular_damping: *angular_damping,
                        can_sleep: *can_sleep,
                        gravity_scale: *gravity_scale,
                        lock_rotation: *lock_rotation,
                        continuous_collision: *continuous_collision,
                        handle: None,
                    });
                }
                ComponentData::Collider {
                    shape,
                    friction,
                    restitution,
                    is_sensor,
                } => {
                    builder.add(PhysCollider {
                        shape: match shape {
                            ColliderShapeData::Cuboid { half_extents } => ColliderShape::Cuboid {
                                half_extents: Vec3::new(
                                    half_extents[0],
                                    half_extents[1],
                                    half_extents[2],
                                ),
                            },
                            ColliderShapeData::Ball { radius } => {
                                ColliderShape::Ball { radius: *radius }
                            }
                            ColliderShapeData::Capsule {
                                half_height,
                                radius,
                            } => ColliderShape::Capsule {
                                half_height: *half_height,
                                radius: *radius,
                            },
                        },
                        friction: *friction,
                        restitution: *restitution,
                        is_sensor: *is_sensor,
                        debug_draw_visible: false,
                        handle: None,
                    });
                }
                ComponentData::CharacterMovement(cm) => {
                    builder.add(cm.clone());
                }
                ComponentData::PlayerInput(pi) => {
                    builder.add(pi.clone());
                }
                ComponentData::OrbitCamera(oc) => {
                    builder.add(oc.clone());
                }
                ComponentData::Player => {
                    builder.add(Player);
                }
                ComponentData::StaticCollision => {
                    builder.add(StaticCollision);
                }
                ComponentData::AudioEmitter {
                    clip_path,
                    bus,
                    volume_db,
                    pitch,
                    looping,
                    auto_play,
                    spatial,
                    max_distance,
                    hide_range_in_game,
                } => {
                    let bus_val = match bus.as_str() {
                        "Music" => AudioBus::Music,
                        "Ambient" => AudioBus::Ambient,
                        _ => AudioBus::SFX,
                    };
                    builder.add(AudioEmitter {
                        clip_path: clip_path.clone(),
                        bus: bus_val,
                        volume_db: *volume_db,
                        pitch: *pitch,
                        looping: *looping,
                        auto_play: *auto_play,
                        spatial: *spatial,
                        max_distance: *max_distance,
                        hide_range_in_game: *hide_range_in_game,
                    });
                }
                ComponentData::AudioListener { active } => {
                    builder.add(AudioListener { active: *active });
                }
                ComponentData::ParticleEffect { .. } => {
                    // ParticleEffect prefab instantiation handled via scene serializer
                }
                ComponentData::GraphRunner {
                    graph,
                    enabled,
                    values,
                } => {
                    // A prefab may carry its own behavior; the runner arms it
                    // on the first playing tick after it is spawned, exactly
                    // like an entity that was in the scene all along.
                    builder.add(crate::engine::scripting::GraphRunner {
                        graph: crate::engine::scripting::normalize_graph_path(graph),
                        enabled: *enabled,
                        values: values.clone(),
                    });
                }
                ComponentData::ClawScript { script, enabled } => {
                    builder.add(crate::engine::scripting::ClawScript::new(script, *enabled));
                }
                ComponentData::AnimGraphRunner { graph, enabled } => {
                    builder.add(crate::engine::animation::graph::AnimGraphRunner {
                        graph: crate::engine::scripting::normalize_graph_path(graph),
                        enabled: *enabled,
                    });
                }
                ComponentData::Parent { .. } => {
                    // Parent relationships are not applicable for prefabs
                    // They are handled separately during scene loading
                }
            }
        }

        // Add entity name
        builder.add(Name::new(self.template.name.clone()));

        let entity = world.spawn(builder.build());
        self.point_at_itself(world, entity);
        entity
    }

    /// A graph value that is the template itself is the new entity.
    fn point_at_itself(&self, world: &mut World, entity: Entity) {
        let Some(old) = self.template.guid.as_deref().and_then(parse_id) else {
            return;
        };
        let is_old =
            |v: &ObjectValue| matches!(v, ObjectValue::Object { id } if parse_id(id) == Some(old));
        let names_itself = |r: hecs::Ref<GraphRunner>| r.values.values().any(is_old);
        if !world.get::<&GraphRunner>(entity).is_ok_and(names_itself) {
            return;
        }
        let id = EntityGuid::new();
        if let Ok(mut runner) = world.get::<&mut GraphRunner>(entity) {
            for value in runner.values.values_mut().filter(|v| is_old(v)) {
                *value = ObjectValue::Object {
                    id: id.0.to_string(),
                };
            }
        }
        let _ = world.insert_one(entity, id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_graph_value_of_the_template_itself_follows_each_instance() {
        let object = |id: &str| ObjectValue::Object { id: id.into() };
        let own = EntityGuid::new().0.to_string();
        let other = EntityGuid::new().0.to_string();
        let values = [("me", &own), ("door", &other)];
        let prefab = Prefab {
            version: Default::default(),
            name: "Button".into(),
            description: String::new(),
            template: EntityData {
                name: "Button".into(),
                guid: Some(own.clone()),
                components: vec![ComponentData::GraphRunner {
                    graph: "graphs/t.graph".into(),
                    enabled: true,
                    values: values.map(|(k, id)| (k.into(), object(id))).into(),
                }],
            },
        };
        let mut world = World::new();
        let both = [
            prefab.instantiate(&mut world),
            prefab.instantiate(&mut world),
        ];
        let ids = both.map(|e| {
            let id = world.get::<&EntityGuid>(e).unwrap().0.to_string();
            let runner = world.get::<&GraphRunner>(e).unwrap();
            assert_eq!(runner.values["me"], object(&id));
            assert_eq!(runner.values["door"], object(&other));
            id
        });
        assert_ne!(ids[0], ids[1]);
    }
}
