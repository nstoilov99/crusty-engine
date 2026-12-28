//! Tracks input state (keyboard and mouse).
//!
//! Uses engine-owned `KeyCode` and `MouseButton` internally.
//! Conversion from winit types happens at the event boundary.

use std::collections::HashSet;

use super::action;
use super::gamepad::GamepadState;
use super::key_convert;
use crate::engine::ecs::game_world::GameWorld;

/// Tracks input state (keyboard and mouse).
pub struct InputManager {
    keys_pressed: HashSet<action::KeyCode>,
    keys_just_pressed: HashSet<action::KeyCode>,
    keys_just_released: HashSet<action::KeyCode>,

    mouse_buttons_pressed: HashSet<action::MouseButton>,
    mouse_position: (f32, f32),
    mouse_delta: (f32, f32),
    scroll_delta: f32,

    raw_mouse_delta: (f32, f32),
    use_raw_mouse: bool,
}

impl Default for InputManager {
    fn default() -> Self {
        Self::new()
    }
}

impl InputManager {
    pub fn new() -> Self {
        Self {
            keys_pressed: HashSet::new(),
            keys_just_pressed: HashSet::new(),
            keys_just_released: HashSet::new(),
            mouse_buttons_pressed: HashSet::new(),
            mouse_position: (0.0, 0.0),
            mouse_delta: (0.0, 0.0),
            scroll_delta: 0.0,
            raw_mouse_delta: (0.0, 0.0),
            use_raw_mouse: false,
        }
    }

    pub fn new_frame(&mut self) {
        crate::profile_scope!("input_processing");
        self.clear_transient_state();
    }

    /// Clear per-frame input state after all systems/UI have consumed it.
    pub fn clear_transient_state(&mut self) {
        self.keys_just_pressed.clear();
        self.keys_just_released.clear();
        self.mouse_delta = (0.0, 0.0);
        self.raw_mouse_delta = (0.0, 0.0);
        self.scroll_delta = 0.0;
    }

    /// Take every key and button as up, until it is pressed again.
    pub fn release_all(&mut self) {
        self.keys_pressed.clear();
        self.mouse_buttons_pressed.clear();
        self.clear_transient_state();
    }

    /// Handle keyboard input from winit. Converts to engine KeyCode at the boundary.
    pub fn handle_keyboard(
        &mut self,
        keycode: Option<winit::keyboard::KeyCode>,
        state: winit::event::ElementState,
    ) {
        let Some(winit_key) = keycode else { return };
        let Some(engine_key) = key_convert::from_winit_keycode(winit_key) else {
            return;
        };

        match state {
            winit::event::ElementState::Pressed => {
                if !self.keys_pressed.contains(&engine_key) {
                    self.keys_just_pressed.insert(engine_key);
                }
                self.keys_pressed.insert(engine_key);
            }
            winit::event::ElementState::Released => {
                self.keys_pressed.remove(&engine_key);
                self.keys_just_released.insert(engine_key);
            }
        }
    }

    /// Handle mouse button input from winit.
    pub fn handle_mouse_button(
        &mut self,
        button: winit::event::MouseButton,
        state: winit::event::ElementState,
    ) {
        let Some(engine_btn) = key_convert::from_winit_mouse_button(button) else {
            return;
        };

        match state {
            winit::event::ElementState::Pressed => {
                self.mouse_buttons_pressed.insert(engine_btn);
            }
            winit::event::ElementState::Released => {
                self.mouse_buttons_pressed.remove(&engine_btn);
            }
        }
    }

    /// Take one input from the window or a replay. Modifier state, focus
    /// and the cursor leaving mean nothing here: keys are tracked one by
    /// one.
    pub fn handle_host_input(&mut self, input: &super::HostInput) {
        use super::host_input::{element_state, HostInput};
        match input {
            // Not a new press, also after `release_all`.
            HostInput::Key { repeat: true, .. } => {}
            HostInput::Key {
                physical, pressed, ..
            } => self.handle_keyboard(*physical, element_state(*pressed)),
            HostInput::MouseButton { button, pressed } => {
                self.handle_mouse_button(*button, element_state(*pressed));
            }
            HostInput::CursorMoved { x, y } => self.handle_mouse_move(*x, *y),
            HostInput::Wheel(delta) => self.handle_mouse_wheel(HostInput::wheel_lines(delta)),
            HostInput::MouseMotion { dx, dy } => self.handle_raw_mouse_motion(*dx, *dy),
            HostInput::CursorLeft | HostInput::Modifiers(_) | HostInput::Focused(_) => {}
        }
    }

    pub fn handle_mouse_move(&mut self, x: f32, y: f32) {
        let old_pos = self.mouse_position;
        self.mouse_position = (x, y);
        self.mouse_delta = (x - old_pos.0, y - old_pos.1);
    }

    pub fn handle_mouse_wheel(&mut self, delta: f32) {
        self.scroll_delta += delta;
    }

