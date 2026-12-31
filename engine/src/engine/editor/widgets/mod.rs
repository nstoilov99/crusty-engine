//! Reusable editor widgets.

use crusty_gui::context::Ui;
use crusty_gui::math::{Color, Pos2};

use crate::engine::ecs::resources::PlayMode;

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

/// Across the dot of [`play_dot`].
pub(super) const PLAY_DOT: f32 = 7.0;

/// The colour of a game that runs. One that is paused has that of the words: green is what
/// runs, and yellow is what is selected.
pub(super) fn play_color(ui: &Ui, mode: PlayMode) -> Color {
    match mode {
        PlayMode::Paused => ui.style().palette.text,
        _ => super::theme::Palette::invariant_status().success,
    }
}

/// Before the word for how the game runs: full and green, or a ring while it is paused.
pub(super) fn play_dot(ui: &mut Ui, center: Pos2, mode: PlayMode) {
    const LINE: f32 = 1.5;
    let radius = PLAY_DOT * 0.5;
    let color = play_color(ui, mode);
    let mut painter = ui.painter();
    match mode {
        PlayMode::Paused => painter.circle_stroke(center, radius - LINE * 0.5, LINE, color),
        _ => painter.circle_filled(center, radius, color),
    }
}
