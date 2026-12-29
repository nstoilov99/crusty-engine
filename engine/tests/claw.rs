//! What M21.1 set out to prove about Claw scripts, on the real plugins, the
//! real schedule and the real `rustc`.
#![cfg(feature = "claw")]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glam::Vec3;
use node_graph_types::{
    Edge, GraphDoc, GraphRealm, NodeInst, PropValue, EVENT_BEGIN_PLAY_TYPE_ID, EXEC_IN_PIN,
    EXEC_OUT_PIN,
};
use rust_engine::engine::ecs::commands::CommandBuffer;
use rust_engine::engine::ecs::components::{Name, Transform, TransformDirty};
use rust_engine::engine::ecs::resources::{EditorState, PlayMode, Resources, Time};
use rust_engine::engine::ecs::schedule::Schedule;
use rust_engine::engine::node_graph::NodeRegistry;
use rust_engine::engine::plugins::{
    ClawScriptingPlugin, GraphScriptingPlugin, PluginSet, PluginTargets,
};
use rust_engine::engine::scripting::claw::{ClawInstance, ClawRuntime};
use rust_engine::engine::scripting::{ClawScript, GraphRunner, GraphRuntime};

const DOOR: &str = include_str!("../../content/scripts/Door.claw");
/// Begin Play, then the door's `Lock` with `shut` ticked.
const LOCK: &str = include_str!("../../content/graphs/claw_lock.graph");

struct Game {
    root: PathBuf,
    world: hecs::World,
    resources: Resources,
    schedule: Schedule,
}

impl Game {
    fn new(test: &str, scripts: &[(&str, &str)], graphs: &[(&str, GraphDoc)]) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("claw-{test}"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        std::fs::create_dir_all(root.join("graphs")).unwrap();
        for (name, source) in scripts {
            let file = root.join("scripts").join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, source).unwrap();
        }
        for (name, doc) in graphs {
            let text = node_graph_types::serialize_graph(doc).unwrap();
            std::fs::write(root.join("graphs").join(name), text).unwrap();
        }
        let (mut resources, mut schedule) = (Resources::new(), Schedule::new());
        resources.insert(Time::new());
        let mut editor = EditorState::new();
        editor.play_mode = PlayMode::Playing;
        resources.insert(editor);
        let mut node_registry = NodeRegistry::new();
        let mut set = PluginSet::new();
        set.add(GraphScriptingPlugin::new(&root));
        set.add(ClawScriptingPlugin::new(&root, root.join("cache")));
        set.build_all(
            PluginTargets {
                schedule: &mut schedule,
                resources: &mut resources,
                node_registry: &mut node_registry,
            },
            None,
        );
        assert!(set.failures().is_empty(), "{:?}", set.failures());
        resources.insert(std::sync::Arc::new(node_registry));
        Self {
            root,
            world: hecs::World::new(),
            resources,
            schedule,
        }
    }

    fn spawn(&mut self, name: &str, x: f32, script: &str) -> hecs::Entity {
        let at = Transform::new(Vec3::new(x, 0.0, 0.0));
        let script = ClawScript::new(&format!("scripts/{script}"), true);
        self.world.spawn((Name(name.into()), at, script))
    }

    fn tick(&mut self, times: usize) {
        for _ in 0..times {
            self.resources.get_mut::<Time>().unwrap().delta = 0.125;
            let mut commands = CommandBuffer::new();
            self.schedule
                .run_raw(&mut self.world, &mut self.resources, &mut commands);
        }
    }

    fn at(&self, e: hecs::Entity) -> Vec3 {
        self.world.get::<&Transform>(e).unwrap().position
    }

    /// Which of these were marked as moved, by index; takes the marks off.
    fn marked(&mut self, of: &[hecs::Entity]) -> Vec<usize> {
        let mut marked = Vec::new();
        for (i, e) in of.iter().enumerate() {
            if self.world.remove_one::<TransformDirty>(*e).is_ok() {
                marked.push(i);
            }
        }
        marked
    }

    fn claw(&self) -> &ClawRuntime {
        self.resources.get::<ClawRuntime>().unwrap()
    }

    fn save(&self, name: &str, source: &str) {
        std::fs::write(self.root.join("scripts").join(name), source).unwrap();
    }

    /// Frames of no game time, until `done`.
    fn wait(&mut self, done: impl Fn(&ClawRuntime) -> bool) {
        let start = Instant::now();
        while !done(self.claw()) {
            assert!(start.elapsed() < Duration::from_secs(30), "nothing came");
            std::thread::sleep(Duration::from_millis(5));
            self.resources.get_mut::<Time>().unwrap().delta = 0.0;
            let mut commands = CommandBuffer::new();
            self.schedule
                .run_raw(&mut self.world, &mut self.resources, &mut commands);
        }
    }

    fn save_and_wait(&mut self, name: &str, source: &str) {
        let before = self.claw().loads;
        self.save(name, source);
        self.wait(|c| c.loads > before);
    }
}

