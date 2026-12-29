//! winit → crusty-gui input translation.
//!
//! Free functions shared by the shell's window orchestration and by any
//! app-owned window that drives its own [`Context`](crate::context::Context).

use winit::event::WindowEvent;

use crate::input::{Event, Key, Modifiers, MouseButton};
use crate::math::{Pos2, Vec2};

/// Map a winit mouse button to ours.
pub fn map_mouse_button(button: winit::event::MouseButton) -> MouseButton {
    match button {
        winit::event::MouseButton::Left => MouseButton::Primary,
        winit::event::MouseButton::Right => MouseButton::Secondary,
        winit::event::MouseButton::Middle => MouseButton::Middle,
        winit::event::MouseButton::Back => MouseButton::Back,
        winit::event::MouseButton::Forward => MouseButton::Forward,
        winit::event::MouseButton::Other(n) => MouseButton::Other(n),
    }
}

/// Map winit modifier state to ours.
pub fn map_modifiers(mods: &winit::event::Modifiers) -> Modifiers {
    map_modifiers_state(mods.state())
}

/// [`map_modifiers`] from the bare state, which a host that makes its own
/// input (a replay) can construct.
pub fn map_modifiers_state(s: winit::keyboard::ModifiersState) -> Modifiers {
    let mut m = Modifiers::empty();
    m.set(Modifiers::SHIFT, s.shift_key());
    m.set(Modifiers::CTRL, s.control_key());
    m.set(Modifiers::ALT, s.alt_key());
    m.set(Modifiers::META, s.super_key());
    m
}

/// Map a winit logical key to ours.
pub fn map_key(key: &winit::keyboard::Key) -> Key {
    use winit::keyboard::{Key as WKey, NamedKey};
    match key {
        WKey::Named(named) => match named {
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Enter => Key::Enter,
            NamedKey::Tab => Key::Tab,
            NamedKey::Escape => Key::Escape,
            NamedKey::Space => Key::Space,
            NamedKey::ArrowLeft => Key::ArrowLeft,
            NamedKey::ArrowRight => Key::ArrowRight,
            NamedKey::ArrowUp => Key::ArrowUp,
            NamedKey::ArrowDown => Key::ArrowDown,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            NamedKey::Delete => Key::Delete,
            NamedKey::Insert => Key::Insert,
            NamedKey::F1 => Key::F(1),
            NamedKey::F2 => Key::F(2),
            NamedKey::F3 => Key::F(3),
            NamedKey::F4 => Key::F(4),
            NamedKey::F5 => Key::F(5),
            NamedKey::F6 => Key::F(6),
            NamedKey::F7 => Key::F(7),
            NamedKey::F8 => Key::F(8),
            NamedKey::F9 => Key::F(9),
            NamedKey::F10 => Key::F(10),
            NamedKey::F11 => Key::F(11),
            NamedKey::F12 => Key::F(12),
            _ => Key::Unknown,
        },
        // The key, not the character it types: `Shift+C` and `C` with caps
        // lock on are both the key `c`. The modifiers say the rest, and the
        // typed text arrives as its own event.
        WKey::Character(s) => s.chars().next().map(Key::of_char).unwrap_or(Key::Unknown),
        _ => Key::Unknown,
    }
}

/// Map a winit scroll delta to a scroll vector (pixel deltas are normalised
/// to line-ish units).
pub fn map_scroll(delta: winit::event::MouseScrollDelta) -> Vec2 {
    use winit::event::MouseScrollDelta;
    match delta {
        MouseScrollDelta::LineDelta(x, y) => Vec2::new(x, y),
        MouseScrollDelta::PixelDelta(p) => Vec2::new((p.x as f32) / 20.0, (p.y as f32) / 20.0),
    }
}

/// Push the [`Event::Key`] (and, on press, [`Event::Text`]) for a winit
/// keyboard event.
pub fn push_key_event(
    key_event: &winit::event::KeyEvent,
    modifiers: Modifiers,
    pending_events: &mut Vec<Event>,
) {
    push_key(
        &key_event.logical_key,
        key_event.text.as_deref(),
        matches!(key_event.state, winit::event::ElementState::Pressed),
        key_event.repeat,
        modifiers,
        pending_events,
    );
}

/// [`push_key_event`] from the parts of a key event, for a host that makes
/// its own input: a winit `KeyEvent` cannot be built outside winit.
pub fn push_key(
    logical_key: &winit::keyboard::Key,
    text: Option<&str>,
    pressed: bool,
    repeat: bool,
    modifiers: Modifiers,
    pending_events: &mut Vec<Event>,
) {
    pending_events.push(Event::Key {
        key: map_key(logical_key),
        pressed,
        repeat,
        modifiers,
    });
    // Some systems give a shortcut its letter, too. The next frame may not see any
    // more that it was one.
    let shortcut = modifiers.intersects(Modifiers::CTRL | Modifiers::META);
    if pressed
        && !shortcut
        && let Some(text) = text
    {
        pending_events.push(Event::Text(text.to_string()));
    }
}

/// A window's input queue, and the state its next event is read against:
/// where the pointer is and which modifiers are held. One method per kind
/// of input, so that every host that makes [`Event`]s, from a winit
/// [`WindowEvent`] or from input of its own, follows the same rules.
pub struct InputQueue<'a> {
    pub pointer_pos: &'a mut Option<Pos2>,
    pub modifiers: &'a mut Modifiers,
    pub events: &'a mut Vec<Event>,
}

