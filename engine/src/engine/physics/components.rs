//! Physics ECS components
//!
//! These components mark entities for physics simulation.
//! The PhysicsWorld handles synchronization with Rapier.

use glam::Vec3;
use rapier3d::prelude::{ColliderHandle, RigidBodyHandle};
use schema::{Is, Node, Schema};

/// Lets the physics move the object, or keep others from going through it. It needs a
/// Collider, which is its shape.
#[derive(Debug, Clone, Schema)]
#[schema(group = "Physics")]
pub struct RigidBody {
    /// Who moves it.
    pub body_type: RigidBodyType,
    /// Nothing reads it yet: the collider alone says how heavy a body is.
    #[schema(range(0.001..=10_000.0), unit = "kg", flags("hidden"))]
    pub mass: f32,
    /// How fast it slows down by itself, as in air or water. 0 is not at all.
    #[schema(missing = 0.0, range(0.0..=10.0))]
    pub linear_damping: f32,
    /// How fast it stops turning by itself. 0 is not at all.
    #[schema(missing = 0.0, range(0.0..=10.0))]
    pub angular_damping: f32,
    /// Costs no time while it lies still. Off only for one that must react to
    /// everything at once.
    pub can_sleep: bool,
    /// How many times the gravity of the scene pulls it. 0 lets it float, less than
    /// 0 lets it rise.
    #[schema(range(-10.0..=10.0))]
    pub gravity_scale: f32,
    /// It cannot turn around these axes. A character has all three on, so that it
    /// does not fall over.
    pub lock_rotation: [bool; 3],
    /// Keeps something small and fast, such as a bullet, from flying through a thin
    /// wall. It costs more time.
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
    /// Gravity and pushes move it: a crate, a ball.
    #[default]
    Dynamic,
    /// Only the game moves it, and it pushes the others: a lift, a door.
    Kinematic,
    /// It never moves: a wall, a floor.
    Static,
}

/// The shape other objects collide with. It does not have to match the mesh. It needs a
/// Rigid Body, which says who moves it.
#[derive(Debug, Clone, Schema)]
#[schema(group = "Physics")]
pub struct Collider {
    /// A simple shape around the object.
    pub shape: ColliderShape,
    /// How little it slides on others: 0 is ice, 1 is rubber.
    #[schema(range(0.0..=2.0))]
    pub friction: f32,
    /// How much it jumps back: 0 stays down, 1 loses nothing. When two objects touch,
    /// the average of the two is used.
    #[schema(range(0.0..=1.0))]
    pub restitution: f32,
    /// Notices what is in it and stops nothing: a trigger.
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
        /// From the middle of the box to its sides, along each axis.
        #[schema(default = Vec3::splat(0.5), range(0.001..=1000.0), unit = "m")]
        half_extents: Vec3,
    },
    /// A ball.
    Ball {
        /// From the middle of the ball to its edge.
        #[schema(default = 0.5, range(0.001..=1000.0), unit = "m")]
        radius: f32,
    },
    /// A cylinder with round ends that stands upright, along Z: what most
    /// characters have.
    Capsule {
        /// From the middle to where the round end begins: the round ends are not in it.
        /// The whole height is 2 × (half height + radius).
        #[schema(default = 0.5, range(0.001..=1000.0), unit = "m")]
        half_height: f32,
        /// How thick it is, from its axis.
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

/// Players and others cannot go through the mesh of this object. Its exact shape goes
/// into the collision of the scene when that is cooked, so it must not move. It needs a
/// Mesh Renderer without bones.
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
