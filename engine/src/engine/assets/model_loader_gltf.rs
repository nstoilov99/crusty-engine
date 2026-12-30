use crate::engine::rendering::rendering_3d::Vertex3D;
use glam::{Mat4, Quat, Vec3};
use gltf::accessor::{DataType, Dimensions};
use gltf::animation::Property;
use gltf::Semantic;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use super::model_loader::{
    calculate_tangents_safe, compute_bounding_sphere, AnimationChannel, BoneData, ImportedMaterial,
    LoadedMesh, Model, RawAnimationClip, VertexBoneData,
};

/// Reads a glTF or GLB file and the files that it names.
pub(super) fn load_model_gltf(source: &Path) -> Result<Model, Box<dyn std::error::Error>> {
    crate::profile_function!();
    load_bytes(&std::fs::read(source)?, source.parent())
}

/// `folder` is where the other files are that it names.
fn load_bytes(bytes: &[u8], folder: Option<&Path>) -> Result<Model, Box<dyn std::error::Error>> {
    let gltf::Gltf { document, blob } = parse(bytes)?;
    let buffers = gltf::import_buffers(&document, folder, blob)?;
    for image in document.images() {
        if let gltf::image::Source::View { view, .. } = image.source() {
            view_bytes(&view, &buffers)?;
        }
    }
    let images = gltf::import_images(&document, folder, &buffers)?;
    build_model(document, buffers, images)
}

// The `gltf` crate checks most indices in a file, and panics on much else that a file
// can have wrong. So that is looked at before the crate reads it: here down to
// `check_channel`. What the crate reads without a panic is checked where it is used.

/// Reads the JSON of a file, and refuses one whose buffers and images cannot be
/// asked for where they are.
fn parse(bytes: &[u8]) -> Result<gltf::Gltf, Box<dyn std::error::Error>> {
    const HEADER: u32 = 12;
    let length = bytes.get(8..12).and_then(|b| b.first_chunk());
    let is_short = length.is_some_and(|length| u32::from_le_bytes(*length) < HEADER);
    if bytes.starts_with(b"glTF") && is_short {
        return Err("the GLB header gives a length shorter than itself".into());
    }
    let gltf::Gltf { document, blob } = gltf::Gltf::from_slice_without_validation(bytes)?;
    // Its own check looks these up.
    let json = document.as_json();
    for primitive in json.meshes.iter().flat_map(|mesh| &mesh.primitives) {
        let mut accessors = primitive.attributes.values();
        if accessors.any(|accessor| accessor.value() >= json.accessors.len()) {
            return Err("a mesh names an accessor that is not there".into());
        }
    }
    let document = gltf::Document::from_json(document.into_json())?;
    let json = document.as_json();
    // And it leaves these out.
    for channel in json.animations.iter().flat_map(|clip| &clip.channels) {
        let is_known = matches!(
            channel.target.path,
            gltf::json::validation::Checked::Valid(_)
        );
        if channel.target.node.value() >= json.nodes.len() || !is_known {
            return Err("an animation moves something that is not there".into());
        }
    }
    for (i, image) in json.images.iter().enumerate() {
        if image.buffer_view.is_some() && image.mime_type.is_none() {
            return Err(format!("image {i} is in a buffer, and its type is not given").into());
        }
        if image.buffer_view.is_none() && image.uri.is_none() {
            return Err(format!("image {i} is nowhere").into());
        }
    }
    let uris = json.buffers.iter().filter_map(|buffer| buffer.uri.as_ref());
    let uris = uris.chain(json.images.iter().filter_map(|image| image.uri.as_ref()));
    for uri in uris.filter(|uri| !uri.contains(':')) {
        urlencoding::decode(uri).map_err(|e| format!("names '{uri}': {e}"))?;
    }
    Ok(gltf::Gltf { document, blob })
}