    pub fn handle_raw_mouse_motion(&mut self, delta_x: f64, delta_y: f64) {
        self.raw_mouse_delta.0 += delta_x as f32;
        self.raw_mouse_delta.1 += delta_y as f32;
    }

    pub fn set_use_raw_mouse(&mut self, use_raw: bool) {
        self.use_raw_mouse = use_raw;
        if use_raw {
            self.mouse_delta = (0.0, 0.0);
        } else {
            self.raw_mouse_delta = (0.0, 0.0);
        }
    }

    // === Engine KeyCode query methods ===

    pub fn is_key_pressed(&self, keycode: action::KeyCode) -> bool {
        self.keys_pressed.contains(&keycode)
    }

    pub fn is_key_just_pressed(&self, keycode: action::KeyCode) -> bool {
        self.keys_just_pressed.contains(&keycode)
    }

    pub fn is_key_just_released(&self, keycode: action::KeyCode) -> bool {
        self.keys_just_released.contains(&keycode)
    }

    /// Is mouse button pressed (engine MouseButton)?
    pub fn is_mouse_button_pressed(&self, button: action::MouseButton) -> bool {
        self.mouse_buttons_pressed.contains(&button)
    }

    /// Is mouse button pressed (winit compat)?
    pub fn is_mouse_pressed(&self, button: winit::event::MouseButton) -> bool {
        key_convert::from_winit_mouse_button(button)
            .is_some_and(|b| self.mouse_buttons_pressed.contains(&b))
    }

    pub fn mouse_position(&self) -> (f32, f32) {
        self.mouse_position
    }

    pub fn mouse_delta(&self) -> (f32, f32) {
        if self.use_raw_mouse {
            self.raw_mouse_delta
        } else {
            self.mouse_delta
        }
    }

    pub fn scroll_delta(&self) -> f32 {
        self.scroll_delta
    }

    // === Winit-compatible query methods ===

    pub fn is_winit_key_pressed(&self, keycode: winit::keyboard::KeyCode) -> bool {
        key_convert::from_winit_keycode(keycode).is_some_and(|k| self.keys_pressed.contains(&k))
    }

    pub fn is_winit_key_just_pressed(&self, keycode: winit::keyboard::KeyCode) -> bool {
        key_convert::from_winit_keycode(keycode)
            .is_some_and(|k| self.keys_just_pressed.contains(&k))
    }

    pub fn is_winit_key_just_released(&self, keycode: winit::keyboard::KeyCode) -> bool {
        key_convert::from_winit_keycode(keycode)
            .is_some_and(|k| self.keys_just_released.contains(&k))
    }
}

/// Run `game` on `world`. When `hidden`, it sees no key, mouse or gamepad,
/// while the world's own `InputManager` stays as it is for whoever else reads
/// it: that one still has the keys that are down, so call
/// [`InputManager::release_all`] before the game sees it again.
pub fn with_input_hidden<R>(
    hidden: bool,
    world: &mut GameWorld,
    game: impl FnOnce(&mut GameWorld) -> R,
) -> R {
    if !hidden {
        return game(world);
    }
    let resources = world.resources_mut();
    let input = resources.remove::<InputManager>();
    let gamepad = resources.remove::<GamepadState>();
    resources.insert(InputManager::new());

    let result = game(world);

    let resources = world.resources_mut();
    resources.remove::<InputManager>();
    if let Some(input) = input {
        resources.insert(input);
    }
    if let Some(gamepad) = gamepad {
        resources.insert(gamepad);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::super::HostInput;
    use super::*;
    use winit::keyboard::KeyCode;

    fn key(pressed: bool, repeat: bool) -> HostInput {
        HostInput::Key {
            physical: Some(KeyCode::Space),
            logical: winit::keyboard::Key::Character(" ".into()),
            text: None,
            pressed,
            repeat,
        }
    }

    #[test]
    fn the_game_does_not_see_hidden_input_and_the_world_keeps_it() {
        let mut world = GameWorld::new();
        let mut input = InputManager::new();
        input.handle_host_input(&key(true, false));
        world.resources_mut().insert(input);
        let space = |world: &mut GameWorld| {
            let input = world.resource::<InputManager>().expect("still there");
            input.is_winit_key_pressed(KeyCode::Space)
        };

        assert!(with_input_hidden(false, &mut world, space));
        assert!(!with_input_hidden(true, &mut world, space));
        assert!(space(&mut world));
    }

    #[test]
    fn a_released_key_stays_up_until_it_is_pressed_again() {
        let mut input = InputManager::new();
        input.handle_host_input(&key(true, false));
        input.handle_mouse_wheel(1.0);
        input.release_all();
        assert_eq!(input.scroll_delta(), 0.0);

        // Still held down, so the system repeats it.
        input.handle_host_input(&key(true, true));
        assert!(!input.is_winit_key_pressed(KeyCode::Space));
        assert!(!input.is_winit_key_just_pressed(KeyCode::Space));

        input.handle_host_input(&key(false, false));
        input.handle_host_input(&key(true, false));
        assert!(input.is_winit_key_just_pressed(KeyCode::Space));
    }
}
