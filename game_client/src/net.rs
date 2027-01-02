//! Net session wiring (M5): owns the `NetClient`, pumps it once per frame on
//! the main thread and routes drained `NetEvent`s into cache-diff
//! replication. Enabled with `--connect`.

use crate::net_anim_bridge::AnimBridge;
#[cfg(not(feature = "editor"))]
use crate::net_config;
use crate::replication::Replication;
use crate::systems::player_input::clamp_move;
use game_client_net::prediction::Prediction;
use game_client_net::{local_time_us, SpacetimeNetClient};
use game_shared::collision::cooked::CookedWorld;
use game_shared::collision::ChunkStore;
use game_shared::combat::SLOTS;
use game_shared::motion::MotionConfig;
use game_shared::net::protocol::{ActorRef, ClientInput, ModuleAddr, Target};
use game_shared::net::schema::WORLD_COLLISION;
#[cfg(feature = "asset-disk")]
use game_shared::net::schema::WORLD_SCENE;
use game_shared::net::traits::{
    ConnectionState, DisconnectReason, NeighbourEvent, NetClient, NetEvent,
};
use glam::Vec3;
use rust_engine::engine::ecs::components::{MeshRenderer, Name, Transform};
use rust_engine::engine::ecs::game_world::GameWorld;
use rust_engine::engine::input::subsystem::InputSubsystem;
use rust_engine::engine::rendering::rendering_3d::mesh::PRIMITIVE_SPHERE;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
#[cfg(all(not(feature = "editor"), feature = "hud"))]
use {game_client_net::Closed, std::time::Duration};

pub struct NetSession {
    client: SpacetimeNetClient,
    events: Vec<NetEvent>,
    replication: Replication,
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
    /// Rendered projectile spheres by the attack (M7 D4).
    projectiles: HashMap<u64, hecs::Entity>,
    /// Client-side target selection (M7 D6): sent per cast, never stored
    /// server-side. Cleared when the proxy leaves scope or dies.
    target: Option<ActorRef>,
    /// Scene the server announced (M9.6, `Config.world_scene`); `Some` once
    /// the handshake gates pass. Consumers poll `world_scene()`.
    world_scene: Option<String>,
    /// The time in each zone for the HUD, which hardly ever goes back ([`forward`]).
    #[cfg(all(not(feature = "editor"), feature = "hud"))]
    hud_now: HashMap<u32, u64>,
    /// Why the session ended, and when, for the HUD.
    #[cfg(all(not(feature = "editor"), feature = "hud"))]
    ended: Option<(DisconnectReason, Instant)>,
}

/// Everything the standalone HUD draws in one frame (M7 D7).
#[cfg(all(not(feature = "editor"), feature = "hud"))]
pub struct HudState {
    pub status: String,
    /// What the player has to know of the world now: see [`border_notice`] and [`end_notice`].
    pub notice: Option<String>,
    pub server_now_us: u64,
    pub own: Option<game_client_net::OwnCombat>,
    /// Those of the server.
    pub abilities: Option<Arc<game_shared::combat::Abilities>>,
    pub target: Option<HudTarget>,
}

