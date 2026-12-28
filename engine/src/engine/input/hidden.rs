//! Keeping input from the game while somebody else uses it.

use super::{GamepadState, InputManager};
use crate::engine::ecs::game_world::GameWorld;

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
    use super::*;
    use winit::event::ElementState;
    use winit::keyboard::KeyCode;

    #[test]
    fn the_game_does_not_see_hidden_input_and_the_world_keeps_it() {
        let mut world = GameWorld::new();
        let mut input = InputManager::new();
        input.handle_keyboard(Some(KeyCode::Space), ElementState::Pressed);
        world.resources_mut().insert(input);
        let space = |world: &mut GameWorld| {
            let input = world.resource::<InputManager>().expect("still there");
            input.is_winit_key_pressed(KeyCode::Space)
        };

        assert!(with_input_hidden(false, &mut world, space));
        assert!(!with_input_hidden(true, &mut world, space));
        assert!(space(&mut world));
    }
}
