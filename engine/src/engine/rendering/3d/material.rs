//! Materials on the GPU: one descriptor set with every texture and every
//! material's parameters. An instance names its material by index.

use crate::engine::assets::asset_source::content_key;
use crate::engine::rendering::common::gpu_context::GpuContext;
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::sync::Arc;
use vulkano::buffer::{Buffer, BufferContents, BufferCreateInfo, BufferUsage};
use vulkano::descriptor_set::allocator::{
    StandardDescriptorSetAllocator, StandardDescriptorSetAllocatorCreateInfo,
};
use vulkano::descriptor_set::layout::{
    DescriptorBindingFlags, DescriptorSetLayout, DescriptorSetLayoutBinding,
    DescriptorSetLayoutCreateInfo, DescriptorType,
};
use vulkano::descriptor_set::{DescriptorSet, WriteDescriptorSet};
use vulkano::device::Device;
use vulkano::image::sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo};
use vulkano::image::view::ImageView;
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::shader::ShaderStages;

/// Default 1×1 fallback colors (RGBA8).
const DEFAULT_ALBEDO_RGBA: [u8; 4] = [255, 255, 255, 255];
/// Tangent-space "flat" normal (pointing straight out).
const DEFAULT_NORMAL_RGBA: [u8; 4] = [128, 128, 255, 255];
/// glTF convention: G = roughness = 1, B = metallic = 0.
const DEFAULT_METALLIC_ROUGHNESS_RGBA: [u8; 4] = [0, 255, 0, 255];
/// Full ambient occlusion (no darkening).
const DEFAULT_AO_RGBA: [u8; 4] = [255, 255, 255, 255];

/// The set of `gbuffer.frag` that holds the materials, and its bindings.
pub const MATERIAL_SET: usize = 1;
const SAMPLER: u32 = 0;
const PARAMS: u32 = 1;
const TEXTURES: u32 = 2;

/// The most textures all materials together may use. The layout's upper bound:
/// a table takes as many slots as it has textures.
const MAX_TEXTURES: u32 = 4096;

/// The layout of [`MATERIAL_SET`]. Reflection cannot describe it: the shader
/// does not say how long its array of textures is.
pub(crate) fn material_set_layout(
    device: &Arc<Device>,
) -> Result<DescriptorSetLayoutCreateInfo, Box<dyn Error>> {
    let binding = |descriptor_type| DescriptorSetLayoutBinding {
        stages: ShaderStages::FRAGMENT,
        ..DescriptorSetLayoutBinding::descriptor_type(descriptor_type)
    };
    let textures = DescriptorSetLayoutBinding {
        binding_flags: DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT,
        descriptor_count: MAX_TEXTURES,
        ..binding(DescriptorType::SampledImage)
    };
    let info = DescriptorSetLayoutCreateInfo {
        bindings: [
            (SAMPLER, binding(DescriptorType::Sampler)),
            (PARAMS, binding(DescriptorType::StorageBuffer)),
            (TEXTURES, textures),
        ]
        .into_iter()
        .collect(),
        ..Default::default()
    };
    let support = device.descriptor_set_layout_support(&info)?;
    if !support.is_some_and(|s| s.max_variable_descriptor_count >= MAX_TEXTURES) {
        return Err(format!("the GPU cannot have {MAX_TEXTURES} textures in one set").into());
    }
    Ok(info)
}

/// What a surface looks like: the textures, and what they are multiplied by.
///
/// A texture is 2D, has one sample, a format that can be filtered, and no usage
/// but sampled and transfer. Nothing checks it: vulkano does not see the draws
/// read them.
#[derive(Clone)]
pub struct Material {
    pub albedo: Arc<ImageView>,
    pub normal: Arc<ImageView>,
    pub metallic_roughness: Arc<ImageView>,
    pub ao: Arc<ImageView>,
    pub base_color_factor: [f32; 4],
    pub metallic_factor: f32,
    pub roughness_factor: f32,
    pub emissive_factor: [f32; 3],
}

