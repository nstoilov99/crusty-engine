//! Rendering orchestration for the game loop
//!
//! Prepares mesh and light data for the render thread.

use glam::Vec3;
use hecs::World;
use rust_engine::assets::AssetManager;
use rust_engine::engine::adapters::render_adapter;
use rust_engine::engine::animation::SkeletonInstance;
use rust_engine::engine::ecs::components::DirectionalLight as EcsDirectionalLight;
use rust_engine::engine::ecs::components::{
    EditorVisibility, EntityGuid, ParticleEffect, SpawnShape,
};
use rust_engine::engine::ecs::components::{MeshRenderer, Transform};
use rust_engine::engine::ecs::hierarchy::Parent;
use rust_engine::engine::ecs::hierarchy::TransformCache;
use rust_engine::engine::rendering::frame_packet::{
    EmissionParameters, EmitterFlags, ForceParameters, PlanktonEmitterFrameData, VisualParameters,
};
use rust_engine::engine::rendering::rendering_3d::{
    CullCheck, DrawList, DrawnMesh, MaterialStore, Owner, SceneLight, SkinnedPaletteFrame,
    SkinningBackend,
};
use rust_engine::Renderer;

/// Warn once per offending asset path, then stay silent. `prepare_mesh_data`
/// runs every frame — without the seen-set a single broken path would spam
/// the console at frame rate. (No logger is installed in `game_client`;
/// stderr is the visible channel for these main-thread warnings.)
fn warn_once_per_path(kind: &str, path: &str) {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    static SEEN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let mut seen = SEEN
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if seen.insert(format!("{kind}:{path}")) {
        eprintln!("render: {kind} '{path}' failed to resolve (skipping/using fallback); further warnings for this path suppressed");
    }
}

/// Walk the parent chain to resolve effective editor visibility. Returns
/// `true` unless `entity` or any ancestor carries `EditorVisibility { visible:
/// false }`. Visibility-component absence is treated as "visible" so the
/// flag is opt-in.
fn is_editor_visible(world: &World, entity: hecs::Entity) -> bool {
    let mut current = entity;
    loop {
        if let Ok(v) = world.get::<&EditorVisibility>(current) {
            if !v.visible {
                return false;
            }
        }
        match world.get::<&Parent>(current) {
            Ok(p) => current = p.0,
            Err(_) => return true,
        }
    }
}

/// What [`prepare_mesh_data`] gives the frame's packet.
pub struct PreparedMeshes {
    pub meshes: Vec<DrawnMesh>,
    pub palette: SkinnedPaletteFrame,
    pub cull_check: Option<CullCheck>,
}

