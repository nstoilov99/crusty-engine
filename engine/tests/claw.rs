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
use rust_engine::engine::scripting::{ClawScript, GraphRunner};

const DOOR: &str = include_str!("../../content/scripts/Door.claw");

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
            std::fs::write(root.join("scripts").join(name), source).unwrap();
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
        let script = ClawScript::new(&format!("scripts/{script}"));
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

#[test]
fn a_graph_calls_a_script_function() {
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
    let mut graph = GraphDoc {
        realm: GraphRealm::Client,
        ..Default::default()
    };
    let mut lock = node(1, "claw.Door.Lock");
    lock.properties
        .insert("arg_shut".into(), PropValue::Bool(true));
    graph.nodes = vec![node(0, EVENT_BEGIN_PLAY_TYPE_ID), lock];
    graph.edges = vec![Edge {
        from_node: 0,
        from_pin: EXEC_OUT_PIN.into(),
        to_node: 1,
        to_pin: EXEC_IN_PIN.into(),
    }];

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

#[test]
fn entities_that_come_and_go_reuse_their_fields_room() {
    let count = "component Count { int n; void Update(float dt) { n += 1; Position.X = n; } }";
    let mut game = Game::new("churn", &[("Count.claw", count)], &[]);
    let stays = game.spawn("Stays", 0.0, "Count.claw");
    for _ in 0..20 {
        let e = game.spawn("Goes", 0.0, "Count.claw");
        game.tick(2);
        assert_eq!(game.at(e).x, 2.0, "starts fresh, not with old values");
        assert!(game.world.get::<&ClawInstance>(e).unwrap().0.slot < 2);
        game.world.despawn(e).unwrap();
    }
    assert_eq!(game.at(stays).x, 40.0);
    // Switched off: it stops. On again: it starts over.
    game.world.get::<&mut ClawScript>(stays).unwrap().enabled = false;
    game.tick(3);
    assert_eq!(game.at(stays).x, 40.0);
    game.world.get::<&mut ClawScript>(stays).unwrap().enabled = true;
    game.tick(3);
    assert_eq!(game.at(stays).x, 3.0);
}
