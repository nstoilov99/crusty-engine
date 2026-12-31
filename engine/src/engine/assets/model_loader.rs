use super::asset_source::AssetFiles;
use super::mesh_import::load_mesh_binary_from_bytes;
use super::mesh_levels::MeshLevels;
use crate::engine::math::axes::swaps_axes;
#[cfg(feature = "asset-disk")]
use crate::engine::math::axes::FROM_Y_UP;
use crate::engine::rendering::rendering_3d::Vertex3D;
use glam::{Mat3, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
#[cfg(feature = "asset-disk")]
use std::path::Path;

// ──────────────────────────────────────────────────────────────
// Shared data types
// ──────────────────────────────────────────────────────────────

/// Per-vertex bone weights for skeletal animation.
#[derive(Debug, Clone)]
pub struct VertexBoneData {
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

/// A single bone in a skeleton hierarchy.
#[derive(Debug, Clone)]
pub struct BoneData {
    /// Human-readable bone name (e.g. "mixamorig:Hips").
    pub name: String,
    /// Index of the parent bone in `Model::bones`, or `None` for root bones.
    pub parent_index: Option<usize>,
    /// Inverse bind matrix — transforms from model space to bone-local space.
    pub inverse_bind_matrix: Mat4,
}

/// A single channel of animation targeting one bone.
#[derive(Debug, Clone)]
pub struct AnimationChannel {
    /// Index into `Model::bones`.
    pub bone_index: usize,
    /// Position keyframes: (time_seconds, translation).
    pub position_keys: Vec<(f32, Vec3)>,
    /// Rotation keyframes: (time_seconds, rotation).
    pub rotation_keys: Vec<(f32, Quat)>,
    /// Scale keyframes: (time_seconds, scale).
    pub scale_keys: Vec<(f32, Vec3)>,
}

/// An anim event marker (notify) on a clip's timeline: a name at a time that
/// fires an engine-level event when playback crosses it — footsteps and hit
/// frames line up with the animation (Task 41; CONTEXT.md ▸ Anim event).
/// Authored as a minimal list on the clip asset, not by import.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimEventMarker {
    /// Time on the clip's local timeline, in `[0, duration_seconds]`.
    pub time_seconds: f32,
    /// The event's name — gameplay's key ("footstep", "hit").
    pub name: String,
}

/// A raw animation clip extracted from a source file (one per anim stack).
#[derive(Debug, Clone)]
pub struct RawAnimationClip {
    /// Clip name (e.g. "Take 001", "Idle", "Walk").
    pub name: String,
    /// Total duration in seconds.
    pub duration_seconds: f32,
    /// Per-bone animation channels.
    pub channels: Vec<AnimationChannel>,
    /// Anim event markers, hand-authored on the asset (import writes none).
    pub events: Vec<AnimEventMarker>,
}

/// Format-agnostic imported material — source of truth for material data.
#[derive(Debug, Clone)]
pub struct ImportedMaterial {
    /// Human-readable name (from file or generated).
    pub name: String,
    /// Base color factor (linear RGBA multiply).
    pub base_color_factor: [f32; 4],
    /// Metallic factor [0..1].
    pub metallic_factor: f32,
    /// Roughness factor [0..1].
    pub roughness_factor: f32,
    /// Emissive factor (linear RGB).
    pub emissive_factor: [f32; 3],
}

/// The pictures of a material, for its `.material` file. A model does not have them.
#[cfg(feature = "asset-disk")]
#[derive(Debug, Default)]
pub struct MaterialPictures {
    pub albedo: Option<image::RgbaImage>,
    /// Of directions relative to the surface.
    pub normal: Option<image::RgbaImage>,
    /// Roughness in green, metallic in blue.
    pub metallic_roughness: Option<image::RgbaImage>,
    /// Ambient occlusion, in red.
    pub ao: Option<image::RgbaImage>,
}

/// The other files that a source names, by their paths from its folder.
#[cfg(feature = "asset-disk")]
#[derive(Debug, Default)]
pub(super) struct NamedFiles {
    /// Those that its mesh and its clips are made of.
    pub model: Vec<String>,
    /// Read only when the source is added, for its `.material` files.
    pub pictures: Vec<String>,
}

impl Default for ImportedMaterial {
    fn default() -> Self {
        Self {
            name: String::from("Default"),
            base_color_factor: [1.0, 1.0, 1.0, 1.0],
            metallic_factor: 0.0,
            roughness_factor: 0.5,
            emissive_factor: [0.0, 0.0, 0.0],
        }
    }
}

impl RawAnimationClip {
    /// [`Model::change_basis`] for the keyframes.
    pub(crate) fn change_basis(&mut self, basis: Mat3) {
        debug_assert!(swaps_axes(basis), "{basis}");
        // A mirrored frame turns the other way.
        let turn = basis.determinant();
        let size = basis.abs();
        for channel in &mut self.channels {
            for (_, position) in &mut channel.position_keys {
                *position = basis * *position;
            }
            for (_, rotation) in &mut channel.rotation_keys {
                let axis = basis * rotation.xyz() * turn;
                *rotation = Quat::from_xyzw(axis.x, axis.y, axis.z, rotation.w);
            }
            for (_, scale) in &mut channel.scale_keys {
                *scale = size * *scale;
            }
        }
    }
}

/// Represents a loaded mesh with vertex and index data, in the game's axes
/// (X forward, Y right, Z up).
#[derive(Debug)]
pub struct LoadedMesh {
    pub vertices: Vec<Vertex3D>,
    pub indices: Vec<u32>,
    pub material_index: Option<usize>,
    /// Bounding sphere center in local/model space
    pub center: Vec3,
    /// Bounding sphere radius
    pub radius: f32,
    /// Local-space axis-aligned bounding box (computed once at load time).
    pub aabb_min: Vec3,
    pub aabb_max: Vec3,
    /// Per-vertex skinning data (None for static meshes).
    pub skinning: Option<Vec<VertexBoneData>>,
    /// Coarser levels, if they were made: a `.mesh` has them, a source does not.
    pub levels: Option<MeshLevels>,
}

/// Represents a complete 3D model with all its meshes
#[derive(Debug)]
pub struct Model {
    pub meshes: Vec<LoadedMesh>,
    pub name: String,
    /// Format-agnostic materials (source of truth).
    pub materials: Vec<ImportedMaterial>,
    /// Skeleton bone hierarchy (empty for static meshes).
    pub bones: Vec<BoneData>,
    /// Animation clips extracted from the source file (empty for static meshes).
    pub animations: Vec<RawAnimationClip>,
}

impl Model {
    pub fn new(name: String) -> Self {
        Self {
            meshes: Vec::new(),
            name,
            materials: Vec::new(),
            bones: Vec::new(),
            animations: Vec::new(),
        }
    }

    /// Moves everything in the model to other axes. `basis` must only swap and
    /// mirror axes ([`swaps_axes`]). No digit is lost then.
    ///
    /// The order of the indices stays: a mirrored mesh in a mirrored world
    /// looks the same on screen, with the same faces to the front.
    pub(crate) fn change_basis(&mut self, basis: Mat3) {
        debug_assert!(swaps_axes(basis), "{basis}");
        for mesh in &mut self.meshes {
            change_vertex_basis(&mut mesh.vertices, basis);
            mesh.center = basis * mesh.center;
            let (a, b) = (basis * mesh.aabb_min, basis * mesh.aabb_max);
            (mesh.aabb_min, mesh.aabb_max) = (a.min(b), a.max(b));
        }
        let (to, from) = (Mat4::from_mat3(basis), Mat4::from_mat3(basis.transpose()));
        for bone in &mut self.bones {
            bone.inverse_bind_matrix = to * bone.inverse_bind_matrix * from;
        }
        for clip in &mut self.animations {
            clip.change_basis(basis);
        }
    }
}

// ──────────────────────────────────────────────────────────────
// Shared utilities (used by the readers of the formats)
// ──────────────────────────────────────────────────────────────

/// Compute bounding sphere for a set of vertices
#[cfg(feature = "asset-disk")]
pub(crate) fn compute_bounding_sphere(vertices: &[Vertex3D]) -> (Vec3, f32) {
    if vertices.is_empty() {
        return (Vec3::ZERO, 0.0);
    }

    // Compute center as average of all positions
    let sum: Vec3 = vertices
        .iter()
        .map(|v| Vec3::new(v.position[0], v.position[1], v.position[2]))
        .sum();
    let center = sum / vertices.len() as f32;

    // Compute radius as max distance from center
    let radius = vertices
        .iter()
        .map(|v| {
            let pos = Vec3::new(v.position[0], v.position[1], v.position[2]);
            (pos - center).length()
        })
        .fold(0.0f32, f32::max);

    (center, radius)
}

/// Calculates tangent vectors for a mesh using vertex positions, normals, UVs, and indices.
/// Includes zero-determinant guard for degenerate triangles.
#[cfg(feature = "asset-disk")]
pub(crate) fn calculate_tangents(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
) -> Vec<[f32; 4]> {
    let vertex_count = positions.len();
    let mut tangents = vec![[0.0f32; 3]; vertex_count];
    let mut bitangents = vec![[0.0f32; 3]; vertex_count];

    // Calculate tangents per triangle
    for i in (0..indices.len()).step_by(3) {
        let i0 = indices[i] as usize;
        let i1 = indices[i + 1] as usize;
        let i2 = indices[i + 2] as usize;

        let pos0 = positions[i0];
        let pos1 = positions[i1];
        let pos2 = positions[i2];

        let uv0 = uvs[i0];
        let uv1 = uvs[i1];
        let uv2 = uvs[i2];

        // Calculate edge vectors
        let edge1 = [pos1[0] - pos0[0], pos1[1] - pos0[1], pos1[2] - pos0[2]];
        let edge2 = [pos2[0] - pos0[0], pos2[1] - pos0[1], pos2[2] - pos0[2]];

        let delta_uv1 = [uv1[0] - uv0[0], uv1[1] - uv0[1]];
        let delta_uv2 = [uv2[0] - uv0[0], uv2[1] - uv0[1]];

        // Calculate tangent and bitangent
        let det = delta_uv1[0] * delta_uv2[1] - delta_uv2[0] * delta_uv1[1];
        if det.abs() < 1e-8 {
            continue; // skip degenerate triangle
        }
        let f = 1.0 / det;

        let tangent = [
            f * (delta_uv2[1] * edge1[0] - delta_uv1[1] * edge2[0]),
            f * (delta_uv2[1] * edge1[1] - delta_uv1[1] * edge2[1]),
            f * (delta_uv2[1] * edge1[2] - delta_uv1[1] * edge2[2]),
        ];

        let bitangent = [
            f * (-delta_uv2[0] * edge1[0] + delta_uv1[0] * edge2[0]),
            f * (-delta_uv2[0] * edge1[1] + delta_uv1[0] * edge2[1]),
            f * (-delta_uv2[0] * edge1[2] + delta_uv1[0] * edge2[2]),
        ];

        // Accumulate tangents/bitangents for each vertex of the triangle
        for &idx in &[i0, i1, i2] {
            tangents[idx][0] += tangent[0];
            tangents[idx][1] += tangent[1];
            tangents[idx][2] += tangent[2];

            bitangents[idx][0] += bitangent[0];
            bitangents[idx][1] += bitangent[1];
            bitangents[idx][2] += bitangent[2];
        }
    }

    // Orthogonalize and normalize tangents using Gram-Schmidt
    let mut result = Vec::with_capacity(vertex_count);
    for i in 0..vertex_count {
        let n = normals[i];
        let t = tangents[i];
        let b = bitangents[i];

        // Gram-Schmidt orthogonalize: t' = normalize(t - n * dot(n, t))
        let dot_nt = n[0] * t[0] + n[1] * t[1] + n[2] * t[2];
        let t_orth = [
            t[0] - n[0] * dot_nt,
            t[1] - n[1] * dot_nt,
            t[2] - n[2] * dot_nt,
        ];

        // Normalize
        let len = (t_orth[0] * t_orth[0] + t_orth[1] * t_orth[1] + t_orth[2] * t_orth[2]).sqrt();
        let t_norm = if len > 0.0001 {
            [t_orth[0] / len, t_orth[1] / len, t_orth[2] / len]
        } else {
            [1.0, 0.0, 0.0] // Fallback tangent
        };

        // Calculate handedness (cross(n, t) dot b)
        let cross = [
            n[1] * t_norm[2] - n[2] * t_norm[1],
            n[2] * t_norm[0] - n[0] * t_norm[2],
            n[0] * t_norm[1] - n[1] * t_norm[0],
        ];
        let handedness = if cross[0] * b[0] + cross[1] * b[1] + cross[2] * b[2] < 0.0 {
            -1.0
        } else {
            1.0
        };

        result.push([t_norm[0], t_norm[1], t_norm[2], handedness]);
    }

    result
}

/// Safe tangent calculation that returns fallback [1,0,0,1] tangents when all UVs are [0,0].
#[cfg(feature = "asset-disk")]
pub(crate) fn calculate_tangents_safe(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
) -> Vec<[f32; 4]> {
    // If all UVs are zero, tangent calculation is meaningless — return fallback
    let all_zero = uvs.iter().all(|uv| uv[0] == 0.0 && uv[1] == 0.0);
    if all_zero {
        return vec![[1.0, 0.0, 0.0, 1.0]; positions.len()];
    }
    calculate_tangents(positions, normals, uvs, indices)
}

/// Generate flat normals from triangle positions and indices.
/// Each triangle gets a single face normal assigned to all three vertices.
#[cfg(feature = "asset-disk")]
pub(crate) fn generate_flat_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut normals = vec![[0.0f32; 3]; positions.len()];

    for i in (0..indices.len()).step_by(3) {
        let i0 = indices[i] as usize;
        let i1 = indices[i + 1] as usize;
        let i2 = indices[i + 2] as usize;

        let p0 = Vec3::from(positions[i0]);
        let p1 = Vec3::from(positions[i1]);
        let p2 = Vec3::from(positions[i2]);

        let edge1 = p1 - p0;
        let edge2 = p2 - p0;
        let face_normal = edge1.cross(edge2);
        let n = if face_normal.length_squared() > 1e-12 {
            face_normal.normalize()
        } else {
            Vec3::Y // degenerate triangle fallback
        };

        for &idx in &[i0, i1, i2] {
            normals[idx][0] += n.x;
            normals[idx][1] += n.y;
            normals[idx][2] += n.z;
        }
    }

    // Normalize accumulated normals
    for n in &mut normals {
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 1e-8 {
            n[0] /= len;
            n[1] /= len;
            n[2] /= len;
        } else {
            *n = [0.0, 1.0, 0.0];
        }
    }

    normals
}

