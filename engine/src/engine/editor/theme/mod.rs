//! Editor theme system — design tokens, typography, density.
//!
//! [`tokens`] is the single source of color and metrics (landed from
//! `docs/mockup/theme.rs`); everything else here is the engine-side wiring.
//! The canonical theme instance lives in `EditorServices`. `gui/crusty.rs`
//! reads the tokens directly to build a crusty-gui [`Style`] each frame.
//!
//! **Scale model.** Everything here is in points. The user's UI scale and the
//! display scaling of the monitor multiply the finished layout as a whole
//! (`CrustyGui::request_scale`), so no token and no panel scales by itself. The
//! density presets are named UI scales: Compact 0.85 / Comfortable 1.0 /
//! Spacious 1.15.
//!
//! Flat-design rule (DESIGN.md core rule 1): there are no shadow tokens. The
//! old `ShadowTokens` had no consumers and was removed with the reconcile.

use crate::engine::ecs::resources::PlayMode;

pub mod density;
pub mod tokens;
pub mod typography;

pub use density::{Density, SpacingTokens};
pub use tokens::{
    asset_color, asset_deep_color, category_color, category_tag_color, contrast_ratio,
    domain_ramp_index, grid_major, grid_minor, neutral, pin_color, ramp, wire_color, Accents, Axis,
    ContrastIssue, Hue, Metrics, Motion, Palette, Palettes, Selection, Status, Surfaces,
    TextColors, GRID_MAJOR_STEP, GRID_MINOR_MIN_ZOOM, GRID_MINOR_STEP, PALETTES,
};
pub use typography::Typography;

/// State color kinds for semantic UI indicators.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StateKind {
    Disabled,
    Mixed,
    Overridden,
    Error,
    Warning,
    Success,
    Info,
}

/// Central theme struct — holds all design tokens.
#[derive(Clone, Debug)]
pub struct EditorTheme {
    pub palette: Palette,
    pub motion: Motion,
    pub metrics: Metrics,
    pub typography: Typography,
    pub spacing: SpacingTokens,
}

impl EditorTheme {
    /// Steel — the design system's default preset.
    pub fn steel() -> Self {
        Self::with_palette(Palette::steel())
    }

    pub fn tidepool() -> Self {
        Self::with_palette(Palette::tidepool())
    }

    pub fn graphite() -> Self {
        Self::with_palette(Palette::graphite())
    }

    /// Rusty — brand demo only (splash/about/marketing). Deliberately absent
    /// from the Editor Preferences picker; the constructor stays so brand
    /// surfaces can ask for it explicitly.
    pub fn rusty() -> Self {
        Self::with_palette(Palette::rusty())
    }

    fn with_palette(palette: Palette) -> Self {
        Self {
            palette,
            motion: Motion::tokens(),
            metrics: Metrics::tokens(),
            typography: Typography::comfortable(),
            spacing: SpacingTokens::comfortable(),
        }
    }

    /// Default theme (Steel). Kept under the old name for existing callers.
    pub fn dark_default() -> Self {
        Self::steel()
    }

    /// Minimal fallback theme for pre-Step-1 compatibility.
    /// Used by `UiExt::theme()` when the real theme hasn't been installed yet.
    pub fn fallback() -> Self {
        Self::dark_default()
    }

    /// Verify WCAG AA compliance. Delegates to `Palette::verify_wcag_aa()`.
    pub fn verify_wcag_aa(&self) -> Vec<ContrastIssue> {
        self.palette.verify_wcag_aa()
    }

    /// Map a `StateKind` to its corresponding semantic color.
    pub fn state_color(&self, kind: StateKind) -> crusty_gui::math::Color {
        match kind {
            StateKind::Disabled => self.palette.text.disabled,
            StateKind::Mixed => self.palette.status.mixed,
            StateKind::Overridden => self.palette.status.overridden,
            StateKind::Error => self.palette.status.error,
            StateKind::Warning => self.palette.status.warning,
            StateKind::Success => self.palette.status.success,
            StateKind::Info => self.palette.status.info,
        }
    }
}

/// Green while the game runs and yellow while it is paused: the frame around
/// the viewport and the Play button.
pub(crate) fn play_state_color(mode: PlayMode) -> Option<crusty_gui::math::Color> {
    let status = Palette::invariant_status();
    match mode {
        PlayMode::Edit => None,
        PlayMode::Playing => Some(status.success),
        PlayMode::Paused => Some(status.warning),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_default_passes_wcag() {
        let theme = EditorTheme::dark_default();
        let issues = theme.verify_wcag_aa();
        assert!(
            issues.is_empty(),
            "WCAG AA failures:\n{}",
            issues
                .iter()
                .map(|i| format!("  {i}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    #[test]
    fn state_color_returns_semantic() {
        let theme = EditorTheme::dark_default();
        assert_eq!(
            theme.state_color(StateKind::Error),
            theme.palette.status.error
        );
        assert_eq!(
            theme.state_color(StateKind::Success),
            theme.palette.status.success
        );
    }
}