#[test]
fn a_door_opens_for_the_player_and_reloads_with_its_values_kept() {
    let mut game = Game::new("door", &[("Door.claw", DOOR)], &[]);
    let player = game.world.spawn((
        Name("Player".into()),
        Transform::new(Vec3::new(1.0, 0.0, 0.0)),
    ));
    let door = game.spawn("Door", 0.0, "Door.claw");
    let far = game.spawn("Far door", 100.0, "Door.claw");

    game.tick(4);
    assert_eq!(game.at(door).z, 1.0, "half a second at 2 m/s");
    assert_eq!(game.at(far).z, 0.0);
    assert!(game.world.get::<&TransformDirty>(door).is_ok());
    assert!(game.world.get::<&TransformDirty>(far).is_ok());

    // Another speed, and a new field in front of the others: every offset
    // moves. The door has been open for 0.5 s and has to remember it.
    let edited = DOOR.replace("Speed = 2.0", "Speed = 3.0").replace(
        "Entity? player;",
        "Vec3 extra; bool more = true;\n Entity? player;",
    );
    game.save_and_wait("Door.claw", &edited);
    assert_eq!(game.at(door).z, 1.5, "0.5 s kept, at the new default speed");
    assert_eq!(game.at(far).z, 0.0);
    game.tick(1);
    assert_eq!(game.at(door).z, 1.875, "`player` and `home` were kept, too");

    // The player leaves the game. A handle to them is empty, not dangling.
    game.world.despawn(player).unwrap();
    game.tick(20);
    assert_eq!(game.at(door).z, 0.0);
    assert_eq!(game.claw().last_error, None);
}

#[test]
fn a_script_with_a_mistake_keeps_its_last_good_version() {
    let mut game = Game::new("mistake", &[("Door.claw", DOOR)], &[]);
    game.world
        .spawn((Name("Player".into()), Transform::new(Vec3::ZERO)));
    let door = game.spawn("Door", 0.0, "Door.claw");
    game.tick(2);
    game.save("Door.claw", &DOOR.replace("opened + dt", "opend + dt"));
    game.wait(|c| c.last_error.is_some());
    let error = game.claw().last_error.clone().unwrap();
    let line = 1 + DOOR
        .lines()
        .position(|l| l.contains("opened + dt"))
        .unwrap();
    let says = "there is no `opend` here; did you mean `opened`?";
    assert_eq!(error, format!("line {line}: {says}"));
    game.tick(2);
    assert_eq!(game.at(door).z, 1.0, "still opening");
}

