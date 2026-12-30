//! Net session wiring (M5): owns the `NetClient`, pumps it once per frame on
//! the main thread and routes drained `NetEvent`s into cache-diff
//! replication. Enabled with `--connect`.

use crate::interp::NetClock;
use crate::net_anim_bridge::AnimBridge;
#[cfg(not(feature = "editor"))]
use crate::net_config;
use crate::replication::Replication;
use game_client_net::prediction::Prediction;
use game_client_net::{local_time_us, SpacetimeNetClient};
use game_shared::collision::cooked::CookedWorld;
use game_shared::collision::ChunkStore;
use game_shared::motion::MotionConfig;
use game_shared::net::protocol::{ClientInput, ModuleAddr};
use game_shared::net::schema::WORLD_COLLISION;
#[cfg(feature = "asset-disk")]
use game_shared::net::schema::WORLD_SCENE;
use game_shared::net::traits::{ConnectionState, DisconnectReason, NetClient, NetEvent};
use glam::Vec3;
use rust_engine::engine::ecs::components::{MeshRenderer, Name, Transform};
use rust_engine::engine::ecs::game_world::GameWorld;
use rust_engine::engine::input::action::KeyCode;
use rust_engine::engine::input::InputManager;
use rust_engine::engine::rendering::rendering_3d::mesh::PRIMITIVE_SPHERE;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

pub struct NetSession {
    client: SpacetimeNetClient,
    events: Vec<NetEvent>,
    replication: Replication,
    clock: NetClock,
    prediction: Prediction,
    /// Derives animation parameters from gameplay state (ADR 0002): local
    /// player from prediction, proxies from replicated motion/combat.
    anim: AnimBridge,
    /// Reused buffer for the input samples one frame's prediction produced.
    outgoing: Vec<ClientInput>,
    last_update: Option<Instant>,
    /// Last acked (epoch, seq) from the own row, for the status line.
    last_ack: Option<(u32, u32)>,
    /// Facing carried across idle frames (yaw only changes while moving).
    yaw: f32,
    /// Space state last frame, for the jump edge trigger.
    space_was_down: bool,
    /// Rendered projectile spheres by server entity id (M7 D4).
    projectiles: HashMap<u64, hecs::Entity>,
    /// Client-side target selection (M7 D6): sent per cast, never stored
    /// server-side. Cleared when the proxy leaves scope or dies.
    target: Option<u64>,
    /// Scene the server announced (M9.6, `Config.world_scene`); `Some` once
    /// the handshake gates pass. Consumers poll `world_scene()`.
    world_scene: Option<String>,
    /// Monotonic server-time estimate for HUD timers: the EWMA clock offset
    /// can step backwards, which would make cooldown sweeps jitter.
    #[cfg(all(not(feature = "editor"), feature = "hud"))]
    hud_server_now: u64,
}

/// Everything the standalone HUD draws in one frame (M7 D7).
#[cfg(all(not(feature = "editor"), feature = "hud"))]
pub struct HudState {
    pub status: String,
    pub server_now_us: u64,
    pub own: Option<game_client_net::OwnCombat>,
    pub target: Option<HudTarget>,
}

#[cfg(all(not(feature = "editor"), feature = "hud"))]
pub struct HudTarget {
    pub label: String,
    pub hp: f32,
    pub hp_max: f32,
    pub alive: bool,
    pub cast: Option<game_client_net::ActiveCastView>,
}

impl NetSession {
    /// Editor play-mode entry (M9.6): connect to an explicit host/module.
    #[cfg(feature = "editor")]
    pub fn connect_to(host: String, module: String) -> Result<Self, String> {
        Self::connect(ModuleAddr { host, module }, &[])
    }

    /// Standalone startup; editor builds never connect by themselves. `None` too, and
    /// said so, if this game cannot join any server.
    #[cfg(not(feature = "editor"))]
    pub fn from_args_or_config(args: &[String]) -> Option<Self> {
        Self::connect(net_config::startup_addr(args)?, args)
            .inspect_err(|e| eprintln!("net: {e}"))
            .ok()
    }

