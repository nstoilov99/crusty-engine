use crate::engine::rendering::rendering_3d::Vertex3D;
use glam::{Mat4, Quat, Vec3};
use gltf;
use std::collections::{BTreeMap, HashMap};
use std::error::Error;
use std::path::Path;

use super::model_loader::{
    calculate_tangents_safe, compute_bounding_sphere, AnimationChannel, BoneData, ImportedMaterial,
    LoadedMesh, MaterialPictures, Model, NamedFiles, RawAnimationClip, VertexBoneData,
};

/// Reads a glTF or GLB file and the buffers that it names. Its pictures too if they are
/// wanted: those of each material.
pub(super) fn load_model_gltf(
    source: &Path,
    with_pictures: bool,
) -> Result<(Model, Vec<MaterialPictures>), Box<dyn Error>> {
    crate::profile_function!();
    let gltf::Gltf { document, blob } = gltf::Gltf::open(source)?;
    let buffers = gltf::import_buffers(&document, source.parent(), blob)?;
    let pictures = match with_pictures {
        true => pictures_of(
            &document,
            gltf::import_images(&document, source.parent(), &buffers)?,
        )?,
        false => Vec::new(),
    };
    Ok((build_model(document, buffers)?, pictures))
}

fn pictures_of(
    document: &gltf::Document,
    images: Vec<gltf::image::Data>,
) -> Result<Vec<MaterialPictures>, Box<dyn Error>> {
    let images: Vec<_> = images.into_iter().map(rgba).collect::<Result<_, _>>()?;
    let of = |texture: gltf::Texture| images.get(texture.source().index()).cloned();
    let pictures = document.materials().map(|material| {
        let pbr = material.pbr_metallic_roughness();
        let metallic_roughness = pbr.metallic_roughness_texture();
        MaterialPictures {
            albedo: pbr.base_color_texture().and_then(|t| of(t.texture())),
            normal: material.normal_texture().and_then(|t| of(t.texture())),
            metallic_roughness: metallic_roughness.and_then(|t| of(t.texture())),
            ao: material.occlusion_texture().and_then(|t| of(t.texture())),
        }
    });
    Ok(pictures.collect())
}

/// One or two channels are how the crate gives a grey picture, the second is its alpha.
fn rgba(image: gltf::image::Data) -> Result<image::RgbaImage, Box<dyn Error>> {
    use gltf::image::Format;
    use image::{DynamicImage as Picture, ImageBuffer};
    let (width, height, bytes) = (image.width, image.height, image.pixels);
    let wide = |bytes: Vec<u8>| -> Vec<u16> {
        let numbers = bytes.as_chunks::<2>().0.iter();
        numbers.map(|n| u16::from_ne_bytes(*n)).collect()
    };
    let picture = match image.format {
        Format::R8 => ImageBuffer::from_raw(width, height, bytes).map(Picture::ImageLuma8),
        Format::R8G8 => ImageBuffer::from_raw(width, height, bytes).map(Picture::ImageLumaA8),
        Format::R8G8B8 => ImageBuffer::from_raw(width, height, bytes).map(Picture::ImageRgb8),
        Format::R8G8B8A8 => ImageBuffer::from_raw(width, height, bytes).map(Picture::ImageRgba8),
        Format::R16 => ImageBuffer::from_raw(width, height, wide(bytes)).map(Picture::ImageLuma16),
        Format::R16G16 => {
            ImageBuffer::from_raw(width, height, wide(bytes)).map(Picture::ImageLumaA16)
        }
        Format::R16G16B16 => {
            ImageBuffer::from_raw(width, height, wide(bytes)).map(Picture::ImageRgb16)
        }
        Format::R16G16B16A16 => {
            ImageBuffer::from_raw(width, height, wide(bytes)).map(Picture::ImageRgba16)
        }
        format => return Err(format!("has a picture of the form {format:?}").into()),
    };
    let picture = picture.ok_or("a picture has fewer texels than its size says")?;
    Ok(picture.into_rgba8())
}

/// The files that a glTF names, by their paths from its folder.
pub(super) fn files_named_in(bytes: &[u8]) -> Result<NamedFiles, Box<dyn Error>> {
    let gltf::Gltf { document, .. } = gltf::Gltf::from_slice(bytes)?;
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
    Ok(NamedFiles {
        model: paths(buffers)?,
        pictures: paths(images)?,
    })
}

