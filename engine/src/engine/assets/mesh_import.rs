//! The `.mesh` and `.anim` formats: a model and animation clips in the engine's own
//! binary form, which loads much faster than a source file.
//!
//! An import makes them of a source (`super::import`). A tool can write one
//! without a source, and that is an asset too.

use super::asset_source::AssetFiles;
#[cfg(feature = "asset-disk")]
use super::asset_source::{beside, stem};
use super::mesh_levels::MeshLevels;
#[cfg(feature = "asset-disk")]
use super::model_loader::MaterialPictures;
use super::model_loader::{
    AnimEventMarker, AnimationChannel, BoneData, ImportedMaterial, LoadedMesh, Model,
    RawAnimationClip, VertexBoneData,
};
use super::texture::Holds;
use crate::engine::math::axes::FROM_Y_UP;
#[cfg(feature = "asset-disk")]
use crate::engine::math::axes::FROM_Z_UP_READ_AS_Y_UP;
use crate::engine::rendering::rendering_3d::Vertex3D;
use crate::engine::utils::atomic_file::atomic_write;
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;

// ──────────────────────────────────────────────────────────────
// Constants
// ──────────────────────────────────────────────────────────────

const MESH_MAGIC: &[u8; 4] = b"RMSH";
/// v3 holds the game's axes (X forward, Y right, Z up). Older files are Y-up
/// and are converted when they are read. v4 has the coarser levels of meshes that do not bend.
const MESH_VERSION: u32 = 4;

/// Size of the file header in bytes.
const HEADER_SIZE: usize = 24;
/// Size of one mesh descriptor in bytes.
const MESH_DESC_SIZE: usize = 68;

/// Flag bit: model contains skeleton (bones + optional per-mesh skinning).
const FLAG_HAS_BONES: u32 = 1;

const ANIM_MAGIC: &[u8; 4] = b"RANM";
/// v2 appends the anim event marker list per clip (Task 41); v1 files load
/// with no markers. v3 holds the game's axes, as `.mesh` v3 does.
const ANIM_VERSION: u32 = 3;

// ──────────────────────────────────────────────────────────────
// Import settings
// ──────────────────────────────────────────────────────────────

/// Axis convention for model coordinate system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpAxis {
    YUp,
    ZUp,
}

/// Settings that control what an import makes of a source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshImportSettings {
    /// Uniform scale multiplier applied to all vertex positions and bounds.
    pub scale: f32,
    /// Generate tangent vectors (required for normal mapping).
    pub generate_tangents: bool,
    /// Embed material data (textures + factors) in the `.mesh` binary.
    pub import_materials: bool,
    /// Flip V coordinate (1-v). Some formats need this.
    pub flip_uvs: bool,
    /// Source coordinate system up axis.
    pub up_axis: UpAxis,
    /// Import the animation clips, each as an asset.
    pub import_animations: bool,
    /// Import **only** the clips: no mesh and no materials. For a source of clips
    /// (Mixamo animations exported "With Skin" so the skeleton is in the file)
    /// whose mesh the project already has. Implies `import_animations`.
    #[serde(default)]
    pub animation_only: bool,
}

impl Default for MeshImportSettings {
    fn default() -> Self {
        Self {
            scale: 1.0,
            generate_tangents: true,
            import_materials: true,
            flip_uvs: false,
            up_axis: UpAxis::YUp,
            import_animations: true,
            animation_only: false,
        }
    }
}

/// A material slot in a mesh — maps a submesh to a `.material` asset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialSlot {
    /// Display name for this slot (e.g. "Skin", "Eyes").
    pub name: String,
    /// The path of the `.material` below the content folder (empty = unassigned).
    #[serde(default)]
    pub material_path: String,
}

/// Standalone material definition, serialized to `.material`.
///
/// Texture fields are relative paths (sibling files next to the `.material`).
/// Empty string means no texture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialDefinition {
    pub name: String,
    pub base_color_factor: [f32; 4],
    pub metallic_factor: f32,
    pub roughness_factor: f32,
    #[serde(default)]
    pub emissive_factor: [f32; 3],
    pub albedo_texture: String,
    pub normal_texture: String,
    pub metallic_roughness_texture: String,
    pub ao_texture: String,
}

impl content_format::Content for MaterialDefinition {
    const KIND: &'static str = "material";
}

impl MaterialDefinition {
    /// The `.material` file at this path below the content folder.
    pub fn read(files: &AssetFiles, relative: &str) -> Result<Self, Box<dyn std::error::Error>> {
        Ok(files.read_content(relative)?)
    }

    /// Its textures, by their paths from where `material`, the path of this one, lies.
    pub fn textures(&self, material: &str) -> MaterialTextures {
        let folder = Path::new(material).parent().unwrap_or(Path::new(""));
        let slot = |name: &str, holds| {
            let file = || folder.join(name).to_string_lossy().replace('\\', "/");
            (!name.is_empty()).then(|| (file(), holds))
        };
        MaterialTextures {
            albedo: slot(&self.albedo_texture, Holds::Color),
            normal: slot(&self.normal_texture, Holds::Normal),
            metallic_roughness: slot(&self.metallic_roughness_texture, Holds::Data),
            ao: slot(&self.ao_texture, Holds::Data),
        }
    }
}

/// The textures of a material that has them, each with what the shader takes it for.
pub struct MaterialTextures {
    pub albedo: Option<(String, Holds)>,
    pub normal: Option<(String, Holds)>,
    pub metallic_roughness: Option<(String, Holds)>,
    pub ao: Option<(String, Holds)>,
}

impl MaterialTextures {
    pub fn all(self) -> impl Iterator<Item = (String, Holds)> {
        let Self {
            albedo,
            normal,
            metallic_roughness,
            ao,
        } = self;
        [albedo, normal, metallic_roughness, ao]
            .into_iter()
            .flatten()
    }
}

// ──────────────────────────────────────────────────────────────
// What an import does to a model
// ──────────────────────────────────────────────────────────────

/// Apply import settings to a loaded Model in-place.
#[cfg(feature = "asset-disk")]
pub(super) fn apply_import_settings(model: &mut Model, settings: &MeshImportSettings) {
    if !settings.import_materials {
        model.materials.clear();
        for mesh in &mut model.meshes {
            mesh.material_index = None;
        }
    }
    let need_scale = (settings.scale - 1.0).abs() > f32::EPSILON;

    if settings.up_axis == UpAxis::ZUp {
        model.change_basis(FROM_Z_UP_READ_AS_Y_UP);
    }

    for mesh in &mut model.meshes {
        for v in &mut mesh.vertices {
            // Scale
            if need_scale {
                v.position[0] *= settings.scale;
                v.position[1] *= settings.scale;
                v.position[2] *= settings.scale;
            }

            // Flip UVs
            if settings.flip_uvs {
                v.uv[1] = 1.0 - v.uv[1];
            }
        }

        // Recompute bounds after transform
        if need_scale {
            let (center, radius) = super::model_loader::compute_bounding_sphere(&mesh.vertices);
            mesh.center = center;
            mesh.radius = radius;

            // Recompute AABB
            let mut aabb_min = Vec3::splat(f32::MAX);
            let mut aabb_max = Vec3::splat(f32::MIN);
            for v in &mesh.vertices {
                let p = Vec3::from(v.position);
                aabb_min = aabb_min.min(p);
                aabb_max = aabb_max.max(p);
            }
            if !mesh.vertices.is_empty() {
                mesh.aabb_min = aabb_min;
                mesh.aabb_max = aabb_max;
            }
        }
    }

    if need_scale {
        let transform = Mat4::from_scale(Vec3::splat(settings.scale));
        let inv_transform = transform.inverse();
        for bone in &mut model.bones {
            // Similarity transform: ibm' = transform * ibm * inv_transform
            // This ensures palette' * pos' = S * palette * pos (correctly scaled skinning).
            // A simple right-multiply (ibm *= inv_transform) breaks because uniform scale
            // doesn't commute with the translation component of affine transforms.
            bone.inverse_bind_matrix = transform * bone.inverse_bind_matrix * inv_transform;
        }
        for clip in &mut model.animations {
            for ch in &mut clip.channels {
                for (_, pos) in &mut ch.position_keys {
                    *pos *= settings.scale;
                }
            }
        }
    }
}

