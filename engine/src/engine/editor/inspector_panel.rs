//! Inspector Panel state.
//!
//! The old rendering fns (`show`, `show_contents`, `render_header`,
//! `render_empty_state`, `render_entity_info`, `component_section`,
//! `render_components`, `edit_*`, `render_add_component`, plus the local
//! `ComponentCategory` / `ComponentAction` enums) were removed as part of the
//! UI teardown; the crusty analog lives in `inspector_crusty`.

#[cfg(feature = "editor")]
use crate::engine::ecs::{ComponentRegistry, SceneView};
use crate::engine::math::exact_rot;
use glam::{Quat, Vec3};
use hecs::Entity;
#[cfg(feature = "editor")]
use hecs::World;

/// Inspector Panel state
pub struct InspectorPanel {
    /// Search/filter text for components
    pub(crate) search_filter: String,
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
    /// The eyedropper for a field that names an object is out.
    #[cfg(feature = "editor")]
    pub object_pick: Option<super::ObjectPick>,
    #[cfg(feature = "editor")]
    pub edits: super::Edits,
    #[cfg(feature = "editor")]
    pub(crate) instance_edit: Option<super::InstanceEdit>,
    /// The list of what is different about an instance is open, for whichever is selected.
    #[cfg(feature = "editor")]
    pub(crate) shows_changes: bool,
    /// The objects that were shown last.
    #[cfg(feature = "editor")]
    shown: Vec<uuid::Uuid>,
    /// Part of the ids of all rows: see [`forget_input`](Self::forget_input).
    #[cfg(feature = "editor")]
    pub(crate) epoch: u64,
    /// The help on components, which the host draws above its panels.
    #[cfg(feature = "editor")]
    pub help: super::component_help_crusty::ComponentHelp,
    /// The component below the pointer, and where in it.
    #[cfg(feature = "editor")]
    pub(crate) pointed: Option<(schema::Name, Vec<schema::Step>)>,
    /// The field that a link leads to, in the frame that shows it.
    #[cfg(feature = "editor")]
    pub(crate) goes_to: Option<(schema::Name, Vec<schema::Step>)>,
    /// The values of a component that its menu copied, for another one of its kind.
    #[cfg(feature = "editor")]
    pub(crate) copied: Option<(schema::Name, schema::Value)>,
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
#[derive(Debug, Clone, PartialEq)]
pub enum InspectorRequest {
    Select(Entity),
    CookCollision,
    /// Project Settings, on its Physics page.
    OpenPhysicsSettings,
    /// The same, on its Input page.
    OpenInputSettings(super::input_page::InputLink),
}

impl Default for InspectorPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl InspectorPanel {
    /// What is to happen to an instance, once.
    #[cfg(feature = "editor")]
    pub fn take_instance_edit(&mut self) -> Option<super::InstanceEdit> {
        self.instance_edit.take()
    }

    pub fn new() -> Self {
        Self {
            search_filter: String::new(),
            physics_inactive: false,
            scripting_inactive: false,
            claw_inactive: false,
            #[cfg(feature = "editor")]
            variables: Default::default(),
            #[cfg(feature = "editor")]
            object_pick: None,
            #[cfg(feature = "editor")]
            edits: Default::default(),
            #[cfg(feature = "editor")]
            instance_edit: None,
            #[cfg(feature = "editor")]
            shows_changes: false,
            #[cfg(feature = "editor")]
            shown: Vec::new(),
            #[cfg(feature = "editor")]
            epoch: 0,
            #[cfg(feature = "editor")]
            help: Default::default(),
            #[cfg(feature = "editor")]
            pointed: None,
            #[cfg(feature = "editor")]
            goes_to: None,
            #[cfg(feature = "editor")]
            copied: None,
            request: None,
            #[cfg(feature = "editor")]
            crusty_swatches: Vec::new(),
            #[cfg(feature = "editor")]
            crusty_eyedropper: crusty_gui::widgets::EyedropperState::default(),
            #[cfg(all(feature = "editor", windows))]
            desktop_sampler: Default::default(),
        }
    }

