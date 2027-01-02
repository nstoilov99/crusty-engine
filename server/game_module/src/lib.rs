//! Game server module (M5 Net-A).
//!
//! Identity, session and lifecycle semantics are normative in
//! `docs/roadmap/M5-WORLD-IDENTITY-CONTRACT.md`; protocol constants come
//! from `game_shared::net::schema` (single source of truth).
//!
//! These tables ARE the save system — player rows are never deleted on
//! disconnect.

use game_shared::border::HANDOFF_AT_M;
use game_shared::collision::format::{collision_hash, ManifestChunk};
use game_shared::collision::{ChunkStore, CELL_MISSING};
use game_shared::combat::{
    self, ability_of_key, launch, Abilities, AbilityId, AbilityKind, TargetView, NO_ABILITIES,
    NPC_HP_MAX, PLAYER_HP_MAX, PLAYER_MANA_MAX,
};
use game_shared::hash::fnv1a_64;
use game_shared::motion::broadphase::Broadphase;
use game_shared::motion::combat::{
    hitscan, projectile_step, HitKind, Projectile as SimProjectile, SweepOutcome,
};
use game_shared::motion::{self, MotionConfig, MotionState, MoveIntent};
use game_shared::net::packed_pose::PackedPose;
use game_shared::net::schema::{
    accept_input, test_character_id, PROTOCOL_VERSION, TOMBSTONE_TTL_SECS, WORLD_SCENE, ZONE_FULL,
};
use game_shared::world_grid::{cell_coord, cell_id_from_position};
use game_shared::zones::{self, area, touch, START_ZONE};
use glam::{IVec2, Vec3};
use handoff::Borders;
use spacetimedb::{
    reducer, table, ConnectionId, Identity, ReducerContext, ScheduleAt, SpacetimeType, Table,
};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

mod handoff;
mod neighbour;

/// The server's part of the Claw scripts in `content/scripts` (`build.rs`).
#[cfg(feature = "claw")]
#[allow(non_snake_case, unused_imports)]
mod scripts {
    include!(concat!(env!("OUT_DIR"), "/claw_scripts.rs"));
}

/// The store of the last set that was asked for, by the cells it is made of,
/// or `None` if they cannot be built: that would fail again in every tick. A
/// store that a rolled back transaction left here does no harm, because only
/// the set in the database says which cells are in use.
static STORE: Mutex<Option<(Vec<WorldCell>, Option<Arc<ChunkStore>>)>> = Mutex::new(None);

/// The collision of this zone's area, or `None` until a first set is complete. Then nobody
/// comes in and nothing moves.
fn collision_store(ctx: &ReducerContext) -> Option<Arc<ChunkStore>> {
    let set = ctx.db.collision_set().id().find(0)?;
    let mut kept = STORE.lock().ok()?;
    if let Some((cells, store)) = &*kept {
        if *cells == set.cells {
            return store.clone();
        }
    }
    let store = build_store(ctx, &set.cells)
        .map_err(|e| log::error!("the collision in use cannot be built: {e}"))
        .ok()
        .map(Arc::new);
    *kept = Some((set.cells, store.clone()));
    store
}

fn build_store(ctx: &ReducerContext, cells: &[WorldCell]) -> Result<ChunkStore, String> {
    let _watch = spacetimedb::log_stopwatch::LogStopwatch::new("collision_store_cold_build");
    let store = ChunkStore::from_cells(cells.iter().map(|cell| {
        let hash = cell.content_hash;
        let stored = ctx.db.collision_cell().content_hash().find(hash);
        stored
            .map(|stored| (cell_coord(cell.cell_id), stored.bytes))
            .ok_or_else(|| format!("{CELL_MISSING}: {hash:016x}"))
    }))?;
    log::info!("collision store built: {} cells", store.len());
    Ok(store)
}

/// 10 Hz: NPC sample spacing must stay well under the client's ~150 ms
/// interpolation delay or remote motion stalls between samples.
const TICK_INTERVAL_MS: u64 = 100;

/// Movement authority tick (M6 D3): matches the client's 20 Hz input rate;
/// one queued input = one `motion::step` of `MOVE_DT`.
const MOVE_TICK_MS: u64 = 50;
const MOVE_TICKS_PER_SECOND: u64 = 1000 / MOVE_TICK_MS;
/// Catch-up bound per tick; deeper backlogs wait (or get dropped, below).
const MAX_STEPS_PER_TICK: usize = 4;
/// Queue depth beyond this drops oldest inputs (reconciliation snaps).
const MAX_QUEUE_DEPTH: usize = 8;
/// Empty-queue grace: repeat the last move intent for this many ticks
/// (250 ms) before zeroing — bridges ordinary packet gaps without rubber-
/// banding. Gravity integrates regardless.
const HELD_INTENT_GRACE_TICKS: u32 = 5;
/// A player who comes online or is put somewhere is stepped for this many ticks
/// (1 s) even at rest: the ground may be another one than the player's row
/// says, and a body inside it is pushed out by 4 cm per step at most. Deeper
/// than those 80 cm the push does not lead out, however long it goes on.
const SETTLE_TICKS: u32 = 20;

/// A position is that of a capsule's middle, a spawn point is on the ground.
/// Players drop from just above it, and NPCs walk at this height.
const SPAWN_HEIGHT: f32 = 1.0;
/// So many players are proven for one zone (M13).
const PLAYER_LIMIT: u32 = 250;
const NPC_SEED_COUNT: u32 = 4;
/// Around the zone's spawn point. `zones::SPAWN_TO_BORDER_M` rests on it.
const NPC_WANDER_RADIUS: f32 = 8.0;
const NPC_SPEED_MPS: f32 = 1.5;

// M8 D3 coarse-tier write policy (ruled 2026-07-20): movement upserts only
// on cell change or ≥ 2 m moved, capped at one write per entity per second.
const COARSE_MOVE_M: f32 = 2.0;
const COARSE_MIN_INTERVAL_MICROS: i64 = 1_000_000;
/// In place of a `character_id`.
const NPC: u64 = 0;

/// Soft build stamp (M9 D4): short git hash (+`-dirty`), emitted by
/// `build.rs`. Advisory only — `PROTOCOL_VERSION` stays the hard gate.
const BUILD_ID: &str = env!("GIT_HASH");

// ---------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------

/// Singleton; in every client's permanent subscription. The version
/// handshake reads it at `on_applied` (plan D3).
#[table(accessor = config, public)]
pub struct Config {
    #[primary_key]
    id: u32, // always 0
    protocol_version: u32,
    /// Which row of `zone` is this database. `None` before the first `use_world`.
    zone_id: Option<u32>,
    /// This database's own, for whoever writes the table `zone`.
    database: Identity,
    /// See [`handoff::set_player_limit`].
    player_limit: u32,
    /// The `collision_hash` of the whole world (M6 D1), 0 before the first
    /// `use_world`, also where this zone holds only a part of it (contract § 9.3).
    /// Clients compare it with that of their own at connect; mismatch = refuse,
    /// since the two sides would simulate against different geometry.
    collision_manifest_hash: u64,
    /// Of the rows of `ability` (`combat::Abilities::hash`), `NO_ABILITIES` before the first
    /// [`publish_abilities`].
    abilities_hash: u64,
    /// Soft build stamp (M9 D4): mismatch is a client-side warning, never a
    /// refusal. Kept current by `set_build_id` (init only runs on the first
    /// publish).
    build_id: String,
    /// The scene this module simulates (M9.6, UE "Server Default Map").
    /// Clients load this pak path on connect instead of guessing.
    world_scene: String,
}

/// A zone of the world (contract § 9). Every zone is in it, and it is the same in
/// every database. Only `use_world` writes it.
#[table(accessor = zone, public)]
#[derive(Clone, PartialEq)]
pub struct Zone {
    #[primary_key]
    zone_id: u32,
    #[unique]
    database: Identity,
    database_name: String,
    /// Those it owns, without the margin.
    cells: Vec<u64>,
    /// On the ground.
    spawn_x: f32,
    spawn_y: f32,
    spawn_z: f32,
}

impl Zone {
    /// Where somebody who starts or comes back is put.
    fn spawn(&self) -> Vec3 {
        Vec3::new(self.spawn_x, self.spawn_y, self.spawn_z + SPAWN_HEIGHT)
    }

    fn places(&self) -> Vec<IVec2> {
        self.cells.iter().map(|cell| cell_coord(*cell)).collect()
    }

    fn shared(&self) -> zones::Zone {
        zones::Zone {
            id: self.zone_id,
            database: self.database_name.clone(),
            cells: self.places(),
            spawn_point: Vec3::new(self.spawn_x, self.spawn_y, self.spawn_z),
        }
    }
}

/// Private (not client-visible): the publisher identity, recorded at init.
/// Gates `set_build_id` to the module owner.
#[table(accessor = module_owner)]
pub struct ModuleOwner {
    #[primary_key]
    id: u32, // always 0
    identity: Identity,
}

/// The collision of one cell of the world: the bytes of its `.ccol` file, by
/// their hash. A cell that stays the same is so the same row in every set.
#[table(accessor = collision_cell)]
pub struct CollisionCell {
    #[primary_key]
    content_hash: u64,
    bytes: Vec<u8>,
}

/// A cell of the world and which collision it has.
#[derive(SpacetimeType, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct WorldCell {
    cell_id: u64,
    content_hash: u64,
}

/// Which cells are in use: those of this zone's area. There is no row until a
/// first set is complete.
#[table(accessor = collision_set)]
pub struct CollisionSet {
    #[primary_key]
    id: u32, // always 0
    /// Sorted.
    cells: Vec<WorldCell>,
}

/// Singleton ID source (contract §1.2): one monotonic namespace for all
/// replicated kinds; separate sequences for character ids and for handoffs. Never resets.
#[table(accessor = entity_allocator)]
pub struct EntityAllocator {
    #[primary_key]
    id: u32, // always 0
    next_entity_id: u64,
    next_character_id: u64,
    next_transfer: u64,
}

#[table(accessor = account, public)]
pub struct Account {
    #[primary_key]
    identity: Identity,
    #[unique]
    character_id: u64,
    name: String,
    created_at_micros: i64,
}

/// Who a player is, for everybody near. Three rows make a player (contract
/// §5): what a tick changes is in [`PlayerPos`] and [`OwnPlayer`], because each
/// write here goes to every client in the area.
///
/// `#[unique]` on `owner_identity` and `character_id` make a duplicate
/// player row structurally impossible (contract §4.5).
#[table(accessor = player, public)]
pub struct Player {
    #[primary_key]
    entity_id: u64,
    generation: u32,
    #[unique]
    owner_identity: Identity,
    #[unique]
    character_id: u64,
    /// Active session; identity+session auth per contract §4.4.
    session: Option<ConnectionId>,
    // M7 combat state (plan D2). Times are server micros; 0 = unset.
    hp: f32,
    hp_max: f32,
    alive: bool,
    respawn_at_micros: i64,
    #[index(btree)]
    cell_id: u64,
    epoch: u32,
    /// How often this player was handed over. Of the rows in two zones, the one with more
    /// counts.
    handoffs: u32,
}

