//! Culling on the GPU: which instances each view sees, and the commands that
//! draw them.
//!
//! Every run gives the same commands in the same order, whatever order the GPU
//! works in. Each instance has a slot, those of a mesh side by side. The passes,
//! each in `shaders/cull/`:
//!
//! 1. `cull_test`: sets the bit of a slot if the view sees its instance.
//! 2. `cull_count`, `cull_sum`: count the bits before each word.
//! 3. `cull_list`: writes a seen instance where the count of its slot says.
//! 4. `cull_commands`: a draw for each mesh, over its part of that list.

use super::geometry_store::MeshGeometry;
use super::mesh_manager::GpuMesh;
use super::shadow::CASCADES;
use super::shadow_mesh::{self, CELL_IN_TEXELS, LEVELS};
use super::skinning::{InstanceData, CASTS_SHADOWS, NO_LAST, RECEIVES_SHADOWS};
use crate::engine::math::{Aabb, Frustum};
use crate::engine::rendering::common::gpu_context::GpuContext;
use crate::engine::rendering::common::readback::{self, copy_to_host};
use crate::engine::rendering::common::GpuAllocator;
use glam::{Mat4, Vec3};
use std::error::Error;
use std::ops::Range;
use std::sync::Arc;
use vulkano::buffer::{Buffer, BufferContents, BufferCreateInfo, BufferUsage, Subbuffer};
use vulkano::command_buffer::{
    AutoCommandBufferBuilder, DrawIndexedIndirectCommand, PrimaryAutoCommandBuffer,
};
use vulkano::descriptor_set::allocator::StandardDescriptorSetAllocator;
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::device::{Device, DeviceOwned};
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::pipeline::compute::ComputePipelineCreateInfo;
use vulkano::pipeline::layout::PipelineDescriptorSetLayoutCreateInfo;
use vulkano::pipeline::{
    ComputePipeline, PipelineBindPoint, PipelineLayout, PipelineShaderStageCreateInfo,
};

mod shaders {
    vulkano_shaders::shader! {
        shaders: {
            test: { ty: "compute", path: "src/engine/rendering/shaders/cull/cull_test.comp" },
            count: { ty: "compute", path: "src/engine/rendering/shaders/cull/cull_count.comp" },
            sum: { ty: "compute", path: "src/engine/rendering/shaders/cull/cull_sum.comp" },
            list: { ty: "compute", path: "src/engine/rendering/shaders/cull/cull_list.comp" },
            commands: { ty: "compute", path: "src/engine/rendering/shaders/cull/cull_commands.comp" },
        },
    }
}
use shaders::Push;

/// The bits of a chunk of 256 words.
const SLOTS_PER_CHUNK: u32 = 256 * 32;

/// A mesh with instances in this frame. The instances name it by its place in
/// the list.
#[derive(Clone)]
pub struct DrawnMesh {
    pub geometry: Arc<MeshGeometry>,
    /// Its place in the `MeshManager`: the order the meshes are drawn in.
    pub mesh_index: usize,
    /// Its box, in its own space.
    pub bounds: Aabb,
    pub instance_count: u32,
    /// The scale of its largest instance, if it has coarse levels: how much they
    /// are stretched.
    pub largest_scale: f32,
    /// The box around all of its instances in the world, if its levels are chosen by how far
    /// off they are.
    pub in_world: Option<Aabb>,
}

impl DrawnMesh {
    /// The coarsest level that is not farther off than `view` allows. `None` for a mesh
    /// whose levels are chosen by their cells.
    fn level_by_error(&self, view: &CullView) -> Option<usize> {
        let (errors, bounds) = (self.geometry.level_errors()?, self.in_world?);
        let allowed = view.allowed(&bounds, GROUND_PIXELS);
        let fits = |level: &usize| errors[*level] * self.largest_scale <= allowed;
        Some((0..LEVELS).rev().find(fits).unwrap_or(0))
    }

    /// Which of the block's indices `view` draws: the coarsest level that it may.
    /// `cull_commands.comp` does the same.
    fn indices(&self, view: &CullView) -> Range<u32> {
        let first = self.geometry.range().first_index;
        let ends = self.geometry.level_ends();
        let cells = shadow_mesh::cells(self.largest_scale);
        let fits =
            |&level: &usize| cells[level] <= view.widest_cell() && ends[level] > ends[level - 1];
        let level = match self.level_by_error(view) {
            Some(level) => (level > 0).then_some(level),
            None => (1..LEVELS).rev().find(fits),
        };
        match level {
            Some(level) => first + ends[level - 1]..first + ends[level],
            None => first..first + ends[0],
        }
    }
}

/// Collects the instances of a frame in any order, and their meshes. The list
/// keeps its memory from frame to frame: [`finish`](Self::finish) ends a frame,
/// and the list is ready for the next once what it gave is dropped.
#[derive(Default)]
pub struct DrawList {
    instances: Vec<InstanceData>,
    meshes: Vec<DrawnMesh>,
    /// By `mesh_index`: 1 + the place in `meshes`, 0 for none.
    places: Vec<u32>,
    /// Whose instance was added last, and where its next one was in the last
    /// frame if that one had the same.
    owner: Option<Owner>,
    next_last: usize,
    /// By entity id: where its first instance is, in the last frame that had it.
    first: Vec<u32>,
    /// What each instance is, in this frame and in the last.
    known: Vec<Known>,
    last_known: Vec<Known>,
}

/// Whose an instance is, for [`DrawList::add`]: together with the mesh, what
/// tells which instance of the last frame is the same one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Owner {
    pub entity: hecs::Entity,
    /// How many matrices the entity's palette has. With another skeleton it is
    /// not the same instance: its bones do not fit the last frame's.
    pub palette_len: usize,
}

/// Where an added instance is: its place among those of its frame, and that of
/// its mesh among [`FrameDraws::meshes`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawnInstance {
    pub instance: u32,
    pub mesh: u32,
}

/// An instance to draw, for [`DrawList::add`].
#[derive(Clone, Copy)]
pub struct DrawInstance {
    pub model: Mat4,
    /// Where its palette is ([`InstanceData::palette_base`]).
    pub palette_base: u32,
    pub material: u32,
    pub casts_shadows: bool,
    pub receives_shadows: bool,
}

impl DrawInstance {
    /// An instance of `model` with the fallback palette and material, casting
    /// and receiving shadows: what an unconfigured `MeshRenderer` means.
    pub const fn new(model: Mat4) -> Self {
        Self {
            model,
            palette_base: 0,
            material: 0,
            casts_shadows: true,
            receives_shadows: true,
        }
    }
}

/// `None` is nobody's instance, which no other is the same as.
type Known = Option<(Owner, usize)>;

/// What a frame of a [`DrawList`] draws: its meshes, and its instances for as
/// long as this lives. Dropping it clears them from the list.
pub struct FrameDraws<'a> {
    pub meshes: Vec<DrawnMesh>,
    instances: &'a mut Vec<InstanceData>,
}

impl FrameDraws<'_> {
    pub fn instances(&self) -> &[InstanceData] {
        self.instances
    }
}

