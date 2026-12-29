//! Native `.mesh` binary format — fast-loading preprocessed mesh data.
//!
//! Source model files (FBX, OBJ, glTF) are converted to `.mesh` at import time.
//! Runtime loads `.mesh` directly with near-zero parsing overhead.
//!
//! A `.mesh.ron` sidecar stores import settings for re-import.
//!
//! `.anim` binary files store extracted animation clips separately.

use super::asset_source::{clean, AssetFiles};
use super::model_loader::{
    AnimEventMarker, AnimationChannel, BoneData, ImportedMaterial, LoadedMesh, Model,
    RawAnimationClip, VertexBoneData,
};
use crate::engine::math::axes::{FROM_Y_UP, FROM_Z_UP_READ_AS_Y_UP};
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
/// and are converted when they are read.
const MESH_VERSION: u32 = 3;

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

/// Settings that control how a source model is converted to `.mesh`.
#[derive(Debug, Clone, Serialize, Deserialize)]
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
    /// Import animation clips as separate `.anim` file.
    pub import_animations: bool,
    /// Task 41.6 D6: write **only** the `.anim` — no `.mesh`, sidecar,
    /// materials or textures. For clip-only sources (Mixamo animations
    /// exported "With Skin" so the skeleton is in the file) whose mesh the
    /// project already has. Implies `import_animations`.
    #[serde(default)]
    pub animation_only: bool,
    /// Copy the source file next to the imported asset (editor import).
    /// Off by default: the sidecar records the absolute source path, so a
    /// copy only buys a project-local re-import source. Never copied for
    /// animation-only imports.
    #[serde(default)]
    pub copy_source: bool,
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
            copy_source: false,
        }
    }
}

/// A material slot in a mesh — maps a submesh to a `.material` asset.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterialSlot {
    /// Display name for this slot (e.g. "Skin", "Eyes").
    pub name: String,
    /// The `.material` file (empty = unassigned): beside the mesh, as an import
    /// writes it, or by its path below the content folder, as the editor does.
    /// [`Self::material_in`] tells which.
    #[serde(default)]
    pub material_path: String,
}

impl MaterialSlot {
    /// The path of the material below the content folder, for a slot of the mesh
    /// at `mesh`. If a file is at both places, the one beside the mesh.
    pub fn material_in(&self, files: &AssetFiles, mesh: &str) -> String {
        let (material, mesh) = (clean(&self.material_path), clean(mesh));
        match mesh.rsplit_once('/') {
            Some((folder, _)) if !material.is_empty() => {
                let beside = format!("{folder}/{material}");
                if files.exists(&beside) || !files.exists(&material) {
                    beside
                } else {
                    material
                }
            }
            _ => material,
        }
    }
}

/// Sidecar metadata stored as `.mesh.ron` alongside the binary.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshImportMeta {
    /// Relative path to the original source file.
    pub source: String,
    /// Settings used for this import.
    pub settings: MeshImportSettings,
    /// CRC32 of the source file at import time (for change detection).
    pub source_hash: u32,
    /// Per-submesh material assignments.
    #[serde(default)]
    pub material_slots: Vec<MaterialSlot>,
}

/// Result of an import operation.
pub struct ImportResult {
    /// Whether a `.mesh` (+ sidecar) was written — false for animation-only.
    pub mesh_written: bool,
    /// Whether a `.anim` file was written.
    pub anim_written: bool,
    /// Number of bones in the skeleton.
    pub bone_count: usize,
    /// Number of animation clips written.
    pub anim_clip_count: usize,
    /// Number of `.material` files written.
    pub material_count: usize,
}

/// Standalone material definition, serialized to `.material`.
///
/// Texture fields are relative paths (sibling files next to the `.material`).
/// Empty string means no texture.
#[derive(Debug, Clone, Serialize, Deserialize)]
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