// ──────────────────────────────────────────────────────────────
// .mesh binary writer
// ──────────────────────────────────────────────────────────────

/// Serialize a `Model` to `.mesh` bytes without touching disk.
pub fn mesh_binary_bytes(model: &Model) -> Vec<u8> {
    let mut buf: Vec<u8> = Vec::new();

    let mesh_count = model.meshes.len() as u32;
    let mat_count = model.materials.len() as u32;
    let bone_count = model.bones.len() as u32;
    let has_bones = !model.bones.is_empty();
    let flags: u32 = if has_bones { FLAG_HAS_BONES } else { 0 };

    // ── Header (24 bytes) ──
    buf.extend_from_slice(MESH_MAGIC);
    buf.extend_from_slice(&MESH_VERSION.to_le_bytes());
    buf.extend_from_slice(&flags.to_le_bytes());
    buf.extend_from_slice(&mesh_count.to_le_bytes());
    buf.extend_from_slice(&mat_count.to_le_bytes());
    buf.extend_from_slice(&bone_count.to_le_bytes());

    // ── Mesh descriptors (filled with placeholder offsets, patched later) ──
    let desc_start = buf.len();
    buf.resize(desc_start + MESH_DESC_SIZE * model.meshes.len(), 0);

    // ── Material section ──
    for mat in &model.materials {
        write_material(&mut buf, mat);
    }

    // ── Bone section (v2) ──
    if has_bones {
        for bone in &model.bones {
            let name_bytes = bone.name.as_bytes();
            buf.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
            buf.extend_from_slice(name_bytes);
            let parent: i32 = bone.parent_index.map(|i| i as i32).unwrap_or(-1);
            buf.extend_from_slice(&parent.to_le_bytes());
            // Inverse bind matrix: 16 f32s, column-major
            for &f in &bone.inverse_bind_matrix.to_cols_array() {
                buf.extend_from_slice(&f.to_le_bytes());
            }
        }
    }

    // ── Bulk data + patch descriptors ──
    let levels = model.levels();
    for (i, (mesh, levels)) in model.meshes.iter().zip(levels).enumerate() {
        let vertex_offset = buf.len() as u64;
        // Write vertex data (Vertex3D is repr(C), 48 bytes each)
        for v in &mesh.vertices {
            buf.extend_from_slice(&v.position[0].to_le_bytes());
            buf.extend_from_slice(&v.position[1].to_le_bytes());
            buf.extend_from_slice(&v.position[2].to_le_bytes());
            buf.extend_from_slice(&v.normal[0].to_le_bytes());
            buf.extend_from_slice(&v.normal[1].to_le_bytes());
            buf.extend_from_slice(&v.normal[2].to_le_bytes());
            buf.extend_from_slice(&v.uv[0].to_le_bytes());
            buf.extend_from_slice(&v.uv[1].to_le_bytes());
            buf.extend_from_slice(&v.tangent[0].to_le_bytes());
            buf.extend_from_slice(&v.tangent[1].to_le_bytes());
            buf.extend_from_slice(&v.tangent[2].to_le_bytes());
            buf.extend_from_slice(&v.tangent[3].to_le_bytes());
        }

        let index_offset = buf.len() as u64;
        for idx in &mesh.indices {
            buf.extend_from_slice(&idx.to_le_bytes());
        }

        // Write per-mesh skinning data (v2)
        if has_bones {
            if let Some(ref skinning) = mesh.skinning {
                buf.push(1u8); // has_skinning flag
                for vb in skinning {
                    for &j in &vb.joints {
                        buf.extend_from_slice(&j.to_le_bytes());
                    }
                    for &w in &vb.weights {
                        buf.extend_from_slice(&w.to_le_bytes());
                    }
                }
            } else {
                buf.push(0u8); // no skinning
            }
        }

        // The coarser levels (v4), or a 0 if there are none.
        buf.push(levels.is_some().into());
        if let Some(levels) = levels {
            for (level, error) in levels.coarse.iter().zip(&levels.errors[1..]) {
                buf.extend_from_slice(&error.to_le_bytes());
                buf.extend_from_slice(&(level.len() as u32).to_le_bytes());
                for index in level {
                    buf.extend_from_slice(&index.to_le_bytes());
                }
            }
        }

        // Patch descriptor
        let desc_offset = desc_start + i * MESH_DESC_SIZE;
        let mat_idx: i32 = mesh.material_index.map(|i| i as i32).unwrap_or(-1);

        let mut desc = Vec::with_capacity(MESH_DESC_SIZE);
        desc.extend_from_slice(&(mesh.vertices.len() as u32).to_le_bytes());
        desc.extend_from_slice(&(mesh.indices.len() as u32).to_le_bytes());
        desc.extend_from_slice(&vertex_offset.to_le_bytes());
        desc.extend_from_slice(&index_offset.to_le_bytes());
        desc.extend_from_slice(&mat_idx.to_le_bytes());
        desc.extend_from_slice(&mesh.center.x.to_le_bytes());
        desc.extend_from_slice(&mesh.center.y.to_le_bytes());
        desc.extend_from_slice(&mesh.center.z.to_le_bytes());
        desc.extend_from_slice(&mesh.radius.to_le_bytes());
        desc.extend_from_slice(&mesh.aabb_min.x.to_le_bytes());
        desc.extend_from_slice(&mesh.aabb_min.y.to_le_bytes());
        desc.extend_from_slice(&mesh.aabb_min.z.to_le_bytes());
        desc.extend_from_slice(&mesh.aabb_max.x.to_le_bytes());
        desc.extend_from_slice(&mesh.aabb_max.y.to_le_bytes());
        desc.extend_from_slice(&mesh.aabb_max.z.to_le_bytes());

        buf[desc_offset..desc_offset + MESH_DESC_SIZE].copy_from_slice(&desc);
    }

    buf
}

fn write_material(buf: &mut Vec<u8>, mat: &ImportedMaterial) {
    let name_bytes = mat.name.as_bytes();
    buf.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
    buf.extend_from_slice(name_bytes);

    for f in &mat.base_color_factor {
        buf.extend_from_slice(&f.to_le_bytes());
    }
    buf.extend_from_slice(&mat.metallic_factor.to_le_bytes());
    buf.extend_from_slice(&mat.roughness_factor.to_le_bytes());

    // Whether it has each of four pictures. No file has any now.
    buf.extend_from_slice(&[0; 4]);
}