/// Where a player is, for everybody near: a [`PackedPose`]. Written in every
/// tick that steps the player, so each byte counts.
#[table(accessor = player_pos, public)]
pub struct PlayerPos {
    #[primary_key]
    entity_id: u64,
    #[index(btree)]
    cell_id: u64,
    x: u16,
    y: u16,
    z: i32,
    yaw: u16,
    /// Authoritative timestamp of the state (interpolation base).
    at_micros: i64,
}

/// What only the player's own client uses, and the state the server simulates
/// on. A client subscribes to its own row; nothing in it is secret.
#[table(accessor = own_player, public)]
pub struct OwnPlayer {
    #[primary_key]
    entity_id: u64,
    #[unique]
    owner_identity: Identity,
    x: f32,
    y: f32,
    z: f32,
    vx: f32,
    vy: f32,
    vz: f32,
    yaw: f32,
    grounded: bool,
    /// Highest seq *consumed by the movement tick* — what client prediction
    /// reconciles against (M6 D3).
    last_applied_seq: u32,
    mana: f32,
    mana_max: f32,
    gcd_until_micros: i64,
}

impl OwnPlayer {
    fn pos(&self) -> Vec3 {
        Vec3::new(self.x, self.y, self.z)
    }
}

/// Accepted-but-not-yet-simulated inputs (M6 D3). Private: never replicated.
/// A queue (not a latest-intent mailbox) keeps client prediction steps and
/// server steps 1:1 per seq and preserves `jump` edges.
#[table(accessor = pending_input)]
pub struct PendingInput {
    #[primary_key]
    #[auto_inc]
    id: u64,
    #[index(btree)]
    entity_id: u64,
    seq: u32,
    move_x: f32,
    move_y: f32,
    yaw: f32,
    sprint: bool,
    jump: bool,
    /// By a `take_over`, which the limit of the queue does not count (contract § 5).
    brought: bool,
}

/// Last consumed move intent per player (M6 D3 grace). Private. It has a row
/// for exactly the players who are online, dead ones included, so everything
/// that is about them goes through it: `player` keeps everybody who ever played.
#[table(accessor = held_intent)]
#[derive(Clone, PartialEq)]
pub struct HeldIntent {
    #[primary_key]
    entity_id: u64,
    move_x: f32,
    move_y: f32,
    yaw: f32,
    sprint: bool,
    /// Ticks that the player is still stepped without an input: after an input
    /// with its move (`HELD_INTENT_GRACE_TICKS`), after coming online or being
    /// put somewhere without one (`SETTLE_TICKS`).
    grace_ticks: u32,
}

#[table(accessor = npc, public)]
pub struct Npc {
    #[primary_key]
    entity_id: u64,
    generation: u32,
    x: f32,
    y: f32,
    z: f32,
    yaw: f32,
    // M7: target-dummy combat state (plan D2). Dead rows are retained until
    // `tick` respawns them.
    hp: f32,
    hp_max: f32,
    alive: bool,
    respawn_at_micros: i64,
    #[index(btree)]
    cell_id: u64,
    kind: u32,
    last_update_micros: i64,
}

/// The numbers of an ability, a row of `content/data/abilities.table`. What it does is code,
/// by its id. Without a row nobody can cast it. Only [`publish_abilities`] writes it, and it
/// may do so while people play: each step of a cast takes the row of that moment.
#[table(accessor = ability, public)]
#[derive(Clone, PartialEq)]
pub struct Ability {
    #[primary_key]
    id: u16,
    name: String,
    slot: u8,
    cast_secs: f32,
    cooldown_secs: f32,
    mana_cost: f32,
    range_m: f32,
    amount: f32,
    projectile_speed_mps: f32,
}

/// Per-(entity, ability) cooldown (plan D2). PK is the
/// deterministic `combat::cooldown_key` — upsert-by-PK, no auto_inc + scan.
/// Times (not durations) so replication latency can't skew HUD sweeps, and so that a
/// cooldown that runs stays as it is when the ability gets another one.
/// Expired rows are GC'd in `tick`.
#[table(accessor = ability_cooldown, public)]
pub struct AbilityCooldown {
    #[primary_key]
    key: u64,
    #[index(btree)]
    entity_id: u64,
    ability_id: u16,
    started_at_micros: i64,
    ready_at_micros: i64,
}

/// At most one in-progress cast per entity (new cast replaces). Public so
/// the target frame can show the target's cast bar; `cell_id` is copied from
/// the caster at cast time so the row fits the cell-scoped subscriptions
/// (mid-cast cell changes are impossible — moving cancels).
#[table(accessor = active_cast, public)]
pub struct ActiveCast {
    #[primary_key]
    entity_id: u64,
    ability_id: u16,
    target_entity_id: u64,
    #[index(btree)]
    cell_id: u64,
    start_micros: i64,
    finish_micros: i64,
}

/// In-flight firebolt (M7 D4): spawned at cast completion, stepped in
/// `move_tick` with `projectile_step`, deleted on hit or after
/// `PROJECTILE_LIFETIME_SECS`. Public — clients render by extrapolating from
/// the last server step. `cell_id` is recomputed per step (M8: a firebolt
/// crosses a 64 m cell in ~2 s, so fixed-at-spawn would misfile it).
#[table(accessor = projectile, public)]
pub struct Projectile {
    #[primary_key]
    entity_id: u64,
    caster_entity_id: u64,
    ability_id: u16,
    x: f32,
    y: f32,
    z: f32,
    vx: f32,
    vy: f32,
    vz: f32,
    #[index(btree)]
    cell_id: u64,
    spawned_at_micros: i64,
    last_update_micros: i64,
}

/// M8 D3: far-tier position row — whole-row replication means "position
/// only" is a second, smaller table, not a projection. Movement upserts are
/// rate-limited (`maybe_coarse`); death deletes the row, respawn re-upserts
/// it with the bumped generation so far observers see corpses vanish.
#[table(accessor = entity_coarse, public)]
pub struct EntityCoarse {
    #[primary_key]
    entity_id: u64,
    generation: u32,
    /// 0 is an NPC.
    character_id: u64,
    /// As in `player`.
    handoffs: u32,
    #[index(btree)]
    cell_id: u64,
    x: f32,
    y: f32,
    z: f32,
    updated_micros: i64,
}

/// Destruction evidence (contract §3): upserted on despawn, GC'd after
/// `TOMBSTONE_TTL_SECS`. In every client's permanent subscription.
#[table(accessor = tombstone, public)]
pub struct Tombstone {
    #[primary_key]
    entity_id: u64,
    generation: u32,
    despawned_at_micros: i64,
}

/// M8 D4: per-table cumulative row-write counters for the load harness.
/// Deliberately NOT `public`-visible to ordinary clients (owner-only): a
/// counter in `config` would broadcast a write to the whole population each
/// tick, defeating the idle-delivery goal it measures.
#[table(accessor = metrics)]
pub struct Metrics {
    #[primary_key]
    id: u32, // always 0
    /// By the movement tick; each costs two or three row writes.
    players_stepped: u64,
    npc_rows_written: u64,
    projectile_rows_written: u64,
    coarse_rows_written: u64,
}

/// Coarse server time base, updated by the scheduled tick (plan D5).
#[table(accessor = clock, public)]
pub struct Clock {
    #[primary_key]
    id: u32, // always 0
    tick: u64,
    server_time_micros: i64,
}

/// Per-identity ping response (plan D5): client correlates by nonce to
/// complete an NTP-style offset sample.
#[table(accessor = ping_result, public)]
pub struct PingResult {
    #[primary_key]
    identity: Identity,
    nonce: u64,
    server_time_micros: i64,
}

#[table(accessor = tick_timer, scheduled(tick))]
pub struct TickTimer {
    #[primary_key]
    #[auto_inc]
    scheduled_id: u64,
    scheduled_at: ScheduleAt,
}