impl Drop for FrameDraws<'_> {
    fn drop(&mut self) {
        self.instances.clear();
    }
}

impl DrawList {
    /// An instance of `mesh`. `owner` is whose it is; an entity's instances
    /// come one after the other. Without an owner the instance is new every
    /// frame.
    pub fn add(
        &mut self,
        owner: Option<Owner>,
        mesh_index: usize,
        mesh: &GpuMesh,
        instance: DrawInstance,
    ) -> DrawnInstance {
        if owner != self.owner {
            self.owner = owner;
            if let Some(owner) = owner {
                self.start_entity(owner.entity);
            }
        }
        if self.places.len() <= mesh_index {
            self.places.resize(mesh_index + 1, 0);
        }
        let place = &mut self.places[mesh_index];
        if *place == 0 {
            self.meshes.push(DrawnMesh {
                geometry: mesh.geometry.clone(),
                mesh_index,
                bounds: Aabb::new(mesh.aabb_min, mesh.aabb_max),
                instance_count: 0,
                largest_scale: 0.0,
                in_world: None,
            });
            *place = self.meshes.len() as u32;
        }
        let added = DrawnInstance {
            instance: self.instances.len() as u32,
            mesh: *place - 1,
        };
        let drawn = &mut self.meshes[added.mesh as usize];
        let known = self.owner.map(|owner| (owner, mesh_index));
        let last = self.next_last;
        let same = known.is_some() && self.last_known.get(last) == Some(&known);
        self.next_last += 1;
        self.known.push(known);
        let casts = u32::from(instance.casts_shadows) * CASTS_SHADOWS;
        let receives = u32::from(instance.receives_shadows) * RECEIVES_SHADOWS;
        self.instances.push(InstanceData {
            model: instance.model.to_cols_array_2d(),
            palette_base: instance.palette_base,
            material: instance.material,
            mesh: added.mesh,
            rank: drawn.instance_count,
            last: if same { last as u32 } else { NO_LAST },
            shadows: casts | receives,
        });
        drawn.instance_count += 1;
        if mesh.geometry.has_coarse_levels() {
            let [x, y, z] = [0, 1, 2].map(|axis| instance.model.col(axis).length());
            drawn.largest_scale = drawn.largest_scale.max(x).max(y).max(z);
        }
        if mesh.geometry.level_errors().is_some() {
            let own = drawn.bounds.transformed(&instance.model);
            let others = drawn.in_world.unwrap_or(own);
            drawn.in_world = Some(Aabb::new(others.min.min(own.min), others.max.max(own.max)));
        }
        added
    }

    /// The first instance of `entity` this frame is the next one added: notes
    /// where it is, and where the entity's first one was in the last frame.
    fn start_entity(&mut self, entity: hecs::Entity) {
        let id = entity.id() as usize;
        if self.first.len() <= id {
            self.first.resize(id + 1, 0);
        }
        let first = self.instances.len() as u32;
        self.next_last = std::mem::replace(&mut self.first[id], first) as usize;
    }

    /// Ends the frame: its instances and its meshes, together so that neither
    /// is read without the other. Of a list with nothing added, the frame is
    /// empty.
    pub fn finish(&mut self) -> FrameDraws<'_> {
        self.owner = None;
        std::mem::swap(&mut self.known, &mut self.last_known);
        self.known.clear();
        for mesh in &self.meshes {
            self.places[mesh.mesh_index] = 0;
        }
        FrameDraws {
            meshes: std::mem::take(&mut self.meshes),
            instances: &mut self.instances,
        }
    }
}

/// What an instance is tested against.
#[derive(Clone)]
pub struct CullView {
    /// Relative to `camera_position`.
    pub frustum: Frustum,
    pub camera_position: Vec3,
    /// How wide the texels are, in metres, if the view is a shadow cascade's. Such
    /// a view sees no instance that casts no shadow, and every skinned one that
    /// does, since their boxes are those of the bind pose. Of a skinned mesh it draws
    /// a coarse level (`shadow_mesh`).
    pub cascade_texel: Option<f32>,
    /// Where the camera looks, and how large a pixel of its picture is a metre ahead, in
    /// metres.
    pub looks: Vec3,
    pub pixel: f32,
}

/// How far off the camera may draw the ground, in pixels. Where that is seen from its edge, its
/// texture moves by several times as much.
pub const GROUND_PIXELS: f32 = 0.5;

impl CullView {
    /// How far off what it draws in this box may be: so many pixels at the nearest depth of the
    /// box, or one texel.
    pub fn allowed(&self, bounds: &Aabb, pixels: f32) -> f32 {
        self.cascade_texel.unwrap_or_else(|| {
            let middle = (bounds.center() - self.camera_position).dot(self.looks);
            let depth = middle - bounds.half_extents().dot(self.looks.abs());
            depth.max(0.0) * self.pixel * pixels
        })
    }

    /// Of the levels it may draw. The camera draws whole meshes: less than any.
    fn widest_cell(&self) -> f32 {
        self.cascade_texel
            .map_or(-1.0, |texel| texel * CELL_IN_TEXELS)
    }

    /// The CPU's test, which the GPU's is held against: how far the instance is
    /// from being seen (negative) or not (positive).
    fn margin(&self, instance: &InstanceData, mesh: &DrawnMesh) -> f32 {
        if self.cascade_texel.is_some() && instance.shadows & CASTS_SHADOWS == 0 {
            return f32::NEG_INFINITY;
        }
        if self.cascade_texel.is_some() && instance.palette_base != 0 {
            return f32::INFINITY;
        }
        let mut model = Mat4::from_cols_array_2d(&instance.model);
        model.w_axis -= self.camera_position.extend(0.0);
        let bounds = mesh.bounds.transformed(&model);
        self.frustum.aabb_margin(bounds.min, bounds.max)
    }
}

/// `Mesh` in `cull.glsl` (std430).
#[derive(Clone, Copy, BufferContents)]
#[repr(C)]
struct MeshInfo {
    center: [f32; 3],
    first_index: u32,
    half_size: [f32; 3],
    first_slot: u32,
    level_ends: [u32; LEVELS],
    cells: [f32; LEVELS],
    vertex_offset: i32,
    instance_count: u32,
    command: u32,
    block: u32,
    block_first_command: u32,
    /// For a mesh whose levels are chosen by how far off they are: [`HAS_LEVELS`], and two
    /// bits for the one that each view draws.
    levels: u32,
    _pad: [u32; 2],
}

const HAS_LEVELS: u32 = 1 << 31;

// `Mesh` in `cull.glsl` has them in vectors of 4, and `cull_commands.comp` counts from 3.
const _: () = assert!(LEVELS == 4);

/// `View` in `cull.glsl` (std430).
#[derive(Clone, Copy, BufferContents)]
#[repr(C)]
struct ViewInfo {
    planes: [[f32; 4]; 6],
    camera_position: [f32; 3],
    widest_cell: f32,
}

