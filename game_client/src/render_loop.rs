//! Rendering orchestration for the game loop
//!
//! Prepares mesh and light data for the render thread.

use glam::Vec3;
use hecs::{Entity, World};
use rust_engine::assets::AssetManager;
use rust_engine::engine::animation::SkeletonInstance;
use rust_engine::engine::camera::CameraView;
use rust_engine::engine::ecs::components::DirectionalLight as EcsDirectionalLight;
use rust_engine::engine::ecs::components::{
    EntityGuid, ParticleEffect, PointLight, Sky, SpawnShape, SpotLight,
};
use rust_engine::engine::ecs::components::{MeshRenderer, Transform};
use rust_engine::engine::ecs::hierarchy::{is_editor_visible, TransformCache};
use rust_engine::engine::ecs::{lights, sky};
use rust_engine::engine::rendering::frame_packet::{
    EmissionParameters, EmitterFlags, ForceParameters, PlanktonEmitterFrameData, VisualParameters,
};
use rust_engine::engine::rendering::rendering_3d::{
    cascades_around, cull_views, gpu_cull::CullView, shadow::shadow_up, Atmosphere, CullCheck,
    DrawInstance, DrawList, DrawnMesh, DrawnSky, FramePaint, LocalLight, MaterialStore, Outline,
    Owner, SceneLight, ShadowSettings, SkinnedPaletteFrame, SkinningBackend, MAX_LOCAL_LIGHTS,
    NO_PAINT,
};
use rust_engine::engine::world::{detail::DrawnGround, StreamedGround};
#[cfg(feature = "editor")]
use rust_engine::Renderer;
use std::collections::HashMap;
use std::sync::Arc;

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

