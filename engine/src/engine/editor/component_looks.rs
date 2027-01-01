//! What the Inspector does for some of the engine's components beyond a row for each
//! field: rows that have no effect go away, a note says why nothing happens, and an edit
//! takes other fields along. The rows that are not those of a field are in
//! `inspector_crusty`: the slots of a mesh's materials, the variables of a graph, the
//! presets of a Particle Effect and what is only for the picture of the editor.
//! Everything else comes from the descriptions, also for a component of a game or a
//! plugin.

use crusty_gui::math::Color;
use glam::Vec3;
use hecs::Entity;
use schema::{Data, Step, Type, Value};

use super::asset_browser_crusty::type_color;
use super::theme::{self, asset_color};
use super::InspectorPanel;
use crate::engine::assets::asset_type::AssetType;
use crate::engine::audio::AudioEmitter;
use crate::engine::ecs::sky;
use crate::engine::ecs::{ParticleEffect, SceneView};
use crate::engine::physics::{Collider, RigidBody};
use crate::engine::scripting::normalize_graph_path;

/// The components of which an entity has one at most: it is a camera or one light.
const ONE_OF: [&str; 4] = ["Camera", "DirectionalLight", "PointLight", "SpotLight"];

/// Those that do nothing without a place.
const PLACED: [&str; 9] = [
    "MeshRenderer",
    "Camera",
    "PointLight",
    "SpotLight",
    "RigidBody",
    "Collider",
    "CharacterMovement",
    "AudioEmitter",
    "AudioListener",
];