/// Load a `MaterialDefinition` from a `.material` file on disk. The game reads
/// materials through its source instead (`resolve_materials`).
#[cfg(any(test, feature = "asset-disk"))]
pub fn load_material_ron(path: &Path) -> Result<MaterialDefinition, Box<dyn std::error::Error>> {
    Ok(ron::from_str(&std::fs::read_to_string(path)?)?)
}

// ──────────────────────────────────────────────────────────────
// Import pipeline (source → .mesh + .anim)
// ──────────────────────────────────────────────────────────────

/// Full import pipeline: load source model, apply settings, write `.mesh` + `.anim` + sidecar.
pub fn import_model_to_mesh(
    source_path: &Path,
    output_path: &Path,
    settings: &MeshImportSettings,
) -> Result<ImportResult, Box<dyn std::error::Error>> {
    // 1. Load source model via existing dispatch
    let mut model = super::model_loader::load_model(&source_path.to_string_lossy())?;

    // 2. Apply import settings (scale, flip UVs, axis conversion)
    //    FBX and glTF say which way is up, and their loaders heed it, so the
    //    setting is for the formats that do not.
    let ext = source_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut effective_settings = settings.clone();
    if matches!(ext.as_str(), "fbx" | "gltf" | "glb") && settings.up_axis == UpAxis::ZUp {
        log::info!(
            "Import: ignoring the Z-up setting for .{} (the file says which way is up)",
            ext
        );
        effective_settings.up_axis = UpAxis::YUp;
    }
    apply_import_settings(&mut model, &effective_settings);

    // 3. Strip materials if not requested
    if !settings.import_materials {
        model.materials.clear();
        for mesh in &mut model.meshes {
            mesh.material_index = None;
        }
    }

    // Animation-only (Task 41.6 D6): the `.anim` at the output path, nothing
    // else. A clip source without clips is a mistake, not an empty import.
    if settings.animation_only {
        if model.animations.is_empty() {
            return Err(format!("'{}' has no animation clips", source_path.display()).into());
        }
        let anim_clip_count = write_clips(&output_path.with_extension("anim"), &mut model)?;
        return Ok(ImportResult {
            mesh_written: false,
            anim_written: true,
            bone_count: model.bones.len(),
            anim_clip_count,
            material_count: 0,
        });
    }

    // 4. Write .mesh binary (v2: includes bones + skinning)
    write_mesh_binary(output_path, &model)?;

    // 5. Write .anim file if model has animations and setting is enabled
    let anim_written = settings.import_animations && !model.animations.is_empty();
    let anim_clip_count = if anim_written {
        write_clips(&output_path.with_extension("anim"), &mut model)?
    } else {
        0
    };

    // 6. Export .material files for each material with textures
    let material_count = if settings.import_materials && !model.materials.is_empty() {
        export_materials(output_path, &model.materials)?
    } else {
        0
    };

    // 7. Build material slots from exported materials
    let material_slots = if settings.import_materials {
        let stem = output_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("model");
        model
            .materials
            .iter()
            .map(|mat| {
                let safe_name = sanitize_filename(&mat.name);
                MaterialSlot {
                    name: mat.name.clone(),
                    material_path: format!("{}_{}.material", stem, safe_name),
                }
            })
            .collect()
    } else {
        vec![]
    };

    // 8. Write sidecar .mesh.ron
    let source_data = std::fs::read(source_path)?;
    let source_hash = crc32_hash(&source_data);

    let meta = MeshImportMeta {
        source: source_path.to_string_lossy().to_string(),
        settings: effective_settings.clone(),
        source_hash,
        material_slots,
    };
    write_mesh_sidecar(output_path, &meta)?;

    Ok(ImportResult {
        mesh_written: true,
        anim_written,
        bone_count: model.bones.len(),
        anim_clip_count,
        material_count,
    })
}