/// What [`prepare_mesh_data`] gives the frame's packet.
pub struct PreparedMeshes {
    pub meshes: Vec<DrawnMesh>,
    pub palette: SkinnedPaletteFrame,
    pub cull_check: Option<CullCheck>,
    /// If it was asked for: what of a streamed world's ground is among the meshes.
    #[cfg_attr(feature = "editor", expect(dead_code))]
    pub ground: Vec<DrawnGround>,
    /// The instances of the outlined entities. The caller says how it looks.
    #[cfg_attr(not(feature = "editor"), expect(dead_code))]
    pub outline: Outline,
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
/// checks the GPU's culling and counts what the views see; `want_ground` is for
/// [`PreparedMeshes::ground`]. `outlined` has the
/// entities to draw a line around, and whether each belongs to the first. `paint` is for the
/// streamed ground.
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
    want_ground: bool,
    outlined: &HashMap<Entity, bool>,
    paint: Option<&FramePaint>,
) -> Result<PreparedMeshes, Box<dyn std::error::Error>> {
    rust_engine::profile_scope!("prepare_mesh_data");
    let mut hashes = want_check.then(Vec::new);
    let mut outline = Outline::default();
    let mut ground = Vec::new();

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
        // and all are visible that nothing marks as `EditorHidden`.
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

        let model = transform_cache.get_world(entity);
        let mut line = match outlined.get(&entity) {
            Some(true) => Some(&mut outline.first),
            Some(false) => Some(&mut outline.others),
            None => None,
        };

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

        let is_asked = want_ground || paint.is_some();
        let piece = is_asked.then(|| world.get::<&StreamedGround>(entity).ok());
        let piece = piece.flatten().map(|streamed| streamed.0);
        let painted = paint.zip(piece).map(|(paint, piece)| {
            let (sector, cell) = piece.in_sector();
            paint.of(sector, cell)
        });

        let material_paths = mesh_renderer.materials();
        for (sub_i, &mesh_idx) in submesh_indices.iter().enumerate() {
            if let Some(gpu_mesh) = meshes.get(mesh_idx) {
                if let Some(hashes) = &mut hashes {
                    hashes.push(seen_hash(entity.id(), &mesh_renderer.mesh_path, sub_i));
                }

                // 0 is the fallback. An unset/empty path is normal; a set
                // path that nobody loaded is a broken reference worth one
                // warning.
                let material = match material_paths.get(sub_i) {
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
                let instance = DrawInstance {
                    model,
                    palette_base,
                    material,
                    casts_shadows: mesh_renderer.cast_shadows,
                    receives_shadows: mesh_renderer.receive_shadows,
                    paint: painted.unwrap_or(NO_PAINT),
                };
                let drawn = draw_list.add(owner, mesh_idx, gpu_mesh, instance);
                if let Some(line) = &mut line {
                    line.push(drawn);
                }
                if let Some(piece) = piece.filter(|_| want_ground) {
                    ground.push(DrawnGround {
                        piece,
                        has_textures: match paint {
                            Some(paint) => paint.is_whole(materials),
                            None => materials.is_whole(material),
                        },
                    });
                }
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
        *draw_list = DrawList::forcing(draw_list.forced_level);
        return Err(e);
    }
    Ok(PreparedMeshes {
        meshes: std::mem::take(&mut frame.meshes),
        palette: skinning.end_frame(),
        cull_check,
        ground,
        outline,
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

/// What a picture of `height` pixels from here is culled for, as the renderer finds out itself:
/// the ground is streamed for it.
pub fn streaming_views(
    world: &World,
    camera: &CameraView,
    height: f32,
    shadows: &ShadowSettings,
) -> Vec<CullView> {
    let light = match sky::sky(world) {
        Some(sky) => {
            let path = sky::sun_path(&sky);
            Some((-path.to_sun, path.axis))
        }
        None => lights::sun(world).map(|sun| (sun.direction, shadow_up(sun.direction))),
    };
    let light = light.filter(|_| lights::sun_casts_shadows(world));
    let cascades = light.map(|(along, up)| cascades_around(along, up, camera.position, shadows));
    let clip_from_relative = camera.clip_from_relative();
    cull_views(
        clip_from_relative,
        height,
        camera.position,
        cascades.as_ref(),
    )
}

/// The sun and the light from everywhere, of a frame. Keeps what of a sky takes long
/// to work out, until that changes.
#[derive(Default)]
pub struct OutdoorLight {
    last: Option<(Sky, Vec3, DrawnSky)>,
}

impl OutdoorLight {
    /// The scene's light from the ECS world.
    pub fn prepare(&mut self, world: &World) -> (SceneLight, Option<DrawnSky>) {
        rust_engine::profile_scope!("OutdoorLight::prepare");

        let ambient = [0.1 * 0.3, 0.1 * 0.3, 0.15 * 0.3];
        let mut scene = SceneLight {
            shadow_normal_offset: EcsDirectionalLight::default().shadow_normal_offset,
            directional_light_dir: [1.0, 0.0, -1.0],
            shadow_enabled: 0.0,
            directional_light_color: [1.0, 1.0, 1.0],
            directional_light_intensity: 1.0,
            ambient_above: ambient,
            ambient_below: ambient,
        };

        if let Some(dir_light) = lights::sun(world) {
            // Not `normalize`, which rounds differently: the goldens are exact.
            let direction = dir_light.direction / dir_light.direction.length();
            scene.directional_light_dir = [direction.x, direction.y, direction.z];
            scene.directional_light_color =
                [dir_light.color.x, dir_light.color.y, dir_light.color.z];
            scene.directional_light_intensity = dir_light.intensity;
            scene.shadow_normal_offset = dir_light.shadow_normal_offset;
            scene.shadow_enabled = f32::from(lights::sun_casts_shadows(world));
        }

        let sky = sky::sky(world).map(|sky| {
            let sun = Vec3::from(scene.directional_light_color) * scene.directional_light_intensity;
            self.of_sky(&sky, sun)
        });
        if let Some(DrawnSky { light, .. }) = &sky {
            scene.directional_light_dir = (-light.path.to_sun).into();
            scene.directional_light_color = light.sun.into();
            scene.directional_light_intensity = 1.0;
            scene.ambient_above = light.above.into();
            scene.ambient_below = light.below.into();
        }
        (scene, sky)
    }

    fn of_sky(&mut self, sky: &Sky, sun: Vec3) -> DrawnSky {
        let air = match self.last.take() {
            Some(last) if last.0 == *sky && last.1 == sun => {
                return self.last.insert(last).2.clone();
            }
            Some((_, _, last)) if last.air.is_of(sky) => last.air,
            _ => Arc::new(Atmosphere::new(sky)),
        };
        let drawn = DrawnSky::new(air, sky, sun);
        self.last = Some((*sky, sun, drawn.clone()));
        drawn
    }
}

/// Gathers the point and spot lights of a frame, and remembers whether the last
/// one had more than are drawn, to say so once.
#[derive(Default)]
pub struct LocalLightGather {
    too_many: bool,
}

impl LocalLightGather {
    /// The lights of the ECS world, at most `MAX_LOCAL_LIGHTS` of them, the nearest
    /// to `camera`; and a warning the frame that starts to have more.
    pub fn gather(
        &mut self,
        world: &World,
        transform_cache: &TransformCache,
        camera: Vec3,
    ) -> (Vec<LocalLight>, Option<String>) {
        rust_engine::profile_scope!("LocalLightGather::gather");
        let (lights, all) = local_lights(world, transform_cache, camera);
        let warning = self.notice(all, lights.len());
        (lights, warning)
    }

    /// The warning, when `all` lights first exceed the `drawn`.
    fn notice(&mut self, all: usize, drawn: usize) -> Option<String> {
        let now = all > drawn;
        let starts = now && !self.too_many;
        self.too_many = now;
        starts.then(|| {
            format!(
                "The scene has {all} point and spot lights. Only the {MAX_LOCAL_LIGHTS} nearest \
                 to the camera are drawn."
            )
        })
    }
}

/// The lights nearest to the camera, in an order that does not depend on it, and
/// how many there are in all.
fn local_lights(
    world: &World,
    transform_cache: &TransformCache,
    camera: Vec3,
) -> (Vec<LocalLight>, usize) {
    let mut lights = Vec::new();
    let mut add = |entity, light: LocalLight| {
        if light.can_be_drawn() && is_editor_visible(world, entity) {
            lights.push((entity, light));
        }
    };
    for (entity, (_, light)) in world.query::<(&Transform, &PointLight)>().iter() {
        let position = transform_cache.get_world(entity).w_axis.truncate();
        add(entity, LocalLight::point(light, position));
    }
    for (entity, (_, light)) in world.query::<(&Transform, &SpotLight)>().iter() {
        let model = transform_cache.get_world(entity);
        let position = model.w_axis.truncate();
        let forward = model.x_axis.truncate().normalize_or(Vec3::X);
        add(entity, LocalLight::spot(light, position, forward));
    }

    let all = lights.len();
    lights.sort_by_key(|(entity, _)| *entity);
    if all > MAX_LOCAL_LIGHTS {
        let distance = |light: &LocalLight| camera.distance_squared(light.position);
        lights.sort_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)));
        lights.truncate(MAX_LOCAL_LIGHTS);
        lights.sort_by_key(|(entity, _)| *entity);
    }
    (lights.into_iter().map(|(_, light)| light).collect(), all)
}

/// Prepare debug draw GPU data from the debug draw buffer.
///
/// Drains lines from the buffer and uploads them to GPU vertex buffers.
#[cfg(feature = "editor")]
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

/// Upload debug lines as a GPU vertex buffer. Callers may hold the returned buffer across frames (used to cache
/// static line sets like collision wireframes).
#[cfg(feature = "editor")]
pub fn upload_debug_lines(
    lines: &[rust_engine::engine::debug_draw::DebugLineData],
    renderer: &Renderer,
) -> Option<(
    vulkano::buffer::Subbuffer<[rust_engine::engine::debug_draw::DebugLineVertex]>,
    u32,
)> {
    use rust_engine::engine::debug_draw::DebugLineVertex;
    use vulkano::buffer::{Buffer, BufferCreateInfo, BufferUsage};
    use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};

    if lines.is_empty() {
        return None;
    }

    let mut vertices = Vec::with_capacity(lines.len() * 2);
    for line in lines {
        vertices.push(DebugLineVertex {
            position: line.start,
            color: line.color,
        });
        vertices.push(DebugLineVertex {
            position: line.end,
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
/// Extracts enabled emitters with EntityGuids.
pub fn prepare_plankton_data(
    world: &World,
    frame_buffer: &mut Vec<PlanktonEmitterFrameData>,
    transform_cache: &TransformCache,
    delta_time: f32,
) {
    rust_engine::profile_scope!("prepare_plankton_data");
    frame_buffer.clear();

    for (entity, (effect, guid)) in world.query::<(&ParticleEffect, &EntityGuid)>().iter() {
        if !effect.enabled || !is_editor_visible(world, entity) {
            continue;
        }

        let world_transform = transform_cache.get_world(entity).to_cols_array_2d();

        // Extract module values with defaults
        let gravity = effect.gravity().unwrap_or([0.0, 0.0, 0.0]);
        let wind = effect.wind().unwrap_or([0.0, 0.0, 0.0]);
        let drag_val = effect.drag().unwrap_or(0.0);
        let (turb_strength, turb_scale, turb_speed) =
            effect.curl_noise().unwrap_or((0.0, 1.0, 0.0));
        let (color_start, color_end) = effect
            .color_over_life()
            .unwrap_or(([1.0, 1.0, 1.0, 1.0], [1.0, 1.0, 1.0, 0.0]));
        let (size_start, size_end) = effect.size_over_life().unwrap_or((0.1, 0.0));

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
            world_transform,
            emission: EmissionParameters {
                shape_type,
                shape_params,
                emission_rate: effect.emission_rate,
                burst_count: effect.burst_count,
                burst_interval: effect.burst_interval,
                velocity_base: effect.initial_velocity,
                velocity_variance: effect.velocity_variance,
                lifetime_min: effect.lifetime_min,
                lifetime_max: effect.lifetime_max,
            },
            forces: ForceParameters {
                gravity,
                drag: drag_val,
                wind,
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
                lit: effect.lit,
            },
            flags: EmitterFlags {
                blend_mode: 0, // Additive
            },
            delta_time,
            capacity: effect.capacity.clamp(256, 4096),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_engine::engine::ecs::components::EditorHidden;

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

    #[test]
    fn a_sky_decides_the_light_and_leaves_the_scene_alone() {
        let mut outdoor = OutdoorLight::default();
        let mut world = World::new();
        let sun = EcsDirectionalLight {
            intensity: 2.0,
            shadow_enabled: true,
            ..Default::default()
        };
        world.spawn((sun,));
        let (plain, none) = outdoor.prepare(&world);
        assert!(none.is_none());
        assert_eq!(plain.directional_light_dir, [0.0, 0.0, -1.0]);
        assert_eq!(plain.ambient_above, plain.ambient_below);

        let sky = world.spawn((Sky::default(),));
        let mut at = |hour| {
            world.get::<&mut Sky>(sky).unwrap().hour = hour;
            let (light, sky) = outdoor.prepare(&world);
            (light, sky.expect("a sky"))
        };
        let (noon, _) = at(12.0);
        // 2 less a little: it is 30 degrees from straight up.
        assert!((1.9..2.0).contains(&noon.directional_light_color[1]));
        assert_eq!(
            (noon.directional_light_intensity, noon.shadow_enabled),
            (1.0, 1.0)
        );
        assert_ne!(noon.ambient_above, noon.ambient_below);
        let (evening, _) = at(17.0);
        assert!(evening.directional_light_dir[1] > 0.9, "from -Y");
        let (night, light) = at(23.0);
        assert_eq!(night.directional_light_color, [0.0; 3]);
        assert_eq!(night.shadow_enabled, 0.0);
        assert!(night.ambient_above[2] > 0.0);
        assert!(light.light.path.to_sun.z < 0.0);
        assert_eq!(
            world
                .query_mut::<&EcsDirectionalLight>()
                .into_iter()
                .next()
                .unwrap()
                .1
                .intensity,
            2.0
        );
    }

    /// A world, and its transforms.
    fn propagated(mut world: World) -> (World, TransformCache) {
        let mut cache = TransformCache::new();
        cache.propagate(&mut world);
        (world, cache)
    }

    #[test]
    fn the_frame_gets_the_lights_of_what_is_not_hidden() {
        use glam::Quat;
        use rust_engine::engine::ecs::hierarchy::set_parent;

        let mut world = World::new();
        let point = PointLight {
            color: Vec3::new(1.0, 0.5, 0.25),
            intensity: 4.0,
            radius: 3.0,
            ..PointLight::default()
        };
        let at = |x: f32| Transform::new(Vec3::new(x, 0.0, 0.0));
        let hidden = rust_engine::engine::ecs::components::EditorHidden;
        // Points down, and is larger than life: that does not reach the light.
        let down = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let turned = at(4100.0).with_rotation(down).with_scale(Vec3::splat(3.0));
        world.spawn((turned, SpotLight::default()));
        world.spawn((at(4003.0), point));
        world.spawn((at(4004.0), point, hidden));
        let parent = world.spawn((at(0.0), hidden));
        let child = world.spawn((at(4005.0), point));
        set_parent(&mut world, child, parent);
        for radius in [0.0, f32::INFINITY] {
            world.spawn((at(4006.0), PointLight { radius, ..point }));
        }
        for intensity in [f32::NAN, f32::INFINITY] {
            world.spawn((at(4007.0), PointLight { intensity, ..point }));
        }
        world.spawn((at(f32::NAN), point));

        let (world, cache) = propagated(world);
        let (lights, all) = local_lights(&world, &cache, Vec3::ZERO);
        assert_eq!((lights.len(), all), (2, 2));
        let [spot, point] = [lights[0], lights[1]];
        assert_eq!(spot.position, Vec3::X * 4100.0);
        assert_eq!(spot.radius, SpotLight::default().radius);
        let cone = spot.cone.expect("a spot light");
        assert!(cone.direction.distance(Vec3::NEG_Z) < 1e-6);
        assert!(point.cone.is_none());
        assert_eq!(point.position, Vec3::X * 4003.0);
        assert_eq!(point.color, Vec3::new(4.0, 2.0, 1.0));
    }

    #[test]
    fn a_hidden_emitter_gives_no_particles() {
        let mut world = World::new();
        let emitter = (
            Transform::default(),
            ParticleEffect::default(),
            EntityGuid::new(),
        );
        let entity = world.spawn(emitter);
        let count = |world: &World| {
            let mut frame = Vec::new();
            prepare_plankton_data(world, &mut frame, &TransformCache::new(), 0.1);
            frame.len()
        };
        assert_eq!(count(&world), 1);
        world.insert_one(entity, EditorHidden).expect("there");
        assert_eq!(count(&world), 0);
    }

    /// The order has to stay: the sum of the lights is rounded.
    #[test]
    fn of_too_many_lights_the_nearest_are_drawn_in_the_order_of_all() {
        let mut world = World::new();
        let last = MAX_LOCAL_LIGHTS as i32 + 9;
        // The far ones first, and the kinds in turns.
        for x in (0..=last).rev() {
            let transform = Transform::new(Vec3::X * x as f32);
            match x % 2 {
                0 => world.spawn((transform, PointLight::default())),
                _ => world.spawn((transform, SpotLight::default())),
            };
        }
        let (world, cache) = propagated(world);
        let seen_from = |camera: f32| {
            let (lights, all) = local_lights(&world, &cache, Vec3::X * camera);
            assert_eq!(all, last as usize + 1);
            let places = lights.iter().map(|l| l.position.x as i32);
            places.collect::<Vec<_>>()
        };
        assert!(seen_from(0.0).into_iter().eq((0..=last - 10).rev()));
        assert!(seen_from(last as f32).into_iter().eq((10..=last).rev()));
    }

    #[test]
    fn too_many_lights_are_noticed_when_they_start() {
        let mut gather = LocalLightGather::default();
        let drawn = MAX_LOCAL_LIGHTS;
        assert!(gather.notice(drawn, drawn).is_none());
        assert!(gather.notice(drawn + 1, drawn).is_some());
        assert!(gather.notice(drawn + 2, drawn).is_none());
        assert!(gather.notice(drawn, drawn).is_none());
        assert!(gather.notice(drawn + 1, drawn).is_some());
    }

    #[test]
    fn the_shadow_switches_reach_the_instances() {
        use rust_engine::engine::rendering::rendering_3d::skinning::{
            CASTS_SHADOWS, RECEIVES_SHADOWS,
        };
        use rust_engine::engine::rendering::rendering_3d::{
            create_cube, DeferredRenderer, GpuMesh,
        };

        let gpu = match rust_engine::Renderer::new_headless([64, 48], false) {
            Ok(renderer) => renderer.gpu,
            Err(e) => {
                return rust_engine::engine::rendering::common::gpu_context::skip_device_test(e)
            }
        };
        let deferred = DeferredRenderer::new(
            gpu.device.clone(),
            gpu.queue.clone(),
            gpu.memory_allocator.clone(),
            gpu.command_buffer_allocator.clone(),
            gpu.descriptor_set_allocator.clone(),
            64,
            48,
        )
        .expect("a renderer");
        let materials =
            MaterialStore::new(gpu.clone(), deferred.material_layout()).expect("the materials");
        let assets = AssetManager::new(&gpu);
        let (vertices, indices) = create_cube();
        let (zero, half) = (Vec3::ZERO, Vec3::splat(0.5));
        let cube = GpuMesh::new(&gpu.geometry, &vertices, &indices, zero, 1.0, -half, half);
        let cube = vec![cube.expect("a mesh")];
        assets.meshes.write().insert_streamed("cube.mesh", cube);

        for (cast_shadows, receive_shadows, shadows) in [
            (true, false, CASTS_SHADOWS),
            (false, true, RECEIVES_SHADOWS),
        ] {
            let mut world = World::new();
            let renderer = MeshRenderer {
                mesh_path: "cube.mesh".into(),
                cast_shadows,
                receive_shadows,
                ..Default::default()
            };
            world.spawn((Transform::default(), renderer));
            let prepared = prepare_mesh_data(
                &world,
                &assets,
                &TransformCache::default(),
                &mut SkinningBackend::new(gpu.memory_allocator.clone()).expect("the rings"),
                0,
                &materials,
                &mut DrawList::default(),
                true,
                false,
                &HashMap::new(),
                None,
            );
            let check = prepared.expect("prepared").cull_check.expect("wanted");
            let found: Vec<_> = check.instances.iter().map(|i| i.shadows).collect();
            assert_eq!(found, [shadows]);
        }
    }
}
