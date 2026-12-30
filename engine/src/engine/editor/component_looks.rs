//! What the Inspector does for some of the engine's components beyond a row for each
//! field: rows that have no effect go away, a note says why nothing happens, and an edit
//! takes other fields along. The rows that are not those of a field are in
//! `inspector_crusty`: the slots of a mesh's materials, the variables of a graph, the
//! presets of a Particle Effect and what is only for the picture of the editor.
//! Everything else comes from the descriptions, also for a component of a game or a
//! plugin.

use glam::Vec3;
use hecs::{Entity, World};
use schema::{Data, Step, Type, Value};

use super::InspectorPanel;
use crate::engine::ecs::sky;
use crate::engine::ecs::ParticleEffect;
use crate::engine::scripting::normalize_graph_path;

/// The components of which an entity has one at most: it is a camera or one light.
const ONE_OF: [&str; 4] = ["Camera", "DirectionalLight", "PointLight", "SpotLight"];

/// Those that need a place to do something.
const PLACED: [&str; 2] = ["PointLight", "SpotLight"];

/// A line above the rows.
pub(super) enum Note {
    Dim(&'static str),
    Warning(&'static str),
}

pub(super) fn notes(key: &str, panel: &InspectorPanel, world: &World, entity: Entity) -> Vec<Note> {
    let mut notes = Vec::new();
    match key {
        "RigidBody" | "Collider" if panel.physics_inactive => {
            notes.push(Note::Warning(
                "The Rapier Physics plugin is off: this does nothing",
            ));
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
        "Sky" if sky::sky_entity(world) != Some(entity) => notes.push(Note::Warning(
            "The scene has another Sky, which is the one that counts",
        )),
        "DirectionalLight" if sky::sky(world).is_some() => {
            notes.push(Note::Dim("The hour of the Sky gives the direction"));
            notes.push(Note::Dim(
                "Color and intensity are those of a high sun on a clear day",
            ));
        }
        "StaticCollision" => notes.push(Note::Dim("Its mesh is in the scene's cooked collision")),
        _ => {}
    }
    notes
}

/// What people also search a component by.
pub(super) fn other_names(key: &str) -> &'static str {
    match key {
        "DirectionalLight" | "Sky" => "Sun",
        "AudioEmitter" => "Sound",
        "ParticleEffect" => "VFX",
        _ => "",
    }
}

/// Whether `field` has no effect while the component is as `value` says.
pub(super) fn has_no_effect(key: &str, field: &str, value: &Value, world: &World) -> bool {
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
        ("DirectionalLight", "direction") => sky::sky(world).is_some(),
        ("DirectionalLight", "shadow_normal_offset") => is_off("shadow_enabled"),
        ("AudioEmitter", "max_distance" | "hide_range_in_game") => is_off("spatial"),
        _ => false,
    }
}

/// What else changes when somebody edits the field `edited` of `value`, which has the
/// new one already. `old` is the component before that.
pub(super) fn take_along(ty: &Type, edited: &str, old: &Value, value: &mut Value) {
    let key = &*ty.key;
    let number = |value: &Value, field: &str| match value.field(field) {
        Some(Value::F32(number)) => Some(*number),
        _ => None,
    };
    // The first one of a pair is the smaller one, by `gap` at least. The one that is
    // edited takes the other along.
    let in_order = |value: &mut Value, low: &str, high: &str, gap: f32| {
        let Some((small, big)) = number(value, low).zip(number(value, high)) else {
            return;
        };
        let is_apart = small + gap <= big && (gap == 0.0 || small < big);
        if is_apart || !(edited == low || edited == high) {
            return;
        }
        // The gap can be too small to make another number of a big one.
        let (field, number) = match edited == low {
            true if gap > 0.0 => (high, (small + gap).max(small.next_up())),
            true => (high, small),
            false if gap > 0.0 => (low, (big - gap).min(big.next_down())),
            false => (low, big),
        };
        value.set(field.to_string(), Value::F32(number));
    };
    for field in ty.fields() {
        if let Some(high) = &field.at_most {
            in_order(value, &field.key, high, 0.0);
        }
    }
    match (key, edited) {
        // Nothing is between two that are the same.
        ("Camera", _) => in_order(value, "near", "far", 0.001),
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
                let mut clean = normalize_graph_path(path);
                // Somebody types, and a name comes next.
                if path.ends_with(['/', '\\']) && !clean.is_empty() && !clean.ends_with('/') {
                    clean.push('/');
                }
                value.set(edited.to_string(), Value::Text(clean));
            }
        }
        _ => {}
    }
}

fn read<T: Data>(value: &Value) -> Option<T> {
    T::from_value(value, &mut Default::default())
}

/// Why `entity` cannot get this component.
pub(super) fn conflict(
    key: &str,
    has: impl Fn(&str) -> bool,
    world: &World,
) -> Option<&'static str> {
    if ONE_OF.contains(&key) && ONE_OF.iter().any(|other| has(other)) {
        return Some("An object is a camera or one light");
    }
    (key == "Sky" && sky::sky(world).is_some()).then_some("The scene has a Sky")
}

/// What an entity gets together with this component.
pub(super) fn comes_with(key: &str) -> &'static [&'static str] {
    match PLACED.contains(&key) {
        true => &["Transform"],
        false => &[],
    }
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
            take_along(ty, edited, &old, &mut value);
            assert_eq!(value.field(edited), Some(&Value::F32(number)), "{key}");
            assert_eq!(value.field(other), Some(&Value::F32(expected)), "{key}");
        }
    }

    #[test]
    fn a_script_has_the_path_that_its_file_would_have() {
        let registry = ComponentRegistry::engine();
        let ty = registry.get("ClawScript").expect("known").ty;
        let old = ty.default_value();
        for (typed, expected) in [
            ("scripts\\Door.claw", "scripts/Door.claw"),
            ("scripts\\", "scripts/"),
            ("scripts", "scripts"),
            ("", ""),
        ] {
            let mut value = old.clone();
            value.set("script", Value::Text(typed.into()));
            take_along(ty, "script", &old, &mut value);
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
            take_along(runner, "graph", &old, &mut value);
            let now = value.field("graph").and_then(Value::as_text);
            assert_eq!(now, Some(&*graph.replace('\\', "/")));
            let none = Value::Map(Default::default());
            assert_eq!(value.field("values") == Some(&none), is_other);
            assert_eq!(value == old, !is_other);
        }
    }
}
