//! User-local editor preferences (M10 P7) — persisted to `editor_prefs.ron`
//! in the working directory (gitignored). Changes apply live and autosave
//! with a short debounce; there is no OK/Apply button.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use super::graph_prefs::GraphPrefs;
use super::play_settings::PlaySettings;
use super::recent_scenes::RecentScene;
use super::theme::EditorTheme;
use super::viewport::{GRID_SNAP_RANGE, ROTATION_SNAP_RANGE, SCALE_SNAP_RANGE};

pub const PREFS_FILE: &str = "editor_prefs.ron";

/// Bounds of the Editor Preferences ▸ Appearance "UI scale" slider.
pub const UI_SCALE_MIN: f32 = 0.75;
pub const UI_SCALE_MAX: f32 = 1.5;

/// Crusty Design System palette presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemePreset {
    #[default]
    Steel,
    Tidepool,
    Graphite,
    Rusty,
}

impl ThemePreset {
    /// Presets offered in the Editor Preferences picker. Rusty is
    /// deliberately absent (DESIGN.md ▸ Presets): it is a brand-demo preset
    /// for splash/about/marketing shots — orange survives in exactly one
    /// place, the brand mark. The constructor stays for those surfaces.
    pub const USER_SELECTABLE: [ThemePreset; 3] = [
        ThemePreset::Steel,
        ThemePreset::Tidepool,
        ThemePreset::Graphite,
    ];

    /// True for presets a user may pick in the preferences window.
    pub fn user_selectable(self) -> bool {
        Self::USER_SELECTABLE.contains(&self)
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Steel => "Steel",
            Self::Tidepool => "Tidepool",
            Self::Graphite => "Graphite",
            Self::Rusty => "Rusty",
        }
    }

    pub fn theme(&self) -> EditorTheme {
        match self {
            Self::Steel => EditorTheme::steel(),
            Self::Tidepool => EditorTheme::tidepool(),
            Self::Graphite => EditorTheme::graphite(),
            Self::Rusty => EditorTheme::rusty(),
        }
    }
}

/// All user-local editor preferences. `#[serde(default)]` keeps older files
/// parsing as fields are added.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorPrefs {
    // Appearance
    pub theme_preset: ThemePreset,
    pub popover_translucent: bool,
    /// Global UI scale, on top of the monitor's display scaling. Density
    /// presets are named values of it.
    pub ui_scale: f32,

    // Viewport — camera
    pub camera_speed: f32,
    // Older files stored an unused camera_speed_scalar of 1, which would disable Shift.
    #[serde(rename = "fly_shift_multiplier")]
    pub camera_speed_scalar: f32,
    pub mouse_sensitivity: f32,
    pub invert_y: bool,
    pub fov_deg: f32,

    // Viewport — grid & gizmos
    pub grid_visible: bool,
    pub gizmo_size: f32,

    // Snapping
    pub grid_snap_enabled: bool,
    pub rotation_snap_enabled: bool,
    pub scale_snap_enabled: bool,
    pub snap_translate: f32,
    pub snap_rotate: f32,
    pub snap_scale: f32,

    // Editing
    pub undo_limit: usize,
    /// How often unsaved work is copied to `.autosave/`. 0 is never.
    pub autosave_minutes: u32,

    // Graph editor (Task 40) — canvas zoom limits and wire routing.
    pub graph: GraphPrefs,
    pub profiler: super::profiler::ProfilerSettings,
    /// Pre-Phase-3 flat zoom fields. Read once on load, folded into `graph`
    /// by [`EditorPrefs::normalize`], never written back — so an existing
    /// prefs file keeps its canvas limits across the nesting change. `0.0`
    /// means "absent"; the old files stored a bare float, so these cannot be
    /// `Option` (RON wants `Some(..)` syntax for that).
    #[serde(rename = "graph_zoom_min", skip_serializing)]
    legacy_graph_zoom_min: f32,
    #[serde(rename = "graph_zoom_max", skip_serializing)]
    legacy_graph_zoom_max: f32,

    // Asset browser
    pub thumbnail_size: f32,

    // Console
    pub console_max_lines: usize,
    pub console_show_info: bool,
    pub console_show_warning: bool,
    pub console_show_error: bool,

    // Play (migrated from `CrustyDockLayout.play_settings`)
    pub play: PlaySettings,

    // Start screen
    pub show_start_screen: bool,
    /// Not a preference: kept when the others are reset.
    pub recent_scenes: Vec<RecentScene>,

    /// What was chosen in the command palette. Neither is this one.
    pub recent_choices: Vec<String>,
}

