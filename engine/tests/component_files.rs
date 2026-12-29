//! What a component in a scene file loads as, and is saved as again. The answers
//! in `data/component_files.txt` were written by the code before M18.2, with its
//! hand-written readers.

use rust_engine::engine::scene::{load_scene_from_string, serialize_scene_to_string};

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

/// What a scene with this component is saved as, or that it does not load.
fn saved(component: &str) -> String {
    let scene = format!(
        r#"(name: "s", entities: [(name: "e", guid: Some("33333333-3333-4333-8333-333333333333"), components: [{component}])])"#
    );
    let mut world = hecs::World::new();
    match load_scene_from_string(&mut world, &scene, "") {
        Ok(loaded) => serialize_scene_to_string(&world, "s", &loaded.roots).expect("a text"),
        Err(_) => "does not load\n".into(),
    }
}

/// `== name`, the lines of the component as it is saved, and so on.
fn answers() -> String {
    let mut all = String::new();
    for (name, component) in cases() {
        let scene = saved(&component).replace("\r\n", "\n");
        let inside = "            components: [\n";
        let text = match scene.split_once(inside) {
            Some((_, rest)) => rest.split("\n            ],\n").next().unwrap_or(rest),
            None => &scene,
        };
        all += &format!("== {name}\n");
        for line in text.lines() {
            all += line.strip_prefix("                ").unwrap_or(line);
            all += "\n";
        }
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