// ──────────────────────────────────────────────────────────────
// .mesh binary reader (and of the older versions)
// ──────────────────────────────────────────────────────────────

/// Load a `Model` from in-memory `.mesh` binary data.
pub fn load_mesh_binary_from_bytes(
    data: &[u8],
    name: &str,
) -> Result<Model, Box<dyn std::error::Error>> {
    if data.len() < HEADER_SIZE {
        return Err("Mesh file too small for header".into());
    }

    // ── Header ──
    if &data[0..4] != MESH_MAGIC {
        return Err("Invalid mesh file magic (expected RMSH)".into());
    }

    let version = u32::from_le_bytes(data[4..8].try_into().unwrap());
    if version > MESH_VERSION {
        return Err(format!(
            "Unsupported mesh version {} (max supported: {})",
            version, MESH_VERSION
        )
        .into());
    }

    let flags = u32::from_le_bytes(data[8..12].try_into().unwrap());
    let mesh_count = u32::from_le_bytes(data[12..16].try_into().unwrap()) as usize;
    let mat_count = u32::from_le_bytes(data[16..20].try_into().unwrap()) as usize;

    // In v2, byte [20..24] is bone_count. In v1, it was reserved (always 0).
    let bone_count = if version >= 2 {
        u32::from_le_bytes(data[20..24].try_into().unwrap()) as usize
    } else {
        0
    };
    let has_bones = version >= 2 && (flags & FLAG_HAS_BONES) != 0;

    let expected_desc_end = HEADER_SIZE + mesh_count * MESH_DESC_SIZE;
    if data.len() < expected_desc_end {
        return Err("Mesh file truncated in descriptor section".into());
    }

    // ── Parse mesh descriptors ──
    struct MeshDesc {
        vertex_count: u32,
        index_count: u32,
        vertex_offset: u64,
        index_offset: u64,
        material_index: i32,
        center: Vec3,
        radius: f32,
        aabb_min: Vec3,
        aabb_max: Vec3,
    }

    let mut descriptors = Vec::with_capacity(mesh_count);
    for i in 0..mesh_count {
        let off = HEADER_SIZE + i * MESH_DESC_SIZE;
        let d = &data[off..off + MESH_DESC_SIZE];
        descriptors.push(MeshDesc {
            vertex_count: read_u32(d, 0),
            index_count: read_u32(d, 4),
            vertex_offset: read_u64(d, 8),
            index_offset: read_u64(d, 16),
            material_index: read_i32(d, 24),
            center: Vec3::new(read_f32(d, 28), read_f32(d, 32), read_f32(d, 36)),
            radius: read_f32(d, 40),
            aabb_min: Vec3::new(read_f32(d, 44), read_f32(d, 48), read_f32(d, 52)),
            aabb_max: Vec3::new(read_f32(d, 56), read_f32(d, 60), read_f32(d, 64)),
        });
    }

    // ── Parse materials ──
    let mut cursor = expected_desc_end;
    let mut materials = Vec::with_capacity(mat_count);
    for _ in 0..mat_count {
        let (mat, new_cursor) = read_material(data, cursor)?;
        materials.push(mat);
        cursor = new_cursor;
    }

    // ── Parse bones (v2) ──
    let mut bones = Vec::with_capacity(bone_count);
    if has_bones {
        for _ in 0..bone_count {
            if cursor + 4 > data.len() {
                return Err("Mesh file truncated in bone section".into());
            }
            let name_len = read_u32(data, cursor) as usize;
            cursor += 4;
            if cursor + name_len > data.len() {
                return Err("Mesh file truncated in bone name".into());
            }
            let bone_name = String::from_utf8_lossy(&data[cursor..cursor + name_len]).to_string();
            cursor += name_len;

            if cursor + 4 + 64 > data.len() {
                return Err("Mesh file truncated in bone data".into());
            }
            let parent_raw = read_i32(data, cursor);
            cursor += 4;
            let parent_index = if parent_raw >= 0 {
                Some(parent_raw as usize)
            } else {
                None
            };

            let mut cols = [0.0f32; 16];
            for c in &mut cols {
                *c = read_f32(data, cursor);
                cursor += 4;
            }
            let inverse_bind_matrix = Mat4::from_cols_array(&cols);

            bones.push(BoneData {
                name: bone_name,
                parent_index,
                inverse_bind_matrix,
            });
        }
    }

    // ── Parse bulk vertex/index/skinning data ──
    let mut meshes = Vec::with_capacity(mesh_count);
    for (i, desc) in descriptors.iter().enumerate() {
        // What a mesh has ends where the next one starts.
        let data = match descriptors.get(i + 1) {
            Some(next) => (data.get(..next.vertex_offset as usize))
                .ok_or("Mesh file truncated before its last mesh")?,
            None => data,
        };
        let v_start = desc.vertex_offset as usize;
        let v_bytes = desc.vertex_count as usize * 48;
        if v_start + v_bytes > data.len() {
            return Err("Mesh file truncated in vertex data".into());
        }

        let mut vertices = Vec::with_capacity(desc.vertex_count as usize);
        for vi in 0..desc.vertex_count as usize {
            let off = v_start + vi * 48;
            vertices.push(Vertex3D {
                position: [
                    read_f32(data, off),
                    read_f32(data, off + 4),
                    read_f32(data, off + 8),
                ],
                normal: [
                    read_f32(data, off + 12),
                    read_f32(data, off + 16),
                    read_f32(data, off + 20),
                ],
                uv: [read_f32(data, off + 24), read_f32(data, off + 28)],
                tangent: [
                    read_f32(data, off + 32),
                    read_f32(data, off + 36),
                    read_f32(data, off + 40),
                    read_f32(data, off + 44),
                ],
                ..Default::default()
            });
        }

        let i_start = desc.index_offset as usize;
        let i_bytes = desc.index_count as usize * 4;
        if i_start + i_bytes > data.len() {
            return Err("Mesh file truncated in index data".into());
        }

        let mut indices = Vec::with_capacity(desc.index_count as usize);
        for ii in 0..desc.index_count as usize {
            indices.push(read_u32(data, i_start + ii * 4));
        }
        if let Some(index) = indices.iter().find(|&&index| index >= desc.vertex_count) {
            return Err(format!(
                "Mesh file has index {index} of {} vertices",
                desc.vertex_count
            )
            .into());
        }

        let mut end = i_start + i_bytes;
        // Read per-mesh skinning (v2)
        let skinning = if has_bones {
            let skin_start = end;
            end += 1;
            let has_skinning = data
                .get(skin_start)
                .ok_or("Mesh file truncated in skinning data")?;
            if *has_skinning != 0 {
                if data.len() - end < desc.vertex_count as usize * 24 {
                    return Err("Mesh file truncated in skinning data".into());
                }
                let mut skin_data = Vec::with_capacity(desc.vertex_count as usize);
                let mut off = skin_start + 1;
                for _ in 0..desc.vertex_count {
                    let joints = [
                        read_u16(data, off),
                        read_u16(data, off + 2),
                        read_u16(data, off + 4),
                        read_u16(data, off + 6),
                    ];
                    off += 8;
                    let weights = [
                        read_f32(data, off),
                        read_f32(data, off + 4),
                        read_f32(data, off + 8),
                        read_f32(data, off + 12),
                    ];
                    off += 16;
                    skin_data.push(VertexBoneData { joints, weights });
                }
                end = off;
                Some(skin_data)
            } else {
                None
            }
        } else {
            None
        };

        // Merge skinning data into Vertex3D fields
        if let Some(ref skin) = skinning {
            for (vi, vb) in skin.iter().enumerate() {
                vertices[vi].joint_indices = [
                    vb.joints[0] as u32,
                    vb.joints[1] as u32,
                    vb.joints[2] as u32,
                    vb.joints[3] as u32,
                ];
                vertices[vi].joint_weights = vb.weights;
            }
        }

        let levels = match version >= 4 {
            true => read_levels(data, end, desc.vertex_count)?,
            false => None,
        };

        meshes.push(LoadedMesh {
            vertices,
            indices,
            material_index: if desc.material_index >= 0 {
                Some(desc.material_index as usize)
            } else {
                None
            },
            center: desc.center,
            radius: desc.radius,
            aabb_min: desc.aabb_min,
            aabb_max: desc.aabb_max,
            skinning,
            levels,
        });
    }

    // No bone cap: the LargeSsbo skinning backend sizes palettes from actual
    // bone counts (Task 41.5 P1).

    let mut model = Model {
        meshes,
        name: Path::new(name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("mesh")
            .to_string(),
        materials,
        bones,
        animations: Vec::new(),
    };
    if version < 3 {
        model.change_basis(FROM_Y_UP);
    }

    Ok(model)
}

fn read_levels(
    data: &[u8],
    mut at: usize,
    vertex_count: u32,
) -> Result<Option<MeshLevels>, Box<dyn std::error::Error>> {
    let mut next = |size: usize| {
        let bytes = data.get(at..).and_then(|rest| rest.get(..size));
        at += size;
        bytes.ok_or("Mesh file truncated in its levels")
    };
    if next(1)?[0] == 0 {
        return Ok(None);
    }
    let mut levels = MeshLevels::default();
    for (level, error) in levels.coarse.iter_mut().zip(&mut levels.errors[1..]) {
        *error = read_f32(next(4)?, 0);
        if error.is_nan() || *error < 0.0 {
            return Err("Mesh file with a level that is off by less than nothing".into());
        }
        let count = read_u32(next(4)?, 0) as usize;
        let indices = next(count.saturating_mul(4))?.as_chunks::<4>().0;
        *level = indices.iter().map(|it| u32::from_le_bytes(*it)).collect();
        // One without triangles does not exist, and would be drawn if its error said otherwise.
        let is_whole = level.len() % 3 == 0 && level.iter().all(|i| *i < vertex_count);
        if !is_whole || level.is_empty() != error.is_infinite() {
            return Err("Mesh file with a broken level".into());
        }
    }
    Ok(Some(levels))
}

fn read_material(
    data: &[u8],
    mut cursor: usize,
) -> Result<(ImportedMaterial, usize), Box<dyn std::error::Error>> {
    if cursor + 4 > data.len() {
        return Err("Truncated material name length".into());
    }
    let name_len = read_u32(data, cursor) as usize;
    cursor += 4;
    if cursor + name_len > data.len() {
        return Err("Truncated material name".into());
    }
    let name = String::from_utf8_lossy(&data[cursor..cursor + name_len]).to_string();
    cursor += name_len;

    if cursor + 24 > data.len() {
        return Err("Truncated material factors".into());
    }
    let base_color_factor = [
        read_f32(data, cursor),
        read_f32(data, cursor + 4),
        read_f32(data, cursor + 8),
        read_f32(data, cursor + 12),
    ];
    let metallic_factor = read_f32(data, cursor + 16);
    let roughness_factor = read_f32(data, cursor + 20);
    cursor += 24;

    if cursor + 4 > data.len() {
        return Err("Truncated material texture flags".into());
    }
    // Older files have the pictures here, as four bytes for each texel.
    let pictures = data[cursor..cursor + 4].iter().filter(|has| **has != 0);
    let pictures = pictures.count();
    cursor += 4;
    for _ in 0..pictures {
        if cursor + 8 > data.len() {
            return Err("Truncated texture dimensions".into());
        }
        let texels = u64::from(read_u32(data, cursor)) * u64::from(read_u32(data, cursor + 4));
        cursor += 8;
        if texels.saturating_mul(4) > (data.len() - cursor) as u64 {
            return Err("Truncated texture data".into());
        }
        cursor += texels as usize * 4;
    }

    Ok((
        ImportedMaterial {
            name,
            base_color_factor,
            metallic_factor,
            roughness_factor,
            emissive_factor: [0.0, 0.0, 0.0], // Not in binary format; default to zero
        },
        cursor,
    ))
}

// ──────────────────────────────────────────────────────────────
// .anim binary format (writer + reader)
// ──────────────────────────────────────────────────────────────

/// Write animation clips to a `.anim` binary file.
pub fn write_anim_binary(
    path: &Path,
    animations: &[RawAnimationClip],
    bone_names: &[String],
) -> io::Result<()> {
    atomic_write(path, anim_binary_bytes(animations, bone_names))
}

/// Clips as the bytes of an `.anim`.
pub fn anim_binary_bytes(animations: &[RawAnimationClip], bone_names: &[String]) -> Vec<u8> {
    let mut buf: Vec<u8> = Vec::new();

    // Header (16 bytes)
    buf.extend_from_slice(ANIM_MAGIC);
    buf.extend_from_slice(&ANIM_VERSION.to_le_bytes());
    buf.extend_from_slice(&(animations.len() as u32).to_le_bytes());
    buf.extend_from_slice(&(bone_names.len() as u32).to_le_bytes());

    // Bone name table
    for name in bone_names {
        let bytes = name.as_bytes();
        buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        buf.extend_from_slice(bytes);
    }

    // Clip data
    for clip in animations {
        let name_bytes = clip.name.as_bytes();
        buf.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
        buf.extend_from_slice(name_bytes);
        buf.extend_from_slice(&clip.duration_seconds.to_le_bytes());
        buf.extend_from_slice(&(clip.channels.len() as u32).to_le_bytes());

        for ch in &clip.channels {
            buf.extend_from_slice(&(ch.bone_index as u32).to_le_bytes());

            // Position keys
            buf.extend_from_slice(&(ch.position_keys.len() as u32).to_le_bytes());
            for (time, pos) in &ch.position_keys {
                buf.extend_from_slice(&time.to_le_bytes());
                buf.extend_from_slice(&pos.x.to_le_bytes());
                buf.extend_from_slice(&pos.y.to_le_bytes());
                buf.extend_from_slice(&pos.z.to_le_bytes());
            }

            // Rotation keys
            buf.extend_from_slice(&(ch.rotation_keys.len() as u32).to_le_bytes());
            for (time, rot) in &ch.rotation_keys {
                buf.extend_from_slice(&time.to_le_bytes());
                buf.extend_from_slice(&rot.x.to_le_bytes());
                buf.extend_from_slice(&rot.y.to_le_bytes());
                buf.extend_from_slice(&rot.z.to_le_bytes());
                buf.extend_from_slice(&rot.w.to_le_bytes());
            }

            // Scale keys
            buf.extend_from_slice(&(ch.scale_keys.len() as u32).to_le_bytes());
            for (time, scl) in &ch.scale_keys {
                buf.extend_from_slice(&time.to_le_bytes());
                buf.extend_from_slice(&scl.x.to_le_bytes());
                buf.extend_from_slice(&scl.y.to_le_bytes());
                buf.extend_from_slice(&scl.z.to_le_bytes());
            }
        }

        // Anim event markers (v2)
        buf.extend_from_slice(&(clip.events.len() as u32).to_le_bytes());
        for ev in &clip.events {
            buf.extend_from_slice(&ev.time_seconds.to_le_bytes());
            let name_bytes = ev.name.as_bytes();
            buf.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
            buf.extend_from_slice(name_bytes);
        }
    }

    buf
}

// ──────────────────────────────────────────────────────────────
// Material export (source → .material + textures)
// ──────────────────────────────────────────────────────────────

/// Writes a `.material` beside the source for each of its materials, with its
/// textures: `Duck_blinn.material` and `Duck_blinn_albedo.png` for `Duck.glb`.
/// One that is there already stays, for somebody may have changed it.
///
/// `pictures` has those of each material, in the same order (`load_model_with_pictures`);
/// a material past its end has none. Returns a slot for each part of the mesh, and how
/// many materials were written.
#[cfg(feature = "asset-disk")]
pub(super) fn export_materials(
    folder: &Path,
    source: &str,
    model: &Model,
    pictures: &[MaterialPictures],
) -> Result<(Vec<MaterialSlot>, usize), Box<dyn std::error::Error>> {
    let mut names: Vec<String> = Vec::new();
    let mut written = 0;
    let no_pictures = MaterialPictures::default();
    for (i, mat) in model.materials.iter().enumerate() {
        let pictures = pictures.get(i).unwrap_or(&no_pictures);
        let name = format!("{}_{}", stem(source), sanitize_filename(&mat.name));
        let mut prefix = beside(source, &name);
        // Two names can come out as one, also in the eyes of Windows.
        while names.iter().any(|name| name.eq_ignore_ascii_case(&prefix)) {
            prefix.push('_');
        }
        names.push(prefix.clone());
        let file = folder.join(format!("{prefix}.material"));
        if file.exists() {
            continue;
        }

        let save = |slot: &str, texture| save_material_texture(folder, &prefix, slot, texture);
        let def = MaterialDefinition {
            name: mat.name.clone(),
            base_color_factor: mat.base_color_factor,
            metallic_factor: mat.metallic_factor,
            roughness_factor: mat.roughness_factor,
            emissive_factor: mat.emissive_factor,
            albedo_texture: save("albedo", &pictures.albedo)?,
            normal_texture: save("normal", &pictures.normal)?,
            metallic_roughness_texture: save("metallic_roughness", &pictures.metallic_roughness)?,
            ao_texture: save("ao", &pictures.ao)?,
        };
        atomic_write(
            &file,
            ron::ser::to_string_pretty(&def, crate::engine::utils::project_ron::pretty())?,
        )?;
        written += 1;
    }
    let slot = |material: usize| MaterialSlot {
        name: model.materials[material].name.clone(),
        material_path: format!("{}.material", names[material]),
    };
    let none = MaterialSlot {
        name: "no material".to_string(),
        material_path: String::new(),
    };
    let mut slots: Vec<MaterialSlot> = Vec::new();
    if !names.is_empty() {
        let of_mesh = |mesh: &LoadedMesh| mesh.material_index.filter(|i| *i < names.len());
        let materials = model.meshes.iter().map(of_mesh);
        slots.extend(materials.map(|material| material.map_or(none.clone(), slot)));
    }
    Ok((slots, written))
}

/// Saves a texture of a material as a PNG, unless there is one. Returns its name
/// in the folder of the material, or an empty one if there is no texture.
#[cfg(feature = "asset-disk")]
fn save_material_texture(
    folder: &Path,
    prefix: &str,
    slot: &str,
    texture: &Option<image::RgbaImage>,
) -> Result<String, Box<dyn std::error::Error>> {
    let Some(image) = texture else {
        return Ok(String::new());
    };
    let path = format!("{prefix}_{slot}.png");
    let file = folder.join(&path);
    if !file.exists() {
        image.save(&file)?;
    }
    let name = path.rsplit('/').next().unwrap_or(&path);
    Ok(name.to_string())
}

/// Replace characters that are invalid in filenames.
#[cfg(feature = "asset-disk")]
fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | ' ' => '_',
            _ => c,
        })
        .collect()
}

