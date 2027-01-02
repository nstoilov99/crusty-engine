//! Physics ECS components
//!
//! These components mark entities for physics simulation.
//! The PhysicsWorld handles synchronization with Rapier.

use glam::Vec3;
use rapier3d::prelude::{ColliderHandle, RigidBodyHandle};
use schema::{Is, Node, Schema};

/// Lets physics move the entity, or makes it solid to others. Needs a Collider, which gives
/// it a shape.
#[derive(Debug, Clone, Schema)]
#[schema(group = "Physics")]
pub struct RigidBody {
    /// Who moves it.
    pub body_type: RigidBodyType,
    /// Nothing reads it yet: the collider alone says how heavy a body is.
    #[schema(range(0.001..=10_000.0), unit = "kg", flags("hidden"))]
    pub mass: f32,
    /// Slows its movement, like air or water. 0 is no damping.
    #[schema(missing = 0.0, range(0.0..=10.0))]
    pub linear_damping: f32,
    /// Slows its rotation. 0 is no damping.
    #[schema(missing = 0.0, range(0.0..=10.0))]
    pub angular_damping: f32,
    /// Sleeping bodies cost nothing. Turn off only if it must always react.
    pub can_sleep: bool,
    /// Multiplies the scene's gravity. 0 floats, below 0 rises.
    #[schema(range(-10.0..=10.0))]
    pub gravity_scale: f32,
    /// Stops rotation around these axes. Lock all three for a character, so it does not
    /// fall over.
    pub lock_rotation: [bool; 3],
    /// Stops small, fast entities such as bullets from passing through thin walls. Costs
    /// more time.
    pub continuous_collision: bool,

    /// Rapier handle (runtime only, not serialized)
    #[schema(skip)]
    pub(crate) handle: Option<RigidBodyHandle>,
}

impl Default for RigidBody {
    fn default() -> Self {
        Self {
            body_type: RigidBodyType::Dynamic,
            mass: 1.0,
            linear_damping: 0.05,
            angular_damping: 0.05,
            can_sleep: true,
            gravity_scale: 1.0,
            lock_rotation: [false; 3],
            continuous_collision: false,
            handle: None,
        }
    }
}

impl RigidBody {
    /// Create a dynamic rigidbody (moved by forces)
    pub fn dynamic() -> Self {
        Self::default()
    }

    /// Create a kinematic rigidbody (moved by code)
    pub fn kinematic() -> Self {
        Self {
            body_type: RigidBodyType::Kinematic,
            ..Default::default()
        }
    }

    /// Create a static rigidbody (never moves)
    pub fn fixed() -> Self {
        Self {
            body_type: RigidBodyType::Static,
            ..Default::default()
        }
    }

    /// Set mass (builder pattern)
    pub fn with_mass(mut self, mass: f32) -> Self {
        self.mass = mass;
        self
    }

    /// Set linear damping (builder pattern)
    pub fn with_linear_damping(mut self, damping: f32) -> Self {
        self.linear_damping = damping;
        self
    }

    /// Set angular damping (builder pattern)
    pub fn with_angular_damping(mut self, damping: f32) -> Self {
        self.angular_damping = damping;
        self
    }

    /// Set gravity scale (builder pattern)
    pub fn with_gravity_scale(mut self, scale: f32) -> Self {
        self.gravity_scale = scale;
        self
    }

    /// Lock rotation axes (builder pattern)
    pub fn with_locked_rotation(mut self, x: bool, y: bool, z: bool) -> Self {
        self.lock_rotation = [x, y, z];
        self
    }

    /// Enable continuous collision detection (builder pattern)
    pub fn with_ccd(mut self) -> Self {
        self.continuous_collision = true;
        self
    }

    /// Returns the Rapier rigid-body handle, if the body has been registered with the physics world.
    pub fn physics_handle(&self) -> Option<RigidBodyHandle> {
        self.handle
    }
}

/// Rigidbody types matching Rapier's types
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Schema)]
pub enum RigidBodyType {
    /// Moved by gravity and collisions, like a crate or a ball.
    #[default]
    Dynamic,
    /// Moved only by scripts, and pushes others, like a lift or a door.
    Kinematic,
    /// Never moves, like a wall or a floor.
    Static,
}

/// The shape that other entities collide with. It does not have to match the mesh. Needs a
/// Rigid Body, which decides how it moves.
#[derive(Debug, Clone, Schema)]
#[schema(group = "Physics")]
pub struct Collider {
    /// A simple shape around the entity.
    pub shape: ColliderShape,
    /// Grip on other surfaces. 0 is ice, 1 is rubber.
    #[schema(range(0.0..=2.0))]
    pub friction: f32,
    /// Bounciness. 0 does not bounce, 1 bounces back at full speed. Two entities that touch
    /// use the average of both.
    #[schema(range(0.0..=1.0))]
    pub restitution: f32,
    /// Works as a trigger: detects entities but does not block them.
    pub is_sensor: bool,
    /// Show debug wireframe for this collider
    #[schema(transient, flags("hidden"))]
    pub debug_draw_visible: bool,

