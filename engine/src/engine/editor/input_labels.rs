//! What the Input page calls things, and all that can be bound.

use crate::engine::input::action::{
    GamepadAxisType, GamepadButton, InputSource, KeyCode, MouseAxisType, MouseButton,
};
use crate::engine::input::modifier::{CurveType, InputModifier, SwizzleOrder};
use crate::engine::input::trigger::InputTrigger;
use crate::engine::input::value::InputValueType;
use crate::engine::input::GamepadState;

// ── Enum variant tables ──

pub(crate) const VALUE_TYPES: &[InputValueType] = &[
    InputValueType::Digital,
    InputValueType::Axis1D,
    InputValueType::Axis2D,
    InputValueType::Axis3D,
];

pub(crate) const SWIZZLE_ORDERS: &[SwizzleOrder] = &[
    SwizzleOrder::YXZ,
    SwizzleOrder::ZYX,
    SwizzleOrder::XZY,
    SwizzleOrder::YZX,
    SwizzleOrder::ZXY,
];

pub(crate) const MOUSE_BUTTONS: &[MouseButton] = &[
    MouseButton::Left,
    MouseButton::Right,
    MouseButton::Middle,
    MouseButton::Back,
    MouseButton::Forward,
];

pub(crate) const MOUSE_AXES: &[MouseAxisType] = &[
    MouseAxisType::MoveX,
    MouseAxisType::MoveY,
    MouseAxisType::ScrollY,
];

pub(crate) const GAMEPAD_BUTTONS: &[GamepadButton] = &[
    GamepadButton::South,
    GamepadButton::East,
    GamepadButton::West,
    GamepadButton::North,
    GamepadButton::LeftBumper,
    GamepadButton::RightBumper,
    GamepadButton::LeftTrigger,
    GamepadButton::RightTrigger,
    GamepadButton::Select,
    GamepadButton::Start,
    GamepadButton::LeftStick,
    GamepadButton::RightStick,
    GamepadButton::DPadUp,
    GamepadButton::DPadDown,
    GamepadButton::DPadLeft,
    GamepadButton::DPadRight,
];

pub(crate) const GAMEPAD_AXES: &[GamepadAxisType] = &[
    GamepadAxisType::LeftStickX,
    GamepadAxisType::LeftStickY,
    GamepadAxisType::RightStickX,
    GamepadAxisType::RightStickY,
    GamepadAxisType::LeftTrigger,
    GamepadAxisType::RightTrigger,
];

/// All that is pressed or pushed on the gamepad.
pub(crate) fn active_on(gamepad: &GamepadState) -> Vec<InputSource> {
    let buttons = GAMEPAD_BUTTONS.iter().copied();
    let buttons = buttons.filter(|button| gamepad.is_pressed(*button));
    let axes = GAMEPAD_AXES.iter().copied();
    let axes = axes.filter(|axis| gamepad.axis_value(*axis).abs() > 0.5);
    let buttons = buttons.map(InputSource::GamepadButton);
    buttons.chain(axes.map(InputSource::GamepadAxis)).collect()
}

pub(crate) const KEY_LETTERS: &[KeyCode] = &[
    KeyCode::KeyA,
    KeyCode::KeyB,
    KeyCode::KeyC,
    KeyCode::KeyD,
    KeyCode::KeyE,
    KeyCode::KeyF,
    KeyCode::KeyG,
    KeyCode::KeyH,
    KeyCode::KeyI,
    KeyCode::KeyJ,
    KeyCode::KeyK,
    KeyCode::KeyL,
    KeyCode::KeyM,
    KeyCode::KeyN,
    KeyCode::KeyO,
    KeyCode::KeyP,
    KeyCode::KeyQ,
    KeyCode::KeyR,
    KeyCode::KeyS,
    KeyCode::KeyT,
    KeyCode::KeyU,
    KeyCode::KeyV,
    KeyCode::KeyW,
    KeyCode::KeyX,
    KeyCode::KeyY,
    KeyCode::KeyZ,
];

