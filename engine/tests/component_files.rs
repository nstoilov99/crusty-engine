//! What a component in a scene file loads as, and is saved as again. The answers
//! in `data/component_files.txt` were written by the code before M18.2, with its
//! hand-written readers.

use rust_engine::engine::ecs::{ComponentRegistry, EntityGuid, KeptData, Name};
use rust_engine::engine::scene::{load_scene_from_string, serialize_scene_to_string};
use schema::sample::Dice;
use schema::{Node, Value, Writer};

const DOES_NOT_LOAD: &str = "does not load\n";
const ANSWERS: &str = include_str!("data/component_files.txt");

/// Each component with its fields, none of them at its default.
const COMPONENTS: &[(&str, &[(&str, &str)])] = &[
    (
        "Transform",
        &[
            ("position", "(1.5, -2.0, 3.25)"),
            ("rotation", "(0.1, 0.2, 0.3, 0.9)"),
            ("scale", "(2.0, 0.5, 1.25)"),
        ],
    ),
    (
        "MeshRenderer",
        &[
            ("mesh_path", r#""models/Duck.glb""#),
            ("material_paths", r#"["a.material", ""]"#),
            ("material_index", "3"),
            ("visible", "false"),
            ("cast_shadows", "false"),
            ("receive_shadows", "false"),
            ("base_color_factor", "(0.9, 0.5, 0.2, 0.75)"),
            ("metallic_factor", "0.25"),
            ("roughness_factor", "0.75"),
            ("emissive_factor", "(0.1, 0.2, 0.3)"),
        ],
    ),
    (
        "Camera",
        &[
            ("fov", "75.0"),
            ("near", "0.5"),
            ("far", "500.0"),
            ("active", "false"),
            ("projection", r#"{"type": "Orthographic", "size": 12.0}"#),
            ("clear_color", "(0.2, 0.3, 0.4)"),
            ("priority", "-5"),
        ],
    ),
    (
        "DirectionalLight",
        &[
            ("direction", "(0.5, 0.25, -1.0)"),
            ("color", "(1.0, 0.9, 0.8)"),
            ("intensity", "2.5"),
            ("shadow_enabled", "true"),
            ("shadow_normal_offset", "2.5"),
        ],
    ),
    (
        "PointLight",
        &[
            ("color", "(1.0, 0.5, 0.0)"),
            ("intensity", "5.0"),
            ("radius", "20.0"),
            ("shadow_enabled", "true"),
            ("falloff", r#""InverseSquare""#),
        ],
    ),
    (
        "SpotLight",
        &[
            ("color", "(1.0, 0.5, 0.25)"),
            ("intensity", "5.0"),
            ("radius", "20.0"),
            ("inner_angle", "12.5"),
            ("outer_angle", "60.0"),
            ("falloff", r#""Linear""#),
        ],
    ),
    (
        "Sky",
        &[
            ("hour", "17.25"),
            ("day_minutes", "40.0"),
            ("tilt", "-12.5"),
            ("air", "1.5"),
            ("haze", "0.25"),
            ("fog", "2.5"),
            ("fog_base", "-3.0"),
            ("fog_falloff", "25.0"),
        ],
    ),
    ("Player", &[]),
    ("StaticCollision", &[]),
    (
        "RigidBody",
        &[
            ("body_type", r#""Kinematic""#),
            ("mass", "2.5"),
            ("linear_damping", "0.25"),
            ("angular_damping", "0.75"),
            ("can_sleep", "false"),
            ("gravity_scale", "-0.5"),
            ("lock_rotation", "(true, false, true)"),
            ("continuous_collision", "true"),
        ],
    ),
    (
        "Collider",
        &[
            (
                "shape",
                r#"{"type": "Capsule", "half_height": 0.9, "radius": 0.35}"#,
            ),
            ("friction", "0.25"),
            ("restitution", "0.75"),
            ("is_sensor", "true"),
        ],
    ),
    (
        "GraphRunner",
        &[
            ("graph", r#""graphs/door.graph""#),
            ("enabled", "false"),
            (
                "values",
                r#"{
                "door": (type: "Object", id: "11111111-1111-4111-8111-111111111111"),
                "speed": (type: "Float", value: 2.5),
                "count": (type: "Int", value: -7),
                "open": (type: "Bool", value: true),
                "label": (type: "Text", value: "A \"b\"\n\u{e9}"),
                "way": (type: "Vec3", value: (1.0, 2.0, 3.0)),
            }"#,
            ),
        ],
    ),
    (
        "ClawScript",
        &[("script", r#""scripts/Door.claw""#), ("enabled", "false")],
    ),
    (
        "AnimGraphRunner",
        &[
            ("graph", r#""graphs/walk.animgraph""#),
            ("enabled", "false"),
        ],
    ),
    (
        "CharacterMovement",
        &[
            ("walk_speed", "2.0"),
            ("run_speed", "6.0"),
            ("accel", "10.0"),
            ("decel", "15.0"),
            ("jump_height", "2.5"),
            ("turn_rate_deg", "360.0"),
            ("step_height", "0.5"),
            ("standing_friction", "0.25"),
        ],
    ),
    (
        "PlayerInput",
        &[
            ("mapping_context", r#""demo""#),
            ("move_action", r#""go""#),
            ("look_action", r#""see""#),
            ("jump_action", r#""hop""#),
            ("sprint_action", r#""dash""#),
        ],
    ),
    (
        "OrbitCamera",
        &[
            ("target", r#"Some("22222222-2222-4222-8222-222222222222")"#),
            ("distance", "5.0"),
            ("min_distance", "2.0"),
            ("max_distance", "9.0"),
            ("pivot_height", "1.0"),
            ("shoulder", "0.25"),
            ("sensitivity", "0.005"),
            ("pitch_min_deg", "-45.0"),
            ("pitch_max_deg", "45.0"),
        ],
    ),
    (
        "AudioEmitter",
        &[
            ("clip_path", r#""audio/rain.ogg""#),
            ("bus", r#""Ambient""#),
            ("volume_db", "-6.0"),
            ("pitch", "1.5"),
            ("looping", "true"),
            ("auto_play", "true"),
            ("spatial", "true"),
            ("max_distance", "20.0"),
            ("hide_range_in_game", "false"),
        ],
    ),
    ("AudioListener", &[("active", "false")]),
    (
        "ParticleEffect",
        &[
            ("enabled", "false"),
            ("capacity", "512"),
            ("emission_rate", "60.0"),
            ("burst_count", "8"),
            ("burst_interval", "1.5"),
            (
                "spawn_shape",
                r#"{"shape": "Cone", "angle_rad": 0.25, "radius": 0.75}"#,
            ),
            ("lifetime_min", "0.25"),
            ("lifetime_max", "3.0"),
            ("initial_velocity", "(0.0, 1.0, 3.0)"),
            ("velocity_variance", "0.75"),
            (
                "update_modules",
                r#"[
                {"module": "Gravity", "value": (0.0, 0.0, -9.8)},
                {"module": "Drag", "value": 0.5},
                {"module": "Wind", "value": (1.0, 0.0, 0.0)},
                {"module": "CurlNoise", "strength": 2.0, "scale": 0.5, "speed": 0.25},
                {"module": "ColorOverLife", "start": (1.0, 0.5, 0.25, 1.0), "end": (0.0, 0.0, 0.0, 0.0)},
                {"module": "SizeOverLife", "start": 0.25, "end": 0.5},
            ]"#,
            ),
            ("render_mode", r#""Billboard""#),
            ("texture_path", r#""textures/smoke.png""#),
            ("soft_fade_distance", "0.5"),
            ("show_gizmos", "true"),
        ],
    ),
];

/// Other cases, and the spellings of older files: the component and its fields.
const MORE: &[(&str, &str, &str)] = &[
    (
        "one material by its old name",
        "MeshRenderer",
        r#"mesh_path: "a.mesh", material_path: "old.material""#,
    ),
    (
        "one material by both names",
        "MeshRenderer",
        r#"material_path: "old.material", material_paths: ["new.material"]"#,
    ),
    (
        "the place of a mesh in a list",
        "MeshRenderer",
        "mesh_index: 7, material_index: 0",
    ),
    (
        "a perspective",
        "Camera",
        r#"fov: 60.0, near: 0.1, far: 10.0, active: true, projection: "Perspective""#,
    ),
    (
        "a perspective as a bare name",
        "Camera",
        "fov: 60.0, near: 0.1, far: 10.0, active: true, projection: Perspective",
    ),
    (
        "an orthographic view without its type",
        "Camera",
        r#"fov: 60.0, near: 0.1, far: 10.0, active: true, projection: {"size": 3.0}"#,
    ),
    (
        "a shadow bias",
        "DirectionalLight",
        "direction: (0.0, 0.0, -1.0), color: (1.0, 1.0, 1.0), intensity: 1.0, shadow_bias: 0.005",
    ),
    (
        "a falloff as a bare name",
        "PointLight",
        "color: (1.0, 1.0, 1.0), intensity: 1.0, radius: 2.0, falloff: Linear",
    ),
    (
        "a linear falloff",
        "PointLight",
        r#"color: (1.0, 1.0, 1.0), intensity: 1.0, radius: 2.0, falloff: "Linear""#,
    ),
    (
        "a quadratic falloff",
        "PointLight",
        r#"color: (1.0, 1.0, 1.0), intensity: 1.0, radius: 2.0, falloff: "Quadratic""#,
    ),
    (
        "a falloff that nobody knows",
        "PointLight",
        r#"color: (1.0, 1.0, 1.0), intensity: 1.0, radius: 2.0, falloff: "Cubic""#,
    ),
    ("a dynamic body", "RigidBody", r#"body_type: "Dynamic""#),
    ("a static body", "RigidBody", r#"body_type: "Static""#),
    (
        "a body type as a bare name",
        "RigidBody",
        "body_type: Static",
    ),
    (
        "a box",
        "Collider",
        r#"shape: {"type": "Cuboid", "half_extents": (1.0, 2.0, 3.0)}"#,
    ),
    (
        "a ball",
        "Collider",
        r#"shape: {"type": "Ball", "radius": 2.0}"#,
    ),
    (
        "a shape as a struct",
        "Collider",
        r#"shape: (type: "Ball", radius: 2.0)"#,
    ),
    (
        "a box without its type",
        "Collider",
        "shape: (half_extents: (1.0, 2.0, 3.0))",
    ),
    (
        "a capsule without its type",
        "Collider",
        "shape: (half_height: 1.0, radius: 0.5)",
    ),
    (
        "a ball without its type",
        "Collider",
        "shape: (radius: 0.5)",
    ),
    (
        "a box by its name",
        "Collider",
        "shape: Cuboid(half_extents: (1.0, 2.0, 3.0))",
    ),
    (
        "a box under its name",
        "Collider",
        r#"shape: {"Cuboid": {"half_extents": (1.0, 2.0, 3.0)}}"#,
    ),
    (
        "a radius that may be missing",
        "Collider",
        r#"shape: {"type": "Ball", "radius": Some(2.0)}"#,
    ),
    (
        "a graph by a Windows path",
        "GraphRunner",
        r#"graph: "graphs\\lib\\..\\door.graph""#,
    ),
    (
        "graph values that are no number",
        "GraphRunner",
        r#"graph: "t.graph", values: {"bad": (type: "Float", value: NaN), "far": (type: "Vec3", value: (0.0, inf, 0.0)), "good": (type: "Float", value: 2.5)}"#,
    ),
    (
        "an object that is none",
        "GraphRunner",
        r#"graph: "t.graph", values: {"door": (type: "Object", id: "BROKEN")}"#,
    ),
    (
        "a script by a Windows path",
        "ClawScript",
        r#"script: "scripts\\Door.claw""#,
    ),
    (
        "an animation graph by a Windows path",
        "AnimGraphRunner",
        r#"graph: "graphs\\walk.animgraph""#,
    ),
    ("a camera without a target", "OrbitCamera", "target: None"),
    ("the music bus", "AudioEmitter", r#"bus: "Music""#),
    ("the bus for sounds", "AudioEmitter", r#"bus: "SFX""#),
    ("a bus that nobody knows", "AudioEmitter", r#"bus: "Voice""#),
    ("too few particles", "ParticleEffect", "capacity: 8"),
    ("too many particles", "ParticleEffect", "capacity: 100000"),
    (
        "particles from a point",
        "ParticleEffect",
        r#"spawn_shape: "Point""#,
    ),
    (
        "a shape of particles as a bare name",
        "ParticleEffect",
        "spawn_shape: Point",
    ),
    (
        "a point with a tag",
        "ParticleEffect",
        r#"spawn_shape: {"shape": "Point"}"#,
    ),
    (
        "particles from a sphere",
        "ParticleEffect",
        r#"spawn_shape: {"shape": "Sphere", "radius": 2.0}"#,
    ),
    (
        "particles from a box",
        "ParticleEffect",
        r#"spawn_shape: {"shape": "Box", "half_extents": (1.0, 2.0, 3.0)}"#,
    ),
    (
        "a sphere that says nothing",
        "ParticleEffect",
        r#"spawn_shape: {"shape": "Sphere"}"#,
    ),
    (
        "a cone that says nothing",
        "ParticleEffect",
        r#"spawn_shape: {"shape": "Cone"}"#,
    ),
    (
        "a box that says nothing",
        "ParticleEffect",
        r#"spawn_shape: {"shape": "Box"}"#,
    ),
    (
        "a shape of particles without its name",
        "ParticleEffect",
        r#"spawn_shape: {"radius": 2.0}"#,
    ),
    (
        "modules that say nothing",
        "ParticleEffect",
        r#"update_modules: [{"module": "Gravity"}, {"module": "Drag"}, {"module": "Wind"}, {"module": "CurlNoise"}, {"module": "ColorOverLife"}, {"module": "SizeOverLife"}]"#,
    ),
    (
        "modules as structs",
        "ParticleEffect",
        r#"update_modules: [(module: "Drag", value: 2.0)]"#,
    ),
    (
        "a render mode as a bare name",
        "ParticleEffect",
        "render_mode: Billboard",
    ),
    ("whole numbers for others", "Sky", "hour: 7, fog: -0.0"),
    (
        "a number with a plus",
        "Sky",
        "hour: +7.5e0, fog_base: -1e-3",
    ),
    ("a number with an underscore", "Sky", "hour: 1_0.5"),
    ("a number that starts with its point", "Sky", "hour: .5"),
    (
        "a whole number with an underscore",
        "Sky",
        "hour: 1_0, tilt: -0",
    ),
    (
        "a perspective with a size",
        "Camera",
        r#"fov: 60.0, near: 0.1, far: 10.0, active: true, projection: {"type": "Perspective", "size": 3.0}"#,
    ),
    (
        "a projection that nobody knows",
        "Camera",
        "fov: 60.0, near: 0.1, far: 10.0, active: true, projection: Fisheye(size: 3.0)",
    ),
    (
        "a sphere by its name",
        "ParticleEffect",
        "spawn_shape: Sphere(radius: 2.0)",
    ),
    (
        "a falloff that is nothing",
        "PointLight",
        "color: (1.0, 1.0, 1.0), intensity: 1.0, radius: 2.0, falloff: ()",
    ),
    (
        "whole numbers in other bases",
        "ParticleEffect",
        "capacity: 0x2_00, burst_count: 0b101",
    ),
    (
        "a value that is no number",
        "Sky",
        "hour: NaN, tilt: inf, air: -inf",
    ),
];

/// Every case: its name and its component as a file has it.
fn cases() -> Vec<(String, String)> {
    let mut cases = Vec::new();
    let text = |component: &str, fields: String| format!(r#"(type: "{component}", {fields})"#);
    for (component, fields) in COMPONENTS {
        let all_but = |out: Option<&str>| {
            let kept = fields.iter().filter(|(name, _)| Some(*name) != out);
            let kept: Vec<_> = kept
                .map(|(name, value)| format!("{name}: {value}"))
                .collect();
            text(component, kept.join(", "))
        };
        cases.push((component.to_string(), all_but(None)));
        cases.push((
            format!("{component} that says nothing"),
            text(component, String::new()),
        ));
        for (name, _) in *fields {
            cases.push((format!("{component} without {name}"), all_but(Some(name))));
        }
    }
    for (name, component, fields) in MORE {
        cases.push((name.to_string(), text(component, fields.to_string())));
    }
    cases
}

/// The entity of a scene that has these components, or that it does not load.
fn load(components: &str) -> Option<(hecs::World, hecs::Entity)> {
    let scene = format!(
        r#"(name: "s", entities: [(name: "e", guid: Some("33333333-3333-4333-8333-333333333333"), components: [{components}])])"#
    );
    let mut world = hecs::World::new();
    let loaded = load_scene_from_string(&mut world, &scene, "").ok()?;
    Some((world, loaded.roots[0]))
}

/// The lines of the components of `entity`, as a scene file has them.
fn save(world: &hecs::World, entity: hecs::Entity) -> String {
    let scene = serialize_scene_to_string(world, "s", &[entity]).expect("a text");
    let scene = scene.replace("\r\n", "\n");
    let Some((_, rest)) = scene.split_once("            components: [\n") else {
        return String::new();
    };
    let inside = rest
        .split("            ],\n        ),")
        .next()
        .unwrap_or(rest);
    let lines = inside.lines();
    let lines = lines.map(|line| line.strip_prefix("                ").unwrap_or(line));
    lines.map(|line| format!("{line}\n")).collect()
}

/// `== name`, the lines of the component as it is saved, and so on.
fn answers() -> String {
    let mut all = String::new();
    for (name, component) in cases() {
        let text = match load(&component) {
            Some((world, entity)) => save(&world, entity),
            None => DOES_NOT_LOAD.into(),
        };
        all += &format!("== {name}\n{text}");
    }
    all
}

#[test]
fn a_component_loads_and_is_saved_as_ever() {
    let now = answers();
    if std::env::var_os("WRITE_COMPONENT_FILES").is_some() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/component_files.txt"
        );
        std::fs::write(path, &now).expect("written");
        return;
    }
    let (now, then) = (sections(&now), sections(ANSWERS));
    assert_eq!(now.len(), then.len());
    for (now, then) in now.iter().zip(&then) {
        assert_eq!(now, then);
    }
}

fn sections(all: &str) -> Vec<&str> {
    all.split("== ").skip(1).collect()
}

/// Without the field that only the old code has: nothing reads it.
fn without_index(text: &str) -> String {
    let lines = text
        .lines()
        .filter(|line| !line.starts_with("    material_index: "));
    lines.map(|line| format!("{line}\n")).collect()
}

/// An entity with this component, made with its description alone.
fn build(registry: &ComponentRegistry, key: &str, value: &Value) -> (hecs::World, hecs::Entity) {
    let mut builder = registry.build([(&schema::Name::from(key.to_string()), value)]);
    builder.add(Name::new("e")).add(EntityGuid::new());
    let mut world = hecs::World::new();
    let entity = world.spawn(builder.build());
    (world, entity)
}

/// The lines of the components of `entity`, written with their descriptions.
fn write(registry: &ComponentRegistry, world: &hecs::World, entity: hecs::Entity) -> String {
    let mut all = String::new();
    for (key, value) in registry.read(world, entity) {
        let mut writer = Writer::new();
        let component = registry.get(&key).expect("known");
        writer.component(component.ty, &value, ("type", &key));
        all += &(writer.finish() + ",\n");
    }
    all
}

/// Where the old code lost what a file says: the case, a part of what it saved,
/// and what is saved there now. Of one that did not load at all the first is empty.
const KEPT_NOW: &[(&str, &str, &str)] = &[
    (
        "a falloff as a bare name",
        r#"falloff: "Quadratic""#,
        r#"falloff: "Linear""#,
    ),
    (
        "a falloff that is nothing",
        r#"falloff: "Quadratic""#,
        "falloff: ()",
    ),
    ("a falloff that nobody knows", "", r#"falloff: "Cubic""#),
    (
        "a projection that nobody knows",
        "projection: {\n        \"type\": \"Orthographic\",\n        \"size\": 3.0,\n    }",
        "projection: Fisheye(size: 3.0)",
    ),
    (
        "a perspective with a size",
        r#""type": "Orthographic""#,
        r#""type": "Perspective""#,
    ),
    (
        "a sphere by its name",
        r#"spawn_shape: "Point""#,
        "spawn_shape: {\n        \"shape\": \"Sphere\",\n        \"radius\": 2.0,\n    }",
    ),
    (
        "a body type as a bare name",
        r#"body_type: "Dynamic""#,
        r#"body_type: "Static""#,
    ),
    (
        "graph values that are no number",
        "values: {\n",
        "values: {\n        \"bad\": (\n            type: \"Float\",\n            value: NaN,\n        ),\n        \"far\": (\n            type: \"Vec3\",\n            value: (0.0, inf, 0.0),\n        ),\n",
    ),
    ("a bus that nobody knows", r#"bus: "SFX""#, r#"bus: "Voice""#),
    ("too few particles", "capacity: 256", "capacity: 8"),
    ("too many particles", "capacity: 4096", "capacity: 100000"),
    (
        "a shape of particles without its name",
        r#"spawn_shape: "Point""#,
        r#"spawn_shape: {"radius": 2.0}"#,
    ),
];

#[test]
fn a_description_reads_and_writes_what_the_old_code_does() {
    let registry = ComponentRegistry::engine();
    let (cases, answers) = (cases(), sections(ANSWERS));
    assert_eq!(cases.len(), answers.len());
    let mut wrong = String::new();
    for ((name, text), answer) in cases.iter().zip(answers) {
        let then = without_index(answer.split_once('\n').expect("a name").1);
        let Ok(node) = Node::parse(text) else {
            assert_eq!(then, DOES_NOT_LOAD, "{name}");
            continue;
        };
        let key = node.field("type").and_then(Node::as_text).expect("a type");
        let value = registry.get(key).expect("known").ty.read(&node, "type");
        let (world, entity) = build(&registry, key, &value);
        let new = write(&registry, &world, entity);
        let old = without_index(&save(&world, entity));
        if let Some((_, was, now)) = KEPT_NOW.iter().find(|(kept, ..)| kept == name) {
            if then == DOES_NOT_LOAD {
                assert!(was.is_empty() && new.contains(now), "{name}: {new}");
                continue;
            }
            assert!(then.contains(was), "{name}: {then}");
            assert_eq!(new, then.replacen(was, now, 1), "{name}");
            // The program has what is saved, or what stands in for it as before.
            // But the old code took any projection with a size for orthographic.
            let is_same = old == new || old == then;
            assert!(is_same || old.contains("Perspective"), "{name}: {old}");
            continue;
        }
        // Where the old code gave up a whole scene, the component is there now.
        let now = if then == DOES_NOT_LOAD { &new } else { &then };
        if new != *now || old != *now {
            wrong += &format!("== {name}\n{then}-- new\n{new}-- by the old writer\n{old}");
        }
        if let Some((world, entity)) = load(text) {
            let new = write(&registry, &world, entity);
            if new != then {
                wrong += &format!("== {name}\n{then}-- after the old reader\n{new}");
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn any_value_is_written_as_by_the_old_code() {
    let registry = ComponentRegistry::engine();
    let mut dice = Dice::new(18);
    for component in registry.iter() {
        for _ in 0..500 {
            let mut value = dice.of_type(component.ty, 0);
            // The old reader brings it into its range.
            if let Some(Value::Int(capacity)) = value.field_mut("capacity") {
                capacity.value = 512;
            }
            let (world, entity) = build(&registry, &component.ty.key, &value);
            assert!(world.get::<&KeptData>(entity).is_err(), "{value:?}");
            let new = write(&registry, &world, entity);
            assert_eq!(new, without_index(&save(&world, entity)));

            let node = Node::parse(&new[..new.len() - 2]).expect("a text");
            let read = component.ty.read(&node, "type");
            assert_eq!(read, value, "after a file");
            let (world, entity) = build(&registry, &component.ty.key, &read);
            assert_eq!(component.read(&world, entity).as_ref(), Some(&value));

            let (world, entity) = load(&new).unwrap_or_else(|| panic!("loads: {new}"));
            assert_eq!(
                write(&registry, &world, entity),
                new,
                "after the old reader"
            );
        }
    }
}

#[test]
fn an_entity_with_all_components_is_written_as_by_the_old_code() {
    let registry = ComponentRegistry::engine();
    let keys: Vec<_> = registry
        .iter()
        .map(|component| component.ty.key.as_ref())
        .collect();
    let known: Vec<_> = COMPONENTS.iter().map(|(key, _)| *key).collect();
    assert_eq!(keys, known);
    let full = COMPONENTS.iter().map(|(key, _)| {
        let mut cases = cases().into_iter();
        cases.find(|(name, _)| name == key).expect("a case").1
    });
    let text = full.collect::<Vec<_>>().join(", ");
    let (world, entity) = load(&text).expect("loads");
    let old = without_index(&save(&world, entity));
    assert_eq!(write(&registry, &world, entity), old);
}