fn view_bytes<'b>(
    view: &gltf::buffer::View,
    buffers: &'b [gltf::buffer::Data],
) -> Result<&'b [u8], String> {
    let end = view.offset().checked_add(view.length());
    let buffer = buffers.get(view.buffer().index());
    end.and_then(|end| buffer?.get(view.offset()..end))
        .ok_or_else(|| format!("buffer view {} reaches past its buffer", view.index()))
}

/// How many elements an accessor may have without data. They are zeros then, as many
/// as the file says, so nothing else keeps a small file from filling the memory.
const MOST_ZEROS: usize = 1 << 24;

/// Whether the accessor can be read as one of these types.
fn check_accessor(
    accessor: &gltf::Accessor,
    buffers: &[gltf::buffer::Data],
    types: &[DataType],
    dimensions: Dimensions,
) -> Result<(), String> {
    let refuse = |why: &str| Err(format!("accessor {} {why}", accessor.index()));
    let (kind, shape) = (accessor.data_type(), accessor.dimensions());
    if !types.contains(&kind) || shape != dimensions {
        return refuse(&format!(
            "holds {shape:?} of {kind:?}, which cannot be there"
        ));
    }
    let is_in = |view: gltf::buffer::View, offset: usize, count: usize, size: usize| {
        let stride = view.stride().unwrap_or(size);
        let end = count.checked_sub(1).and_then(|last| {
            last.checked_mul(stride)?
                .checked_add(offset)?
                .checked_add(size)
        });
        let length = view_bytes(&view, buffers)?.len();
        match stride >= size && end.is_some_and(|end| end <= length) {
            true => Ok(()),
            false => refuse("is empty, or reaches past its buffer view"),
        }
    };
    let (count, size) = (accessor.count(), accessor.size());
    match accessor.view() {
        Some(view) => is_in(view, accessor.offset(), count, size)?,
        None if count == 0 || count > MOST_ZEROS => {
            return refuse(&format!("has {count} elements without data"));
        }
        None => {}
    }
    if let Some(sparse) = accessor.sparse() {
        let (indices, values) = (sparse.indices(), sparse.values());
        let index_size = indices.index_type().size();
        is_in(indices.view(), indices.offset(), sparse.count(), index_size)?;
        is_in(values.view(), values.offset(), sparse.count(), size)?;
    }
    Ok(())
}

fn check_primitive(
    primitive: &gltf::Primitive,
    buffers: &[gltf::buffer::Data],
) -> Result<(), String> {
    use DataType::{F32, U16, U32, U8};
    use Dimensions::{Scalar, Vec2, Vec3, Vec4};
    let attributes: [(_, &[_], _); 6] = [
        (Semantic::Positions, &[F32], Vec3),
        (Semantic::Normals, &[F32], Vec3),
        (Semantic::Tangents, &[F32], Vec4),
        (Semantic::TexCoords(0), &[F32, U8, U16], Vec2),
        (Semantic::Joints(0), &[U8, U16], Vec4),
        (Semantic::Weights(0), &[F32, U8, U16], Vec4),
    ];
    for (semantic, types, dimensions) in attributes {
        if let Some(accessor) = primitive.get(&semantic) {
            check_accessor(&accessor, buffers, types, dimensions)?;
        }
    }
    match primitive.indices() {
        Some(accessor) => check_accessor(&accessor, buffers, &[U8, U16, U32], Scalar),
        None => Ok(()),
    }
}

fn check_channel(
    channel: &gltf::animation::Channel,
    buffers: &[gltf::buffer::Data],
) -> Result<(), String> {
    use DataType::{F32, I16, I8, U16, U8};
    let (types, dimensions): (&[_], _) = match channel.target().property() {
        Property::Translation | Property::Scale => (&[F32], Dimensions::Vec3),
        Property::Rotation => (&[F32, I8, U8, I16, U16], Dimensions::Vec4),
        Property::MorphTargetWeights => (&[F32, I8, U8, I16, U16], Dimensions::Scalar),
    };
    let sampler = channel.sampler();
    check_accessor(&sampler.input(), buffers, &[F32], Dimensions::Scalar)?;
    check_accessor(&sampler.output(), buffers, types, dimensions)
}