#[cfg(all(not(feature = "editor"), feature = "hud"))]
pub struct HudTarget {
    pub label: String,
    pub hp: f32,
    pub hp_max: f32,
    pub alive: bool,
    /// `None` also before the clock of the target's zone is known.
    pub cast: Option<game_client_net::ActiveCastView>,
    /// The time in the target's zone.
    pub now_us: u64,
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
        // `--world <name>`: the database is a zone of that world, and gets its login.
        let given = |flag| {
            let value = crate::bench::arg_value(args, flag);
            value.filter(|value| !value.is_empty() && !value.starts_with("--"))
        };
        let world = given("--world");
        if let Some(world) = &world {
            println!("net: a zone of the world '{world}'");
            client.set_world(world.clone());
        }
        // `--net-id <name>`: distinct identity per name for local multi-
        // instance testing (default: one per world and server).
        if let Some(id) = given("--net-id") {
            println!("net: using identity slot '{id}'");
            client.set_net_id(id);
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
            prediction: Prediction::new(Arc::new(collision)),
            anim: AnimBridge::default(),
            outgoing: Vec::new(),
            last_update: None,
            last_ack: None,
            yaw: 0.0,
            projectiles: HashMap::new(),
            target: None,
            world_scene: None,
            #[cfg(all(not(feature = "editor"), feature = "hud"))]
            hud_now: HashMap::new(),
            #[cfg(all(not(feature = "editor"), feature = "hud"))]
            ended: None,
        })
    }

    /// Pump once per frame on the main thread: drain events (acks reconcile
    /// prediction), run fixed-step prediction from the player's actions (M6 D4),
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

        let input = game_world.resource::<InputSubsystem>();
        let wishes = input.map(Wishes::read).unwrap_or_default();
        if wishes.move_dir != [0.0; 2] {
            self.yaw = wishes.move_dir[1].atan2(wishes.move_dir[0]);
        }

        let mut is_elsewhere = false;
        let world = game_world.hecs_mut();
        self.client.poll(&mut self.events);
        self.prediction.set_walls(self.client.walls());
        for ev in self.events.drain(..) {
            match ev {
                NetEvent::Connected => {
                    let me = self.client.identity_hex().unwrap_or_default();
                    println!("net: in world as {me}");
                }
                NetEvent::Disconnected(reason) => {
                    let mut why = reason.to_string();
                    // Not for a player, who has neither the servers nor the tools.
                    if cfg!(feature = "asset-disk")
                        && matches!(reason, DisconnectReason::CollisionMismatch { .. })
                    {
                        why +=
                            ". `cargo xtask cook` and then `cargo xtask host` give a local server \
                                this one, `cargo xtask fill-world` one elsewhere";
                    }
                    println!("net: disconnected: {why}");
                    ended = Some(why);
                    #[cfg(all(not(feature = "editor"), feature = "hud"))]
                    {
                        self.ended = Some((reason, now));
                    }
                }
                NetEvent::TombstoneSeen(dead) => self.replication.record_tombstone(dead),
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
                    let check = self
                        .prediction
                        .on_ack(epoch, seq, pos, vel, yaw, grounded, alive);
                    let jump = check.and_then(|check| check.jump);
                    // A new epoch is a respawn, or the start.
                    is_elsewhere |= self.last_ack.is_none_or(|(last, _)| last != epoch)
                        || jump.is_some_and(|jump| jump > TELEPORT);
                    self.last_ack = Some((epoch, seq));
                }
                // The client keeps the clocks itself.
                NetEvent::ClockSample(_) => {}
                NetEvent::Neighbour { zone_id, what } => match what {
                    NeighbourEvent::Opened(after) => {
                        println!("net: sees zone {zone_id}, after {} ms", after.as_millis());
                    }
                    NeighbourEvent::Closed => println!("net: left zone {zone_id} behind"),
                    NeighbourEvent::Lost(why) => println!("net: no sight of zone {zone_id}: {why}"),
                },
                NetEvent::ZoneChanged(zone_id) => println!("net: in zone {zone_id} now"),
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
            self.target_and_cast(&wishes);
            self.prediction.update(
                dt,
                wishes.move_dir,
                self.yaw,
                wishes.sprint,
                wishes.jump,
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

        let client = &self.client;
        let now_in = |zone| client.clock(zone)?.server_time_us(local_time_us());
        self.replication.interpolate(world, now_in);
        // After interpolation, so remote derivation measures this frame's
        // rendered motion; the machines tick in the schedule's PreUpdate.
        self.anim
            .update(world, dt, &self.prediction, &self.replication);
        self.update_projectiles(world);
        if is_elsewhere {
            game_world.camera_cut();
        }
        ended
    }

    /// M7 D6: `next_target` cycles alive proxies nearest-first; `ability_1` to
    /// `ability_4` cast what the server's abilities have in that slot. Targeting is pure
    /// client selection state — the server re-checks legality against the id sent with each cast.
    fn target_and_cast(&mut self, wishes: &Wishes) {
        let candidates = self.replication.targetables();
        if self
            .target
            .is_some_and(|t| !candidates.iter().any(|(id, _)| *id == t))
        {
            self.target = None;
        }
        if wishes.next_target && !candidates.is_empty() {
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
            println!("net: target {}", next.id);
        }
        if let Some(slot) = wishes.ability {
            // The key of an ability that is taken away does nothing.
            let abilities = self.client.abilities();
            if let Some((def, _)) = abilities.as_ref().and_then(|all| all.in_slot(slot)) {
                let target = self.target.filter(|_| def.kind.hostile_targeted());
                let row = target.and_then(|who| Some((who, self.replication.row(who)?)));
                let target = row.map(|(who, row)| Target::of_row(who.id, row));
                self.client.cast_ability(def.id.0, target);
            }
        }
    }

    /// M7 D4: small spheres extrapolated ballistically from the last server
    /// step — `pos + vel·dt − ½·g·dt²·ẑ` at estimated server time, dt capped
    /// so a stale row can't fly off before its delete arrives.
    fn update_projectiles(&mut self, world: &mut hecs::World) {
        const MAX_EXTRAPOLATE_SECS: f32 = 0.25;
        let gravity = MotionConfig::default().gravity;
        let views = self.client.projectiles();
        for v in &views {
            let clock = self.client.clock(v.zone_id);
            let server_now = clock.and_then(|clock| clock.server_time_us(local_time_us()));
            // Unsynced clock: dt 0 renders at the last server step.
            let dt = (server_now.unwrap_or(0).saturating_sub(v.server_time_us) as f32
                / 1_000_000.0)
                .min(MAX_EXTRAPOLATE_SECS);
            let pos = Vec3::new(
                v.pos[0] + v.vel[0] * dt,
                v.pos[1] + v.vel[1] * dt,
                v.pos[2] + v.vel[2] * dt - 0.5 * gravity * dt * dt,
            );
            match self.projectiles.get(&v.attack) {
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
                        Name::new(format!("Net Projectile {:x}", v.attack)),
                    ));
                    self.projectiles.insert(v.attack, e);
                }
            }
        }
        self.projectiles.retain(|attack, e| {
            let live = views.iter().any(|v| v.attack == *attack);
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

    /// The time in a zone, or 0 before its clock is known.
    #[cfg(all(not(feature = "editor"), feature = "hud"))]
    fn hud_now(&mut self, zone_id: u32) -> u64 {
        let clock = self.client.clock(zone_id);
        let estimate = clock.and_then(|clock| clock.server_time_us(local_time_us()));
        let now = self.hud_now.entry(zone_id).or_default();
        *now = forward(*now, estimate.unwrap_or(0));
        *now
    }

    /// Per-frame HUD snapshot (M7 D7). `&mut` only for the monotonic clamp.
    #[cfg(all(not(feature = "editor"), feature = "hud"))]
    pub fn hud_state(&mut self) -> HudState {
        let own_zone = self.client.zone_id();
        let server_now_us = own_zone.map_or(0, |zone| self.hud_now(zone));
        let target = self.target.and_then(|target| {
            let row = self.replication.row(target)?;
            let now_us = self.hud_now(row.zone_id);
            let combat = self.replication.combat_state(target)?;
            Some(HudTarget {
                label: target.id.to_string(),
                hp: combat.hp,
                hp_max: combat.hp_max,
                alive: combat.alive,
                cast: self.client.active_cast_of(row).filter(|_| now_us > 0),
                now_us,
            })
        });
        // Without a server's world the game goes on in the offline scene, and this only for a
        // while.
        let offline = self.world_scene.is_none();
        let ended = self.ended.as_ref();
        let ended = ended.filter(|(_, at)| !offline || at.elapsed() < END_NOTICE);
        let border = self.client.held_back().map(|(_, why)| border_notice(why));
        HudState {
            status: self.status_line(),
            notice: ended.map(|(why, _)| end_notice(why, offline)).or(border),
            server_now_us,
            // Its times mean nothing before the clock of the server is known.
            own: self.client.own_combat().filter(|_| server_now_us > 0),
            abilities: self.client.abilities(),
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

    /// This game does not have the world that the server announced, and goes on offline.
    #[cfg(not(feature = "editor"))]
    pub fn refuse_world(&mut self) {
        if let Some(scene) = self.world_scene.take() {
            self.client.leave(DisconnectReason::WorldMissing { scene });
        }
    }

    #[cfg(feature = "editor")]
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
            let clock = self
                .client
                .zone_id()
                .and_then(|zone| self.client.clock(zone));
            if let Some(clock) = clock.filter(|clock| clock.synced()) {
                line += &format!(" rtt {}ms", clock.rtt_us() / 1000);
            }
            // The HUD says it in the middle of the screen.
            let is_editor = cfg!(feature = "editor");
            let held = is_editor.then(|| self.client.held_back()).flatten();
            if let Some((zone, why)) = held {
                line += &format!(", the border to zone {zone} is closed: {why:?}");
            }
            line
        } else {
            format!("Net: {state:?}")
        }
    }
}

/// So long it says why the game goes on offline.
#[cfg(all(not(feature = "editor"), feature = "hud"))]
const END_NOTICE: Duration = Duration::from_secs(10);

/// To a player who walks against a closed border. They know of no zones.
#[cfg(all(not(feature = "editor"), feature = "hud"))]
fn border_notice(why: Closed) -> String {
    match why {
        Closed::Full => "The area ahead is full. You can go on as soon as there is room.",
        Closed::Silent => {
            "The area ahead is not available right now. You can go on as soon as it is back."
        }
    }
    .to_string()
}

/// Why the login or the session ended, and what now. What only helps a developer is in the
/// console.
#[cfg(all(not(feature = "editor"), feature = "hud"))]
fn end_notice(why: &DisconnectReason, offline: bool) -> String {
    let why = match why {
        DisconnectReason::ConnectionLost(_) if offline => "There is no connection to the server.",
        DisconnectReason::ConnectionLost(_) => "The connection to the server was lost.",
        DisconnectReason::NoAnswer => "The server does not answer.",
        DisconnectReason::ZoneFull => "This part of the world is full.",
        DisconnectReason::EntryRefused(_) => "You cannot join right now.",
        DisconnectReason::SessionReplaced => {
            "You were signed out, because you joined from somewhere else."
        }
        DisconnectReason::UserRequested => "You left the server.",
        DisconnectReason::VersionMismatch { .. }
        | DisconnectReason::CollisionMismatch { .. }
        | DisconnectReason::WorldMismatch { .. }
        | DisconnectReason::WorldMissing { .. } => {
            "This version of the game does not match the server. Look for an update."
        }
    };
    let now = match offline {
        true => "You are playing offline.",
        false => "Restart the game to try again.",
    };
    format!("{why} {now}")
}

/// The estimate of a server's time can go back a little, which would make cooldowns
/// jitter. More than a second is another clock.
#[cfg(all(not(feature = "editor"), feature = "hud"))]
fn forward(shown_us: u64, estimate_us: u64) -> u64 {
    if shown_us.saturating_sub(estimate_us) > 1_000_000 {
        return estimate_us;
    }
    shown_us.max(estimate_us)
}

/// The server moved the player this far beside where they were expected, in metres: that is
/// no correction.
const TELEPORT: f32 = 5.0;

/// The actions that [`Wishes`] have a name for: on the ground, faster, up, and the next target.
const ACTIONS: [&str; 4] = ["move", "sprint", "jump", "next_target"];

fn ability_action(slot: u8) -> String {
    format!("ability_{slot}")
}

/// All the actions that a player on a server is read from.
#[cfg(feature = "editor")]
pub fn wished_actions() -> impl Iterator<Item = String> {
    let abilities = (1..=SLOTS).map(ability_action);
    ACTIONS.map(String::from).into_iter().chain(abilities)
}

/// What the player wants, from the project's actions as they are this frame.
#[derive(Debug, Default, PartialEq)]
struct Wishes {
    /// On the ground: X forward, Y right.
    move_dir: [f32; 2],
    sprint: bool,
    jump: bool,
    next_target: bool,
    /// The slot.
    ability: Option<u8>,
}

impl Wishes {
    fn read(input: &InputSubsystem) -> Self {
        let [walk, sprint, jump, next_target] = ACTIONS;
        Self {
            // The little that smoothing leaves of a step would break off a cast.
            move_dir: {
                let (right, forward) = input.axis_2d(walk);
                clamp_move([forward, right])
            },
            sprint: input.digital(sprint),
            jump: input.just_pressed(jump),
            next_target: input.just_pressed(next_target),
            ability: (1..=SLOTS).find(|slot| input.just_pressed(&ability_action(*slot))),
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use rust_engine::engine::ecs::resources::Resources;
    use rust_engine::engine::input::subsystem::read_input;
    use rust_engine::engine::input::InputManager;
    use winit::event::ElementState::Pressed;
    use winit::keyboard::KeyCode::{self, *};

    #[cfg(all(not(feature = "editor"), feature = "hud"))]
    #[test]
    fn the_time_of_the_hud_goes_back_only_for_another_clock() {
        assert_eq!(forward(0, 5_000_000), 5_000_000);
        assert_eq!(forward(5_000_000, 4_900_000), 5_000_000);
        assert_eq!(forward(5_000_000, 3_000_000), 3_000_000);
    }

    /// The keys of the project's file.
    #[test]
    fn a_player_on_a_server_has_the_keys_of_the_file() {
        let file = include_str!("../../content/input/default.input");
        let mut input = InputSubsystem::new(ron::from_str(file).expect("no mistake"));
        input.add_context("gameplay");
        let mut resources = Resources::new();
        resources.insert(input);
        resources.insert(InputManager::new());
        let mut wishes = |keys: &[KeyCode]| {
            let manager = resources.get_mut::<InputManager>().expect("inserted");
            manager.release_all();
            for key in keys {
                manager.handle_keyboard(Some(*key), Pressed);
            }
            read_input(&mut resources);
            Wishes::read(resources.get::<InputSubsystem>().expect("inserted"))
        };
        assert_eq!(wishes(&[KeyD]).move_dir, [0.0, 1.0]);
        let run = wishes(&[KeyW, ShiftLeft, Space]);
        assert_eq!(run.move_dir, [1.0, 0.0]);
        assert!(run.sprint && run.jump);
        assert!(!wishes(&[Space]).jump, "it is held");
        assert!(wishes(&[Tab]).next_target);
        for (slot, key) in (1..).zip([Digit1, Digit2, Digit3, Digit4]) {
            assert_eq!(wishes(&[key]).ability, Some(slot));
        }
        assert_eq!(wishes(&[]), Wishes::default());
    }
}
