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
use vulkano::image::sampler::{Sampler, SamplerCreateInfo};
use vulkano::image::view::ImageView;
use vulkano::memory::allocator::{AllocationCreateInfo, MemoryTypeFilter};
use vulkano::shader::ShaderStages;

/// Default 1×1 fallback colors (RGBA8).
const DEFAULT_ALBEDO_RGBA: [u8; 4] = [255, 255, 255, 255];
/// The color of what cannot be read: magenta, so that nobody overlooks it. For a white
/// albedo.
pub const MISSING_COLOR: [f32; 4] = [1.0, 0.0, 1.0, 1.0];
/// Tangent-space "flat" normal (pointing straight out).
const DEFAULT_NORMAL_RGBA: [u8; 4] = [128, 128, 255, 255];
/// Roughness in green and metal in blue, as glTF has them: the factors alone say how much.
const DEFAULT_METALLIC_ROUGHNESS_RGBA: [u8; 4] = [0, 255, 255, 255];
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
            metallic_factor: 0.0,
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
        materials: &[&Material],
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
                own = views(materials[0]);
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
            _textures: textures,
        };
        Ok((Arc::new(table), without))
    }
}

struct Loaded {
    material: Material,
    /// The [`content_key`]s of what it was read from.
    files: Vec<String>,
    outdated: bool,
    /// The materials keep the order in which they came.
    place: u64,
    /// The last time that something named it.
    wanted: u64,
    /// Something stands in for one of its textures, or for all of it.
    is_broken: bool,
}

/// A table with the index of each material in it, by the [`content_key`] of its path.
struct Published {
    table: Arc<MaterialTable>,
    indices: HashMap<String, u32>,
    /// Those that lack a texture.
    broken: HashSet<u32>,
}

/// What a [`MaterialStore`] has of a material that something [wants](MaterialStore::want).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialState {
    /// It is there, as its files say.
    Current,
    /// It has to be [inserted](MaterialStore::insert): it is not there, or one of its
    /// files has changed since.
    NeedsInsert,
}

/// The materials by the path that entities name them by.
///
/// It keeps those that something [wants](Self::want), and with them their textures. An
/// index is only good for the [`Self::table`] of the same moment.
pub struct MaterialStore {
    builder: TableBuilder,
    /// By the [`content_key`] of the path, so that a material has one identity
    /// however a scene spells its path.
    by_path: HashMap<String, Loaded>,
    /// The key of each spelling that is not the key itself.
    keys: HashMap<String, String>,
    fallback: Material,
    published: Published,
    changed: bool,
    /// Some materials in the table have no textures, because not all fit.
    crowded: bool,
    /// How often [`Self::update`] was called.
    now: u64,
    places: u64,
}

impl MaterialStore {
    /// How many frames a material stays that nothing names any more: what a player casts
    /// again and again is not to be read each time.
    pub const KEPT_FOR: u64 = 600;