/// Passes and the buffers they need, one set for each ring slot.
pub struct GpuCull {
    allocator: Arc<GpuAllocator>,
    descriptor_set_allocator: Arc<StandardDescriptorSetAllocator>,
    layout: Arc<PipelineLayout>,
    test: Arc<ComputePipeline>,
    count: Arc<ComputePipeline>,
    sum: Arc<ComputePipeline>,
    list: Arc<ComputePipeline>,
    commands: Arc<ComputePipeline>,
    slots: Vec<SlotBuffers>,
    /// How many groups the device dispatches along one dimension.
    group_limit: u32,
}

/// Groups of 64 invocations for `count` items, along a second dimension once
/// there are more than `limit`: `invocation_index` in `cull.glsl` undoes it.
fn groups_of_64(count: u32, limit: u32) -> [u32; 3] {
    let groups = count.div_ceil(64);
    [groups.min(limit), groups.div_ceil(limit), 1]
}

/// The meshes in one block of the `GeometryStore`, and the commands that draw
/// them: one bind, one indirect draw.
struct Block {
    /// A mesh of it, to bind it.
    geometry: Arc<MeshGeometry>,
    commands: Range<u32>,
}

/// How much one frame needs, or a slot has.
#[derive(Clone, Copy, PartialEq)]
struct Size {
    views: u32,
    instances: u32,
    meshes: u32,
    blocks: u32,
}

impl Size {
    fn words(self) -> u32 {
        // The end of the last mesh's slots can be the first bit of one more.
        self.instances / 32 + 1
    }

    fn chunks(self) -> u32 {
        self.instances / SLOTS_PER_CHUNK + 1
    }
}

/// Every buffer holds the views one after another.
struct SlotBuffers {
    size: Size,
    meshes: Subbuffer<[MeshInfo]>,
    views: Subbuffer<[ViewInfo]>,
    seen: Subbuffer<[u32]>,
    before: Subbuffer<[u32]>,
    chunk_before: Subbuffer<[u32]>,
    visible: Subbuffer<[u32]>,
    commands: Subbuffer<[DrawIndexedIndirectCommand]>,
    counts: Subbuffer<[u32]>,
}

/// A command that the GPU wrote, as it is drawn.
struct Drawn {
    command: DrawIndexedIndirectCommand,
    /// The number of the geometry block that is bound for it.
    block: u32,
    instances: Vec<u32>,
}

impl Drawn {
    /// Whether it draws what `view` should see of this mesh. The place in the block alone
    /// does not say so: two meshes can have the same one in two blocks.
    fn is_of(&self, mesh: &DrawnMesh, view: &CullView) -> bool {
        let (range, indices) = (mesh.geometry.range(), mesh.indices(view));
        self.block == range.block_number
            && self.command.index_count == indices.end - indices.start
            && self.command.first_index == indices.start
            && self.command.vertex_offset == range.first_vertex
    }
}

/// The draws of one frame, once the passes have run.
pub struct IndirectDraws {
    size: Size,
    /// How many views were culled: the buffers have room for `size.views`.
    views: u32,
    visible: Subbuffer<[u32]>,
    commands: Subbuffer<[DrawIndexedIndirectCommand]>,
    counts: Subbuffer<[u32]>,
    blocks: Vec<Block>,
}

impl IndirectDraws {
    /// What the instances of `view`'s draws count in: `gl_InstanceIndex` is a
    /// place in here, and there is the instance. `None` for a view that was not
    /// culled this frame.
    pub fn visible(&self, view: u32) -> Option<Subbuffer<[u32]>> {
        if view >= self.views {
            return None;
        }
        let start = u64::from(view * self.size.instances);
        let end = start + u64::from(self.size.instances);
        Some(self.visible.clone().slice(start..end))
    }

    /// Records the draws of `view`, one call for each block, and returns how
    /// many calls that are. An error for a view that was not culled.
    ///
    /// # Safety
    /// `builder` is in a render pass, and has bound a pipeline that reads
    /// `Vertex3D` and all it needs but the mesh. It finds its instances through
    /// [`visible`](Self::visible) of the same view. Whatever the bound sets
    /// reference without vulkano knowing (a `MaterialTable`'s textures) must
    /// outlive the GPU's use of the command buffer, since the buffer does not
    /// hold it.
    pub unsafe fn draw(
        &self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        view: u32,
    ) -> Result<u32, Box<dyn Error>> {
        if view >= self.views {
            return Err(format!("view {view} was not culled this frame").into());
        }
        let limit = builder
            .device()
            .physical_device()
            .properties()
            .max_draw_indirect_count;
        for (i, block) in self.blocks.iter().enumerate() {
            let commands = &block.commands;
            if commands.end - commands.start > limit {
                return Err(format!("the GPU draws at most {limit} meshes of one block").into());
            }
            block.geometry.bind(builder)?;
            let first = u64::from(view * self.size.meshes);
            let at = first + u64::from(commands.start)..first + u64::from(commands.end);
            let count = u64::from(view * self.size.blocks) + i as u64;
            // SAFETY: `cull_commands` wrote a command for each mesh of the
            // block, each inside its buffers, and counts no more than those.
            // The caller answers for the rest.
            unsafe {
                builder.draw_indexed_indirect_count_unchecked(
                    self.commands.clone().slice(at),
                    self.counts.clone().index(count),
                    commands.end - commands.start,
                    size_of::<DrawIndexedIndirectCommand>() as u32,
                );
            }
        }
        Ok(self.blocks.len() as u32)
    }

    /// Reads back, once the GPU is done, the commands of each view in the order
    /// they are drawn.
    fn read_back(&self, gpu: &GpuContext, views: usize) -> Result<Vec<Vec<Drawn>>, Box<dyn Error>> {
        let mut copies = readback::commands(gpu)?;
        let visible = copy_to_host(gpu, &mut copies, &self.visible)?;
        let commands = copy_to_host(gpu, &mut copies, &self.commands)?;
        let counts = copy_to_host(gpu, &mut copies, &self.counts)?;
        readback::submit_and_wait(gpu, copies)?;
        let (visible, commands, counts) = (visible.read()?, commands.read()?, counts.read()?);

        let mut result = Vec::new();
        for view in 0..views {
            let mut draws = Vec::new();
            for (i, block) in self.blocks.iter().enumerate() {
                let range = &block.commands;
                let count = counts[view * self.size.blocks as usize + i];
                if count > range.end - range.start {
                    return Err(format!("{count} commands for the meshes {range:?}").into());
                }
                let first = view * self.size.meshes as usize + range.start as usize;
                for command in &commands[first..first + count as usize] {
                    let first = view * self.size.instances as usize;
                    let first = first + command.first_instance as usize;
                    let instances = visible
                        .get(first..first + command.instance_count as usize)
                        .ok_or_else(|| format!("view {view}: {command:?} is out of bounds"))?;
                    draws.push(Drawn {
                        command: *command,
                        block: block.geometry.range().block_number,
                        instances: instances.to_vec(),
                    });
                }
            }
            result.push(draws);
        }
        Ok(result)
    }