#[test]
fn a_script_that_fails_stops_alone_and_a_new_version_restarts_it() {
    const COUNTER: &str = "component Counter {\n int left = 3;\n void Update(float dt) {\n  \
         int x = 6 / left;\n  left -= 1;\n  Position.X += 1;\n }\n}\n";
    let mover = "component Mover { void Update(float dt) { Position.X += 1; } }";
    let mut game = Game::new(
        "fails",
        &[("Counter.claw", COUNTER), ("Mover.claw", mover)],
        &[],
    );
    // One archetype, two scripts taking turns in it.
    let a = game.spawn("A", 0.0, "Counter.claw");
    let b = game.spawn("B", 0.0, "Mover.claw");
    let c = game.spawn("C", 0.0, "Counter.claw");
    let d = game.spawn("D", 0.0, "Mover.claw");
    game.tick(5);
    let xs = |g: &Game| [a, b, c, d].map(|e| g.at(e).x);
    assert_eq!(xs(&game), [3.0, 5.0, 3.0, 5.0]);
    let error = game.claw().last_error.clone().unwrap();
    assert_eq!(error, "stopped at line 4: divided by zero");

    game.save_and_wait("Counter.claw", &COUNTER.replace("6 / left", "6 + left"));
    let before = xs(&game);
    game.tick(2);
    assert_eq!(xs(&game), before.map(|x| x + 2.0));
}

/// A library does not list who moved while every row does, and a row that has
/// stopped ends a call. With 600 rows and room for 256 there are several.
#[test]
fn whoever_moved_is_marked_and_nobody_else() {
    const PICKY: &str = "component Picky { void Update(float dt) {
        if (Position.X < 300.0) { Position.Z += 1; }
        if (Position.X == 280.0 || Position.X == 400.0) { Position.Z += 1; Fail(\"no\"); }
    } }";
    let mut game = Game::new("marks", &[("Picky.claw", PICKY)], &[]);
    let all: Vec<_> = (0..600)
        .map(|i| game.spawn("", i as f32, "Picky.claw"))
        .collect();
    game.tick(1);
    assert_eq!(game.marked(&all), (0..300).chain([400]).collect::<Vec<_>>());
    game.tick(1);
    let running: Vec<_> = (0..300).filter(|i| *i != 280).collect();
    assert_eq!(game.marked(&all), running);
}

#[test]
fn a_crowd_moves_exactly_as_each_would_alone() {
    // Enough of it to run eight at a time; every 20th has other turns to do.
    const SWARM: &str = "component Swarm {
        Vec3 speed = Vec3(0, 1, 0.1); int turns = 0; int frames = 0;
        void Start() { turns = 4 + (int)Position.X % 20 / 19; }
        void Update(float dt) {
            frames += 1;
            if (frames % 3 == 0) return;
            for (int i = 0; i < turns; i++) {
                speed -= Position / (Position.Length() + 0.5) * dt;
                Position += speed * dt;
            }
        }
    }";
    let mut game = Game::new("crowd", &[("Swarm.claw", SWARM)], &[]);
    let crowd: Vec<_> = (0..300)
        .map(|i| game.spawn("One", i as f32, "Swarm.claw"))
        .collect();
    // Another archetype for each, so nobody has a neighbour.
    let mut alone = Game::new("alone", &[("Swarm.claw", SWARM)], &[]);
    let mut single = |i: usize| {
        alone.world.clear();
        let e = alone.spawn("One", i as f32, "Swarm.claw");
        alone.tick(6);
        (0..3).map(|k| alone.at(e)[k].to_bits()).collect::<Vec<_>>()
    };
    game.tick(1);
    for frame in 2..=6 {
        game.marked(&crowd);
        game.tick(1);
        let moved = if frame % 3 == 0 { 0 } else { crowd.len() };
        assert_eq!(game.marked(&crowd).len(), moved, "frame {frame}");
    }
    for i in [0, 1, 7, 8, 18, 19, 20, 150, 299] {
        let here: Vec<u32> = (0..3).map(|k| game.at(crowd[i])[k].to_bits()).collect();
        assert_eq!(here, single(i), "number {i}");
    }
}