impl Default for EditorPrefs {
    fn default() -> Self {
        Self {
            theme_preset: ThemePreset::Steel,
            popover_translucent: true,
            ui_scale: 1.0,
            camera_speed: 1.0,
            camera_speed_scalar: 4.0,
            mouse_sensitivity: 0.003,
            invert_y: false,
            fov_deg: 45.0,
            grid_visible: true,
            gizmo_size: super::viewport::GIZMO_SIZE,
            grid_snap_enabled: false,
            rotation_snap_enabled: false,
            scale_snap_enabled: false,
            snap_translate: 1.0,
            snap_rotate: 15.0,
            snap_scale: 0.1,
            undo_limit: 100,
            autosave_minutes: 5,
            graph: GraphPrefs::default(),
            profiler: Default::default(),
            legacy_graph_zoom_min: 0.0,
            legacy_graph_zoom_max: 0.0,
            thumbnail_size: 96.0,
            console_max_lines: 2000,
            console_show_info: true,
            console_show_warning: true,
            console_show_error: true,
            play: PlaySettings::default(),
            show_start_screen: true,
            recent_scenes: Vec::new(),
            recent_choices: Vec::new(),
        }
    }
}

impl EditorPrefs {
    /// Back to the defaults. What was used last is no preference and stays.
    pub fn reset(&mut self) {
        *self = Self {
            recent_scenes: std::mem::take(&mut self.recent_scenes),
            recent_choices: std::mem::take(&mut self.recent_choices),
            ..Self::default()
        };
    }

    pub fn path() -> PathBuf {
        PathBuf::from(PREFS_FILE)
    }

    /// Load, returning `(prefs, file_existed)`. A missing or unparsable file
    /// yields defaults so the caller can seed migrated values.
    pub fn load() -> (Self, bool) {
        if crate::engine::utils::user_files::ignored() {
            // "Existed", so the caller does not migrate anything into it.
            return (Self::default(), true);
        }
        match std::fs::read_to_string(Self::path()) {
            Ok(s) => match ron::from_str::<Self>(&s) {
                Ok(mut p) => {
                    p.normalize();
                    (p, true)
                }
                Err(_) => (Self::default(), false),
            },
            Err(_) => (Self::default(), false),
        }
    }

    /// Repair values a stored file may hold that the current build no longer
    /// offers. Never fails — a pref file is not worth a crash.
    fn normalize(&mut self) {
        let wires = &mut self.graph.wires;
        if std::mem::take(&mut wires.disable_pin_offset) {
            wires.horizontal_offset = 0.0;
        }
        if !self.profiler.valid() {
            self.profiler = Default::default();
        }
        if !self.theme_preset.user_selectable() {
            // Rusty was pickable before it became brand-demo-only.
            println!(
                "editor prefs: theme preset '{}' is no longer user-selectable \
                 (brand-demo only) — falling back to Steel",
                self.theme_preset.label()
            );
            self.theme_preset = ThemePreset::Steel;
        }
        if !self.ui_scale.is_finite() {
            self.ui_scale = 1.0;
        }
        self.ui_scale = self.ui_scale.clamp(UI_SCALE_MIN, UI_SCALE_MAX);
        // A step of 0 or NaN would put objects nowhere.
        let default = Self::default();
        for (step, range, usual) in [
            (
                &mut self.snap_translate,
                GRID_SNAP_RANGE,
                default.snap_translate,
            ),
            (
                &mut self.snap_rotate,
                ROTATION_SNAP_RANGE,
                default.snap_rotate,
            ),
            (&mut self.snap_scale, SCALE_SNAP_RANGE, default.snap_scale),
        ] {
            *step = match step.is_finite() {
                true => step.clamp(*range.start(), *range.end()),
                false => usual,
            };
        }
        // Fold the pre-nesting flat zoom fields into the `graph` section.
        if self.legacy_graph_zoom_min > 0.0 {
            self.graph.zoom_min = std::mem::take(&mut self.legacy_graph_zoom_min);
        }
        if self.legacy_graph_zoom_max > 0.0 {
            self.graph.zoom_max = std::mem::take(&mut self.legacy_graph_zoom_max);
        }
        let sane_zoom = self.graph.zoom_min.is_finite()
            && self.graph.zoom_max.is_finite()
            && self.graph.zoom_min > 0.0
            && self.graph.zoom_max > self.graph.zoom_min;
        if !sane_zoom {
            let d = GraphPrefs::default();
            self.graph.zoom_min = d.zoom_min;
            self.graph.zoom_max = d.zoom_max;
        }
    }

