//! Scene serialization and deserialization

use super::scene_format::{
    CameraProjectionData, ColliderShapeData, ComponentData, EntityData, RenderModeData,
    RigidBodyTypeData, SceneFile, SpawnShapeData, UpdateModuleData,
};
use crate::engine::audio::{AudioBus, AudioEmitter, AudioListener};
use crate::engine::ecs::components::*;
use crate::engine::ecs::guid::shared_ids;
use crate::engine::ecs::hierarchy::{set_parent, Children, Parent};
use crate::engine::physics::{
    Collider as PhysCollider, ColliderShape, RigidBody as PhysRigidBody, RigidBodyType,
    StaticCollision,
};
use crate::engine::scripting::{GraphRunner, ObjectValue};
use glam::{Quat, Vec3};
use hecs::{Entity, World};
use log;
use std::fs;

/// What a scene file would hold for `entity`, without its children. As text,
/// so that two of them compare equal also where a value is NaN.
pub fn serialize_entity_to_string(world: &World, entity: Entity) -> Option<String> {
    ron::to_string(&serialize_entity(world, entity)?).ok()
}

/// Serialize a single entity to EntityData
fn serialize_entity(world: &World, entity: Entity) -> Option<EntityData> {
    let mut components = Vec::new();

    // Get entity name first
    let entity_name = world
        .get::<&Name>(entity)
        .map(|name| name.0.clone())
        .unwrap_or_else(|_| format!("Entity_{:?}", entity));

    // Get GUID if present
    let guid = world
        .get::<&EntityGuid>(entity)
        .ok()
        .map(|g| g.0.to_string());

    // Try to get each component type
    if let Ok(transform) = world.get::<&Transform>(entity) {
        components.push(ComponentData::Transform {
            position: [
                transform.position.x,
                transform.position.y,
                transform.position.z,
            ],
            rotation: [
                transform.rotation.x,
                transform.rotation.y,
                transform.rotation.z,
                transform.rotation.w,
            ],
            scale: [transform.scale.x, transform.scale.y, transform.scale.z],
        });
    }

    if let Ok(mesh_renderer) = world.get::<&MeshRenderer>(entity) {
        components.push(ComponentData::MeshRenderer {
            mesh_path: mesh_renderer.mesh_path.clone(),
            material_paths: mesh_renderer.material_paths.clone(),
            material_path: String::new(),
            mesh_index: 0,
            material_index: mesh_renderer.material_index,
            visible: mesh_renderer.visible,
            cast_shadows: mesh_renderer.cast_shadows,
            receive_shadows: mesh_renderer.receive_shadows,
            base_color_factor: mesh_renderer.base_color_factor,
            metallic_factor: mesh_renderer.metallic_factor,
            roughness_factor: mesh_renderer.roughness_factor,
            emissive_factor: mesh_renderer.emissive_factor,
        });
    }

    if let Ok(camera) = world.get::<&Camera>(entity) {
        components.push(ComponentData::Camera {
            fov: camera.fov,
            near: camera.near,
            far: camera.far,
            active: camera.active,
            projection: match camera.projection {
                CameraProjection::Perspective => CameraProjectionData::Perspective,
                CameraProjection::Orthographic { size } => {
                    CameraProjectionData::Orthographic { size }
                }
            },
            clear_color: camera.clear_color,
            priority: camera.priority,
        });
    }

    if let Ok(dir_light) = world.get::<&DirectionalLight>(entity) {
        components.push(ComponentData::DirectionalLight {
            direction: [
                dir_light.direction.x,
                dir_light.direction.y,
                dir_light.direction.z,
            ],
            color: [dir_light.color.x, dir_light.color.y, dir_light.color.z],
            intensity: dir_light.intensity,
            shadow_enabled: dir_light.shadow_enabled,
            shadow_normal_offset: dir_light.shadow_normal_offset,
        });
    }

    if let Ok(point_light) = world.get::<&PointLight>(entity) {
        components.push(ComponentData::PointLight {
            color: [
                point_light.color.x,
                point_light.color.y,
                point_light.color.z,
            ],
            intensity: point_light.intensity,
            radius: point_light.radius,
            shadow_enabled: point_light.shadow_enabled,
            falloff: point_light.falloff.into(),
        });
    }

    if let Ok(light) = world.get::<&SpotLight>(entity) {
        components.push(ComponentData::SpotLight {
            color: light.color.into(),
            intensity: light.intensity,
            radius: light.radius,
            inner_angle: light.inner_angle,
            outer_angle: light.outer_angle,
            falloff: light.falloff.into(),
        });
    }

    if let Ok(sky) = world.get::<&Sky>(entity) {
        components.push(ComponentData::Sky(*sky));
    }

    if world.get::<&Player>(entity).is_ok() {
        components.push(ComponentData::Player);
    }

    if world.get::<&StaticCollision>(entity).is_ok() {
        components.push(ComponentData::StaticCollision);
    }

    if let Ok(rb) = world.get::<&PhysRigidBody>(entity) {
        components.push(ComponentData::RigidBody {
            body_type: match rb.body_type {
                RigidBodyType::Dynamic => RigidBodyTypeData::Dynamic,
                RigidBodyType::Kinematic => RigidBodyTypeData::Kinematic,
                RigidBodyType::Static => RigidBodyTypeData::Static,
            },
            mass: rb.mass,
            linear_damping: rb.linear_damping,
            angular_damping: rb.angular_damping,
            can_sleep: rb.can_sleep,
            gravity_scale: rb.gravity_scale,
            lock_rotation: rb.lock_rotation,
            continuous_collision: rb.continuous_collision,
        });
    }

    if let Ok(col) = world.get::<&PhysCollider>(entity) {
        components.push(ComponentData::Collider {
            shape: match &col.shape {
                ColliderShape::Cuboid { half_extents } => ColliderShapeData::Cuboid {
                    half_extents: [half_extents.x, half_extents.y, half_extents.z],
                },
                ColliderShape::Ball { radius } => ColliderShapeData::Ball { radius: *radius },
                ColliderShape::Capsule {
                    half_height,
                    radius,
                } => ColliderShapeData::Capsule {
                    half_height: *half_height,
                    radius: *radius,
                },
            },
            friction: col.friction,
            restitution: col.restitution,
            is_sensor: col.is_sensor,
        });
    }

    // Task 45-A: the attached graph. Unconditional — a scene naming a graph
    // must round-trip whether or not the runtime that executes it is even
    // compiled in.
    if let Ok(runner) = world.get::<&crate::engine::scripting::GraphRunner>(entity) {
        components.push(ComponentData::GraphRunner {
            graph: runner.graph.clone(),
            enabled: runner.enabled,
            values: runner.values.clone(),
        });
    }

    // The attached Claw script, likewise unconditional.
    if let Ok(script) = world.get::<&crate::engine::scripting::ClawScript>(entity) {
        components.push(ComponentData::ClawScript {
            script: script.script().to_string(),
            enabled: script.enabled(),
        });
    }

    // Task 41: the attached animation graph, on the same terms.
    if let Ok(runner) = world.get::<&crate::engine::animation::graph::AnimGraphRunner>(entity) {
        components.push(ComponentData::AnimGraphRunner {
            graph: runner.graph.clone(),
            enabled: runner.enabled,
        });
    }

    // Task 41.6: offline character controller + orbit camera, config only.
    if let Ok(cm) = world.get::<&game_shared::components::CharacterMovement>(entity) {
        components.push(ComponentData::CharacterMovement((*cm).clone()));
    }
    if let Ok(pi) = world.get::<&game_shared::components::PlayerInput>(entity) {
        components.push(ComponentData::PlayerInput((*pi).clone()));
    }
    if let Ok(oc) = world.get::<&game_shared::components::OrbitCamera>(entity) {
        components.push(ComponentData::OrbitCamera((*oc).clone()));
    }

    if let Ok(emitter) = world.get::<&AudioEmitter>(entity) {
        components.push(ComponentData::AudioEmitter {
            clip_path: emitter.clip_path.clone(),
            bus: emitter.bus.display_name().to_string(),
            volume_db: emitter.volume_db,
            pitch: emitter.pitch,
            looping: emitter.looping,
            auto_play: emitter.auto_play,
            spatial: emitter.spatial,
            max_distance: emitter.max_distance,
            hide_range_in_game: emitter.hide_range_in_game,
        });
    }

    if let Ok(listener) = world.get::<&AudioListener>(entity) {
        components.push(ComponentData::AudioListener {
            active: listener.active,
        });
    }

    if let Ok(effect) = world.get::<&ParticleEffect>(entity) {
        let modules_data: Vec<UpdateModuleData> = effect
            .update_modules
            .iter()
            .map(|m| match m {
                UpdateModule::Gravity(v) => UpdateModuleData::Gravity(*v),
                UpdateModule::Drag(v) => UpdateModuleData::Drag(*v),
                UpdateModule::Wind(v) => UpdateModuleData::Wind(*v),
                UpdateModule::CurlNoise {
                    strength,
                    scale,
                    speed,
                } => UpdateModuleData::CurlNoise {
                    strength: *strength,
                    scale: *scale,
                    speed: *speed,
                },
                UpdateModule::ColorOverLife { start, end } => UpdateModuleData::ColorOverLife {
                    start: *start,
                    end: *end,
                },
                UpdateModule::SizeOverLife { start, end } => UpdateModuleData::SizeOverLife {
                    start: *start,
                    end: *end,
                },
            })
            .collect();

        components.push(ComponentData::ParticleEffect {
            enabled: effect.enabled,
            capacity: effect.capacity,
            emission_rate: effect.emission_rate,
            burst_count: effect.burst_count,
            burst_interval: effect.burst_interval,
            spawn_shape: match effect.spawn_shape {
                SpawnShape::Point => SpawnShapeData::Point,
                SpawnShape::Sphere { radius } => SpawnShapeData::Sphere { radius },
                SpawnShape::Cone { angle_rad, radius } => {
                    SpawnShapeData::Cone { angle_rad, radius }
                }
                SpawnShape::Box { half_extents } => SpawnShapeData::Box { half_extents },
            },
            lifetime_min: effect.lifetime_min,
            lifetime_max: effect.lifetime_max,
            initial_velocity: effect.initial_velocity,
            velocity_variance: effect.velocity_variance,
            update_modules: modules_data,
            render_mode: match effect.render_mode {
                RenderMode::Billboard => RenderModeData::Billboard,
            },
            texture_path: effect.texture_path.clone(),
            soft_fade_distance: effect.soft_fade_distance,
            show_gizmos: effect.show_gizmos,
        });
    }

    // Save parent relationship (hierarchy)
    if let Ok(parent) = world.get::<&Parent>(entity) {
        // Get parent entity's name for serialization
        if let Ok(parent_name) = world.get::<&Name>(parent.0) {
            let parent_guid = world
                .get::<&EntityGuid>(parent.0)
                .ok()
                .map(|g| g.0.to_string());
            components.push(ComponentData::Parent {
                parent_name: parent_name.0.clone(),
                parent_guid,
            });
        }
    }

    // Only save entities with components
    if !components.is_empty() {
        Some(EntityData {
            name: entity_name,
            guid,
            components,
        })
    } else {
        None
    }
}