// ──────────────────────────────────────────────────────────────
// Animation binary format (.anim)
// ──────────────────────────────────────────────────────────────

/// The bones and the clips of an `.anim` or of a clip in a source, by its name.
pub fn read_anim(
    files: &AssetFiles,
    relative: &str,
) -> Result<(Vec<String>, Vec<RawAnimationClip>), Box<dyn std::error::Error>> {
    load_anim_binary_from_bytes(&super::import::read(files, relative)?)
}

/// Load animation clips from in-memory `.anim` binary data.
pub(super) fn load_anim_binary_from_bytes(
    data: &[u8],
) -> Result<(Vec<String>, Vec<RawAnimationClip>), Box<dyn std::error::Error>> {
    if data.len() < 16 {
        return Err("Anim file too small for header".into());
    }

    if &data[0..4] != ANIM_MAGIC {
        return Err("Invalid anim file magic (expected RANM)".into());
    }

    let version = read_u32(data, 4);
    if version > ANIM_VERSION {
        return Err(format!(
            "Unsupported anim version {} (max supported: {})",
            version, ANIM_VERSION
        )
        .into());
    }

    let clip_count = read_u32(data, 8) as usize;
    let bone_name_count = read_u32(data, 12) as usize;

    let mut cursor = 16usize;

    // Bone name table
    let mut bone_names = Vec::with_capacity(bone_name_count);
    for _ in 0..bone_name_count {
        if cursor + 4 > data.len() {
            return Err("Anim file truncated in bone name table".into());
        }
        let name_len = read_u32(data, cursor) as usize;
        cursor += 4;
        if cursor + name_len > data.len() {
            return Err("Anim file truncated in bone name".into());
        }
        bone_names.push(String::from_utf8_lossy(&data[cursor..cursor + name_len]).to_string());
        cursor += name_len;
    }

    // Clip data
    let mut clips = Vec::with_capacity(clip_count);
    for _ in 0..clip_count {
        if cursor + 4 > data.len() {
            return Err("Anim file truncated in clip name".into());
        }
        let name_len = read_u32(data, cursor) as usize;
        cursor += 4;
        if cursor + name_len > data.len() {
            return Err("Anim file truncated in clip name data".into());
        }
        let clip_name = String::from_utf8_lossy(&data[cursor..cursor + name_len]).to_string();
        cursor += name_len;

        if cursor + 8 > data.len() {
            return Err("Anim file truncated in clip header".into());
        }
        let duration = read_f32(data, cursor);
        cursor += 4;
        let channel_count = read_u32(data, cursor) as usize;
        cursor += 4;

        let mut channels = Vec::with_capacity(channel_count);
        for _ in 0..channel_count {
            if cursor + 4 > data.len() {
                return Err("Anim file truncated in channel header".into());
            }
            let bone_index = read_u32(data, cursor) as usize;
            cursor += 4;

            // Position keys
            if cursor + 4 > data.len() {
                return Err("Anim file truncated".into());
            }
            let pos_count = read_u32(data, cursor) as usize;
            cursor += 4;
            let mut position_keys = Vec::with_capacity(pos_count);
            for _ in 0..pos_count {
                let time = read_f32(data, cursor);
                let x = read_f32(data, cursor + 4);
                let y = read_f32(data, cursor + 8);
                let z = read_f32(data, cursor + 12);
                cursor += 16;
                position_keys.push((time, Vec3::new(x, y, z)));
            }

            // Rotation keys
            let rot_count = read_u32(data, cursor) as usize;
            cursor += 4;
            let mut rotation_keys = Vec::with_capacity(rot_count);
            for _ in 0..rot_count {
                let time = read_f32(data, cursor);
                let x = read_f32(data, cursor + 4);
                let y = read_f32(data, cursor + 8);
                let z = read_f32(data, cursor + 12);
                let w = read_f32(data, cursor + 16);
                cursor += 20;
                rotation_keys.push((time, Quat::from_xyzw(x, y, z, w)));
            }

            // Scale keys
            let scl_count = read_u32(data, cursor) as usize;
            cursor += 4;
            let mut scale_keys = Vec::with_capacity(scl_count);
            for _ in 0..scl_count {
                let time = read_f32(data, cursor);
                let x = read_f32(data, cursor + 4);
                let y = read_f32(data, cursor + 8);
                let z = read_f32(data, cursor + 12);
                cursor += 16;
                scale_keys.push((time, Vec3::new(x, y, z)));
            }

            channels.push(AnimationChannel {
                bone_index,
                position_keys,
                rotation_keys,
                scale_keys,
            });
        }

        // Anim event markers (v2; a v1 file simply has none).
        let mut events = Vec::new();
        if version >= 2 {
            if cursor + 4 > data.len() {
                return Err("Anim file truncated in event markers".into());
            }
            let event_count = read_u32(data, cursor) as usize;
            cursor += 4;
            for _ in 0..event_count {
                if cursor + 8 > data.len() {
                    return Err("Anim file truncated in event marker".into());
                }
                let time_seconds = read_f32(data, cursor);
                let name_len = read_u32(data, cursor + 4) as usize;
                cursor += 8;
                if cursor + name_len > data.len() {
                    return Err("Anim file truncated in event marker name".into());
                }
                let name = String::from_utf8_lossy(&data[cursor..cursor + name_len]).to_string();
                cursor += name_len;
                events.push(AnimEventMarker { time_seconds, name });
            }
        }

        clips.push(RawAnimationClip {
            name: clip_name,
            duration_seconds: duration,
            channels,
            events,
        });
    }

    if version < 3 {
        for clip in &mut clips {
            clip.change_basis(FROM_Y_UP);
        }
    }

    Ok((bone_names, clips))
}

