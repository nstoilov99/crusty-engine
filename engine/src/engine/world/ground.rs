//! The mesh of a cell's ground, made of its heights when the cell loads: the triangles that
//! its collision has.

use crate::engine::assets::model_loader::{LoadedMesh, Model};
use crate::engine::rendering::rendering_3d::Vertex3D;
use game_shared::collision::heights::{corners, HEIGHTS, SPACING, SQUARES, TRIANGLES};
use game_shared::terrain::Terrain;
use glam::{IVec2, Vec3};

/// From the cell's own corner. `None` for a cell without heights.
pub fn cell_model(terrain: &Terrain, cell: IVec2) -> Option<Model> {
    let heights = terrain.cell(cell)?;
    let from = cell * SQUARES as i32;
    let (mut min, mut max) = (Vec3::MAX, Vec3::MIN);
    let vertices: Vec<Vertex3D> = (0..HEIGHTS * HEIGHTS)
        .map(|i| {
            let (x, y) = (i % HEIGHTS, i / HEIGHTS);
            let position = Vec3::new(x as f32 * SPACING, y as f32 * SPACING, heights[i]);
            (min, max) = (min.min(position), max.max(position));
            let normal = normal(terrain, from + IVec2::new(x as i32, y as i32), heights[i]);
            // As the ground rises along x, for the normal is (-rise_x, -rise_y, 1).
            let along_u = Vec3::new(normal.z, 0.0, -normal.x).normalize();
            Vertex3D {
                position: position.to_array(),
                normal: normal.to_array(),
                uv: [x as f32 / SQUARES as f32, y as f32 / SQUARES as f32],
                // Below zero, so that a normal map's green goes up the picture, against `v`.
                tangent: along_u.extend(-1.0).to_array(),
                ..Default::default()
            }
        })
        .collect();

    let center = (min + max) * 0.5;
    let from_center = |v: &Vertex3D| Vec3::from(v.position).distance(center);
    let radius = vertices.iter().map(from_center).fold(0.0, f32::max);
    let mut model = Model::new(format!("cell_{}_{}", cell.x, cell.y));
    model.meshes.push(LoadedMesh {
        vertices,
        indices: (0..TRIANGLES)
            .flat_map(corners)
            .map(|(x, y)| (y * HEIGHTS + x) as u32)
            .collect(),
        material_index: None,
        center,
        radius,
        aabb_min: min,
        aabb_max: max,
        skinning: None,
    });
    Some(model)
}

/// From the heights on both sides, those of the next cell too, so that no edge shows. Where
/// the world ends, from the one side that there is.
fn normal(terrain: &Terrain, at: IVec2, own: f32) -> Vec3 {
    let slope = |step: IVec2| {
        let [before, after] = [terrain.height(at - step), terrain.height(at + step)];
        let sides = before.is_some() as u8 + after.is_some() as u8;
        let rise = after.unwrap_or(own) - before.unwrap_or(own);
        rise / (f32::from(sides.max(1)) * SPACING)
    };
    Vec3::new(-slope(IVec2::X), -slope(IVec2::Y), 1.0).normalize()
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::collision::format::{write_chunk, ChunkData, HeightSection};
    use game_shared::collision::ChunkStore;
    use game_shared::terrain::Sector;

    fn height_at(x: i32, y: i32) -> f32 {
        (x * 7 + y * 13).rem_euclid(11) as f32 * 0.3
    }

    fn terrain() -> Terrain {
        let mut terrain = Terrain::default();
        for at in [IVec2::NEG_X, IVec2::ZERO] {
            let from = at * 128;
            let sector = Sector::new("", |x, y| height_at(from.x + x, from.y + y));
            terrain.insert(at, sector);
        }
        terrain
    }

    fn vertex(cell: IVec2, x: usize, y: usize) -> Vertex3D {
        let model = cell_model(&terrain(), cell).expect("it has heights");
        model.meshes[0].vertices[y * HEIGHTS + x]
    }

    #[test]
    fn what_is_drawn_is_what_collides() {
        let cell = IVec2::new(-2, 1);
        let chunk = ChunkData {
            coord: cell,
            local_aabb: ([0.0; 3], [0.0; 3]),
            trimesh: None,
            heights: terrain()
                .cell(cell)
                .map(|heights| HeightSection { flags: 0, heights }),
        };
        let mut store = ChunkStore::new();
        let bytes = write_chunk(&chunk, 0).expect("written");
        store.insert_chunk(&bytes).expect("read");
        let (_, chunk) = store.chunks().next().expect("one");

        let model = cell_model(&terrain(), cell).expect("it has heights");
        let mesh = &model.meshes[0];
        let triangles = mesh.indices.as_chunks::<3>().0;
        assert_eq!(triangles.len(), chunk.num_triangles());
        for (i, corners) in triangles.iter().enumerate() {
            let corners = corners.map(|v| Vec3::from(mesh.vertices[v as usize].position));
            assert_eq!(chunk.triangle_local(i), Some(corners), "{i}");
            // Counter-clockwise from above. In left-handed axes that cross product points down.
            let [a, b, c] = corners;
            assert!((b - a).cross(c - a).z < 0.0, "{corners:?}");
        }
        for vertex in &mesh.vertices {
            let at = Vec3::from(vertex.position);
            assert!(at.distance(mesh.center) <= mesh.radius);
            assert!(at.clamp(mesh.aabb_min, mesh.aabb_max) == at);
        }
    }

    /// Between two cells and between two sectors.
    #[test]
    fn no_edge_shows_between_cells() {
        for west in [IVec2::new(1, 0), IVec2::new(-1, 0)] {
            for y in 0..HEIGHTS {
                let left = vertex(west, SQUARES, y);
                let right = vertex(west + IVec2::X, 0, y);
                assert_eq!(left.position[2], right.position[2]);
                assert_eq!(left.normal, right.normal);
            }
        }
    }

    #[test]
    fn a_normal_is_that_of_the_slope() {
        let normal = |cell, x, y| Vec3::from(vertex(cell, x, y).normal);
        let slope = |rise_x: f32, rise_y: f32| Vec3::new(-rise_x, -rise_y, 1.0).normalize();
        let rise = |a: (i32, i32), b: (i32, i32)| height_at(b.0, b.1) - height_at(a.0, a.1);
        // In a cell, over the edge of a sector, and at the corner where the world ends.
        let inside = slope(rise((4, 6), (6, 6)) / 4.0, rise((5, 5), (5, 7)) / 4.0);
        assert!(normal(IVec2::ZERO, 5, 6).distance(inside) < 1e-6);
        let edge = slope(rise((-1, 6), (1, 6)) / 4.0, rise((0, 5), (0, 7)) / 4.0);
        assert!(normal(IVec2::ZERO, 0, 6).distance(edge) < 1e-6);
        let corner = slope(
            rise((127, 128), (128, 128)) / 2.0,
            rise((128, 127), (128, 128)) / 2.0,
        );
        assert!(normal(IVec2::new(3, 3), SQUARES, SQUARES).distance(corner) < 1e-6);
    }

    #[test]
    fn a_tangent_goes_with_u_and_what_the_shader_makes_of_it_against_v() {
        let vertex = vertex(IVec2::ZERO, 5, 6);
        let normal = Vec3::from(vertex.normal);
        let rise = height_at(6, 6) - height_at(4, 6);
        let along_u = Vec3::new(4.0, 0.0, rise).normalize();
        let [x, y, z, w] = vertex.tangent;
        assert!(Vec3::new(x, y, z).distance(along_u) < 1e-6);
        assert!((normal.cross(along_u) * w).y < 0.0 && w == -1.0);
    }
}