/// The files that a glTF names, by their paths from its folder.
pub(super) fn files_named_in(bytes: &[u8]) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let gltf::Gltf { document, .. } = parse(bytes)?;
    let buffers = document
        .buffers()
        .filter_map(|buffer| match buffer.source() {
            gltf::buffer::Source::Uri(uri) => Some(uri),
            gltf::buffer::Source::Bin => None,
        });
    let images = document.images().filter_map(|image| match image.source() {
        gltf::image::Source::Uri { uri, .. } => Some(uri),
        gltf::image::Source::View { .. } => None,
    });
    let named = buffers
        .chain(images)
        .filter(|uri| !uri.starts_with("data:"));
    let named = named.map(|uri| {
        // Decoded as the reader does it.
        let path = urlencoding::decode(uri)?.into_owned();
        match path.starts_with('/') || path.contains(':') {
            true => Err(format!("names '{path}', which is no path from its own folder").into()),
            false => Ok(path),
        }
    });
    named.collect()
}

fn build_model(
    document: gltf::Document,
    buffers: Vec<gltf::buffer::Data>,
    images: Vec<gltf::image::Data>,
) -> Result<Model, Box<dyn std::error::Error>> {
    let mut model = Model::new(String::new());

    // Extract all meshes
    {
        crate::profile_scope!("vertex_processing");
        for mesh in document.meshes() {
            for primitive in mesh.primitives() {
                // Only handle triangle meshes
                if primitive.mode() != gltf::mesh::Mode::Triangles {
                    continue;
                }

                // Extract mesh data
                match extract_mesh_from_primitive(&primitive, &buffers) {
                    Ok(loaded_mesh) => {
                        model.meshes.push(loaded_mesh);
                    }
                    Err(e) => {
                        eprintln!("Failed to extract mesh primitive: {}", e);
                    }
                }
            }
        }
    }

    // Extract textures from images
    crate::profile_scope!("texture_extraction");
    for image_data in images.iter() {
        // Convert to RgbaImage
        let rgba_image = match image_data.format {
            gltf::image::Format::R8G8B8A8 => image::RgbaImage::from_raw(
                image_data.width,
                image_data.height,
                image_data.pixels.clone(),
            )
            .ok_or("Failed to create RGBA image")?,
            gltf::image::Format::R8G8B8 => {
                // Convert RGB to RGBA
                let mut rgba_pixels = Vec::with_capacity(image_data.pixels.len() * 4 / 3);
                for chunk in image_data.pixels.chunks(3) {
                    rgba_pixels.push(chunk[0]); // R
                    rgba_pixels.push(chunk[1]); // G
                    rgba_pixels.push(chunk[2]); // B
                    rgba_pixels.push(255); // A
                }
                image::RgbaImage::from_raw(image_data.width, image_data.height, rgba_pixels)
                    .ok_or("Failed to create RGBA image from RGB")?
            }
            _ => {
                // Unsupported format, use default white texture
                image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 255, 255, 255]))
            }
        };

        model.textures.push(rgba_image);
    }

    // Extract materials (PBR factors + texture references from the already-decoded images)
    for material in document.materials() {
        let pbr = material.pbr_metallic_roughness();
        let base_color_factor = pbr.base_color_factor();
        let metallic_factor = pbr.metallic_factor();
        let roughness_factor = pbr.roughness_factor();
        let emissive_factor = material.emissive_factor();

        let albedo = pbr
            .base_color_texture()
            .and_then(|info| model.textures.get(info.texture().source().index()))
            .cloned();
        let normal = material
            .normal_texture()
            .and_then(|info| model.textures.get(info.texture().source().index()))
            .cloned();
        let metallic_roughness = pbr
            .metallic_roughness_texture()
            .and_then(|info| model.textures.get(info.texture().source().index()))
            .cloned();
        let ao = material
            .occlusion_texture()
            .and_then(|info| model.textures.get(info.texture().source().index()))
            .cloned();

        let name = material.name().unwrap_or("Unnamed").to_string();

        model.materials.push(ImportedMaterial {
            name,
            albedo,
            normal,
            metallic_roughness,
            ao,
            base_color_factor,
            metallic_factor,
            roughness_factor,
            emissive_factor,
        });
    }

    // Extract skeleton from first skin
    if let Some(skin) = document.skins().next() {
        extract_skeleton(&skin, &buffers, &document, &mut model)?;
    }

    // Extract animations
    let has_bones = !model.bones.is_empty();
    if has_bones {
        extract_animations(&document, &buffers, &mut model)?;
    }

    Ok(model)
}

