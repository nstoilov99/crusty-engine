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

/// Lets a character walk, run, jump and climb steps. It needs a Rigid Body and a
/// Collider. That should be a capsule: with any other shape it finds the ground as if
/// it were a capsule of the usual size.
#[derive(Debug, Clone, Schema)]
#[schema(group = "Physics")]
pub struct CharacterMovement {
    /// How fast it goes.
    #[schema(range(0.0..=50.0), unit = "m/s", group = "Speeds")]
    pub walk_speed: f32,
    /// How fast it goes while it sprints.
    #[schema(range(0.0..=50.0), unit = "m/s", group = "Speeds")]
    pub run_speed: f32,
    /// How fast it gets to its speed.
    #[schema(range(0.0..=500.0), unit = "m/s²", label = "Acceleration", group = "Response")]
    pub accel: f32,
    /// How fast it stops when nobody steers it.
    #[schema(range(0.0..=500.0), unit = "m/s²", label = "Deceleration", group = "Response")]
    pub decel: f32,
    /// How high it jumps from the ground.
    #[schema(range(0.0..=20.0), unit = "m", group = "Traversal")]
    pub jump_height: f32,
    /// How fast it turns to where it goes.
    #[schema(range(0.0..=3600.0), unit = "°/s", group = "Response")]
    pub turn_rate_deg: f32,
    /// The highest step that it climbs without a jump.
    #[schema(range(0.0..=2.0), unit = "m", group = "Traversal")]
    pub step_height: f32,
    /// How well it holds on to the ground while nobody steers it. While somebody
    /// does there is none.
    #[schema(range(0.0..=2.0), group = "Traversal")]
    pub standing_friction: f32,

    /// Where it wants to go, along the axes of the world. 1 is at full speed.
    #[schema(transient, label = "Move Input")]
    pub desired_dir: [f32; 2],
    /// Whether it sprints now.
    #[schema(transient, label = "Sprint")]
    pub run: bool,
    /// Whether the jump key was pressed in this frame.
    #[schema(transient, label = "Jump")]
    pub jump_requested: bool,
    /// Whether it stands on something.
    #[schema(transient)]
    pub grounded: bool,
    /// How fast it goes now, without going up or down.
    #[schema(transient, unit = "m/s", label = "Speed")]
    pub horizontal_speed: f32,
    /// How fast it goes now, along the axes of the world.
    #[schema(transient, unit = "m/s")]
    pub velocity: [f32; 3],
    /// The time left after a jump before it can land again. Without it the ground would
    /// catch it as it takes off.
    #[schema(transient, unit = "s")]
    pub jump_hold: f32,
    /// How high the step is that it is climbing right now, measured in the world.
    /// Between two steps there is none.
    #[schema(transient, unit = "m", label = "Climbing To")]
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

/// Lets the player steer the object, with the keys of the project settings.
#[derive(Debug, Clone, Schema)]
#[schema(group = "Gameplay")]
pub struct PlayerInput {
    /// The set of keys that comes on with the object, and stays on until the game
    /// stops. The names here are those of the input settings.
    #[schema(flags("input_context"))]
    pub mapping_context: String,
    /// What walks.
    #[schema(flags("input_action", "Axis2D"))]
    pub move_action: String,
    /// What turns the camera.
    #[schema(flags("input_action", "Axis2D"))]
    pub look_action: String,
    /// What jumps.
    #[schema(flags("input_action", "Digital"))]
    pub jump_action: String,
    /// What sprints, while it is held.
    #[schema(flags("input_action", "Digital"))]
    pub sprint_action: String,
    /// Whether its keys work now.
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

/// A camera that follows somebody from behind and turns around them. It is on the
/// object of the Camera, which must not be below the one that it follows.
#[derive(Debug, Clone, Schema)]
#[schema(group = "Cameras")]
pub struct OrbitCamera {
    /// Whom it follows. When not set, the first one with a Character Movement.
    pub target: Option<uuid::Uuid>,
    /// How far behind it is. The wheel changes it between the two below.
    #[schema(range(0.0..=100.0), unit = "m", group = "Boom")]
    pub distance: f32,
    /// The closest that the wheel gets.
    #[schema(range(0.0..=100.0), unit = "m", at_most = "max_distance", group = "Boom")]
    pub min_distance: f32,
    /// The farthest that the wheel gets.
    #[schema(range(0.0..=100.0), unit = "m", group = "Boom")]
    pub max_distance: f32,
    /// How far above the one that it follows it looks.
    #[schema(range(-10.0..=10.0), unit = "m", group = "Framing")]
    pub pivot_height: f32,
    /// How far to the right of them it looks.
    #[schema(range(-10.0..=10.0), unit = "m", group = "Framing")]
    pub shoulder: f32,
    /// How far it turns for each step of the mouse.
    #[schema(range(0.0..=0.1), unit = "rad", group = "Look")]
    pub sensitivity: f32,
    /// How far down it can look.
    #[schema(degrees, range(-89.0..=89.0), at_most = "pitch_max_deg", group = "Look")]
    pub pitch_min_deg: f32,
    /// How far up it can look.
    #[schema(degrees, range(-89.0..=89.0), group = "Look")]
    pub pitch_max_deg: f32,

    /// Where it looks now. 0 is along X.
    #[schema(transient, radians)]
    pub yaw: f32,
    /// How far up it looks now. Below 0 is down.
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
pub struct NetProxy(pub crate::net::protocol::ActorRef);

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
