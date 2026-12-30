//! Core ECS components
use super::sky::{SKY_MAX_AMOUNT, SKY_MAX_FOG};
use crate::engine::math::exact_rot;
use glam::{Mat4, Quat, Vec3};
use schema::{Is, Node, Schema};
use std::sync::Arc;

/// 3D transform component
#[derive(Debug, Clone, Copy, Schema)]
#[schema(group = "Object")]
pub struct Transform {
    pub position: Vec3,
    pub rotation: Quat,
    #[schema(range(0.001..=1000.0))]
    pub scale: Vec3,
}

impl Transform {
    pub fn new(position: Vec3) -> Self {
        Self {
            position,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }

    pub fn with_rotation(mut self, rotation: Quat) -> Self {
        self.rotation = rotation;
        self
    }

    pub fn with_scale(mut self, scale: Vec3) -> Self {
        self.scale = scale;
        self
    }

    /// Translation * rotation * scale.
    pub fn local_matrix(&self) -> Mat4 {
        let translation = Mat4::from_translation(self.position);
        let rotation = Mat4::from_mat3(exact_rot::quat_to_mat3(self.rotation));
        let scale = Mat4::from_scale(self.scale);
        translation * rotation * scale
    }
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

/// What a mesh says about its own materials, one for each submesh.
#[derive(Debug, Default, PartialEq)]
pub struct ModelMaterials {
    pub mesh_path: String,
    pub material_paths: Vec<String>,
}

/// Mesh renderer component
#[derive(Debug, Clone, Schema)]
#[schema(gone("mesh_index", "material_path", "material_index"), upgrade = one_material, group = "Rendering")]
pub struct MeshRenderer {
    /// Content-relative path to a model or a `.mesh` (e.g. "Defeated.fbx")
    #[schema(asset = "mesh")]
    pub mesh_path: String,
    /// Per-submesh material paths (content-relative `.material` / `.matinst` paths).
    /// Index 0 = first submesh, etc. A missing entry = default material. While none
    /// is named the mesh's own count: draw with [`materials`](Self::materials).
    #[schema(asset = "material", label = "Material")]
    pub material_paths: Vec<String>,
    /// Read from the mesh's file, and never saved with the entity.
    #[schema(skip)]
    pub model_materials: Option<Arc<ModelMaterials>>,
    /// Runtime-resolved GPU mesh index (not serialized)
    #[schema(skip)]
    pub mesh_index: usize,
    /// Whether this mesh is rendered
    pub visible: bool,
    /// Whether this mesh casts a shadow, when the sun does (`DirectionalLight::shadow_enabled`)
    pub cast_shadows: bool,
    /// Whether shadows show on this mesh, its own among them
    pub receive_shadows: bool,
    /// Per-instance base color factor override (RGBA). Nothing draws with it yet, nor
    /// with the three after it.
    #[schema(color, flags("hidden"))]
    pub base_color_factor: [f32; 4],
    /// Per-instance metallic factor override.
    #[schema(flags("hidden"))]
    pub metallic_factor: f32,
    /// Per-instance roughness factor override.
    #[schema(flags("hidden"))]
    pub roughness_factor: f32,
    /// Per-instance emissive factor override (RGB).
    #[schema(color, flags("hidden"))]
    pub emissive_factor: [f32; 3],
}

impl MeshRenderer {
    /// The mesh's own materials, once they are read. Those of the mesh that it had
    /// before are not.
    pub fn own_materials(&self) -> Option<&[String]> {
        let own = self.model_materials.as_ref()?;
        (own.mesh_path == self.mesh_path).then_some(&own.material_paths)
    }

    /// Whether the materials of the mesh are the ones to draw with.
    pub fn names_no_material(&self) -> bool {
        self.material_paths.iter().all(|p| p.is_empty())
    }

    /// The materials to draw with.
    pub fn materials(&self) -> &[String] {
        match self.own_materials() {
            Some(own) if self.names_no_material() => own,
            _ => &self.material_paths,
        }
    }
}

impl Default for MeshRenderer {
    fn default() -> Self {
        Self {
            mesh_path: String::new(),
            material_paths: Vec::new(),
            model_materials: None,
            mesh_index: 0,
            visible: true,
            cast_shadows: true,
            receive_shadows: true,
            base_color_factor: [1.0, 1.0, 1.0, 1.0],
            metallic_factor: 1.0,
            roughness_factor: 0.5,
            emissive_factor: [0.0, 0.0, 0.0],
        }
    }
}

/// The oldest files have one material, under a name of its own.
fn one_material(node: &mut Node) {
    let one = match node.field("material_path").cloned() {
        Some(one) if one.as_text() != Some("") => one,
        _ => return,
    };
    let Is::Fields { fields, .. } = &mut node.is else {
        return;
    };
    let is_empty = |node: &Node| matches!(&node.is, Is::Items { items, .. } if items.is_empty());
    if fields
        .iter()
        .any(|(key, node)| key == "material_paths" && !is_empty(node))
    {
        return;
    }
    fields.retain(|(key, _)| key != "material_paths");
    let list = Node {
        text: one.text,
        at: one.at,
        is: Is::Items {
            name: None,
            items: vec![one],
        },
    };
    fields.push(("material_paths".into(), list));
}

/// Editor-only visibility flag, toggled from the Hierarchy panel's eye icon.
///
/// Absence of the component means "visible" (the default). When present and
/// `visible == false`, the entity (and any of its descendants that resolve
/// through `is_entity_visible_in_editor`) are skipped during render.
///
/// This is independent of `MeshRenderer.visible`, which is a per-mesh flag
/// the runtime uses for game-side gating; `EditorVisibility` is a higher-level
/// editor toggle so non-mesh entities (lights, empty groups, …) can be hidden
/// without losing their underlying state.
#[derive(Debug, Clone, Copy)]
pub struct EditorVisibility {
    pub visible: bool,
}

impl Default for EditorVisibility {
    fn default() -> Self {
        Self { visible: true }
    }
}

/// Camera projection type
#[derive(Debug, Clone, Copy, PartialEq, Default, Schema)]
#[schema(braces, upgrade = projection_by_its_size)]
pub enum CameraProjection {
    #[default]
    Perspective,
    Orthographic {
        #[schema(default = 10.0, range(0.1..=1000.0), unit = "m")]
        size: f32,
    },
}

/// A size alone says that a view is orthographic.
fn projection_by_its_size(node: &mut Node) {
    let is_nameless = matches!(node.is, Is::Fields { name: None, .. });
    if is_nameless && node.field("size").is_some() && node.field("type").is_none() {
        node.set_text("type", "Orthographic");
    }
}

/// Camera component for 3D rendering
#[derive(Debug, Clone, Schema)]
#[schema(group = "Cameras")]
pub struct Camera {
    #[schema(degrees, range(30.0..=120.0))]
    pub fov: f32,
    #[schema(range(0.001..=99_999.0), unit = "m")]
    pub near: f32,
    #[schema(range(0.002..=100_000.0), unit = "m")]
    pub far: f32,
    pub active: bool,
    /// Projection type (perspective or orthographic)
    pub projection: CameraProjection,
    /// Background clear color (RGB)
    #[schema(color)]
    pub clear_color: [f32; 3],
    /// Render priority (higher renders on top)
    #[schema(range(-100..=100))]
    pub priority: i32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            fov: 60.0,
            near: 0.1,
            far: 1000.0,
            active: true,
            projection: CameraProjection::default(),
            clear_color: [0.1, 0.1, 0.15],
            priority: 0,
        }
    }
}