impl InputQueue<'_> {
    pub fn cursor_moved(&mut self, pos: Pos2) {
        *self.pointer_pos = Some(pos);
        self.events.push(Event::PointerMoved(pos));
    }

    pub fn cursor_left(&mut self) {
        *self.pointer_pos = None;
        self.events.push(Event::PointerGone);
    }

    /// A press or release lands where the pointer is; with no pointer it
    /// has nowhere to land and is dropped.
    pub fn button(&mut self, button: winit::event::MouseButton, pressed: bool) {
        if let Some(pos) = *self.pointer_pos {
            self.events.push(Event::PointerButton {
                pos,
                button: map_mouse_button(button),
                pressed,
                modifiers: *self.modifiers,
            });
        }
    }

    pub fn set_modifiers(&mut self, state: winit::keyboard::ModifiersState) {
        *self.modifiers = map_modifiers_state(state);
    }

    pub fn scroll(&mut self, delta: winit::event::MouseScrollDelta) {
        self.events.push(Event::Scroll(map_scroll(delta)));
    }

    /// A key with the modifiers held at the time, and its text on a press.
    pub fn key(
        &mut self,
        logical_key: &winit::keyboard::Key,
        text: Option<&str>,
        pressed: bool,
        repeat: bool,
    ) {
        push_key(
            logical_key,
            text,
            pressed,
            repeat,
            *self.modifiers,
            self.events,
        );
    }

    /// Windows raises this for minimize and for Alt-Tab alike. Losing focus
    /// means the OS has dropped our pointer capture, so the context treats
    /// it as "dismiss every transient surface and abort any in-flight
    /// gesture". Modifiers are stale on the way out (the user may release
    /// Alt in another window), so they are cleared.
    pub fn focused(&mut self, focused: bool) {
        if !focused {
            *self.modifiers = Modifiers::empty();
        }
        self.events.push(Event::Focused(focused));
    }
}

/// Translate one winit [`WindowEvent`] into queued [`Event`]s for a window's
/// next frame, updating its pointer position and the shared modifier state.
pub fn apply_input_event(
    event: WindowEvent,
    pointer_pos: &mut Option<Pos2>,
    pending_events: &mut Vec<Event>,
    modifiers: &mut Modifiers,
) {
    let mut queue = InputQueue {
        pointer_pos,
        modifiers,
        events: pending_events,
    };
    match event {
        WindowEvent::CursorMoved { position, .. } => {
            queue.cursor_moved(Pos2::new(position.x as f32, position.y as f32));
        }
        WindowEvent::CursorLeft { .. } => queue.cursor_left(),
        WindowEvent::MouseInput { state, button, .. } => {
            queue.button(button, matches!(state, winit::event::ElementState::Pressed));
        }
        WindowEvent::ModifiersChanged(mods) => queue.set_modifiers(mods.state()),
        WindowEvent::MouseWheel { delta, .. } => queue.scroll(delta),
        WindowEvent::KeyboardInput {
            event: key_event, ..
        } => queue.key(
            &key_event.logical_key,
            key_event.text.as_deref(),
            matches!(key_event.state, winit::event::ElementState::Pressed),
            key_event.repeat,
        ),
        WindowEvent::Focused(focused) => queue.focused(focused),
        _ => {}
    }
}

/// Inject a synthetic primary-button release into a window's input queue so its
/// UI context registers the pointer coming up.
///
/// The drag-routing release arms (main tear-off, host title-drag, host tear-off)
/// consume the *real* release event themselves to resolve the drop, so it never
/// reaches [`apply_input_event`]. The window's `InputState` therefore keeps
/// `pointer_down == true`, and a press edge only fires on `pressed && !down` —
/// so the *next* real press is swallowed (it only flips `down` back), and the
/// drag/click finally registers on the second click. This is the "have to click
/// a tab twice to grab it after a tear-off / redock / upgrade" bug. The window a
/// lone tab is torn off from is the same one later promoted in place, so the
/// stuck state survives the role change — clear it here.
pub fn clear_stuck_pointer(
    pointer_pos: Option<Pos2>,
    pending_events: &mut Vec<Event>,
    modifiers: Modifiers,
) {
    pending_events.push(Event::PointerButton {
        pos: pointer_pos.unwrap_or(Pos2::ZERO),
        button: MouseButton::Primary,
        pressed: false,
        modifiers,
    });
}

/// True if the true screen-space cursor `g` falls within `window`'s outer
/// bounds (including OS chrome).
pub fn window_contains_global(window: &winit::window::Window, g: Pos2) -> bool {
    let Ok(pos) = window.outer_position() else {
        return false;
    };
    let size = window.outer_size();
    let x0 = pos.x as f32;
    let y0 = pos.y as f32;
    g.x >= x0 && g.y >= y0 && g.x < x0 + size.width as f32 && g.y < y0 + size.height as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::Key;

    #[test]
    fn a_shortcut_types_no_letter() {
        let texts = |modifiers| {
            let mut events = Vec::new();
            let key = Key::Character("s".into());
            push_key(&key, Some("s"), true, false, modifiers, &mut events);
            let texts = events.iter().filter(|e| matches!(e, Event::Text(_)));
            (texts.count(), events.len())
        };
        assert_eq!(texts(Modifiers::CTRL), (0, 1));
        assert_eq!(texts(Modifiers::META), (0, 1));
        assert_eq!(texts(Modifiers::empty()), (1, 2));
        assert_eq!(texts(Modifiers::SHIFT), (1, 2));
    }
}
