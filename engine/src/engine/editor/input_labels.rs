//! What the Input page calls things, and all that can be bound.

use crate::engine::input::action::{
    GamepadAxisType, GamepadButton, InputSource, KeyCode, MouseAxisType, MouseButton,
};
use crate::engine::input::enhanced_action::EnhancedBinding;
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
        InputModifier::Negate { .. } => "Reverse",
        InputModifier::Swizzle { .. } => "Swap axes",
        InputModifier::DeadZone { .. } => "Dead zone",
        InputModifier::Scale { .. } => "Scale",
        InputModifier::Smooth { .. } => "Smooth",
        InputModifier::ResponseCurve { .. } => "Response curve",
        InputModifier::Clamp { .. } => "Limit",
    }
}

/// A modifier with what it is set to, where one line says it.
pub(crate) fn modifier_words(m: &InputModifier) -> String {
    match m {
        InputModifier::DeadZone { lower, upper, .. } => {
            format!("{} {lower} to {upper}", modifier_label(m))
        }
        _ => modifier_label(m).to_string(),
    }
}

pub(crate) fn modifier_help(m: &InputModifier) -> &'static str {
    match m {
        InputModifier::Negate { .. } => "Up becomes down, and left becomes right",
        InputModifier::Swizzle { .. } => "The value of one axis goes to another",
        InputModifier::DeadZone { .. } => "Ignores small pushes of a stick that nobody touches",
        InputModifier::Scale { .. } => "The value is multiplied by these numbers",
        InputModifier::Smooth { .. } => "The value follows slowly. A higher speed is quicker",
        InputModifier::ResponseCurve { .. } => "Small pushes do less, for finer control",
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
        InputTrigger::Down => "While held",
        InputTrigger::Pressed => "Pressed",
        InputTrigger::Released => "Released",
        InputTrigger::Held { .. } => "Held for a time",
        InputTrigger::Tap { .. } => "Tap",
        InputTrigger::Pulse { .. } => "Repeat while held",
        InputTrigger::ChordAction { .. } => "With another action",
    }
}

pub(crate) fn trigger_help(t: &InputTrigger) -> &'static str {
    match t {
        InputTrigger::Down => "In every frame while the key is held",
        InputTrigger::Pressed => "Once, when the key goes down",
        InputTrigger::Released => "Once, when the key comes up",
        InputTrigger::Held { .. } => "Once, after the key is held for this long",
        InputTrigger::Tap { .. } => "Once, if the key comes up again before this time",
        InputTrigger::Pulse { .. } => "Again and again while the key is held. 0 times has no end",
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

/// What the game gets from it, with an example.
pub(crate) fn value_type_help(value_type: InputValueType) -> &'static str {
    match value_type {
        InputValueType::Digital => "Happens or does not happen, such as a jump.",
        InputValueType::Axis1D => "One number, such as how far a throttle is open.",
        InputValueType::Axis2D => "Two numbers, such as walking or looking around.",
        InputValueType::Axis3D => "Three numbers, such as flying.",
    }
}

pub(crate) fn swizzle_label(order: SwizzleOrder) -> &'static str {
    match order {
        SwizzleOrder::YXZ => "X and Y",
        SwizzleOrder::ZYX => "X and Z",
        SwizzleOrder::XZY => "Y and Z",
        SwizzleOrder::YZX => "X from Y, Y from Z, Z from X",
        SwizzleOrder::ZXY => "X from Z, Y from X, Z from Y",
    }
}

/// Where an input pushes the value of its action.
#[derive(Debug, PartialEq)]
pub(crate) struct Way {
    pub name: &'static str,
    /// The axis with its sign, as the code sees it.
    pub note: &'static str,
    pub amount: (f32, f32),
}

const fn way(name: &'static str, note: &'static str, x: f32, y: f32) -> Way {
    Way {
        name,
        note,
        amount: (x, y),
    }
}

const FOUR_WAYS: &[Way] = &[
    way("Up or forward", "Y +1", 0.0, 1.0),
    way("Down or back", "Y \u{2212}1", 0.0, -1.0),
    way("Left", "X \u{2212}1", -1.0, 0.0),
    way("Right", "X +1", 1.0, 0.0),
];

/// Of an input that goes both ways by itself.
const WHOLE_AXES: &[Way] = &[
    way("Left and right", "X", 1.0, 0.0),
    way("Up and down", "Y", 0.0, 1.0),
    way("Right and left", "X reversed", -1.0, 0.0),
    way("Down and up", "Y reversed", 0.0, -1.0),
];

const MORE_OR_LESS: &[Way] = &[
    way("More", "+1", 1.0, 0.0),
    way("Less", "\u{2212}1", -1.0, 0.0),
];

/// The ways that make sense for an input. None if its action has no use for one: the engine
/// takes the value of the input as it is.
pub(crate) fn ways(source: &InputSource, value_type: InputValueType) -> &'static [Way] {
    let is_axis = matches!(
        source,
        InputSource::MouseAxis(_) | InputSource::GamepadAxis(_)
    );
    match value_type {
        InputValueType::Axis2D if goes_both_ways(source) => WHOLE_AXES,
        InputValueType::Axis2D => FOUR_WAYS,
        InputValueType::Axis1D if !is_axis => MORE_OR_LESS,
        InputValueType::Digital | InputValueType::Axis1D | InputValueType::Axis3D => &[],
    }
}