/// [`Model::change_basis`] for vertices alone, with the same demand on `basis`.
pub(crate) fn change_vertex_basis(vertices: &mut [Vertex3D], basis: Mat3) {
    debug_assert!(swaps_axes(basis), "{basis}");
    let handedness = basis.determinant();
    for v in vertices {
        v.position = (basis * Vec3::from(v.position)).into();
        v.normal = (basis * Vec3::from(v.normal)).into();
        let [x, y, z, w] = v.tangent;
        let tangent = basis * Vec3::new(x, y, z);
        v.tangent = tangent.extend(w * handedness).into();
    }
}

// ──────────────────────────────────────────────────────────────
// Format dispatch — single source of truth
// ──────────────────────────────────────────────────────────────

/// Reads a source file, whatever its format. Whatever its axes are, the model comes
/// back in the game's.
#[cfg(feature = "asset-disk")]
pub fn load_model(source: &Path) -> Result<Model, Box<dyn std::error::Error>> {
    Ok(load(source, false)?.0)
}

/// The same with the pictures of its materials, one [`MaterialPictures`] for each, which
/// take long to decode. The list is empty for the formats that the engine does not take
/// pictures from.
#[cfg(feature = "asset-disk")]
pub(super) fn load_model_with_pictures(
    source: &Path,
) -> Result<(Model, Vec<MaterialPictures>), Box<dyn std::error::Error>> {
    load(source, true)
}

