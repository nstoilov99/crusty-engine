//! Gameplay component types — pure data, zero engine dependencies.
//!
//! Serialized fields are the authoring config; `#[schema(transient)]` fields are
//! per-frame runtime state written by the `game_client` systems and never
//! reach a scene file.

use schema::{Components, Schema};

/// Every component here that a scene can hold.
pub fn register(components: &mut impl Components) {
    components.add::<CharacterMovement>();
    components.add::<PlayerInput>();
    components.add::<OrbitCamera>();
}

// ---------------------------------------------------------------------------
// CharacterMovement
// ---------------------------------------------------------------------------

/// Velocity-set character controller config + runtime state (Task 41.6 D2).
///
/// Lives on the entity that carries the Rapier capsule (`RigidBody` +
/// `Collider`). Written by `PlayerInputSystem` (intent) and
/// `CharacterMovementSystem` (state); read by the anim bridge.
#[derive(Debug, Clone, Schema)]
#[schema(group = "Physics")]
pub struct CharacterMovement {
    /// Horizontal speed with no sprint, m/s.
    #[schema(range(0.0..=50.0), unit = "m/s", group = "Speeds")]
    pub walk_speed: f32,
    /// Horizontal speed while sprinting, m/s.
    #[schema(range(0.0..=50.0), unit = "m/s", group = "Speeds")]
    pub run_speed: f32,
    /// Horizontal acceleration toward the desired velocity, m/s².
    #[schema(range(0.0..=500.0), unit = "m/s²", label = "Acceleration", group = "Response")]
    pub accel: f32,
    /// Horizontal deceleration when there is no input, m/s².
    #[schema(range(0.0..=500.0), unit = "m/s²", label = "Deceleration", group = "Response")]
    pub decel: f32,
    /// Apex height of a grounded jump, metres; the controller derives the
    /// take-off speed from the physics gravity (see [`jump_velocity`]).
    #[schema(range(0.0..=20.0), unit = "m", group = "Traversal")]
    pub jump_height: f32,
    /// Orient-to-movement turn rate, degrees/s.
    #[schema(range(0.0..=3600.0), unit = "°/s", group = "Response")]
    pub turn_rate_deg: f32,
    /// Highest ledge the step assist will hop, metres above the feet.
    #[schema(range(0.0..=2.0), unit = "m", group = "Traversal")]
    pub step_height: f32,
    /// Capsule friction while grounded with no input (0 while moving; the
    /// collider's combine rule is `Min`, so the surface caps it).
    #[schema(range(0.0..=2.0), group = "Traversal")]
    pub standing_friction: f32,

    /// Camera-relative movement intent in the XY plane, magnitude ≤ 1.
    #[schema(transient, label = "Move Input")]
    pub desired_dir: [f32; 2],
    /// Sprint held this frame.
    #[schema(transient, label = "Sprint")]
    pub run: bool,
    /// Jump pressed this frame; consumed by the movement system.
    #[schema(transient, label = "Jump")]
    pub jump_requested: bool,
    /// Ground probe hit this frame.
    #[schema(transient)]
    pub grounded: bool,
    /// Horizontal speed of the velocity set this frame, m/s.
    #[schema(transient, unit = "m/s", label = "Speed")]
    pub horizontal_speed: f32,
    /// Velocity set this frame, Z-up game space, m/s.
    #[schema(transient, unit = "m/s")]
    pub velocity: [f32; 3],
    /// Seconds left during which the ground probe, ground snap and step
    /// assist are suppressed after a jump (the physics step is fixed-rate,
    /// so the probe would still see the ground for a frame or two).
    #[schema(transient, unit = "s")]
    pub jump_hold: f32,
    /// Feet height (world Z) the step assist is lifting toward; `None` when
    /// no step is being climbed. Set when a step is detected ahead, cleared
    /// once the feet clear it or the input stops.
    #[schema(transient, unit = "m")]
    pub step_lift_target: Option<f32>,
}

impl Default for CharacterMovement {
    fn default() -> Self {
        Self {
            walk_speed: 1.6,
            run_speed: 4.5,
            accel: 20.0,
            decel: 30.0,
            jump_height: 1.6,
            turn_rate_deg: 720.0,
            step_height: 0.35,
            standing_friction: 1.0,
            desired_dir: [0.0; 2],
            run: false,
            jump_requested: false,
            grounded: false,
            horizontal_speed: 0.0,
            velocity: [0.0; 3],
            jump_hold: 0.0,
            step_lift_target: None,
        }
    }
}

/// Take-off speed that reaches `height` metres under `gravity` m/s²
/// (sign-agnostic): `sqrt(2 · |g| · h)`. Non-positive heights give 0.
pub fn jump_velocity(height: f32, gravity: f32) -> f32 {
    (2.0 * gravity.abs() * height.max(0.0)).sqrt()
}

// ---------------------------------------------------------------------------
// PlayerInput
// ---------------------------------------------------------------------------

/// Input configuration for a player-controlled entity.
#[derive(Debug, Clone, Schema)]
#[schema(group = "Gameplay")]
pub struct PlayerInput {
    pub mapping_context: String,
    pub move_action: String,
    pub look_action: String,
    pub jump_action: String,
    pub sprint_action: String,
    #[schema(transient)]
    pub context_active: bool,
}

impl Default for PlayerInput {
    fn default() -> Self {
        Self {
            mapping_context: "gameplay".to_string(),
            move_action: "move".to_string(),
            look_action: "look".to_string(),
            jump_action: "jump".to_string(),
            sprint_action: "sprint".to_string(),
            context_active: false,
        }
    }
}