    /// Holds what the GPU draws, once it is done, against the CPU's test, and
    /// returns what that says of each view. Instances may differ if the test
    /// was within 1 cm, and one of a thousand at most.
    pub fn check(
        &self,
        gpu: &GpuContext,
        meshes: &[DrawnMesh],
        views: &[CullView],
        check: &CullCheck,
    ) -> Result<Vec<SeenByView>, Box<dyn Error>> {
        let draws = self.read_back(gpu, views.len())?;
        let mut result = Vec::new();
        for (view, draws) in views.iter().zip(draws) {
            let mut drawn = vec![false; check.instances.len()];
            let mut seen = SeenByView::default();
            for draw in draws {
                let triangles = u64::from(draw.command.index_count / 3);
                seen.drawn_triangles += triangles * u64::from(draw.command.instance_count);
                for &i in &draw.instances {
                    let instance = check.instances.get(i as usize);
                    let instance = instance.ok_or_else(|| format!("no instance {i}"))?;
                    let right = draw.is_of(&meshes[instance.mesh as usize], view);
                    if !right || std::mem::replace(&mut drawn[i as usize], true) {
                        let what = if right { "twice" } else { "with a wrong mesh" };
                        return Err(format!("the GPU draws instance {i} {what}").into());
                    }
                }
            }
            for (i, instance) in check.instances.iter().enumerate() {
                let mesh = &meshes[instance.mesh as usize];
                let margin = view.margin(instance, mesh);
                if margin >= 0.0 {
                    seen.instances += 1;
                    seen.triangles += mesh.indices(view).len() as u32 / 3;
                    seen.fingerprint = seen.fingerprint.wrapping_add(check.hashes[i]);
                }
                if (margin >= 0.0) != drawn[i] {
                    seen.differ += 1;
                    if margin.abs() > 0.01 {
                        return Err(format!(
                            "the GPU's culling is wrong about instance {i}, by {margin} m"
                        )
                        .into());
                    }
                }
            }
            if seen.differ * 1000 > seen.instances {
                return Err(format!(
                    "the GPU's culling differs in {} of {} instances",
                    seen.differ, seen.instances
                )
                .into());
            }
            result.push(seen);
        }
        Ok(result)
    }
}

/// For [`IndirectDraws::check`]: the instances of the frame, and what each
/// adds to `RenderCounters::visible_fingerprint`.
pub struct CullCheck {
    pub instances: Vec<InstanceData>,
    pub hashes: Vec<u64>,
}

/// What the CPU's test says of a view.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SeenByView {
    pub instances: u32,
    pub triangles: u32,
    pub fingerprint: u64,
    /// Instances that the GPU decided otherwise.
    pub differ: u32,
    /// The sum over the commands that the GPU wrote, which can be other than `triangles`
    /// where the two decided otherwise.
    pub drawn_triangles: u64,
}

impl GpuCull {
    /// For frames in `slots` ring slots.
    pub fn new(
        device: Arc<Device>,
        allocator: Arc<GpuAllocator>,
        descriptor_set_allocator: Arc<StandardDescriptorSetAllocator>,
        slots: usize,
    ) -> Result<Self, Box<dyn Error>> {
        let stage = |module: Arc<vulkano::shader::ShaderModule>| {
            let main = module.entry_point("main").ok_or("a shader without main")?;
            Ok::<_, Box<dyn Error>>(PipelineShaderStageCreateInfo::new(main))
        };
        let stages = [
            stage(shaders::load_test(device.clone())?)?,
            stage(shaders::load_count(device.clone())?)?,
            stage(shaders::load_sum(device.clone())?)?,
            stage(shaders::load_list(device.clone())?)?,
            stage(shaders::load_commands(device.clone())?)?,
        ];
        let layout = PipelineLayout::new(
            device.clone(),
            PipelineDescriptorSetLayoutCreateInfo::from_stages(&stages)
                .into_pipeline_layout_create_info(device.clone())?,
        )?;
        let pipeline = |stage| {
            let info = ComputePipelineCreateInfo::stage_layout(stage, layout.clone());
            ComputePipeline::new(device.clone(), None, info)
        };
        let [test, count, sum, list, commands] = stages.map(pipeline);
        let group_limit = device
            .physical_device()
            .properties()
            .max_compute_work_group_count[0];
        Ok(Self {
            group_limit,
            test: test?,
            count: count?,
            sum: sum?,
            list: list?,
            commands: commands?,
            layout,
            slots: (0..slots)
                .map(|_| SlotBuffers::new(&allocator, Size::LEAST))
                .collect::<Result<_, _>>()?,
            allocator,
            descriptor_set_allocator,
        })
    }

    /// Records the passes. `slot` is free: no frame on the GPU uses it.
    /// `instances` are those of `meshes`, with `InstanceData::mesh` and `rank`
    /// set, and may have room for more behind them.
    pub fn record(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        slot: usize,
        instances: &Subbuffer<[InstanceData]>,
        meshes: &[DrawnMesh],
        views: &[CullView],
    ) -> Result<IndirectDraws, Box<dyn Error>> {
        let (infos, blocks) = mesh_infos(meshes, views);
        if views.len() > 15 {
            return Err("a mesh has room for the levels of 15 views".into());
        }
        let instance_count = meshes.iter().map(|mesh| mesh.instance_count).sum();
        if u64::from(instance_count) > instances.len() {
            return Err("more instances are drawn than were written".into());
        }
        let need = Size {
            views: views.len() as u32,
            instances: instance_count,
            meshes: meshes.len() as u32,
            blocks: blocks.len() as u32,
        };
        let buffers = &mut self.slots[slot];
        if !buffers.size.fits(need) {
            *buffers = SlotBuffers::new(&self.allocator, need.with_room(buffers.size))?;
        }
        let size = buffers.size;
        buffers.meshes.write()?[..infos.len()].copy_from_slice(&infos);
        for (info, view) in buffers.views.write()?.iter_mut().zip(views) {
            *info = ViewInfo {
                planes: view.frustum.planes().map(|plane| {
                    let [x, y, z] = plane.normal.into();
                    [x, y, z, plane.distance]
                }),
                camera_position: view.camera_position.into(),
                widest_cell: view.widest_cell(),
            };
        }

        let set = DescriptorSet::new(
            self.descriptor_set_allocator.clone(),
            self.layout.set_layouts()[0].clone(),
            [
                WriteDescriptorSet::buffer(0, instances.clone()),
                WriteDescriptorSet::buffer(1, buffers.meshes.clone()),
                WriteDescriptorSet::buffer(2, buffers.views.clone()),
                WriteDescriptorSet::buffer(3, buffers.seen.clone()),
                WriteDescriptorSet::buffer(4, buffers.before.clone()),
                WriteDescriptorSet::buffer(5, buffers.chunk_before.clone()),
                WriteDescriptorSet::buffer(6, buffers.visible.clone()),
                WriteDescriptorSet::buffer(7, buffers.commands.clone()),
                WriteDescriptorSet::buffer(8, buffers.counts.clone()),
            ],
            [],
        )?;
        // The words the instances of this frame need, not those there is room for.
        let push = Push {
            view_count: need.views,
            instance_count,
            mesh_count: need.meshes,
            words: need.words(),
            chunks: need.chunks(),
            visible_stride: size.instances,
            command_stride: size.meshes,
            block_count: size.blocks,
        };
        builder
            .fill_buffer(buffers.seen.clone(), 0)?
            .fill_buffer(buffers.counts.clone(), 0)?
            .bind_descriptor_sets(PipelineBindPoint::Compute, self.layout.clone(), 0, set)?
            .push_constants(self.layout.clone(), 0, push)?;
        let passes = [
            (&self.test, groups_of_64(instance_count, self.group_limit)),
            (&self.count, [need.chunks(), need.views, 1]),
            (&self.sum, [need.views, 1, 1]),
            (&self.list, groups_of_64(instance_count, self.group_limit)),
            (&self.commands, groups_of_64(need.meshes, self.group_limit)),
        ];
        for (pipeline, groups) in passes {
            builder.bind_pipeline_compute(pipeline.clone())?;
            // SAFETY: the shaders stay inside the buffers: `size` fits, the
            // meshes of the instances exist, and their ranks are below the
            // counts that the slots were given out by.
            unsafe { builder.dispatch(groups) }?;
        }
        Ok(IndirectDraws {
            size,
            views: need.views,
            visible: buffers.visible.clone(),
            commands: buffers.commands.clone(),
            counts: buffers.counts.clone(),
            blocks,
        })
    }
}