/// Recursively collect entities in hierarchy order (parent first, then children in order)
fn collect_entities_in_order(world: &World, entity: Entity, entities: &mut Vec<EntityData>) {
    // Net proxies are runtime-only (M5 contract §2.1): never serialized,
    // and a proxy subtree never enters a scene file.
    if world
        .get::<&game_shared::components::NetProxy>(entity)
        .is_ok()
    {
        return;
    }

    // Serialize this entity first
    if let Some(entity_data) = serialize_entity(world, entity) {
        entities.push(entity_data);
    }

    // Then serialize children in their order
    if let Ok(children) = world.get::<&Children>(entity) {
        for &child in &children.0 {
            collect_entities_in_order(world, child, entities);
        }
    }
}

/// Serialize ECS world to scene file, preserving hierarchy order
/// root_order: the order of root entities (from HierarchyPanel)
pub fn save_scene(
    world: &World,
    path: &str,
    scene_name: &str,
    root_order: &[Entity],
) -> Result<(), Box<dyn std::error::Error>> {
    let mut entities = Vec::new();

    // Iterate root entities in the specified order
    for &root in root_order {
        collect_entities_in_order(world, root, &mut entities);
    }

    let scene_file = SceneFile {
        version: "1.0".to_string(),
        name: scene_name.to_string(),
        entities,
    };

    // Serialize to RON format
    let ron_string = ron::ser::to_string_pretty(&scene_file, ron::ser::PrettyConfig::default())?;

    // Create parent directory if it doesn't exist
    if let Some(parent) = std::path::Path::new(path).parent() {
        fs::create_dir_all(parent)?;
    }

    crate::engine::utils::atomic_file::atomic_write(path.as_ref(), ron_string)?;

    println!(
        "Scene saved: {} ({} entities)",
        path,
        scene_file.entities.len()
    );

    Ok(())
}