/// Directional light component
#[derive(Debug, Clone, Copy, Schema)]
#[schema(gone("shadow_bias"), group = "Lights")]
pub struct DirectionalLight {
    pub direction: Vec3,
    #[schema(color)]
    pub color: Vec3,
    #[schema(range(0.0..=10.0))]
    pub intensity: f32,
    /// Enable shadow mapping for this light
    #[schema(label = "Shadow", group = "Shadow")]
    pub shadow_enabled: bool,
    /// How far off its surface a point's shadow is looked up, so that the surface
    /// does not shade itself. In texels of the shadow map.
    #[schema(range(0.0..=10.0), unit = "texels", label = "Normal Offset", group = "Shadow")]
    pub shadow_normal_offset: f32,
}

impl Default for DirectionalLight {
    fn default() -> Self {
        Self {
            direction: Vec3::NEG_Z,
            color: Vec3::ONE,
            intensity: 1.0,
            shadow_enabled: false,
            shadow_normal_offset: 4.0,
        }
    }
}

/// How a light fades with the distance `d`, as a share `x` of its radius. All of
/// them end at exactly zero there. The numbers are the `FALLOFF_*` of
/// `lighting.frag`, which gets them as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Schema)]
#[repr(u32)]
pub enum LightFalloff {
    /// `1 - x`
    Linear = 0,
    /// `(1 - x)²`
    #[default]
    Quadratic = 1,
    /// `1 / (d² + 1)`, like real light but finite at the lamp; `(1 - x⁴)²` ends it.
    InverseSquare = 2,
}

