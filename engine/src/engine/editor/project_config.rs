//! Project-level settings (M10 P7) — persisted to `project.ron` in the
//! project root and checked into VCS. Edits dirty the project and save with
//! Ctrl+S (never silently), unlike the user-local `editor_prefs.ron`.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use super::build_dialog::BuildTarget;
use crate::engine::physics::PhysicsSettings;
use crate::engine::plugins::PluginEntry;
use crate::engine::scene::is_prefab;

pub use crate::engine::assets::asset_source::PROJECT_FILE;

/// A constant of the server's module, shown read-only (publish the module again
/// to change it).
pub use game_shared::net::schema::WORLD_SCENE as SERVER_WORLD_SCENE;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectConfig {
    // Project
    pub name: String,
    pub version: String,

    // Maps & Modes
    pub default_scene: String,
    /// Scene the editor opens at startup; empty = `default_scene`.
    pub editor_startup_scene: String,

    // Physics (Z-up world gravity; negative = down)
    pub gravity_z: f32,
    pub fixed_timestep_hz: f32,

    // Networking (written through to `net_config.ron` on save)
    pub net_host: String,
    pub net_module: String,
    pub net_auto_connect: bool,

    // Streaming (WorldStreamer budgets)
    pub stream_r_load: i32,
    pub stream_r_unload: i32,
    pub stream_budget_ms: f32,
    pub stream_max_in_flight: usize,

    // Build defaults (seed the Build Game dialog)
    pub build_target: BuildTarget,
    pub build_output_dir: String,
    /// Files in `content/` that a package has although no scene leads to them, for code
    /// can name one too. A folder ends in `/`. `crates/cook` reads it.
    pub always_packed: Vec<String>,

    /// Plugin activation (Task 39.8). Empty = every compiled-in plugin is
    /// enabled; an absent id is enabled. Entries naming a plugin that is not
    /// in this build are kept verbatim so moving a project between builds
    /// doesn't lose the user's intent.
    pub plugins: Vec<PluginEntry>,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        let physics = PhysicsSettings::default();
        Self {
            name: "rust-engine".to_string(),
            version: "0.1.0".to_string(),
            default_scene: "scenes/main.scene".to_string(),
            editor_startup_scene: String::new(),
            gravity_z: physics.gravity_z,
            fixed_timestep_hz: physics.fixed_timestep_hz,
            net_host: game_shared::net::local::LOCAL_HOST.to_string(),
            net_module: game_shared::net::local::LOCAL_MODULE.to_string(),
            net_auto_connect: true,
            stream_r_load: 2,
            stream_r_unload: 3,
            stream_budget_ms: 1.0,
            stream_max_in_flight: 32,
            build_target: BuildTarget::Standalone,
            build_output_dir: "build/export".to_string(),
            always_packed: Vec::new(),
            plugins: Vec::new(),
        }
    }
}

/// Matches `NetConfig` in `game_client/src/net.rs`.
#[derive(Serialize)]
struct NetConfigOut<'a> {
    host: &'a str,
    module: &'a str,
    auto_connect: bool,
}

impl ProjectConfig {
    pub fn path() -> PathBuf {
        PathBuf::from(PROJECT_FILE)
    }

    pub fn load_or_default() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| ron::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn text(&self) -> ron::Result<String> {
        ron::ser::to_string_pretty(self, crate::engine::utils::project_ron::pretty())
    }

    /// Write `project.ron`, and refresh any exported `net_config.ron` in
    /// place so packaged runtimes keep reading current values.
    pub fn save(&self) -> Result<(), Box<dyn std::error::Error>> {
        let ron_str = self.text()?;
        // Atomic (39.8 §5.6): the relaunch flow saves and then exits, so this
        // file is read by the next process moments later.
        crate::engine::utils::atomic_file::atomic_write(&Self::path(), &ron_str)?;

        let net = NetConfigOut {
            host: &self.net_host,
            module: &self.net_module,
            auto_connect: self.net_auto_connect,
        };
        for dir in ["build/export-mp", "build/export"] {
            let p = PathBuf::from(dir).join("net_config.ron");
            if p.exists() {
                let s = ron::ser::to_string_pretty(&net, Default::default())?;
                crate::engine::utils::atomic_file::atomic_write(&p, s)?;
            }
        }
        Ok(())
    }

    pub fn physics(&self) -> PhysicsSettings {
        PhysicsSettings {
            gravity_z: self.gravity_z,
            fixed_timestep_hz: self.fixed_timestep_hz,
        }
    }

    /// Scene the editor should open at startup.
    pub fn startup_scene(&self) -> &str {
        // A prefab opens in a tab beside a scene.
        let mut set = [&self.editor_startup_scene, &self.default_scene].into_iter();
        let set = set.find(|it| !it.is_empty() && !is_prefab(it));
        set.map_or("scenes/main.scene", |it| it)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::plugins::ProjectPlugins;

    #[test]
    fn the_editor_starts_with_a_scene() {
        let start = |own: &str, default: &str| {
            let config = ProjectConfig {
                editor_startup_scene: own.into(),
                default_scene: default.into(),
                ..Default::default()
            };
            config.startup_scene().to_string()
        };
        assert_eq!(start("a.scene", "b.scene"), "a.scene");
        assert_eq!(start("", "b.scene"), "b.scene");
        assert_eq!(start("a.prefab", "b.scene"), "b.scene");
        assert_eq!(start("", "b.prefab"), "scenes/main.scene");
    }

    /// The game reads the file with types of its own, and takes a field it does
    /// not find for the default.
    #[test]
    fn the_game_reads_what_the_editor_writes() {
        let config = ProjectConfig {
            gravity_z: -1.62,
            fixed_timestep_hz: 120.0,
            plugins: vec![PluginEntry::new("a", false)],
            ..Default::default()
        };
        let file = ron::ser::to_string_pretty(&config, Default::default()).expect("written");
        let physics: PhysicsSettings = ron::from_str(&file).expect("read");
        assert_eq!(physics, config.physics());
        assert_ne!(physics, PhysicsSettings::default());
        let project: ProjectPlugins = ron::from_str(&file).expect("read");
        assert_eq!(project.plugins, config.plugins);
    }
}