/// Serialize ECS world to a RON string (in-memory, no file I/O).
/// Used for play-mode snapshots.
pub fn serialize_scene_to_string(
    world: &World,
    scene_name: &str,
    root_order: &[Entity],
) -> Result<String, Box<dyn std::error::Error>> {
    let mut entities = Vec::new();

    for &root in root_order {
        collect_entities_in_order(world, root, &mut entities);
    }

    let scene_file = SceneFile {
        version: "1.0".to_string(),
        name: scene_name.to_string(),
        entities,
    };

    let ron_string = ron::ser::to_string_pretty(&scene_file, ron::ser::PrettyConfig::default())?;
    Ok(ron_string)
}

/// Load a scene from a RON string (in-memory, no file I/O).
/// Used for play-mode snapshot restore.
/// Returns (scene_name, root_entities_in_order).
pub fn load_scene_from_string(
    world: &mut World,
    ron_string: &str,
) -> Result<(String, Vec<Entity>), Box<dyn std::error::Error>> {
    let scene_file: SceneFile = ron::from_str(ron_string)?;

    world.clear();

    let mut parent_relationships: Vec<(Entity, String, Option<String>)> = Vec::new();
    let mut root_entities: Vec<Entity> = Vec::new();

    for entity_data in &scene_file.entities {
        let entity = spawn_entity_from_data(world, entity_data);

        let mut has_parent = false;
        for component in &entity_data.components {
            if let ComponentData::Parent {
                parent_name,
                parent_guid,
            } = component
            {
                parent_relationships.push((entity, parent_name.clone(), parent_guid.clone()));
                has_parent = true;
            }
        }

        if !has_parent {
            root_entities.push(entity);
        }
    }

    for (child_entity, parent_name, parent_guid) in parent_relationships {
        let parent_entity = resolve_parent(world, &parent_name, parent_guid.as_deref());
        if let Some(parent) = parent_entity {
            set_parent(world, child_entity, parent);
        } else {
            log::warn!(
                "Parent '{}' not found for entity {:?}, entity becomes root",
                parent_name,
                child_entity
            );
        }
    }

    Ok((scene_file.name, root_entities))
}

