//! Viewport systems for editor
//!
//! This module contains:
//! - EditorCamera: Unreal-style camera controls (fly, orbit, pan)
//! - GizmoHandler: Transform gizmo integration
//! - marks: where what has no mesh is, and how far it reaches
//! - pick: which entity is under the pointer
//! - Settings: Persisted viewport settings
//!
//! The old toolbar (`toolbar.rs`) was removed; `viewport_crusty` has its own.

mod camera_controller;
mod gizmo_handler;
mod marks;
mod pick;
mod settings;

pub use camera_controller::{CameraControlMode, CameraPose, EditorCamera};
pub use gizmo_handler::{middle_of, GizmoHandler, GizmoInteractionResult, GIZMO_SIZE};
pub use marks::{fan_out, mark_at, mark_names, marks, reach_of, seen_parts, Mark, MARK_HIT};
pub use pick::{in_box, pick, PickGeometry, PickSource};
pub use settings::{
    GizmoMode, GizmoOrientation, Shading, ToolMode, ViewportSettings, CAMERA_SPEED_VALUES,
    GRID_SNAP_RANGE, GRID_SNAP_VALUES, RENDER_SCALE_VALUES, ROTATION_SNAP_RANGE,
    ROTATION_SNAP_VALUES, SCALE_SNAP_RANGE, SCALE_SNAP_VALUES,
};