impl Material {
    /// White, for a mesh without a material. Its textures also stand in for
    /// those another material lacks.
    fn fallback(gpu: &GpuContext) -> Result<Self, Box<dyn Error>> {
        use vulkano::format::Format;
        let texture = |color, format| solid_texture(gpu, color, format);
        Ok(Self {
            // A color is decoded, the others are data.
            albedo: texture(DEFAULT_ALBEDO_RGBA, Format::R8G8B8A8_SRGB)?,
            normal: texture(DEFAULT_NORMAL_RGBA, Format::R8G8B8A8_UNORM)?,
            metallic_roughness: texture(DEFAULT_METALLIC_ROUGHNESS_RGBA, Format::R8G8B8A8_UNORM)?,
            ao: texture(DEFAULT_AO_RGBA, Format::R8G8B8A8_UNORM)?,
            base_color_factor: [1.0; 4],
            metallic_factor: 1.0,
            roughness_factor: 0.5,
            emissive_factor: [0.0; 3],
        })
    }
}

/// `Material` in `gbuffer.frag` (std430). The textures are slots of the array.
#[derive(Clone, Copy, BufferContents)]
#[repr(C)]
pub(crate) struct MaterialParams {
    pub base_color_factor: [f32; 4],
    pub emissive_factor: [f32; 3],
    pub metallic_factor: f32,
    pub roughness_factor: f32,
    pub albedo: u32,
    pub normal: u32,
    pub metallic_roughness: u32,
    pub ao: u32,
    _pad: [u32; 3],
}

/// All materials as one frame sees them. Never changed: a new material makes a
/// new table, and frames in flight keep the one they came with.
pub struct MaterialTable {
    set: Arc<DescriptorSet>,
    len: u32,
    /// What the set's array points at. vulkano does not know: listing every
    /// texture again for every draw took it 14 ms for 64 draws and 1,000
    /// textures.
    _textures: Vec<Arc<ImageView>>,
}

impl MaterialTable {
    /// Bound as [`MATERIAL_SET`]. The array's slots look empty to vulkano, so
    /// its checked draws refuse the set.
    ///
    /// Whoever submits a draw with it keeps the table until the GPU is done.
    pub fn set(&self) -> &Arc<DescriptorSet> {
        &self.set
    }
}

/// Makes the tables.
struct TableBuilder {
    gpu: Arc<GpuContext>,
    layout: Arc<DescriptorSetLayout>,
    /// Of its own, since vulkano sizes a pool for so many sets of the layout's
    /// upper bound, 32 by default.
    sets: Arc<StandardDescriptorSetAllocator>,
    sampler: Arc<Sampler>,
}

impl TableBuilder {
    /// The first material is the fallback. Also gives the indices of the
    /// materials that got its textures, because their own do not fit.
    fn build(
        &self,
        materials: &[Material],
    ) -> Result<(Arc<MaterialTable>, Vec<u32>), Box<dyn Error>> {
        let mut textures = Vec::new();
        let mut slots = HashMap::new();
        let mut without = Vec::new();
        let mut params = Vec::with_capacity(materials.len());
        for (index, material) in materials.iter().enumerate() {
            let views =
                |m: &Material| [&m.albedo, &m.normal, &m.metallic_roughness, &m.ao].map(Arc::clone);
            let mut own = views(material);
            // One texture may be in several places.
            let new: HashSet<_> = own.iter().map(Arc::as_ptr).collect();
            let new = new.iter().filter(|v| !slots.contains_key(*v)).count();
            if textures.len() + new > MAX_TEXTURES as usize {
                without.push(index as u32);
                own = views(&materials[0]);
            }
            let [albedo, normal, metallic_roughness, ao] = own.map(|view| {
                *slots.entry(Arc::as_ptr(&view)).or_insert_with(|| {
                    textures.push(view);
                    textures.len() as u32 - 1
                })
            });
            params.push(MaterialParams {
                base_color_factor: material.base_color_factor,
                emissive_factor: material.emissive_factor,
                metallic_factor: material.metallic_factor,
                roughness_factor: material.roughness_factor,
                albedo,
                normal,
                metallic_roughness,
                ao,
                _pad: [0; 3],
            });
        }
        let params = Buffer::from_iter(
            self.gpu.memory_allocator.clone(),
            BufferCreateInfo {
                usage: BufferUsage::STORAGE_BUFFER,
                ..Default::default()
            },
            AllocationCreateInfo {
                memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
                    | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
                ..Default::default()
            },
            params,
        )?;
        let set = DescriptorSet::new_variable(
            self.sets.clone(),
            self.layout.clone(),
            textures.len() as u32,
            [
                WriteDescriptorSet::sampler(SAMPLER, self.sampler.clone()),
                WriteDescriptorSet::buffer(PARAMS, params),
            ],
            [],
        )?;
        let array = WriteDescriptorSet::image_view_array(TEXTURES, 0, textures.iter().cloned());
        // SAFETY: the set is new, so nobody uses it, and the table holds the
        // textures as long as the set.
        unsafe { set.as_raw().update(&[array], &[]) }?;
        let table = MaterialTable {
            set,
            len: materials.len() as u32,
            _textures: textures,
        };
        Ok((Arc::new(table), without))
    }
}

