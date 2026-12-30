//! Command execution context
//!
//! Provides access to engine state that commands may need to read or modify.

use crate::engine::ecs::SceneView;
use crate::engine::editor::console::LogMessage;

/// Context passed to commands during execution
///
/// Provides access to engine state that commands may need to read or modify.
/// Not all fields are always available - commands should check for None.
pub struct CommandContext<'a> {
    /// The scene, to look at.
    pub scene: Option<SceneView<'a>>,

    /// Toggle for stat fps overlay display
    pub show_stat_fps: Option<&'a mut bool>,

    /// Output log messages (commands append here)
    pub output: Vec<LogMessage>,
}

impl<'a> CommandContext<'a> {
    /// Create a minimal context (for testing or headless execution)
    pub fn minimal() -> Self {
        Self {
            scene: None,
            show_stat_fps: None,
            output: Vec::new(),
        }
    }

    /// Create a context with the scene
    pub fn with_scene(scene: SceneView<'a>) -> Self {
        Self {
            scene: Some(scene),
            show_stat_fps: None,
            output: Vec::new(),
        }
    }

    /// Create a full context with all state
    pub fn new(scene: SceneView<'a>, show_stat_fps: &'a mut bool) -> Self {
        Self {
            scene: Some(scene),
            show_stat_fps: Some(show_stat_fps),
            output: Vec::new(),
        }
    }

    /// Log an info message to command output
    pub fn log_info(&mut self, msg: impl Into<String>) {
        self.output.push(LogMessage::info(msg));
    }

    /// Log a warning message
    pub fn log_warning(&mut self, msg: impl Into<String>) {
        self.output.push(LogMessage::warning(msg));
    }

    /// Log an error message
    pub fn log_error(&mut self, msg: impl Into<String>) {
        self.output.push(LogMessage::error(msg));
    }
}