    pub fn save(&self) -> Result<(), Box<dyn std::error::Error>> {
        if crate::engine::utils::user_files::ignored() {
            return Ok(());
        }
        let ron_str = ron::ser::to_string_pretty(self, Default::default())?;
        // Atomic (39.8 §5.6) — the relaunch flow writes this then exits.
        crate::engine::utils::atomic_file::atomic_write(&Self::path(), &ron_str)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn legacy_offset() {
        let mut p: EditorPrefs =
            ron::from_str("(graph: (wires: (disable_pin_offset: true)))").unwrap();
        p.normalize();
        assert_eq!(p.graph.wires.horizontal_offset, 0.0);
        p.graph.wires.horizontal_offset = 12.0;
        assert_eq!(p.graph.wires.offset(), 12.0);
    }

    use super::*;

    #[test]
    fn rusty_is_not_user_selectable() {
        assert!(!ThemePreset::Rusty.user_selectable());
        assert_eq!(ThemePreset::USER_SELECTABLE.len(), 3);
        for t in ThemePreset::USER_SELECTABLE {
            assert!(t.user_selectable());
        }
        // The constructor stays for brand surfaces.
        let _ = ThemePreset::Rusty.theme();
    }

    /// A prefs file written before the `graph` section existed keeps its
    /// canvas zoom limits — they migrate into the nested struct rather than
    /// silently resetting.
    #[test]
    fn legacy_flat_zoom_fields_migrate_into_the_graph_section() {
        let mut p: EditorPrefs =
            ron::from_str("(graph_zoom_min: 0.4, graph_zoom_max: 1.8)").expect("legacy parse");
        p.normalize();
        assert_eq!(p.graph.zoom_min, 0.4);
        assert_eq!(p.graph.zoom_max, 1.8);
        assert_eq!(
            p.graph.wires,
            super::super::graph_prefs::WirePrefs::default()
        );
        // …and the legacy keys are not written back out.
        let text = ron::ser::to_string_pretty(&p, Default::default()).unwrap();
        assert!(
            !text.contains("graph_zoom_min"),
            "legacy key was re-serialized"
        );
        assert!(text.contains("graph:"), "graph section missing from output");
        // A nonsense range falls back to the defaults instead of breaking the
        // canvas.
        let mut bad = EditorPrefs {
            graph: GraphPrefs {
                zoom_min: 0.0,
                zoom_max: 0.0,
                ..GraphPrefs::default()
            },
            ..EditorPrefs::default()
        };
        bad.normalize();
        assert_eq!(bad.graph.zoom_min, GraphPrefs::default().zoom_min);
    }

    #[test]
    fn profiler_budget_survives_reload_and_invalid_settings_are_repaired() {
        let mut prefs = EditorPrefs::default();
        prefs.profiler.slow_threshold_ms = 33.33;
        let text = ron::to_string(&prefs).expect("write preferences");
        let mut read: EditorPrefs = ron::from_str(&text).expect("reload preferences");
        read.normalize();
        assert_eq!(read.profiler, prefs.profiler);
        read.profiler.warning_threshold_ms = 45.0;
        read.normalize();
        assert_eq!(read.profiler, EditorPrefs::default().profiler);
    }

    #[test]
    fn stored_rusty_falls_back_to_steel() {
        let mut p = EditorPrefs {
            theme_preset: ThemePreset::Rusty,
            ui_scale: 12.0,
            ..EditorPrefs::default()
        };
        p.normalize();
        assert_eq!(p.theme_preset, ThemePreset::Steel);
        assert_eq!(p.ui_scale, UI_SCALE_MAX);
    }

    #[test]
    fn a_broken_snapping_step_is_repaired() {
        let text = "(snap_translate: NaN, snap_rotate: 0.0, snap_scale: -3.0)";
        let mut p: EditorPrefs = ron::from_str(text).expect("parse");
        p.normalize();
        assert_eq!(p.snap_translate, 1.0);
        assert_eq!(p.snap_rotate, 1.0);
        assert_eq!(p.snap_scale, 0.01);

        let text = "(snap_translate: inf, snap_rotate: 1e9, snap_scale: 0.25)";
        let mut p: EditorPrefs = ron::from_str(text).expect("parse");
        p.normalize();
        assert_eq!(p.snap_translate, 1.0);
        assert_eq!(p.snap_rotate, 180.0);
        assert_eq!(p.snap_scale, 0.25, "one that is fine stays");
    }

    #[test]
    fn legacy_speed_does_not_disable_shift() {
        let mut prefs: EditorPrefs =
            ron::from_str("(camera_speed_scalar: 1.0, camera_speed: 7.0)").unwrap();
        assert_eq!(prefs.camera_speed, 7.0);
        assert_eq!(prefs.camera_speed_scalar, 4.0);
        let viewport: super::super::viewport::ViewportSettings =
            ron::from_str("(camera_speed_scalar: 1.0)").unwrap();
        assert_eq!(viewport.effective_camera_speed(), 4.0);
        prefs.camera_speed_scalar = 2.5;
        let text = ron::to_string(&prefs).unwrap();
        assert_eq!(
            ron::from_str::<EditorPrefs>(&text)
                .unwrap()
                .camera_speed_scalar,
            2.5
        );
    }
}