/// Extract skeleton bones from a glTF skin.
fn extract_skeleton(
    skin: &gltf::Skin,
    buffers: &[gltf::buffer::Data],
    document: &gltf::Document,
    model: &mut Model,
) -> Result<(), String> {
    let joints: Vec<gltf::Node> = skin.joints().collect();
    if joints.is_empty() {
        return Ok(());
    }

    // Map glTF node index → bone index for parent lookups
    let mut node_to_bone: HashMap<usize, usize> = HashMap::new();
    for (bone_idx, joint) in joints.iter().enumerate() {
        node_to_bone.insert(joint.index(), bone_idx);
    }

    // Read inverse bind matrices (one per joint)
    let ibms: Vec<Mat4> = if let Some(accessor) = skin.inverse_bind_matrices() {
        check_accessor(&accessor, buffers, &[DataType::F32], Dimensions::Mat4)?;
        let reader = skin.reader(|buffer| Some(&buffers[buffer.index()]));
        let matrices = reader.read_inverse_bind_matrices();
        let matrices = matrices.ok_or("the bind matrices of the skin have no data")?;
        let matrices = matrices.take(joints.len());
        matrices.map(|m| Mat4::from_cols_array_2d(&m)).collect()
    } else {
        vec![Mat4::IDENTITY; joints.len()]
    };

    // Parents in the scenes. A list and not recursion: a file can nest its nodes
    // deeper than the stack goes, or in a circle.
    let mut node_parent: HashMap<usize, usize> = HashMap::new();
    let mut seen = HashSet::new();
    let mut open: Vec<gltf::Node> = document.scenes().flat_map(|scene| scene.nodes()).collect();
    while let Some(node) = open.pop() {
        if seen.insert(node.index()) {
            for child in node.children() {
                node_parent.insert(child.index(), node.index());
                open.push(child);
            }
        }
    }
    // What poses a skeleton follows the parents up to the root.
    let mut has_root = HashSet::new();
    for joint in &joints {
        let mut path = HashSet::new();
        let mut node = Some(joint.index());
        while let Some(index) = node.filter(|index| !has_root.contains(index)) {
            if !path.insert(index) {
                return Err(format!("node {index} is below itself"));
            }
            node = node_parent.get(&index).copied();
        }
        has_root.extend(path);
    }

    // Build bone data
    for (bone_idx, joint) in joints.iter().enumerate() {
        let parent_index = node_parent
            .get(&joint.index())
            .and_then(|parent_node| node_to_bone.get(parent_node).copied());

        model.bones.push(BoneData {
            name: joint.name().unwrap_or("Unnamed").to_string(),
            parent_index,
            inverse_bind_matrix: ibms.get(bone_idx).copied().unwrap_or(Mat4::IDENTITY),
        });
    }
    Ok(())
}

