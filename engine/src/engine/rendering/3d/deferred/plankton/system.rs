use super::super::deferred_renderer::SceneLight;
use super::super::sky_pass::DrawnSky;
use super::emit_pass::{EmitPushConstants, PlanktonEmitPass};
use super::init_pass::PlanktonInitPass;
use super::pool::PlanktonPool;
use super::render_pass::{PlanktonRenderPass, PlanktonRenderPushConstants};
use super::simulate_pass::{PlanktonSimulatePass, SimulatePushConstants};
use crate::engine::camera::CameraView;
use crate::engine::rendering::common::GpuAllocator;
use crate::engine::rendering::frame_packet::{ForceParameters, PlanktonEmitterFrameData};
use glam::{DVec3, Mat4, Vec3, Vec4};
use std::collections::HashMap;
use std::sync::Arc;
use vulkano::command_buffer::allocator::StandardCommandBufferAllocator;
use vulkano::command_buffer::AutoCommandBufferBuilder;
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::descriptor_set::DescriptorSet;
use vulkano::device::{Device, Queue};
use vulkano::image::view::ImageView;
use vulkano::pipeline::PipelineLayout;
use vulkano::render_pass::{Framebuffer, FramebufferCreateInfo, RenderPass};

/// Maximum frames an emitter can be absent before its pool is evicted.
const ABSENCE_EVICTION_THRESHOLD: u32 = 60;

pub struct PlanktonSystem {
    #[allow(dead_code)]
    device: Arc<Device>,
    allocator: Arc<GpuAllocator>,
    descriptor_set_allocator: Arc<StandardDescriptorSetAllocator>,
    init_pass: PlanktonInitPass,
    emit_pass: PlanktonEmitPass,
    simulate_pass: PlanktonSimulatePass,
    render_pass: PlanktonRenderPass,
    pools: HashMap<uuid::Uuid, PlanktonPool>,
    absence_counter: HashMap<uuid::Uuid, u32>,
    /// Accumulated fractional emissions per emitter (for sub-frame accumulation).
    emission_accumulators: HashMap<uuid::Uuid, f32>,
    /// Frame counter used as part of the random seed.
    frame_counter: u32,
    /// Elapsed time since system creation (for turbulence animation).
    elapsed_time: f64,
    /// Cached framebuffer for the plankton HDR render pass.
    hdr_framebuffer: Option<Arc<Framebuffer>>,
    /// Per-frame render data collected during update_frame for later draw.
    pending_draws: Vec<(uuid::Uuid, u32, PlanktonRenderPushConstants)>,
}

impl PlanktonSystem {
    pub fn new(
        device: Arc<Device>,
        queue: Arc<Queue>,
        allocator: Arc<GpuAllocator>,
        command_buffer_allocator: Arc<StandardCommandBufferAllocator>,
        descriptor_set_allocator: Arc<StandardDescriptorSetAllocator>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let init_pass = PlanktonInitPass::new(device.clone())?;
        let emit_pass = PlanktonEmitPass::new(device.clone())?;
        let mut simulate_pass = PlanktonSimulatePass::new(device.clone(), allocator.clone())?;
        let render_pass = PlanktonRenderPass::new(
            device.clone(),
            allocator.clone(),
            command_buffer_allocator.clone(),
            queue.clone(),
        )?;

        // Generate the 3D curl-noise texture and wire it into the simulate pass
        let noise_texture = super::noise::generate_curl_noise_texture(
            allocator.clone(),
            command_buffer_allocator,
            queue,
        )?;
        simulate_pass.set_noise_texture(noise_texture);

        Ok(Self {
            device,
            allocator,
            descriptor_set_allocator,
            init_pass,
            emit_pass,
            simulate_pass,
            render_pass,
            pools: HashMap::new(),
            absence_counter: HashMap::new(),
            emission_accumulators: HashMap::new(),
            frame_counter: 0,
            elapsed_time: 0.0,
            hdr_framebuffer: None,
            pending_draws: Vec::new(),
        })
    }

    /// Get the plankton HDR render pass (for framebuffer compatibility).
    pub fn hdr_render_pass(&self) -> Arc<RenderPass> {
        self.render_pass.render_pass()
    }

    /// The layout that the particles are drawn with. Its set 2 is the frame's.
    pub fn render_layout(&self) -> &Arc<PipelineLayout> {
        self.render_pass.layout()
    }

    /// Update the gbuffer depth reference (call on init and resize).
    pub fn set_gbuffer_depth(
        &mut self,
        depth_view: Arc<ImageView>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.render_pass
            .set_gbuffer_depth(self.descriptor_set_allocator.clone(), depth_view)
    }

    /// Update the HDR framebuffer (call on init and resize).
    pub fn set_hdr_target(
        &mut self,
        hdr_target: Arc<ImageView>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let fb = Framebuffer::new(
            self.render_pass.render_pass(),
            FramebufferCreateInfo {
                attachments: vec![hdr_target],
                ..Default::default()
            },
        )?;
        self.hdr_framebuffer = Some(fb);
        Ok(())
    }