#[test]
fn scripts_that_take_turns_or_fail_at_the_start_are_marked_right() {
    let scripts = [
        (
            "Mover.claw",
            "component Mover { void Update(float dt) { Position.X += 1; } }",
        ),
        (
            "Still.claw",
            "component Still { void Update(float dt) { } }",
        ),
        (
            "Bad.claw",
            "component Bad { void Start() { Position.X = 5; Fail(\"no\"); } }",
        ),
    ];
    let mut game = Game::new("turns", &scripts, &[]);
    let all = ["Mover", "Bad", "Mover", "Still", "Still", "Mover", "Bad"]
        .map(|s| game.spawn(s, 0.0, &format!("{s}.claw")));
    game.tick(1);
    assert_eq!(game.marked(&all), [0, 1, 2, 5, 6]);
    game.tick(1);
    assert_eq!(game.marked(&all), [0, 2, 5]);

    // Once it is repaired, a script that failed in `Start` begins with it.
    let good = "component Bad { float z; void Start() { Position.X = 7; z = 3; }
        void Update(float dt) { Position.Y += 1; Position.Z = z; } }";
    game.save_and_wait("Bad.claw", good);
    let before = game.at(all[1]).y;
    game.tick(1);
    assert_eq!(game.at(all[1]), Vec3::new(7.0, before + 1.0, 3.0));
}

/// Begin Play, then the node, with these values typed into its pins.
fn graph_calling(type_id: &str, pins: &[(&str, PropValue)]) -> GraphDoc {
    let node = |id, type_id: &str| NodeInst {
        id,
        type_id: type_id.into(),
        type_version: 1,
        position: [0.0; 2],
        properties: Default::default(),
        subgraph: None,
        tint: None,
        title: None,
    };
    let mut call = node(1, type_id);
    for (pin, value) in pins {
        call.properties.insert((*pin).into(), value.clone());
    }
    GraphDoc {
        realm: GraphRealm::Client,
        nodes: vec![node(0, EVENT_BEGIN_PLAY_TYPE_ID), call],
        edges: vec![Edge {
            from_node: 0,
            from_pin: EXEC_OUT_PIN.into(),
            to_node: 1,
            to_pin: EXEC_IN_PIN.into(),
        }],
        ..Default::default()
    }
}

#[test]
fn a_graph_calls_a_script_function() {
    let graph = node_graph_types::parse_graph(LOCK).unwrap();

    let mut game = Game::new("graph", &[("Door.claw", DOOR)], &[("lock.graph", graph)]);
    let registry = game
        .resources
        .get::<std::sync::Arc<NodeRegistry>>()
        .unwrap();
    let listed = registry.get("claw.Door.Lock").expect("in the node menu");
    assert_eq!(
        (listed.name.as_str(), listed.category.as_str()),
        ("Door: Lock", "Scripts")
    );

    game.world
        .spawn((Name("Player".into()), Transform::new(Vec3::ZERO)));
    let open = game.spawn("Open", 0.0, "Door.claw");
    let locked = game.spawn("Locked", 0.0, "Door.claw");
    game.world
        .insert_one(locked, GraphRunner::new("graphs/lock.graph"))
        .unwrap();
    game.tick(4);
    assert_eq!(game.at(open).z, 1.0);
    // It opened for one frame: the call lands after that frame's updates.
    assert_eq!(game.at(locked).z, 0.0);
}

/// The disabled reason of the only graph runner there is.
fn graph_error(game: &Game) -> Option<String> {
    let mut runners = game.world.query::<&GraphRuntime>();
    let (_, runner) = runners.iter().next().expect("a graph that started");
    runner.disabled.clone()
}

#[test]
fn a_saved_graph_does_not_lose_a_value_when_the_script_changes() {
    for (now, fine) in [
        ("bool shut", true),
        ("bool shut, int more", true),
        ("bool locked", false),
        ("int shut", false),
    ] {
        let script = format!("component Door {{ [Node] void Lock({now}) {{ }} }}");
        let graph = node_graph_types::parse_graph(LOCK).unwrap();
        let mut game = Game::new("stale", &[("Door.claw", &script)], &[("l.graph", graph)]);
        let door = game.spawn("Door", 0.0, "Door.claw");
        let runner = GraphRunner::new("graphs/l.graph");
        game.world.insert_one(door, runner).unwrap();
        game.tick(1);
        let error = graph_error(&game);
        assert_eq!(error.is_none(), fine, "{now}: {error:?}");
        if let Some(error) = error {
            assert!(error.contains("`Door: Lock` has changed: its input `shut`"));
        }
    }
}

