//! Coarse triangles of a skinned mesh, for the shadow cascades whose texels are
//! too large to show the whole mesh.
//!
//! A character has tens of thousands of triangles, and each cascade draws every
//! character near the camera. A coarse level merges the vertices of a small cell
//! into one of them. It uses the mesh's own vertices, so it is only a list of
//! indices, and it bends with the bones as the mesh does. Bones that enlarge the mesh
//! enlarge the cells too, and nothing takes that into account.

use super::geometry_store::{Detail, Limits};
use super::shadow::{CASCADES, DEFAULT_CASCADE_SIZES, SHADOW_MAP_SIZE};
use super::Vertex3D;
use std::collections::{HashMap, HashSet};

/// How wide a cell may be in a shadow map.
const CELL_IN_TEXELS: f32 = 1.0 / 3.0;
/// The whole mesh, and a coarse level for each outer cascade.
pub(super) const LEVELS: usize = CASCADES;
/// How wide the cells of each coarse level are, from fine to coarse, in the mesh's own
/// units, which are metres. They fit the cascades of `ShadowSettings::default`, with
/// a little room for rounding; other cascades get the level that fits them.
const CELLS: [f32; LEVELS - 1] = {
    let mut cells = [0.0; LEVELS - 1];
    let mut i = 0;
    while i < cells.len() {
        let texel = DEFAULT_CASCADE_SIZES[i + 1] / SHADOW_MAP_SIZE as f32;
        cells[i] = 0.99 * CELL_IN_TEXELS * texel;
        i += 1;
    }
    cells
};

/// The camera draws the whole mesh. The cells stand for how far off a level is: when the bones
/// bend it, it can be farther off than it is in the pose that it was made in. None is too small,
/// since its box is that of this pose.
pub(super) const DETAIL: Detail = Detail {
    errors: [0.0, CELLS[0], CELLS[1], CELLS[2]],
    camera: Limits {
        off: 0.0,
        least: 0.0,
    },
    cascade: Limits {
        off: CELL_IN_TEXELS,
        least: 0.0,
    },
};

/// Whether bones bend it.
pub(super) fn is_skinned(vertices: &[Vertex3D]) -> bool {
    let rigid = |vertex: &Vertex3D| vertex.joint_indices[0] == 0 && vertex.joint_weights[0] == 1.0;
    !vertices.iter().all(rigid)
}