fn goes_both_ways(source: &InputSource) -> bool {
    match source {
        InputSource::MouseAxis(_) => true,
        InputSource::GamepadAxis(axis) => !matches!(
            axis,
            GamepadAxisType::LeftTrigger | GamepadAxisType::RightTrigger
        ),
        InputSource::Key(_) | InputSource::MouseButton(_) | InputSource::GamepadButton(_) => false,
    }
}

/// The way of a new input: that of the stick or the mouse, or else the first one that no
/// other key of the same device has, so that W, S, A and D need no more clicks.
pub(crate) fn first_way(
    source: &InputSource,
    value_type: InputValueType,
    others: &[EnhancedBinding],
) -> (f32, f32) {
    let ways = ways(source, value_type);
    let is_upright = matches!(
        source,
        InputSource::MouseAxis(MouseAxisType::MoveY | MouseAxisType::ScrollY)
            | InputSource::GamepadAxis(GamepadAxisType::LeftStickY | GamepadAxisType::RightStickY)
    );
    if goes_both_ways(source) && is_upright && ways.len() > 1 {
        return ways[1].amount;
    }
    let is_taken = |way: &&Way| {
        let mut others = others.iter();
        others.any(|it| {
            device_label(&it.source) == device_label(source) && it.axis_contribution == way.amount
        })
    };
    let free = ways.iter().find(|way| !is_taken(way));
    // Without a number a key would not move anything.
    free.or(ways.first()).map_or((1.0, 0.0), |way| way.amount)
}

/// What the input is a part of.
pub(crate) fn device_label(source: &InputSource) -> &'static str {
    match source {
        InputSource::Key(_) => "Keyboard",
        InputSource::MouseButton(_) | InputSource::MouseAxis(_) => "Mouse",
        InputSource::GamepadButton(_) | InputSource::GamepadAxis(_) => "Gamepad",
    }
}

/// In the order in which lists show them.
const DEVICES: [&str; 3] = ["Keyboard", "Mouse", "Gamepad"];

/// The first input of each device: what a list shows of an action, which is there to say
/// which key does it on each of them.
pub(crate) fn first_of_each_device(sources: &[InputSource]) -> Vec<String> {
    let first = |device: &&str| sources.iter().find(|it| device_label(it) == *device);
    DEVICES.iter().filter_map(first).map(source_label).collect()
}

/// All of them, a line for each device.
pub(crate) fn keys_by_device(sources: &[InputSource]) -> String {
    let lines = DEVICES.iter().filter_map(|device| {
        let of_it = sources.iter().filter(|it| device_label(it) == *device);
        let keys: Vec<String> = of_it.map(source_label).collect();
        (!keys.is_empty()).then(|| format!("{device}: {}", keys.join(", ")))
    });
    lines.collect::<Vec<_>>().join("\n")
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
    fn four_new_keys_go_four_ways() {
        let [w, s, a, d] = [KeyCode::KeyW, KeyCode::KeyS, KeyCode::KeyA, KeyCode::KeyD];
        let mut bindings = Vec::new();
        for key in [w, s, a, d] {
            let source = InputSource::Key(key);
            let (x, y) = first_way(&source, InputValueType::Axis2D, &bindings);
            bindings.push(EnhancedBinding::axis_2d(source, x, y));
        }
        let ways: Vec<_> = bindings.iter().map(|it| it.axis_contribution).collect();
        assert_eq!(ways, [(0.0, 1.0), (0.0, -1.0), (-1.0, 0.0), (1.0, 0.0)]);
        let stick = InputSource::GamepadAxis(GamepadAxisType::LeftStickY);
        assert_eq!(first_way(&stick, InputValueType::Axis2D, &[]), (0.0, 1.0));
        assert_eq!(first_way(&stick, InputValueType::Axis1D, &[]), (1.0, 0.0));
    }

    #[test]
    fn a_list_shows_one_input_of_each_device() {
        let stick = InputSource::GamepadAxis(GamepadAxisType::LeftStickX);
        let [w, s] = [KeyCode::KeyW, KeyCode::KeyS].map(InputSource::Key);
        let wheel = InputSource::MouseAxis(MouseAxisType::ScrollY);
        let sources = [stick, w, s, wheel];
        assert_eq!(
            first_of_each_device(&sources),
            ["W", "Wheel", "Left stick X"]
        );
        assert_eq!(
            keys_by_device(&sources),
            "Keyboard: W, S\nMouse: Wheel\nGamepad: Left stick X"
        );
        assert!(first_of_each_device(&[]).is_empty());
    }

    #[test]
    fn every_input_is_there_once() {
        let all = all_sources();
        for (at, (_, source)) in all.iter().enumerate() {
            assert!(all[..at].iter().all(|(_, other)| other != source));
        }
    }
}