// ---------------------------------------------------------------------------
// OrbitCamera
// ---------------------------------------------------------------------------

/// Third-person orbit camera config + runtime state (Task 41.6 D3).
///
/// Lives on the `Camera` entity, not parented to the target — the boom is
/// computed. `target` is the followed entity's GUID (`EntityGuid.0`); `None`
/// means "the first `CharacterMovement` entity".
#[derive(Debug, Clone, Schema)]
#[schema(group = "Cameras")]
pub struct OrbitCamera {
    /// Whom it follows. When not set, the first one with a Character Movement.
    pub target: Option<uuid::Uuid>,
    /// Boom length, metres; scroll zoom clamps it to `[min, max]_distance`.
    #[schema(range(0.0..=100.0), unit = "m", group = "Boom")]
    pub distance: f32,
    #[schema(range(0.0..=100.0), unit = "m", at_most = "max_distance", group = "Boom")]
    pub min_distance: f32,
    #[schema(range(0.0..=100.0), unit = "m", group = "Boom")]
    pub max_distance: f32,
    /// Pivot above the target's origin, metres.
    #[schema(range(-10.0..=10.0), unit = "m", group = "Framing")]
    pub pivot_height: f32,
    /// Pivot offset along the camera's right axis, metres.
    #[schema(range(-10.0..=10.0), unit = "m", group = "Framing")]
    pub shoulder: f32,
    /// Radians per `look` axis unit.
    #[schema(range(0.0..=0.1), unit = "rad", group = "Look")]
    pub sensitivity: f32,
    #[schema(degrees, range(-89.0..=89.0), at_most = "pitch_max_deg", group = "Look")]
    pub pitch_min_deg: f32,
    #[schema(degrees, range(-89.0..=89.0), group = "Look")]
    pub pitch_max_deg: f32,

    /// Heading in the XY plane, radians (0 = +X). `PlayerInputSystem`
    /// reads this for camera-relative movement.
    #[schema(transient, radians)]
    pub yaw: f32,
    /// Elevation, radians, positive looks up.
    #[schema(transient, radians)]
    pub pitch: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            target: None,
            distance: 3.5,
            min_distance: 1.5,
            max_distance: 8.0,
            pivot_height: 1.4,
            shoulder: 0.4,
            sensitivity: 0.003,
            pitch_min_deg: -60.0,
            pitch_max_deg: 70.0,
            yaw: 0.0,
            pitch: 0.0,
        }
    }
}

// ---------------------------------------------------------------------------
// NetProxy
// ---------------------------------------------------------------------------

/// Marker on client-side proxies of replicated net entities (contract §2.1).
/// Spawned/despawned only by the replication system; the scene serializer
/// skips any entity carrying it. Deliberately not a component of a scene file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetProxy {
    pub realm_id: u32,
    pub entity_id: u64,
    pub generation: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use schema::Data;

    #[test]
    fn default_character_movement_values() {
        let cm = CharacterMovement::default();
        assert_eq!(cm.walk_speed, 1.6);
        assert_eq!(cm.run_speed, 4.5);
        assert_eq!(cm.jump_height, 1.6);
        assert_eq!(cm.step_height, 0.35);
        assert_eq!(cm.standing_friction, 1.0);
        assert!(!cm.grounded && !cm.jump_requested && !cm.run);
        assert_eq!(cm.desired_dir, [0.0; 2]);
    }

    #[test]
    fn runtime_fields_do_not_reach_a_file() {
        let cm = CharacterMovement {
            walk_speed: 2.0,
            jump_requested: true,
            grounded: true,
            ..Default::default()
        };
        let value = cm.to_value();
        assert!(value.field("walk_speed").is_some());
        assert!(value.field("jump_requested").is_none() && value.field("grounded").is_none());
        let back = CharacterMovement::from_value(&value, &mut Default::default());
        let back = back.expect("a value of its type");
        assert_eq!(back.walk_speed, 2.0);
        assert!(!back.jump_requested && !back.grounded);
    }

    #[test]
    fn jump_velocity_reaches_the_default_height_under_standard_gravity() {
        let g = 9.81;
        let v = jump_velocity(CharacterMovement::default().jump_height, g);
        assert!((v - 5.6).abs() < 0.05, "v = {v}");
        // Apex of a ballistic arc: h = v² / 2g — the height round-trips.
        assert!((v * v / (2.0 * g) - 1.6).abs() < 1e-5);
        // Sign-agnostic (the engine's gravity vector is negative Z).
        assert_eq!(jump_velocity(1.6, -g), v);
        assert_eq!(jump_velocity(0.0, g), 0.0);
        assert_eq!(jump_velocity(-1.0, g), 0.0);
    }

    #[test]
    fn default_player_input_values() {
        let pi = PlayerInput::default();
        assert_eq!(pi.mapping_context, "gameplay");
        assert_eq!(pi.move_action, "move");
        assert!(!pi.context_active);
    }

    #[test]
    fn orbit_camera_defaults() {
        let oc = OrbitCamera::default();
        assert_eq!(oc.distance, 3.5);
        assert_eq!((oc.min_distance, oc.max_distance), (1.5, 8.0));
        assert_eq!((oc.pitch_min_deg, oc.pitch_max_deg), (-60.0, 70.0));
        assert!(oc.target.is_none());
    }
}
