//! Inspector Panel state.
//!
//! The old rendering fns (`show`, `show_contents`, `render_header`,
//! `render_empty_state`, `render_entity_info`, `component_section`,
//! `render_components`, `edit_*`, `render_add_component`, plus the local
//! `ComponentCategory` / `ComponentAction` enums) were removed as part of the
//! UI teardown; the crusty analog lives in `inspector_crusty`.

use crate::engine::animation::{AnimationPlayer, SkeletonInstance};
use crate::engine::audio::{AudioEmitter, AudioListener};
use crate::engine::ecs::{
    Camera, DirectionalLight, MeshRenderer, Name, ParticleEffect, PointLight, Sky, SpotLight,
    Transform,
};
use crate::engine::math::exact_rot;
use crate::engine::physics::{Collider, RigidBody, StaticCollision};
use glam::{Quat, Vec3};
use hecs::{Entity, World};
use std::collections::{HashMap, HashSet};

/// Bitflags for which inspectable components an entity has.
/// Computed once per selection change / component mutation, not per frame.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ComponentPresence {
    bits: u32,
}

impl ComponentPresence {
    pub(crate) const NAME: u32 = 1 << 0;
    pub(crate) const TRANSFORM: u32 = 1 << 1;
    pub(crate) const CAMERA: u32 = 1 << 2;
    pub(crate) const MESH_RENDERER: u32 = 1 << 3;
    pub(crate) const DIR_LIGHT: u32 = 1 << 4;
    pub(crate) const POINT_LIGHT: u32 = 1 << 5;
    pub(crate) const RIGID_BODY: u32 = 1 << 6;
    pub(crate) const COLLIDER: u32 = 1 << 7;
    pub(crate) const SKELETON: u32 = 1 << 8;
    pub(crate) const ANIM_PLAYER: u32 = 1 << 9;
    pub(crate) const AUDIO_EMITTER: u32 = 1 << 10;
    pub(crate) const AUDIO_LISTENER: u32 = 1 << 11;
    pub(crate) const PARTICLE_EFFECT: u32 = 1 << 12;
    pub(crate) const STATIC_COLLISION: u32 = 1 << 13;
    pub(crate) const GRAPH_RUNNER: u32 = 1 << 14;
    pub(crate) const ANIM_GRAPH_RUNNER: u32 = 1 << 15;
    pub(crate) const CHARACTER_MOVEMENT: u32 = 1 << 16;
    pub(crate) const PLAYER_INPUT: u32 = 1 << 17;
    pub(crate) const ORBIT_CAMERA: u32 = 1 << 18;
    pub(crate) const CLAW_SCRIPT: u32 = 1 << 19;
    pub(crate) const SPOT_LIGHT: u32 = 1 << 20;
    pub(crate) const SKY: u32 = 1 << 21;