fn paths<'a>(uris: impl Iterator<Item = &'a str>) -> Result<Vec<String>, Box<dyn Error>> {
    let named = uris.filter(|uri| !uri.starts_with("data:")).map(|uri| {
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
) -> Result<Model, Box<dyn Error>> {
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

    // Extract materials (PBR factors)
    for material in document.materials() {
        let pbr = material.pbr_metallic_roughness();
        let base_color_factor = pbr.base_color_factor();
        let metallic_factor = pbr.metallic_factor();
        let roughness_factor = pbr.roughness_factor();
        let emissive_factor = material.emissive_factor();

        let name = material.name().unwrap_or("Unnamed").to_string();

        model.materials.push(ImportedMaterial {
            name,
            base_color_factor,
            metallic_factor,
            roughness_factor,
            emissive_factor,
        });
    }

    // Extract skeleton from first skin
    if let Some(skin) = document.skins().next() {
        extract_skeleton(&skin, &buffers, &document, &mut model);
    }

    // Extract animations
    let has_bones = !model.bones.is_empty();
    if has_bones {
        extract_animations(&document, &buffers, &mut model);
    }

    Ok(model)
}

/// Extract skeleton bones from a glTF skin.
fn extract_skeleton(
    skin: &gltf::Skin,
    buffers: &[gltf::buffer::Data],
    document: &gltf::Document,
    model: &mut Model,
) {
    let joints: Vec<gltf::Node> = skin.joints().collect();
    if joints.is_empty() {
        return;
    }

    // Map glTF node index → bone index for parent lookups
    let mut node_to_bone: HashMap<usize, usize> = HashMap::new();
    for (bone_idx, joint) in joints.iter().enumerate() {
        node_to_bone.insert(joint.index(), bone_idx);
    }

    // Read inverse bind matrices (one per joint)
    let ibms: Vec<Mat4> = if let Some(accessor) = skin.inverse_bind_matrices() {
        let reader = accessor.clone();
        let view = reader.view().unwrap();
        let buffer = &buffers[view.buffer().index()];
        let offset = view.offset() + accessor.offset();
        let count = accessor.count();

        let mut matrices = Vec::with_capacity(count);
        for i in 0..count {
            let start = offset + i * 64; // 16 floats * 4 bytes
            let floats: [f32; 16] = {
                let bytes = &buffer[start..start + 64];
                let mut arr = [0f32; 16];
                for (j, chunk) in bytes.as_chunks::<4>().0.iter().enumerate() {
                    arr[j] = f32::from_le_bytes(*chunk);
                }
                arr
            };
            matrices.push(Mat4::from_cols_array(&floats));
        }
        matrices
    } else {
        vec![Mat4::IDENTITY; joints.len()]
    };

    // Build node parent map from the scene hierarchy
    let mut node_parent: HashMap<usize, usize> = HashMap::new();
    fn walk_nodes(node: &gltf::Node, parent_map: &mut HashMap<usize, usize>) {
        for child in node.children() {
            parent_map.insert(child.index(), node.index());
            walk_nodes(&child, parent_map);
        }
    }
    for scene in document.scenes() {
        for node in scene.nodes() {
            walk_nodes(&node, &mut node_parent);
        }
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
}

/// Extract animations from glTF, mapping channels to bone indices.
fn extract_animations(
    document: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    model: &mut Model,
) {
    // Build node-index → bone-index map using the first skin's joints.
    let node_to_bone: HashMap<usize, usize> = if let Some(skin) = document.skins().next() {
        skin.joints()
            .enumerate()
            .map(|(bone_idx, joint)| (joint.index(), bone_idx))
            .collect()
    } else {
        return;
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
                        gltf::animation::Property::Translation,
                        gltf::animation::util::ReadOutputs::Translations(translations),
                    ) => {
                        for (t, val) in timestamps.iter().zip(translations) {
                            entry
                                .position_keys
                                .push((*t, Vec3::new(val[0], val[1], val[2])));
                        }
                    }
                    (
                        gltf::animation::Property::Rotation,
                        gltf::animation::util::ReadOutputs::Rotations(rotations),
                    ) => {
                        for (t, val) in timestamps.iter().zip(rotations.into_f32()) {
                            entry
                                .rotation_keys
                                .push((*t, Quat::from_xyzw(val[0], val[1], val[2], val[3])));
                        }
                    }
                    (
                        gltf::animation::Property::Scale,
                        gltf::animation::util::ReadOutputs::Scales(scales),
                    ) => {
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
    let indices = if let Some(indices_reader) = reader.read_indices() {
        indices_reader.into_u32().collect::<Vec<u32>>()
    } else {
        // No indices - generate them (0, 1, 2, 3, ...)
        (0..vertex_count as u32).collect()
    };

    // Read tangents (optional, will be calculated if missing)
    let tangents = if let Some(tangent_iter) = reader.read_tangents() {
        tangent_iter.collect::<Vec<[f32; 4]>>()
    } else {
        // Calculate tangents from geometry
        calculate_tangents(&positions, &normals, &uvs, &indices)
    };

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
        levels: None,
    })
}

#[cfg(test)]
mod tests {
    use super::rgba;
    use gltf::image::{Data, Format};

    #[test]
    fn a_picture_has_the_same_colors_in_every_form() {
        let of = |format, bytes: &[u8]| {
            let pixels = bytes.repeat(3);
            let picture = rgba(Data {
                pixels,
                format,
                width: 3,
                height: 1,
            });
            picture.expect("a picture").get_pixel(2, 0).0
        };
        let grey = [90, 90, 90];
        assert_eq!(of(Format::R8, &[90]), [90, 90, 90, 255]);
        assert_eq!(of(Format::R8G8, &[90, 7]), [90, 90, 90, 7]);
        assert_eq!(of(Format::R8G8B8, &[1, 2, 3]), [1, 2, 3, 255]);
        assert_eq!(of(Format::R8G8B8A8, &[1, 2, 3, 4]), [1, 2, 3, 4]);
        // The same number in both bytes is that number of 255.
        assert_eq!(of(Format::R16, &[90; 2])[..3], grey);
        assert_eq!(of(Format::R16G16, &[90, 90, 7, 7]), [90, 90, 90, 7]);
        let wide = [1, 1, 2, 2, 3, 3, 4, 4];
        assert_eq!(of(Format::R16G16B16, &wide[..6]), [1, 2, 3, 255]);
        assert_eq!(of(Format::R16G16B16A16, &wide), [1, 2, 3, 4]);
        // And else the nearest.
        assert_eq!(of(Format::R16, &0x5AF0u16.to_ne_bytes())[0], 91);
    }
}
