//! Coarse triangles of a skinned mesh, for the shadow cascades whose texels are
//! too large to show the whole mesh.
//!
//! A character has tens of thousands of triangles, and each cascade draws every
//! character near the camera. A coarse level merges the vertices of a small cell
//! into one of them. It uses the mesh's own vertices, so it is only a list of
//! indices, and it bends with the bones as the mesh does.

use super::Vertex3D;
use std::collections::{HashMap, HashSet};

/// How wide the cells of each coarse level are, in metres, from fine to coarse.
/// A third of a texel ([`CELL_IN_TEXELS`]) of the outer cascades of
/// `ShadowSettings::default`.
const CELLS: [f32; 3] = [0.019, 0.058, 0.175];
/// How wide a cell may be in a shadow map.
pub(super) const CELL_IN_TEXELS: f32 = 1.0 / 3.0;
/// The whole mesh, and the coarse levels.
pub(super) const LEVELS: usize = 1 + CELLS.len();

/// The cells of a mesh's levels when it is drawn `scale` times as large.
pub(super) fn cells(scale: f32) -> [f32; LEVELS] {
    let [a, b, c] = CELLS;
    [0.0, a, b, c].map(|cell| cell * scale)
}

/// The indices of each level, or none for a level that would not save anything,
/// and for a mesh that is not skinned.
pub(super) fn coarse_levels(vertices: &[Vertex3D], indices: &[u32]) -> [Vec<u32>; CELLS.len()] {
    crate::profile_function!();
    let rigid = |vertex: &Vertex3D| vertex.joint_indices[0] == 0 && vertex.joint_weights[0] == 1.0;
    if vertices.iter().all(rigid) {
        return Default::default();
    }
    let mut finer = indices.len();
    CELLS.map(|cell| {
        let level = merged(vertices, indices, cell);
        if level.len() >= finer {
            return Vec::new();
        }
        if !level.is_empty() {
            finer = level.len();
        }
        level
    })
}

/// The bone that moves a vertex most.
fn bone(vertex: &Vertex3D) -> u32 {
    let mut most = 0;
    for i in 1..4 {
        if vertex.joint_weights[i] > vertex.joint_weights[most] {
            most = i;
        }
    }
    vertex.joint_indices[most]
}

/// The triangles with each vertex moved to the one that stands for its cell. Those
/// that become a line or a point are gone. Bones do not share a cell: they move
/// apart.
fn merged(vertices: &[Vertex3D], indices: &[u32], cell: f32) -> Vec<u32> {
    struct Cell {
        sum: glam::Vec3,
        count: f32,
        nearest: (f32, u32),
    }
    let mut cells: Vec<Cell> = Vec::new();
    let mut numbers = HashMap::new();
    let cell_of: Vec<usize> = vertices
        .iter()
        .map(|vertex| {
            let key = vertex.position.map(|x| (x / cell).floor() as i32);
            let number = *numbers.entry((key, bone(vertex))).or_insert(cells.len());
            if number == cells.len() {
                cells.push(Cell {
                    sum: glam::Vec3::ZERO,
                    count: 0.0,
                    nearest: (f32::INFINITY, 0),
                });
            }
            cells[number].sum += glam::Vec3::from(vertex.position);
            cells[number].count += 1.0;
            number
        })
        .collect();
    for (i, vertex) in vertices.iter().enumerate() {
        let cell = &mut cells[cell_of[i]];
        let off = (cell.sum / cell.count).distance_squared(vertex.position.into());
        if off < cell.nearest.0 {
            cell.nearest = (off, i as u32);
        }
    }

    let mut known = HashSet::new();
    indices
        .chunks_exact(3)
        .map(|triangle| [0, 1, 2].map(|i| cells[cell_of[triangle[i] as usize]].nearest.1))
        .filter(|&[a, b, c]| {
            // The shadow pass draws both sides, so the order does not matter.
            let mut same = [a, b, c];
            same.sort_unstable();
            a != b && b != c && a != c && known.insert(same)
        })
        .flatten()
        .collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use glam::Vec3;

    /// A ball of 1 m: its upper half hangs on bone 1, the lower on bone 2.
    pub(crate) fn skinned_ball() -> (Vec<Vertex3D>, Vec<u32>) {
        const RINGS: u32 = 64;
        let vertices = (0..=RINGS).flat_map(|ring| {
            (0..RINGS).map(move |i| {
                let turn = |i: u32, whole: f32| (i as f32 / RINGS as f32 * whole).sin_cos();
                let (width, height) = turn(ring, std::f32::consts::PI);
                let (y, x) = turn(i, std::f32::consts::TAU);
                Vertex3D {
                    position: [x * width * 0.5, y * width * 0.5, height * 0.5],
                    joint_indices: [if height > 0.0 { 1 } else { 2 }, 0, 0, 0],
                    ..Default::default()
                }
            })
        });
        let indices = (0..RINGS).flat_map(|ring| {
            (0..RINGS).flat_map(move |i| {
                let at = |ring, i| ring * RINGS + i % RINGS;
                let (a, b) = (at(ring, i), at(ring, i + 1));
                let (c, d) = (at(ring + 1, i), at(ring + 1, i + 1));
                [a, c, b, b, c, d]
            })
        });
        (vertices.collect(), indices.collect())
    }

    #[test]
    fn a_vertex_moves_less_than_its_cell_and_stays_with_its_bone() {
        let (vertices, indices) = skinned_ball();
        for cell in CELLS {
            let cells = |i: u32| {
                let vertex = &vertices[i as usize];
                (vertex.position.map(|x| (x / cell).floor()), bone(vertex))
            };
            let kept: HashSet<_> = merged(&vertices, &indices, cell)
                .into_iter()
                .map(|i| {
                    let (at, bone) = cells(i);
                    (at.map(|x| x as i32), bone, i)
                })
                .collect();
            let places: HashSet<_> = kept.iter().map(|&(at, bone, _)| (at, bone)).collect();
            assert_eq!(kept.len(), places.len(), "{cell}: one vertex for each cell");
        }
    }

    /// Each level has fewer triangles, and still looks as large from every side.
    #[test]
    fn a_coarse_ball_covers_what_the_ball_does() {
        let (vertices, indices) = skinned_ball();
        let area = |indices: &[u32], along: Vec3| {
            // Of a closed shape every ray meets two sides.
            let triangles = indices.chunks_exact(3).map(|triangle| {
                let [a, b, c] =
                    [0, 1, 2].map(|i| Vec3::from(vertices[triangle[i] as usize].position));
                (b - a).cross(c - a).dot(along).abs() / 4.0
            });
            triangles.sum::<f32>()
        };
        let mut count = indices.len();
        for (level, cell) in coarse_levels(&vertices, &indices).iter().zip(CELLS) {
            assert!(!level.is_empty() && level.len() < count, "{cell}");
            count = level.len();
            for along in [Vec3::X, Vec3::Z, Vec3::new(0.6, 0.0, 0.8)] {
                let (coarse, whole) = (area(level, along), area(&indices, along));
                assert!(
                    (coarse / whole - 1.0).abs() < 0.8 * cell / 0.5 + 0.01,
                    "{cell}"
                );
            }
        }
    }

    #[test]
    fn a_rigid_mesh_has_no_coarse_levels() {
        let (mut vertices, indices) = skinned_ball();
        for vertex in &mut vertices {
            vertex.joint_indices = [0; 4];
        }
        assert!(coarse_levels(&vertices, &indices).iter().all(Vec::is_empty));
    }
}
