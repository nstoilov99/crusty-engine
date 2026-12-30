pub mod action;
pub mod analog;
pub mod gamepad;
mod hidden;
pub mod host_input;
mod input_manager;
pub mod input_reader;
pub mod key_convert;

// Enhanced input modules
pub mod enhanced_action;
pub mod event;
pub mod input_file;
pub mod modifier;
pub mod pipeline;
pub mod subsystem;
pub mod trigger;
pub mod value;

pub use gamepad::GamepadState;
pub use hidden::with_input_hidden;
pub use host_input::HostInput;
pub use input_manager::InputManager;

// Enhanced re-exports
pub use enhanced_action::{
    EnhancedBinding, InputActionDefinition, InputActionSet, MappingContext, MappingContextEntry,
};
pub use event::InputEvent;
pub use modifier::InputModifier;
pub use subsystem::{EnhancedInputSystem, InputSubsystem};
pub use trigger::{ActionPhase, InputTrigger};
pub use value::{InputValue, InputValueType};