/// A line above the rows.
#[derive(PartialEq)]
pub(super) enum Note {
    Dim(&'static str),
    /// As `Dim`, and it is about what the Sky of the scene sets.
    OfSky(&'static str),
    Warning(&'static str),
}

pub(super) fn notes(
    key: &str,
    panel: &InspectorPanel,
    scene: SceneView<'_>,
    entity: Entity,
) -> Vec<Note> {
    let mut notes = Vec::new();
    match key {
        "RigidBody" | "Collider" if panel.physics_inactive => {
            notes.push(Note::Warning(
                "The Rapier Physics plugin is off: this does nothing",
            ));
        }
        "RigidBody" if !scene.has::<Collider>(entity) => {
            notes.push(Note::Warning("Without a Collider this does nothing"));
        }
        "Collider" if !scene.has::<RigidBody>(entity) => {
            notes.push(Note::Warning("Without a Rigid Body this does nothing"));
        }
        "GraphRunner" if panel.scripting_inactive => {
            notes.push(Note::Warning(
                "The Graph Scripting plugin is off: this does nothing",
            ));
        }
        "ClawScript" if !cfg!(feature = "claw") => {
            notes.push(Note::Warning(
                "This build has no Claw scripting: this does nothing",
            ));
        }
        "ClawScript" if panel.claw_inactive => notes.push(Note::Warning(
            "Scripts run only in the startup scene, with the Claw Scripting plugin on",
        )),
        "Sky" if sky::sky_entity(scene.world()).is_some_and(|it| it != entity) => {
            notes.push(Note::Warning(
                "The scene has another Sky, which is the one that counts",
            ));
        }
        "DirectionalLight" if sky::sky(scene.world()).is_some() => {
            notes.push(Note::OfSky(
                "The Sky's time of day sets the direction. Color and Intensity are those at noon.",
            ));
        }
        "StaticCollision" => notes.push(Note::Dim("Its mesh is in the scene's cooked collision")),
        _ => {}
    }
    notes
}

/// The picture of a component: that of what it makes of an object.
pub(super) fn icon_of(key: &str) -> &'static str {
    match key {
        "Transform" => "move",
        "MeshRenderer" => "mesh",
        "Camera" | "OrbitCamera" => "camera",
        "DirectionalLight" | "Sky" => "directional-light",
        "PointLight" => "point-light",
        "SpotLight" => "light",
        "RigidBody" => "physics",
        "Collider" | "StaticCollision" => "collider",
        "CharacterMovement" | "Player" => "character",
        "PlayerInput" => "input-mapping",
        "ParticleEffect" => "particles",
        "AudioEmitter" | "AudioListener" => "audio",
        "GraphRunner" => "graph",
        "AnimGraphRunner" => "anim-graph",
        "ClawScript" => "script",
        _ => "entity",
    }
}

/// The colour that goes with an [icon](icon_of) of a component or an entity: that of the asset
/// it is made of, or of its part of the editor.
pub(super) fn color_of(icon: &str) -> Color {
    match icon {
        "mesh" => type_color(AssetType::Mesh),
        "prefab" => type_color(AssetType::Prefab),
        "audio" => type_color(AssetType::Audio),
        "skeleton" | "character" => type_color(AssetType::Animation),
        "camera" => asset_color("cameras"),
        "directional-light" | "point-light" | "light" => asset_color("lights"),
        "physics" | "collider" => asset_color("physics"),
        "particles" => asset_color("vfx"),
        _ => theme::neutral().bright,
    }
}

/// What people also search a component by.
pub(super) fn other_names(key: &str) -> &'static str {
    match key {
        "DirectionalLight" | "Sky" => "Sun",
        "AudioEmitter" => "Sound",
        "ParticleEffect" => "VFX, Plankton",
        _ => "",
    }
}

/// Whether `field` has no effect while the component is as `value` says.
pub(super) fn has_no_effect(key: &str, field: &str, value: &Value, scene: SceneView<'_>) -> bool {
    let is_case = |field: &str, case: &str| {
        let value = value.field(field);
        matches!(value, Some(Value::Choice(now, _)) if now == case)
    };
    let is_off = |field: &str| value.field(field) == Some(&Value::Bool(false));
    match (key, field) {
        ("Camera", "fov") => is_case("projection", "Orthographic"),
        ("RigidBody", "gravity_scale") => {
            is_case("body_type", "Static") || is_case("body_type", "Kinematic")
        }
        ("DirectionalLight", "direction") => sky::sky(scene.world()).is_some(),
        ("DirectionalLight", "shadow_normal_offset") => is_off("shadow_enabled"),
        ("AudioEmitter", "max_distance" | "hide_range_in_game") => is_off("spatial"),
        _ => false,
    }
}

/// What else changes when somebody edits `value` at `path`, where it has the new one
/// already. `old` is the component before that.
pub(super) fn take_along(ty: &Type, path: &[Step], old: &Value, value: &mut Value) {
    for at in 0..path.len() {
        keep_in_order(ty, path.split_at(at), value);
    }
    let Some(Step::Field(edited)) = path.first() else {
        return;
    };
    let (key, edited) = (&*ty.key, &**edited);
    match (key, edited) {
        ("Camera", "near" | "far") => keep_apart(edited, value),
        ("DirectionalLight", "direction") => {
            let direction = value.field(edited).and_then(read::<Vec3>);
            if let Some(direction) = direction.and_then(Vec3::try_normalize) {
                value.set(edited.to_string(), direction.to_value());
            }
        }
        ("GraphRunner" | "AnimGraphRunner", "graph") => {
            // With forward slashes: a path of the registry has `\` on Windows, and may
            // be that of the same graph.
            let Some(path) = value.field(edited).and_then(Value::as_text) else {
                return;
            };
            let graph = Value::Text(normalize_graph_path(path));
            // The values are for the variables of the old one, also those that nobody
            // knows.
            if key == "GraphRunner" && old.field(edited) != Some(&graph) {
                value.set("values", Value::Map(Default::default()));
            }
            value.set(edited.to_string(), graph);
        }
        ("ClawScript", "script") => {
            if let Some(path) = value.field(edited).and_then(Value::as_text) {
                let clean = normalize_graph_path(path);
                value.set(edited.to_string(), Value::Text(clean));
            }
        }
        _ => {}
    }
}

/// Of two numbers where one is at most the other, the one that somebody edited takes the
/// other along. `path` leads to what has them both, and on.
fn keep_in_order(ty: &Type, path: (&[Step], &[Step]), value: &mut Value) {
    let (above, [Step::Field(edited), ..]) = path else {
        return;
    };
    for field in ty.fields_at(above) {
        let (low, Some(high)) = (&field.key, &field.at_most) else {
            continue;
        };
        let place = |key: &schema::Name| [above, &[Step::Field(key.clone())]].concat();
        let (small, big) = (value.at(&place(low)), value.at(&place(high)));
        let is_wrong = match (small, big) {
            (Some(Value::F32(small)), Some(Value::F32(big))) => small > big,
            (Some(Value::Int(small)), Some(Value::Int(big))) => small.value > big.value,
            _ => false,
        };
        let (other, number) = match edited {
            edited if edited == low => (high, small),
            edited if edited == high => (low, big),
            _ => continue,
        };
        if is_wrong {
            let number = number.cloned();
            value.put(&place(other), number);
        }
    }
}

/// The Near and the Far of a Camera: nothing is between two that are the same.
fn keep_apart(edited: &str, value: &mut Value) {
    const GAP: f32 = 0.001;
    let (Some(&Value::F32(near)), Some(&Value::F32(far))) =
        (value.field("near"), value.field("far"))
    else {
        return;
    };
    if near < far && near + GAP <= far {
        return;
    }
    // The gap can be too small to make another number of a big one.
    let (other, number) = match edited {
        "near" => ("far", (near + GAP).max(near.next_up())),
        _ => ("near", (far - GAP).min(far.next_down())),
    };
    value.set(other, Value::F32(number));
}

fn read<T: Data>(value: &Value) -> Option<T> {
    T::from_value(value, &mut Default::default())
}

/// The component of which a scene has one at most.
pub(super) const ONE_IN_SCENE: &str = "Sky";

/// Why `entity` cannot get this component.
pub(super) fn conflict(
    key: &str,
    has: impl Fn(&str) -> bool,
    scene: SceneView<'_>,
) -> Option<&'static str> {
    if ONE_OF.contains(&key) && ONE_OF.iter().any(|other| has(other)) {
        return Some("An entity is a camera or one light");
    }
    (key == ONE_IN_SCENE && sky::has_own_sky(scene.world()))
        .then_some("The scene already has a Sky")
}

