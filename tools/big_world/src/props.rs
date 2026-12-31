//! What stands on the ground: eight large and eight small rocks, and where each is.

use crate::random;
use game_shared::collision::heights::ground_under;
use game_shared::props::Prop;
use game_shared::world_grid::CHUNK_SIZE;
use glam::{IVec2, Vec2, Vec3, Vec4};
use rust_engine::engine::assets::model_loader::{ImportedMaterial, LoadedMesh, Model};
use rust_engine::engine::rendering::rendering_3d::Vertex3D;
use std::collections::HashMap;

/// Meshes of each of the two sorts.
pub const KINDS: usize = 8;
/// Large ones in each row of a cell, and small ones.
const LARGE: i32 = 4;
const SMALL: i32 = 8;

pub fn is_large(prop: &Prop) -> bool {
    prop.kind < KINDS as u32
}

pub fn mesh_path(kind: usize) -> String {
    let (sort, number) = match kind < KINDS {
        true => ("large", kind),
        false => ("small", kind - KINDS),
    };
    format!("models/{sort}_{number}.mesh")
}

/// Those of a cell: 16 large ones of 2 to 12 m, and 64 small ones of 0.3 to 1 m. The kinds
/// below [`KINDS`] are large. The longest side of each mesh is 1 m.
/// They stand on the ground that `height` gives.
pub fn in_cell(cell: IVec2, height: fn(IVec2) -> f32) -> Vec<Prop> {
    let mut props = Vec::with_capacity((LARGE * LARGE + SMALL * SMALL) as usize);
    for (row, first_kind, from, times) in [(LARGE, 0, 2.0, 6.0), (SMALL, KINDS, 0.3, 10.0 / 3.0)] {
        for i in 0..row * row {
            let square = cell * row + IVec2::new(i % row, i / row);
            let chance = |what: u32| random(square.x, square.y, 100 + row as u32 * 10 + what) >> 8;
            let part = |what: u32| chance(what) as f32 / (1 << 24) as f32;
            let within = Vec2::new(part(0), part(1));
            let place = (square.as_vec2() + within) * (CHUNK_SIZE / row as f32);
            // Far from the origin it can be rounded up into the next cell.
            let place = place.min((cell + 1).as_vec2() * CHUNK_SIZE - 0.001);
            props.push(Prop {
                kind: (first_kind + chance(2) as usize % KINDS) as u32,
                place: place.extend(ground(place, height)),
                heading: heading(part(3)),
                size: from * power(times, chance(4)),
            });
        }
    }
    props
}

/// Where X points after so many turns. Systems do not agree on a sine, so it is the sum of its
/// series.
fn heading(turns: f32) -> Vec2 {
    let angle = (f64::from(turns) - 0.5) * std::f64::consts::TAU;
    let (mut cosine, mut sine, mut term) = (0.0, 0.0, 1.0);
    for i in 0..15 {
        cosine += term;
        term *= angle / f64::from(i * 2 + 1);
        sine += term;
        term *= -angle / f64::from(i * 2 + 2);
    }
    // Half a turn was taken off.
    Vec2::new(-cosine as f32, -sine as f32)
}

/// How high it is under a place.
fn ground(place: Vec2, height: fn(IVec2) -> f32) -> f32 {
    ground_under(place, |at| Some(height(at))).unwrap_or(0.0)
}

/// `times` to the power of `part` / 2^24, by square roots alone, which every system rounds
/// alike. So sizes are spread evenly on a logarithmic scale.
fn power(times: f32, part: u32) -> f32 {
    let mut root = times;
    let mut power = 1.0;
    for bit in (0..24).rev() {
        root = root.sqrt();
        if part >> bit & 1 == 1 {
            power *= root;
        }
    }
    power
}

/// All sixteen, by their numbers.
pub fn meshes() -> Vec<Model> {
    (0..KINDS * 2).map(mesh).collect()
}