struct Loaded {
    index: u32,
    /// The [`content_key`]s of what it was read from.
    files: Vec<String>,
    outdated: bool,
}

/// The materials by the path that entities name them by.
///
/// A material keeps its index for good, so an index fits every table made after
/// the material was added.
pub struct MaterialStore {
    builder: TableBuilder,
    /// By the [`content_key`] of the path, so that a material has one identity
    /// however a scene spells its path.
    by_path: HashMap<String, Loaded>,
    /// The key of each spelling that is not the key itself.
    keys: HashMap<String, String>,
    /// By index. The first is the fallback.
    materials: Vec<Material>,
    table: Arc<MaterialTable>,
    changed: bool,
}

impl MaterialStore {
    /// `layout` is that of [`MATERIAL_SET`] in the geometry pass.
    pub fn new(
        gpu: Arc<GpuContext>,
        layout: Arc<DescriptorSetLayout>,
    ) -> Result<Self, Box<dyn Error>> {
        let materials = vec![Material::fallback(&gpu)?];
        let builder = TableBuilder {
            sets: Arc::new(StandardDescriptorSetAllocator::new(
                gpu.device.clone(),
                StandardDescriptorSetAllocatorCreateInfo {
                    set_count: 1,
                    ..Default::default()
                },
            )),
            sampler: Sampler::new(
                gpu.device.clone(),
                SamplerCreateInfo {
                    mag_filter: Filter::Linear,
                    min_filter: Filter::Linear,
                    address_mode: [SamplerAddressMode::Repeat; 3],
                    ..Default::default()
                },
            )?,
            layout,
            gpu,
        };
        Ok(Self {
            table: builder.build(&materials)?.0,
            builder,
            by_path: HashMap::new(),
            keys: HashMap::new(),
            materials,
            changed: false,
        })
    }

    /// What a mesh without a material is drawn with.
    pub fn fallback(&self) -> &Material {
        &self.materials[0]
    }

    /// What was loaded for `path`, however it is spelled.
    fn loaded(&self, path: &str) -> Option<&Loaded> {
        self.by_path
            .get(path)
            .or_else(|| match self.keys.get(path) {
                Some(key) => self.by_path.get(key),
                None => self.by_path.get(&content_key(path)),
            })
    }

    /// Keeps the key of this spelling. Every instance asks for its material in
    /// every frame, and working out the key allocates.
    pub fn remember(&mut self, path: &str) {
        if !self.by_path.contains_key(path) && !self.keys.contains_key(path) {
            self.keys.insert(path.to_owned(), content_key(path));
        }
    }

    /// Loaded, and none of its files has changed since.
    pub fn is_current(&self, path: &str) -> bool {
        self.loaded(path).is_some_and(|loaded| !loaded.outdated)
    }

    /// Adds the material of `path`, read from `files`, or puts it in the place
    /// of the one that was loaded before. `None`, for one that cannot be read,
    /// keeps that one, or stands for the fallback. Either way it is current
    /// until one of `files` changes.
    pub fn insert(&mut self, path: &str, material: Option<Material>, files: Vec<String>) {
        let path = content_key(path);
        let mut files: Vec<_> = files.iter().map(|file| content_key(file)).collect();
        let known = self.by_path.get(&path).map(|loaded| loaded.index);
        let index = match (known, material) {
            (Some(index), Some(material)) => {
                self.materials[index as usize] = material;
                index
            }
            (Some(index), None) => {
                // It is still made of those it was read from before.
                files.extend(self.by_path.remove(&path).into_iter().flat_map(|l| l.files));
                files.sort();
                files.dedup();
                index
            }
            (None, material) => {
                let material = material.unwrap_or_else(|| self.fallback().clone());
                self.materials.push(material);
                self.materials.len() as u32 - 1
            }
        };
        self.changed = true;
        self.by_path.insert(
            path,
            Loaded {
                index,
                files,
                outdated: false,
            },
        );
    }

    /// Marks the materials that were read from `file`. False if there are none.
    pub fn file_changed(&mut self, file: &str) -> bool {
        let file = content_key(file);
        let mut any = false;
        for loaded in self.by_path.values_mut() {
            if loaded.files.contains(&file) {
                loaded.outdated = true;
                any = true;
            }
        }
        any
    }

