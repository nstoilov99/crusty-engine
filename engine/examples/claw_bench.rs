//! Claw against hand-written Rust, and the time from saving a script to
//! running it (M21.1).
//!
//! `cargo run --release -p rust_engine --features claw --example claw_bench`
//!
//! Each case is one behaviour written twice: as a script, and as an engine
//! system over a Rust component. Both see the same world size, both report who
//! moved. They take turns, and the fastest turn of each counts, which is the
//! one least disturbed by whatever else the machine is doing.
//!
//! For Claw that is the whole system with its look for new and changed scripts,
//! of which there are none while the clock runs.
//! Applying the marks costs both the same and is left out. A script's rows are
//! marked in one go, which is most of what Claw is ahead by where it is; to
//! collect the entities first and do that in Rust was slower than one by one.

use std::hint::black_box;
use std::path::Path;
use std::time::{Duration, Instant};

use glam::Vec3;
use rust_engine::engine::ecs::commands::CommandBuffer;
use rust_engine::engine::ecs::components::{Name, Transform};
use rust_engine::engine::ecs::resources::{Resources, Time};
use rust_engine::engine::ecs::schedule::{run_system, System};
use rust_engine::engine::scripting::claw::{ClawRuntime, ClawScriptSystem};
use rust_engine::engine::scripting::ClawScript;

const COUNT: usize = 20_000;
const TURNS: usize = 400;
/// hecs hands out entities faster in batches than one by one, so the Rust
/// versions use them. The size hardly matters.
const BATCH: u32 = 4096;

const DRIFT: &str = "component Drift {
    float speed = 1.5; float age;
    void Update(float dt) {
        age += dt;
        if (age > 4.0) { age = 0.0; speed = -speed; }
        Position.X += speed * dt;
    }
}";
struct Drift {
    speed: f32,
    age: f32,
}
fn drift(world: &hecs::World, dt: f32, commands: &mut CommandBuffer) {
    for batch in world
        .query::<(&mut Drift, &mut Transform)>()
        .iter_batched(BATCH)
    {
        for (e, (d, t)) in batch {
            d.age += dt;
            if d.age > 4.0 {
                d.age = 0.0;
                d.speed = -d.speed;
            }
            t.position.x += d.speed * dt;
            commands.mark_transform_dirty(e);
        }
    }
}

const ORBIT: &str = "component Orbit {
    Vec3 velocity = Vec3(0.0, 1.0, 0.1); int steps = 32;
    void Update(float dt) {
        Vec3 at = Position;
        float h = dt / steps;
        for (int i = 0; i < steps; i++) {
            float d = at.Length() + 0.5;
            velocity += at * (-4.0 / (d * d * d)) * h;
            at += velocity * h;
        }
        Position = at;
    }
}";
struct Orbit {
    velocity: Vec3,
    steps: i32,
}
fn orbit(world: &hecs::World, dt: f32, commands: &mut CommandBuffer) {
    for batch in world
        .query::<(&mut Orbit, &mut Transform)>()
        .iter_batched(BATCH)
    {
        for (e, (o, t)) in batch {
            let mut at = t.position;
            let h = dt / o.steps as f32;
            for _ in 0..o.steps {
                let d = at.length() + 0.5;
                o.velocity += at * (-4.0 / (d * d * d)) * h;
                at += o.velocity * h;
            }
            t.position = at;
            commands.mark_transform_dirty(e);
        }
    }
}