    /// Drops what the rows have of the user that is no edit yet: a number that is half
    /// typed, a slider that is held, the eyedropper. Call this when the scene changes
    /// from outside the panel, or it goes into what is there by then.
    #[cfg(feature = "editor")]
    pub fn forget_input(&mut self) {
        self.epoch += 1;
        self.object_pick = None;
        self.crusty_eyedropper = Default::default();
        self.edits.let_go();
    }

    /// After the panels of each window. The help key opens the help on what is below the
    /// pointer; where there is nothing, it opens and closes the window. Returns whether
    /// that is open because of it.
    #[cfg(feature = "editor")]
    pub fn after_help_key(&mut self, pressed: bool) -> bool {
        let pointed = self.pointed.take();
        if !pressed {
            return false;
        }
        match pointed {
            Some((component, path)) => self.help.show(component, &path),
            None => self.help.toggle(),
        }
        self.help.is_open()
    }

    /// What the user did in the rows of some objects ends with others.
    #[cfg(feature = "editor")]
    pub(crate) fn show_objects(&mut self, ids: Vec<uuid::Uuid>) {
        if self.shown != ids {
            self.shown = ids;
            self.forget_input();
        }
    }

    /// Once in each frame, whether the panel is drawn or not. Sees another selection, also
    /// one that is taken back at once. The eyedropper goes away when the field it is for is
    /// not shown any more.
    #[cfg(feature = "editor")]
    pub fn check_shown(
        &mut self,
        registry: &ComponentRegistry,
        world: &World,
        selection: &super::Selection,
    ) {
        self.show_objects(SceneView::new(world).ids_of(selection.all()));
        let shown = |pick: &super::ObjectPick| {
            let component = registry.get(&pick.component);
            let has = |entity: &Entity| component.is_some_and(|it| it.is_in(world, *entity));
            pick.ids == self.shown && selection.all().iter().all(has)
        };
        self.object_pick = self.object_pick.take().filter(shown);
        // Each frame that draws the row says so again.
        let pick = self.object_pick.as_mut();
        if pick.is_some_and(|pick| !std::mem::take(&mut pick.is_drawn)) {
            self.object_pick = None;
        }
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
    pub fn answer_object_pick(
        &mut self,
        registry: &ComponentRegistry,
        scene: SceneView<'_>,
        target: Entity,
    ) {
        let Some(pick) = self.object_pick.take() else {
            return;
        };
        if !self.set_object(registry, scene, &pick, target) {
            self.object_pick = Some(pick);
        }
    }

    /// Makes `target` the object in the field of `pick`. Not a part of the streamed
    /// world: it comes and goes, and is nothing the scene can name.
    #[cfg(feature = "editor")]
    pub(crate) fn set_object(
        &mut self,
        registry: &ComponentRegistry,
        scene: SceneView<'_>,
        pick: &super::ObjectPick,
        target: Entity,
    ) -> bool {
        use crate::engine::ecs::components::EntityGuid;
        use crate::engine::ecs::guid::objects_by_id;
        if scene.has::<crate::engine::ecs::hierarchy::NotInScene>(target) {
            return false;
        }
        let owners: std::collections::HashSet<_> = pick.ids.iter().collect();
        let owners = objects_by_id(scene.world(), |id| owners.contains(&id.0));
        let owners = pick
            .ids
            .iter()
            .map(|id| owners.get(&EntityGuid(*id)).copied());
        let owners: Option<Vec<Entity>> = owners.collect();
        let (Some(id), Some(owners)) = (scene.id_of(target), owners) else {
            return false;
        };
        let component = registry.get(&pick.component);
        let new = |owner: &Entity| {
            let old = component.and_then(|it| it.read(scene.world(), *owner));
            let old = old.as_ref().and_then(|old| old.at(&pick.path));
            Some(pick.value(id, old))
        };
        let targets = super::Targets {
            scene,
            registry,
            entities: &owners,
        };
        let new = owners.iter().map(new).collect();
        let edit = targets.set_each(&pick.component, pick.path.clone(), new);
        let is_set = edit.is_ok();
        self.edits.extend(edit);
        is_set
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
        if self.crusty_eyedropper.active && !std::mem::take(&mut self.crusty_eyedropper.is_wanted) {
            self.crusty_eyedropper = Default::default();
        }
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