/// Extract animations from glTF, mapping channels to bone indices.
fn extract_animations(
    document: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    model: &mut Model,
) -> Result<(), String> {
    // Build node-index → bone-index map using the first skin's joints.
    let node_to_bone: HashMap<usize, usize> = if let Some(skin) = document.skins().next() {
        skin.joints()
            .enumerate()
            .map(|(bone_idx, joint)| (joint.index(), bone_idx))
            .collect()
    } else {
        return Ok(());
    };

    for anim in document.animations() {
        let name = anim.name().unwrap_or("Unnamed").to_string();

        // Group channels by target node
        // Sorted by the bone, for the same bytes each time.
        let mut bone_channels: BTreeMap<usize, AnimationChannel> = BTreeMap::new();
        let mut max_time: f32 = 0.0;

        for channel in anim.channels() {
            let target_node = channel.target().node().index();
            let bone_idx = match node_to_bone.get(&target_node) {
                Some(&idx) => idx,
                None => continue, // Channel targets a non-bone node
            };

            check_channel(&channel, buffers)?;
            let reader = channel.reader(|buffer| Some(&buffers[buffer.index()]));
            let timestamps: Vec<f32> = reader
                .read_inputs()
                .map(|iter| iter.collect())
                .unwrap_or_default();

            if let Some(&last) = timestamps.last() {
                max_time = max_time.max(last);
            }

            let entry = bone_channels.entry(bone_idx).or_insert(AnimationChannel {
                bone_index: bone_idx,
                position_keys: Vec::new(),
                rotation_keys: Vec::new(),
                scale_keys: Vec::new(),
            });

            if let Some(outputs) = reader.read_outputs() {
                match (channel.target().property(), outputs) {
                    (
                        Property::Translation,
                        gltf::animation::util::ReadOutputs::Translations(translations),
                    ) => {
                        for (t, val) in timestamps.iter().zip(translations) {
                            entry
                                .position_keys
                                .push((*t, Vec3::new(val[0], val[1], val[2])));
                        }
                    }
                    (
                        Property::Rotation,
                        gltf::animation::util::ReadOutputs::Rotations(rotations),
                    ) => {
                        for (t, val) in timestamps.iter().zip(rotations.into_f32()) {
                            entry
                                .rotation_keys
                                .push((*t, Quat::from_xyzw(val[0], val[1], val[2], val[3])));
                        }
                    }
                    (Property::Scale, gltf::animation::util::ReadOutputs::Scales(scales)) => {
                        for (t, val) in timestamps.iter().zip(scales) {
                            entry
                                .scale_keys
                                .push((*t, Vec3::new(val[0], val[1], val[2])));
                        }
                    }
                    _ => {} // Morph targets or mismatched output type
                }
            }
        }

        if !bone_channels.is_empty() {
            model.animations.push(RawAnimationClip {
                name,
                duration_seconds: max_time,
                channels: bone_channels.into_values().collect(),
                events: Vec::new(),
            });
        }
    }
    Ok(())
}

/// Extract per-vertex skinning data (joint indices + weights) from a glTF primitive.
fn extract_skinning(
    primitive: &gltf::Primitive,
    buffers: &[gltf::buffer::Data],
    vertex_count: usize,
) -> Option<Vec<VertexBoneData>> {
    let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));

    let joints: Vec<[u16; 4]> = reader.read_joints(0)?.into_u16().collect();

    let weights: Vec<[f32; 4]> = reader.read_weights(0)?.into_f32().collect();

    if joints.len() != vertex_count || weights.len() != vertex_count {
        return None;
    }

    Some(
        joints
            .into_iter()
            .zip(weights)
            .map(|(j, w)| VertexBoneData {
                joints: j,
                weights: w,
            })
            .collect(),
    )
}

/// Calculates tangent vectors for a mesh (used internally by glTF loader).
fn calculate_tangents(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
) -> Vec<[f32; 4]> {
    calculate_tangents_safe(positions, normals, uvs, indices)
}