/// What an entity gets together with this component, and what takes it along when it goes.
pub(super) fn comes_with(key: &str) -> &'static [&'static str] {
    match PLACED.contains(&key) {
        true => &["Transform"],
        false => &[],
    }
}

/// Whether the component of `entity` works also without what [comes with](comes_with) it: a
/// sound that is the same everywhere needs no place.
pub(super) fn does_without(key: &str, scene: SceneView<'_>, entity: Entity) -> bool {
    let emitter = scene.world().get::<&AudioEmitter>(entity);
    key == "AudioEmitter" && emitter.is_ok_and(|it| !it.spatial)
}

/// Looks for a Particle Effect to begin with.
pub(super) const PRESETS: [(&str, fn() -> ParticleEffect); 4] = [
    ("Fire", ParticleEffect::fire),
    ("Smoke", ParticleEffect::smoke),
    ("Sparks", ParticleEffect::sparks),
    ("Dust", ParticleEffect::dust),
];

/// The fields that make the look of `preset`.
pub(super) fn look_of(preset: &ParticleEffect) -> Vec<(Vec<Step>, Value)> {
    let Value::Struct(fields) = preset.to_value() else {
        return Vec::new();
    };
    let is_look = |(key, _): &(schema::Name, Value)| {
        !matches!(&**key, "capacity" | "show_gizmos" | "texture_path")
    };
    let fields = fields.into_iter().filter(is_look);
    fields
        .map(|(key, value)| (vec![Step::Field(key)], value))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::ComponentRegistry;

    /// Another name for one of them would make a rule here do nothing.
    #[test]
    fn every_name_here_is_one_of_the_engine() {
        let registry = ComponentRegistry::engine();
        let fields: [(&str, &[&str]); 17] = [
            ("Camera", &["fov", "projection", "near", "far"]),
            (
                "DirectionalLight",
                &["direction", "shadow_enabled", "shadow_normal_offset"],
            ),
            ("PointLight", &[]),
            ("SpotLight", &[]),
            ("RigidBody", &["body_type", "gravity_scale"]),
            ("Collider", &[]),
            ("CharacterMovement", &[]),
            (
                "AudioEmitter",
                &["spatial", "max_distance", "hide_range_in_game"],
            ),
            ("AudioListener", &[]),
            ("MeshRenderer", &[]),
            ("GraphRunner", &["graph", "values"]),
            ("AnimGraphRunner", &["graph"]),
            ("ClawScript", &["script"]),
            (
                "ParticleEffect",
                &["capacity", "show_gizmos", "texture_path"],
            ),
            ("StaticCollision", &[]),
            ("Transform", &[]),
            (ONE_IN_SCENE, &[]),
        ];
        for (key, fields) in fields {
            let component = registry.get(key).unwrap_or_else(|| panic!("no {key}"));
            for field in fields {
                let value = component.ty.default_value();
                assert!(value.field(field).is_some(), "no {field} in {key}");
            }
        }
        let is_known = |key: &&str| fields.iter().any(|(known, _)| known == key);
        assert!(ONE_OF.iter().chain(&PLACED).all(is_known));
    }

    #[test]
    fn an_edit_takes_the_other_end_along() {
        let registry = ComponentRegistry::engine();
        let cases = [
            ("SpotLight", "inner_angle", 80.0, "outer_angle", 80.0),
            ("SpotLight", "outer_angle", 10.0, "inner_angle", 10.0),
            ("SpotLight", "inner_angle", 20.0, "outer_angle", 45.0),
            ("Camera", "near", 2000.0, "far", 2000.001),
            ("Camera", "near", 65536.0, "far", 65536.0f32.next_up()),
            ("Camera", "far", 0.002, "near", 0.001),
            ("ParticleEffect", "lifetime_max", 0.5, "lifetime_min", 0.5),
            ("OrbitCamera", "min_distance", 50.0, "max_distance", 50.0),
        ];
        for (key, edited, number, other, expected) in cases {
            let ty = registry.get(key).expect("known").ty;
            let old = ty.default_value();
            let mut value = old.clone();
            value.set(edited, Value::F32(number));
            take_along(ty, &[Step::Field(edited.into())], &old, &mut value);
            assert_eq!(value.field(edited), Some(&Value::F32(number)), "{key}");
            assert_eq!(value.field(other), Some(&Value::F32(expected)), "{key}");
        }
    }

    /// Also whole numbers, and below the component itself.
    #[test]
    fn any_pair_stays_in_order() {
        #[derive(Debug, Default, schema::Schema)]
        struct Arm {
            #[schema(at_most = "most")]
            least: i32,
            most: i32,
            joint: Joint,
        }
        #[derive(Debug, Default, schema::Schema)]
        enum Joint {
            #[default]
            Fixed,
            Bends {
                #[schema(at_most = "high")]
                low: f32,
                high: f32,
            },
        }
        let ty = <Arm as schema::Schema>::describe();
        let text = "(least: 1, most: 5, joint: Bends(low: 1.0, high: 5.0))";
        let old = ty.read(&schema::Node::parse(text).expect("a text"), "type");
        let int = |value| schema::Data::to_value(&value);
        let field = |key: &'static str| Step::Field(key.into());
        let below = |key| vec![field("joint"), Step::Case("Bends".into()), field(key)];
        for (edited, new, other) in [
            (vec![field("least")], int(9i32), vec![field("most")]),
            (vec![field("most")], int(-9i32), vec![field("least")]),
            (below("low"), Value::F32(9.0), below("high")),
            (below("high"), Value::F32(-9.0), below("low")),
        ] {
            let mut value = old.clone();
            assert!(value.put(&edited, Some(new.clone())));
            take_along(ty, &edited, &old, &mut value);
            assert_eq!(value.at(&edited), Some(&new));
            assert_eq!(value.at(&other), Some(&new));
            assert_eq!(old.changes_to(&value).len(), 2);
        }
    }

    #[test]
    fn a_script_has_the_path_that_its_file_would_have() {
        let registry = ComponentRegistry::engine();
        let ty = registry.get("ClawScript").expect("known").ty;
        let old = ty.default_value();
        for (typed, expected) in [
            ("scripts\\Door.claw", "scripts/Door.claw"),
            ("scripts\\", "scripts"),
            ("scripts", "scripts"),
            ("", ""),
        ] {
            let mut value = old.clone();
            value.set("script", Value::Text(typed.into()));
            take_along(ty, &[Step::Field("script".into())], &old, &mut value);
            let now = value.field("script").and_then(Value::as_text);
            assert_eq!(now, Some(expected));
        }
    }

    #[test]
    fn another_graph_clears_the_values_of_the_old_one() {
        let registry = ComponentRegistry::engine();
        let runner = registry.get("GraphRunner").expect("known").ty;
        let text = r#"(graph: "graphs/a.graph", values: {"a": (type: "Colour")})"#;
        let old = runner.read(&schema::Node::parse(text).expect("a text"), "type");
        for (graph, is_other) in [("graphs\\a.graph", false), ("graphs\\b.graph", true)] {
            let mut value = old.clone();
            value.set("graph", Value::Text(graph.into()));
            take_along(runner, &[Step::Field("graph".into())], &old, &mut value);
            let now = value.field("graph").and_then(Value::as_text);
            assert_eq!(now, Some(&*graph.replace('\\', "/")));
            let none = Value::Map(Default::default());
            assert_eq!(value.field("values") == Some(&none), is_other);
            assert_eq!(value == old, !is_other);
        }
    }
}