    fn connect(addr: ModuleAddr, args: &[String]) -> Result<Self, String> {
        let (host, module) = (&addr.host, &addr.module);
        let (collision, hash) = read_collision()
            .map_err(|e| format!("not joining {host} / {module} without its collision: {e}"))?;
        println!("net: connecting to {host} / {module}");
        let mut client = SpacetimeNetClient::new();
        // `--net-id <name>`: distinct identity per name for local multi-
        // instance testing (default: one per module and server).
        if let Some(i) = args.iter().position(|a| a == "--net-id") {
            if let Some(id) = args.get(i + 1).filter(|a| !a.starts_with("--")) {
                println!("net: using identity slot '{id}'");
                client.set_net_id(id.clone());
            }
        }
        // M9 D4: advisory build stamp (short git hash from build.rs).
        client.set_expected_build_id(env!("GIT_HASH").to_string());
        // M6 D1: refuse servers whose collision content differs from ours.
        client.set_expected_collision_hash(hash);
        client.connect(&addr);
        Ok(Self {
            client,
            events: Vec::new(),
            replication: Replication::default(),
            clock: NetClock::default(),
            prediction: Prediction::new(Arc::new(collision)),
            anim: AnimBridge::default(),
            outgoing: Vec::new(),
            last_update: None,
            last_ack: None,
            yaw: 0.0,
            space_was_down: false,
            projectiles: HashMap::new(),
            target: None,
            world_scene: None,
            #[cfg(all(not(feature = "editor"), feature = "hud"))]
            hud_server_now: 0,
        })
    }

    /// Pump once per frame on the main thread: drain events (acks reconcile
    /// prediction), run fixed-step prediction from raw WASD+Space (M6 D4),
    /// forward its input samples, and evaluate proxy interpolation at
    /// delayed server time. Events drain BEFORE inputs are sent, so an epoch
    /// change can never race a stale-seq sample into the new epoch.
    ///
    /// Returns why the connection ended, in the frame in which it did.
    pub fn update(&mut self, game_world: &mut GameWorld) -> Option<String> {
        let mut ended = None;
        let now = Instant::now();
        let dt = self
            .last_update
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        self.last_update = Some(now);

        let (move_dir, sprint, space_down) = game_world
            .resource::<InputManager>()
            .map_or(([0.0; 2], false, false), read_move_keys);
        let (tab_pressed, cast_slot) = game_world
            .resource::<InputManager>()
            .map_or((false, None), read_combat_keys);
        let jump_pressed = space_down && !self.space_was_down;
        self.space_was_down = space_down;
        if move_dir != [0.0; 2] {
            self.yaw = move_dir[1].atan2(move_dir[0]);
        }

        let world = game_world.hecs_mut();
        self.client.poll(&mut self.events);
        for ev in self.events.drain(..) {
            match ev {
                NetEvent::Connected => println!(
                    "net: in world as {}",
                    self.client.identity_hex().unwrap_or_default()
                ),
                NetEvent::Disconnected(reason) => {
                    let mut why = reason.to_string();
                    // Not for a player, who has neither the servers nor the tools.
                    if cfg!(feature = "asset-disk")
                        && matches!(reason, DisconnectReason::CollisionMismatch { .. })
                    {
                        why +=
                            ". `cargo xtask cook` and then `cargo xtask host` give a local server \
                                this one, `cargo xtask fill-collision` one elsewhere";
                    }
                    println!("net: disconnected: {why}");
                    ended = Some(why);
                }
                NetEvent::TombstoneSeen {
                    entity_id,
                    generation,
                } => self.replication.record_tombstone(entity_id, generation),
                NetEvent::Snapshot(snapshot) => self.replication.apply_snapshot(world, &snapshot),
                NetEvent::StateUpdate(state) => self.replication.push_sample(&state),
                NetEvent::OwnStateAck {
                    epoch,
                    seq,
                    pos,
                    vel,
                    yaw,
                    grounded,
                    alive,
                } => {
                    self.prediction
                        .on_ack(epoch, seq, pos, vel, yaw, grounded, alive);
                    self.last_ack = Some((epoch, seq));
                }
                NetEvent::ClockSample(s) => self.clock.add_sample(s.offset_us, s.rtt_us),
                NetEvent::BuildMismatch { server, client } => println!(
                    "net: WARNING: build mismatch (server {server}, client {client}) — \
                     same protocol, different builds; consider republishing/updating"
                ),
                NetEvent::WorldScene(scene) => {
                    println!("net: server world scene '{scene}'");
                    self.world_scene = Some(scene);
                }
            }
        }

        if self.client.connection_state() == ConnectionState::InWorld {
            self.handle_combat_keys(tab_pressed, cast_slot);
            self.prediction.update(
                dt,
                move_dir,
                self.yaw,
                sprint,
                jump_pressed,
                &mut self.outgoing,
            );
            for input in self.outgoing.drain(..) {
                self.client.send_input(&input);
            }
            if let Some((pos, yaw)) = self.prediction.visual_pose() {
                self.client.set_interest_hint([pos[0], pos[1]]);
                self.replication.set_local_pose(world, pos, yaw);
            }
        }

        let server_now = self.clock.server_time_us(local_time_us());
        self.replication.interpolate(world, server_now);
        // After interpolation, so remote derivation measures this frame's
        // rendered motion; the machines tick in the schedule's PreUpdate.
        self.anim
            .update(world, dt, &self.prediction, &self.replication);
        self.update_projectiles(world, server_now);
        ended
    }