pub(crate) const KEY_DIGITS: &[KeyCode] = &[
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

pub(crate) const KEY_FUNCTION: &[KeyCode] = &[
    KeyCode::F1,
    KeyCode::F2,
    KeyCode::F3,
    KeyCode::F4,
    KeyCode::F5,
    KeyCode::F6,
    KeyCode::F7,
    KeyCode::F8,
    KeyCode::F9,
    KeyCode::F10,
    KeyCode::F11,
    KeyCode::F12,
];

pub(crate) const KEY_NAV: &[KeyCode] = &[
    KeyCode::Escape,
    KeyCode::Space,
    KeyCode::Enter,
    KeyCode::Backspace,
    KeyCode::Tab,
    KeyCode::Delete,
    KeyCode::Insert,
    KeyCode::Home,
    KeyCode::End,
    KeyCode::PageUp,
    KeyCode::PageDown,
    KeyCode::ArrowUp,
    KeyCode::ArrowDown,
    KeyCode::ArrowLeft,
    KeyCode::ArrowRight,
];

pub(crate) const KEY_MODIFIERS: &[KeyCode] = &[
    KeyCode::ShiftLeft,
    KeyCode::ShiftRight,
    KeyCode::ControlLeft,
    KeyCode::ControlRight,
    KeyCode::AltLeft,
    KeyCode::AltRight,
    KeyCode::SuperLeft,
    KeyCode::SuperRight,
];

pub(crate) const KEY_PUNCTUATION: &[KeyCode] = &[
    KeyCode::Comma,
    KeyCode::Period,
    KeyCode::Semicolon,
    KeyCode::Quote,
    KeyCode::BracketLeft,
    KeyCode::BracketRight,
    KeyCode::Backslash,
    KeyCode::Slash,
    KeyCode::Minus,
    KeyCode::Equal,
    KeyCode::Backquote,
];

// ── Labels ──

/// `ability_1` as people write it: `Ability 1`.
pub(crate) fn pretty_name(name: &str) -> String {
    let words = name.replace(['_', '-'], " ");
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

pub(crate) fn modifier_label(m: &InputModifier) -> &'static str {
    match m {
        InputModifier::Negate { .. } => "Negate",
        InputModifier::Swizzle { .. } => "Swap axes",
        InputModifier::DeadZone { .. } => "Dead zone",
        InputModifier::Scale { .. } => "Scale",
        InputModifier::Smooth { .. } => "Smooth",
        InputModifier::ResponseCurve { .. } => "Curve",
        InputModifier::Clamp { .. } => "Clamp",
    }
}

pub(crate) fn modifier_help(m: &InputModifier) -> &'static str {
    match m {
        InputModifier::Negate { .. } => "Up is down, and left is right",
        InputModifier::Swizzle { .. } => "The value of one axis goes to another",
        InputModifier::DeadZone { .. } => {
            "Less than the first number is nothing, more than the second is all"
        }
        InputModifier::Scale { .. } => "The value is multiplied by these numbers",
        InputModifier::Smooth { .. } => "The value follows slowly. A larger number is quicker",
        InputModifier::ResponseCurve { .. } => "A small push does less than a straight line",
        InputModifier::Clamp { .. } => "The value stays between these numbers",
    }
}

pub(crate) fn curve_label(c: &CurveType) -> &'static str {
    match c {
        CurveType::Linear => "Straight",
        CurveType::Quadratic => "Quadratic",
        CurveType::Cubic => "Cubic",
        CurveType::Custom(_) => "Custom",
    }
}

pub(crate) fn trigger_label(t: &InputTrigger) -> &'static str {
    match t {
        InputTrigger::Down => "Down",
        InputTrigger::Pressed => "Pressed",
        InputTrigger::Released => "Released",
        InputTrigger::Held { .. } => "Held",
        InputTrigger::Tap { .. } => "Tap",
        InputTrigger::Pulse { .. } => "Pulse",
        InputTrigger::ChordAction { .. } => "With another action",
    }
}

pub(crate) fn trigger_help(t: &InputTrigger) -> &'static str {
    match t {
        InputTrigger::Down => "In every frame while it is held",
        InputTrigger::Pressed => "Once, when it goes down",
        InputTrigger::Released => "Once, when it comes up",
        InputTrigger::Held { .. } => "Once, after it is held for so long",
        InputTrigger::Tap { .. } => "When it comes up again before this time",
        InputTrigger::Pulse { .. } => "Every so often while it is held. 0 times is without an end",
        InputTrigger::ChordAction { .. } => "Only while the other action happens, too",
    }
}

pub(crate) fn value_type_label(value_type: InputValueType) -> &'static str {
    match value_type {
        InputValueType::Digital => "On or off",
        InputValueType::Axis1D => "1 axis",
        InputValueType::Axis2D => "2 axes",
        InputValueType::Axis3D => "3 axes",
    }
}

/// What the input is a part of.
pub(crate) fn device_label(source: &InputSource) -> &'static str {
    match source {
        InputSource::Key(_) => "Keyboard",
        InputSource::MouseButton(_) | InputSource::MouseAxis(_) => "Mouse",
        InputSource::GamepadButton(_) | InputSource::GamepadAxis(_) => "Gamepad",
    }
}