    /// `layout` is that of [`MATERIAL_SET`] in the geometry pass.
    pub fn new(
        gpu: Arc<GpuContext>,
        layout: Arc<DescriptorSetLayout>,
    ) -> Result<Self, Box<dyn Error>> {
        let fallback = Material::fallback(&gpu)?;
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
                    // Every device that has the feature has 16.
                    anisotropy: Some(8.0),
                    ..SamplerCreateInfo::simple_repeat_linear()
                },
            )?,
            layout,
            gpu,
        };
        Ok(Self {
            published: Published {
                table: builder.build(&[&fallback])?.0,
                indices: HashMap::new(),
                broken: HashSet::new(),
            },
            builder,
            by_path: HashMap::new(),
            keys: HashMap::new(),
            fallback,
            changed: false,
            crowded: false,
            now: 0,
            places: 0,
        })
    }

    /// What a mesh without a material is drawn with.
    pub fn fallback(&self) -> &Material {
        &self.fallback
    }

    /// The same textures and factors for an editor preview as for the scene.
    #[cfg(feature = "editor")]
    pub fn preview(&self, path: &str) -> &Material {
        self.by_path
            .get(&content_key(path))
            .map_or(&self.fallback, |m| &m.material)
    }

    /// Something names the material of `path`, so it stays.
    pub fn want(&mut self, path: &str) -> MaterialState {
        let now = self.now;
        let want = |loaded: &mut Loaded| {
            loaded.wanted = now;
            match loaded.outdated {
                true => MaterialState::NeedsInsert,
                false => MaterialState::Current,
            }
        };
        if let Some(loaded) = self.by_path.get_mut(path) {
            return want(loaded);
        }
        // Every instance asks in every frame, and working out the key allocates.
        if !self.keys.contains_key(path) {
            self.keys.insert(path.to_owned(), content_key(path));
        }
        let loaded = self.by_path.get_mut(&self.keys[path]);
        loaded.map_or(MaterialState::NeedsInsert, want)
    }

    /// Adds the material of `path`, read from `files`, or puts it in the place
    /// of the one that was loaded before. `None`, for one that cannot be read,
    /// keeps that one, or stands for one in [`MISSING_COLOR`]. Either way it is
    /// current until one of `files` changes.
    pub fn insert(&mut self, path: &str, material: Option<Material>, files: Vec<String>) {
        let path = content_key(path);
        let mut files: Vec<_> = files.iter().map(|file| content_key(file)).collect();
        let known = self.by_path.remove(&path);
        let place = known.as_ref().map_or(self.places, |known| known.place);
        self.places = self.places.max(place + 1);
        let is_broken = match (&material, &known) {
            (Some(_), _) => false,
            (None, Some(known)) => known.is_broken,
            (None, None) => true,
        };
        let material = match (material, known) {
            (Some(material), _) => material,
            (None, Some(known)) => {
                // It is still made of those it was read from before.
                files.extend(known.files);
                files.sort();
                files.dedup();
                known.material
            }
            (None, None) => Material {
                base_color_factor: MISSING_COLOR,
                ..self.fallback.clone()
            },
        };
        self.changed = true;
        self.by_path.insert(
            path,
            Loaded {
                material,
                files,
                outdated: false,
                place,
                wanted: self.now,
                is_broken,
            },
        );
    }

    /// The material of `path`, as it was [inserted](Self::insert), has another texture in the
    /// place of one that could not be read.
    pub fn lacks_texture(&mut self, path: &str) {
        if let Some(loaded) = self.by_path.get_mut(&content_key(path)) {
            loaded.is_broken = true;
            self.changed = true;
        }
    }

    /// Whether an instance with this [`Self::index`] is drawn with all that its material has.
    /// 0 is no material of its own.
    pub fn is_whole(&self, index: u32) -> bool {
        index != 0 && !self.published.broken.contains(&index)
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

    /// The index for an instance that is drawn with [`Self::table`]. `None` if nobody
    /// loaded `path`, or if no table could be made with it.
    pub fn index(&self, path: &str) -> Option<u32> {
        let indices = &self.published.indices;
        let index = indices.get(path).or_else(|| match self.keys.get(path) {
            Some(key) => indices.get(key),
            None => indices.get(&content_key(path)),
        });
        index.copied()
    }

    /// Once in every frame, after everything has said what it [wants](Self::want). Lets go
    /// of what nothing wanted for [`Self::KEPT_FOR`] of them, or at all if not everything
    /// fits, and makes a new table if the materials are others now. Gives the paths of the materials that have the fallback's
    /// textures in it, because their own do not fit, in order. If no table can be made,
    /// the old one stays in use until the next call tries again, and that is the error.
    pub fn update(&mut self) -> Result<Vec<String>, Box<dyn Error>> {
        let frame = self.now;
        self.now += 1;
        loop {
            let kept = if self.crowded { 0 } else { Self::KEPT_FOR - 1 };
            let before = self.by_path.len();
            self.by_path
                .retain(|_, loaded| loaded.wanted + kept >= frame);
            if self.by_path.len() != before {
                self.keys.retain(|_, key| self.by_path.contains_key(key));
                self.changed = true;
            }
            if !self.changed {
                return Ok(Vec::new());
            }
            let mut loaded: Vec<_> = self.by_path.iter().collect();
            loaded.sort_unstable_by_key(|(_, loaded)| loaded.place);
            let mut materials = vec![&self.fallback];
            materials.extend(loaded.iter().map(|(_, loaded)| &loaded.material));
            let (table, without) = self.builder.build(&materials)?;
            let was_crowded = std::mem::replace(&mut self.crowded, !without.is_empty());
            if self.crowded && !was_crowded {
                // Without those that nothing names there may be room.
                continue;
            }
            let broken = (1..)
                .zip(&loaded)
                .filter(|(_, (_, loaded))| loaded.is_broken);
            let mut broken: HashSet<u32> = broken.map(|(index, _)| index).collect();
            broken.extend(&without);
            let paths = loaded.into_iter().map(|(path, _)| path.clone());
            let indices: HashMap<_, _> = paths.zip(1..).collect();
            let names = indices.iter().filter(|(_, index)| without.contains(*index));
            let mut names: Vec<_> = names.map(|(path, _)| path.clone()).collect();
            names.sort_unstable();
            self.changed = false;
            self.published = Published {
                table,
                indices,
                broken,
            };
            return Ok(names);
        }
    }

    /// The most textures all materials together may have in a table.
    pub const MAX_TEXTURES: u32 = MAX_TEXTURES;

    /// For the packet whose instances have indices from this store.
    pub fn table(&self) -> &Arc<MaterialTable> {
        &self.published.table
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

    /// Something wants it, and it is as its files say.
    fn has(store: &mut MaterialStore, path: &str) -> bool {
        store.want(path) == MaterialState::Current
    }

    fn rough(store: &MaterialStore, roughness_factor: f32) -> Option<Material> {
        Some(Material {
            roughness_factor,
            ..store.fallback().clone()
        })
    }

    #[test]
    fn a_material_is_whole_once_all_of_it_is_in_the_table_that_is_drawn_with() {
        let Some(mut store) = store() else { return };
        let is_whole =
            |store: &MaterialStore, path: &str| store.is_whole(store.index(path).unwrap_or(0));
        store.insert("a", rough(&store, 0.1), vec!["a.material".into()]);
        assert!(!is_whole(&store, "a"), "in no table yet");
        store.insert("never_read", None, Vec::new());
        store.update().expect("a table");
        assert!(is_whole(&store, "a") && !is_whole(&store, "never_read"));
        store.lacks_texture("a");
        store.update().expect("a table");
        assert!(!is_whole(&store, "a"));
        // Half saved: it stays as it was, without that texture.
        store.insert("a", None, Vec::new());
        store.update().expect("a table");
        assert!(!is_whole(&store, "a"));
        store.insert("a", rough(&store, 0.1), Vec::new());
        assert!(!is_whole(&store, "a"), "the last table is still drawn with");
        store.update().expect("a table");
        assert!(is_whole(&store, "a"));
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
        assert!(has(&mut store, "a") && has(&mut store, "b"));
        assert!(store.file_changed("b.matinst"));
        assert!(has(&mut store, "a") && !has(&mut store, "b"));
        assert!(store.file_changed("a.material"));
        assert!(!has(&mut store, "a"));

        // One that never was right is magenta, and not taken for one that is white.
        store.insert("c", None, vec!["c.material".into()]);
        assert_eq!(store.by_path["c"].material.base_color_factor, MISSING_COLOR);

        // `a` was saved half finished: it stays as it was, until it changes.
        store.insert("a", None, vec!["x/../broken.png".into()]);
        store.insert("b", rough(&store, 0.3), vec!["b.matinst".into()]);
        store.update().expect("a table");
        assert!(has(&mut store, "a") && has(&mut store, "b"));
        assert_eq!((store.index("a"), store.index("b")), (Some(1), Some(2)));
        let factor = |name| store.by_path[name].material.roughness_factor;
        assert_eq!([factor("a"), factor("b")], [0.1, 0.3]);
        assert!(!Arc::ptr_eq(&first, store.table()));

        let table = store.table().clone();
        store.update().expect("nothing to do");
        assert!(Arc::ptr_eq(&table, store.table()));

        // Both what `a` is made of and what the failed attempt read count.
        for file in ["a.material", "broken.png"] {
            store.insert("a", None, Vec::new());
            assert!(store.file_changed(file) && !has(&mut store, "a"));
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
        let want_all = |store: &mut MaterialStore| {
            let names: Vec<_> = store.by_path.keys().cloned().collect();
            assert!(names.iter().all(|name| has(store, name)));
        };
        want_all(&mut store);
        // The fallback has four of the slots.
        let without = store.update().expect("a table");
        assert_eq!(without, ["4092", "4093", "4094", "4095"]);
        assert_eq!(store.table()._textures.len(), MAX_TEXTURES as usize);
        assert_eq!(store.index("4095"), Some(MAX_TEXTURES + 1));

        // The others still change.
        let before = store.table().clone();
        store.insert("a", rough(&store, 0.2), Vec::new());
        want_all(&mut store);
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
        assert_eq!(store.by_path.len(), 1);
        assert_eq!(store.index("walls/brick.material"), Some(1));
        for _ in 0..2 {
            assert_eq!(store.index("walls\\brick.material"), Some(1));
            assert!(has(&mut store, "walls\\brick.material"));
        }
        assert!(has(&mut store, "walls/brick.material"));
        assert_eq!(store.keys.len(), 1, "what is a key needs no other");
        let brick = &store.by_path["walls/brick.material"];
        assert_eq!(brick.material.roughness_factor, 0.2);
    }

    fn pass(store: &mut MaterialStore, frames: u64, names: &[&str]) {
        for _ in 0..frames {
            for name in names {
                assert!(has(store, name), "{name} is gone");
            }
            store.update().expect("a table");
        }
    }

    /// The textures leave with the last table, which a frame on the GPU keeps.
    #[test]
    fn what_nothing_names_any_more_leaves_and_its_index_with_it() {
        use crate::engine::assets::texture::Holds;
        let Some(mut store) = store() else { return };
        let gpu = store.builder.gpu.clone();
        let add = |store: &mut MaterialStore, name: &str| {
            let picture = image::RgbaImage::new(256, 256);
            let albedo = gpu.textures.add_picture(&picture, Holds::Color);
            let albedo = albedo.expect("a texture");
            let texture = Arc::downgrade(&albedo);
            let fallback = store.fallback().clone();
            let material = Material { albedo, ..fallback };
            store.insert(name, Some(material), Vec::new());
            texture
        };
        let kept = MaterialStore::KEPT_FOR;
        let always = add(&mut store, "always");
        let old = add(&mut store, ".\\old");
        pass(&mut store, kept + 1, &["always", ".\\old"]);
        assert_eq!(
            (store.index("always"), store.index("old")),
            (Some(1), Some(2))
        );

        // Named again just in time, it is still the same one.
        pass(&mut store, kept - 1, &["always"]);
        pass(&mut store, 1, &["always", "old"]);
        pass(&mut store, kept - 1, &["always"]);
        let frame = store.table().clone();
        assert!(old.upgrade().is_some());
        pass(&mut store, 1, &["always"]);
        assert_eq!(
            (store.index("always"), store.index(".\\old")),
            (Some(1), None)
        );
        assert!(store.keys.is_empty() && !has(&mut store, "old"));
        gpu.upload().expect("copied");
        assert!(old.upgrade().is_some(), "a frame may still draw it");
        drop(frame);
        assert!(old.upgrade().is_none());

        // What comes after it moves up.
        let new = add(&mut store, "new");
        pass(&mut store, 1, &["always"]);
        assert_eq!(store.index("new"), Some(2));
        assert!(always.upgrade().is_some() && new.upgrade().is_some());
    }

    #[test]
    fn a_material_that_leaves_shows_no_other_while_there_is_no_new_table() {
        let Some(mut store) = store() else { return };
        for name in ["a", "b"] {
            store.insert(name, rough(&store, 0.1), Vec::new());
        }
        pass(&mut store, MaterialStore::KEPT_FOR, &["b"]);
        let table = store.table().clone();
        let device = store.builder.gpu.device.clone();
        let mut other = material_set_layout(&device).expect("a layout");
        other.bindings.remove(&PARAMS);
        let other = DescriptorSetLayout::new(device, other).expect("a layout");
        let layout = std::mem::replace(&mut store.builder.layout, other);
        assert!(has(&mut store, "b"));
        store.update().expect_err("no table");
        assert!(Arc::ptr_eq(&table, store.table()));
        assert_eq!((store.index("a"), store.index("b")), (Some(1), Some(2)));

        store.builder.layout = layout;
        store.update().expect("a table");
        assert_eq!((store.index("a"), store.index("b")), (None, Some(1)));
    }

    #[test]
    fn what_nothing_names_makes_room() {
        let Some(mut store) = store() else { return };
        let image = store.fallback().albedo.image().clone();
        let half = MAX_TEXTURES as usize / 2;
        let names = |scene| (0..half).map(move |i| format!("{scene}{i}"));
        let frame = |store: &mut MaterialStore, scene| {
            for name in names(scene) {
                if !has(store, &name) {
                    let albedo = ImageView::new_default(image.clone()).expect("a view");
                    let fallback = store.fallback().clone();
                    let material = Material { albedo, ..fallback };
                    store.insert(&name, Some(material), Vec::new());
                }
            }
            store.update().expect("a table")
        };
        // Each has room next to the four of the fallback, and both together have not.
        for scene in ["a", "b", "a"] {
            assert!(frame(&mut store, scene).is_empty(), "{scene}");
            assert!(names(scene).all(|name| store.index(&name).is_some()));
            assert!(!store.crowded);
        }

        // One too many for a while.
        for i in 0..half {
            let albedo = ImageView::new_default(image.clone()).expect("a view");
            let fallback = store.fallback().clone();
            let material = Material { albedo, ..fallback };
            store.insert(&format!("more{i}"), Some(material), Vec::new());
        }
        assert_eq!(frame(&mut store, "a").len(), 4);
        assert!(store.crowded);
        assert!(frame(&mut store, "a").is_empty() && !store.crowded);
    }

    #[test]
    fn a_hundred_changes_between_two_scenes_leave_the_memory_as_after_the_first() {
        use crate::engine::assets::texture::Holds;
        let Some(mut store) = store() else { return };
        let gpu = store.builder.gpu.clone();
        let mut memory = Vec::new();
        for change in 0..=100 {
            let scene = ["here", "there"][change % 2];
            for name in 0..3 {
                let name = format!("{scene}/{name}");
                assert!(!has(&mut store, &name), "{name} never left");
                let picture = image::RgbaImage::new(128, 128);
                let albedo = gpu.textures.add_picture(&picture, Holds::Color);
                let material = Material {
                    albedo: albedo.expect("a texture"),
                    ..store.fallback().clone()
                };
                store.insert(&name, Some(material), Vec::new());
            }
            for _ in 0..=MaterialStore::KEPT_FOR {
                for name in 0..3 {
                    assert!(has(&mut store, &format!("{scene}/{name}")));
                }
                store.update().expect("a table");
            }
            gpu.upload().expect("copied");
            // SAFETY: no other thread has this device.
            unsafe { gpu.device.wait_idle() }.expect("it is done");
            gpu.upload()
                .expect("nothing waits, and what was copied is let go");
            assert_eq!(store.table()._textures.len(), 4 + 3);
            memory.push(gpu.memory_allocator.live_bytes());
        }
        assert!(memory.iter().all(|used| *used == memory[0]), "{memory:?}");
    }
}