    #[schema(skip)]
    pub(crate) handle: Option<ColliderHandle>,
}

impl Default for Collider {
    fn default() -> Self {
        Self {
            shape: ColliderShape::Cuboid {
                half_extents: Vec3::new(0.5, 0.5, 0.5),
            },
            friction: 0.5,
            restitution: 0.3,
            is_sensor: false,
            debug_draw_visible: false,
            handle: None,
        }
    }
}

impl Collider {
    /// The one of [`RigidBody::physics_handle`] for the collider.
    pub fn physics_handle(&self) -> Option<ColliderHandle> {
        self.handle
    }

    /// Create a box collider
    pub fn cuboid(half_x: f32, half_y: f32, half_z: f32) -> Self {
        Self {
            shape: ColliderShape::Cuboid {
                half_extents: Vec3::new(half_x, half_y, half_z),
            },
            ..Default::default()
        }
    }

    /// Create a sphere collider
    pub fn ball(radius: f32) -> Self {
        Self {
            shape: ColliderShape::Ball { radius },
            ..Default::default()
        }
    }

    /// Create a capsule collider (upright, along Z)
    pub fn capsule(half_height: f32, radius: f32) -> Self {
        Self {
            shape: ColliderShape::Capsule {
                half_height,
                radius,
            },
            ..Default::default()
        }
    }

    /// Set friction (builder pattern)
    pub fn with_friction(mut self, friction: f32) -> Self {
        self.friction = friction;
        self
    }

    /// Set restitution/bounciness (builder pattern)
    pub fn with_restitution(mut self, restitution: f32) -> Self {
        self.restitution = restitution;
        self
    }

    /// Make this a sensor/trigger (no collision response)
    pub fn as_sensor(mut self) -> Self {
        self.is_sensor = true;
        self
    }
}

/// Collision shapes (KISS: only common shapes)
#[derive(Debug, Clone, Schema)]
#[schema(braces, upgrade = shape_by_its_fields)]
pub enum ColliderShape {
    /// A box.
    Cuboid {
        /// From the center to each side, so half the size of the box.
        #[schema(default = Vec3::splat(0.5), range(0.001..=1000.0), unit = "m")]
        half_extents: Vec3,
    },
    /// A ball.
    Ball {
        /// From the center to the edge.
        #[schema(default = 0.5, range(0.001..=1000.0), unit = "m")]
        radius: f32,
    },
    /// An upright cylinder with round ends. Fits most characters.
    Capsule {
        /// Half the height without the round ends. The full height is 2 × (half height +
        /// radius).
        #[schema(default = 0.5, range(0.001..=1000.0), unit = "m")]
        half_height: f32,
        /// From the center line to the side.
        #[schema(default = 0.25, range(0.001..=1000.0), unit = "m")]
        radius: f32,
    },
}

/// Older files have a shape under its name, or with its fields alone.
fn shape_by_its_fields(node: &mut Node) {
    let Is::Fields { name: None, fields } = &mut node.is else {
        return;
    };
    let shape = match &mut fields[..] {
        [(name, inside)] if matches!(&**name, "Cuboid" | "Ball" | "Capsule") => {
            let name = name.clone();
            *node = inside.clone();
            name
        }
        fields => {
            let has = |field: &str| fields.iter().any(|(key, _)| key == field);
            let shape = match () {
                _ if has("type") => return,
                _ if has("half_extents") => "Cuboid",
                _ if has("half_height") => "Capsule",
                _ if has("radius") => "Ball",
                _ => return,
            };
            shape.into()
        }
    };
    node.set_text("type", shape);
}

/// Makes the exact mesh of this entity solid. The shape is baked into the scene's
/// collision, so the entity must not move. Needs a Mesh Renderer without bones.
#[derive(Debug, Clone, Copy, Default, Schema)]
#[schema(group = "Physics")]
pub struct StaticCollision;

/// Velocity component (optional, for reading physics velocity)
#[derive(Debug, Clone, Default)]
pub struct Velocity {
    pub linear: Vec3,
    pub angular: Vec3,
}

impl Velocity {
    pub fn new(linear: Vec3, angular: Vec3) -> Self {
        Self { linear, angular }
    }

    pub fn linear(linear: Vec3) -> Self {
        Self {
            linear,
            angular: Vec3::ZERO,
        }
    }
}
