//! Reusable editor widgets.

pub use crusty_gui::widgets::{segmented_control, segmented_control_named, segmented_width};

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

/// The colour of a game that runs or is paused, in the status bar and around the picture. Not
/// yellow for a pause: that is what is selected.
pub(super) fn play_color() -> crusty_gui::math::Color {
    super::theme::Palette::invariant_status().success
}