    /// Returns true if there are particles to draw this frame.
    pub fn has_pending_draws(&self) -> bool {
        !self.pending_draws.is_empty()
    }

    pub fn update_frame<L>(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<L>,
        emitters: &[PlanktonEmitterFrameData],
        camera: &CameraView,
        light: &SceneLight,
        sky: Option<&DrawnSky>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        // Fast path: no emitters this frame and no pools to evict or drain.
        // Skips profile scope, counter bumps, and the HashMap iteration below.
        if emitters.is_empty() && self.pools.is_empty() {
            self.pending_draws.clear();
            return Ok(());
        }

        crate::profile_scope!("plankton_update_frame");

        self.frame_counter = self.frame_counter.wrapping_add(1);
        self.pending_draws.clear();

        let camera_right = camera.camera_from_relative.row(0).truncate();
        // Down on the screen, as Y in clip space.
        let screen_down = -camera.camera_from_relative.row(1).truncate();

        // Track which emitters are active this frame
        let mut active_guids: Vec<uuid::Uuid> = Vec::with_capacity(emitters.len());

        for emitter in emitters {
            let guid = emitter.entity_guid;
            let dt = emitter.delta_time;
            active_guids.push(guid);

            // Update elapsed time from the first emitter's dt
            if active_guids.len() == 1 {
                self.elapsed_time += f64::from(dt);
            }

            // Create pool if it doesn't exist
            if !self.pools.contains_key(&guid) {
                let capacity = emitter.capacity;
                let pool = PlanktonPool::new(self.allocator.clone(), capacity)?;
                self.init_pass
                    .prepare_pool(self.descriptor_set_allocator.clone(), guid, &pool)?;
                self.emit_pass
                    .prepare_pool(self.descriptor_set_allocator.clone(), guid, &pool)?;
                self.simulate_pass.prepare_pool(
                    self.descriptor_set_allocator.clone(),
                    guid,
                    &pool,
                )?;
                self.render_pass.prepare_pool(
                    self.descriptor_set_allocator.clone(),
                    guid,
                    &pool,
                )?;
                self.pools.insert(guid, pool);
            }

            // Run init pass if not yet initialized
            let pool = self.pools.get_mut(&guid).expect("pool just inserted");
            if !pool.initialized {
                self.init_pass.dispatch(builder, guid, pool.capacity)?;
                pool.initialized = true;
            }

            let mut transform = Mat4::from_cols_array_2d(&emitter.world_transform);
            let position = transform.w_axis.truncate();
            transform.w_axis = Vec4::W;
            let moved = position - pool.emitter.replace(position).unwrap_or(position);

            // Compute emit count from accumulator
            let accumulator = self.emission_accumulators.entry(guid).or_insert(0.0);
            *accumulator += emitter.emission.emission_rate * dt;
            // None while time stands still: the shader knows a new one by its age of 0.
            let emit_count = match dt > 0.0 {
                true => (*accumulator as u32).min(pool.capacity),
                false => 0,
            };
            *accumulator -= emit_count as f32;

            // Dispatch emit pass
            if emit_count > 0 {
                let push = EmitPushConstants {
                    emitter_transform: transform.to_cols_array_2d(),
                    velocity_base_variance: [
                        emitter.emission.velocity_base[0],
                        emitter.emission.velocity_base[1],
                        emitter.emission.velocity_base[2],
                        emitter.emission.velocity_variance,
                    ],
                    color_start: emitter.visual.color_start,
                    color_end: emitter.visual.color_end,
                    size_lifetime: [
                        emitter.visual.size_start,
                        emitter.visual.size_end,
                        emitter.emission.lifetime_min,
                        emitter.emission.lifetime_max,
                    ],
                    shape_params: emitter.emission.shape_params,
                    shape_type: emitter.emission.shape_type,
                    // A headless run folds its `--seed` in.
                    random_seed: crate::engine::utils::run_seed::mix(u64::from(
                        self.frame_counter.wrapping_mul(2654435761),
                    )) as u32,
                    dt,
                    emit_count,
                };

                self.emit_pass.dispatch(builder, guid, push, emit_count)?;
            }

            // Dispatch simulate pass (always runs for all live particles)
            let capacity = pool.capacity;
            let sim_push = SimulatePushConstants {
                gravity_and_drag: [
                    emitter.forces.gravity[0],
                    emitter.forces.gravity[1],
                    emitter.forces.gravity[2],
                    emitter.forces.drag,
                ],
                wind_and_turb_strength: [
                    emitter.forces.wind[0],
                    emitter.forces.wind[1],
                    emitter.forces.wind[2],
                    emitter.forces.turbulence_strength,
                ],
                turb_origin_and_scale: noise_origin(position, &emitter.forces, self.elapsed_time)
                    .extend(emitter.forces.turbulence_scale)
                    .into(),
                emitter_moved: moved.extend(0.0).into(),
                color_start: emitter.visual.color_start,
                color_end: emitter.visual.color_end,
                size_start: emitter.visual.size_start,
                size_end: emitter.visual.size_end,
                delta_time: dt,
                capacity,
            };

            self.simulate_pass.dispatch(builder, guid, sim_push)?;

            // Queue render draw for the graph execute phase
            let (sun, outside) = light_on_a_particle(light, sky);
            let render_push = PlanktonRenderPushConstants {
                camera_right: camera_right.extend(0.0).into(),
                screen_down: screen_down.extend(emitter.visual.soft_fade_distance).into(),
                emitter: (position - camera.position).extend(0.0).into(),
                light: match emitter.visual.lit {
                    true => sun.extend(1.0).into(),
                    false => [1.0, 1.0, 1.0, 0.0],
                },
                outside: outside.extend(0.0).into(),
            };
            self.pending_draws.push((guid, capacity, render_push));

            // Reset absence counter for active emitters
            self.absence_counter.remove(&guid);
        }

        // Increment absence counters for inactive pools and collect evictions
        let mut to_evict: Vec<uuid::Uuid> = Vec::new();
        for guid in self.pools.keys() {
            if !active_guids.contains(guid) {
                let counter = self.absence_counter.entry(*guid).or_insert(0);
                *counter += 1;
                if *counter >= ABSENCE_EVICTION_THRESHOLD {
                    to_evict.push(*guid);
                }
            }
        }

        // Evict stale pools
        for guid in &to_evict {
            self.pools.remove(guid);
            self.absence_counter.remove(guid);
            self.emission_accumulators.remove(guid);
            self.init_pass.remove_pool(guid);
            self.emit_pass.remove_pool(guid);
            self.simulate_pass.remove_pool(guid);
            self.render_pass.remove_pool(guid);
        }

        Ok(())
    }