    pub(crate) fn probe(world: &World, entity: Entity) -> Self {
        let mut bits = 0u32;
        if world.get::<&Name>(entity).is_ok() {
            bits |= Self::NAME;
        }
        if world.get::<&Transform>(entity).is_ok() {
            bits |= Self::TRANSFORM;
        }
        if world
            .get::<&crate::engine::scripting::GraphRunner>(entity)
            .is_ok()
        {
            bits |= Self::GRAPH_RUNNER;
        }
        if world
            .get::<&crate::engine::animation::graph::AnimGraphRunner>(entity)
            .is_ok()
        {
            bits |= Self::ANIM_GRAPH_RUNNER;
        }
        if world
            .get::<&crate::engine::scripting::ClawScript>(entity)
            .is_ok()
        {
            bits |= Self::CLAW_SCRIPT;
        }
        if world.get::<&Camera>(entity).is_ok() {
            bits |= Self::CAMERA;
        }
        if world.get::<&MeshRenderer>(entity).is_ok() {
            bits |= Self::MESH_RENDERER;
        }
        if world.get::<&DirectionalLight>(entity).is_ok() {
            bits |= Self::DIR_LIGHT;
        }
        if world.get::<&PointLight>(entity).is_ok() {
            bits |= Self::POINT_LIGHT;
        }
        if world.get::<&SpotLight>(entity).is_ok() {
            bits |= Self::SPOT_LIGHT;
        }
        if world.get::<&Sky>(entity).is_ok() {
            bits |= Self::SKY;
        }
        if world.get::<&RigidBody>(entity).is_ok() {
            bits |= Self::RIGID_BODY;
        }
        if world.get::<&Collider>(entity).is_ok() {
            bits |= Self::COLLIDER;
        }
        if world.get::<&SkeletonInstance>(entity).is_ok() {
            bits |= Self::SKELETON;
        }
        if world.get::<&AnimationPlayer>(entity).is_ok() {
            bits |= Self::ANIM_PLAYER;
        }
        if world.get::<&AudioEmitter>(entity).is_ok() {
            bits |= Self::AUDIO_EMITTER;
        }
        if world.get::<&AudioListener>(entity).is_ok() {
            bits |= Self::AUDIO_LISTENER;
        }
        if world.get::<&ParticleEffect>(entity).is_ok() {
            bits |= Self::PARTICLE_EFFECT;
        }
        if world.get::<&StaticCollision>(entity).is_ok() {
            bits |= Self::STATIC_COLLISION;
        }
        if world
            .get::<&game_shared::components::CharacterMovement>(entity)
            .is_ok()
        {
            bits |= Self::CHARACTER_MOVEMENT;
        }
        if world
            .get::<&game_shared::components::PlayerInput>(entity)
            .is_ok()
        {
            bits |= Self::PLAYER_INPUT;
        }
        if world
            .get::<&game_shared::components::OrbitCamera>(entity)
            .is_ok()
        {
            bits |= Self::ORBIT_CAMERA;
        }
        Self { bits }
    }

    pub(crate) fn has(self, flag: u32) -> bool {
        self.bits & flag != 0
    }
}

/// Inspector Panel state
pub struct InspectorPanel {
    /// Cache for euler angles (quaternion -> euler conversion).
    pub(crate) euler_cache: HashMap<u64, (Quat, [f32; 3])>,
    /// Last known entity for euler cache invalidation
    pub(crate) last_entity: Option<Entity>,
    _collapsed_components: HashSet<String>,
    /// Search/filter text for components
    pub(crate) search_filter: String,
    /// Cached component presence mask (recomputed on selection change or mutation).
    pub(crate) cached_presence: ComponentPresence,
    /// The entity for which `cached_presence` was computed.
    pub(crate) presence_entity: Option<Entity>,
    /// Refreshed per frame from `InspectorPanelCtx::physics_inactive` (39.8
    /// D7). A field rather than another parameter: the component editors are
    /// already deep in the call stack.
    pub(crate) physics_inactive: bool,
    /// The same, for the `graph_scripting` plugin: a `GraphRunner` whose
    /// runtime is disabled says so rather than looking functional.
    pub(crate) scripting_inactive: bool,
    /// The same, for `ClawScript`.
    pub(crate) claw_inactive: bool,
    /// What the graph of the selected object leaves to it.
    #[cfg(feature = "editor")]
    pub(crate) variables: super::object_values::ObjectVariables,
    /// The scene's objects, while the list for one of them is open.
    #[cfg(feature = "editor")]
    pub(crate) object_choices: Vec<super::object_values_crusty::Choice>,
    /// The eyedropper for one of them is out.
    #[cfg(feature = "editor")]
    pub object_pick: Option<super::ObjectPick>,
    /// Whether the panel changed something a scene file holds.
    pub(crate) edited_scene: bool,
    /// A button of the scene settings that only the host can act on.
    pub(crate) request: Option<InspectorRequest>,
    /// Unreal-style saved color swatches shared by all inspector color pickers.
    #[cfg(feature = "editor")]
    pub(crate) crusty_swatches: Vec<crusty_gui::math::Color>,
    /// Desktop eyedropper bridge shared by all inspector color pickers;
    /// the app loop fills its pixel patch while armed.
    #[cfg(feature = "editor")]
    pub crusty_eyedropper: crusty_gui::widgets::EyedropperState,
    #[cfg(all(feature = "editor", windows))]
    desktop_sampler: super::desktop_sampler::DesktopSampler,
}