/// Point light component
#[derive(Debug, Clone, Copy, Schema)]
#[schema(group = "Lights")]
pub struct PointLight {
    #[schema(color)]
    pub color: Vec3,
    #[schema(range(0.0..=100.0))]
    pub intensity: f32,
    #[schema(range(0.1..=1000.0), unit = "m")]
    pub radius: f32,
    /// Not read yet and not shown in the Inspector; kept so scene files keep
    /// their value until point-light shadows land.
    #[schema(flags("hidden"))]
    pub shadow_enabled: bool,
    /// Attenuation falloff model
    pub falloff: LightFalloff,
}

impl Default for PointLight {
    fn default() -> Self {
        Self {
            color: Vec3::ONE,
            intensity: 1.0,
            radius: 10.0,
            shadow_enabled: false,
            falloff: LightFalloff::default(),
        }
    }
}

/// Spot light component. It shines along the entity's forward axis (+X).
#[derive(Debug, Clone, Copy, PartialEq, Schema)]
#[schema(group = "Lights")]
pub struct SpotLight {
    #[schema(color)]
    pub color: Vec3,
    #[schema(range(0.0..=100.0))]
    pub intensity: f32,
    /// How far it reaches, in metres.
    #[schema(range(0.1..=1000.0), unit = "m")]
    pub radius: f32,
    /// Degrees from the axis, 0..=90. The light is full inside `inner_angle` and
    /// ends at `outer_angle`; expects `inner_angle <= outer_angle`. The Inspector
    /// keeps the rule, but a scene file or game code need not, so a reader clamps.
    #[schema(degrees, range(0.0..=90.0), at_most = "outer_angle")]
    pub inner_angle: f32,
    #[schema(degrees, range(0.0..=90.0))]
    pub outer_angle: f32,
    /// Attenuation falloff model
    pub falloff: LightFalloff,
}

impl Default for SpotLight {
    fn default() -> Self {
        Self {
            color: Vec3::ONE,
            intensity: 1.0,
            radius: 10.0,
            inner_angle: 30.0,
            outer_angle: 45.0,
            falloff: LightFalloff::default(),
        }
    }
}

/// The sky of a scene, and the time of day. A scene has one at most; without any it has
/// neither.
///
/// The hour then decides the sun's direction and the colour of all light outdoors. The
/// scene's [`DirectionalLight`] keeps its colour and intensity, which are what the sun
/// has when it is high in the default sky, and its shadows.
#[derive(Debug, Clone, Copy, PartialEq, Schema)]
#[schema(group = "Lights")]
pub struct Sky {
    /// 0..24. The sun rises at 6 and sets at 18, all year.
    #[schema(range(0.0..=24.0), unit = "h")]
    pub hour: f32,
    /// How many real minutes a day lasts in Play. At 0 the hour stands still.
    #[schema(range(0.0..=1440.0), unit = "min", label = "Day Length")]
    pub day_minutes: f32,
    /// How far from straight up the sun is at noon, in degrees.
    #[schema(degrees, range(-90.0..=90.0), label = "Sun Tilt")]
    pub tilt: f32,
    /// How much air there is, 1 on Earth: more makes the day bluer and the evening redder.
    #[schema(range(0.0..=SKY_MAX_AMOUNT))]
    pub air: f32,
    /// How much haze, 1 on a clear day: more makes the horizon and the sun's side whiter.
    #[schema(range(0.0..=SKY_MAX_AMOUNT))]
    pub haze: f32,
    /// How thick the fog is, by the kilometre: at 1, about a third (1/e) of what is a
    /// kilometre away is left to see. 0 is none.
    #[schema(range(0.0..=SKY_MAX_FOG), unit = "/km", label = "Density", group = "Fog")]
    pub fog: f32,
    /// Up to this height (Z) it is that thick.
    #[schema(range(-1e5..=1e5), unit = "m", label = "Base", group = "Fog")]
    pub fog_base: f32,
    /// Over this many metres above the base about a third (1/e) of it is left.
    #[schema(range(1.0..=1e5), unit = "m", label = "Falloff", group = "Fog")]
    pub fog_falloff: f32,
}

