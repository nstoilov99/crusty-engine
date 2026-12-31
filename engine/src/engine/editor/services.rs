//! Central editor services container
//!
//! `EditorServices` is the canonical owner of editor-only state that doesn't
//! belong to any single panel. Constructed once at editor startup in `app.rs`
//! and threaded through `EditorContext<'a>` to all panels.

use std::sync::Arc;

use super::command_palette::CommandPalette;
use super::dialogs::DialogStack;
use super::dirty_state::DirtyState;
use super::keymap::Keymap;
use super::theme::EditorTheme;
use super::toasts::ToastStack;

/// Central owner of editor-wide services and state.
pub struct EditorServices {
    /// Canonical theme instance.
    pub theme: Arc<EditorTheme>,
    /// Global dirty-state tracker for editor-owned assets.
    pub dirty: DirtyState,
    /// Central modal stack for editor confirmation flows.
    pub dialogs: DialogStack,
    /// Toast notifications shown over the editor UI.
    pub toasts: ToastStack,
    /// Keyboard bindings as data — the compiled-in preset overlaid with the
    /// user's `keymap.ron`. Nothing dispatches through it yet; the consumers
    /// (menus, tooltips, preferences, the cheat sheet) land in B2.
    pub keymap: Keymap,
    /// The one that is open, for commands or for something to choose.
    pub palette: CommandPalette,
}

impl EditorServices {
    /// Create a new `EditorServices` with the default dark theme.
    pub fn new() -> Self {
        Self {
            theme: Arc::new(EditorTheme::dark_default()),
            dirty: DirtyState::new(),
            dialogs: DialogStack::new(),
            toasts: ToastStack::new(),
            keymap: Keymap::default(),
            palette: CommandPalette::default(),
        }
    }

    /// Read `keymap.ron` over the compiled-in preset, surfacing any problem on
    /// the console *and* as a toast. A bad or conflicting file is never fatal:
    /// [`Keymap::load`] hands back working defaults, because an editor that
    /// refuses to open is a worse outcome than one with the stock bindings.
    pub fn load_keymap(&mut self) {
        let (keymap, problems) = Keymap::load();
        self.keymap = keymap;
        for p in &problems {
            println!("keymap: {p}");
        }
        if let Some(first) = problems.first() {
            let msg = if problems.len() > 1 {
                format!("{first} (+{} more — see the console)", problems.len() - 1)
            } else {
                first.clone()
            };
            self.toasts.warning(msg);
        }
    }
}

impl Default for EditorServices {
    fn default() -> Self {
        Self::new()
    }
}