#[test]
fn of_two_nodes_with_one_name_the_first_is_whole() {
    let one = "component Gate { [Node] void Go(float a) { Position.X = a; } }";
    let two = "component Gate { [Node] void Go(int b, int c) { Position.X = 9; } }";
    let graph = graph_calling("claw.Gate.Go", &[("arg_a", PropValue::Float(2.0))]);
    let scripts = [("A.claw", one), ("B.claw", two)];
    let mut game = Game::new("twice", &scripts, &[("go.graph", graph)]);
    let gate = game.spawn("Gate", 0.0, "A.claw");
    let runner = GraphRunner::new("graphs/go.graph");
    game.world.insert_one(gate, runner).unwrap();
    game.tick(2);
    assert_eq!(graph_error(&game), None);
    assert_eq!(game.at(gate).x, 2.0);
    assert_eq!(game.marked(&[gate]), [0]);
}

/// Begin Play, Spawn Prefab, and at once a call on what it spawned.
#[test]
fn a_graph_calls_a_script_it_spawned_just_now() {
    let script = "component Gate { [Node] void Go(float a) { Position.X = a; } }";
    let mut graph = graph_calling("claw.Gate.Go", &[("arg_a", PropValue::Float(2.0))]);
    let mut spawn = graph.nodes[0].clone();
    (spawn.id, spawn.type_id) = (2, "spawn_prefab".into());
    let path = PropValue::Str("prefabs/gate.prefab".into());
    spawn.properties.insert("path".into(), path);
    graph.nodes.push(spawn);
    let edge = |from_node, from_pin: &str, to_node, to_pin: &str| Edge {
        from_node,
        from_pin: from_pin.into(),
        to_node,
        to_pin: to_pin.into(),
    };
    graph.edges = vec![
        edge(0, EXEC_OUT_PIN, 2, EXEC_IN_PIN),
        edge(2, EXEC_OUT_PIN, 1, EXEC_IN_PIN),
        edge(2, "spawned", 1, "entity"),
    ];
    let mut game = Game::new("spawned", &[("G.claw", script)], &[("go.graph", graph)]);
    std::fs::create_dir_all(game.root.join("prefabs")).unwrap();
    let prefab = r#"(name: "Gate", description: "", template: (name: "Gate", components: [
        (type: "Transform", position: (0.0, 0.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)),
        (type: "ClawScript", script: "scripts/G.claw"),
    ]))"#;
    std::fs::write(game.root.join("prefabs/gate.prefab"), prefab).unwrap();
    rust_engine::engine::assets::asset_source::init_filesystem_if_unset(game.root.clone());
    let runner = GraphRunner::new("graphs/go.graph");
    game.world.spawn((Name("Spawner".into()), runner));
    game.tick(3);
    assert_eq!(graph_error(&game), None);
    let mut gates = game.world.query::<(&ClawScript, &Transform)>();
    let xs: Vec<f32> = gates.iter().map(|(_, (_, t))| t.position.x).collect();
    assert_eq!(xs, [2.0]);
}