#[cfg(feature = "asset-disk")]
fn load(
    source: &Path,
    with_pictures: bool,
) -> Result<(Model, Vec<MaterialPictures>), Box<dyn std::error::Error>> {
    let extension = source.extension().unwrap_or_default().to_string_lossy();
    let none = Vec::new();
    let (mut model, pictures) = match extension.to_ascii_lowercase().as_str() {
        "gltf" | "glb" => super::model_loader_gltf::load_model_gltf(source, with_pictures),
        "obj" => super::model_loader_obj::load_model_obj(source).map(|model| (model, none)),
        "fbx" => super::model_loader_fbx::load_model_fbx(source).map(|model| (model, none)),
        extension => Err(format!("Unsupported model format: .{extension}").into()),
    }?;
    model.name = source
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into();
    model.change_basis(FROM_Y_UP);
    Ok((model, pictures))
}

/// The model of an asset, by its path below the content folder: of a `.mesh`, or
/// of a source, which is imported for it.
pub fn read_model(files: &AssetFiles, relative: &str) -> Result<Model, Box<dyn std::error::Error>> {
    let bytes = super::import::read(files, relative)?;
    load_mesh_binary_from_bytes(&bytes, relative).map_err(|e| format!("'{relative}': {e}").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A posed vertex and its bitangent come out the same, whether the pose is
    /// applied before or after the change of axes.
    #[test]
    fn a_change_of_axes_keeps_the_pose_and_the_bitangent() {
        let turn = Quat::from_euler(glam::EulerRot::XYZ, 0.3, -0.7, 1.1);
        let bind = Mat4::from_rotation_translation(turn, Vec3::new(0.2, 1.0, -0.4));
        let (position, normal) = (Vec3::new(1.0, 2.0, -3.0), Vec3::Y);
        let tangent = Vec3::X;
        let mut model = Model::new("one bone".into());
        model.meshes.push(LoadedMesh {
            vertices: vec![Vertex3D {
                position: position.into(),
                normal: normal.into(),
                tangent: tangent.extend(1.0).into(),
                ..Default::default()
            }],
            indices: vec![0],
            material_index: None,
            center: position,
            radius: 0.0,
            aabb_min: position,
            aabb_max: position,
            skinning: None,
            levels: None,
        });
        model.bones.push(BoneData {
            name: "bone".into(),
            parent_index: None,
            inverse_bind_matrix: bind.inverse(),
        });
        let (move_, scale) = (Vec3::new(-1.0, 0.5, 2.0), Vec3::new(1.0, 2.0, 0.5));
        model.animations.push(RawAnimationClip {
            name: "pose".into(),
            duration_seconds: 0.0,
            channels: vec![AnimationChannel {
                bone_index: 0,
                position_keys: vec![(0.0, move_)],
                rotation_keys: vec![(0.0, turn)],
                scale_keys: vec![(0.0, scale)],
            }],
            events: vec![],
        });
        let posed = |model: &Model| {
            let channel = &model.animations[0].channels[0];
            let pose = Mat4::from_scale_rotation_translation(
                channel.scale_keys[0].1,
                channel.rotation_keys[0].1,
                channel.position_keys[0].1,
            );
            let vertex = &model.meshes[0].vertices[0];
            (pose * model.bones[0].inverse_bind_matrix).transform_point3(vertex.position.into())
        };

        let before = posed(&model);
        model.change_basis(FROM_Y_UP);
        let after = posed(&model);
        assert!((after - FROM_Y_UP * before).length() < 1e-5, "{after}");

        let vertex = &model.meshes[0].vertices[0];
        let [x, y, z, w] = vertex.tangent;
        let bitangent = Vec3::from(vertex.normal).cross(Vec3::new(x, y, z)) * w;
        assert_eq!(bitangent, FROM_Y_UP * normal.cross(tangent));
    }
}