/// The indices of each level, or none for a level that would not save anything,
/// and for a mesh that is not skinned.
pub(super) fn coarse_levels(vertices: &[Vertex3D], indices: &[u32]) -> [Vec<u32>; CELLS.len()] {
    crate::profile_function!();
    let broken = |&i: &u32| i as usize >= vertices.len();
    // `GeometryStore` refuses a broken mesh.
    if !is_skinned(vertices) || indices.iter().any(broken) {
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

/// The bones that move a vertex, and how much each does, in quarters. Vertices with the
/// same stay close together when the bones move apart.
fn bones(vertex: &Vertex3D) -> [(u32, u32); 4] {
    let mut bones = [0, 1, 2, 3].map(|i| {
        let quarters = (vertex.joint_weights[i] * 4.0).round() as u32;
        (
            if quarters == 0 {
                0
            } else {
                vertex.joint_indices[i]
            },
            quarters,
        )
    });
    bones.sort_unstable();
    bones
}

/// The triangles with each vertex moved to the one that stands for its cell. Those
/// that become a line or a point are gone.
fn merged(vertices: &[Vertex3D], indices: &[u32], cell: f32) -> Vec<u32> {
    struct Cell {
        sum: glam::Vec3,
        count: f32,
        nearest: (f32, u32),
    }
    let mut cells: Vec<Cell> = Vec::new();
    let mut numbers = HashMap::new();
    // By vertex, for those that a triangle has.
    let mut cell_of = vec![None; vertices.len()];
    for &i in indices {
        let (i, vertex) = (i as usize, &vertices[i as usize]);
        if cell_of[i].is_some() {
            continue;
        }
        let key = vertex.position.map(|x| (x / cell).floor() as i32);
        let number = *numbers.entry((key, bones(vertex))).or_insert(cells.len());
        if number == cells.len() {
            cells.push(Cell {
                sum: glam::Vec3::ZERO,
                count: 0.0,
                nearest: (f32::INFINITY, i as u32),
            });
        }
        cells[number].sum += glam::Vec3::from(vertex.position);
        cells[number].count += 1.0;
        cell_of[i] = Some(number);
    }
    for (i, (vertex, cell)) in vertices.iter().zip(&cell_of).enumerate() {
        let Some(cell) = cell.map(|cell: usize| &mut cells[cell]) else {
            continue;
        };
        let off = (cell.sum / cell.count).distance_squared(vertex.position.into());
        if off < cell.nearest.0 {
            cell.nearest = (off, i as u32);
        }
    }

    let mut known = HashSet::new();
    indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|triangle| {
            triangle.map(|i| cell_of[i as usize].map_or(i, |cell| cells[cell].nearest.1))
        })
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

    /// Three corners far apart, and beside each another one: of other bones, that no
    /// triangle has, and one that the corner merges with.
    #[test]
    fn only_vertices_with_the_same_bones_and_with_triangles_merge() {
        let at = |x: f32, y: f32, bone| Vertex3D {
            position: [x, y, 0.0],
            joint_indices: [bone, 0, 0, 0],
            ..Default::default()
        };
        let vertices = [
            at(0.01, 0.01, 1),
            // The same bone moves it most, but another one nearly as much.
            Vertex3D {
                joint_indices: [2, 1, 0, 0],
                joint_weights: [0.49, 0.51, 0.0, 0.0],
                ..at(0.012, 0.01, 1)
            },
            at(5.01, 0.01, 1),
            // Nearer to the middle of the cell than what the triangles have.
            at(5.012, 0.01, 1),
            at(0.01, 5.01, 1),
            at(0.012, 5.01, 1),
            at(5.014, 0.01, 1),
        ];
        let triangles = merged(&vertices, &[0, 2, 4, 1, 6, 5, 0, 6, 5], 0.019);
        let [first, second] = triangles.as_chunks::<3>().0 else {
            panic!("the third is the first again: {triangles:?}");
        };
        assert_eq!((first[0], second[0]), (0, 1), "different bones");
        assert_eq!(first[1..], second[1..], "the rest merged");
        assert_ne!(first[1], 3, "no triangle has it");
    }

    #[test]
    fn a_vertex_stays_in_its_cell() {
        let (vertices, indices) = skinned_ball();
        for cell in CELLS {
            let place = |i: &u32| {
                let vertex = &vertices[*i as usize];
                (
                    vertex.position.map(|x| (x / cell).floor() as i32),
                    bones(vertex),
                )
            };
            let kept: HashSet<_> = merged(&vertices, &indices, cell).into_iter().collect();
            assert!(kept.len() > 10, "{cell}");
            let places: HashSet<_> = kept.iter().map(place).collect();
            assert_eq!(kept.len(), places.len(), "{cell}: one for each cell");
        }
    }

    /// Each level has fewer triangles, and still looks as large from every side.
    #[test]
    fn a_coarse_ball_covers_what_the_ball_does() {
        let (vertices, indices) = skinned_ball();
        let area = |indices: &[u32], along: Vec3| {
            // Of a closed shape every ray meets two sides.
            let triangles = indices.as_chunks::<3>().0.iter().map(|triangle| {
                let [a, b, c] = triangle.map(|i| Vec3::from(vertices[i as usize].position));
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

    #[test]
    fn a_mesh_with_an_index_too_many_has_none_either() {
        let (vertices, mut indices) = skinned_ball();
        indices[7] = vertices.len() as u32;
        assert!(coarse_levels(&vertices, &indices).iter().all(Vec::is_empty));
    }
}