/// Deserialize scene file into ECS world.
/// `relative` is a content-relative path (e.g. `"scenes/main.scene"`).
/// Returns (scene_name, root_entities_in_order).
pub fn load_scene(
    world: &mut World,
    relative: &str,
) -> Result<(String, Vec<Entity>), Box<dyn std::error::Error>> {
    use crate::engine::assets::asset_source;

    println!("Loading scene from: {}", relative);
    if relative.ends_with(".scene.ron") {
        log::warn!(
            "Legacy '.scene.ron' path: {} — rename via tools/migrate_asset_extensions",
            relative
        );
    }

    let ron_string = if asset_source::is_pak() {
        asset_source::read_string(relative)?
    } else {
        let fs_path = asset_source::resolve(relative);
        fs::read_to_string(&fs_path)?
    };

    let result = load_scene_from_string(world, &ron_string)?;

    println!("Scene loaded: {} ({} roots)", result.0, result.1.len());

    Ok(result)
}

/// Spawn a single entity from serialized data
/// Returns the spawned Entity for hierarchy restoration
fn spawn_entity_from_data(world: &mut World, entity_data: &EntityData) -> Entity {
    use hecs::EntityBuilder;

    let mut builder = EntityBuilder::new();

    // Add components based on what's in the data
    for component_data in &entity_data.components {
        match component_data {
            ComponentData::Transform {
                position,
                rotation,
                scale,
            } => {
                // Create quaternion from [x, y, z, w] array
                let quat = Quat::from_array(*rotation);
                let transform = Transform {
                    position: Vec3::new(position[0], position[1], position[2]),
                    rotation: quat,
                    scale: Vec3::new(scale[0], scale[1], scale[2]),
                };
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
            ComponentData::GraphRunner {
                graph,
                enabled,
                values,
            } => {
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
            ComponentData::ParticleEffect {
                enabled,
                capacity,
                emission_rate,
                burst_count,
                burst_interval,
                spawn_shape,
                lifetime_min,
                lifetime_max,
                initial_velocity,
                velocity_variance,
                update_modules,
                render_mode: _render_mode,
                texture_path,
                soft_fade_distance,
                show_gizmos,
            } => {
                let modules: Vec<UpdateModule> = update_modules
                    .iter()
                    .map(|m| match m {
                        UpdateModuleData::Gravity(v) => UpdateModule::Gravity(*v),
                        UpdateModuleData::Drag(v) => UpdateModule::Drag(*v),
                        UpdateModuleData::Wind(v) => UpdateModule::Wind(*v),
                        UpdateModuleData::CurlNoise {
                            strength,
                            scale,
                            speed,
                        } => UpdateModule::CurlNoise {
                            strength: *strength,
                            scale: *scale,
                            speed: *speed,
                        },
                        UpdateModuleData::ColorOverLife { start, end } => {
                            UpdateModule::ColorOverLife {
                                start: *start,
                                end: *end,
                            }
                        }
                        UpdateModuleData::SizeOverLife { start, end } => {
                            UpdateModule::SizeOverLife {
                                start: *start,
                                end: *end,
                            }
                        }
                    })
                    .collect();

                builder.add(ParticleEffect {
                    enabled: *enabled,
                    capacity: (*capacity).clamp(256, 4096),
                    emission_rate: *emission_rate,
                    burst_count: *burst_count,
                    burst_interval: *burst_interval,
                    spawn_shape: match spawn_shape {
                        SpawnShapeData::Point => SpawnShape::Point,
                        SpawnShapeData::Sphere { radius } => SpawnShape::Sphere { radius: *radius },
                        SpawnShapeData::Cone { angle_rad, radius } => SpawnShape::Cone {
                            angle_rad: *angle_rad,
                            radius: *radius,
                        },
                        SpawnShapeData::Box { half_extents } => SpawnShape::Box {
                            half_extents: *half_extents,
                        },
                    },
                    lifetime_min: *lifetime_min,
                    lifetime_max: *lifetime_max,
                    initial_velocity: *initial_velocity,
                    velocity_variance: *velocity_variance,
                    update_modules: modules,
                    render_mode: RenderMode::Billboard,
                    texture_path: texture_path.clone(),
                    soft_fade_distance: *soft_fade_distance,
                    show_gizmos: *show_gizmos,
                });
            }
            ComponentData::Parent { .. } => {
                // Parent relationships are handled in second pass of load_scene()
                // Skip here to avoid issues with entity ordering
            }
        }
    }

    // Add the name component
    builder.add(Name::new(entity_data.name.clone()));

    // Add EntityGuid - use from scene data if present, else generate new
    let entity_guid = entity_data
        .guid
        .as_ref()
        .and_then(|s| EntityGuid::from_string(s))
        .unwrap_or_default();
    builder.add(entity_guid);

    // Spawn the entity
    let entity = world.spawn(builder.build());
    println!("  ↳ Spawned entity: {} ({:?})", entity_data.name, entity);

    entity
}

/// Serialize an entity subtree (root first, children in hierarchy order).
/// Used by the editor entity clipboard and undoable delete.
pub fn serialize_subtree(world: &World, root: Entity) -> Vec<EntityData> {
    let mut entities = Vec::new();
    collect_entities_in_order(world, root, &mut entities);
    entities
}

/// Spawn a serialized subtree back into the world.
///
/// With `fresh_guids` (paste), stored GUIDs are dropped so every entity gets
/// a new one; intra-subtree `Parent` references are remapped to the new
/// copies via the old GUIDs, and references to entities outside the set are
/// dropped (those entities become subtree roots — the caller reparents them).
/// So are the objects a graph works with, except that one outside the set stays.
/// Without it (undo of delete), original GUIDs are restored and external
/// parents that still exist in the world are re-linked.
///
/// Returns (spawned entities in input order, subtree roots).
pub fn spawn_subtree(
    world: &mut World,
    entities: &[EntityData],
    fresh_guids: bool,
) -> (Vec<Entity>, Vec<Entity>) {
    use std::collections::HashMap;

    let mut index_by_guid: HashMap<&str, usize> = HashMap::new();
    for (i, data) in entities.iter().enumerate() {
        if let Some(guid) = &data.guid {
            index_by_guid.insert(guid.as_str(), i);
        }
    }

    let mut spawned = Vec::with_capacity(entities.len());
    for data in entities {
        if fresh_guids {
            let mut copy = data.clone();
            copy.guid = None; // spawn generates a fresh v4 GUID
            spawned.push(spawn_entity_from_data(world, &copy));
        } else {
            spawned.push(spawn_entity_from_data(world, data));
        }
    }
    if fresh_guids {
        let shared = shared_ids(entities.iter().filter_map(|data| data.guid.as_deref()));
        for &copy in &spawned {
            let Ok(mut runner) = world.get::<&mut GraphRunner>(copy) else {
                continue;
            };
            for value in runner.values.values_mut() {
                let ObjectValue::Object { id: guid } = value else {
                    continue;
                };
                if shared.contains(guid.as_str()) {
                    continue;
                }
                let target = index_by_guid.get(guid.as_str()).map(|&i| spawned[i]);
                if let Some(new) = target.and_then(|t| world.get::<&EntityGuid>(t).ok()) {
                    *guid = new.0.to_string();
                }
            }
        }
    }

    let mut roots = Vec::new();
    for (i, data) in entities.iter().enumerate() {
        let parent_ref = data.components.iter().find_map(|c| match c {
            ComponentData::Parent {
                parent_name,
                parent_guid,
            } => Some((parent_name, parent_guid)),
            _ => None,
        });
        let Some((parent_name, parent_guid)) = parent_ref else {
            roots.push(spawned[i]);
            continue;
        };
        if let Some(&pi) = parent_guid.as_deref().and_then(|g| index_by_guid.get(g)) {
            set_parent(world, spawned[i], spawned[pi]);
        } else if !fresh_guids {
            if let Some(parent) = resolve_parent(world, parent_name, parent_guid.as_deref()) {
                set_parent(world, spawned[i], parent);
            } else {
                roots.push(spawned[i]);
            }
        } else {
            roots.push(spawned[i]);
        }
    }
    (spawned, roots)
}

/// Resolve a parent entity by GUID (preferred) or name (fallback).
fn resolve_parent(world: &World, parent_name: &str, parent_guid: Option<&str>) -> Option<Entity> {
    // Try GUID first
    if let Some(guid_str) = parent_guid {
        if let Some(guid) = EntityGuid::from_string(guid_str) {
            let found = world
                .query::<&EntityGuid>()
                .iter()
                .find(|(_, g)| g.0 == guid.0)
                .map(|(e, _)| e);
            if found.is_some() {
                return found;
            }
        }
    }
    // Fallback to name
    world
        .query::<&Name>()
        .iter()
        .find(|(_, name)| name.0 == parent_name)
        .map(|(entity, _)| entity)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn_named(world: &mut World, name: &str) -> Entity {
        world.spawn((
            Transform::default(),
            Name::new(name.to_string()),
            EntityGuid::new(),
        ))
    }

    #[test]
    fn a_failed_save_keeps_the_old_scene() {
        let dir = std::env::temp_dir().join("rust_engine_scene_failed_save");
        let _ = fs::remove_dir_all(&dir);
        // A folder in the way of the temp file.
        let in_the_way = format!("main.scene.{}.tmp", std::process::id());
        fs::create_dir_all(dir.join(in_the_way)).unwrap();
        let path = dir.join("main.scene");
        fs::write(&path, "old").unwrap();

        assert!(save_scene(&World::new(), &path.to_string_lossy(), "New", &[]).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "old");
        let _ = fs::remove_dir_all(&dir);
    }

    /// The Inspector compares the two every frame, so a value that is not equal
    /// to itself must not look like an edit.
    #[test]
    fn an_entity_as_text_changes_only_with_its_values() {
        let mut world = World::new();
        let entity = spawn_named(&mut world, "Duck");
        let set_x = |x| world.get::<&mut Transform>(entity).unwrap().position.x = x;
        let text = || serialize_entity_to_string(&world, entity).expect("text");

        set_x(f32::NAN);
        let nan = text();
        assert_eq!(text(), nan);
        set_x(0.1);
        let old = text();
        assert_ne!(old, nan);
        set_x(0.1_f32.next_up());
        assert_ne!(text(), old, "the smallest edit there is");
    }

    /// One would never be equal to itself, and its graph would start again in
    /// every frame.
    #[test]
    fn a_graph_value_that_is_no_number_is_not_read() {
        let file = r#"(type: "GraphRunner", graph: "t.graph", values: {
            "bad": (type: "Float", value: NaN),
            "far": (type: "Vec3", value: (0.0, inf, 0.0)),
            "good": (type: "Float", value: 2.5),
        })"#;
        let read = ron::from_str(file).expect("a component");
        let ComponentData::GraphRunner { values, .. } = read else {
            panic!("{read:?}");
        };
        let good = ("good".to_string(), ObjectValue::Float { value: 2.5 });
        assert_eq!(values.into_iter().collect::<Vec<_>>(), [good]);
    }

    fn guid_of(world: &World, entity: Entity) -> String {
        world.get::<&EntityGuid>(entity).unwrap().0.to_string()
    }

    fn parent_guid_of(data: &[EntityData], name: &str) -> Option<String> {
        data.iter()
            .find(|e| e.name == name)?
            .components
            .iter()
            .find_map(|c| match c {
                ComponentData::Parent { parent_guid, .. } => parent_guid.clone(),
                _ => None,
            })
    }

    /// Task 41.6 P4: the committed demo scene, read from disk. The loader
    /// only spawns components (meshes resolve later), so no GPU is needed.
    #[test]
    fn the_locomotion_demo_scene_loads_with_player_rig_and_camera() {
        use crate::engine::animation::graph::AnimGraphRunner;
        use game_shared::components::{CharacterMovement, OrbitCamera, PlayerInput};

        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("content/scenes/locomotion_demo.scene");
        let text = fs::read_to_string(&path).expect("the demo scene exists");
        let mut world = World::new();
        let (_, roots) = load_scene_from_string(&mut world, &text).expect("the demo scene loads");

        let find = |name: &str| {
            world
                .query::<&Name>()
                .iter()
                .find(|(_, n)| n.0 == name)
                .map(|(e, _)| e)
                .unwrap_or_else(|| panic!("entity '{name}'"))
        };
        let (player, rig, camera) = (find("Player"), find("Character Rig"), find("Camera"));
        assert!(roots.contains(&player) && roots.contains(&camera));
        assert!(!roots.contains(&rig), "the rig is a child");

        // Player root: dynamic capsule, upright, never asleep, controller + input.
        let rb = world.get::<&PhysRigidBody>(player).unwrap();
        assert_eq!(rb.body_type, RigidBodyType::Dynamic);
        assert_eq!(rb.lock_rotation, [true; 3]);
        assert!(!rb.can_sleep);
        let col = world.get::<&PhysCollider>(player).unwrap();
        assert!(matches!(col.shape, ColliderShape::Capsule { .. }));
        assert_eq!(col.friction, 0.0);
        let cm = world.get::<&CharacterMovement>(player).unwrap();
        assert_eq!(
            cm.jump_height, 1.6,
            "jump is authored as an apex height (P8)"
        );
        assert_eq!(cm.standing_friction, 1.0);
        drop(cm);
        assert!(world.get::<&PlayerInput>(player).is_ok());

        // Rig child: graph runner, offset under the root, no body of its own.
        assert_eq!(world.get::<&Parent>(rig).unwrap().0, player);
        assert_eq!(
            world.get::<&AnimGraphRunner>(rig).unwrap().graph,
            "graphs/locomotion_demo.animgraph"
        );
        assert_eq!(world.get::<&Transform>(rig).unwrap().position.z, -0.9);
        assert!(world.get::<&PhysRigidBody>(rig).is_err());

        // Camera: active, orbiting the player by GUID.
        assert!(world.get::<&Camera>(camera).unwrap().active);
        let player_guid = world.get::<&EntityGuid>(player).unwrap().0;
        assert_eq!(
            world.get::<&OrbitCamera>(camera).unwrap().target,
            Some(player_guid)
        );

        // Terrain: every static body is a cuboid with a visible mesh.
        let mut terrain = 0;
        for (_, (rb, col, mesh)) in world
            .query::<(&PhysRigidBody, &PhysCollider, &MeshRenderer)>()
            .iter()
        {
            if rb.body_type != RigidBodyType::Static {
                continue;
            }
            assert!(matches!(col.shape, ColliderShape::Cuboid { .. }));
            assert!(mesh.visible && !mesh.mesh_path.is_empty());
            terrain += 1;
        }
        assert!(
            terrain >= 1 + 2 + 8 + 9,
            "floor, ramps, stairs, blocks: {terrain}"
        );
    }

    /// A copied button works with the door that was copied with it, and with
    /// the lamp both share.
    #[test]
    fn paste_keeps_graph_objects_together() {
        let mut world = World::new();
        let room = spawn_named(&mut world, "Room");
        let door = spawn_named(&mut world, "Door");
        let button = spawn_named(&mut world, "Button");
        let lamp = spawn_named(&mut world, "Lamp");
        set_parent(&mut world, door, room);
        set_parent(&mut world, button, room);
        let mut runner = GraphRunner::new("graphs/button.graph");
        for (slug, object) in [("door", door), ("lamp", lamp)] {
            let id = guid_of(&world, object);
            let value = ObjectValue::Object { id };
            runner.values.insert(slug.into(), value);
        }
        world.insert_one(button, runner).unwrap();

        let data = serialize_subtree(&world, room);
        let (spawned, _) = spawn_subtree(&mut world, &data, true);
        let find = |name: &str| {
            let named = |e: &&Entity| world.get::<&Name>(**e).unwrap().0 == name;
            *spawned.iter().find(named).unwrap()
        };
        let runner = world.get::<&GraphRunner>(find("Button")).unwrap();
        let object = |world: &World, e| {
            let id = guid_of(world, e);
            Some(ObjectValue::Object { id })
        };
        let copied = object(&world, find("Door"));
        assert_eq!(runner.values.get("door").cloned(), copied);
        assert_eq!(runner.values.get("lamp").cloned(), object(&world, lamp));
        drop(runner);

        // Two doors with one id: which of the copies is meant is not known.
        let twin = spawn_named(&mut world, "Twin");
        set_parent(&mut world, twin, room);
        let id = world.get::<&EntityGuid>(door).unwrap().0;
        world.insert_one(twin, EntityGuid(id)).unwrap();
        let data = serialize_subtree(&world, room);
        let (spawned, _) = spawn_subtree(&mut world, &data, true);
        let copy = |e: &&Entity| world.satisfies::<&GraphRunner>(**e) == Ok(true);
        let button = *spawned.iter().find(copy).unwrap();
        let runner = world.get::<&GraphRunner>(button).unwrap();
        assert_eq!(runner.values.get("door").cloned(), object(&world, door));
    }

    #[test]
    fn paste_remaps_intra_subtree_parent_guids() {
        let mut world = World::new();
        let parent = spawn_named(&mut world, "Parent");
        let child = spawn_named(&mut world, "Child");
        set_parent(&mut world, child, parent);
        let old_parent_guid = guid_of(&world, parent);

        let data = serialize_subtree(&world, parent);
        assert_eq!(data.len(), 2);
        assert_eq!(
            parent_guid_of(&data, "Child").as_deref(),
            Some(old_parent_guid.as_str())
        );

        let (spawned, roots) = spawn_subtree(&mut world, &data, true);
        assert_eq!(spawned.len(), 2);
        assert_eq!(roots, vec![spawned[0]]);

        // Fresh GUIDs, and the pasted child is parented to the pasted copy.
        let new_parent_guid = guid_of(&world, spawned[0]);
        assert_ne!(new_parent_guid, old_parent_guid);
        assert_ne!(guid_of(&world, spawned[1]), guid_of(&world, child));
        assert_eq!(world.get::<&Parent>(spawned[1]).unwrap().0, spawned[0]);

        // Re-serializing the pasted subtree records the NEW parent GUID.
        let pasted = serialize_subtree(&world, spawned[0]);
        assert_eq!(
            parent_guid_of(&pasted, "Child").as_deref(),
            Some(new_parent_guid.as_str())
        );
    }

    #[test]
    fn restore_preserves_guids_and_relinks_external_parent() {
        let mut world = World::new();
        let outer = spawn_named(&mut world, "Outer");
        let root = spawn_named(&mut world, "Root");
        let child = spawn_named(&mut world, "Child");
        set_parent(&mut world, root, outer);
        set_parent(&mut world, child, root);
        let root_guid = guid_of(&world, root);
        let child_guid = guid_of(&world, child);

        let data = serialize_subtree(&world, root);
        crate::engine::ecs::hierarchy::despawn_recursive(&mut world, root);
        assert!(!world.contains(root));

        let (spawned, roots) = spawn_subtree(&mut world, &data, false);
        assert_eq!(roots.len(), 0); // root re-linked to Outer, so no dangling roots
        assert_eq!(guid_of(&world, spawned[0]), root_guid);
        assert_eq!(guid_of(&world, spawned[1]), child_guid);
        assert_eq!(world.get::<&Parent>(spawned[0]).unwrap().0, outer);
        assert_eq!(world.get::<&Parent>(spawned[1]).unwrap().0, spawned[0]);
    }
}