#[test]
fn entities_that_come_and_go_reuse_their_fields_room() {
    let count = "component Count { int n; void Update(float dt) { n += 1; Position.X = n; } }";
    let mut game = Game::new("churn", &[("Count.claw", count)], &[]);
    let stays = game.spawn("Stays", 0.0, "Count.claw");
    for _ in 0..20 {
        let e = game.spawn("Goes", 0.0, "Count.claw");
        game.tick(2);
        assert_eq!(game.at(e).x, 2.0, "starts fresh, not with old values");
        assert!(game.world.get::<&ClawInstance>(e).unwrap().slot() < 2);
        game.world.despawn(e).unwrap();
    }
    assert_eq!(game.at(stays).x, 40.0);
    // Switched off: it stops. On again: it starts over.
    let path = "scripts/Count.claw";
    let set = |game: &mut Game, on| {
        let mut script = game.world.get::<&mut ClawScript>(stays).unwrap();
        script.set(path, on);
    };
    set(&mut game, false);
    game.tick(3);
    assert_eq!(game.at(stays).x, 40.0);
    set(&mut game, true);
    game.tick(3);
    assert_eq!(game.at(stays).x, 3.0);
    // The same by putting another component in its place, and by taking it off.
    let put = |game: &mut Game, on| {
        let script = ClawScript::new(path, on);
        game.world.insert_one(stays, script).unwrap();
        game.tick(3);
        game.at(stays).x
    };
    assert_eq!(put(&mut game, false), 3.0);
    assert_eq!(put(&mut game, true), 3.0);
    let kept = game.world.remove_one::<ClawScript>(stays).unwrap();
    game.tick(3);
    assert_eq!(game.at(stays).x, 3.0);
    game.world.insert_one(stays, kept).unwrap();
    game.tick(4);
    assert_eq!(game.at(stays).x, 4.0);
    // Exchanged between two frames, which nothing reports: noticed in a while.
    let off = game
        .world
        .spawn((Transform::default(), ClawScript::new(path, false)));
    game.tick(1);
    let on = game.world.remove_one::<ClawScript>(stays).unwrap();
    let on = game.world.exchange_one::<ClawScript, _>(off, on).unwrap();
    game.world.insert_one(stays, on).unwrap();
    game.tick(64);
    let stopped = game.at(stays).x;
    game.tick(3);
    assert_eq!(game.at(stays).x, stopped);
    assert!(game.at(off).x > 0.0);
}

/// The generated loop steps from one row's fields to the next one's and only
/// looks them up again where the order breaks. Here it breaks often.
#[test]
fn everyone_keeps_their_own_fields_in_any_order() {
    let own = "component Own { float mine; int n; void Start() { mine = Position.X; }
        void Update(float dt) { n += 1; Position.Y = n; Position.Z = mine; } }";
    let mut game = Game::new("own", &[("Own.claw", own)], &[]);
    let mut all: Vec<_> = (0..600)
        .map(|i| (game.spawn("", i as f32, "Own.claw"), i as f32, 0.0))
        .collect();
    let mut name = 600.0;
    for round in 0..4 {
        for (e, _, n) in all.iter_mut().skip(round).step_by(3) {
            game.world.despawn(*e).unwrap();
            *n = -1.0;
        }
        all.retain(|(_, _, n)| *n >= 0.0);
        while all.len() < 600 {
            all.push((game.spawn("", name, "Own.claw"), name, 0.0));
            name += 1.0;
        }
        game.tick(2);
        for (e, mine, n) in &mut all {
            *n += 2.0;
            assert_eq!(game.at(*e), Vec3::new(*mine, *n, *mine), "round {round}");
        }
    }
    // Both happened: rows with neighbouring fields and rows without.
    let mut slots = Vec::new();
    for i in game.world.query::<&ClawInstance>().iter() {
        slots.push(i.1.slot());
    }
    let steps = slots.windows(2).filter(|w| w[1] == w[0] + 1).count();
    assert!((1..500).contains(&steps), "{steps} of 599 in order");
}

#[test]
fn every_kind_of_value_reaches_a_script_function() {
    let script = "component Gate { [Node] void Go(int n, float f, bool b, Vec3 v) {
        if (b) Position = v * n + Vec3(f, 0, 0); } }";
    let pins = [
        ("arg_n", PropValue::Int(-2)),
        ("arg_f", PropValue::Float(0.5)),
        ("arg_b", PropValue::Bool(true)),
        ("arg_v", PropValue::Vec3([1.0, 2.0, 3.0])),
    ];
    let graph = graph_calling("claw.Gate.Go", &pins);
    let mut game = Game::new("values", &[("Gate.claw", script)], &[("go.graph", graph)]);
    let gate = game.spawn("Gate", 0.0, "Gate.claw");
    let runner = GraphRunner::new("graphs/go.graph");
    game.world.insert_one(gate, runner).unwrap();
    game.tick(2);
    assert_eq!(game.at(gate), Vec3::new(-1.5, -4.0, -6.0));
}