impl Default for Sky {
    fn default() -> Self {
        Self {
            hour: 12.0,
            day_minutes: 0.0,
            tilt: 30.0,
            air: 1.0,
            haze: 1.0,
            fog: 0.0,
            fog_base: 0.0,
            fog_falloff: 100.0,
        }
    }
}

/// Spawn shape for particle emitters (Z-up game space)
#[derive(Debug, Clone, Copy, PartialEq, Default, Schema)]
#[schema(tag = "shape", braces)]
pub enum SpawnShape {
    #[default]
    Point,
    Sphere {
        #[schema(default = 1.0, range(0.0..), unit = "m")]
        radius: f32,
    },
    Cone {
        #[schema(default = 0.5, radians)]
        angle_rad: f32,
        #[schema(default = 0.5, range(0.0..), unit = "m")]
        radius: f32,
    },
    Box {
        #[schema(default = [0.5; 3], unit = "m")]
        half_extents: [f32; 3],
    },
}

/// Composable particle simulation module.
///
/// Each variant represents a single behavior applied during the simulate stage.
/// Modules are evaluated in order, so a `Gravity` followed by `Drag` applies
/// drag to the gravity-accelerated velocity.
#[derive(Debug, Clone, Copy, PartialEq, Schema)]
#[schema(tag = "module", braces)]
pub enum UpdateModule {
    Gravity(#[schema(default = [0.0, 0.0, -9.8])] [f32; 3]),
    Drag(#[schema(default = 0.5, missing = 0.0, range(0.0..))] f32),
    Wind(#[schema(default = [1.0, 0.0, 0.0], missing = [0.0; 3])] [f32; 3]),
    CurlNoise {
        #[schema(default = 1.0, range(0.0..))]
        strength: f32,
        #[schema(default = 1.0, range(0.01..))]
        scale: f32,
        #[schema(default = 0.5, missing = 0.0)]
        speed: f32,
    },
    ColorOverLife {
        #[schema(default = [1.0; 4], color, flags("srgb"))]
        start: [f32; 4],
        #[schema(default = [1.0, 1.0, 1.0, 0.0], color, flags("srgb"))]
        end: [f32; 4],
    },
    SizeOverLife {
        #[schema(default = 0.1, range(0.0..), unit = "m")]
        start: f32,
        #[schema(range(0.0..), unit = "m")]
        end: f32,
    },
}

impl UpdateModule {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Gravity(_) => "Gravity",
            Self::Drag(_) => "Drag",
            Self::Wind(_) => "Wind",
            Self::CurlNoise { .. } => "Curl Noise",
            Self::ColorOverLife { .. } => "Color Over Life",
            Self::SizeOverLife { .. } => "Size Over Life",
        }
    }
}

/// Particle render mode
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Schema)]
pub enum RenderMode {
    #[default]
    Billboard,
    // Ribbon, Mesh, Light — future
}