/// Looks at another entity from every door. The Rust version does it the way
/// one would: the player's position is read once, ahead of the loop.
const DOOR: &str = include_str!("../../content/scripts/Door.claw");
struct Door {
    speed: f32,
    open_at: f32,
    player: Option<hecs::Entity>,
    locked: bool,
    opened: f32,
    home: Vec3,
}
/// On its own: 2.4 ns per door on the build server, 2.6 with it in `door`.
#[inline(never)]
fn players(world: &hecs::World) -> Vec<(hecs::Entity, Vec3)> {
    let mut others = world.query::<&Transform>().without::<&Door>();
    others.iter().map(|(e, t)| (e, t.position)).collect()
}
fn door(world: &hecs::World, dt: f32, commands: &mut CommandBuffer) {
    let mut seen: Option<(hecs::Entity, Option<Vec3>)> = None;
    let players = players(world);
    for batch in world
        .query::<(&mut Door, &mut Transform)>()
        .iter_batched(BATCH)
    {
        for (e, (d, t)) in batch {
            let player = d.player.and_then(|p| match seen {
                Some((e, at)) if e == p => at,
                _ => {
                    let at = players.iter().find(|(e, _)| *e == p).map(|(_, at)| *at);
                    seen = Some((p, at));
                    at
                }
            });
            let near = player.is_some_and(|p| (p - d.home).length() < d.open_at);
            if !d.locked && near {
                d.opened = (d.opened + dt).min(2.5 / d.speed);
            } else {
                d.opened = (d.opened - dt).max(0.0);
            }
            t.position.z = d.home.z + (d.opened * d.speed).clamp(0.0, 2.5);
            commands.mark_transform_dirty(e);
        }
    }
}

type Native = fn(&hecs::World, f32, &mut CommandBuffer);

fn world(mut add: impl FnMut(&mut hecs::World, Transform, hecs::Entity)) -> hecs::World {
    let mut world = hecs::World::new();
    let player = world.spawn((Name("Player".into()), Transform::new(Vec3::ZERO)));
    for i in 0..COUNT {
        let at = Vec3::new((i % 200) as f32 * 0.1, (i / 200) as f32 * 0.1, 0.0);
        add(&mut world, Transform::new(at), player);
    }
    world
}

fn sum(world: &hecs::World) -> f64 {
    let mut all: Vec<f32> = world
        .query::<&Transform>()
        .iter()
        .map(|(_, t)| t.position.x + t.position.y + t.position.z)
        .collect();
    all.sort_unstable_by(f32::total_cmp);
    all.iter().map(|v| f64::from(*v)).sum()
}

fn main() {
    let root = std::env::temp_dir().join(format!("claw-bench-{}", std::process::id()));
    std::fs::create_dir_all(root.join("scripts")).expect("a temporary folder");
    for (name, source) in [("Drift", DRIFT), ("Orbit", ORBIT), ("Door", DOOR)] {
        std::fs::write(root.join(format!("scripts/{name}.claw")), source).expect("write");
    }
    speed(&root);
    reload(&root);
    let _ = std::fs::remove_dir_all(&root);
}