/// See [`InspectorPanel::take_request`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectorRequest {
    Select(Entity),
    CookCollision,
    /// Project Settings, on its Physics page.
    OpenPhysicsSettings,
}

impl Default for InspectorPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl InspectorPanel {
    pub fn new() -> Self {
        Self {
            euler_cache: HashMap::new(),
            last_entity: None,
            _collapsed_components: HashSet::new(),
            search_filter: String::new(),
            cached_presence: ComponentPresence::default(),
            presence_entity: None,
            physics_inactive: false,
            scripting_inactive: false,
            claw_inactive: false,
            #[cfg(feature = "editor")]
            variables: Default::default(),
            #[cfg(feature = "editor")]
            object_choices: Vec::new(),
            #[cfg(feature = "editor")]
            object_pick: None,
            edited_scene: false,
            request: None,
            #[cfg(feature = "editor")]
            crusty_swatches: Vec::new(),
            #[cfg(feature = "editor")]
            crusty_eyedropper: crusty_gui::widgets::EyedropperState::default(),
            #[cfg(all(feature = "editor", windows))]
            desktop_sampler: Default::default(),
        }
    }

    /// Whether the panel changed the scene since the last call. The host then
    /// marks it unsaved.
    pub fn take_edited_scene(&mut self) -> bool {
        std::mem::take(&mut self.edited_scene)
    }

    /// The eyedropper goes away when the field it is for is not shown any more.
    #[cfg(feature = "editor")]
    pub fn check_object_pick(
        &mut self,
        world: &World,
        selection: &super::Selection,
        can_edit: bool,
    ) {
        use crate::engine::scripting::GraphRunner;
        let shown = |pick: &super::ObjectPick| {
            selection.primary() == Some(pick.entity)
                && world.satisfies::<&GraphRunner>(pick.entity) == Ok(true)
        };
        self.object_pick = self.object_pick.take().filter(|p| can_edit && shown(p));
    }

    /// Escape puts the eyedropper away and does nothing else: call this before
    /// the panels of a window, some of which read it too.
    #[cfg(feature = "editor")]
    pub fn escape_object_pick(&mut self, ui: &mut crusty_gui::context::Ui) {
        let escape = crusty_gui::input::Key::Escape;
        if self.object_pick.is_some() && ui.ctx_mut().input.consume_key(escape) {
            self.object_pick = None;
        }
    }

    /// The user clicked `target` with the eyedropper.
    #[cfg(feature = "editor")]
    pub fn answer_object_pick(&mut self, world: &mut World, target: Entity) {
        let Some(pick) = &self.object_pick else {
            return;
        };
        if super::object_values::set_object(world, pick.entity, &pick.slug, target) {
            self.object_pick = None;
            self.edited_scene = true;
        }
    }

    /// What the panel asked the host to do since the last call.
    pub fn take_request(&mut self) -> Option<InspectorRequest> {
        self.request.take()
    }

    /// Drive the desktop eyedropper while armed: sample the pixels around
    /// the global cursor and detect pick/cancel clicks (which winit can't
    /// see outside the window). Call once per frame before the crusty
    /// layout pass.
    #[cfg(feature = "editor")]
    pub fn drive_eyedropper(&mut self) {
        #[cfg(windows)]
        self.desktop_sampler.update(&mut self.crusty_eyedropper);
    }

    /// Check if a component matches the search filter
    pub(crate) fn matches_filter(&self, component_name: &str) -> bool {
        self.search_filter.is_empty()
            || component_name
                .to_lowercase()
                .contains(&self.search_filter.to_lowercase())
    }
}

/// The angles about X, Y and Z in degrees, as [`euler_degrees_to_quaternion`]
/// reads them.
pub(crate) fn quaternion_to_euler_degrees(q: &Quat) -> [f32; 3] {
    // Normalize quaternion to prevent NaN from denormalized quats
    let angles = exact_rot::euler_angles_zyx(q.normalize());
    angles.to_array().map(|angle| {
        if angle.is_finite() {
            clean_display_degrees(angle.to_degrees())
        } else {
            0.0
        }
    })
}