impl Size {
    /// `visible` is bound for one view alone, at an offset that a storage
    /// buffer may have: 256 bytes on every device. The camera and each cascade
    /// are what a frame with a shadow needs; nothing depends on it, since
    /// [`IndirectDraws`] knows how many were culled.
    const LEAST: Size = Size {
        views: 1 + CASCADES as u32,
        instances: 256,
        meshes: 64,
        blocks: 4,
    };

    fn fits(self, need: Size) -> bool {
        self.views >= need.views
            && self.instances >= need.instances
            && self.meshes >= need.meshes
            && self.blocks >= need.blocks
    }

    /// Twice what there was before, until this fits. Multiples of `LEAST`.
    fn with_room(self, had: Size) -> Size {
        let room = |need: u32, mut had: u32| {
            while had < need {
                had *= 2;
            }
            had
        };
        Size {
            views: room(self.views, had.views),
            instances: room(self.instances, had.instances),
            meshes: room(self.meshes, had.meshes),
            blocks: room(self.blocks, had.blocks),
        }
    }
}

impl SlotBuffers {
    fn new(allocator: &Arc<GpuAllocator>, size: Size) -> Result<Self, Box<dyn Error>> {
        fn buffer<T: BufferContents>(
            allocator: &Arc<GpuAllocator>,
            usage: BufferUsage,
            memory: MemoryTypeFilter,
            len: u32,
        ) -> Result<Subbuffer<[T]>, Box<dyn Error>> {
            Ok(Buffer::new_slice(
                allocator.clone(),
                BufferCreateInfo {
                    usage: usage | BufferUsage::STORAGE_BUFFER,
                    ..Default::default()
                },
                AllocationCreateInfo {
                    memory_type_filter: memory,
                    ..Default::default()
                },
                len.into(),
            )?)
        }
        let written = MemoryTypeFilter::PREFER_DEVICE | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE;
        let on_gpu = MemoryTypeFilter::PREFER_DEVICE;
        let none = BufferUsage::empty();
        let read_back = BufferUsage::TRANSFER_SRC;
        let draws = BufferUsage::INDIRECT_BUFFER | read_back;
        Ok(Self {
            size,
            meshes: buffer(allocator, none, written, size.meshes)?,
            views: buffer(allocator, none, written, size.views)?,
            seen: buffer(
                allocator,
                BufferUsage::TRANSFER_DST,
                on_gpu,
                size.views * size.words(),
            )?,
            before: buffer(allocator, none, on_gpu, size.views * size.words())?,
            chunk_before: buffer(allocator, none, on_gpu, size.views * size.chunks())?,
            visible: buffer(allocator, read_back, on_gpu, size.views * size.instances)?,
            commands: buffer(allocator, draws, on_gpu, size.views * size.meshes)?,
            counts: buffer(
                allocator,
                draws | BufferUsage::TRANSFER_DST,
                on_gpu,
                size.views * size.blocks,
            )?,
        })
    }
}

/// The levels of a mesh for the shader, by how far off they are.
fn levels_by_error(mesh: &DrawnMesh, views: &[CullView]) -> u32 {
    let mut levels = HAS_LEVELS;
    for (i, view) in views.iter().enumerate() {
        match mesh.level_by_error(view) {
            Some(level) => levels |= (level as u32) << (2 * i),
            None => return 0,
        }
    }
    levels
}

