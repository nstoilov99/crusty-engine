//! The triangles a mesh collides with: exactly the ones that are drawn.

use glam::Vec3;

use rust_engine::engine::assets::model_loader::{LoadedMesh, Model};

#[derive(Clone, Default)]
pub struct CollisionMeshGeometry {
    /// In the model's own space.
    pub positions: Vec<Vec3>,
    /// Triangle list indices into `positions`.
    pub indices: Vec<u32>,
}

/// Collision geometry for one mesh. Returns `None` for skinned
/// meshes — they are not valid static collision sources.
pub fn mesh_collision_geometry(mesh: &LoadedMesh) -> Option<CollisionMeshGeometry> {
    if mesh.skinning.is_some() {
        return None;
    }
    Some(CollisionMeshGeometry {
        positions: mesh
            .vertices
            .iter()
            .map(|v| Vec3::from_array(v.position))
            .collect(),
        indices: mesh.indices.clone(),
    })
}

/// Collision geometry for a built-in primitive mesh path
/// (`__primitive__/...`), or `None` if the path is not a known primitive.
pub fn primitive_collision_geometry(mesh_path: &str) -> Option<CollisionMeshGeometry> {
    let (vertices, indices) =
        rust_engine::engine::rendering::rendering_3d::mesh::create_primitive(mesh_path)?;
    Some(CollisionMeshGeometry {
        positions: vertices
            .iter()
            .map(|v| Vec3::from_array(v.position))
            .collect(),
        indices,
    })
}

/// Collision geometry for every static mesh in a model, plus the
/// number of skinned meshes that were skipped (callers should warn if > 0).
pub fn model_collision_geometry(model: &Model) -> (Vec<CollisionMeshGeometry>, usize) {
    let mut out = Vec::with_capacity(model.meshes.len());
    let mut skipped = 0;
    for mesh in &model.meshes {
        match mesh_collision_geometry(mesh) {
            Some(g) => out.push(g),
            None => skipped += 1,
        }
    }
    (out, skipped)
}

/// All of them as one.
pub fn joined(parts: Vec<CollisionMeshGeometry>) -> CollisionMeshGeometry {
    let mut all = CollisionMeshGeometry::default();
    for part in parts {
        let first = all.positions.len() as u32;
        all.positions.extend(part.positions);
        all.indices.extend(part.indices.iter().map(|i| i + first));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_engine::engine::rendering::rendering_3d::Vertex3D;

    fn mesh_with(positions: &[[f32; 3]], skinned: bool) -> LoadedMesh {
        LoadedMesh {
            vertices: positions
                .iter()
                .map(|&position| Vertex3D {
                    position,
                    ..Default::default()
                })
                .collect(),
            indices: vec![0, 1, 2],
            material_index: None,
            center: Vec3::ZERO,
            radius: 1.0,
            aabb_min: Vec3::ZERO,
            aabb_max: Vec3::ONE,
            skinning: skinned.then(Vec::new),
            levels: None,
        }
    }

    #[test]
    fn a_joined_part_keeps_its_own_corners() {
        let [one, other] = [1.0, 2.0].map(|x| {
            let mesh = mesh_with(&[[x; 3], [x, 0.0, 0.0], [0.0, x, 0.0]], false);
            mesh_collision_geometry(&mesh).unwrap()
        });
        let all = joined(vec![one.clone(), other.clone()]);
        assert_eq!(all.indices, [0, 1, 2, 3, 4, 5]);
        assert_eq!(all.positions, [one.positions, other.positions].concat());
    }

    #[test]
    fn rejects_skinned() {
        let mesh = mesh_with(&[[0.0; 3]], true);
        assert!(mesh_collision_geometry(&mesh).is_none());
    }
}