#[table(accessor = move_timer, scheduled(move_tick))]
pub struct MoveTimer {
    #[primary_key]
    #[auto_inc]
    scheduled_id: u64,
    scheduled_at: ScheduleAt,
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn now_micros(ctx: &ReducerContext) -> i64 {
    ctx.timestamp.to_micros_since_unix_epoch()
}

fn alloc_character_id(ctx: &ReducerContext) -> u64 {
    let mut a = ctx
        .db
        .entity_allocator()
        .id()
        .find(0)
        .expect("allocator row must exist after init");
    let id = a.next_character_id;
    a.next_character_id += 1;
    ctx.db.entity_allocator().id().update(a);
    id
}

fn alloc_entity_id(ctx: &ReducerContext) -> u64 {
    let mut a = ctx
        .db
        .entity_allocator()
        .id()
        .find(0)
        .expect("allocator row must exist after init");
    let id = a.next_entity_id;
    a.next_entity_id += 1;
    ctx.db.entity_allocator().id().update(a);
    id
}

/// This database's row of `zone`. `None` before the first [`use_world`].
fn this_zone(ctx: &ReducerContext) -> Option<Zone> {
    let zone_id = ctx.db.config().id().find(0)?.zone_id?;
    ctx.db.zone().zone_id().find(zone_id)
}

fn new_account(ctx: &ReducerContext, character_id: u64) -> Account {
    ctx.db.account().insert(Account {
        identity: ctx.sender(),
        character_id,
        name: short_name(&ctx.sender()),
        created_at_micros: now_micros(ctx),
    })
}

fn short_name(identity: &Identity) -> String {
    let hex = identity.to_hex();
    format!("Player-{}", &hex.as_str()[..8.min(hex.as_str().len())])
}

/// No input, and [`SETTLE_TICKS`] steps before the player may rest: before
/// anything was pressed, or after it no longer counts.
fn settling(entity_id: u64, yaw: f32) -> HeldIntent {
    HeldIntent {
        entity_id,
        move_x: 0.0,
        move_y: 0.0,
        yaw,
        sprint: false,
        grace_ticks: SETTLE_TICKS,
    }
}

/// A session starts: nothing queued, and the player is listed as online.
fn go_online(ctx: &ReducerContext, entity_id: u64, yaw: f32) {
    go_offline(ctx, entity_id);
    ctx.db.held_intent().insert(settling(entity_id, yaw));
}

fn go_offline(ctx: &ReducerContext, entity_id: u64) {
    ctx.db.pending_input().entity_id().delete(entity_id);
    ctx.db.held_intent().entity_id().delete(entity_id);
}

/// To call whenever a player is moved or stopped by something other than their
/// input (teleport, death, respawn): drops the input and lets them settle.
/// Without it a grounded player at rest is not stepped where they now are. They
/// may be offline and must not get on the list by it.
fn stop_and_settle(ctx: &ReducerContext, entity_id: u64, yaw: f32) {
    ctx.db.pending_input().entity_id().delete(entity_id);
    if ctx.db.held_intent().entity_id().find(entity_id).is_some() {
        ctx.db
            .held_intent()
            .entity_id()
            .update(settling(entity_id, yaw));
    }
}

/// The rows of a player who was moved. `p` is written only if the cell changed.
fn write_motion(ctx: &ReducerContext, mut p: Player, own: OwnPlayer, now: i64) {
    let pos = player_pos(&own, now);
    ctx.db.own_player().entity_id().update(own);
    if p.cell_id != pos.cell_id {
        p.cell_id = pos.cell_id;
        ctx.db.player().entity_id().update(p);
    }
    ctx.db.player_pos().entity_id().update(pos);
}

fn player_pos(own: &OwnPlayer, now: i64) -> PlayerPos {
    let pose = PackedPose::pack(own.pos(), own.yaw);
    PlayerPos {
        entity_id: own.entity_id,
        cell_id: pose.cell_id,
        x: pose.x,
        y: pose.y,
        z: pose.z,
        yaw: pose.yaw,
        at_micros: now,
    }
}

fn insert_player(ctx: &ReducerContext, p: Player, own: OwnPlayer) {
    ctx.db.player().insert(p);
    ctx.db
        .player_pos()
        .insert(player_pos(&own, now_micros(ctx)));
    ctx.db.own_player().insert(own);
}

/// Everybody who can be hit now: players online and NPCs, if alive.
fn live_targets(ctx: &ReducerContext) -> Broadphase {
    let mut bp = Broadphase::new();
    for held in ctx.db.held_intent().iter() {
        let id = held.entity_id;
        if ctx
            .db
            .player()
            .entity_id()
            .find(id)
            .is_some_and(|p| p.alive)
        {
            if let Some(own) = ctx.db.own_player().entity_id().find(id) {
                bp.insert(id, own.pos());
            }
        }
    }
    for n in ctx.db.npc().iter() {
        if n.alive {
            bp.insert(n.entity_id, Vec3::new(n.x, n.y, n.z));
        }
    }
    bp
}

/// Once per start of the module, which is after an update and after a crash.
/// Both keep the connections, but an update may bring other ground, and older
/// versions listed a player only after the first input. It leaves whoever moves
/// alone: they are stepped anyway, and dropping their inputs corrects them.
fn check_online_list(ctx: &ReducerContext) {
    static CHECKED: OnceLock<()> = OnceLock::new();
    CHECKED.get_or_init(|| {
        for p in ctx.db.player().iter() {
            let held = ctx.db.held_intent().entity_id().find(p.entity_id);
            let settle = || {
                let own = ctx.db.own_player().entity_id().find(p.entity_id);
                settling(p.entity_id, own.map_or(0.0, |own| own.yaw))
            };
            match (p.session, held) {
                (Some(_), None) => {
                    ctx.db.held_intent().insert(settle());
                }
                (Some(_), Some(held)) if held.grace_ticks == 0 => {
                    ctx.db.held_intent().entity_id().update(settle());
                }
                (None, Some(_)) => go_offline(ctx, p.entity_id),
                _ => {}
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Lifecycle reducers
// ---------------------------------------------------------------------------

#[reducer(init)]
pub fn init(ctx: &ReducerContext) {
    ctx.db.config().insert(Config {
        id: 0,
        protocol_version: PROTOCOL_VERSION,
        zone_id: None,
        database: ctx.database_identity(),
        player_limit: PLAYER_LIMIT,
        collision_manifest_hash: 0,
        abilities_hash: NO_ABILITIES,
        build_id: BUILD_ID.to_string(),
        world_scene: WORLD_SCENE.to_string(),
    });
    ctx.db.module_owner().insert(ModuleOwner {
        id: 0,
        identity: ctx.sender(),
    });
    ctx.db.entity_allocator().insert(EntityAllocator {
        id: 0,
        next_entity_id: 1,
        next_character_id: 1,
        next_transfer: 1,
    });
    ctx.db.clock().insert(Clock {
        id: 0,
        tick: 0,
        server_time_micros: now_micros(ctx),
    });
    ctx.db.tick_timer().insert(TickTimer {
        scheduled_id: 0,
        scheduled_at: ScheduleAt::Interval(Duration::from_millis(TICK_INTERVAL_MS).into()),
    });
    ctx.db.move_timer().insert(MoveTimer {
        scheduled_id: 0,
        scheduled_at: ScheduleAt::Interval(Duration::from_millis(MOVE_TICK_MS).into()),
    });
    log::info!(
        "game_module initialized: protocol v{PROTOCOL_VERSION}, tick {TICK_INTERVAL_MS} ms, move tick {MOVE_TICK_MS} ms"
    );
}

/// A database without an owner row predates M9 — the protocol v5 bump
/// already forces those to wipe-publish (which reruns `init`).
fn require_owner(ctx: &ReducerContext) -> Result<(), String> {
    let Some(owner) = ctx.db.module_owner().id().find(0) else {
        return Err("no owner recorded (pre-M9 database; wipe-publish)".into());
    };
    if ctx.sender() != owner.identity {
        return Err(format!("only the owner may do this, not {}", ctx.sender()));
    }
    Ok(())
}

/// Copies the embedded build id into `Config` (M9 D4). Exists because
/// `init` only runs on the first publish — `cargo xtask host` and
/// `publish.ps1` call this after every publish so the stamp tracks the deployed WASM. Owner-only; errors
/// so a failed stamp fails the `spacetime call` (visible there).
#[reducer]
pub fn set_build_id(ctx: &ReducerContext) -> Result<(), String> {
    require_owner(ctx)?;
    if let Some(mut cfg) = ctx.db.config().id().find(0) {
        if cfg.build_id != BUILD_ID {
            log::info!("build id: {} -> {BUILD_ID}", cfg.build_id);
            cfg.build_id = BUILD_ID.to_string();
            ctx.db.config().id().update(cfg);
        }
    }
    Ok(())
}

/// Stores one cell, the bytes of its `.ccol` file, for a later
/// [`use_world`]. Owner-only. One that is there already writes nothing.
#[reducer]
pub fn put_collision(ctx: &ReducerContext, bytes: Vec<u8>) -> Result<(), String> {
    require_owner(ctx)?;
    let content_hash = fnv1a_64(&bytes);
    let table = ctx.db.collision_cell();
    if table.content_hash().find(content_hash).is_none() {
        table.insert(CollisionCell {
            content_hash,
            bytes,
        });
    }
    Ok(())
}

/// Makes this database a zone of a world: `zones` are all of its zones, one of them
/// this database, and `collision` is the whole world's. The world's hash and the part
/// of it that this zone holds are worked out here, so that they cannot differ
/// (contract § 9.3). Cells that are not in use any more are deleted.
///
/// Owner-only. Fails if the world cannot be, if a zone lost something that it had
/// (§ 9.1), or if a cell of the part is missing or cannot be built, and
/// then everything stays as it was. What is in use already writes nothing.
///
/// Nobody who rests has to be woken: a client that sees another hash leaves,
/// and whoever comes in settles on the ground of then.
#[reducer]
pub fn use_world(
    ctx: &ReducerContext,
    mut zones: Vec<Zone>,
    collision: Vec<WorldCell>,
) -> Result<(), String> {
    require_owner(ctx)?;
    let shared = |zones: &[Zone]| zones.iter().map(Zone::shared).collect::<Vec<_>>();
    let places: Vec<ManifestChunk> = collision
        .iter()
        .map(|cell| ManifestChunk {
            coord: cell_coord(cell.cell_id).into(),
            content_hash: cell.content_hash,
        })
        .collect();
    let coords: Vec<IVec2> = places.iter().map(|place| place.coord.into()).collect();
    zones::check(&shared(&zones), &coords)?;
    let here = zones
        .iter()
        .find(|zone| zone.database == ctx.database_identity());
    let here = here.ok_or("this database is none of the zones")?.clone();
    let mut listed: Vec<Zone> = ctx.db.zone().iter().collect();
    let another = |was: &&Zone| {
        let here = |now: &Zone| (now.zone_id, now.database) == (was.zone_id, was.database);
        !zones.iter().any(here)
    };
    zones::check_change(&shared(&listed), &shared(&zones))
        // By name they are the same, and that is not enough.
        .and_then(|()| match listed.iter().find(another) {
            Some(was) => Err(format!("the database of zone {} is a new one", was.zone_id)),
            None => Ok(()),
        })
        .map_err(|e| format!("{e}. Publish the world under another name, or wipe all of it"))?;

    let world_hash = collision_hash(&places);
    let area = area(&here.places());
    let mut cells = collision;
    cells.retain(|cell| area.contains(&cell_coord(cell.cell_id).into()));
    set_collision(ctx, cells)?;
    let store = collision_store(ctx).ok_or("this collision cannot be built")?;
    zones::check_ground(&store, &here.shared())?;

    let was_here = this_zone(ctx);
    if was_here.is_some_and(|was| was.spawn() != here.spawn()) {
        // They walk around the old spawn point; `tick` makes others.
        let npcs: Vec<Npc> = ctx.db.npc().iter().collect();
        for npc in npcs {
            remove_npc(ctx, &npc);
        }
    }
    listed.sort_by_key(|zone| zone.zone_id);
    zones.sort_by_key(|zone| zone.zone_id);
    if listed != zones {
        for zone in listed {
            ctx.db.zone().zone_id().delete(zone.zone_id);
        }
        for zone in zones {
            let added = ctx.db.zone().try_insert(zone);
            added.map_err(|e| format!("the list of zones: {e}"))?;
        }
    }

    let mut cfg = ctx.db.config().id().find(0).ok_or("config row missing")?;
    let new = (Some(here.zone_id), world_hash);
    if (cfg.zone_id, cfg.collision_manifest_hash) != new {
        (cfg.zone_id, cfg.collision_manifest_hash) = new;
        ctx.db.config().id().update(cfg);
        // `cargo xtask server-gate` reads the zone from this line (`zone_of`).
        log::info!(
            "this is zone {} of the world {world_hash:016x}",
            here.zone_id
        );
    }
    Ok(())
}

/// Uses these stored cells, and deletes those that are not in use any more.
fn set_collision(ctx: &ReducerContext, mut cells: Vec<WorldCell>) -> Result<(), String> {
    cells.sort_unstable();
    let old = ctx.db.collision_set().id().find(0);
    if old.as_ref().is_some_and(|old| old.cells == cells) {
        return match collision_store(ctx) {
            Some(_) => Ok(()),
            None => Err("this collision is in use and cannot be built".into()),
        };
    }
    // Before anything is written, and kept for the next tick.
    let store = Arc::new(build_store(ctx, &cells)?);
    let table = ctx.db.collision_cell();
    let stored: Vec<u64> = table.iter().map(|cell| cell.content_hash).collect();
    for hash in stored {
        if !cells.iter().any(|cell| cell.content_hash == hash) {
            table.content_hash().delete(hash);
        }
    }
    if let Ok(mut kept) = STORE.lock() {
        *kept = Some((cells.clone(), Some(store)));
    }
    let set = CollisionSet { id: 0, cells };
    match old {
        None => ctx.db.collision_set().insert(set),
        Some(_) => ctx.db.collision_set().id().update(set),
    };
    Ok(())
}

/// Gives the game the abilities of this text of `content/data/abilities.table`, all of them
/// in one step. Owner-only. If the text has a mistake, everything stays as it was. What is
/// there already writes nothing.
#[reducer]
pub fn publish_abilities(ctx: &ReducerContext, text: String) -> Result<(), String> {
    require_owner(ctx)?;
    let new = Abilities::read(&text).map_err(|mistakes| {
        let mistakes: Vec<_> = mistakes.iter().map(ToString::to_string).collect();
        mistakes.join("\n")
    })?;
    let mut cfg = ctx.db.config().id().find(0).ok_or("config row missing")?;
    if cfg.abilities_hash == new.hash {
        return Ok(());
    }
    if new.hash == NO_ABILITIES {
        return Err("the hash of this table means no table. Change any number".into());
    }
    let table = ctx.db.ability();
    let mut gone: Vec<u16> = table.iter().map(|row| row.id).collect();
    for (key, row) in new.rows {
        let (id, _) = ability_of_key(&key).ok_or("an ability without an id")?;
        gone.retain(|gone| *gone != id.0);
        let row = Ability {
            id: id.0,
            name: row.name,
            slot: row.slot,
            cast_secs: row.cast_secs,
            cooldown_secs: row.cooldown_secs,
            mana_cost: row.mana_cost,
            range_m: row.range_m,
            amount: row.amount,
            projectile_speed_mps: row.projectile_speed_mps,
        };
        match table.id().find(row.id) {
            None => _ = table.insert(row),
            Some(was) if was != row => _ = table.id().update(row),
            Some(_) => {}
        }
    }
    for id in gone {
        table.id().delete(id);
    }
    log::info!(
        "abilities: {:016x} -> {:016x}",
        cfg.abilities_hash,
        new.hash
    );
    cfg.abilities_hash = new.hash;
    ctx.db.config().id().update(cfg);
    Ok(())
}

/// For reducers that only a neighbour's database may call: which one it is.
fn require_neighbour(ctx: &ReducerContext) -> Result<u32, String> {
    let sender = ctx.db.zone().database().find(ctx.sender());
    let here = this_zone(ctx).ok_or("this database is no zone yet")?;
    sender
        .filter(|zone| zone.zone_id != here.zone_id && touch(&zone.places(), &here.places()))
        .map(|zone| zone.zone_id)
        .ok_or_else(|| format!("only a neighbour may do this, not {}", ctx.sender()))
}

/// Contract §4.3: clears the session ONLY if the disconnecting connection
/// is the active one — a revoked stale connection's late disconnect must
/// not knock the live session offline. The player row persists.
#[reducer(client_disconnected)]
pub fn client_disconnected(ctx: &ReducerContext) {
    // Whoever only looks in leaves nothing behind (§ 8).
    ctx.db.ping_result().identity().delete(ctx.sender());
    handoff::connection_ended(ctx);
    if let Some(mut p) = ctx.db.player().owner_identity().find(ctx.sender()) {
        if p.session.is_some() && p.session == ctx.connection_id() {
            p.session = None;
            let entity_id = p.entity_id;
            ctx.db.player().entity_id().update(p);
            go_offline(ctx, entity_id);
            // M7 D3: disconnect teardown deletes any in-progress cast.
            ctx.db.active_cast().entity_id().delete(entity_id);
            handoff::logged_out(ctx, ctx.sender(), entity_id);
        }
    }
}

// ---------------------------------------------------------------------------
// World entry & despawn
// ---------------------------------------------------------------------------

/// Contract §4.5: creates or resumes the caller's player, the account too if this is
/// the start zone (§4.2), and installs the
/// calling connection as the active session (last-wins revocation, §4.3).
/// Idempotent from the live connection: no epoch bump, no state change.
#[reducer]
pub fn enter_world(ctx: &ReducerContext) -> Result<(), String> {
    let conn = ctx
        .connection_id()
        .ok_or("enter_world requires a client connection")?;
    let zone = open_zone(ctx)?;
    if let Some(why) = handoff::elsewhere(ctx) {
        return Err(why);
    }
    let player = ctx.db.player().owner_identity().find(ctx.sender());
    if player.as_ref().is_some_and(|p| p.session == Some(conn)) {
        return Ok(());
    }
    if !handoff::has_room_for(ctx, player.as_ref().map(|p| p.entity_id)) {
        return Err(ZONE_FULL.into());
    }
    let account = match ctx.db.account().identity().find(ctx.sender()) {
        Some(account) => account,
        None if zone.zone_id == START_ZONE => new_account(ctx, alloc_character_id(ctx)),
        None => {
            let start = ctx.db.zone().zone_id().find(START_ZONE);
            let start = start.map_or("another zone".into(), |zone| zone.database_name);
            return Err(format!(
                "you have no character in zone {}, new players start in {start}",
                zone.zone_id
            ));
        }
    };

    let entity_id = match player {
        Some(mut p) => {
            p.session = Some(conn);
            p.epoch += 1;
            let entity_id = p.entity_id;
            ctx.db.player().entity_id().update(p);
            let own = ctx.db.own_player().entity_id().find(entity_id);
            let mut own = own.ok_or("own row missing")?;
            own.last_applied_seq = 0;
            let yaw = own.yaw;
            ctx.db.own_player().entity_id().update(own);
            go_online(ctx, entity_id, yaw);
            entity_id
        }
        None => {
            let entity_id = alloc_entity_id(ctx);
            let (character_id, spawn) = (account.character_id, zone.spawn());
            let (mut p, own) = new_player(entity_id, ctx.sender(), character_id, spawn);
            p.session = Some(conn);
            write_coarse(ctx, Who::player(&p), spawn, now_micros(ctx));
            insert_player(ctx, p, own);
            go_online(ctx, entity_id, 0.0);
            entity_id
        }
    };
    handoff::logged_in(ctx, ctx.sender(), entity_id);
    Ok(())
}

/// This zone, if somebody can play in it. A client shows the text if not.
fn open_zone(ctx: &ReducerContext) -> Result<Zone, String> {
    let zone = this_zone(ctx)
        .filter(|_| collision_store(ctx).is_some())
        .ok_or("this server has no collision yet, its publisher has to finish")?;
    let config = ctx.db.config().id().find(0);
    if config.is_none_or(|config| config.abilities_hash == NO_ABILITIES) {
        return Err("this server has no abilities yet, its publisher has to finish".into());
    }
    Ok(zone)
}

/// An offline player, as `enter_world` creates it.
fn new_player(
    entity_id: u64,
    owner_identity: Identity,
    character_id: u64,
    at: Vec3,
) -> (Player, OwnPlayer) {
    let Vec3 { x, y, z } = at;
    let player = Player {
        entity_id,
        generation: 1,
        owner_identity,
        character_id,
        session: None,
        hp: PLAYER_HP_MAX,
        hp_max: PLAYER_HP_MAX,
        alive: true,
        respawn_at_micros: 0,
        cell_id: cell_id_from_position(x, y),
        epoch: 1,
        handoffs: 0,
    };
    let own = OwnPlayer {
        entity_id,
        owner_identity,
        x,
        y,
        z,
        vx: 0.0,
        vy: 0.0,
        vz: 0.0,
        yaw: 0.0,
        grounded: false,
        last_applied_seq: 0,
        mana: PLAYER_MANA_MAX,
        mana_max: PLAYER_MANA_MAX,
        gcd_until_micros: 0,
    };
    (player, own)
}

/// For `cargo xtask server-gate`, owner only: `count` players who have logged
/// out, spread evenly over the part of the zone that lies in the square of
/// `2 × extent` meters around the origin. Each leaves what a real one does, its
/// player rows and a coarse row.
#[reducer]
pub fn seed_offline_players(ctx: &ReducerContext, count: u32, extent: f32) -> Result<(), String> {
    require_owner(ctx)?;
    let zone = this_zone(ctx).ok_or("this database is no zone yet")?;
    // The plastic number's two powers: a sequence that fills a square evenly.
    const STEP: [f64; 2] = [0.754_877_666_246_693, 0.569_840_290_998_053_2];
    // It skips as many places in the zone as there are players already, so a
    // second call does not put its players on top of the first's. It ends, for
    // a zone that has nothing in the square.
    let seeded = ctx.db.player().count();
    let mut places = (1..=(seeded + u64::from(count)) * 1000)
        .map(|n| STEP.map(|step| (2.0 * (n as f64 * step).fract() as f32 - 1.0) * extent))
        .filter(|[x, y]| zone.cells.contains(&cell_id_from_position(*x, *y)))
        .skip(seeded as usize);
    for _ in 0..count {
        let [x, y] = places.next().ok_or("too little of the zone is in there")?;
        let entity_id = alloc_entity_id(ctx);
        let character_id = test_character_id(zone.zone_id, alloc_character_id(ctx));
        // Nobody logs in with it: a real identity starts with the bytes c200.
        let mut owner = [0; 32];
        owner[..8].copy_from_slice(&character_id.to_le_bytes());
        let owner = Identity::from_byte_array(owner);
        let at = Vec3::new(x, y, zone.spawn().z);
        let (p, own) = new_player(entity_id, owner, character_id, at);
        write_coarse(ctx, Who::player(&p), at, now_micros(ctx));
        insert_player(ctx, p, own);
    }
    Ok(())
}

/// What a player pressed in one prediction step of the client.
#[derive(SpacetimeType)]
pub struct InputSample {
    seq: u32,
    move_x: f32,
    move_y: f32,
    yaw: f32,
    sprint: bool,
    jump: bool,
}

/// Contract §5 + §4.4: session-scoped inputs, usually one, and more when the
/// client catches up after a slow frame. Anything not acceptable is dropped
/// silently — never an error (stale/duplicate/wrong-epoch input is normal
/// during reconnect churn), and without effect on the others.
///
/// M6 (D3): intent-only. Accepted inputs are queued for the movement tick;
/// this reducer moves nothing, and nothing it writes is visible to a client.
/// `last_applied_seq` advances when the tick consumes the input.
#[reducer]
pub fn submit_inputs(ctx: &ReducerContext, epoch: u32, inputs: Vec<InputSample>) {
    let Some(p) = ctx.db.player().owner_identity().find(ctx.sender()) else {
        return;
    };
    // §4.4: only the active session may act.
    if p.session.is_none() || p.session != ctx.connection_id() {
        return;
    }
    // M7 D5: corpses don't move — dropped silently like any stale input.
    if !p.alive {
        return;
    }
    queue_inputs(ctx, p.entity_id, p.epoch, epoch, inputs, false);
}

/// Queues what is new of `inputs`, which are of the epoch `sent`. Of the others than those
/// `brought` by a `take_over` only the newest [`MAX_QUEUE_DEPTH`] stay.
fn queue_inputs(
    ctx: &ReducerContext,
    entity_id: u64,
    epoch: u32,
    sent: u32,
    inputs: Vec<InputSample>,
    brought: bool,
) {
    let mut queued: Vec<PendingInput> = ctx
        .db
        .pending_input()
        .entity_id()
        .filter(entity_id)
        .collect();
    queued.sort_by_key(|i| i.seq);
    let mut last_seen = match queued.last() {
        Some(newest) => newest.seq,
        None => ctx
            .db
            .own_player()
            .entity_id()
            .find(entity_id)
            .map_or(0, |own| own.last_applied_seq),
    };
    let mut accepted = inputs;
    accepted.retain(|i| {
        let finite = [i.move_x, i.move_y, i.yaw].iter().all(|v| v.is_finite());
        let accept = finite && accept_input(epoch, last_seen, sent, i.seq);
        if accept {
            last_seen = i.seq;
        }
        accept
    });
    // Depth cap: drop oldest — reconciliation snaps the client past the gap.
    queued.retain(|i| !i.brought);
    let excess = match brought {
        true => 0,
        false => (queued.len() + accepted.len()).saturating_sub(MAX_QUEUE_DEPTH),
    };
    for stale in queued.iter().take(excess) {
        ctx.db.pending_input().id().delete(stale.id);
    }
    for i in accepted
        .into_iter()
        .skip(excess.saturating_sub(queued.len()))
    {
        ctx.db.pending_input().insert(PendingInput {
            id: 0, // auto_inc
            entity_id,
            seq: i.seq,
            move_x: i.move_x,
            move_y: i.move_y,
            yaw: i.yaw,
            sprint: i.sprint,
            jump: i.jump,
            brought,
        });
    }
}

/// Dev/test reducer (unauthenticated like `despawn_npc`): teleports the
/// caller's player. Lets acceptance tests cross cell borders
/// deterministically without simulating walks. Into a neighbour it is a handoff, for which the
/// border has to be open to the caller as for somebody who walks. Farther away it goes by way
/// of the zones between, one call for each.
#[reducer]
pub fn dev_teleport(ctx: &ReducerContext, x: f32, y: f32, z: f32) -> Result<(), String> {
    let p = ctx
        .db
        .player()
        .owner_identity()
        .find(ctx.sender())
        .ok_or("no player for caller")?;
    if handoff::in_transit(ctx, ctx.sender()) {
        return Err("you are on your way to another zone".into());
    }
    let (entity_id, who) = (p.entity_id, Who::player(&p));
    let own = ctx.db.own_player().entity_id().find(entity_id);
    let mut own = own.ok_or("own row missing")?;
    if ![x, y, z].iter().all(|v| v.is_finite()) {
        return Err("non-finite position".into());
    }
    (own.x, own.y, own.z) = (x, y, z);
    (own.vx, own.vy, own.vz) = (0.0, 0.0, 0.0);
    // M6: stale queued intent must not walk the player away from the target;
    // grounding is re-established by the next movement tick. The ack stays
    // (the session did not restart), so the numbers dropped here count as new.
    own.grounded = false;
    let (now, yaw) = (now_micros(ctx), own.yaw);
    let to = Vec3::new(x, y, z);
    // A place that is as far outside as one may stand is still here.
    if let Some(borders) = Borders::now(ctx).filter(|b| b.place.outside(to) > HANDOFF_AT_M) {
        let cell = cell_id_from_position(x, y);
        let zones = ctx.db.zone();
        let there = zones.iter().find(|zone| zone.cells.contains(&cell));
        let zone = there.ok_or("no zone is there")?.zone_id;
        let walls = borders.walls_for(ctx, entity_id, to);
        let to = handoff::way_to(ctx, zone, &p, &walls, now);
        let to = to.ok_or_else(|| format!("the border to zone {zone} is closed to this player"))?;
        handoff::let_go(ctx, p, own, &to, now);
        return Ok(());
    }
    write_motion(ctx, p, own, now);
    write_coarse(ctx, who, to, now);
    stop_and_settle(ctx, entity_id, yaw);
    Ok(())
}

/// Plan D5: the client completes the NTP-style sample with the time of this call. The row
/// is for clients from before M17.3: two of one login would read each other's.
#[reducer]
pub fn ping(ctx: &ReducerContext, nonce: u64) -> Result<(), String> {
    let row = PingResult {
        identity: ctx.sender(),
        nonce,
        server_time_micros: now_micros(ctx),
    };
    if ctx.db.ping_result().identity().find(ctx.sender()).is_some() {
        ctx.db.ping_result().identity().update(row);
    } else {
        ctx.db.ping_result().insert(row);
    }
    Ok(())
}

/// Contract §3.1: tombstone upsert + row delete in one transaction — both or
/// neither. Dev/test reducer (unauthenticated on purpose): lets the CLI and
/// acceptance tests exercise destroyed-vs-out-of-scope classification.
#[reducer]
pub fn despawn_npc(ctx: &ReducerContext, entity_id: u64) -> Result<(), String> {
    let npc = ctx
        .db
        .npc()
        .entity_id()
        .find(entity_id)
        .ok_or("no such npc")?;
    remove_npc(ctx, &npc);
    Ok(())
}

fn remove_npc(ctx: &ReducerContext, npc: &Npc) {
    upsert_tombstone(ctx, npc.entity_id, npc.generation, now_micros(ctx));
    ctx.db.npc().entity_id().delete(npc.entity_id);
    ctx.db.entity_coarse().entity_id().delete(npc.entity_id);
}

/// Whose coarse row it is.
#[derive(Clone, Copy)]
struct Who {
    entity_id: u64,
    generation: u32,
    /// [`NPC`] for one.
    character_id: u64,
    handoffs: u32,
}

impl Who {
    fn player(p: &Player) -> Self {
        Self {
            entity_id: p.entity_id,
            generation: p.generation,
            character_id: p.character_id,
            handoffs: p.handoffs,
        }
    }

    fn npc(entity_id: u64, generation: u32) -> Self {
        Self {
            entity_id,
            generation,
            character_id: NPC,
            handoffs: 0,
        }
    }
}

/// Unconditional coarse upsert — spawn/teleport/respawn sites, where the
/// row must reflect the new position (or generation) immediately.
fn write_coarse(ctx: &ReducerContext, who: Who, at: Vec3, now: i64) {
    let entity_id = who.entity_id;
    let row = EntityCoarse {
        entity_id,
        generation: who.generation,
        character_id: who.character_id,
        handoffs: who.handoffs,
        cell_id: cell_id_from_position(at.x, at.y),
        x: at.x,
        y: at.y,
        z: at.z,
        updated_micros: now,
    };
    if ctx.db.entity_coarse().entity_id().find(entity_id).is_some() {
        ctx.db.entity_coarse().entity_id().update(row);
    } else {
        ctx.db.entity_coarse().insert(row);
    }
}

/// Movement-path coarse upsert under the D3 write policy: cell change or
/// ≥ `COARSE_MOVE_M` moved, hard-capped at one write per entity per second.
/// Returns whether a row was written (D4 metrics).
fn maybe_coarse(ctx: &ReducerContext, who: Who, at: Vec3, now: i64) -> bool {
    let Some(c) = ctx.db.entity_coarse().entity_id().find(who.entity_id) else {
        write_coarse(ctx, who, at, now);
        return true;
    };
    if now - c.updated_micros < COARSE_MIN_INTERVAL_MICROS {
        return false;
    }
    let moved2 = at.distance_squared(Vec3::new(c.x, c.y, c.z));
    if c.cell_id == cell_id_from_position(at.x, at.y) && moved2 < COARSE_MOVE_M * COARSE_MOVE_M {
        return false;
    }
    write_coarse(ctx, who, at, now);
    true
}

/// Nobody steps this player from now on, so their far row must not name the cell before.
fn stays_there(ctx: &ReducerContext, entity_id: u64) {
    let far = ctx.db.entity_coarse().entity_id().find(entity_id);
    let player = ctx.db.player().entity_id().find(entity_id);
    let own = ctx.db.own_player().entity_id().find(entity_id);
    if let (Some(far), Some(p), Some(own)) = (far, player, own) {
        if far.cell_id != cell_id_from_position(own.x, own.y) {
            write_coarse(ctx, Who::player(&p), own.pos(), now_micros(ctx));
        }
    }
}

/// M8 D4: cumulative counters of players stepped and rows written, for the load harness.
/// Written only on change, so an idle population costs zero metric writes.
fn bump_metrics(
    ctx: &ReducerContext,
    players_stepped: u64,
    npc: u64,
    projectile: u64,
    coarse: u64,
) {
    if players_stepped + npc + projectile + coarse == 0 {
        return;
    }
    match ctx.db.metrics().id().find(0) {
        Some(mut m) => {
            m.players_stepped += players_stepped;
            m.npc_rows_written += npc;
            m.projectile_rows_written += projectile;
            m.coarse_rows_written += coarse;
            ctx.db.metrics().id().update(m);
        }
        None => {
            ctx.db.metrics().insert(Metrics {
                id: 0,
                players_stepped,
                npc_rows_written: npc,
                projectile_rows_written: projectile,
                coarse_rows_written: coarse,
            });
        }
    }
}

fn upsert_tombstone(ctx: &ReducerContext, entity_id: u64, generation: u32, now: i64) {
    let ts = Tombstone {
        entity_id,
        generation,
        despawned_at_micros: now,
    };
    if ctx.db.tombstone().entity_id().find(entity_id).is_some() {
        ctx.db.tombstone().entity_id().update(ts);
    } else {
        ctx.db.tombstone().insert(ts);
    }
}

/// Dev/test reducer (unauthenticated like `despawn_npc`): direct damage to
/// any entity, so death/respawn is testable without a combat rotation.
#[reducer]
pub fn dev_damage(ctx: &ReducerContext, entity_id: u64, amount: f32) -> Result<(), String> {
    if !amount.is_finite() {
        return Err("non-finite amount".into());
    }
    let player = ctx.db.player().entity_id().find(entity_id);
    if player.is_some_and(|p| handoff::in_transit(ctx, p.owner_identity)) {
        return Err("they are on their way to another zone".into());
    }
    damage_entity(ctx, entity_id, amount, now_micros(ctx));
    Ok(())
}

// ---------------------------------------------------------------------------
// Combat (M7 D3)
// ---------------------------------------------------------------------------

/// Combat-relevant view of a target row (player or NPC) plus its position.
struct ResolvedTarget {
    view: TargetView,
    pos: Vec3,
}

fn resolve_target(ctx: &ReducerContext, entity_id: u64) -> Option<ResolvedTarget> {
    if let Some(p) = ctx.db.player().entity_id().find(entity_id) {
        let own = ctx.db.own_player().entity_id().find(entity_id)?;
        return Some(ResolvedTarget {
            view: TargetView {
                entity_id,
                alive: p.alive,
                connected: p.session.is_some(),
            },
            pos: own.pos(),
        });
    }
    ctx.db
        .npc()
        .entity_id()
        .find(entity_id)
        .map(|n| ResolvedTarget {
            view: TargetView {
                entity_id,
                alive: n.alive,
                connected: true,
            },
            pos: Vec3::new(n.x, n.y, n.z),
        })
}

fn eye(capsule_center: Vec3) -> Vec3 {
    capsule_center + Vec3::Z * combat::EYE_OFFSET_M
}

/// Eye-to-eye world LoS (plan D3: world blocks, entities don't).
fn line_of_sight(store: &ChunkStore, from: Vec3, to: Vec3) -> bool {
    let delta = eye(to) - eye(from);
    let dist = delta.length();
    dist <= f32::EPSILON || store.raycast(eye(from), delta / dist, dist).is_none()
}

fn upsert_cooldown(ctx: &ReducerContext, entity_id: u64, ability: &Ability, now: i64) {
    if ability.cooldown_secs <= 0.0 {
        return; // GCD-limited only
    }
    let row = AbilityCooldown {
        key: combat::cooldown_key(entity_id, AbilityId(ability.id)),
        entity_id,
        ability_id: ability.id,
        started_at_micros: now,
        ready_at_micros: now + combat::micros(ability.cooldown_secs) as i64,
    };
    if ctx.db.ability_cooldown().key().find(row.key).is_some() {
        ctx.db.ability_cooldown().key().update(row);
    } else {
        ctx.db.ability_cooldown().insert(row);
    }
}

fn upsert_active_cast(ctx: &ReducerContext, row: ActiveCast) {
    if ctx
        .db
        .active_cast()
        .entity_id()
        .find(row.entity_id)
        .is_some()
    {
        ctx.db.active_cast().entity_id().update(row); // new cast replaces
    } else {
        ctx.db.active_cast().insert(row);
    }
}

/// Subtract hp on whichever row carries the target. hp 0 is the death
/// transition (plan D5): the row stays, inert, tombstoned under the current
/// generation (remote proxies destroy through the M5 evidence path); respawn
/// is scheduled via `respawn_at_micros`.
fn damage_entity(ctx: &ReducerContext, entity_id: u64, amount: f32, now: i64) {
    if let Some(mut p) = ctx.db.player().entity_id().find(entity_id) {
        if !p.alive {
            return;
        }
        p.hp = (p.hp - amount).max(0.0);
        if p.hp <= 0.0 {
            p.alive = false;
            p.respawn_at_micros = now + combat::micros(combat::RESPAWN_SECS) as i64;
            upsert_tombstone(ctx, entity_id, p.generation, now);
            if let Some(mut own) = ctx.db.own_player().entity_id().find(entity_id) {
                (own.vx, own.vy, own.vz) = (0.0, 0.0, 0.0);
                stop_and_settle(ctx, entity_id, own.yaw);
                ctx.db.own_player().entity_id().update(own);
            }
            ctx.db.active_cast().entity_id().delete(entity_id);
            // M8 D3: far observers see the corpse vanish.
            ctx.db.entity_coarse().entity_id().delete(entity_id);
        }
        ctx.db.player().entity_id().update(p);
    } else if let Some(mut n) = ctx.db.npc().entity_id().find(entity_id) {
        if !n.alive {
            return;
        }
        n.hp = (n.hp - amount).max(0.0);
        n.last_update_micros = now;
        if n.hp <= 0.0 {
            n.alive = false;
            n.respawn_at_micros = now + combat::micros(combat::RESPAWN_SECS) as i64;
            upsert_tombstone(ctx, entity_id, n.generation, now);
            ctx.db.entity_coarse().entity_id().delete(entity_id);
        }
        ctx.db.npc().entity_id().update(n);
    }
}

/// Plan D5: teleport to spawn, full restore, `generation += 1` (every remote
/// client destroy-and-respawns the proxy via the tested generation-replace
/// path) and `epoch += 1` (the own client restarts prediction exactly like a
/// reconnect).
fn respawn_player(ctx: &ReducerContext, mut p: Player, now: i64) {
    let own = ctx.db.own_player().entity_id().find(p.entity_id);
    let Some((mut own, zone)) = own.zip(this_zone(ctx)) else {
        return;
    };
    let at = zone.spawn();
    (own.x, own.y, own.z) = at.into();
    (own.vx, own.vy, own.vz) = (0.0, 0.0, 0.0);
    own.grounded = false;
    own.last_applied_seq = 0;
    own.mana = own.mana_max;
    own.gcd_until_micros = 0;
    p.hp = p.hp_max;
    p.alive = true;
    p.respawn_at_micros = 0;
    p.generation += 1;
    p.epoch += 1;
    p.cell_id = cell_id_from_position(at.x, at.y);
    let (entity_id, who, yaw) = (p.entity_id, Who::player(&p), own.yaw);
    let p = ctx.db.player().entity_id().update(p);
    write_motion(ctx, p, own, now);
    write_coarse(ctx, who, at, now);
    stop_and_settle(ctx, entity_id, yaw);
}

/// The numbers that an ability has now, and what it does. `None` if it is taken away.
fn ability_now(ctx: &ReducerContext, id: u16) -> Option<(Ability, AbilityKind)> {
    let row = ctx.db.ability().id().find(id)?;
    Some((row, combat::ability(AbilityId(id))?.kind))
}

fn cast_err(e: combat::CastError) -> String {
    format!("cast rejected: {e:?}")
}

/// Melee/bolt hit re-check through `hitscan` with the target as the single
/// candidate — the world can still block the hit even after eye-to-eye LoS.
fn hits_target(
    cfg: &MotionConfig,
    store: &ChunkStore,
    caster_pos: Vec3,
    target: &ResolvedTarget,
) -> bool {
    let mut bp = Broadphase::new();
    bp.insert(target.view.entity_id, target.pos);
    let origin = eye(caster_pos);
    let dir = eye(target.pos) - origin;
    let max_dist = dir.length() + cfg.capsule_half_seg + cfg.capsule_radius;
    matches!(
        hitscan(cfg, store, &bp, origin, dir, max_dist),
        Some(h) if h.kind == (HitKind::Entity { entity_id: target.view.entity_id })
    )
}

/// M7 D3: server-authoritative cast entry. Validation chain (first failure
/// aborts the transaction — the failure IS the rejection, no partial state):
/// session → alive/GCD/cooldown/mana → target legality → range → LoS.
/// Instant kinds resolve here; cast kinds insert `ActiveCast` + start the
/// GCD and commit mana/cooldown at completion (`move_tick`).
#[reducer]
pub fn cast_ability(
    ctx: &ReducerContext,
    ability_id: u16,
    target_entity_id: u64,
) -> Result<(), String> {
    let caster = ctx
        .db
        .player()
        .owner_identity()
        .find(ctx.sender())
        .ok_or("no player for caller")?;
    // §4.4: only the active session may act.
    if caster.session.is_none() || caster.session != ctx.connection_id() {
        return Err("not the active session".into());
    }
    let store = collision_store(ctx).ok_or("collision unavailable")?;
    let own = ctx.db.own_player().entity_id().find(caster.entity_id);
    let mut own = own.ok_or("own row missing")?;
    let now = now_micros(ctx);
    let (ability, kind) = ability_now(ctx, ability_id).ok_or("no such ability")?;
    let ready_at = ctx
        .db
        .ability_cooldown()
        .key()
        .find(combat::cooldown_key(
            caster.entity_id,
            AbilityId(ability_id),
        ))
        .map_or(0, |c| c.ready_at_micros);
    combat::can_cast(
        ability.mana_cost,
        now.max(0) as u64,
        own.gcd_until_micros.max(0) as u64,
        ready_at.max(0) as u64,
        own.mana,
        caster.alive,
    )
    .map_err(cast_err)?;

    let target = if target_entity_id == 0 {
        None
    } else {
        Some(
            resolve_target(ctx, target_entity_id)
                .ok_or(cast_err(combat::CastError::TargetNotFound))?,
        )
    };
    combat::target_legal(kind, caster.entity_id, target.as_ref().map(|t| &t.view))
        .map_err(cast_err)?;

    let caster_pos = own.pos();
    if kind.hostile_targeted() {
        let t = target.as_ref().expect("target_legal enforced presence");
        if caster_pos.distance(t.pos) > ability.range_m {
            return Err(cast_err(combat::CastError::OutOfRange));
        }
        if !line_of_sight(&store, caster_pos, t.pos) {
            return Err(cast_err(combat::CastError::NoLineOfSight));
        }
    }

    own.gcd_until_micros = now + combat::micros(combat::GCD_SECS) as i64;

    if ability.cast_secs > 0.0 {
        upsert_active_cast(
            ctx,
            ActiveCast {
                entity_id: caster.entity_id,
                ability_id,
                target_entity_id,
                cell_id: caster.cell_id,
                start_micros: now,
                finish_micros: now + combat::micros(ability.cast_secs) as i64,
            },
        );
        ctx.db.own_player().entity_id().update(own);
        return Ok(());
    }

    // Instant kinds: all remaining validation happens before any row write.
    match kind {
        AbilityKind::Strike => {
            let t = target.as_ref().expect("target_legal enforced presence");
            if !hits_target(&MotionConfig::default(), &store, caster_pos, t) {
                return Err(cast_err(combat::CastError::NoLineOfSight));
            }
            own.mana -= ability.mana_cost;
            upsert_cooldown(ctx, caster.entity_id, &ability, now);
            ctx.db.own_player().entity_id().update(own);
            damage_entity(ctx, t.view.entity_id, ability.amount, now);
        }
        AbilityKind::NovaAoe => {
            // A broadphase over live players + NPCs (caster excluded —
            // nothing hits itself), then a true radius filter.
            let bp = live_targets(ctx);
            own.mana -= ability.mana_cost;
            upsert_cooldown(ctx, caster.entity_id, &ability, now);
            ctx.db.own_player().entity_id().update(own);
            let candidates = bp.aoe_candidates(caster_pos, ability.range_m).into_iter();
            for id in candidates.filter(|id| *id != caster.entity_id) {
                if let Some(t) = resolve_target(ctx, id) {
                    if caster_pos.distance(t.pos) <= ability.range_m {
                        damage_entity(ctx, id, ability.amount, now);
                    }
                }
            }
        }
        AbilityKind::Projectile | AbilityKind::Heal => unreachable!("cast kinds handled above"),
    }
    Ok(())
}

/// Cast completion (plan D3): runs from `move_tick` AFTER movement/interrupt
/// consumption. Re-validates what can have changed mid-cast, the ability too; failures fizzle
/// silently (a scheduled transaction must not abort per cast) — mana and
/// cooldown only commit on success.
fn complete_cast(
    ctx: &ReducerContext,
    cfg: &MotionConfig,
    store: &ChunkStore,
    cast: &ActiveCast,
    now: i64,
) {
    let Some((ability, kind)) = ability_now(ctx, cast.ability_id) else {
        return;
    };
    let Some(mut caster) = ctx.db.player().entity_id().find(cast.entity_id) else {
        return;
    };
    let Some(mut own) = ctx.db.own_player().entity_id().find(cast.entity_id) else {
        return;
    };
    if !caster.alive || caster.session.is_none() || own.mana < ability.mana_cost {
        return;
    }
    let caster_pos = own.pos();
    match kind {
        AbilityKind::Heal => {
            own.mana -= ability.mana_cost;
            ctx.db.own_player().entity_id().update(own);
            caster.hp = (caster.hp + ability.amount).min(caster.hp_max);
            upsert_cooldown(ctx, cast.entity_id, &ability, now);
            ctx.db.player().entity_id().update(caster);
        }
        AbilityKind::Projectile => {
            let Some(t) = resolve_target(ctx, cast.target_entity_id) else {
                return;
            };
            if !t.view.alive
                || !t.view.connected
                || caster_pos.distance(t.pos) > ability.range_m
                || !line_of_sight(store, caster_pos, t.pos)
            {
                return;
            }
            own.mana -= ability.mana_cost;
            ctx.db.own_player().entity_id().update(own);
            upsert_cooldown(ctx, cast.entity_id, &ability, now);
            let cell_id = caster.cell_id;
            let origin = eye(caster_pos);
            let speed = ability.projectile_speed_mps;
            let vel = launch(origin, eye(t.pos), speed, cfg.gravity);
            ctx.db.projectile().insert(Projectile {
                entity_id: alloc_entity_id(ctx),
                caster_entity_id: cast.entity_id,
                ability_id: cast.ability_id,
                x: origin.x,
                y: origin.y,
                z: origin.z,
                vx: vel.x,
                vy: vel.y,
                vz: vel.z,
                cell_id,
                spawned_at_micros: now,
                last_update_micros: now,
            });
        }
        AbilityKind::Strike | AbilityKind::NovaAoe => {} // instant; never queued
    }
}

// ---------------------------------------------------------------------------
// Scheduled tick
// ---------------------------------------------------------------------------

#[reducer]
pub fn tick(ctx: &ReducerContext, _timer: TickTimer) -> Result<(), String> {
    if ctx.sender() != ctx.database_identity() {
        return Err("tick may only be invoked by the scheduler".into());
    }
    let now = now_micros(ctx);

    let mut clock = ctx.db.clock().id().find(0).ok_or("clock row missing")?;
    // Measured, not nominal: scheduled ticks can run late and fixed ×0.1
    // regen would silently lose that time.
    let elapsed_secs = ((now - clock.server_time_micros).max(0) as f32) / 1_000_000.0;
    clock.tick += 1;
    clock.server_time_micros = now;
    let tick = clock.tick;
    ctx.db.clock().id().update(clock);

    // M7 D3: mana regen for live players; expired-cooldown GC.
    for held in ctx.db.held_intent().iter() {
        let id = held.entity_id;
        let own = ctx.db.own_player().entity_id().find(id);
        let Some(mut own) = own.filter(|own| own.mana < own.mana_max) else {
            continue;
        };
        if ctx
            .db
            .player()
            .entity_id()
            .find(id)
            .is_some_and(|p| p.alive)
        {
            own.mana = (own.mana + combat::MANA_REGEN_PER_SEC * elapsed_secs).min(own.mana_max);
            ctx.db.own_player().entity_id().update(own);
        }
    }
    let expired_cd: Vec<u64> = ctx
        .db
        .ability_cooldown()
        .iter()
        .filter(|c| c.ready_at_micros <= now)
        .map(|c| c.key)
        .collect();
    for key in expired_cd {
        ctx.db.ability_cooldown().key().delete(key);
    }

    // Tombstone GC (contract §3.1).
    let horizon = now - (TOMBSTONE_TTL_SECS as i64) * 1_000_000;
    let expired: Vec<u64> = ctx
        .db
        .tombstone()
        .iter()
        .filter(|t| t.despawned_at_micros < horizon)
        .map(|t| t.entity_id)
        .collect();
    for id in expired {
        ctx.db.tombstone().entity_id().delete(id);
    }

    let zone = this_zone(ctx).filter(|_| collision_store(ctx).is_some());
    let Some(zone) = zone else {
        return Ok(()); // nothing moves
    };
    handoff::tick(ctx, &zone, tick, now);
    let spawn = zone.spawn();
    // NPC wander: deterministic bounded walk around the spawn point.
    // Seeding here (not in `init`) is idempotent across incremental
    // publishes of an already-initialized database.
    let npcs: Vec<Npc> = ctx.db.npc().iter().collect();
    if npcs.is_empty() {
        seed_npcs(ctx, spawn, now);
    } else {
        let dt = TICK_INTERVAL_MS as f32 / 1000.0;
        let mut npc_writes = 0u64;
        let mut coarse_writes = 0u64;
        for mut n in npcs {
            if !n.alive {
                if now >= n.respawn_at_micros {
                    // In-place respawn (the wander disc is the anchor);
                    // fresh generation so clients destroy-and-respawn.
                    n.z = spawn.z;
                    n.hp = n.hp_max;
                    n.alive = true;
                    n.respawn_at_micros = 0;
                    n.generation += 1;
                    n.last_update_micros = now;
                    let at = Vec3::new(n.x, n.y, n.z);
                    write_coarse(ctx, Who::npc(n.entity_id, n.generation), at, now);
                    ctx.db.npc().entity_id().update(n);
                }
                continue;
            }
            // Per-entity heading drift; steer home outside the radius.
            let before = (n.x, n.y, n.yaw);
            n.yaw += dt * (0.3 + 0.15 * ((n.entity_id % 5) as f32));
            let dx = n.x - spawn.x;
            let dy = n.y - spawn.y;
            if dx * dx + dy * dy > NPC_WANDER_RADIUS * NPC_WANDER_RADIUS {
                n.yaw = (-dy).atan2(-dx);
            }
            n.yaw = n.yaw.rem_euclid(std::f32::consts::TAU);
            n.x += n.yaw.cos() * NPC_SPEED_MPS * dt;
            n.y += n.yaw.sin() * NPC_SPEED_MPS * dt;
            // M8 D4: changed-only guard (insurance — wander moves every
            // tick today, so NPC write load is activity-bound by design).
            if (n.x, n.y, n.yaw) == before {
                continue;
            }
            n.cell_id = cell_id_from_position(n.x, n.y);
            n.last_update_micros = now;
            let at = Vec3::new(n.x, n.y, n.z);
            if maybe_coarse(ctx, Who::npc(n.entity_id, n.generation), at, now) {
                coarse_writes += 1;
            }
            ctx.db.npc().entity_id().update(n);
            npc_writes += 1;
        }
        bump_metrics(ctx, 0, npc_writes, 0, coarse_writes);
    }
    Ok(())
}

/// Movement authority (M6 D3): one transaction per 50 ms tick. Per player
/// with a live session: pop queued inputs in seq order (bounded), one
/// `motion::step` per input; empty queue runs a held/zero intent step so
/// gravity always integrates, unless the player stands still. One write of
/// `own_player` carries the complete atomic ack `(last_applied_seq, pos, vel,
/// yaw, grounded)`, and one of `player_pos` tells the others.
#[reducer]
pub fn move_tick(ctx: &ReducerContext, _timer: MoveTimer) -> Result<(), String> {
    if ctx.sender() != ctx.database_identity() {
        return Err("move_tick may only be invoked by the scheduler".into());
    }
    check_online_list(ctx);
    // The whole body; `cargo xtask server-gate` reads the durations from the
    // module log and counts them as the simulation rate. A server without
    // players must not fill its log, and a stopwatch cannot be cancelled, so it
    // is asked first whether anybody is online.
    let _watch = (ctx.db.held_intent().count() > 0)
        .then(|| spacetimedb::log_stopwatch::LogStopwatch::new("move_tick"));
    let Some(store) = collision_store(ctx) else {
        return Ok(()); // nothing moves; never panic per tick
    };
    let store = &*store;
    let cfg = MotionConfig::default();
    let now = now_micros(ctx);

    // Both tables once, not per player: a call into the database is not free.
    let mut inputs: Vec<PendingInput> = ctx.db.pending_input().iter().collect();
    inputs.sort_by_key(|i| (i.entity_id, i.seq));
    let online: Vec<HeldIntent> = ctx.db.held_intent().iter().collect();
    let borders = (!online.is_empty()).then(|| Borders::now(ctx)).flatten();
    let waits_for_inputs = handoff::waits_for_inputs(ctx);
    let mut players_stepped = 0u64;
    let mut projectile_writes = 0u64;
    let mut coarse_writes = 0u64;
    for held in online {
        let Some(p) = ctx.db.player().entity_id().find(held.entity_id) else {
            continue;
        };
        // M7 D5: dead rows are inert (no gravity for corpses) until the
        // respawn timer fires.
        if !p.alive {
            if now >= p.respawn_at_micros {
                respawn_player(ctx, p, now);
            }
            continue;
        }
        let Some(mut own) = ctx.db.own_player().entity_id().find(held.entity_id) else {
            continue;
        };
        let mut state = MotionState {
            pos: own.pos(),
            vel: Vec3::new(own.vx, own.vy, own.vz),
            yaw: own.yaw,
            grounded: own.grounded,
            ground_ref: None,
        };
        let before = (state, own.last_applied_seq);

        let first = inputs.partition_point(|i| i.entity_id < p.entity_id);
        let queued = inputs[first..].iter().take(MAX_STEPS_PER_TICK);
        let consumed = queued.take_while(|i| i.entity_id == p.entity_id).count();
        let queued = &inputs[first..first + consumed];
        // Standing still, by the rule of the client's prediction. The world
        // does not move either, so there is nothing to step. Whoever just came
        // online or was put here has ticks to settle first.
        let borders = borders.as_ref();
        let crossing = |at| borders.and_then(|b| b.place.crossing(at));
        let rests = queued.is_empty() && held.grace_ticks == 0;
        if rests && own.grounded && state.vel == Vec3::ZERO && crossing(state.pos).is_none() {
            // Their last steps may have been less than a second after the last far row, which
            // then names the cell before. Each player has a look at that about once a second.
            let tick = now as u64 / (MOVE_TICK_MS * 1000);
            if (tick + p.entity_id).is_multiple_of(MOVE_TICKS_PER_SECOND)
                && maybe_coarse(ctx, Who::player(&p), state.pos, now)
            {
                coarse_writes += 1;
            }
            continue;
        }
        // M7 D3: movement interrupts casting — any consumed input with real
        // intent cancels, BEFORE due casts resolve below (cancel wins the
        // same-tick tie by construction).
        if queued
            .iter()
            .any(|i| i.jump || i.move_x != 0.0 || i.move_y != 0.0)
        {
            ctx.db.active_cast().entity_id().delete(p.entity_id);
        }
        let walls = borders.map(|b| b.walls_for(ctx, p.entity_id, state.pos));
        let hold = |from: Vec3, to: Vec3| match &walls {
            Some(walls) => walls.hold(from, to),
            None => to,
        };
        for input in queued {
            let intent = MoveIntent {
                move_dir: [input.move_x, input.move_y],
                yaw: input.yaw,
                sprint: input.sprint,
                jump: input.jump,
            };
            state = motion::step_within(&cfg, &state, &intent, store, hold);
            own.last_applied_seq = input.seq;
            ctx.db.pending_input().id().delete(input.id);
        }

        let mut intent = held.clone();
        if let Some(last) = queued.last() {
            intent = HeldIntent {
                entity_id: p.entity_id,
                move_x: last.move_x,
                move_y: last.move_y,
                yaw: last.yaw,
                sprint: last.sprint,
                grace_ticks: HELD_INTENT_GRACE_TICKS,
            };
        } else {
            // No input this tick: held intent inside the grace window, else
            // zero move. Advances no seq; gravity always integrates.
            let mut step = MoveIntent {
                yaw: state.yaw,
                ..MoveIntent::IDLE
            };
            if intent.grace_ticks > 0 {
                intent.grace_ticks -= 1;
                step.move_dir = [intent.move_x, intent.move_y];
                step.yaw = intent.yaw;
                step.sprint = intent.sprint;
            }
            state = motion::step_within(&cfg, &state, &step, store, hold);
        }
        if intent != held {
            ctx.db.held_intent().entity_id().update(intent);
        }
        if waits_for_inputs && !queued.is_empty() {
            handoff::input_applied(ctx, p.entity_id);
        }

        let (pos, vel) = (state.pos, state.vel);
        (own.x, own.y, own.z) = (pos.x, pos.y, pos.z);
        (own.vx, own.vy, own.vz) = (vel.x, vel.y, vel.z);
        own.yaw = state.yaw;
        own.grounded = state.grounded;
        // Also of somebody who stands there since a handoff was rolled back.
        let to = crossing(pos);
        if let Some(to) = to
            .zip(walls.as_ref())
            .and_then(|(zone, walls)| handoff::way_to(ctx, zone, &p, walls, now))
        {
            handoff::let_go(ctx, p, own, &to, now);
            players_stepped += 1;
            continue;
        }
        if (state, own.last_applied_seq) != before {
            if maybe_coarse(ctx, Who::player(&p), pos, now) {
                coarse_writes += 1;
            }
            write_motion(ctx, p, own, now);
            players_stepped += 1;
        }
    }

    // M7 D4: step in-flight projectiles against one shared broadphase of
    // live targets. Runs before due-cast completion, so fresh spawns take
    // their first step next tick (never in their spawn transaction).
    let projectiles: Vec<Projectile> = ctx.db.projectile().iter().collect();
    if !projectiles.is_empty() {
        let bp = live_targets(ctx);
        let lifetime = combat::micros(combat::PROJECTILE_LIFETIME_SECS) as i64;
        // Caster transparency window: the bolt spawns at the caster's eye,
        // inside their own capsule — it goes through them for two ticks.
        let grace = 2 * (MOVE_TICK_MS as i64) * 1000;
        for mut row in projectiles {
            if now - row.spawned_at_micros >= lifetime {
                ctx.db.projectile().entity_id().delete(row.entity_id);
                continue;
            }
            let dt = ((now - row.last_update_micros).max(0) as f32) / 1_000_000.0;
            let sim = SimProjectile {
                pos: Vec3::new(row.x, row.y, row.z),
                vel: Vec3::new(row.vx, row.vy, row.vz),
            };
            let is_new = now - row.spawned_at_micros < grace;
            let caster = is_new.then_some(row.caster_entity_id);
            let flying = match projectile_step(&cfg, store, &bp, caster, sim, cfg.gravity, dt) {
                SweepOutcome::Hit(hit) => match hit.kind {
                    HitKind::Entity { entity_id } => {
                        if let Some((ability, _)) = ability_now(ctx, row.ability_id) {
                            damage_entity(ctx, entity_id, ability.amount, now);
                        }
                        None
                    }
                    HitKind::World { .. } => None,
                },
                SweepOutcome::Flying(p) => Some(p),
            };
            match flying {
                Some(p) => {
                    row.x = p.pos.x;
                    row.y = p.pos.y;
                    row.z = p.pos.z;
                    row.vx = p.vel.x;
                    row.vy = p.vel.y;
                    row.vz = p.vel.z;
                    row.cell_id = cell_id_from_position(p.pos.x, p.pos.y);
                    row.last_update_micros = now;
                    ctx.db.projectile().entity_id().update(row);
                    projectile_writes += 1;
                }
                None => {
                    ctx.db.projectile().entity_id().delete(row.entity_id);
                }
            }
        }
    }

    // M7 D3: due casts resolve after movement consumption (normative order).
    let due: Vec<ActiveCast> = ctx
        .db
        .active_cast()
        .iter()
        .filter(|c| c.finish_micros <= now)
        .collect();
    for cast in due {
        ctx.db.active_cast().entity_id().delete(cast.entity_id);
        complete_cast(ctx, &cfg, store, &cast, now);
    }
    bump_metrics(ctx, players_stepped, 0, projectile_writes, coarse_writes);
    Ok(())
}

fn seed_npcs(ctx: &ReducerContext, spawn: Vec3, now: i64) {
    for i in 0..NPC_SEED_COUNT {
        let angle = (i as f32) * std::f32::consts::TAU / NPC_SEED_COUNT as f32;
        let at = spawn + Vec3::new(angle.cos(), angle.sin(), 0.0) * 4.0;
        let entity_id = alloc_entity_id(ctx);
        write_coarse(ctx, Who::npc(entity_id, 1), at, now);
        ctx.db.npc().insert(Npc {
            entity_id,
            generation: 1,
            x: at.x,
            y: at.y,
            z: at.z,
            yaw: angle,
            hp: NPC_HP_MAX,
            hp_max: NPC_HP_MAX,
            alive: true,
            respawn_at_micros: 0,
            cell_id: cell_id_from_position(at.x, at.y),
            kind: 0,
            last_update_micros: now,
        });
    }
}

// ---------------------------------------------------------------------------
// Parity harness (M6 D5)
// ---------------------------------------------------------------------------

/// Result of one `run_parity_trace` call, read by the native test harness
/// (public so the harness can subscribe). One row per trace id, overwritten
/// on re-run.
#[table(accessor = parity_result, public)]
pub struct ParityResult {
    #[primary_key]
    trace_id: String,
    steps: u32,
    end_x: f32,
    end_y: f32,
    end_z: f32,
    /// Order-sensitive hash over per-step positions (defined in package 5).
    state_hash: u64,
}

/// Dev/test reducer (M6 D5): replays a named embedded motion trace against
/// the collision in use — actual-WASM parity. `replay` errors (which fail
/// the reducer) if any step diverges from the natively recorded expected
/// positions by more than `TRACE_TOLERANCE`; success records the outcome in
/// `parity_result` for the native harness to cross-check.
#[reducer]
pub fn run_parity_trace(ctx: &ReducerContext, trace_id: String) -> Result<(), String> {
    let store = collision_store(ctx).ok_or("collision unavailable")?;
    let report = {
        let _watch = spacetimedb::log_stopwatch::LogStopwatch::new("parity_trace_replay");
        motion::trace::replay_embedded(&trace_id, &store)?
    };
    log::info!(
        "parity trace {trace_id:?}: {} steps, end {:?}, max err {:.6}",
        report.steps,
        report.end_pos,
        report.max_error
    );
    let row = ParityResult {
        trace_id,
        steps: report.steps,
        end_x: report.end_pos.x,
        end_y: report.end_pos.y,
        end_z: report.end_pos.z,
        state_hash: report.state_hash,
    };
    if ctx
        .db
        .parity_result()
        .trace_id()
        .find(&row.trace_id)
        .is_some()
    {
        ctx.db.parity_result().trace_id().update(row);
    } else {
        ctx.db.parity_result().insert(row);
    }
    Ok(())
}

/// Dev/test reducer (M21.1): fails unless `DoorHeight` of `Door.claw` gives the
/// same bits here, in WASM, as the caller got from the same script. Called by
/// hand: `docs/CLAW.md` ▸ Results.
#[cfg(feature = "claw")]
#[reducer]
pub fn check_claw_door(
    _ctx: &ReducerContext,
    seconds: f32,
    speed: f32,
    expected: f32,
) -> Result<(), String> {
    let height = scripts::claw_Door::DoorHeight(seconds, speed);
    if height.to_bits() != expected.to_bits() {
        return Err(format!(
            "DoorHeight({seconds}, {speed}) is {height}, not {expected}"
        ));
    }
    log::info!("DoorHeight({seconds}, {speed}) = {height}");
    Ok(())
}
