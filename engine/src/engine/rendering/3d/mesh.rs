use crate::engine::rendering::rendering_3d::Vertex3D;

/// Generates a unit cube (1×1×1) centered at origin
pub fn create_cube() -> (Vec<Vertex3D>, Vec<u32>) {
    // 8 unique vertices (cube corners)
    // But we need 24 (4 per face) for proper normals
    let vertices = vec![
        // Back face (X-) - tangent points right (Y+)
        Vertex3D {
            position: [-0.5, -0.5, -0.5],
            normal: [-1.0, 0.0, 0.0],
            uv: [0.0, 1.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [-0.5, 0.5, -0.5],
            normal: [-1.0, 0.0, 0.0],
            uv: [1.0, 1.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [-0.5, 0.5, 0.5],
            normal: [-1.0, 0.0, 0.0],
            uv: [1.0, 0.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [-0.5, -0.5, 0.5],
            normal: [-1.0, 0.0, 0.0],
            uv: [0.0, 0.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            ..Default::default()
        },
        // Front face (X+) - tangent points left (Y-)
        Vertex3D {
            position: [0.5, 0.5, -0.5],
            normal: [1.0, 0.0, 0.0],
            uv: [0.0, 1.0],
            tangent: [0.0, -1.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [0.5, -0.5, -0.5],
            normal: [1.0, 0.0, 0.0],
            uv: [1.0, 1.0],
            tangent: [0.0, -1.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [0.5, -0.5, 0.5],
            normal: [1.0, 0.0, 0.0],
            uv: [1.0, 0.0],
            tangent: [0.0, -1.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [0.5, 0.5, 0.5],
            normal: [1.0, 0.0, 0.0],
            uv: [0.0, 0.0],
            tangent: [0.0, -1.0, 0.0, -1.0],
            ..Default::default()
        },
        // Right face (Y+) - tangent points forward (X+)
        Vertex3D {
            position: [-0.5, 0.5, -0.5],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0, 1.0],
            tangent: [1.0, 0.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [0.5, 0.5, -0.5],
            normal: [0.0, 1.0, 0.0],
            uv: [1.0, 1.0],
            tangent: [1.0, 0.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [0.5, 0.5, 0.5],
            normal: [0.0, 1.0, 0.0],
            uv: [1.0, 0.0],
            tangent: [1.0, 0.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [-0.5, 0.5, 0.5],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0, 0.0],
            tangent: [1.0, 0.0, 0.0, -1.0],
            ..Default::default()
        },
        // Left face (Y-) - tangent points back (X-)
        Vertex3D {
            position: [0.5, -0.5, -0.5],
            normal: [0.0, -1.0, 0.0],
            uv: [0.0, 1.0],
            tangent: [-1.0, 0.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [-0.5, -0.5, -0.5],
            normal: [0.0, -1.0, 0.0],
            uv: [1.0, 1.0],
            tangent: [-1.0, 0.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [-0.5, -0.5, 0.5],
            normal: [0.0, -1.0, 0.0],
            uv: [1.0, 0.0],
            tangent: [-1.0, 0.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [0.5, -0.5, 0.5],
            normal: [0.0, -1.0, 0.0],
            uv: [0.0, 0.0],
            tangent: [-1.0, 0.0, 0.0, -1.0],
            ..Default::default()
        },
        // Top face (Z+) - tangent points right (Y+)
        Vertex3D {
            position: [-0.5, -0.5, 0.5],
            normal: [0.0, 0.0, 1.0],
            uv: [0.0, 1.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [-0.5, 0.5, 0.5],
            normal: [0.0, 0.0, 1.0],
            uv: [1.0, 1.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [0.5, 0.5, 0.5],
            normal: [0.0, 0.0, 1.0],
            uv: [1.0, 0.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [0.5, -0.5, 0.5],
            normal: [0.0, 0.0, 1.0],
            uv: [0.0, 0.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            ..Default::default()
        },
        // Bottom face (Z-) - tangent points right (Y+)
        Vertex3D {
            position: [0.5, -0.5, -0.5],
            normal: [0.0, 0.0, -1.0],
            uv: [0.0, 1.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [0.5, 0.5, -0.5],
            normal: [0.0, 0.0, -1.0],
            uv: [1.0, 1.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [-0.5, 0.5, -0.5],
            normal: [0.0, 0.0, -1.0],
            uv: [1.0, 0.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [-0.5, -0.5, -0.5],
            normal: [0.0, 0.0, -1.0],
            uv: [0.0, 0.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            ..Default::default()
        },
    ];

    // 6 faces × 2 triangles × 3 indices = 36 indices
    let indices = vec![
        // Back
        0, 1, 2, 2, 3, 0, // Front
        4, 5, 6, 6, 7, 4, // Right
        8, 9, 10, 10, 11, 8, // Left
        12, 13, 14, 14, 15, 12, // Top
        16, 17, 18, 18, 19, 16, // Bottom
        20, 21, 22, 22, 23, 20,
    ];

    (vertices, indices)
}

/// Generates a ground plane (XY plane)
pub fn create_plane(size: f32) -> (Vec<Vertex3D>, Vec<u32>) {
    let half = size / 2.0;

    // Plane facing up (Z+) with tangent pointing right (Y+)
    let vertices = vec![
        Vertex3D {
            position: [half, -half, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [0.0, 0.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [half, half, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [1.0, 0.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [-half, half, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [1.0, 1.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            ..Default::default()
        },
        Vertex3D {
            position: [-half, -half, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv: [0.0, 1.0],
            tangent: [0.0, 1.0, 0.0, -1.0],
            ..Default::default()
        },
    ];

    let indices = vec![0, 2, 1, 2, 0, 3];

    (vertices, indices)
}

/// Well-known content-relative paths for built-in primitive meshes.
pub const PRIMITIVE_CUBE: &str = "__primitive__/Cube";
pub const PRIMITIVE_SPHERE: &str = "__primitive__/Sphere";
pub const PRIMITIVE_PLANE: &str = "__primitive__/Plane";

/// The sphere of the preview of a material, which fills the picture: that of a scene has corners
/// at this size. It is in no list, and nothing collides with it.
pub const PREVIEW_BALL: &str = "__primitive__/Preview Ball";

/// All primitive mesh paths, for UI dropdowns.
pub const PRIMITIVE_PATHS: &[&str] = &[PRIMITIVE_CUBE, PRIMITIVE_SPHERE, PRIMITIVE_PLANE];

/// Geometry for a built-in primitive mesh path, or `None` if `path` is not a
/// known primitive. The single source of truth for primitive tessellation —
/// registration, thumbnails, and collision cooking must all go through this
/// so cooked collision matches what is drawn.
pub fn create_primitive(path: &str) -> Option<(Vec<Vertex3D>, Vec<u32>)> {
    match path {
        PRIMITIVE_CUBE => Some(create_cube()),
        PRIMITIVE_SPHERE => Some(create_sphere(32, 16)),
        PRIMITIVE_PLANE => Some(create_plane(1.0)),
        PREVIEW_BALL => Some(create_sphere(64, 32)),
        _ => None,
    }
}

/// Generates a UV sphere with the given number of segments and rings. Collision is
/// cooked from it, so not with the system's `sin`, which differs from one to another.
pub fn create_sphere(segments: u32, rings: u32) -> (Vec<Vertex3D>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();

    for ring in 0..=rings {
        let theta = std::f32::consts::PI * ring as f32 / rings as f32;
        let sin_theta = libm::sinf(theta);
        let cos_theta = libm::cosf(theta);

        for seg in 0..=segments {
            let phi = 2.0 * std::f32::consts::PI * seg as f32 / segments as f32;
            let sin_phi = libm::sinf(phi);
            let cos_phi = libm::cosf(phi);

            let x = -sin_phi * sin_theta;
            let y = cos_phi * sin_theta;
            let z = cos_theta;

            let u = seg as f32 / segments as f32;
            let v = ring as f32 / rings as f32;

            // Tangent in the direction of increasing phi
            let tx = -cos_phi;
            let ty = -sin_phi;

            vertices.push(Vertex3D {
                position: [x * 0.5, y * 0.5, z * 0.5],
                normal: [x, y, z],
                uv: [u, v],
                tangent: [tx, ty, 0.0, -1.0],
                ..Default::default()
            });
        }
    }

    for ring in 0..rings {
        for seg in 0..segments {
            let curr = ring * (segments + 1) + seg;
            let next = curr + segments + 1;

            if ring != 0 {
                indices.push(curr);
                indices.push(curr + 1);
                indices.push(next);
            }
            if ring != rings - 1 {
                indices.push(curr + 1);
                indices.push(next + 1);
                indices.push(next);
            }
        }
    }

    (vertices, indices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    /// Nothing culls back faces yet, so a wrong order would not show.
    #[test]
    fn the_primitives_face_outwards() {
        for path in PRIMITIVE_PATHS {
            let (vertices, indices) = create_primitive(path).unwrap();
            for corners in indices.as_chunks::<3>().0 {
                let at = |i: usize| Vec3::from(vertices[corners[i] as usize].position);
                let normal = Vec3::from(vertices[corners[0] as usize].normal);
                // Counter-clockwise from outside. In left-handed axes that cross
                // product points inwards.
                let inwards = (at(1) - at(0)).cross(at(2) - at(0));
                assert!(inwards.dot(normal) < 0.0, "{path}: {corners:?}");
            }
        }
    }
}
