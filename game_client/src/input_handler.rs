//! Input handling for the debug views

use rust_engine::engine::input::action::KeyCode;
use rust_engine::engine::rendering::rendering_3d::DebugView;
use rust_engine::InputManager;

/// The keys of [`DebugView::ALL`], in its order.
const DEBUG_VIEW_KEYS: [KeyCode; DebugView::ALL.len()] = [
    KeyCode::Digit0,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
    KeyCode::Digit9,
    KeyCode::Digit1,
];

/// Handle debug view toggles ([`DEBUG_VIEW_KEYS`])
#[allow(dead_code)]
pub fn handle_debug_views(input: &InputManager, current_view: &mut DebugView) {
    for (key, (view, _, label)) in DEBUG_VIEW_KEYS.into_iter().zip(DebugView::ALL) {
        if input.is_key_just_pressed(key) {
            *current_view = view;
            println!("Debug view: {label}");
            break;
        }
    }
}
