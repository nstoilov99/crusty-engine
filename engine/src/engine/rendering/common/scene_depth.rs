//! The scene's depth is reversed, 1 at the near plane and 0 at the far one
//! ([`scene_projection`](crate::engine::camera::scene_projection)). Every pass
//! that tests against it takes its comparison from here. The shadow map, the
//! thumbnails and the asset previews have depth buffers of their own, which are
//! not reversed.

use vulkano::pipeline::graphics::depth_stencil::{CompareOp, DepthState};

/// The far plane.
pub const SCENE_DEPTH_CLEAR: f32 = 0.0;
/// Passes what is nearer than the stored depth.
pub const SCENE_DEPTH_NEARER: CompareOp = CompareOp::Greater;
/// Passes what is nearer than the stored depth or on it.
pub const SCENE_DEPTH_NEARER_OR_EQUAL: CompareOp = CompareOp::GreaterOrEqual;
/// For opaque meshes: keeps what is nearer, and stores its depth.
pub const SCENE_DEPTH_WRITE: DepthState = DepthState {
    write_enable: true,
    compare_op: SCENE_DEPTH_NEARER,
};