pub(crate) fn clean_display_degrees(value: f32) -> f32 {
    if value.abs() < 0.000_1 {
        0.0
    } else {
        value
    }
}

/// The rotation by the angles (degrees) about X, then Y, then Z, all three
/// axes those of the parent.
pub(crate) fn euler_degrees_to_quaternion(euler: &[f32; 3]) -> Quat {
    let rad_x = euler[0].to_radians();
    let rad_y = euler[1].to_radians();
    let rad_z = euler[2].to_radians();

    let qx = Quat::from_axis_angle(Vec3::X, rad_x);
    let qy = Quat::from_axis_angle(Vec3::Y, rad_y);
    let qz = Quat::from_axis_angle(Vec3::Z, rad_z);

    // Normalize to prevent drift accumulation
    exact_rot::quat_mul(exact_rot::quat_mul(qz, qy), qx).normalize()
}

/// Check if two quaternions represent approximately the same rotation.
/// Accounts for q and -q representing the same rotation.
pub(crate) fn quaternions_approximately_equal(a: &Quat, b: &Quat) -> bool {
    let dot = (a.x * b.x + a.y * b.y + a.z * b.z + a.w * b.w).abs();
    dot > 0.9999
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::components::{CharacterMovement, OrbitCamera, PlayerInput};

    /// The fields are labelled X, Y and Z: each has to show the angle about
    /// its own axis.
    #[test]
    fn each_rotation_field_shows_its_own_axis() {
        for (field, axis) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
            let shown = quaternion_to_euler_degrees(&Quat::from_axis_angle(axis, 0.5));
            let mut expected = [0.0; 3];
            expected[field] = 0.5_f32.to_degrees();
            for (shown, expected) in shown.into_iter().zip(expected) {
                assert!((shown - expected).abs() < 1e-3, "{axis}: {shown:?}");
            }
        }
    }

    /// Editing one field writes all three back. What the fields showed must be
    /// the rotation the entity had, also with Y at a right angle, where X and Z
    /// turn about the same axis.
    #[test]
    fn the_rotation_fields_give_back_the_rotation() {
        for x in (-180..=180).step_by(30) {
            for y in (-90..=90).step_by(15) {
                for z in (-180..=180).step_by(30) {
                    let q = euler_degrees_to_quaternion(&[x, y, z].map(|a| a as f32));
                    let back = euler_degrees_to_quaternion(&quaternion_to_euler_degrees(&q));
                    let angle = 2.0 * q.dot(back).abs().min(1.0).acos().to_degrees();
                    assert!(angle < 0.1, "{x} {y} {z}: off by {angle} degrees");
                }
            }
        }
    }

    #[test]
    fn presence_probe_sees_the_gameplay_components() {
        let mut world = World::new();
        let bare = world.spawn((Name::new("bare"),));
        let player = world.spawn((
            Name::new("player"),
            CharacterMovement::default(),
            PlayerInput::default(),
        ));
        let camera = world.spawn((OrbitCamera::default(),));

        let p = ComponentPresence::probe(&world, bare);
        assert!(p.has(ComponentPresence::NAME));
        assert!(!p.has(ComponentPresence::CHARACTER_MOVEMENT));
        assert!(!p.has(ComponentPresence::PLAYER_INPUT));
        assert!(!p.has(ComponentPresence::ORBIT_CAMERA));

        let p = ComponentPresence::probe(&world, player);
        assert!(p.has(ComponentPresence::CHARACTER_MOVEMENT));
        assert!(p.has(ComponentPresence::PLAYER_INPUT));
        assert!(!p.has(ComponentPresence::ORBIT_CAMERA));

        let p = ComponentPresence::probe(&world, camera);
        assert!(p.has(ComponentPresence::ORBIT_CAMERA));
        assert!(!p.has(ComponentPresence::NAME));

        // The three new bits are distinct from every older flag.
        let older = ComponentPresence::probe(&world, bare);
        assert_ne!(
            ComponentPresence::CHARACTER_MOVEMENT & ComponentPresence::ANIM_GRAPH_RUNNER,
            ComponentPresence::CHARACTER_MOVEMENT
        );
        assert!(!older.has(ComponentPresence::ORBIT_CAMERA));
    }
}