/// Composable GPU particle effect component (codename: Plankton).
///
/// Core emitter properties (spawn shape, rate, lifetime, velocity) live as
/// direct fields. Simulation behaviors are composed via an ordered list of
/// `UpdateModule` entries. The GPU pipeline flattens modules into per-frame
/// push constants — the module list itself is an authoring-side concept.
#[derive(Debug, Clone, Schema)]
#[schema(group = "Effects")]
pub struct ParticleEffect {
    #[schema(group = "Lifecycle")]
    pub enabled: bool,
    #[schema(range(256..=4096), group = "Lifecycle")]
    pub capacity: u32,
    #[schema(range(0.0..=1000.0), unit = "/s", group = "Emission")]
    pub emission_rate: f32,
    #[schema(range(0..=100_000), group = "Emission")]
    pub burst_count: u32,
    #[schema(range(0.0..), unit = "s", group = "Emission")]
    pub burst_interval: f32,
    #[schema(group = "Emission")]
    pub spawn_shape: SpawnShape,
    #[schema(range(0.01..), unit = "s", at_most = "lifetime_max", group = "Lifetime")]
    pub lifetime_min: f32,
    #[schema(range(0.01..), unit = "s", group = "Lifetime")]
    pub lifetime_max: f32,
    #[schema(unit = "m/s", group = "Velocity")]
    pub initial_velocity: [f32; 3],
    #[schema(missing = 0.0, range(0.0..), unit = "m/s", group = "Velocity")]
    pub velocity_variance: f32,
    #[schema(missing = Vec::new(), group = "Modules")]
    pub update_modules: Vec<UpdateModule>,
    #[schema(group = "Rendering", flags("hidden"))]
    pub render_mode: RenderMode,
    #[schema(asset = "texture", group = "Rendering")]
    pub texture_path: String,
    #[schema(range(0.0..=5.0), unit = "m", group = "Rendering")]
    pub soft_fade_distance: f32,
    /// The sun and the sky colour the particles, as they do smoke and dust. Off for
    /// what shines by itself, such as fire.
    #[schema(group = "Rendering")]
    pub lit: bool,
    #[schema(group = "Editor")]
    pub show_gizmos: bool,
}

impl Default for ParticleEffect {
    fn default() -> Self {
        Self {
            enabled: true,
            capacity: 2048,
            emission_rate: 20.0,
            burst_count: 0,
            burst_interval: 0.0,
            spawn_shape: SpawnShape::default(),
            lifetime_min: 1.0,
            lifetime_max: 2.0,
            initial_velocity: [0.0, 0.0, 2.0],
            velocity_variance: 0.5,
            update_modules: vec![
                UpdateModule::ColorOverLife {
                    start: [1.0, 1.0, 1.0, 1.0],
                    end: [1.0, 1.0, 1.0, 0.0],
                },
                UpdateModule::SizeOverLife {
                    start: 0.1,
                    end: 0.0,
                },
            ],
            render_mode: RenderMode::default(),
            texture_path: String::new(),
            soft_fade_distance: 0.0,
            lit: false,
            show_gizmos: false,
        }
    }
}

impl ParticleEffect {
    // === Module query helpers ===

    pub fn gravity(&self) -> Option<[f32; 3]> {
        self.update_modules.iter().find_map(|m| match m {
            UpdateModule::Gravity(v) => Some(*v),
            _ => None,
        })
    }

    pub fn drag(&self) -> Option<f32> {
        self.update_modules.iter().find_map(|m| match m {
            UpdateModule::Drag(v) => Some(*v),
            _ => None,
        })
    }

    pub fn wind(&self) -> Option<[f32; 3]> {
        self.update_modules.iter().find_map(|m| match m {
            UpdateModule::Wind(v) => Some(*v),
            _ => None,
        })
    }

    pub fn curl_noise(&self) -> Option<(f32, f32, f32)> {
        self.update_modules.iter().find_map(|m| match m {
            UpdateModule::CurlNoise {
                strength,
                scale,
                speed,
            } => Some((*strength, *scale, *speed)),
            _ => None,
        })
    }

    pub fn color_over_life(&self) -> Option<([f32; 4], [f32; 4])> {
        self.update_modules.iter().find_map(|m| match m {
            UpdateModule::ColorOverLife { start, end } => Some((*start, *end)),
            _ => None,
        })
    }

    pub fn size_over_life(&self) -> Option<(f32, f32)> {
        self.update_modules.iter().find_map(|m| match m {
            UpdateModule::SizeOverLife { start, end } => Some((*start, *end)),
            _ => None,
        })
    }

    // === Presets ===