/// Collects every mesh instance of the ECS world. The GPU picks the ones that
/// the camera and the light see.
///
/// Reads pre-computed transforms from `transform_cache` (populated by
/// `TransformCache::propagate` earlier in the frame).  No recursive
/// hierarchy traversal happens here.
///
/// Writes every visible skeleton's palette into the SSBO ring's region for
/// `frame_number` (one write per skeleton, shared by all its submesh draws),
/// then all instances in one go. The caller's fence ring must release ring
/// slots via `skinning.sync()` (the render thread does); it is an error if that
/// thread has ended.
///
/// The caller keeps `draw_list` for its memory. With `want_check`, the frame
/// checks the GPU's culling and counts what the views see.
#[allow(clippy::too_many_arguments)]
pub fn prepare_mesh_data(
    world: &World,
    asset_manager: &AssetManager,
    transform_cache: &TransformCache,
    skinning: &mut SkinningBackend,
    frame_number: u64,
    materials: &MaterialStore,
    draw_list: &mut DrawList,
    want_check: bool,
) -> Result<PreparedMeshes, Box<dyn std::error::Error>> {
    rust_engine::profile_scope!("prepare_mesh_data");
    let mut hashes = want_check.then(Vec::new);

    // Task 41.5 P0 bench hooks — inert (one atomic load) unless --bench-secs
    // armed them in the standalone build.
    let bench = crate::bench::render_hooks_enabled();

    let meshes = asset_manager.meshes.read();
    // Claim this frame's ring region (blocks until the frames that read it are
    // marked done via fence reclaim or guard).
    skinning.begin_frame(frame_number)?;

    // Palette writes happen here, in entity iteration order: the ring's upload
    // gate (R6) keys on that write sequence.
    for (entity, (_transform, mesh_renderer, skeleton)) in world
        .query::<(&Transform, &MeshRenderer, Option<&SkeletonInstance>)>()
        .iter()
    {
        if !mesh_renderer.visible || mesh_renderer.mesh_path.is_empty() {
            continue;
        }
        // Editor visibility cascades — hiding a parent hides its descendants.
        // Walks up the Parent chain; cheap because depths are typically small,
        // and entities without an `EditorVisibility` component default to visible.
        if !is_editor_visible(world, entity) {
            continue;
        }

        let submesh_indices: &[usize] =
            if let Some(indices) = meshes.indices_for_path(&mesh_renderer.mesh_path) {
                indices
            } else {
                warn_once_per_path("mesh path", &mesh_renderer.mesh_path);
                continue;
            };

        let model = transform_cache.get_render(entity).to_cols_array_2d();

        // One ring write per skeleton per frame; every submesh draw of the
        // entity shares the returned palette_base. Base 0 = identity (static
        // meshes, or a failed write — mesh renders in bind pose). The entity
        // key + palette revision let the backend skip re-copying a palette
        // the region already holds (P4 upload gate for throttled skeletons).
        let mut palette_len = 0;
        let palette_base = if let Some(skel) = skeleton.filter(|s| !s.palette.is_empty()) {
            // Task 41.5 bench hook (moved here from the old per-entity
            // descriptor upload): count = skeletons written this frame,
            // ms = time writing palettes into the ring.
            let t0 = bench.then(std::time::Instant::now);
            let base = match skinning.write_palette(
                entity.to_bits().get(),
                skel.revision,
                &skel.palette,
            ) {
                Ok(base) => {
                    palette_len = skel.palette.len();
                    base
                }
                Err(_) => {
                    warn_once_per_path("palette ring write for", &mesh_renderer.mesh_path);
                    0
                }
            };
            if let Some(t0) = t0 {
                crate::bench::palette_upload(t0.elapsed().as_nanos() as u64);
            }
            base
        } else {
            0
        };

        for (sub_i, &mesh_idx) in submesh_indices.iter().enumerate() {
            if let Some(gpu_mesh) = meshes.get(mesh_idx) {
                if let Some(hashes) = &mut hashes {
                    hashes.push(seen_hash(entity.id(), &mesh_renderer.mesh_path, sub_i));
                }

                // 0 is the fallback. An unset/empty path is normal; a set
                // path that nobody loaded is a broken reference worth one
                // warning.
                let material = match mesh_renderer.material_paths.get(sub_i) {
                    Some(p) if !p.is_empty() => materials.index(p).unwrap_or_else(|| {
                        warn_once_per_path("material path", p);
                        0
                    }),
                    _ => 0,
                };

                let owner = Some(Owner {
                    entity,
                    palette_len,
                });
                draw_list.add(owner, mesh_idx, gpu_mesh, model, palette_base, material);
            }
        }
    }

    let mut frame = draw_list.finish();
    let cull_check = hashes.map(|hashes| CullCheck {
        instances: frame.instances().to_vec(),
        hashes,
    });
    if let Err(e) = skinning.write_instances(frame.instances()) {
        // The list would take this frame for the last one the ring has.
        drop(frame);
        *draw_list = DrawList::default();
        return Err(e);
    }
    Ok(PreparedMeshes {
        meshes: std::mem::take(&mut frame.meshes),
        palette: skinning.end_frame(),
        cull_check,
    })
}

/// One visible submesh's share of the fingerprint. By the mesh's path, since
/// its slot on the GPU is the renderer's business.
fn seen_hash(entity: u32, mesh_path: &str, submesh: usize) -> u64 {
    use game_shared::hash::fnv1a_64;
    use rust_engine::engine::utils::run_seed::splitmix64;
    let hash = splitmix64(u64::from(entity)) ^ fnv1a_64(mesh_path.as_bytes());
    splitmix64(splitmix64(hash) ^ submesh as u64)
}