    /// The index for an instance. `None` if nobody loaded `path`, or if no
    /// table could be made with it.
    pub fn index(&self, path: &str) -> Option<u32> {
        let index = self.loaded(path)?.index;
        (index < self.table.len).then_some(index)
    }

    /// Makes a new table if a material was added or replaced. Gives the paths
    /// of the materials that have the fallback's textures in it, because their
    /// own do not fit, in order. If no table can be made, the old one stays in
    /// use until the next call tries again, and that is the error.
    pub fn update(&mut self) -> Result<Vec<String>, Box<dyn Error>> {
        if !self.changed {
            return Ok(Vec::new());
        }
        let (table, without) = self.builder.build(&self.materials)?;
        self.changed = false;
        self.table = table;
        let names = self.by_path.iter();
        let names = names.filter(|(_, loaded)| without.contains(&loaded.index));
        let mut names: Vec<_> = names.map(|(path, _)| path.clone()).collect();
        names.sort_unstable();
        Ok(names)
    }

    /// The most textures all materials together may have in a table.
    pub const MAX_TEXTURES: u32 = MAX_TEXTURES;

    /// For the packet whose instances have indices from this store.
    pub fn table(&self) -> &Arc<MaterialTable> {
        &self.table
    }
}

/// Creates a 1×1 solid-color texture. `R8G8B8A8_SRGB` for colors, and
/// `R8G8B8A8_UNORM` for data (normals, metallic-roughness, AO), which must not
/// be decoded.
pub fn solid_texture(
    gpu: &GpuContext,
    color: [u8; 4],
    format: vulkano::format::Format,
) -> Result<Arc<ImageView>, Box<dyn Error>> {
    use vulkano::command_buffer::{
        AutoCommandBufferBuilder, CopyBufferToImageInfo, PrimaryCommandBufferAbstract,
    };
    use vulkano::image::{Image, ImageCreateInfo, ImageType, ImageUsage};
    use vulkano::sync::GpuFuture;

    let image = Image::new(
        gpu.memory_allocator.clone(),
        ImageCreateInfo {
            image_type: ImageType::Dim2d,
            format,
            extent: [1, 1, 1],
            usage: ImageUsage::TRANSFER_DST | ImageUsage::SAMPLED,
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::PREFER_DEVICE,
            ..Default::default()
        },
    )?;

    let staging = Buffer::from_iter(
        gpu.memory_allocator.clone(),
        BufferCreateInfo {
            usage: BufferUsage::TRANSFER_SRC,
            ..Default::default()
        },
        AllocationCreateInfo {
            memory_type_filter: MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
            ..Default::default()
        },
        color,
    )?;

    let mut builder = AutoCommandBufferBuilder::primary(
        gpu.command_buffer_allocator.clone(),
        gpu.queue.queue_family_index(),
        vulkano::command_buffer::CommandBufferUsage::OneTimeSubmit,
    )?;
    builder.copy_buffer_to_image(CopyBufferToImageInfo::buffer_image(staging, image.clone()))?;
    builder
        .build()?
        .execute(gpu.queue.clone())?
        .then_signal_fence_and_flush()?
        .wait(None)?;

    let view = ImageView::new_default(image)?;
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Option<MaterialStore> {
        let gpu = GpuContext::for_tests()?;
        let layout = material_set_layout(&gpu.device).expect("a layout");
        let layout = DescriptorSetLayout::new(gpu.device.clone(), layout).expect("a layout");
        Some(MaterialStore::new(gpu, layout).expect("a store"))
    }

    fn rough(store: &MaterialStore, roughness_factor: f32) -> Option<Material> {
        Some(Material {
            roughness_factor,
            ..store.fallback().clone()
        })
    }

    #[test]
    fn a_material_keeps_its_index_when_its_file_changes() {
        let Some(mut store) = store() else { return };
        assert_eq!(store.index("a"), None);
        store.insert("a", rough(&store, 0.1), vec!["a.material".into()]);
        let of_b = vec!["b.matinst".into(), "a.material".into()];
        store.insert("b", rough(&store, 0.2), of_b);
        assert_eq!(store.index("a"), None, "in no table yet");
        store.update().expect("a table");
        let first = store.table().clone();
        assert_eq!((store.index("a"), store.index("b")), (Some(1), Some(2)));

        assert!(!store.file_changed("c.png"));
        assert!(store.is_current("a") && store.is_current("b"));
        assert!(store.file_changed("b.matinst"));
        assert!(store.is_current("a") && !store.is_current("b"));
        assert!(store.file_changed("a.material"));
        assert!(!store.is_current("a"));

        // `a` was saved half finished: it stays as it was, until it changes.
        store.insert("a", None, vec!["x/../broken.png".into()]);
        store.insert("b", rough(&store, 0.3), vec!["b.matinst".into()]);
        store.update().expect("a table");
        assert!(store.is_current("a") && store.is_current("b"));
        assert_eq!((store.index("a"), store.index("b")), (Some(1), Some(2)));
        let factors: Vec<f32> = store.materials.iter().map(|m| m.roughness_factor).collect();
        assert_eq!(factors, [0.5, 0.1, 0.3]);
        assert!(!Arc::ptr_eq(&first, store.table()));

        let table = store.table().clone();
        store.update().expect("nothing to do");
        assert!(Arc::ptr_eq(&table, store.table()));

        // Both what `a` is made of and what the failed attempt read count.
        for file in ["a.material", "broken.png"] {
            store.insert("a", None, Vec::new());
            assert!(store.file_changed(file) && !store.is_current("a"));
        }
    }

    #[test]
    fn materials_share_the_slot_of_a_shared_texture() {
        let Some(mut store) = store() else { return };
        assert_eq!(store.table()._textures.len(), 4);
        store.insert("a", rough(&store, 0.1), Vec::new());
        store.update().expect("a table");
        assert_eq!(store.table()._textures.len(), 4);
    }

    #[test]
    fn a_material_whose_textures_do_not_fit_does_without() {
        let Some(mut store) = store() else { return };
        store.insert("a", rough(&store, 0.1), Vec::new());
        store.update().expect("a table");
        let image = store.fallback().albedo.image().clone();
        for i in 0..MAX_TEXTURES {
            let albedo = ImageView::new_default(image.clone()).expect("a view");
            // In two places, and still one texture.
            let material = Material {
                normal: albedo.clone(),
                albedo,
                ..store.fallback().clone()
            };
            store.insert(&i.to_string(), Some(material), Vec::new());
        }
        // The fallback has four of the slots.
        let without = store.update().expect("a table");
        assert_eq!(without, ["4092", "4093", "4094", "4095"]);
        assert_eq!(store.table()._textures.len(), MAX_TEXTURES as usize);
        assert_eq!(store.index("4095"), Some(MAX_TEXTURES + 1));

        // The others still change.
        let before = store.table().clone();
        store.insert("a", rough(&store, 0.2), Vec::new());
        assert_eq!(store.update().expect("a table").len(), 4);
        assert!(!Arc::ptr_eq(&before, store.table()));
    }

    #[test]
    fn a_table_that_could_not_be_made_is_tried_again() {
        let Some(mut store) = store() else { return };
        let table = store.table().clone();
        store.insert("a", rough(&store, 0.1), Vec::new());
        // A layout without the parameters, so no set can be made.
        let device = store.builder.gpu.device.clone();
        let mut other = material_set_layout(&device).expect("a layout");
        other.bindings.remove(&PARAMS);
        let other = DescriptorSetLayout::new(device, other).expect("a layout");
        let layout = std::mem::replace(&mut store.builder.layout, other);
        store.update().expect_err("no table");
        assert!(Arc::ptr_eq(&table, store.table()));
        assert_eq!(store.index("a"), None);

        store.builder.layout = layout;
        store.update().expect("a table");
        assert_eq!(store.index("a"), Some(1));
    }

    #[test]
    fn a_path_names_one_material_however_it_is_spelled() {
        let Some(mut store) = store() else { return };
        store.insert("walls\\brick.material", rough(&store, 0.1), Vec::new());
        store.insert("./walls/brick.material", rough(&store, 0.2), Vec::new());
        store.update().expect("a table");
        assert_eq!(store.materials.len(), 2, "one material");
        assert_eq!(store.index("walls/brick.material"), Some(1));
        for _ in 0..2 {
            assert!(store.is_current("walls\\brick.material"));
            assert_eq!(store.index("walls\\brick.material"), Some(1));
            store.remember("walls\\brick.material");
        }
        store.remember("walls/brick.material");
        assert_eq!(store.keys.len(), 1, "a key needs no other");
        assert_eq!(store.materials[1].roughness_factor, 0.2);
    }
}
