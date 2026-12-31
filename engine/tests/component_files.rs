//! What a component in a scene file loads as, and is saved as again. The answers
//! in `data/component_files.txt` were written by the code before M18.2, with its
//! hand-written readers, and are never written again. What is saved in another way
//! since then is in `data/component_files_changes.txt`.

use rust_engine::engine::ecs::{EntityGuid, KeptData, Name};
use rust_engine::engine::scene::scene_serializer::spawn_scene;
use rust_engine::engine::scene::{
    load_scene_from_string, read_scene, scene_to_binary, serialize_scene_to_string,
};
use schema::sample::Dice;

#[path = "common/plugin.rs"]
mod plugin;
use plugin::with_plugin;

const DOES_NOT_LOAD: &str = "does not load\n";
const ANSWERS: &str = include_str!("data/component_files.txt");

/// Each component that there was before M18.2, with its fields, none of them at its
/// default. A new one does not belong here.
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
    let loaded = load_scene_from_string(&with_plugin(), &mut world, &scene, "").ok()?;
    is_same_in_a_package(&scene);
    Some((world, loaded.roots[0]))
}

/// A package has the scene in its binary form. That is without the text of what this
/// engine does not know, so what Rust has of it is compared.
fn is_same_in_a_package(scene: &str) {
    let registry = with_plugin();
    let values = |file: &[u8]| {
        let read = read_scene(&registry, file, "").expect(scene);
        let mut world = hecs::World::new();
        let entity = spawn_scene(&registry, &mut world, read).roots[0];
        let _ = world.remove_one::<KeptData>(entity);
        registry.read(&world, entity)
    };
    let binary = scene_to_binary(scene.as_bytes()).expect(scene);
    assert_eq!(values(scene.as_bytes()), values(&binary), "{scene}");
}

#[test]
fn a_component_that_nobody_knows_does_not_stop_a_package() {
    let known = r#"(type: "Name", name: "e")"#;
    for fields in ["", "a: 'x'", r#"a: {1: "b", 2: 'c'}, b: Some(1.5)"#] {
        let unknown = format!(r#"{known}, (type: "Future", {fields})"#);
        load(&unknown).expect("loads without it");
    }
}

/// The lines of the components of `entity`, as a scene file has them.
fn save(world: &hecs::World, entity: hecs::Entity) -> String {
    let scene = serialize_scene_to_string(&with_plugin(), world, "s", &[entity]);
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

fn sections(all: &str) -> Vec<&str> {
    all.split("== ").skip(1).collect()
}

/// Without the field that only the old code had: nothing read it.
fn without_index(text: &str) -> String {
    let lines = text
        .lines()
        .filter(|line| !line.starts_with("    material_index: "));
    lines.map(|line| format!("{line}\n")).collect()
}

/// Every case that is not as with the old code, in the form of [`ANSWERS`]: what is
/// saved now, and what the program has if that is something else. Each is one that
/// the plan of M18.2 names, or a case that came later, at the end of [`MORE`]. `WRITE_COMPONENT_FILES=1` writes the file.
const CHANGES: &str = include_str!("data/component_files_changes.txt");

#[test]
fn a_component_loads_and_is_saved_as_ever() {
    let (cases, answers) = (cases(), sections(ANSWERS));
    assert!(cases.len() >= answers.len());
    let mut changes = String::new();
    // Those that came later have no answer of the old code.
    let answers = answers.into_iter().map(Some).chain(std::iter::repeat(None));
    for ((name, text), answer) in cases.iter().zip(answers) {
        let then = answer.map(|answer| {
            let (title, then) = answer.split_once('\n').expect("a name");
            assert_eq!(name, title);
            without_index(then)
        });
        let (mut saved, mut in_program) = (DOES_NOT_LOAD.to_string(), None);
        if let Some((mut world, entity)) = load(text) {
            saved = save(&world, entity);
            let _ = world.remove_one::<KeptData>(entity);
            in_program = Some(save(&world, entity)).filter(|text| *text != saved);
        }
        if then.is_none_or(|then| saved != then) || in_program.is_some() {
            changes += &format!("== {name}\n{saved}");
            if let Some(text) = in_program {
                changes += &format!("-- the program has\n{text}");
            }
        }
    }
    if std::env::var_os("WRITE_COMPONENT_FILES").is_some() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
        let path = format!("{folder}component_files_changes.txt");
        std::fs::write(path, &changes).expect("written");
        return;
    }
    let (now, then) = (sections(&changes), sections(CHANGES));
    for (now, then) in now.iter().zip(&then) {
        assert_eq!(now, then);
    }
    assert_eq!(now.len(), then.len());
}

#[test]
fn any_value_is_the_same_after_a_file() {
    let registry = with_plugin();
    assert!(registry.get("Follows").is_some(), "that of a plugin too");
    let mut dice = Dice::new(18);
    for component in registry.iter() {
        for _ in 0..500 {
            let value = dice.of_type(component.ty, 0);
            let key = &component.ty.key;
            let mut world = hecs::World::new();
            let mut parts = registry.build([(key, &value)]);
            parts.add(Name::new("e")).add(EntityGuid::new());
            let entity = world.spawn(parts.build());
            assert!(world.get::<&KeptData>(entity).is_err(), "{value:?}");
            assert_eq!(component.read(&world, entity).as_ref(), Some(&value));

            let text = save(&world, entity);
            let (world, entity) = load(&text).unwrap_or_else(|| panic!("loads: {text}"));
            assert_eq!(component.read(&world, entity).as_ref(), Some(&value));
            assert_eq!(save(&world, entity), text);
        }
    }
}

#[test]
fn an_entity_with_all_components_is_saved_as_with_each_alone() {
    let registry = with_plugin();
    let known: Vec<_> = COMPONENTS.iter().map(|(key, _)| *key).collect();
    let keys = registry.iter().map(|component| component.ty.key.as_ref());
    let keys: Vec<_> = keys.filter(|key| known.contains(key)).collect();
    assert_eq!(keys, known, "none is gone, and the order is as before");
    let cases = cases();
    let full = COMPONENTS.iter().map(|(key, _)| {
        let mut cases = cases.iter();
        cases.find(|(name, _)| name == key).expect("a case")
    });
    let (texts, alone): (Vec<_>, Vec<_>) = full
        .map(|(_, text)| {
            let (world, entity) = load(text).expect("loads");
            (text.as_str(), save(&world, entity))
        })
        .unzip();
    let (world, entity) = load(&texts.join(", ")).expect("loads");
    assert_eq!(save(&world, entity), alone.concat());
}