    /// Fire preset: upward velocity, orange->red, short life
    pub fn fire() -> Self {
        Self {
            emission_rate: 60.0,
            lifetime_min: 0.3,
            lifetime_max: 0.8,
            initial_velocity: [0.0, 0.0, 3.0],
            velocity_variance: 1.0,
            update_modules: vec![
                UpdateModule::Gravity([0.0, 0.0, 1.0]),
                UpdateModule::ColorOverLife {
                    start: [1.0, 0.6, 0.1, 1.0],
                    end: [1.0, 0.1, 0.0, 0.0],
                },
                UpdateModule::SizeOverLife {
                    start: 0.15,
                    end: 0.02,
                },
            ],
            ..Self::default()
        }
    }

    /// Smoke preset: slow rise, gray, long fade
    pub fn smoke() -> Self {
        Self {
            emission_rate: 15.0,
            lifetime_min: 2.0,
            lifetime_max: 4.0,
            initial_velocity: [0.0, 0.0, 0.8],
            velocity_variance: 0.3,
            update_modules: vec![
                UpdateModule::Drag(0.5),
                UpdateModule::CurlNoise {
                    strength: 1.0,
                    scale: 0.5,
                    speed: 0.3,
                },
                UpdateModule::ColorOverLife {
                    start: [0.5, 0.5, 0.5, 0.6],
                    end: [0.3, 0.3, 0.3, 0.0],
                },
                UpdateModule::SizeOverLife {
                    start: 0.1,
                    end: 0.4,
                },
            ],
            lit: true,
            ..Self::default()
        }
    }

    /// Sparks preset: random dirs, bright yellow, gravity, short life
    pub fn sparks() -> Self {
        Self {
            emission_rate: 40.0,
            lifetime_min: 0.5,
            lifetime_max: 1.5,
            initial_velocity: [0.0, 0.0, 5.0],
            velocity_variance: 3.0,
            update_modules: vec![
                UpdateModule::Gravity([0.0, 0.0, -9.8]),
                UpdateModule::ColorOverLife {
                    start: [1.0, 0.9, 0.3, 1.0],
                    end: [1.0, 0.4, 0.0, 0.0],
                },
                UpdateModule::SizeOverLife {
                    start: 0.04,
                    end: 0.01,
                },
            ],
            ..Self::default()
        }
    }

    /// Dust preset: slow drift, gray, long life
    pub fn dust() -> Self {
        Self {
            emission_rate: 10.0,
            lifetime_min: 3.0,
            lifetime_max: 6.0,
            initial_velocity: [0.0, 0.0, 0.2],
            velocity_variance: 0.5,
            update_modules: vec![
                UpdateModule::Drag(1.0),
                UpdateModule::CurlNoise {
                    strength: 0.5,
                    scale: 2.0,
                    speed: 0.1,
                },
                UpdateModule::ColorOverLife {
                    start: [0.6, 0.55, 0.5, 0.4],
                    end: [0.5, 0.45, 0.4, 0.0],
                },
                UpdateModule::SizeOverLife {
                    start: 0.03,
                    end: 0.05,
                },
            ],
            lit: true,
            ..Self::default()
        }
    }
}

/// Marker component indicating that an entity's transform has changed
/// and its world matrix (and descendants' matrices) need to be recomputed.
///
/// Added by mutation sites (inspector, gizmo, physics sync, undo/redo).
/// Cleared by `TransformCache::propagate_incremental()` after re-propagation.
#[derive(Debug, Clone, Copy)]
pub struct TransformDirty;

/// Tag component for player-controlled entities
#[derive(Debug, Clone, Copy, Default, Schema)]
#[schema(group = "Gameplay")]
pub struct Player;

/// Tag component for naming entities
#[derive(Debug, Clone)]
pub struct Name(pub String);

impl Name {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }
}

/// The entity's `Name`, or its debug id.
pub fn name_of(world: &hecs::World, entity: hecs::Entity) -> String {
    match world.get::<&Name>(entity) {
        Ok(n) => n.0.clone(),
        Err(_) => format!("{entity:?}"),
    }
}

/// Globally unique identifier for entities.
/// Survives serialization round-trips and is used for snapshot restore.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityGuid(pub uuid::Uuid);

impl EntityGuid {
    pub fn new() -> Self {
        Self(crate::engine::utils::run_seed::new_uuid())
    }

    /// One that is not `taken`, and is from now on.
    pub fn fresh(taken: &mut std::collections::HashSet<uuid::Uuid>) -> Self {
        loop {
            let id = Self::new();
            if taken.insert(id.0) {
                return id;
            }
        }
    }