    /// M7 D6: Tab cycles alive proxies nearest-first; keys 1–4 cast the
    /// roster slots. Targeting is pure client selection state — the server
    /// re-checks legality against the id sent with each cast.
    fn handle_combat_keys(&mut self, tab_pressed: bool, cast_slot: Option<usize>) {
        let candidates = self.replication.targetables();
        if self
            .target
            .is_some_and(|t| !candidates.iter().any(|(id, _)| *id == t))
        {
            self.target = None;
        }
        if tab_pressed && !candidates.is_empty() {
            let own = self.prediction.visual_pose().map_or([0.0; 3], |(p, _)| p);
            let d2 = |p: [f32; 3]| {
                (p[0] - own[0]).powi(2) + (p[1] - own[1]).powi(2) + (p[2] - own[2]).powi(2)
            };
            let mut sorted = candidates;
            sorted.sort_by(|a, b| d2(a.1).total_cmp(&d2(b.1)));
            let next = match self
                .target
                .and_then(|t| sorted.iter().position(|(id, _)| *id == t))
            {
                Some(i) => sorted[(i + 1) % sorted.len()].0,
                None => sorted[0].0,
            };
            self.target = Some(next);
            println!("net: target {next}");
        }
        if let Some(slot) = cast_slot {
            let def = &game_shared::combat::ABILITIES[slot];
            let target = if def.kind.hostile_targeted() {
                self.target.unwrap_or(0)
            } else {
                0
            };
            self.client.cast_ability(def.id.0, target);
        }
    }

    /// M7 D4: small spheres extrapolated ballistically from the last server
    /// step — `pos + vel·dt − ½·g·dt²·ẑ` at estimated server time, dt capped
    /// so a stale row can't fly off before its delete arrives.
    fn update_projectiles(&mut self, world: &mut hecs::World, server_now: Option<u64>) {
        const MAX_EXTRAPOLATE_SECS: f32 = 0.25;
        let gravity = MotionConfig::default().gravity;
        let views = self.client.projectiles();
        for v in &views {
            // Unsynced clock: dt 0 renders at the last server step.
            let dt = (server_now.unwrap_or(0).saturating_sub(v.server_time_us) as f32
                / 1_000_000.0)
                .min(MAX_EXTRAPOLATE_SECS);
            let pos = Vec3::new(
                v.pos[0] + v.vel[0] * dt,
                v.pos[1] + v.vel[1] * dt,
                v.pos[2] + v.vel[2] * dt - 0.5 * gravity * dt * dt,
            );
            match self.projectiles.get(&v.entity_id) {
                Some(&e) => {
                    if let Ok(mut t) = world.get::<&mut Transform>(e) {
                        t.position = pos;
                    }
                    rust_engine::engine::ecs::hierarchy::mark_transform_dirty(world, e);
                }
                None => {
                    let e = world.spawn((
                        Transform::new(pos).with_scale(Vec3::new(0.25, 0.25, 0.25)),
                        MeshRenderer {
                            mesh_path: PRIMITIVE_SPHERE.to_string(),
                            ..Default::default()
                        },
                        Name::new(format!("Net Projectile {}", v.entity_id)),
                    ));
                    self.projectiles.insert(v.entity_id, e);
                }
            }
        }
        self.projectiles.retain(|id, e| {
            let live = views.iter().any(|v| v.entity_id == *id);
            if !live {
                let _ = world.despawn(*e);
            }
            live
        });
    }

    /// Predicted local-player position (Z-up), once in world.
    #[cfg(not(feature = "editor"))]
    pub fn local_pos(&self) -> Option<glam::Vec3> {
        self.prediction
            .visual_pose()
            .map(|(p, _)| glam::Vec3::from(p))
    }