/// Extracts mesh data from a GLTF primitive
fn extract_mesh_from_primitive(
    primitive: &gltf::Primitive,
    buffers: &[gltf::buffer::Data],
) -> Result<LoadedMesh, Box<dyn std::error::Error>> {
    check_primitive(primitive, buffers)?;

    // Get accessors for vertex attributes
    let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));

    // Read positions (required)
    let positions = reader
        .read_positions()
        .ok_or("Missing position attribute")?
        .collect::<Vec<[f32; 3]>>();

    // Read normals (required for lighting)
    let normals = reader
        .read_normals()
        .ok_or("Missing normal attribute")?
        .collect::<Vec<[f32; 3]>>();

    // Read UVs (optional, default to [0, 0])
    let uvs = if let Some(uv_iter) = reader.read_tex_coords(0) {
        uv_iter.into_f32().collect::<Vec<[f32; 2]>>()
    } else {
        vec![[0.0, 0.0]; positions.len()]
    };

    // Ensure all arrays have same length
    let vertex_count = positions.len();
    if normals.len() != vertex_count || uvs.len() != vertex_count {
        return Err("Vertex attribute count mismatch".into());
    }

    // Read indices first (needed for tangent calculation)
    let mut indices = if let Some(indices_reader) = reader.read_indices() {
        indices_reader.into_u32().collect::<Vec<u32>>()
    } else {
        // No indices - generate them (0, 1, 2, 3, ...)
        (0..vertex_count as u32).collect()
    };
    // What is left over is no triangle, and is not drawn either.
    indices.truncate(indices.len() / 3 * 3);
    if indices.is_empty() {
        return Err("No triangle".into());
    }
    if indices.iter().any(|&index| index as usize >= vertex_count) {
        return Err("An index names a vertex that is not there".into());
    }

    // Read tangents (optional, will be calculated if missing)
    let tangents = if let Some(tangent_iter) = reader.read_tangents() {
        tangent_iter.collect::<Vec<[f32; 4]>>()
    } else {
        // Calculate tangents from geometry
        calculate_tangents(&positions, &normals, &uvs, &indices)
    };
    if tangents.len() != vertex_count {
        return Err("Vertex attribute count mismatch".into());
    }

    // Extract per-vertex skinning data (joints + weights)
    let skinning_data = extract_skinning(primitive, buffers, vertex_count);

    // Combine into Vertex3D format
    let mut vertices = Vec::with_capacity(vertex_count);
    for i in 0..vertex_count {
        let (joint_indices, joint_weights) = if let Some(ref skin) = skinning_data {
            let j = skin[i].joints;
            (
                [j[0] as u32, j[1] as u32, j[2] as u32, j[3] as u32],
                skin[i].weights,
            )
        } else {
            ([0u32, 0, 0, 0], [1.0f32, 0.0, 0.0, 0.0])
        };
        vertices.push(Vertex3D {
            position: positions[i],
            normal: normals[i],
            uv: uvs[i],
            tangent: tangents[i],
            joint_indices,
            joint_weights,
        });
    }

    // Get material index
    let material_index = primitive.material().index();

    // Compute bounding sphere for frustum culling
    let (center, radius) = compute_bounding_sphere(&vertices);

    // Compute local-space AABB (once, at load time — never recomputed at runtime).
    let aabb = crate::engine::math::Aabb::from_points(
        vertices
            .iter()
            .map(|v| Vec3::new(v.position[0], v.position[1], v.position[2])),
    );

    Ok(LoadedMesh {
        vertices,
        indices,
        material_index,
        center,
        radius,
        aabb_min: aabb.min,
        aabb_max: aabb.max,
        skinning: skinning_data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gltf::json::Value;

    fn json(text: &str) -> Value {
        gltf::json::deserialize::from_str(text).expect("JSON")
    }

    /// A triangle on a skin of two bones, with a clip and a texture, and its buffer.
    fn small_file() -> (Value, Vec<u8>) {
        let mut buffer: Vec<u8> = Vec::new();
        let mut views = Vec::new();
        let mut add = |bytes: Vec<u8>| {
            let (offset, length) = (buffer.len(), bytes.len());
            views.push(format!(
                r#"{{"buffer": 0, "byteOffset": {offset}, "byteLength": {length}}}"#
            ));
            buffer.extend(bytes);
            buffer.resize(buffer.len().next_multiple_of(4), 0);
        };
        let floats = |values: &[f32]| values.iter().flat_map(|v| v.to_le_bytes()).collect();
        add(floats(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]));
        add(floats(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]));
        add(floats(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0]));
        add(vec![0, 1, 2]);
        add(vec![0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0]);
        add(floats(&[0.5, 0.5, 0.0, 0.0].repeat(3)));
        add(floats(&[1.0, 0.0, 0.0, 1.0].repeat(3)));
        let bind = |z| Mat4::from_translation(Vec3::new(0.0, 0.0, z)).to_cols_array();
        add(floats(&[bind(1.0), bind(2.0)].concat()));
        add(floats(&[0.0, 1.0]));
        add(floats(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]));
        add(vec![0, 1]);
        let mut png = std::io::Cursor::new(Vec::new());
        let pixel = image::RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 255]));
        pixel
            .write_to(&mut png, image::ImageFormat::Png)
            .expect("a PNG");
        add(png.into_inner());

        let accessors = [
            (5126, 3, "VEC3"),
            (5126, 3, "VEC3"),
            (5126, 3, "VEC2"),
            (5121, 3, "SCALAR"),
            (5121, 3, "VEC4"),
            (5126, 3, "VEC4"),
            (5126, 3, "VEC4"),
            (5126, 2, "MAT4"),
            (5126, 2, "SCALAR"),
            (5126, 2, "VEC4"),
        ];
        let accessors = accessors
            .iter()
            .enumerate()
            .map(|(view, (kind, count, shape))| {
                format!(
                    r#"{{"bufferView": {view}, "componentType": {kind}, "count": {count},
                    "type": "{shape}", "min": [0, 0, 0], "max": [1, 1, 0]}}"#
                )
            });
        let mut file = json(
            r#"{"asset": {"version": "2.0"}, "buffers": [{}],
            "meshes": [{"primitives": [{"indices": 3, "attributes": {"POSITION": 0, "NORMAL": 1,
                "TEXCOORD_0": 2, "JOINTS_0": 4, "WEIGHTS_0": 5, "TANGENT": 6}}]}],
            "images": [{"bufferView": 11, "mimeType": "image/png"}],
            "nodes": [{"children": [1]}, {"children": []}, {"mesh": 0, "skin": 0}],
            "skins": [{"joints": [0, 1], "inverseBindMatrices": 7}],
            "scenes": [{"nodes": [0, 2]}],
            "animations": [{"samplers": [{"input": 8, "output": 9}],
                "channels": [{"sampler": 0, "target": {"node": 1, "path": "rotation"}}]}]}"#,
        );
        file["buffers"][0]["byteLength"] = buffer.len().into();
        file["bufferViews"] = json(&format!("[{}]", views.join(",")));
        file["accessors"] = json(&format!("[{}]", accessors.collect::<Vec<_>>().join(",")));
        (file, buffer)
    }

    fn load(file: &Value, buffer: &[u8]) -> Result<Model, Box<dyn std::error::Error>> {
        let glb = gltf::binary::Glb {
            header: gltf::binary::Header {
                magic: *b"glTF",
                version: 2,
                length: 0,
            },
            json: file.to_string().into_bytes().into(),
            bin: Some(buffer.into()),
        };
        load_bytes(&glb.to_vec()?, None)
    }

    #[test]
    fn a_sparse_accessor_is_read() {
        let (mut file, buffer) = small_file();
        let whole = load(&file, &buffer).expect("loads");
        assert_eq!((whole.meshes.len(), whole.bones.len()), (1, 2));
        assert_eq!((whole.textures.len(), whole.animations.len()), (1, 1));

        // The second matrix alone: the first is all zeros then.
        file["accessors"][7] = json(
            r#"{"componentType": 5126, "count": 2, "type": "MAT4", "sparse": {"count": 1,
                "indices": {"bufferView": 10, "byteOffset": 1, "componentType": 5121},
                "values": {"bufferView": 7, "byteOffset": 64}}}"#,
        );
        let sparse = load(&file, &buffer).expect("loads");
        assert_eq!(sparse.bones[0].inverse_bind_matrix, Mat4::ZERO);
        let second = whole.bones[1].inverse_bind_matrix;
        assert_eq!(sparse.bones[1].inverse_bind_matrix, second);
        assert_eq!(second.w_axis.z, 2.0);
    }

    #[test]
    fn a_long_chain_of_bones_is_read() {
        const LENGTH: usize = 20_000;
        let (mut file, buffer) = small_file();
        let nodes = (1..LENGTH).map(|child| format!(r#"{{"children": [{child}]}}"#));
        let nodes: Vec<String> = nodes.chain(["{}".into()]).collect();
        let joints: Vec<String> = (0..LENGTH).map(|node| node.to_string()).collect();
        file["nodes"] = json(&format!("[{}]", nodes.join(",")));
        file["scenes"] = json(r#"[{"nodes": [0]}]"#);
        file["skins"] = json(&format!(r#"[{{"joints": [{}]}}]"#, joints.join(",")));
        let model = load(&file, &buffer).expect("loads");
        let parents = model.bones.iter().map(|bone| bone.parent_index);
        assert!(parents.eq(std::iter::once(None).chain((0..LENGTH - 1).map(Some))));
    }

    #[test]
    fn a_broken_file_is_an_error() {
        const HUGE: &str = "18446744073709551615";
        let sparse = |count: u64, of: u64| {
            format!(
                r#"{{"componentType": 5126, "count": {of}, "type": "MAT4", "sparse":
                    {{"count": {count}, "indices": {{"bufferView": 10, "componentType": 5121}},
                    "values": {{"bufferView": 7}}}}}}"#
            )
        };
        let (none, many, most) = (sparse(0, 2), sparse(3, 2), sparse(1, 1 << 40));
        let refused = [
            (
                "/accessors/7",
                r#"{"componentType": 5126, "count": 2, "type": "MAT4"}"#,
            ),
            ("/accessors/7/count", "3"),
            ("/accessors/7/componentType", "5123"),
            ("/accessors/7", none.as_str()),
            ("/accessors/7", many.as_str()),
            ("/accessors/7", most.as_str()),
            ("/accessors/8/count", "9"),
            ("/accessors/9/componentType", "5125"),
            ("/bufferViews/11/byteLength", "1000000"),
            ("/images/0", r#"{"bufferView": 11}"#),
            ("/images/0", "{}"),
            ("/images/0", r#"{"uri": "%FF.png"}"#),
            ("/nodes/1/children", "[0]"),
            ("/meshes/0/primitives/0/attributes/POSITION", "99"),
            ("/animations/0/channels/0/target/node", "99"),
            ("/animations/0/channels/0/target/path", r#""color""#),
        ];
        // One mesh that cannot be read is left out, and the rest is kept.
        let left_out = [
            ("/accessors/0/count", "0"),
            ("/accessors/0/count", HUGE),
            ("/accessors/0/type", r#""VEC4""#),
            ("/accessors/3/componentType", "5126"),
            ("/accessors/3/count", "2"),
            // The bytes of the PNG, for indices.
            ("/accessors/3/bufferView", "11"),
            ("/accessors/4/componentType", "5126"),
            ("/accessors/6/count", "2"),
            ("/bufferViews/0/byteLength", HUGE),
            ("/bufferViews/0/byteOffset", HUGE),
            ("/bufferViews/0/byteOffset", "1000000"),
        ];
        let load_with = |at: &str, value: &str| {
            let (mut file, buffer) = small_file();
            *file.pointer_mut(at).expect(at) = json(value);
            load(&file, &buffer)
        };
        for (at, value) in refused {
            assert!(load_with(at, value).is_err(), "{at} = {value}");
        }
        for (at, value) in left_out {
            let model = load_with(at, value).expect(at);
            assert!(model.meshes.is_empty(), "{at} = {value}");
            assert_eq!(model.bones.len(), 2, "{at} = {value}");
        }
        let short = [b"glTF".as_slice(), &2u32.to_le_bytes(), &3u32.to_le_bytes()].concat();
        assert!(
            load_bytes(&short, None).is_err(),
            "a GLB shorter than its header"
        );
    }
}