fn mesh(kind: usize) -> Model {
    let part = |what: i32| (random(kind as i32, what, 7) >> 8) as f32 / (1 << 24) as f32;
    // The squares along the sides of a box, which come to 1,000 to 1,200 triangles or 100 to 300.
    const LARGE: [[usize; 3]; 4] = [[10, 10, 10], [9, 9, 10], [8, 10, 11], [7, 10, 12]];
    const SMALL: [[usize; 3]; 4] = [[3, 3, 3], [4, 4, 4], [5, 4, 4], [5, 5, 5]];
    let squares = match kind < KINDS {
        true => LARGE[kind % 4],
        false => SMALL[kind % 4],
    };
    // A rock is what a few planes cut out of a ball that is not round.
    let stretch = Vec3::new(1.0, 0.6 + 0.4 * part(0), 0.5 + 0.5 * part(1));
    let planes: Vec<(Vec3, f32)> = (0..14)
        .map(|i| {
            let side = |what: i32| part(10 + i * 4 + what) * 2.0 - 1.0;
            let normal = Vec3::new(side(0), side(1), side(2) + 0.01).normalize();
            (normal, 0.6 + 0.35 * part(13 + i * 4))
        })
        .collect();
    let surface = |on_box: Vec3| {
        let direction = on_box.normalize();
        let cut = planes
            .iter()
            .map(|(normal, far)| far / direction.dot(*normal).max(0.01));
        direction * cut.fold(1.0, f32::min) * stretch
    };

    let mut vertices: Vec<Vertex3D> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    for axis in 0..3 {
        for sign in [-1.0, 1.0] {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let (columns, rows) = (squares[u], squares[v]);
            let first = vertices.len() as u32;
            let at = |column: f32, row: f32| {
                let mut on_box = Vec3::ZERO;
                on_box[axis] = sign;
                on_box[u] = column / columns as f32 * 2.0 - 1.0;
                on_box[v] = row / rows as f32 * 2.0 - 1.0;
                surface(on_box)
            };
            for row in 0..=rows {
                for column in 0..=columns {
                    let (x, y) = (column as f32, row as f32);
                    // Over the edge of this side, so that the next one has the same normal.
                    let along_u = at(x + 0.5, y) - at(x - 0.5, y);
                    let along_v = at(x, y + 0.5) - at(x, y - 0.5);
                    let normal = (along_u.cross(along_v) * sign).normalize();
                    let tangent = (along_u - normal * normal.dot(along_u)).normalize();
                    vertices.push(Vertex3D {
                        position: at(x, y).to_array(),
                        normal: normal.to_array(),
                        uv: [x / columns as f32, y / rows as f32],
                        tangent: tangent.extend(-sign).to_array(),
                        ..Default::default()
                    });
                }
            }
            let width = columns as u32 + 1;
            for i in 0..(rows * columns) as u32 {
                let a = first + i / columns as u32 * width + i % columns as u32;
                let [b, c, d] = [a + 1, a + width, a + width + 1];
                // The front of a triangle turns the other way than the axes do.
                match sign > 0.0 {
                    true => indices.extend([a, c, b, b, c, d]),
                    false => indices.extend([a, b, c, b, d, c]),
                }
            }
        }
    }

    // Where two sides meet, each has worked out a normal of its own.
    let key = |vertex: &Vertex3D| vertex.position.map(|at| (at + 0.0).to_bits());
    let mut normals: HashMap<[u32; 3], Vec3> = HashMap::new();
    for vertex in &vertices {
        *normals.entry(key(vertex)).or_default() += Vec3::from(vertex.normal);
    }
    for vertex in &mut vertices {
        let normal = normals[&key(vertex)].normalize();
        let tangent = Vec4::from(vertex.tangent);
        let along = tangent.truncate();
        let along = (along - normal * normal.dot(along)).normalize();
        vertex.normal = normal.to_array();
        vertex.tangent = along.extend(tangent.w).to_array();
    }

    let bounds = |vertices: &[Vertex3D]| {
        let places = vertices.iter().map(|v| Vec3::from(v.position));
        places.fold((Vec3::MAX, Vec3::MIN), |(low, high), at| {
            (low.min(at), high.max(at))
        })
    };
    // The longest side becomes 1 m, and it stands a little in the ground.
    let (low, high) = bounds(&vertices);
    let (middle, size) = ((low + high) * 0.5, (high - low).max_element());
    let foot = middle.truncate().extend(low.z + (high.z - low.z) * 0.15);
    for vertex in &mut vertices {
        vertex.position = ((Vec3::from(vertex.position) - foot) / size).to_array();
    }
    let (aabb_min, aabb_max) = bounds(&vertices);
    let center = (aabb_min + aabb_max) * 0.5;
    let from_center = |v: &Vertex3D| Vec3::from(v.position).distance(center);
    let mut model = Model::new(mesh_path(kind));
    model.materials.push(ImportedMaterial {
        name: "rock".into(),
        ..Default::default()
    });
    model.meshes.push(LoadedMesh {
        radius: vertices.iter().map(from_center).fold(0.0, f32::max),
        vertices,
        indices,
        material_index: Some(0),
        center,
        aabb_min,
        aabb_max,
        skinning: None,
        levels: None,
    });
    model
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::height::height;

    #[test]
    fn the_meshes_are_closed_and_have_as_many_triangles_as_the_gate_says() {
        for (kind, model) in meshes().iter().enumerate() {
            let mesh = &model.meshes[0];
            let triangles = mesh.indices.as_chunks::<3>().0;
            let wanted = if kind < KINDS {
                1_000..=1_200
            } else {
                100..=300
            };
            assert!(
                wanted.contains(&triangles.len()),
                "{kind}: {}",
                triangles.len()
            );
            let size = (mesh.aabb_max - mesh.aabb_min).max_element();
            assert!((size - 1.0).abs() < 1e-5, "{kind} is {size} m long");

            // Each edge is in two triangles, once in each direction, and the fronts look out.
            let place = |i: u32| {
                mesh.vertices[i as usize]
                    .position
                    .map(|x| (x * 1e4).round() as i32)
            };
            let mut edges: HashMap<_, (i32, i32)> = HashMap::new();
            for corners in triangles {
                for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                    let (a, b) = (place(corners[a]), place(corners[b]));
                    let edge = edges.entry((a.min(b), a.max(b))).or_default();
                    edge.0 += 1;
                    edge.1 += if a < b { 1 } else { -1 };
                }
                let [a, b, c] = corners.map(|i| Vec3::from(mesh.vertices[i as usize].position));
                let into = (b - a).cross(c - a);
                assert!(into.dot(mesh.center - a) > 0.0, "{kind}: a front looks in");
                for corner in corners {
                    let normal = Vec3::from(mesh.vertices[*corner as usize].normal);
                    assert!(into.dot(normal) < 0.0, "{kind}: a normal looks in");
                }
            }
            assert!(edges.values().all(|it| *it == (2, 0)), "{kind} has a hole");
            let mut normals = HashMap::new();
            for vertex in &mesh.vertices {
                let normal = Vec3::from(vertex.normal);
                let first = *normals
                    .entry(vertex.position.map(f32::to_bits))
                    .or_insert(normal);
                assert!(first.dot(normal) > 0.9999, "{kind} has a seam");
                let tangent = Vec4::from(vertex.tangent).truncate();
                assert!(tangent.is_normalized() && tangent.dot(normal).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn a_cell_has_as_many_props_as_the_gate_says_of_all_kinds_and_sizes() {
        let cells = (0..64).map(|i| IVec2::new(i % 8 * 16 - 64, i / 8 * 16 - 64));
        let all: Vec<_> = cells.clone().map(|cell| in_cell(cell, height)).collect();
        let mut kinds = [0; KINDS * 2];
        for (cell, props) in cells.zip(&all) {
            let large = props.iter().filter(|prop| is_large(prop)).count();
            assert_eq!((large, props.len()), (16, 80));
            for prop in props {
                kinds[prop.kind as usize] += 1;
                let from = cell.as_vec2() * CHUNK_SIZE;
                let within = prop.place.truncate() - from;
                assert!(within.min_element() >= 0.0 && within.max_element() < CHUNK_SIZE);
                let sizes = if is_large(prop) {
                    2.0..=12.0
                } else {
                    0.3..=1.0
                };
                assert!(sizes.contains(&prop.size), "{prop:?}");
            }
        }
        assert!(kinds.iter().all(|count| *count > 60), "{kinds:?}");
        // As many below the middle of the scale, which is the geometric one, as above it.
        for (large, middle) in [(true, 24f32.sqrt()), (false, 0.3f32.sqrt())] {
            let props = all.iter().flatten().filter(|prop| is_large(prop) == large);
            let sizes: Vec<_> = props.map(|prop| prop.size).collect();
            let below = sizes.iter().filter(|size| **size < middle).count() as f32;
            let part = below / sizes.len() as f32;
            assert!((part - 0.5).abs() < 0.04, "{part}");
        }
        for (turns, x, y) in [
            (0.0, 1.0, 0.0),
            (0.125, 0.5f32.sqrt(), 0.5f32.sqrt()),
            (0.25, 0.0, 1.0),
            (0.75, 0.0, -1.0),
        ] {
            let off = heading(turns).distance(Vec2::new(x, y));
            assert!(off < 1e-6, "{turns}: {off}");
        }
        // On the ground, which at a height that is stored is that height.
        assert_eq!(
            ground(Vec2::new(-30.0, 46.0), height),
            height(IVec2::new(-15, 23))
        );
    }
}