/// C#'s order: what stands on the left is read before the right side runs.
#[test]
fn a_change_in_place_reads_the_old_value_first() {
    let script = "component Order { int c = 5;
        int Bump() { c += 10; return 1; }
        float Shove() { Position.X = 100; return 2; }
        void Update(float dt) { c += Bump(); Position.X += Shove(); Position.Y = c; } }";
    let mut game = Game::new("order", &[("Order.claw", script)], &[]);
    let e = game.spawn("E", 1.0, "Order.claw");
    game.tick(1);
    assert_eq!(game.at(e), Vec3::new(3.0, 6.0, 0.0));
}

#[test]
fn a_default_that_fails_is_a_mistake_and_not_a_crash() {
    let good = "component Bad { int n = 1; void Update(float dt) { Position.X += 8 * n * dt; } }";
    let bad = good.replace("n = 1;", "n =\n 1 / Zero();") + "int Zero() { return 0; }";
    let mut game = Game::new("default", &[("A.claw", good), ("B.claw", &bad)], &[]);
    let a = game.spawn("A", 0.0, "A.claw");
    let b = game.spawn("B", 0.0, "B.claw");
    game.tick(1);
    let error = game.claw().last_error.clone().unwrap();
    assert!(error.starts_with("line 2: a field's default"), "{error}");
    game.resources.get_mut::<ClawRuntime>().unwrap().last_error = None;
    game.save("A.claw", &bad);
    game.wait(|c| c.last_error.is_some());
    game.tick(1);
    assert_eq!((game.at(a).x, game.at(b).x), (2.0, 0.0));
}

#[test]
fn copies_of_a_script_build_side_by_side_and_damage_is_repaired() {
    let mover = "component Mover { float x; void Update(float dt) { x += 1; Position.X = x; } }";
    let names = ["a/M.claw", "b/M.claw", "c/M.claw", "d/M.claw"];
    let scripts = names.map(|n| (n, mover));
    let mut game = Game::new("copies", &scripts, &[]);
    let all = names.map(|n| game.spawn(n, 0.0, n));
    game.tick(1);
    assert_eq!(all.map(|e| game.at(e).x), [1.0; 4]);
    assert_eq!(game.claw().last_error, None);

    // One library for the four, and nothing else left behind.
    let cache = game.root.join("cache");
    let mut left: Vec<PathBuf> = std::fs::read_dir(&cache)
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect();
    assert_eq!(left.len(), 1, "{left:?}");
    // Not this file, which is in use: a library another run left damaged.
    let library = left.remove(0);
    let elsewhere = game.root.join("cache2");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(elsewhere.join(library.file_name().unwrap()), "junk").unwrap();
    let mut runtime = ClawRuntime::new(&game.root, &elsewhere);
    std::mem::swap(
        game.resources.get_mut::<ClawRuntime>().unwrap(),
        &mut runtime,
    );
    // The new runtime does not know the slots that the old one gave out. All
    // begin again, on the frame after the one that noticed.
    game.tick(1);
    assert_eq!(all.map(|e| game.at(e).x), [1.0; 4]);
    game.tick(2);
    assert_eq!(all.map(|e| game.at(e).x), [2.0; 4]);
    assert_eq!(game.claw().last_error, None);
    assert_eq!(game.claw().loads, 4);

    // The old runtime back in its place: everyone runs on, wherever they are.
    std::mem::swap(
        game.resources.get_mut::<ClawRuntime>().unwrap(),
        &mut runtime,
    );
    game.tick(4);
    let before = all.map(|e| game.at(e).x);
    game.tick(1);
    assert_eq!(all.map(|e| game.at(e).x), before.map(|x| x + 1.0));
}

#[test]
fn an_entity_whose_script_cannot_run_says_so_once() {
    let functions = "int Two() { return 2; }";
    let mut game = Game::new("missing", &[("Functions.claw", functions)], &[]);
    for (script, says) in [
        ("Dor.claw", "there is no such script"),
        ("Functions.claw", "there is no `component`"),
    ] {
        game.spawn("E", 0.0, script);
        game.tick(1);
        let error = game.claw().last_error.clone().unwrap_or_default();
        assert!(error.contains(says), "{script}: {error}");
        game.resources.get_mut::<ClawRuntime>().unwrap().last_error = None;
        game.tick(3);
        assert_eq!(game.claw().last_error, None);
    }
}