/// The scene's light from the ECS world
pub fn prepare_light_data(world: &World) -> SceneLight {
    rust_engine::profile_scope!("prepare_light_data");

    let mut light_data = SceneLight {
        shadow_bias: 0.005,
        directional_light_dir: [0.0, -1.0, -1.0],
        shadow_enabled: 0.0,
        directional_light_color: [1.0, 1.0, 1.0],
        directional_light_intensity: 1.0,
        ambient_color: [0.1, 0.1, 0.15],
        ambient_intensity: 0.3,
    };

    if let Some((_entity, dir_light)) = world.query::<&EcsDirectionalLight>().iter().next() {
        let direction = render_adapter::direction_to_render(&dir_light.direction);
        // Not `normalize`, which rounds differently: the goldens are exact.
        let direction = direction / direction.length();
        light_data.directional_light_dir = [direction.x, direction.y, direction.z];
        light_data.directional_light_color =
            [dir_light.color.x, dir_light.color.y, dir_light.color.z];
        light_data.directional_light_intensity = dir_light.intensity;
        light_data.shadow_bias = dir_light.shadow_bias;
        light_data.shadow_enabled = if dir_light.shadow_enabled { 1.0 } else { 0.0 };
    }

    light_data
}

/// Prepare debug draw GPU data from the debug draw buffer.
///
/// Drains lines from the buffer, converts Z-up positions to Y-up render space,
/// and uploads to GPU vertex buffers.
#[cfg(debug_assertions)]
#[allow(dead_code)]
pub fn prepare_debug_draw_data(
    debug_draw_buffer: &mut rust_engine::engine::debug_draw::DebugDrawBuffer,
    renderer: &Renderer,
) -> rust_engine::engine::debug_draw::DebugDrawData {
    use rust_engine::engine::debug_draw::DebugDrawData;

    rust_engine::profile_scope!("prepare_debug_draw_data");

    let (depth_lines, overlay_lines) = debug_draw_buffer.drain();

    let (depth_buffer, depth_vertex_count) = upload_debug_lines(&depth_lines, renderer)
        .map(|(b, c)| (Some(b), c))
        .unwrap_or((None, 0));
    let (overlay_buffer, overlay_vertex_count) = upload_debug_lines(&overlay_lines, renderer)
        .map(|(b, c)| (Some(b), c))
        .unwrap_or((None, 0));

    DebugDrawData {
        depth_buffer,
        depth_vertex_count,
        overlay_buffer,
        overlay_vertex_count,
        static_depth_buffer: None,
        static_depth_vertex_count: 0,
    }
}

/// Convert Z-up debug lines to Y-up render space and upload a GPU vertex
/// buffer. Callers may hold the returned buffer across frames (used to cache
/// static line sets like collision wireframes).
#[cfg(debug_assertions)]
pub fn upload_debug_lines(
    lines: &[rust_engine::engine::debug_draw::DebugLineData],
    renderer: &Renderer,
) -> Option<(
    vulkano::buffer::Subbuffer<[rust_engine::engine::debug_draw::DebugLineVertex]>,
    u32,
)> {
    use rust_engine::engine::debug_draw::DebugLineVertex;
    use rust_engine::engine::utils::coords::convert_position_zup_to_yup;
    use vulkano::buffer::{Buffer, BufferCreateInfo, BufferUsage};
    use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};

    if lines.is_empty() {
        return None;
    }

    let mut vertices = Vec::with_capacity(lines.len() * 2);
    for line in lines {
        let start_yup = convert_position_zup_to_yup(rust_engine::Vec3::from(line.start));
        let end_yup = convert_position_zup_to_yup(rust_engine::Vec3::from(line.end));
        vertices.push(DebugLineVertex {
            position: start_yup.into(),
            color: line.color,
        });
        vertices.push(DebugLineVertex {
            position: end_yup.into(),
            color: line.color,
        });
    }

    let vertex_count = vertices.len() as u32;
    let buffer = Buffer::from_iter(
        renderer.gpu.memory_allocator.clone(),
        BufferCreateInfo {
            usage: BufferUsage::VERTEX_BUFFER,
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
                | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
            ..Default::default()
        },
        vertices,
    );

    match buffer {
        Ok(buf) => Some((buf, vertex_count)),
        Err(e) => {
            log::warn!("Failed to create debug draw vertex buffer: {}", e);
            None
        }
    }
}

