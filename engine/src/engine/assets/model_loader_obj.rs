use crate::engine::rendering::rendering_3d::Vertex3D;
use glam::Vec3;
use std::path::Path;

use super::model_loader::{
    calculate_tangents_safe, compute_bounding_sphere, generate_flat_normals, ImportedMaterial,
    LoadedMesh, Model,
};

/// Reads an OBJ file and the materials that it names.
pub(super) fn load_model_obj(source: &Path) -> Result<Model, Box<dyn std::error::Error>> {
    crate::profile_function!();
    let mut reader = std::io::BufReader::new(std::fs::File::open(source)?);
    let materials = |path: &Path| match path.to_string_lossy() {
        path if is_from_its_folder(&path) => {
            tobj::load_mtl(source.with_file_name(path.replace('\\', "/")))
        }
        // A path of the computer that wrote it.
        _ => Err(tobj::LoadError::OpenFileFailed),
    };
    let (models, materials) = tobj::load_obj_buf(&mut reader, &tobj::GPU_LOAD_OPTIONS, materials)?;
    // A model without its materials is still a model.
    build_model_from_tobj(&models, &materials.unwrap_or_default())
}

/// The material files that an OBJ names, by their paths from its folder.
pub(super) fn files_named_in(bytes: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(bytes);
    let named = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix("mtllib "));
    let named = named.map(str::trim).filter(|path| is_from_its_folder(path));
    named.map(|path| path.replace('\\', "/")).collect()
}

fn is_from_its_folder(path: &str) -> bool {
    !path.starts_with(['/', '\\']) && !path.contains(':')
}

fn build_model_from_tobj(
    models: &[tobj::Model],
    materials: &[tobj::Material],
) -> Result<Model, Box<dyn std::error::Error>> {
    let mut model = Model::new(String::new());

    for tobj_model in models {
        let mesh = &tobj_model.mesh;
        if mesh.positions.is_empty() || mesh.indices.is_empty() {
            continue;
        }

        let loaded_mesh = convert_tobj_mesh(mesh)?;
        model.meshes.push(loaded_mesh);
    }

    // Convert tobj materials to ImportedMaterial
    for mat in materials {
        let diffuse = mat.diffuse.unwrap_or([0.8, 0.8, 0.8]);
        model.materials.push(ImportedMaterial {
            name: mat.name.clone(),
            albedo: None, // OBJ textures are file references — not embedded
            normal: None,
            metallic_roughness: None,
            ao: None,
            base_color_factor: [diffuse[0], diffuse[1], diffuse[2], 1.0],
            metallic_factor: 0.0,
            roughness_factor: 0.5,
            emissive_factor: [0.0, 0.0, 0.0],
        });
    }

    // Rebuild legacy textures from materials (will be empty for OBJ since no embedded textures)
    model.rebuild_legacy_textures();

    Ok(model)
}

fn convert_tobj_mesh(mesh: &tobj::Mesh) -> Result<LoadedMesh, Box<dyn std::error::Error>> {
    let vertex_count = mesh.positions.len() / 3;

    // Extract positions as [f32; 3] arrays
    let positions: Vec<[f32; 3]> = (0..vertex_count)
        .map(|i| {
            [
                mesh.positions[i * 3],
                mesh.positions[i * 3 + 1],
                mesh.positions[i * 3 + 2],
            ]
        })
        .collect();

    let indices = mesh.indices.clone();

    // Extract or generate normals
    let normals: Vec<[f32; 3]> = if mesh.normals.is_empty() {
        // Generate flat normals from geometry
        generate_flat_normals(&positions, &indices)
    } else {
        (0..vertex_count)
            .map(|i| {
                [
                    mesh.normals[i * 3],
                    mesh.normals[i * 3 + 1],
                    mesh.normals[i * 3 + 2],
                ]
            })
            .collect()
    };

    // Extract UVs (default to [0,0] if missing)
    let uvs: Vec<[f32; 2]> = if mesh.texcoords.is_empty() {
        vec![[0.0, 0.0]; vertex_count]
    } else {
        (0..vertex_count)
            .map(|i| [mesh.texcoords[i * 2], mesh.texcoords[i * 2 + 1]])
            .collect()
    };

    // Calculate tangents safely (handles zero-UV case)
    let tangents = calculate_tangents_safe(&positions, &normals, &uvs, &indices);

    // Build Vertex3D array
    let mut vertices = Vec::with_capacity(vertex_count);
    for i in 0..vertex_count {
        vertices.push(Vertex3D {
            position: positions[i],
            normal: normals[i],
            uv: uvs[i],
            tangent: tangents[i],
            ..Default::default()
        });
    }

    // Get material index
    let material_index = mesh.material_id;

    // Compute bounding sphere
    let (center, radius) = compute_bounding_sphere(&vertices);

    // Compute AABB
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
        skinning: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Some exporters write a colour with alpha after the position. tobj 4.0.5
    /// refuses the whole file for it.
    #[test]
    fn vertex_colours_with_alpha_do_not_stop_an_import() {
        let obj = "v 0 0 0 1 0 0 1\nv 1 0 0 0 1 0 1\nv 0 1 0 0 0 1 1\nf 1 2 3\n";
        let name = format!("crusty_colours_{}.obj", std::process::id());
        let file = std::env::temp_dir().join(name);
        std::fs::write(&file, obj).expect("written");
        let model = load_model_obj(&file).expect("reads");
        std::fs::remove_file(&file).expect("removed");
        assert_eq!(model.meshes[0].vertices.len(), 3);
    }
}