// ──────────────────────────────────────────────────────────────
// Helpers
// ──────────────────────────────────────────────────────────────

fn read_u16(data: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(data[offset..offset + 2].try_into().unwrap())
}

fn read_u32(data: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap())
}

fn read_i32(data: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes(data[offset..offset + 4].try_into().unwrap())
}

fn read_u64(data: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(data[offset..offset + 8].try_into().unwrap())
}

fn read_f32(data: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes(data[offset..offset + 4].try_into().unwrap())
}

// ──────────────────────────────────────────────────────────────
// Tests
// ──────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_model() -> Model {
        let vertices = vec![
            Vertex3D {
                position: [0.0, 0.0, 0.0],
                normal: [0.0, 1.0, 0.0],
                uv: [0.0, 0.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
                ..Default::default()
            },
            Vertex3D {
                position: [1.0, 0.0, 0.0],
                normal: [0.0, 1.0, 0.0],
                uv: [1.0, 0.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
                ..Default::default()
            },
            Vertex3D {
                position: [0.0, 1.0, 0.0],
                normal: [0.0, 1.0, 0.0],
                uv: [0.0, 1.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
                ..Default::default()
            },
        ];
        let indices = vec![0, 1, 2];

        let mesh = LoadedMesh {
            vertices,
            indices,
            material_index: Some(0),
            center: Vec3::new(0.333, 0.333, 0.0),
            radius: 0.8,
            aabb_min: Vec3::new(0.0, 0.0, 0.0),
            aabb_max: Vec3::new(1.0, 1.0, 0.0),
            skinning: None,
            levels: None,
        };

        let material = ImportedMaterial {
            name: "TestMat".to_string(),
            base_color_factor: [1.0, 0.5, 0.25, 1.0],
            metallic_factor: 0.8,
            roughness_factor: 0.3,
            ..Default::default()
        };

        Model {
            meshes: vec![mesh],
            name: "TestModel".to_string(),
            materials: vec![material],
            bones: Vec::new(),
            animations: Vec::new(),
        }
    }

    fn make_test_model_with_skeleton() -> Model {
        let mut model = make_test_model();
        model.bones = vec![
            BoneData {
                name: "Root".to_string(),
                parent_index: None,
                inverse_bind_matrix: Mat4::IDENTITY,
            },
            BoneData {
                name: "Spine".to_string(),
                parent_index: Some(0),
                inverse_bind_matrix: Mat4::from_translation(Vec3::new(0.0, -1.0, 0.0)),
            },
        ];
        model.meshes[0].skinning = Some(vec![
            VertexBoneData {
                joints: [0, 1, 0, 0],
                weights: [0.8, 0.2, 0.0, 0.0],
            },
            VertexBoneData {
                joints: [0, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
            },
            VertexBoneData {
                joints: [1, 0, 0, 0],
                weights: [0.6, 0.4, 0.0, 0.0],
            },
        ]);
        model
    }

    #[test]
    fn roundtrip_mesh_binary() {
        let original = make_test_model();

        let data = mesh_binary_bytes(&original);
        let loaded = load_mesh_binary_from_bytes(&data, "test.mesh").expect("reads");
        assert_eq!(loaded.name, "test");

        assert_eq!(loaded.meshes.len(), 1);
        assert_eq!(loaded.materials.len(), 1);

        let orig_mesh = &original.meshes[0];
        let load_mesh = &loaded.meshes[0];
        assert_eq!(orig_mesh.vertices.len(), load_mesh.vertices.len());
        assert_eq!(orig_mesh.indices.len(), load_mesh.indices.len());

        for (ov, lv) in orig_mesh.vertices.iter().zip(load_mesh.vertices.iter()) {
            assert_eq!(ov.position, lv.position);
            assert_eq!(ov.normal, lv.normal);
            assert_eq!(ov.uv, lv.uv);
            assert_eq!(ov.tangent, lv.tangent);
        }
        assert_eq!(orig_mesh.indices, load_mesh.indices);
        assert_eq!(orig_mesh.material_index, load_mesh.material_index);
        assert!(load_mesh.skinning.is_none());
        assert!(loaded.bones.is_empty());
    }

    #[test]
    fn the_levels_of_a_mesh_come_back_and_a_broken_one_is_refused() {
        let levels = MeshLevels {
            coarse: [vec![0, 1, 2, 2, 1, 0], vec![], vec![2, 1, 0]],
            errors: [0.0, 0.25, f32::INFINITY, 0.5],
        };
        let mut original = make_test_model();
        original.meshes[0].levels = Some(levels.clone());
        let data = mesh_binary_bytes(&original);
        let loaded = load_mesh_binary_from_bytes(&data, "test.mesh").expect("reads");
        assert_eq!(loaded.meshes[0].levels.as_ref(), Some(&levels));

        // A byte that says whether there are any, and for each an error, a count and its indices.
        let length = 1 + 3 * 8 + 9 * 4;
        for cut in 1..=length {
            let cut = &data[..data.len() - cut];
            let error = load_mesh_binary_from_bytes(cut, "test.mesh").expect_err("refused");
            assert!(error.to_string().contains("truncated in its levels"));
        }
        // Its error, how many indices it has, and the first of them.
        let nan = f32::NAN.to_le_bytes();
        let (negative, no_level) = ((-0.1f32).to_le_bytes(), f32::INFINITY.to_le_bytes());
        let (two, beyond) = (2u32.to_le_bytes(), 3u32.to_le_bytes());
        for (at, wrong) in [
            (0, nan),
            (0, negative),
            (0, no_level),
            (4, two),
            (8, beyond),
        ] {
            let mut data = data.clone();
            let at = data.len() - length + 1 + at;
            data[at..at + 4].copy_from_slice(&wrong);
            assert!(load_mesh_binary_from_bytes(&data, "test.mesh").is_err());
        }
    }

    #[test]
    fn a_level_does_not_go_on_into_the_next_mesh() {
        let mut model = make_test_model();
        model.meshes[0].levels = Some(MeshLevels {
            coarse: [vec![], vec![], vec![2, 1, 0]],
            errors: [0.0, f32::INFINITY, f32::INFINITY, 0.5],
        });
        model.meshes.append(&mut make_test_model().meshes);
        model.meshes[1].vertices[0].position = [0.0; 3];
        let mut data = mesh_binary_bytes(&model);
        assert!(load_mesh_binary_from_bytes(&data, "test.mesh").is_ok());
        // The count of the first mesh's last level, before its three indices.
        let next = read_u64(&data, HEADER_SIZE + MESH_DESC_SIZE + 8) as usize;
        data[next - 16..next - 12].copy_from_slice(&6u32.to_le_bytes());
        assert!(load_mesh_binary_from_bytes(&data, "test.mesh").is_err());
    }

    #[test]
    fn an_older_file_that_ends_before_its_skinning_is_refused() {
        let model = make_test_model_with_skeleton();
        let data = mesh_binary_bytes(&model);
        let first = read_u64(&data, HEADER_SIZE + 16) as usize;
        let end = first + model.meshes[0].indices.len() * 4;
        for version in [2u32, 3] {
            let mut data = data[..end].to_vec();
            data[4..8].copy_from_slice(&version.to_le_bytes());
            assert!(load_mesh_binary_from_bytes(&data, "test.mesh").is_err());
        }
    }

    #[test]
    fn a_skinned_mesh_that_is_cut_short_is_refused() {
        let data = mesh_binary_bytes(&make_test_model_with_skeleton());
        for cut in 1..60 {
            let cut = &data[..data.len() - cut];
            assert!(load_mesh_binary_from_bytes(cut, "test.mesh").is_err());
        }
    }

    #[test]
    fn roundtrip_mesh_with_bones() {
        let original = make_test_model_with_skeleton();

        let data = mesh_binary_bytes(&original);
        let loaded = load_mesh_binary_from_bytes(&data, "test.mesh").expect("reads");
        assert_eq!(loaded.name, "test");

        // Bones
        assert_eq!(loaded.bones.len(), 2);
        assert_eq!(loaded.bones[0].name, "Root");
        assert!(loaded.bones[0].parent_index.is_none());
        assert_eq!(loaded.bones[1].name, "Spine");
        assert_eq!(loaded.bones[1].parent_index, Some(0));

        // Inverse bind matrices
        let diff = (loaded.bones[1].inverse_bind_matrix
            - Mat4::from_translation(Vec3::new(0.0, -1.0, 0.0)))
        .abs_diff_eq(Mat4::ZERO, 0.001);
        assert!(diff, "Inverse bind matrix mismatch");

        // Skinning
        let skinning = loaded.meshes[0]
            .skinning
            .as_ref()
            .expect("should have skinning");
        assert_eq!(skinning.len(), 3);
        assert_eq!(skinning[0].joints, [0, 1, 0, 0]);
        assert!((skinning[0].weights[0] - 0.8).abs() < 0.001);
        assert!((skinning[0].weights[1] - 0.2).abs() < 0.001);
    }

    /// These bytes, with `version` in their header.
    fn of_version(version: u32, mut data: Vec<u8>) -> Vec<u8> {
        data[4..8].copy_from_slice(&version.to_le_bytes());
        data
    }

    /// The files from before v3 hold Y-up data with -Z forward.
    #[test]
    fn a_v2_mesh_is_turned_into_the_games_axes() {
        let mut y_up = make_test_model_with_skeleton();
        // One to the right, two up, three to the front.
        let mesh = &mut y_up.meshes[0];
        mesh.vertices[1].position = [1.0, 2.0, -3.0];
        (mesh.aabb_min, mesh.aabb_max) = (Vec3::new(0.0, 0.0, -3.0), Vec3::new(1.0, 2.0, 0.0));
        let data = of_version(2, mesh_binary_bytes(&y_up));
        let loaded = load_mesh_binary_from_bytes(&data, "v2.mesh").expect("loads");

        let mesh = &loaded.meshes[0];
        assert_eq!(mesh.vertices[1].position, [3.0, 1.0, 2.0]);
        assert_eq!(mesh.vertices[1].normal, [0.0, 0.0, 1.0], "up is up");
        assert_eq!(mesh.vertices[1].tangent, [0.0, 1.0, 0.0, -1.0]);
        assert_eq!(mesh.indices, y_up.meshes[0].indices);
        assert_eq!(mesh.aabb_min, Vec3::ZERO);
        assert_eq!(mesh.aabb_max, Vec3::new(3.0, 1.0, 2.0));
        assert_eq!(
            loaded.bones[1].inverse_bind_matrix,
            Mat4::from_translation(Vec3::NEG_Z)
        );

        // The same file as v3 is taken as it is.
        let data = of_version(3, mesh_binary_bytes(&y_up));
        let loaded = load_mesh_binary_from_bytes(&data, "v3.mesh").expect("loads");
        assert_eq!(loaded.meshes[0].vertices[1].position, [1.0, 2.0, -3.0]);
    }

    /// The imports of before had the pictures of the materials in them.
    #[test]
    fn a_mesh_with_pictures_is_read_without_them() {
        let model = make_test_model_with_skeleton();
        let mut data = mesh_binary_bytes(&model);
        let flags = HEADER_SIZE + MESH_DESC_SIZE + 4 + "TestMat".len() + 24;
        assert_eq!(data[flags..flags + 4], [0; 4]);
        data[flags] = 1;
        data[flags + 3] = 1;
        let mut pictures = Vec::new();
        for [width, height] in [[2u32, 1u32], [3, 2]] {
            pictures.extend([width, height].iter().flat_map(|side| side.to_le_bytes()));
            pictures.extend(vec![200; (width * height * 4) as usize]);
        }
        // Where the vertices and the indices are.
        for at in [HEADER_SIZE + 8, HEADER_SIZE + 16] {
            let moved = read_u64(&data, at) + pictures.len() as u64;
            data[at..at + 8].copy_from_slice(&moved.to_le_bytes());
        }
        data.splice(flags + 4..flags + 4, pictures);

        let read = |data: &[u8]| load_mesh_binary_from_bytes(data, "TestModel.mesh");
        let loaded = read(&data).expect("reads");
        assert_eq!(mesh_binary_bytes(&loaded), mesh_binary_bytes(&model));
        data[flags + 4..flags + 12].fill(255);
        read(&data)
            .map(|_| ())
            .expect_err("no file has that many texels");
    }

    #[test]
    fn a_v2_anim_is_turned_into_the_games_axes() {
        let clips = vec![RawAnimationClip {
            name: "Old".to_string(),
            duration_seconds: 1.0,
            channels: vec![AnimationChannel {
                bone_index: 0,
                position_keys: vec![(0.0, Vec3::new(1.0, 2.0, -3.0))],
                // A quarter turn to the left, seen from above.
                rotation_keys: vec![(0.0, Quat::from_rotation_y(std::f32::consts::FRAC_PI_2))],
                scale_keys: vec![(0.0, Vec3::new(1.0, 2.0, 3.0))],
            }],
            events: vec![],
        }];
        let data = of_version(2, anim_binary_bytes(&clips, &[]));
        let (_, loaded) = load_anim_binary_from_bytes(&data).expect("loads");

        let channel = &loaded[0].channels[0];
        assert_eq!(channel.position_keys[0].1, Vec3::new(3.0, 1.0, 2.0));
        assert_eq!(channel.scale_keys[0].1, Vec3::new(3.0, 1.0, 2.0));
        let turned = channel.rotation_keys[0].1 * Vec3::X;
        assert!((turned - Vec3::NEG_Y).length() < 1e-6, "{turned}");
    }

    #[test]
    fn roundtrip_anim_binary() {
        let bone_names = vec!["Root".to_string(), "Spine".to_string()];
        let clips = vec![RawAnimationClip {
            name: "Walk".to_string(),
            duration_seconds: 1.5,
            channels: vec![AnimationChannel {
                bone_index: 0,
                position_keys: vec![
                    (0.0, Vec3::new(0.0, 0.0, 0.0)),
                    (1.5, Vec3::new(1.0, 0.0, 0.0)),
                ],
                rotation_keys: vec![
                    (0.0, Quat::IDENTITY),
                    (1.5, Quat::from_xyzw(0.0, 0.707, 0.0, 0.707)),
                ],
                scale_keys: vec![(0.0, Vec3::ONE)],
            }],
            events: vec![
                AnimEventMarker {
                    time_seconds: 0.4,
                    name: "footstep".to_string(),
                },
                AnimEventMarker {
                    time_seconds: 1.1,
                    name: "footstep".to_string(),
                },
            ],
        }];

        let data = anim_binary_bytes(&clips, &bone_names);
        let (loaded_names, loaded_clips) = load_anim_binary_from_bytes(&data).expect("reads");

        assert_eq!(loaded_names, bone_names);
        assert_eq!(loaded_clips.len(), 1);
        assert_eq!(loaded_clips[0].name, "Walk");
        assert!((loaded_clips[0].duration_seconds - 1.5).abs() < 0.001);
        assert_eq!(loaded_clips[0].channels.len(), 1);
        assert_eq!(loaded_clips[0].channels[0].position_keys.len(), 2);
        assert_eq!(loaded_clips[0].channels[0].rotation_keys.len(), 2);
        assert_eq!(loaded_clips[0].channels[0].scale_keys.len(), 1);
        assert_eq!(
            loaded_clips[0].events, clips[0].events,
            "markers round-trip"
        );
    }

    /// A v1 `.anim` (no marker section) still loads — with no markers.
    #[test]
    fn v1_anim_binary_loads_without_markers() {
        let clips = vec![RawAnimationClip {
            name: "Old".to_string(),
            duration_seconds: 1.0,
            channels: vec![],
            events: vec![],
        }];
        // Rewrite the header's version to 1 and drop the (empty) marker
        // section — exactly what a pre-Task-41 file looks like.
        let mut data = anim_binary_bytes(&clips, &[]);
        data[4..8].copy_from_slice(&1u32.to_le_bytes());
        data.truncate(data.len() - 4);
        let (_, loaded) = load_anim_binary_from_bytes(&data).expect("v1 loads");
        assert_eq!(loaded[0].name, "Old");
        assert!(loaded[0].events.is_empty());
    }

    #[test]
    fn apply_scale_setting() {
        let mut model = make_test_model();
        let settings = MeshImportSettings {
            scale: 2.0,
            ..Default::default()
        };
        apply_import_settings(&mut model, &settings);

        assert_eq!(model.meshes[0].vertices[1].position[0], 2.0);
    }

    #[test]
    fn apply_flip_uvs() {
        let mut model = make_test_model();
        let settings = MeshImportSettings {
            flip_uvs: true,
            ..Default::default()
        };
        apply_import_settings(&mut model, &settings);

        assert!((model.meshes[0].vertices[0].uv[1] - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn import_settings_default() {
        let s = MeshImportSettings::default();
        assert_eq!(s.scale, 1.0);
        assert!(s.generate_tangents);
        assert!(s.import_materials);
        assert!(!s.flip_uvs);
        assert_eq!(s.up_axis, UpAxis::YUp);
        assert!(s.import_animations);
    }

    #[test]
    fn material_definition_emissive_default() {
        // Legacy .material.ron without emissive_factor should deserialize with zeros
        let ron_str = r#"(
            name: "LegacyMat",
            base_color_factor: (1.0, 0.5, 0.25, 1.0),
            metallic_factor: 0.0,
            roughness_factor: 0.5,
            albedo_texture: "",
            normal_texture: "",
            metallic_roughness_texture: "",
            ao_texture: "",
        )"#;

        let def: MaterialDefinition = ron::from_str(ron_str).expect("deserialize legacy");
        assert_eq!(def.emissive_factor, [0.0, 0.0, 0.0]);

        // Re-serialize should include emissive_factor
        let serialized = ron::to_string(&def).expect("serialize");
        assert!(
            serialized.contains("emissive_factor"),
            "re-serialized output should contain emissive_factor"
        );
    }

    #[test]
    fn material_definition_emissive_roundtrip() {
        let def = MaterialDefinition {
            name: "Emissive".to_string(),
            base_color_factor: [1.0, 1.0, 1.0, 1.0],
            metallic_factor: 0.0,
            roughness_factor: 0.5,
            emissive_factor: [3.0, 0.0, 0.0],
            albedo_texture: String::new(),
            normal_texture: String::new(),
            metallic_roughness_texture: String::new(),
            ao_texture: String::new(),
        };

        let serialized = ron::to_string(&def).expect("serialize");
        let deserialized: MaterialDefinition = ron::from_str(&serialized).expect("deserialize");
        assert_eq!(deserialized.emissive_factor, [3.0, 0.0, 0.0]);
    }
}