/// Prepare plankton emitter frame data from ECS world.
///
/// Extracts enabled emitters with EntityGuids, converts transforms and
/// force vectors from Z-up game space to Y-up render space.
pub fn prepare_plankton_data(
    world: &World,
    frame_buffer: &mut Vec<PlanktonEmitterFrameData>,
    transform_cache: &TransformCache,
    delta_time: f32,
) {
    rust_engine::profile_scope!("prepare_plankton_data");
    frame_buffer.clear();

    for (entity, (effect, guid)) in world.query::<(&ParticleEffect, &EntityGuid)>().iter() {
        if !effect.enabled {
            continue;
        }

        let world_matrix_zup = transform_cache.get_world(entity);
        let world_matrix_yup = render_adapter::world_matrix_to_render(&world_matrix_zup);
        let model_array = world_matrix_yup.to_cols_array_2d();

        // Extract module values with defaults
        let gravity_raw = effect.gravity().unwrap_or([0.0, 0.0, 0.0]);
        let wind_raw = effect.wind().unwrap_or([0.0, 0.0, 0.0]);
        let drag_val = effect.drag().unwrap_or(0.0);
        let (turb_strength, turb_scale, turb_speed) =
            effect.curl_noise().unwrap_or((0.0, 1.0, 0.0));
        let (color_start, color_end) = effect
            .color_over_life()
            .unwrap_or(([1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 0.0]));
        let (size_start, size_end) = effect.size_over_life().unwrap_or((0.1, 0.0));

        // Convert Z-up force vectors to Y-up render space
        let gravity_yup = render_adapter::direction_to_render(&Vec3::new(
            gravity_raw[0],
            gravity_raw[1],
            gravity_raw[2],
        ));
        let wind_yup =
            render_adapter::direction_to_render(&Vec3::new(wind_raw[0], wind_raw[1], wind_raw[2]));
        let vel_yup = render_adapter::direction_to_render(&Vec3::new(
            effect.initial_velocity[0],
            effect.initial_velocity[1],
            effect.initial_velocity[2],
        ));

        let (shape_type, shape_params) = match effect.spawn_shape {
            SpawnShape::Point => (0u32, [0.0f32; 4]),
            SpawnShape::Sphere { radius } => (1, [radius, 0.0, 0.0, 0.0]),
            SpawnShape::Cone { angle_rad, radius } => (2, [angle_rad, radius, 0.0, 0.0]),
            SpawnShape::Box { half_extents } => {
                (3, [half_extents[0], half_extents[1], half_extents[2], 0.0])
            }
        };

        frame_buffer.push(PlanktonEmitterFrameData {
            entity_guid: guid.0,
            world_transform: model_array,
            emission: EmissionParameters {
                shape_type,
                shape_params,
                emission_rate: effect.emission_rate,
                burst_count: effect.burst_count,
                burst_interval: effect.burst_interval,
                velocity_base: [vel_yup.x, vel_yup.y, vel_yup.z],
                velocity_variance: effect.velocity_variance,
                lifetime_min: effect.lifetime_min,
                lifetime_max: effect.lifetime_max,
            },
            forces: ForceParameters {
                gravity: [gravity_yup.x, gravity_yup.y, gravity_yup.z],
                drag: drag_val,
                wind: [wind_yup.x, wind_yup.y, wind_yup.z],
                turbulence_strength: turb_strength,
                turbulence_scale: turb_scale,
                turbulence_speed: turb_speed,
            },
            visual: VisualParameters {
                size_start,
                size_end,
                color_start,
                color_end,
                texture_path: effect.texture_path.clone(),
                soft_fade_distance: effect.soft_fade_distance,
            },
            flags: EmitterFlags {
                blend_mode: 0, // Additive
            },
            delta_time,
            capacity: effect.capacity,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sum of these is the fingerprint: another instance, mesh or submesh
    /// must change it, and so must two instances that swap their meshes.
    #[test]
    fn a_fingerprint_tells_what_is_visible_and_not_in_which_order() {
        let print = |seen: &[(u32, &str, usize)]| {
            let hashes = seen.iter().map(|(e, m, s)| seen_hash(*e, m, *s));
            hashes.fold(0, u64::wrapping_add)
        };
        let seen = print(&[(1, "a.mesh", 0), (2, "b.mesh", 0)]);
        assert_eq!(seen, print(&[(2, "b.mesh", 0), (1, "a.mesh", 0)]));
        for other in [
            [(1, "a.mesh", 0), (3, "b.mesh", 0)],
            [(1, "a.mesh", 0), (2, "c.mesh", 0)],
            [(1, "a.mesh", 0), (2, "b.mesh", 1)],
            [(1, "b.mesh", 0), (2, "a.mesh", 0)],
        ] {
            assert_ne!(seen, print(&other), "{other:?}");
        }
    }
}