fn speed(root: &Path) {
    let dt = 1.0 / 60.0;
    println!("{COUNT} entities, best of {TURNS} turns, ns per entity and frame");
    println!("{:<8}{:>10}{:>10}{:>10}", "", "Rust", "Claw", "");
    let cases: [(&str, Native, hecs::World); 3] = [
        (
            "Drift",
            drift,
            world(|w, t, _| {
                w.spawn((
                    t,
                    Drift {
                        speed: 1.5,
                        age: 0.0,
                    },
                ));
            }),
        ),
        (
            "Orbit",
            orbit,
            world(|w, t, _| {
                let velocity = Vec3::new(0.0, 1.0, 0.1);
                w.spawn((
                    t,
                    Orbit {
                        velocity,
                        steps: 32,
                    },
                ));
            }),
        ),
        (
            "Door",
            door,
            world(|w, t, player| {
                let player = Some(player);
                let (speed, open_at) = (2.0, 3.0);
                w.spawn((
                    t,
                    Door {
                        speed,
                        open_at,
                        player,
                        locked: false,
                        opened: 0.0,
                        home: t.position,
                    },
                ));
            }),
        ),
    ];
    for (name, native, rust_world) in cases {
        let mut script_world = world(|w, t, _| {
            w.spawn((t, ClawScript::new(&format!("scripts/{name}.claw"), true)));
        });
        let mut resources = Resources::new();
        let mut time = Time::new();
        time.delta = dt;
        resources.insert(time);
        resources.insert(ClawRuntime::new(root, &root.join("cache")));
        let mut system = ClawScriptSystem::default();
        // Two rounds of commands: the first gives everyone an instance.
        run_system(
            &mut system,
            &mut script_world,
            &mut resources,
            &mut CommandBuffer::new(),
        );
        native(&rust_world, dt, &mut CommandBuffer::new());

        let (mut best_rust, mut best_claw) = (Duration::MAX, Duration::MAX);
        // One buffer for all turns, as the schedule has for all frames.
        let mut commands = CommandBuffer::new();
        for _ in 0..TURNS {
            commands.clear();
            let start = Instant::now();
            native(black_box(&rust_world), dt, &mut commands);
            best_rust = best_rust.min(start.elapsed());
            assert_eq!(commands.len(), COUNT);
            black_box(&commands);

            commands.clear();
            let start = Instant::now();
            system.prepare(black_box(&script_world), &mut resources, &mut commands);
            system.run(black_box(&script_world), &mut resources, &mut commands);
            best_claw = best_claw.min(start.elapsed());
            assert_eq!(commands.len(), COUNT);
            black_box(&commands);
        }
        let per = |d: Duration| d.as_nanos() as f64 / COUNT as f64;
        let (r, c) = (per(best_rust), per(best_claw));
        println!(
            "{name:<8}{r:>10.2}{c:>10.2}{:>+9.1}%",
            (c / r - 1.0) * 100.0
        );
        let (a, b) = (sum(&rust_world), sum(&script_world));
        assert!(
            (a - b).abs() < 1e-3 * a.abs().max(1.0),
            "{name}: {a} against {b}"
        );
    }
}

/// From saving a script to a door standing where the new version puts it: at
/// the new speed, times the 0.125 s it has been open, which it must remember.
fn reload(root: &Path) {
    let mut time = Time::new();
    time.delta = 0.125;
    let mut resources = Resources::new();
    resources.insert(time);
    resources.insert(ClawRuntime::new(root, &root.join("cache")));
    let mut system = ClawScriptSystem::default();
    let mut world = hecs::World::new();
    world.spawn((Name("Player".into()), Transform::new(Vec3::ZERO)));
    let script = ClawScript::new("scripts/Door.claw", true);
    let door = world.spawn((Transform::new(Vec3::ZERO), script));
    let mut height = |resources: &mut Resources| {
        run_system(
            &mut system,
            &mut world,
            resources,
            &mut CommandBuffer::new(),
        );
        world.get::<&Transform>(door).map_or(0.0, |t| t.position.z)
    };
    let wait = Duration::from_secs(30);
    let start = Instant::now();
    while height(&mut resources) != 0.25 {
        assert!(start.elapsed() < wait, "the door did not start to open");
    }
    // From here on no game time passes, so only a reload can move the door.
    if let Some(time) = resources.get_mut::<Time>() {
        time.delta = 0.0;
    }
    let mut times = Vec::new();
    for i in 1..15 {
        let speed = i as f32 + 2.25;
        let source = DOOR.replace("Speed = 2.0", &format!("Speed = {speed}"));
        let start = Instant::now();
        std::fs::write(root.join("scripts/Door.claw"), source).expect("write");
        while (height(&mut resources) - 0.125 * speed).abs() > 1e-5 {
            assert!(start.elapsed() < wait, "the change did not arrive");
            std::thread::sleep(Duration::from_millis(1));
        }
        times.push(start.elapsed().as_millis());
        std::thread::sleep(Duration::from_millis(60));
    }
    times.sort_unstable();
    println!(
        "\nDoor.claw from saved to a moved door: {} ms typical, {} ms at worst of {}",
        times[times.len() / 2],
        times[times.len() - 1],
        times.len()
    );
}