/// What is on the key, or what the button is called.
pub(crate) fn source_label(source: &InputSource) -> String {
    match source {
        InputSource::Key(key) => key_label(*key),
        InputSource::MouseButton(button) => format!("{button:?} button"),
        InputSource::MouseAxis(axis) => match axis {
            MouseAxisType::MoveX => "Mouse X".into(),
            MouseAxisType::MoveY => "Mouse Y".into(),
            MouseAxisType::ScrollY => "Wheel".into(),
        },
        InputSource::GamepadButton(button) => match button {
            GamepadButton::South => "A / Cross".into(),
            GamepadButton::East => "B / Circle".into(),
            GamepadButton::West => "X / Square".into(),
            GamepadButton::North => "Y / Triangle".into(),
            other => spaced(&format!("{other:?}")),
        },
        InputSource::GamepadAxis(axis) => spaced(&format!("{axis:?}")),
    }
}

fn key_label(key: KeyCode) -> String {
    let name = format!("{key:?}");
    let sides = [
        ("Shift", "Shift"),
        ("Control", "Ctrl"),
        ("Alt", "Alt"),
        ("Super", "Super"),
    ];
    for (code, label) in sides {
        if let Some(side) = name.strip_prefix(code) {
            return format!("{side} {label}");
        }
    }
    let sign = match key {
        KeyCode::Comma => ",",
        KeyCode::Period => ".",
        KeyCode::Semicolon => ";",
        KeyCode::Quote => "'",
        KeyCode::BracketLeft => "[",
        KeyCode::BracketRight => "]",
        KeyCode::Backslash => "\\",
        KeyCode::Slash => "/",
        KeyCode::Minus => "-",
        KeyCode::Equal => "=",
        KeyCode::Backquote => "`",
        KeyCode::Escape => "Esc",
        KeyCode::Delete => "Del",
        _ => {
            let prefixes = ["Key", "Digit", "Arrow"];
            let short = prefixes.iter().find_map(|it| name.strip_prefix(it));
            return spaced(short.unwrap_or(&name));
        }
    };
    sign.into()
}

/// `LeftStickX` as `Left stick x`, with the last letter as it is.
fn spaced(name: &str) -> String {
    let mut words = String::new();
    let count = name.chars().count();
    for (at, letter) in name.chars().enumerate() {
        let is_next = letter.is_uppercase() && at > 0;
        if is_next {
            words.push(' ');
        }
        match is_next && at + 1 < count {
            true => words.extend(letter.to_lowercase()),
            false => words.push(letter),
        }
    }
    words
}

/// All that can be bound, by its group.
pub(crate) fn all_sources() -> Vec<(&'static str, InputSource)> {
    let keys = [
        ("Letters", KEY_LETTERS),
        ("Digits", KEY_DIGITS),
        ("Function keys", KEY_FUNCTION),
        ("Moving and editing", KEY_NAV),
        ("Shift, Ctrl, Alt", KEY_MODIFIERS),
        ("Signs", KEY_PUNCTUATION),
    ];
    let keys = keys.into_iter().flat_map(|(group, keys)| {
        let keys = keys.iter().copied().map(InputSource::Key);
        keys.map(move |key| (group, key))
    });
    fn of<T: Copy>(
        group: &'static str,
        all: &'static [T],
        source: fn(T) -> InputSource,
    ) -> impl Iterator<Item = (&'static str, InputSource)> {
        all.iter().map(move |it| (group, source(*it)))
    }
    keys.chain(of("Mouse", MOUSE_BUTTONS, InputSource::MouseButton))
        .chain(of("Mouse", MOUSE_AXES, InputSource::MouseAxis))
        .chain(of("Gamepad", GAMEPAD_BUTTONS, InputSource::GamepadButton))
        .chain(of("Gamepad", GAMEPAD_AXES, InputSource::GamepadAxis))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_are_called_what_people_call_them() {
        assert_eq!(pretty_name("next_target"), "Next target");
        for (source, label) in [
            (InputSource::Key(KeyCode::KeyW), "W"),
            (InputSource::Key(KeyCode::Digit1), "1"),
            (InputSource::Key(KeyCode::ControlLeft), "Left Ctrl"),
            (InputSource::Key(KeyCode::PageUp), "Page up"),
            (InputSource::Key(KeyCode::F12), "F12"),
            (InputSource::Key(KeyCode::ArrowUp), "Up"),
            (
                InputSource::GamepadAxis(GamepadAxisType::LeftStickX),
                "Left stick X",
            ),
        ] {
            assert_eq!(source_label(&source), label);
        }
    }

    #[test]
    fn every_input_is_there_once() {
        let all = all_sources();
        for (at, (_, source)) in all.iter().enumerate() {
            assert!(all[..at].iter().all(|(_, other)| other != source));
        }
    }
}