    /// Execute the plankton billboard render pass into the HDR target.
    /// Called from the render graph execute phase, with this frame's set of
    /// [`render_layout`](Self::render_layout).
    pub fn render_particles<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        frame_set: &Arc<DescriptorSet>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        use vulkano::command_buffer::{
            RenderPassBeginInfo, SubpassBeginInfo, SubpassContents, SubpassEndInfo,
        };
        use vulkano::pipeline::graphics::viewport::{Scissor, Viewport};

        let framebuffer = self
            .hdr_framebuffer
            .as_ref()
            .ok_or("plankton: HDR framebuffer not set")?;

        let extent = framebuffer.extent();
        let viewport = Viewport {
            offset: [0.0, 0.0],
            extent: [extent[0] as f32, extent[1] as f32],
            depth_range: 0.0..=1.0,
        };
        let scissor = Scissor {
            offset: [0, 0],
            extent: [extent[0], extent[1]],
        };

        builder
            .begin_render_pass(
                RenderPassBeginInfo {
                    clear_values: vec![None], // Load, not clear
                    ..RenderPassBeginInfo::framebuffer(framebuffer.clone())
                },
                SubpassBeginInfo {
                    contents: SubpassContents::Inline,
                    ..Default::default()
                },
            )?
            .set_viewport(0, smallvec::smallvec![viewport])?
            .set_scissor(0, smallvec::smallvec![scissor])?;

        self.render_pass
            .draw(builder, frame_set, &self.pending_draws)?;

        builder.end_render_pass(SubpassEndInfo::default())?;

        Ok(())
    }
}

/// Where an emitter is in the noise that pushes its particles about. The noise repeats at
/// every whole number, and only what is past the last one stays exact in an `f32`.
fn noise_origin(emitter: Vec3, forces: &ForceParameters, elapsed: f64) -> Vec3 {
    let past = DVec3::splat(elapsed * f64::from(forces.turbulence_speed));
    (emitter.as_dvec3() * f64::from(forces.turbulence_scale) + past)
        .fract_gl()
        .as_vec3()
}

/// The light that a rough white surface facing the sun sends to the eye (`lighting.frag`):
/// a particle has no side of its own, so it takes the sun fully and of the other light the
/// mean of all directions, which is the second and only for where nothing is around. No shadow
/// falls on it.
fn light_on_a_particle(light: &SceneLight, sky: Option<&DrawnSky>) -> (Vec3, Vec3) {
    let sun = Vec3::from(light.directional_light_color) * light.directional_light_intensity;
    let two_colors = Vec3::from(light.ambient_above) + Vec3::from(light.ambient_below);
    let ambient = sky.map_or(two_colors / 2.0, |sky| sky.light.all);
    (sun / std::f32::consts::PI, ambient)
}

impl super::super::pass::DeferredPass for PlanktonSystem {
    fn name(&self) -> &'static str {
        "plankton"
    }

    // No `resize`: particle pools are size-independent.

    fn rebind(
        &mut self,
        inputs: &super::super::pass::PassInputs,
    ) -> Result<(), crate::engine::rendering::error::RenderError> {
        self.set_gbuffer_depth(inputs.gbuffer_depth.clone())?;
        self.set_hdr_target(inputs.hdr_target.clone())
            .map_err(Into::into)
    }
}
