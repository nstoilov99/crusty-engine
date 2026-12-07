//! Input as the client receives it from its host: the window, or a replay.
//!
//! winit's keyboard event cannot be built outside winit (`KeyEvent` has a
//! private field), so a script could never inject one. [`HostInput`] holds
//! the same facts in winit's plain value types, which can be constructed.
//! Both apps convert a window event to it at the boundary and handle input
//! in one `handle_input`; a replay calls that directly, so replayed input
//! takes the path real input takes.

use winit::event::{DeviceEvent, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key, KeyCode, ModifiersState, PhysicalKey};

#[derive(Debug, Clone, PartialEq)]
pub enum HostInput {
    Key {
        /// The key's position on the keyboard: what gameplay and the
        /// editor's hotkeys read. `None` for a key winit cannot identify.
        physical: Option<KeyCode>,
        /// What the key means in the keyboard layout: what the UI reads.
        logical: Key,
        /// The text the press types, if any.
        text: Option<String>,
        pressed: bool,
        repeat: bool,
    },
    MouseButton {
        button: MouseButton,
        pressed: bool,
    },
    /// The cursor's position in the window, in pixels.
    CursorMoved {
        x: f32,
        y: f32,
    },
    CursorLeft,
    /// Lines or pixels, as the device reported: the UI and the game scale
    /// the two differently.
    Wheel(MouseScrollDelta),
    /// The modifier keys now held. The UI takes modifiers from this, not
    /// from the key events of the modifier keys.
    Modifiers(ModifiersState),
    Focused(bool),
    /// Relative mouse motion from the device, used while the cursor is
    /// captured.
    MouseMotion {
        dx: f64,
        dy: f64,
    },
}

impl HostInput {
    /// The input in a window event; `None` for anything else (resize, file
    /// drops, redraw).
    pub fn from_window_event(event: &WindowEvent) -> Option<Self> {
        Some(match event {
            WindowEvent::KeyboardInput { event, .. } => HostInput::Key {
                physical: match event.physical_key {
                    PhysicalKey::Code(code) => Some(code),
                    PhysicalKey::Unidentified(_) => None,
                },
                logical: event.logical_key.clone(),
                text: event.text.as_ref().map(|text| text.to_string()),
                pressed: event.state == ElementState::Pressed,
                repeat: event.repeat,
            },
            WindowEvent::MouseInput { state, button, .. } => HostInput::MouseButton {
                button: *button,
                pressed: *state == ElementState::Pressed,
            },
            WindowEvent::CursorMoved { position, .. } => HostInput::CursorMoved {
                x: position.x as f32,
                y: position.y as f32,
            },
            WindowEvent::CursorLeft { .. } => HostInput::CursorLeft,
            WindowEvent::MouseWheel { delta, .. } => HostInput::Wheel(*delta),
            WindowEvent::ModifiersChanged(modifiers) => HostInput::Modifiers(modifiers.state()),
            WindowEvent::Focused(focused) => HostInput::Focused(*focused),
            _ => return None,
        })
    }

    /// The input in a device event: raw mouse motion.
    pub fn from_device_event(event: &DeviceEvent) -> Option<Self> {
        match event {
            DeviceEvent::MouseMotion { delta } => Some(HostInput::MouseMotion {
                dx: delta.0,
                dy: delta.1,
            }),
            _ => None,
        }
    }

    /// The wheel's vertical travel in the game's units: lines, with a pixel
    /// delta scaled to match.
    pub fn wheel_lines(delta: &MouseScrollDelta) -> f32 {
        match delta {
            MouseScrollDelta::LineDelta(_, y) => *y,
            MouseScrollDelta::PixelDelta(position) => position.y as f32 * 0.01,
        }
    }
}

/// `pressed` as winit's [`ElementState`], for the `InputManager`.
pub fn element_state(pressed: bool) -> ElementState {
    if pressed {
        ElementState::Pressed
    } else {
        ElementState::Released
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::dpi::PhysicalPosition;
    use winit::event::DeviceId;

    #[test]
    fn pointer_events_keep_their_values() {
        let device_id = DeviceId::dummy();
        assert_eq!(
            HostInput::from_window_event(&WindowEvent::CursorMoved {
                device_id,
                position: PhysicalPosition::new(12.5, 40.0),
            }),
            Some(HostInput::CursorMoved { x: 12.5, y: 40.0 })
        );
        assert_eq!(
            HostInput::from_window_event(&WindowEvent::MouseInput {
                device_id,
                state: ElementState::Released,
                button: MouseButton::Right,
            }),
            Some(HostInput::MouseButton {
                button: MouseButton::Right,
                pressed: false,
            })
        );
        assert_eq!(
            HostInput::from_window_event(&WindowEvent::CursorLeft { device_id }),
            Some(HostInput::CursorLeft)
        );
        assert_eq!(
            HostInput::from_window_event(&WindowEvent::Focused(false)),
            Some(HostInput::Focused(false))
        );
    }

    #[test]
    fn the_wheel_keeps_its_unit() {
        let device_id = DeviceId::dummy();
        let pixels = MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 250.0));
        let event = WindowEvent::MouseWheel {
            device_id,
            delta: pixels,
            phase: winit::event::TouchPhase::Moved,
        };
        assert_eq!(
            HostInput::from_window_event(&event),
            Some(HostInput::Wheel(pixels))
        );
        assert_eq!(HostInput::wheel_lines(&pixels), 2.5);
        assert_eq!(
            HostInput::wheel_lines(&MouseScrollDelta::LineDelta(0.0, -3.0)),
            -3.0
        );
    }

    #[test]
    fn what_is_not_input_is_left_to_the_window_handler() {
        for event in [
            WindowEvent::RedrawRequested,
            WindowEvent::CloseRequested,
            WindowEvent::Resized(winit::dpi::PhysicalSize::new(800, 600)),
            WindowEvent::HoveredFileCancelled,
        ] {
            assert_eq!(HostInput::from_window_event(&event), None);
        }
        assert_eq!(
            HostInput::from_device_event(&DeviceEvent::MouseMotion { delta: (3.0, -1.5) }),
            Some(HostInput::MouseMotion { dx: 3.0, dy: -1.5 })
        );
        assert_eq!(HostInput::from_device_event(&DeviceEvent::Added), None);
    }
}