    pub fn from_string(s: &str) -> Option<Self> {
        uuid::Uuid::parse_str(s).ok().map(Self)
    }
}

impl Default for EntityGuid {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transform_default_is_identity() {
        let t = Transform::default();
        assert_eq!(t.position, Vec3::ZERO);
        assert!((t.rotation.w - 1.0).abs() < 1e-6);
        assert!(t.rotation.x.abs() < 1e-6);
        assert!(t.rotation.y.abs() < 1e-6);
        assert!(t.rotation.z.abs() < 1e-6);
        assert_eq!(t.scale, Vec3::ONE);
    }

    #[test]
    fn transform_new_sets_position() {
        let t = Transform::new(Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(t.position, Vec3::new(1.0, 2.0, 3.0));
        // Default rotation and scale
        assert!((t.rotation.w - 1.0).abs() < 1e-6);
        assert_eq!(t.scale, Vec3::ONE);
    }

    #[test]
    fn transform_builder_with_scale() {
        let t = Transform::new(Vec3::ZERO).with_scale(Vec3::new(2.0, 3.0, 4.0));
        assert_eq!(t.scale, Vec3::new(2.0, 3.0, 4.0));
    }

    #[test]
    fn transform_builder_with_rotation() {
        let rot = Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
        let t = Transform::new(Vec3::ZERO).with_rotation(rot);

        let diff = (t.rotation - rot).length();
        assert!(diff < 1e-6, "rotation should match");
    }

    #[test]
    fn transform_local_matrix_identity() {
        let t = Transform::default();
        let mat = t.local_matrix();
        let expected = Mat4::IDENTITY;

        for i in 0..4 {
            for j in 0..4 {
                assert!(
                    (mat.col(j)[i] - expected.col(j)[i]).abs() < 1e-5,
                    "matrix[{},{}] should be identity",
                    i,
                    j
                );
            }
        }
    }

    #[test]
    fn transform_local_matrix_translation() {
        let t = Transform::new(Vec3::new(5.0, 10.0, 15.0));
        let mat = t.local_matrix();

        // Translation is in the last column
        assert!((mat.w_axis.x - 5.0).abs() < 1e-5);
        assert!((mat.w_axis.y - 10.0).abs() < 1e-5);
        assert!((mat.w_axis.z - 15.0).abs() < 1e-5);
    }

    #[test]
    fn transform_local_matrix_scale() {
        let t = Transform::new(Vec3::ZERO).with_scale(Vec3::new(2.0, 3.0, 4.0));
        let mat = t.local_matrix();
        let det = mat.determinant();

        assert!(
            (det - 24.0).abs() < 1e-3,
            "det should be 2*3*4=24, got {}",
            det
        );
    }

    #[test]
    fn transform_rotation_preserves_orthogonality() {
        let axis = Vec3::new(1.0, 1.0, 0.0);
        let rot = Quat::from_axis_angle(axis / axis.length(), 0.7);
        let rot = rot.normalize();
        let t = Transform::new(Vec3::ZERO).with_rotation(rot);
        let mat = t.local_matrix();

        // Extract 3x3 rotation part and check orthogonality
        let col0 = mat.x_axis.truncate();
        let col1 = mat.y_axis.truncate();
        let col2 = mat.z_axis.truncate();

        assert!(col0.dot(col1).abs() < 1e-5, "columns should be orthogonal");
        assert!(col0.dot(col2).abs() < 1e-5, "columns should be orthogonal");
        assert!(col1.dot(col2).abs() < 1e-5, "columns should be orthogonal");
    }

    #[test]
    fn entity_guid_uniqueness() {
        let a = EntityGuid::new();
        let b = EntityGuid::new();
        assert_ne!(a, b, "two new GUIDs should be different");
    }

    #[test]
    fn entity_guid_from_string_roundtrip() {
        let original = EntityGuid::new();
        let string = original.0.to_string();
        let parsed = EntityGuid::from_string(&string).expect("should parse");
        assert_eq!(original, parsed);
    }

    #[test]
    fn entity_guid_invalid_string() {
        assert!(EntityGuid::from_string("not-a-uuid").is_none());
    }
}