    /// Per-frame HUD snapshot (M7 D7). `&mut` only for the monotonic clamp.
    #[cfg(all(not(feature = "editor"), feature = "hud"))]
    pub fn hud_state(&mut self) -> HudState {
        use game_shared::net::protocol::EntityKind;
        let estimate = self.clock.server_time_us(local_time_us()).unwrap_or(0);
        self.hud_server_now = self.hud_server_now.max(estimate);
        let target = self.target.and_then(|id| {
            let (kind, combat) = self.replication.target_info(id)?;
            let label = match kind {
                EntityKind::Player => format!("Player {id}"),
                EntityKind::Npc => format!("Dummy #{id}"),
            };
            let (hp, hp_max, alive) =
                combat.map_or((0.0, 1.0, true), |c| (c.hp, c.hp_max, c.alive));
            Some(HudTarget {
                label,
                hp,
                hp_max,
                alive,
                cast: self.client.active_cast_of(id),
            })
        });
        HudState {
            status: self.status_line(),
            server_now_us: self.hud_server_now,
            own: self.client.own_combat(),
            target,
        }
    }

    /// Scene the server announced (M9.6); `Some` once the handshake gates pass.
    pub fn world_scene(&self) -> Option<&str> {
        self.world_scene.as_deref()
    }

    /// True once the connection is dead (handshake timeout, refusal, loss).
    /// Standalone only: drives the deferred-world offline fallback.
    #[cfg(not(feature = "editor"))]
    pub fn is_disconnected(&self) -> bool {
        matches!(
            self.client.connection_state(),
            ConnectionState::Disconnected | ConnectionState::Offline
        )
    }

    pub fn disconnect(&mut self) {
        self.client.disconnect();
    }

    pub fn status_line(&self) -> String {
        let state = self.client.connection_state();
        if state == ConnectionState::InWorld {
            let id = self.client.identity_hex().unwrap_or_default();
            let mut line = format!("Net: InWorld ({})", id.get(..8).unwrap_or(&id));
            if let Some((epoch, seq)) = self.last_ack {
                line += &format!(" ack e{epoch}#{seq}");
            }
            if self.clock.synced() {
                line += &format!(" rtt {}ms", self.clock.rtt_us() / 1000);
            }
            line
        } else {
            format!("Net: {state:?}")
        }
    }
}

/// Tab (target cycle) + 1–4 (ability slots), edge-triggered.
fn read_combat_keys(im: &InputManager) -> (bool, Option<usize>) {
    let slot = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
    ]
    .iter()
    .position(|&k| im.is_key_just_pressed(k));
    (im.is_key_just_pressed(KeyCode::Tab), slot)
}

/// Raw WASD + Shift (sprint) + Space (jump) on the XY ground plane (Z-up:
/// X forward, Y right). Deliberately bypasses Enhanced Input for now.
fn read_move_keys(im: &InputManager) -> ([f32; 2], bool, bool) {
    let axis = |neg, pos| (im.is_key_pressed(pos) as i8 - im.is_key_pressed(neg) as i8) as f32;
    (
        [
            axis(KeyCode::KeyS, KeyCode::KeyW),
            axis(KeyCode::KeyA, KeyCode::KeyD),
        ],
        im.is_key_pressed(KeyCode::ShiftLeft),
        im.is_key_pressed(KeyCode::Space),
    )
}

/// The cooked collision of the server's world, which prediction simulates against, and
/// its hash. Without it there is nothing to compare with the server's.
///
/// Of the project's folder it is that of the scene as it is now, not what the content
/// folder has for servers: that is where this game will walk.
fn read_collision() -> Result<(ChunkStore, u64), String> {
    use rust_engine::assets::asset_source::read_bytes;
    #[cfg(feature = "asset-disk")]
    if rust_engine::assets::asset_source::content_root_path().is_some() {
        let files = rust_engine::assets::asset_source::AssetFiles::game();
        let cooked = cook::collision::cook(&files, WORLD_SCENE, &|_| {})?;
        if !cooked.missing.is_empty() {
            return Err(format!("it has holes: {}", cooked.missing.join(", ")));
        }
        // Not with `use_it`: an open editor goes on with the one that it streams from.
        let world = CookedWorld::read_with(WORLD_COLLISION, |name| {
            let file = cooked.files().get(name).cloned();
            file.ok_or_else(|| "it was not cooked".into())
        })?;
        return Ok((world.store()?, world.hash));
    }
    let world = CookedWorld::read_with(WORLD_COLLISION, |name| {
        read_bytes(&format!("{WORLD_COLLISION}/{name}")).map_err(|e| e.to_string())
    })?;
    Ok((world.store()?, world.hash))
}