/// The table of the meshes, and each block with its commands.
fn mesh_infos(meshes: &[DrawnMesh], views: &[CullView]) -> (Vec<MeshInfo>, Vec<Block>) {
    let mut first_slot = 0;
    let mut infos: Vec<MeshInfo> = meshes
        .iter()
        .map(|mesh| {
            let range = mesh.geometry.range();
            let info = MeshInfo {
                center: mesh.bounds.center().into(),
                first_index: range.first_index,
                half_size: mesh.bounds.half_extents().into(),
                first_slot,
                level_ends: mesh.geometry.level_ends(),
                cells: shadow_mesh::cells(mesh.largest_scale),
                vertex_offset: range.first_vertex as i32,
                instance_count: mesh.instance_count,
                command: 0,
                block: 0,
                block_first_command: 0,
                levels: levels_by_error(mesh, views),
                _pad: [0; 2],
            };
            first_slot += mesh.instance_count;
            info
        })
        .collect();

    let block_of = |mesh: usize| meshes[mesh].geometry.range().block_number;
    let mut order: Vec<usize> = (0..meshes.len()).collect();
    order.sort_by_key(|&mesh| (block_of(mesh), meshes[mesh].mesh_index));
    let mut blocks = Vec::new();
    let mut command = 0;
    for (block, members) in order
        .chunk_by(|&a, &b| block_of(a) == block_of(b))
        .enumerate()
    {
        let first = command;
        for &mesh in members {
            infos[mesh].command = command;
            infos[mesh].block = block as u32;
            infos[mesh].block_first_command = first;
            command += 1;
        }
        blocks.push(Block {
            geometry: meshes[members[0]].geometry.clone(),
            commands: first..command,
        });
    }
    (infos, blocks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rendering::rendering_3d::shadow::{ShadowSettings, SHADOW_MAP_SIZE};
    use crate::engine::rendering::rendering_3d::shadow_mesh::{coarse_levels, tests::skinned_ball};
    use crate::engine::rendering::rendering_3d::Vertex3D;
    use glam::{Quat, Vec3};

    /// What the GPU did for one view: the commands, in the order of the draws,
    /// each with the instances it draws.
    type Draws = Vec<([u32; 3], Vec<u32>)>;

    struct Scene {
        gpu: Arc<GpuContext>,
        cull: GpuCull,
        meshes: Vec<DrawnMesh>,
        instances: Vec<InstanceData>,
    }

    /// Not `rand`, so that a failure comes back.
    struct Random(u64);
    impl Random {
        fn below(&mut self, end: u32) -> u32 {
            self.0 = crate::engine::utils::run_seed::splitmix64(self.0);
            (self.0 >> 33) as u32 % end
        }
        fn between(&mut self, low: f32, high: f32) -> f32 {
            low + (high - low) * self.below(1 << 20) as f32 / (1 << 20) as f32
        }
    }

    impl Scene {
        /// `count` instances of 40 meshes in one block.
        fn new(count: u32) -> Option<Self> {
            Self::with(count, 40, 0)
        }

        /// `large` more meshes, each too large for any block but its own.
        fn with(count: u32, small: usize, large: usize) -> Option<Self> {
            let gpu = GpuContext::for_tests()?;
            let mut random = Random(7);
            let mut meshes: Vec<DrawnMesh> = (0..small + large)
                .map(|i| DrawnMesh {
                    // Every fourth of the small ones has coarse levels, and half of those
                    // are chosen by how far off they are.
                    geometry: if i < small && i % 4 == 1 {
                        let (vertices, indices) = skinned_ball();
                        let coarse = coarse_levels(&vertices, &indices);
                        if i % 8 == 1 {
                            gpu.geometry.stage(&vertices, &indices, &coarse, None)
                        } else {
                            let errors = Some([0.0, 0.01, 0.02, 0.1]);
                            gpu.geometry.stage(&vertices, &indices, &coarse, errors)
                        }
                    } else {
                        let count = 3 * (i + 1) + if i < small { 0 } else { 3 << 19 };
                        let coarse = Default::default();
                        gpu.geometry.stage(
                            &[Vertex3D::default(); 3],
                            &vec![0; count],
                            &coarse,
                            None,
                        )
                    }
                    .and_then(|staged| gpu.geometry.place(staged))
                    .expect("a mesh"),
                    largest_scale: [1.0, 3.0, 0.2][i % 3],
                    in_world: None,
                    mesh_index: i,
                    bounds: Aabb::new(
                        Vec3::new(-0.5, random.between(-2.0, 0.0), -1.0),
                        Vec3::new(random.between(0.5, 3.0), 1.0, 1.0),
                    ),
                    instance_count: 0,
                })
                .collect();
            let instances: Vec<InstanceData> = (0..count)
                .map(|_| {
                    let mesh = random.below(meshes.len() as u32);
                    let rank = meshes[mesh as usize].instance_count;
                    meshes[mesh as usize].instance_count += 1;
                    let mut place = || random.between(-60.0, 60.0);
                    let at = Vec3::new(place(), place(), place());
                    let turn = Quat::from_rotation_y(at.x) * Quat::from_rotation_x(at.y);
                    let scale = Vec3::new(1.0, 0.5 + at.z.abs() / 50.0, 1.0);
                    InstanceData {
                        model: Mat4::from_scale_rotation_translation(scale, turn, at)
                            .to_cols_array_2d(),
                        palette_base: u32::from(rank % 7 == 3),
                        material: 0,
                        mesh,
                        rank,
                        last: NO_LAST,
                        shadows: if rank % 5 == 1 { 0 } else { CASTS_SHADOWS },
                    }
                })
                .collect();
            for (i, mesh) in meshes.iter_mut().enumerate() {
                let own = instances.iter().filter(|it| it.mesh == i as u32);
                let boxes = own.map(|it| {
                    mesh.bounds
                        .transformed(&Mat4::from_cols_array_2d(&it.model))
                });
                mesh.in_world = Some(Aabb::from_points(boxes.flat_map(|it| [it.min, it.max])));
            }
            Some(Self {
                cull: GpuCull::new(
                    gpu.device.clone(),
                    gpu.memory_allocator.clone(),
                    gpu.descriptor_set_allocator.clone(),
                    1,
                )
                .expect("the passes"),
                gpu,
                meshes,
                instances,
            })
        }

        fn record(&mut self, views: &[CullView]) -> IndirectDraws {
            let gpu = &self.gpu;
            // One more than are drawn: a buffer cannot be empty.
            let spare = InstanceData {
                model: Mat4::ZERO.to_cols_array_2d(),
                palette_base: 0,
                material: 0,
                mesh: 0,
                rank: 0,
                last: NO_LAST,
                shadows: 0,
            };
            let instances = Buffer::from_iter(
                gpu.memory_allocator.clone(),
                BufferCreateInfo {
                    usage: BufferUsage::STORAGE_BUFFER,
                    ..Default::default()
                },
                AllocationCreateInfo {
                    memory_type_filter: MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
                    ..Default::default()
                },
                [self.instances.as_slice(), &[spare]].concat(),
            )
            .expect("a buffer");
            let mut builder = readback::commands(gpu).expect("a builder");
            let draws = self
                .cull
                .record(&mut builder, 0, &instances, &self.meshes, views)
                .expect("recorded");
            readback::submit_and_wait(gpu, builder).expect("done");
            draws
        }

        fn check(
            &self,
            draws: &IndirectDraws,
            views: &[CullView],
        ) -> Result<Vec<SeenByView>, Box<dyn Error>> {
            let check = CullCheck {
                instances: self.instances.clone(),
                hashes: vec![1; self.instances.len()],
            };
            draws.check(&self.gpu, &self.meshes, views, &check)
        }

        /// The draws of each view, which are also those that the CPU's test wants.
        fn run(&mut self, views: &[CullView]) -> Vec<Draws> {
            let draws = self.record(views);
            let gpu = &self.gpu;
            let seen = self.check(&draws, views).expect("right");
            let draws = draws.read_back(gpu, views.len()).expect("read");
            for (seen, draws) in seen.iter().zip(&draws) {
                let drawn: usize = draws.iter().map(|draw| draw.instances.len()).sum();
                assert!(drawn.abs_diff(seen.instances as usize) <= seen.differ as usize);
                assert_eq!(seen.fingerprint, u64::from(seen.instances));
                if seen.differ == 0 {
                    assert_eq!(seen.drawn_triangles, u64::from(seen.triangles));
                }
            }
            let key = |command: DrawIndexedIndirectCommand| {
                [
                    command.index_count,
                    command.first_index,
                    command.vertex_offset,
                ]
            };
            draws
                .into_iter()
                .map(|draws| {
                    draws
                        .into_iter()
                        .map(|draw| (key(draw.command), draw.instances))
                        .collect()
                })
                .collect()
        }

        /// How far `view` is from seeing instance `i` otherwise.
        fn margin(&self, view: &CullView, i: u32) -> f32 {
            let instance = &self.instances[i as usize];
            view.margin(instance, &self.meshes[instance.mesh as usize])
        }

        /// `draws` without the instances so close to a plane that a GPU may
        /// round to the other side, and without the draws that are then empty.
        fn clear(&self, view: &CullView, mut draws: Draws) -> Draws {
            for (_, instances) in &mut draws {
                instances.retain(|&i| self.margin(view, i).abs() > 1e-3);
            }
            draws.retain(|(_, instances)| !instances.is_empty());
            draws
        }

        /// What `view` sees, by the CPU's test, in the order of the draws: by
        /// block, then by mesh.
        fn reference(&self, view: &CullView) -> Draws {
            let mut meshes: Vec<usize> = (0..self.meshes.len()).collect();
            meshes.sort_by_key(|&m| self.meshes[m].geometry.range().block_number);
            let mut seen = vec![Vec::new(); self.meshes.len()];
            for (i, instance) in self.instances.iter().enumerate() {
                if self.margin(view, i as u32) >= 0.0 {
                    seen[instance.mesh as usize].push(i as u32);
                }
            }
            let draws = meshes.into_iter().map(|m| {
                let indices = self.meshes[m].indices(view);
                let first_vertex = self.meshes[m].geometry.range().first_vertex;
                let mesh = [indices.len() as u32, indices.start, first_vertex];
                (mesh, std::mem::take(&mut seen[m]))
            });
            self.clear(view, draws.collect())
        }
    }

    fn view(far: f32, cascade_texel: Option<f32>) -> CullView {
        let projection = Mat4::perspective_rh(1.0, 1.5, 0.1, far);
        let camera_position = Vec3::new(3.0, 5.0, 40.0);
        let rotation = Mat4::look_to_rh(Vec3::ZERO, -camera_position.normalize(), Vec3::Y);
        CullView {
            frustum: Frustum::from_view_projection(projection * rotation),
            camera_position,
            cascade_texel,
            looks: -camera_position.normalize(),
            pixel: 0.001,
        }
    }

    #[test]
    fn the_gpu_draws_what_the_cpu_sees() {
        // One word, one chunk and more than a chunk of slots, and their edges.
        let counts = [0, 1, 31, 32, 33, 8191, 8192, 8193, 40_000].map(|count| (count, 40, 0));
        // More meshes and more blocks than there is room for at first, and none.
        let meshes = [(300, 64, 0), (300, 65, 5), (5000, 300, 9), (0, 0, 0)];
        for (count, small, large) in counts.into_iter().chain(meshes) {
            let Some(mut scene) = Scene::with(count, small, large) else {
                return;
            };
            let views = [
                view(50.0, None),
                view(20.0, Some(0.02)),
                view(30.0, Some(0.2)),
                view(40.0, Some(0.6)),
            ];
            let draws = scene.run(&views);
            for (draws, view) in draws.iter().zip(&views) {
                assert_eq!(
                    scene.clear(view, draws.clone()),
                    scene.reference(view),
                    "{count} instances of {small} and {large} meshes"
                );
            }
            assert_eq!(draws, scene.run(&views), "again, in used buffers");
        }
    }

    #[test]
    fn two_blocks_that_are_bound_the_wrong_way_around_are_noticed() {
        let Some(mut scene) = Scene::with(3000, 300, 5) else {
            return;
        };
        let views = [view(50.0, None)];
        let mut draws = scene.record(&views);
        let [first, second, ..] = &mut draws.blocks[..] else {
            panic!("the meshes are in one block");
        };
        std::mem::swap(&mut first.geometry, &mut second.geometry);
        let error = scene.check(&draws, &views).expect_err("wrong");
        assert!(error.to_string().contains("with a wrong mesh"), "{error}");
    }

    #[test]
    fn a_view_can_see_nothing_and_everything() {
        let Some(mut scene) = Scene::new(3000) else {
            return;
        };
        let nothing = CullView {
            frustum: Frustum::from_view_projection(Mat4::from_translation(Vec3::X * 1e5)),
            camera_position: Vec3::ZERO,
            cascade_texel: None,
            looks: Vec3::X,
            pixel: 0.001,
        };
        let everything = CullView {
            // Depth from 0 to 1, with the scene around the middle.
            frustum: Frustum::from_view_projection(
                Mat4::from_translation(Vec3::Z * 0.5) * Mat4::from_scale(Vec3::splat(1e-4)),
            ),
            camera_position: Vec3::ZERO,
            cascade_texel: None,
            looks: Vec3::X,
            pixel: 0.001,
        };
        let draws = scene.run(&[nothing, everything]);
        assert!(draws[0].is_empty(), "no command counts");
        let seen: usize = draws[1].iter().map(|(_, instances)| instances.len()).sum();
        assert_eq!(seen, 3000);
    }

    const INSTANCE: DrawInstance = DrawInstance::new(Mat4::IDENTITY);

    #[test]
    fn the_list_gives_each_mesh_a_place_and_each_instance_a_rank() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let mesh = |size: f32| {
            let corner = Vec3::splat(size);
            GpuMesh::new(
                &gpu.geometry,
                &[Vertex3D::default(); 3],
                &[0, 1, 2],
                Vec3::ZERO,
                size,
                -corner,
                corner,
            )
            .expect("a mesh")
        };
        let (small, large) = (mesh(1.0), mesh(2.0));
        let mut list = DrawList::default();
        for round in 0..2 {
            let mut add = |index, mesh| {
                list.add(None, index, mesh, INSTANCE);
            };
            // Another first one each time, so a place left over would show.
            if round == 1 {
                add(3, &large);
            }
            add(7, &small);
            add(3, &large);
            add(7, &small);
            let frame = list.finish();
            let places: Vec<_> = frame.instances().iter().map(|i| (i.mesh, i.rank)).collect();
            let counts: Vec<_> = frame
                .meshes
                .iter()
                .map(|m| (m.mesh_index, m.instance_count, m.bounds.max.x))
                .collect();
            if round == 0 {
                assert_eq!(places, [(0, 0), (1, 0), (0, 1)]);
                assert_eq!(counts, [(7, 2, 1.0), (3, 1, 2.0)]);
            } else {
                assert_eq!(places, [(0, 0), (1, 0), (0, 1), (1, 1)]);
                assert_eq!(counts, [(3, 2, 2.0), (7, 2, 1.0)]);
            }
            drop(frame);
            let again = list.finish();
            assert!(again.instances().is_empty() && again.meshes.is_empty());
        }
    }

    #[test]
    fn an_instance_names_the_same_one_of_the_last_frame() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let corners = [Vertex3D::default(); 3];
        let (zero, one) = (Vec3::ZERO, Vec3::ONE);
        let mesh = GpuMesh::new(&gpu.geometry, &corners, &[0, 1, 2], zero, 1.0, zero, one);
        let mesh = mesh.expect("a mesh");
        let mut world = hecs::World::new();
        let [a, b, c] = [(); 3].map(|()| world.spawn(()));
        let mut list = DrawList::default();
        // Entities with their bones and the meshes they show.
        let mut last = |things: &[(hecs::Entity, usize, &[usize])]| {
            for &(entity, palette_len, meshes) in things {
                for &index in meshes {
                    let owner = Some(Owner {
                        entity,
                        palette_len,
                    });
                    list.add(owner, index, &mesh, INSTANCE);
                }
            }
            let frame = list.finish();
            let last: Vec<_> = frame.instances().iter().map(|i| i.last).collect();
            last
        };
        const NEW: u32 = NO_LAST;
        assert_eq!(last(&[(a, 0, &[1, 2]), (b, 0, &[1])]), [NEW, NEW, NEW]);
        assert_eq!(last(&[(a, 0, &[1, 2]), (b, 0, &[1])]), [0, 1, 2]);
        // In another order, with a new one between them.
        let mixed: [(_, _, &[usize]); 3] = [(b, 0, &[1]), (c, 0, &[1]), (a, 0, &[1, 2])];
        assert_eq!(last(&mixed), [2, NEW, 0, 1]);
        // `b` was away for a frame.
        assert_eq!(last(&[(a, 0, &[1, 2])]), [2, 3]);
        assert_eq!(last(&[(b, 0, &[1]), (a, 0, &[1, 2])]), [NEW, 0, 1]);
        // Another mesh, and another skeleton.
        assert_eq!(last(&[(b, 0, &[2]), (a, 5, &[1, 2])]), [NEW, NEW, NEW]);
        // An entity that got the id of a dead one.
        world.despawn(b).expect("alive");
        let d = world.spawn(());
        assert_eq!(d.id(), b.id());
        assert_eq!(last(&[(d, 0, &[2]), (a, 5, &[1, 2])]), [NEW, 1, 2]);
        // Without an owner there is nothing to go by, also right after one.
        for _ in 0..2 {
            let a = Some(Owner {
                entity: a,
                palette_len: 5,
            });
            list.add(a, 1, &mesh, INSTANCE);
            list.add(None, 1, &mesh, INSTANCE);
            list.add(None, 1, &mesh, INSTANCE);
            let last: Vec<_> = list.finish().instances().iter().map(|i| i.last).collect();
            assert_eq!(last[1..], [NEW, NEW]);
        }
    }

    #[test]
    fn groups_go_along_a_second_dimension_past_the_limit() {
        assert_eq!(groups_of_64(0, 65_535), [0, 0, 1]);
        assert_eq!(groups_of_64(65, 65_535), [2, 1, 1]);
        assert_eq!(groups_of_64(64 * 65_535, 65_535), [65_535, 1, 1]);
        assert_eq!(groups_of_64(64 * 65_535 + 1, 65_535), [65_535, 2, 1]);
    }

    #[test]
    fn a_dispatch_of_two_dimensions_draws_the_same() {
        let Some(mut scene) = Scene::with(3000, 200, 0) else {
            return;
        };
        let views = [view(50.0, None), view(30.0, Some(0.6))];
        let one = scene.run(&views);
        // 47 groups of instances and 4 of meshes: both go past it.
        scene.cull.group_limit = 3;
        assert_eq!(scene.run(&views), one);
    }

    #[test]
    fn a_view_that_was_not_culled_has_no_list() {
        let Some(mut scene) = Scene::new(10) else {
            return;
        };
        let gpu = scene.gpu.clone();
        let instances = Buffer::from_iter(
            gpu.memory_allocator.clone(),
            BufferCreateInfo {
                usage: BufferUsage::STORAGE_BUFFER,
                ..Default::default()
            },
            AllocationCreateInfo {
                memory_type_filter: MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
                ..Default::default()
            },
            scene.instances.clone(),
        )
        .expect("a buffer");
        let mut builder = readback::commands(&gpu).expect("a builder");
        let draws = scene
            .cull
            .record(
                &mut builder,
                0,
                &instances,
                &scene.meshes,
                &[view(50.0, None)],
            )
            .expect("recorded");
        assert!(draws.visible(0).is_some());
        assert!(draws.visible(1).is_none(), "room for it, but not culled");
    }

    /// A level is as wrong as its cells are large on the largest instance.
    #[test]
    fn a_cascade_draws_the_level_that_fits_its_texels() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        let (vertices, indices) = skinned_ball();
        let (zero, half) = (Vec3::ZERO, Vec3::splat(0.5));
        let mesh = GpuMesh::new(&gpu.geometry, &vertices, &indices, zero, 0.5, -half, half);
        let mesh = mesh.expect("a mesh");
        // The levels that the four default cascades and the camera draw.
        let levels = |scales: &[f32]| {
            let mut list = DrawList::default();
            for &scale in scales {
                let instance = DrawInstance::new(Mat4::from_scale(Vec3::new(0.1, scale, 0.1)));
                list.add(None, 0, &mesh, instance);
            }
            let drawn = list.finish().meshes.remove(0);
            let first = mesh.geometry.range().first_index;
            let ends = mesh.geometry.level_ends();
            let cascades = ShadowSettings::default().cascade_sizes;
            let texels = cascades.map(|size| Some(size / SHADOW_MAP_SIZE as f32));
            [texels[0], texels[1], texels[2], texels[3], None].map(|cascade| {
                let view = view(10.0, cascade);
                let end = drawn.indices(&view).end - first;
                ends.iter().position(|&e| e == end).expect("a level")
            })
        };
        assert_eq!(levels(&[1.0]), [0, 1, 2, 3, 0]);
        assert_eq!(levels(&[0.2]), [1, 2, 3, 3, 0]);
        assert_eq!(levels(&[1.0, 3.0, 1.0]), [0, 0, 1, 2, 0]);
        assert_eq!(levels(&[50.0]), [0, 0, 0, 0, 0]);
    }

    /// The camera allows half a pixel at the nearest depth of the box, and a cascade one texel.
    #[test]
    fn a_view_draws_the_coarsest_level_that_is_right_enough() {
        let Some(gpu) = GpuContext::for_tests() else {
            return;
        };
        // Not in order: the second is off by more than the third.
        let errors = [0.0, 0.3, 0.1, 1.0];
        let coarse = [2, 3, 4].map(|count| vec![0; 3 * count]);
        let corners = [Vertex3D::default(); 3];
        let staged = gpu.geometry.stage(&corners, &[0; 3], &coarse, Some(errors));
        let geometry = staged.and_then(|staged| gpu.geometry.place(staged));
        let mesh = GpuMesh {
            geometry: geometry.expect("a mesh"),
            center: Vec3::ZERO,
            radius: 1.0,
            aabb_min: Vec3::NEG_ONE,
            aabb_max: Vec3::ONE,
        };
        let level = |view: &CullView, scale: f32, places: &[f32]| {
            let mut list = DrawList::default();
            for &x in places {
                let model =
                    Mat4::from_translation(Vec3::X * x) * Mat4::from_scale(Vec3::splat(scale));
                list.add(None, 0, &mesh, DrawInstance::new(model));
            }
            let drawn = list.finish().meshes.remove(0);
            drawn.indices(view).len() / 3 - 1
        };
        // Looks along x, where half a pixel is a millimetre for each metre.
        let mut camera = view(10.0, None);
        (camera.camera_position, camera.looks) = (Vec3::ZERO, Vec3::X);
        camera.pixel = 0.002;
        // The box begins a metre before its middle.
        let is = |place: f32| level(&camera, 1.0, &[place]);
        assert_eq!([100.0, 102.0, 1000.0, 1002.0].map(is), [0, 2, 2, 3]);
        assert_eq!(is(-1000.0), 0, "behind it nothing is said");
        assert_eq!(
            level(&camera, 2.0, &[203.0]),
            2,
            "twice as large, twice as far off"
        );
        assert_eq!(level(&camera, 2.0, &[201.0]), 0);
        assert_eq!(
            level(&camera, 1.0, &[1002.0, 102.0]),
            2,
            "the nearest one says"
        );
        let cascade = |texel: f32| level(&view(10.0, Some(texel)), 1.0, &[0.0]);
        assert_eq!([0.05, 0.1, 0.99, 1.0].map(cascade), [0, 2, 2, 3]);
    }
}
