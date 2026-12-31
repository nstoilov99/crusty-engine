//! Reusable editor widgets.

pub use crusty_gui::widgets::{segmented_control, segmented_control_named, segmented_width};

use crate::engine::ecs::resources::PlayMode;

/// A button of the main toolbar, the status bar or the viewport. A click
/// leaves the keyboard alone: after it, Ctrl+Z must still undo. Tab reaches it.
pub(super) fn bar_button(
    icon: Option<&crusty_gui::paint::TextureId>,
    label: &str,
) -> crusty_gui::widgets::Button {
    crusty_gui::widgets::Button::new(label)
        .icon(icon.copied())
        .takes_focus(false)
        .tab_stop()
}

/// The colour of a play state in the toolbar and the status bar.
pub(super) fn play_color(mode: PlayMode) -> crusty_gui::math::Color {
    let status = super::theme::Palette::invariant_status();
    match mode {
        PlayMode::Edit | PlayMode::Playing => status.success,
        PlayMode::Paused => status.warning,
    }
}
