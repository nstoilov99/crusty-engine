//! The physics constants of a project.

use super::PhysicsWorld;
use crate::engine::assets::asset_source;
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// What `project.ron` says about physics. The editor has it from its project
/// settings, the game from [`PhysicsSettings::of_game`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhysicsSettings {
    /// Along Z, m/s²; negative is down.
    pub gravity_z: f32,
    pub fixed_timestep_hz: f32,
}

impl Default for PhysicsSettings {
    fn default() -> Self {
        Self {
            gravity_z: -9.81,
            fixed_timestep_hz: 60.0,
        }
    }
}

impl PhysicsSettings {
    /// Those in the text of a `project.ron`, which may say more.
    pub fn parse(project: &str) -> Result<Self, String> {
        ron::from_str(project).map_err(|e| format!("{}: {e}", asset_source::PROJECT_FILE))
    }

    /// Those of the project that this game is of; the defaults if it has no
    /// `project.ron`.
    pub fn of_game() -> Result<Self, String> {
        match asset_source::read_project() {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("{}: {e}", asset_source::PROJECT_FILE)),
        }
    }

    pub fn apply(&self, physics: &mut PhysicsWorld) {
        physics.set_gravity(Vec3::new(0.0, 0.0, self.gravity_z));
        physics.set_timestep(1.0 / self.fixed_timestep_hz.max(1.0));
    }

    /// A physics world with these and no bodies.
    pub fn world(&self) -> PhysicsWorld {
        let mut physics = PhysicsWorld::new();
        self.apply(&mut physics);
        physics
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_read_from_a_project_that_says_more() {
        let project = r#"(name: "p", build_target: Standalone, gravity_z: -1.62,
            plugins: [(id: "a", enabled: false)])"#;
        let settings = PhysicsSettings::parse(project).expect("read");
        let moon = PhysicsSettings {
            gravity_z: -1.62,
            ..Default::default()
        };
        assert_eq!(settings, moon);
        assert!(PhysicsSettings::parse("(gravity_z: down)").is_err());
    }

    #[test]
    fn a_new_physics_world_has_them() {
        let settings = PhysicsSettings {
            gravity_z: -1.62,
            fixed_timestep_hz: 120.0,
        };
        let physics = settings.world();
        assert_eq!(physics.gravity(), Vec3::new(0.0, 0.0, -1.62));
        assert_eq!(physics.fixed_dt(), 1.0 / 120.0);
    }
}
