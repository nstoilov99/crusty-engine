//! Input handling for the debug views

use rust_engine::engine::input::action::KeyCode;
use rust_engine::engine::rendering::rendering_3d::DebugView;
use rust_engine::InputManager;

const DIGITS: [KeyCode; 10] = [
    KeyCode::Digit0,
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
    KeyCode::Digit9,
];

/// Handle debug view toggles ([`DebugView::key`])
#[allow(dead_code)]
pub fn handle_debug_views(input: &InputManager, current_view: &mut DebugView) {
    for (view, _, label) in DebugView::ALL {
        if input.is_key_just_pressed(DIGITS[view.key()]) {
            *current_view = view;
            println!("Debug view: {label}");
            break;
        }
    }
}
