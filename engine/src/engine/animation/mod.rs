//! Skeletal animation system.
//!
//! Provides ECS components (`SkeletonInstance`, `AnimationPlayer`) for
//! runtime skeletal animation, keyframe sampling with lerp/slerp, and
//! forward kinematics to compute world-space bone palettes for GPU skinning.

pub mod blend_space;
pub mod components;
pub mod debug_draw;
pub mod foot_placement;
#[cfg(feature = "asset-disk")]
pub mod footfall;
pub mod graph;
pub mod ik;
pub mod reload;
pub mod sampling;
pub mod system;

pub use components::{AnimationPlayer, CrossfadeState, PlaybackState, SkeletonInstance};
pub use foot_placement::FootPlacementSystem;
pub use system::AnimationUpdateSystem;
