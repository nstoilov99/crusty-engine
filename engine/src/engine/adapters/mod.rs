//! Coordinate system adapters for boundary conversion
//!
//! This module provides centralized coordinate conversion between:
//! - **Game/ECS space**: Z-up (X=forward, Y=right, Z=up)
//! - **Render space**: Y-up (X=right, Y=up, Z=forward) - Vulkan/OpenGL
//!
//! Physics needs no conversion: Rapier runs in Z-up game space.
//!
//! All conversion logic is centralized here to avoid scattered conversions
//! throughout the codebase and provide a single source of truth.
//!
//! # Architecture
//!
//! ```text
//! ┌─────────────────────────────────────────────┐
//! │         GAME CODE (Z-up)                    │
//! │    Transform { position, rotation, scale }  │
//! └─────────────────────────────────────────────┘
//!                        │
//!                        ▼
//!              ┌──────────────────┐
//!              │  render_adapter  │
//!              │  to_model_matrix │
//!              └──────────────────┘
//!                        │
//!                        ▼
//!              ┌──────────────────┐
//!              │  VULKAN (Y-up)   │
//!              └──────────────────┘
//! ```

pub mod render_adapter;

pub use render_adapter::*;
