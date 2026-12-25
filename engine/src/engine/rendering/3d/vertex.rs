/// Vertex format for 3D meshes with lighting and skeletal animation support.
#[derive(
    Clone,
    Copy,
    Debug,
    vulkano::buffer::BufferContents,
    vulkano::pipeline::graphics::vertex_input::Vertex,
)]
#[repr(C)]
pub struct Vertex3D {
    #[format(R32G32B32_SFLOAT)]
    pub position: [f32; 3], // location 0: X, Y, Z position
    #[format(R32G32B32_SFLOAT)]
    pub normal: [f32; 3], // location 1: Surface normal for lighting
    #[format(R32G32_SFLOAT)]
    pub uv: [f32; 2], // location 2: Texture coordinates
    #[format(R32G32B32A32_SFLOAT)] // W component = bitangent handedness
    pub tangent: [f32; 4], // location 3
    #[format(R32G32B32A32_UINT)]
    pub joint_indices: [u32; 4], // location 4: Bone indices for skinning
    #[format(R32G32B32A32_SFLOAT)]
    pub joint_weights: [f32; 4], // location 5: Bone weights for skinning
}

impl Default for Vertex3D {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            normal: [0.0; 3],
            uv: [0.0; 2],
            tangent: [0.0; 4],
            joint_indices: [0; 4],
            joint_weights: [1.0, 0.0, 0.0, 0.0], // Identity skinning: weight on bone 0
        }
    }
}

// Bone palettes are a runtime-sized SSBO ring — see `skinning.rs`
// (Task 41.5 P1). No fixed bone cap exists anymore.