/// Write the model's clips to `anim_path` against its bone-name table.
/// Anim event markers are hand-authored on the asset (Task 41), not in the
/// source file — a re-import must not silently destroy them, so the existing
/// file's markers are carried over by clip name. Returns the clip count.
fn write_clips(anim_path: &Path, model: &mut Model) -> io::Result<usize> {
    let bone_names: Vec<String> = model.bones.iter().map(|b| b.name.clone()).collect();
    if let Ok((_, old_clips)) = load_anim_binary(anim_path) {
        for clip in &mut model.animations {
            if let Some(old) = old_clips.iter().find(|c| c.name == clip.name) {
                clip.events = old.events.clone();
            }
        }
    }
    write_anim_binary(anim_path, &model.animations, &bone_names)?;
    Ok(model.animations.len())
}

/// Apply import settings to a loaded Model in-place.
pub fn apply_import_settings(model: &mut Model, settings: &MeshImportSettings) {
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

/// Write a `Model` to a `.mesh` binary file.
pub fn write_mesh_binary(path: &Path, model: &Model) -> io::Result<()> {
    crate::engine::utils::atomic_file::atomic_write(path, mesh_binary_bytes(model))
}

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
    for (i, mesh) in model.meshes.iter().enumerate() {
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

    buf.push(mat.albedo.is_some() as u8);
    buf.push(mat.normal.is_some() as u8);
    buf.push(mat.metallic_roughness.is_some() as u8);
    buf.push(mat.ao.is_some() as u8);

    for img in [&mat.albedo, &mat.normal, &mat.metallic_roughness, &mat.ao]
        .into_iter()
        .flatten()
    {
        buf.extend_from_slice(&img.width().to_le_bytes());
        buf.extend_from_slice(&img.height().to_le_bytes());
        buf.extend_from_slice(img.as_raw());
    }
}

// ──────────────────────────────────────────────────────────────
// .mesh binary reader (and of the older versions)
// ──────────────────────────────────────────────────────────────

/// Load a `Model` from a `.mesh` binary file on disk.
pub fn load_mesh_binary(path: &Path) -> Result<Model, Box<dyn std::error::Error>> {
    let data = std::fs::read(path)?;
    let sidecar = || parse_sidecar(std::fs::read_to_string(path.with_extension("mesh.ron")));
    mesh_with_sidecar(&data, &path.to_string_lossy(), sidecar)
}

/// Load a `Model` from a `.mesh` file by its content-relative path.
pub fn read_mesh(files: &AssetFiles, relative: &str) -> Result<Model, Box<dyn std::error::Error>> {
    let data = files.read_bytes(relative)?;
    mesh_with_sidecar(&data, relative, || read_mesh_sidecar(files, relative))
}

/// `None` if there is no such file, which is no fault.
type Sidecar = Result<Option<MeshImportMeta>, Box<dyn std::error::Error>>;

fn parse_sidecar(text: io::Result<String>) -> Sidecar {
    match text {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        text => Ok(Some(
            ron::from_str(&text?).map_err(|e| format!("its .mesh.ron: {e}"))?,
        )),
    }
}

fn mesh_with_sidecar(
    data: &[u8],
    name: &str,
    sidecar: impl FnOnce() -> Sidecar,
) -> Result<Model, Box<dyn std::error::Error>> {
    let mut model = load_mesh_binary_from_bytes(data, name)?;
    if read_u32(data, 4) < 3 && was_converted_twice(sidecar()?) {
        model.change_basis(FROM_Z_UP_READ_AS_Y_UP.transpose());
    }
    Ok(model)
}

/// Whether the import that wrote a mesh (before v3) turned an FBX or glTF as if
/// its Z were up, on top of what the loader had done already.
fn was_converted_twice(sidecar: Option<MeshImportMeta>) -> bool {
    sidecar.is_some_and(|meta| {
        let source = meta.source.to_ascii_lowercase();
        meta.settings.up_axis == UpAxis::ZUp
            && [".fbx", ".gltf", ".glb"]
                .iter()
                .any(|e| source.ends_with(e))
    })
}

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
    for desc in &descriptors {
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

        // Read per-mesh skinning (v2)
        let skinning = if has_bones {
            let skin_start = i_start + i_bytes;
            if skin_start >= data.len() {
                None
            } else {
                let has_skinning = data[skin_start] != 0;
                if has_skinning {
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
                    Some(skin_data)
                } else {
                    None
                }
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
        textures: Vec::new(),
        materials,
        bones,
        animations: Vec::new(),
    };
    model.rebuild_legacy_textures();
    if version < 3 {
        model.change_basis(FROM_Y_UP);
    }

    Ok(model)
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
    let has_albedo = data[cursor] != 0;
    let has_normal = data[cursor + 1] != 0;
    let has_metallic_roughness = data[cursor + 2] != 0;
    let has_ao = data[cursor + 3] != 0;
    cursor += 4;

    let read_texture =
        |cursor: &mut usize| -> Result<Option<image::RgbaImage>, Box<dyn std::error::Error>> {
            if *cursor + 8 > data.len() {
                return Err("Truncated texture dimensions".into());
            }
            let w = read_u32(data, *cursor);
            let h = read_u32(data, *cursor + 4);
            *cursor += 8;
            let pixel_bytes = (w as usize) * (h as usize) * 4;
            if *cursor + pixel_bytes > data.len() {
                return Err("Truncated texture data".into());
            }
            let pixels = data[*cursor..*cursor + pixel_bytes].to_vec();
            *cursor += pixel_bytes;
            Ok(image::RgbaImage::from_raw(w, h, pixels))
        };

    let albedo = if has_albedo {
        read_texture(&mut cursor)?
    } else {
        None
    };
    let normal = if has_normal {
        read_texture(&mut cursor)?
    } else {
        None
    };
    let metallic_roughness = if has_metallic_roughness {
        read_texture(&mut cursor)?
    } else {
        None
    };
    let ao = if has_ao {
        read_texture(&mut cursor)?
    } else {
        None
    };

    Ok((
        ImportedMaterial {
            name,
            albedo,
            normal,
            metallic_roughness,
            ao,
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

    atomic_write(path, &buf)
}

// ──────────────────────────────────────────────────────────────
// Material export (source → .material + textures)
// ──────────────────────────────────────────────────────────────

/// Export each `ImportedMaterial` as a `.material` file plus texture PNGs.
///
/// Files are written next to `mesh_path`:
///   `Foo.mesh` → `Foo_MatName.material`, `Foo_MatName_albedo.png`, etc.
///
/// Returns the number of materials exported.
fn export_materials(
    mesh_path: &Path,
    materials: &[ImportedMaterial],
) -> Result<usize, Box<dyn std::error::Error>> {
    let stem = mesh_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("model");
    let parent = mesh_path.parent().unwrap_or(Path::new("."));

    let mut count = 0;
    for mat in materials {
        // Sanitize material name for use as a filename
        let safe_name = sanitize_filename(&mat.name);
        let prefix = format!("{}_{}", stem, safe_name);

        // Export texture images as PNGs
        let albedo_file = save_material_texture(parent, &prefix, "albedo", &mat.albedo)?;
        let normal_file = save_material_texture(parent, &prefix, "normal", &mat.normal)?;
        let mr_file = save_material_texture(
            parent,
            &prefix,
            "metallic_roughness",
            &mat.metallic_roughness,
        )?;
        let ao_file = save_material_texture(parent, &prefix, "ao", &mat.ao)?;

        // Write .material (RON contents; extension is the type discriminator)
        let def = MaterialDefinition {
            name: mat.name.clone(),
            base_color_factor: mat.base_color_factor,
            metallic_factor: mat.metallic_factor,
            roughness_factor: mat.roughness_factor,
            emissive_factor: mat.emissive_factor,
            albedo_texture: albedo_file,
            normal_texture: normal_file,
            metallic_roughness_texture: mr_file,
            ao_texture: ao_file,
        };

        let ron_path = parent.join(format!("{}.material", prefix));
        let ron_text = ron::ser::to_string_pretty(&def, ron::ser::PrettyConfig::default())?;
        crate::engine::utils::atomic_file::atomic_write(&ron_path, ron_text)?;
        count += 1;
    }

    Ok(count)
}

/// Save a material texture as a PNG file. Returns the filename (not full path)
/// or empty string if no texture.
fn save_material_texture(
    dir: &Path,
    prefix: &str,
    slot: &str,
    texture: &Option<image::RgbaImage>,
) -> Result<String, Box<dyn std::error::Error>> {
    match texture {
        Some(img) => {
            let filename = format!("{}_{}.png", prefix, slot);
            let path = dir.join(&filename);
            img.save(&path)?;
            Ok(filename)
        }
        None => Ok(String::new()),
    }
}

/// Replace characters that are invalid in filenames.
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

/// Load animation clips from a `.anim` binary file on disk.
pub fn load_anim_binary(
    path: &Path,
) -> Result<(Vec<String>, Vec<RawAnimationClip>), Box<dyn std::error::Error>> {
    let sidecar = || parse_sidecar(std::fs::read_to_string(path.with_extension("mesh.ron")));
    clips_with_sidecar(&std::fs::read(path)?, sidecar)
}

/// Load animation clips from a `.anim` file by its content-relative path.
pub fn read_anim(
    files: &AssetFiles,
    relative: &str,
) -> Result<(Vec<String>, Vec<RawAnimationClip>), Box<dyn std::error::Error>> {
    let data = files.read_bytes(relative)?;
    clips_with_sidecar(&data, || read_mesh_sidecar(files, relative))
}

fn clips_with_sidecar(
    data: &[u8],
    sidecar: impl FnOnce() -> Sidecar,
) -> Result<(Vec<String>, Vec<RawAnimationClip>), Box<dyn std::error::Error>> {
    let (bone_names, mut clips) = load_anim_binary_from_bytes(data)?;
    // Only v1 clips can be from that time. Later ones may have been imported on
    // their own, next to such a mesh.
    if read_u32(data, 4) == 1 && was_converted_twice(sidecar()?) {
        for clip in &mut clips {
            clip.change_basis(FROM_Z_UP_READ_AS_Y_UP.transpose());
        }
    }
    Ok((bone_names, clips))
}

/// Load animation clips from in-memory `.anim` binary data.
pub fn load_anim_binary_from_bytes(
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
// Sidecar (.mesh.ron)
// ──────────────────────────────────────────────────────────────

/// Write import metadata sidecar alongside the `.mesh` binary.
pub fn write_mesh_sidecar(mesh_path: &Path, meta: &MeshImportMeta) -> io::Result<()> {
    let sidecar_path = mesh_path.with_extension("mesh.ron");
    let ron_str = ron::ser::to_string_pretty(meta, ron::ser::PrettyConfig::default())
        .map_err(io::Error::other)?;
    atomic_write(&sidecar_path, ron_str)
}

/// Read import metadata sidecar for a `.mesh` file, or the `.anim` beside it.
pub fn load_mesh_sidecar(mesh_path: &Path) -> Result<MeshImportMeta, Box<dyn std::error::Error>> {
    let sidecar_path = mesh_path.with_extension("mesh.ron");
    Ok(ron::from_str(&std::fs::read_to_string(sidecar_path)?)?)
}

/// [`load_mesh_sidecar`] by the content-relative path of the `.mesh` or `.anim`.
/// `None` if there is no such file.
pub fn read_mesh_sidecar(files: &AssetFiles, relative: &str) -> Sidecar {
    let sidecar = Path::new(relative).with_extension("mesh.ron");
    let sidecar = sidecar.to_string_lossy();
    // Asked first, for a file that is read and missing is a fault of the pak.
    if !files.exists(&sidecar) {
        return Ok(None);
    }
    parse_sidecar(files.read_string(&sidecar))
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

/// Simple CRC32 hash for source change detection.
fn crc32_hash(data: &[u8]) -> u32 {
    let mut hash: u32 = 0xFFFFFFFF;
    for &byte in data {
        hash ^= byte as u32;
        for _ in 0..8 {
            if hash & 1 != 0 {
                hash = (hash >> 1) ^ 0xEDB88320;
            } else {
                hash >>= 1;
            }
        }
    }
    !hash
}

// ──────────────────────────────────────────────────────────────
// Tests
// ──────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::super::model_loader::read_model;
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
            textures: Vec::new(),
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

        let temp_dir = std::env::temp_dir().join("rust_engine_test_mesh");
        let _ = std::fs::create_dir_all(&temp_dir);
        let mesh_path = temp_dir.join("test.mesh");

        write_mesh_binary(&mesh_path, &original).expect("write failed");
        let loaded = load_mesh_binary(&mesh_path).expect("load failed");

        let _ = std::fs::remove_file(&mesh_path);
        let _ = std::fs::remove_dir(&temp_dir);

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
    fn roundtrip_mesh_with_bones() {
        let original = make_test_model_with_skeleton();

        let temp_dir = std::env::temp_dir().join("rust_engine_test_mesh_v2");
        let _ = std::fs::create_dir_all(&temp_dir);
        let mesh_path = temp_dir.join("test_v2.mesh");

        write_mesh_binary(&mesh_path, &original).expect("write failed");
        let loaded = load_mesh_binary(&mesh_path).expect("load failed");

        let _ = std::fs::remove_file(&mesh_path);
        let _ = std::fs::remove_dir(&temp_dir);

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

    #[test]
    fn roundtrip_mesh_from_bytes() {
        let original = make_test_model();

        let temp_dir = std::env::temp_dir().join("rust_engine_test_mesh2");
        let _ = std::fs::create_dir_all(&temp_dir);
        let mesh_path = temp_dir.join("test2.mesh");

        write_mesh_binary(&mesh_path, &original).expect("write failed");
        let data = std::fs::read(&mesh_path).expect("read failed");
        let loaded = load_mesh_binary_from_bytes(&data, "test2.mesh").expect("parse failed");

        let _ = std::fs::remove_file(&mesh_path);
        let _ = std::fs::remove_dir(&temp_dir);

        assert_eq!(loaded.meshes.len(), 1);
        assert_eq!(loaded.meshes[0].vertices.len(), 3);
        assert_eq!(loaded.name, "test2");
    }

    /// What `write` puts into a file, with `version` in its header.
    fn file_of_version(
        name: &str,
        version: u32,
        write: impl Fn(&Path) -> io::Result<()>,
    ) -> Vec<u8> {
        let dir = std::env::temp_dir().join(format!("rust_engine_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let path = dir.join(name);
        write(&path).expect("write failed");
        let mut data = std::fs::read(&path).expect("read failed");
        std::fs::remove_dir_all(&dir).expect("removed");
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
        let data = file_of_version("v2.mesh", 2, |path| write_mesh_binary(path, &y_up));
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
        let data = file_of_version("v3.mesh", 3, |path| write_mesh_binary(path, &y_up));
        let loaded = load_mesh_binary_from_bytes(&data, "v3.mesh").expect("loads");
        assert_eq!(loaded.meshes[0].vertices[1].position, [1.0, 2.0, -3.0]);
    }

    /// A folder with an old mesh in it, which `sidecar` says was imported with Z up.
    fn old_import(test: &str, sidecar: &str) -> AssetFiles {
        let dir = std::env::temp_dir().join(format!("crusty_{test}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("models")).expect("a folder");
        let model = make_test_model_with_skeleton();
        let mesh = file_of_version(&format!("{test}.mesh"), 2, |p| write_mesh_binary(p, &model));
        std::fs::write(dir.join("models/old.mesh"), mesh).expect("written");
        std::fs::write(dir.join("models/old.mesh.ron"), sidecar).expect("written");
        AssetFiles::in_folder(dir)
    }

    /// The cells of a streamed world and the bones of an animation come this way
    /// too, and the source need not be there.
    #[test]
    fn a_model_is_its_native_mesh_with_the_correction() {
        let meta = MeshImportMeta {
            source: "old.fbx".into(),
            settings: MeshImportSettings {
                up_axis: UpAxis::ZUp,
                ..Default::default()
            },
            source_hash: 0,
            material_slots: vec![],
        };
        let files = old_import("native", &ron::to_string(&meta).expect("written"));
        let model = read_model(&files, "models/old.fbx").expect("its .mesh");
        assert_eq!(model.bones.len(), 2);

        let sidecar = files
            .folder()
            .expect("a folder")
            .join("models/old.mesh.ron");
        std::fs::remove_file(&sidecar).expect("removed");
        let plain = read_model(&files, "models\\old.mesh").expect("needs no sidecar");
        let up = |model: &Model| model.meshes[0].vertices[1].normal;
        assert_ne!(up(&model), up(&plain), "the correction did nothing");

        // One that is there and broken is not one that is missing.
        std::fs::write(&sidecar, "(source: ").expect("written");
        let Err(refused) = read_model(&files, "models/old.fbx") else {
            panic!("a broken sidecar is an error");
        };
        assert!(refused.to_string().contains(".mesh.ron"), "{refused}");
        std::fs::remove_dir_all(files.folder().expect("a folder")).expect("removed");
    }

    #[test]
    fn a_slot_names_a_material_beside_the_mesh_or_below_content() {
        let files = old_import("slots", "");
        let folder = files.folder().expect("a folder");
        let write = |path: &str| std::fs::write(folder.join(path), "").expect(path);
        write("models/skin.material");
        let material = |path: &str, mesh: &str| {
            let slot = MaterialSlot {
                name: String::new(),
                material_path: path.into(),
            };
            slot.material_in(&files, mesh)
        };
        for mesh in ["models/old.mesh", "models\\old.mesh"] {
            for path in ["skin.material", "models\\skin.material"] {
                assert_eq!(material(path, mesh), "models/skin.material", "{path}");
            }
            assert_eq!(material("gone.material", mesh), "models/gone.material");
            assert_eq!(material("", mesh), "");
        }
        assert_eq!(material("a.material", "old.mesh"), "a.material");
        std::fs::remove_dir_all(folder).expect("removed");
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
        let data = file_of_version("v2.anim", 2, |path| write_anim_binary(path, &clips, &[]));
        let (_, loaded) = load_anim_binary_from_bytes(&data).expect("loads");

        let channel = &loaded[0].channels[0];
        assert_eq!(channel.position_keys[0].1, Vec3::new(3.0, 1.0, 2.0));
        assert_eq!(channel.scale_keys[0].1, Vec3::new(3.0, 1.0, 2.0));
        let turned = channel.rotation_keys[0].1 * Vec3::X;
        assert!((turned - Vec3::NEG_Y).length() < 1e-6, "{turned}");
    }

    /// A file with Z up and Y to the front, in a format that has no word for it.
    #[test]
    fn the_z_up_setting_puts_a_model_on_its_feet() {
        let obj = "v 1 0 0\nv 0 1 0\nv 0 0 1\nf 1 2 3\n";
        let mut model = super::super::model_loader::load_model_from_bytes(obj.as_bytes(), "a.obj")
            .expect("loads");
        let at = |model: &Model| -> Vec<Vec3> {
            let vertices = &model.meshes[0].vertices;
            vertices.iter().map(|v| v.position.into()).collect()
        };
        // Without the setting: X right, Y up, Z to the back.
        assert_eq!(at(&model), [Vec3::Y, Vec3::Z, Vec3::NEG_X]);

        let settings = MeshImportSettings {
            up_axis: UpAxis::ZUp,
            ..Default::default()
        };
        apply_import_settings(&mut model, &settings);
        assert_eq!(at(&model), [Vec3::Y, Vec3::X, Vec3::Z]);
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

        let temp_dir = std::env::temp_dir().join("rust_engine_test_anim");
        let _ = std::fs::create_dir_all(&temp_dir);
        let anim_path = temp_dir.join("test.anim");

        write_anim_binary(&anim_path, &clips, &bone_names).expect("write failed");
        let (loaded_names, loaded_clips) = load_anim_binary(&anim_path).expect("load failed");

        let _ = std::fs::remove_file(&anim_path);
        let _ = std::fs::remove_dir(&temp_dir);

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
        let temp_dir = std::env::temp_dir().join("rust_engine_test_anim_v1");
        let _ = std::fs::create_dir_all(&temp_dir);
        let anim_path = temp_dir.join("v1.anim");
        write_anim_binary(&anim_path, &clips, &[]).expect("write failed");

        // Rewrite the header's version to 1 and drop the (empty) marker
        // section — exactly what a pre-Task-41 file looks like.
        let mut data = std::fs::read(&anim_path).expect("read failed");
        data[4..8].copy_from_slice(&1u32.to_le_bytes());
        data.truncate(data.len() - 4);
        let (_, loaded) = load_anim_binary_from_bytes(&data).expect("v1 loads");

        let _ = std::fs::remove_file(&anim_path);
        let _ = std::fs::remove_dir(&temp_dir);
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
    fn crc32_deterministic() {
        let data = b"hello world";
        let h1 = crc32_hash(data);
        let h2 = crc32_hash(data);
        assert_eq!(h1, h2);
        assert_ne!(h1, 0);
    }

    /// Task 41.6 D6: an animation-only import of a rigged FBX leaves exactly
    /// one file behind — the `.anim` — and keeps hand-authored markers
    /// across a re-import. Requires content/Defeated.fbx (Mixamo character).
    #[test]
    fn animation_only_import_writes_only_the_anim() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("content/Defeated.fbx");
        if !source.exists() {
            eprintln!("Skipping test: {} not found", source.display());
            return;
        }
        let temp_dir = std::env::temp_dir().join("rust_engine_test_anim_only");
        let _ = std::fs::remove_dir_all(&temp_dir);
        std::fs::create_dir_all(&temp_dir).unwrap();
        let out = temp_dir.join("Defeated.anim");
        let settings = MeshImportSettings {
            scale: 0.01,
            animation_only: true,
            ..Default::default()
        };

        let result = import_model_to_mesh(&source, &out, &settings).expect("imports");
        assert!(result.anim_written && !result.mesh_written);
        assert_eq!(result.material_count, 0);
        assert!(result.anim_clip_count >= 1 && result.bone_count > 0);
        let written: Vec<String> = std::fs::read_dir(&temp_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(written, vec!["Defeated.anim".to_string()], "only the .anim");

        // Markers survive a re-import (carried by clip name), and the
        // position keys carry the import scale.
        let (names, mut clips) = load_anim_binary(&out).expect("loads");
        assert_eq!(names.len(), result.bone_count);
        clips[0].events.push(AnimEventMarker {
            time_seconds: 0.1,
            name: "foot_l_down".into(),
        });
        write_anim_binary(&out, &clips, &names).unwrap();
        import_model_to_mesh(&source, &out, &settings).expect("re-imports");
        let (_, again) = load_anim_binary(&out).expect("reloads");
        assert_eq!(again[0].events, clips[0].events, "markers carried over");
        let _ = std::fs::remove_dir_all(&temp_dir);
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
