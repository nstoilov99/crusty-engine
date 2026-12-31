//! `SpacetimeNetClient`: the SpacetimeDB implementation of `NetClient`.
//!
//! State machine (plan D3): Offline → Connecting → AwaitBaseSub →
//! VersionCheck → InWorld, with any state collapsing to Disconnected.
//! SDK callbacks run inside `frame_tick()` on the game thread, but must be
//! `Send + 'static`, so they only write `Flags`; all decisions happen in
//! `poll()`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use game_shared::combat::{self, Abilities, Ability, AbilityId, NO_ABILITIES};
use game_shared::net::local::local_port;
use game_shared::net::packed_pose::PackedPose;
use game_shared::net::protocol::{
    ActorId, ClientInput, ClockSample, CoarseState, EntityState, ModuleAddr, NetId, WorldSnapshot,
};
use game_shared::net::schema::{version_compatible, PROTOCOL_VERSION};
use game_shared::net::traits::{ConnectionState, DisconnectReason, NetClient, NetEvent};
use game_shared::world_grid::{cell_key, chunk_coord, far_cells, near_cells, re_anchor};
use game_shared::zones::START_ZONE;
use glam::{IVec2, Vec2, Vec3};
use spacetimedb_sdk::{
    credentials, Compression, DbContext, SubscriptionHandle as _, Table, TableWithPrimaryKey,
};

use crate::module_bindings::{
    self as rows, cast_ability, despawn_npc, dev_damage, dev_new_character, dev_teleport,
    enter_world, ping, run_parity_trace, submit_inputs, AbilityCooldownTableAccess,
    AbilityTableAccess, ActiveCastTableAccess, Config, ConfigTableAccess, DbConnection,
    EntityCoarseTableAccess, InputSample, Npc, NpcTableAccess, OwnPlayer, OwnPlayerTableAccess,
    ParityResultTableAccess, PingResultTableAccess, Player, PlayerPos, PlayerPosTableAccess,
    PlayerTableAccess, ProjectileTableAccess, RemoteTables, SubscriptionHandle, Tombstone,
    TombstoneTableAccess, ZoneTableAccess,
};

/// Spike binding requirement 3: hard client-side cap on reducer calls.
const MAX_REDUCER_CALLS_PER_SEC: f32 = 30.0;

/// Clock sync ping cadence (plan D5).
const PING_INTERVAL_SECS: f32 = 2.0;

/// M9.6: connect-to-InWorld budget. Generous vs the observed WAN handshake
/// (~2 s to Maincloud) but finite, so a dead host surfaces as a disconnect.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

/// Monotonic local timeline in microseconds. The backend stamps ping
/// round-trips on it and `ClockSample.offset_us` is relative to it, so the
/// game-side `NetClock` must use this same function.
pub fn local_time_us() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_micros() as u64
}

/// Last-server-step view of an in-flight projectile (M7 D4): the renderer
/// extrapolates `pos + vel·dt − ½·g·dt²·ẑ` from `server_time_us`.
#[derive(Debug, Clone, Copy)]
pub struct ProjectileView {
    /// Its generation is always 1: a projectile has one life (contract §1.1).
    pub row: NetId,
    pub pos: [f32; 3],
    pub vel: [f32; 3],
    pub server_time_us: u64,
}

/// See [`SpacetimeNetClient::online_players`].
#[derive(Debug, Clone, Copy)]
pub struct OnlinePlayer {
    pub row: NetId,
    pub actor: ActorId,
    pub alive: bool,
    /// When the server last moved this player.
    pub server_time_us: u64,
}

/// Own combat state polled per frame by the HUD (M7 D6) — no events;
/// the HUD re-reads everything each frame anyway. Times are server micros.
#[derive(Debug, Clone, Default)]
pub struct OwnCombat {
    pub hp: f32,
    pub hp_max: f32,
    pub mana: f32,
    pub mana_max: f32,
    pub alive: bool,
    pub gcd_until_us: u64,
    pub respawn_at_us: u64,
    pub cooldowns: Vec<Cooldown>,
    pub active_cast: Option<ActiveCastView>,
}

/// One that runs. Both times are the server's: the ability may have another cooldown by now, or
/// be gone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cooldown {
    pub ability_id: u16,
    pub start_us: u64,
    pub ready_us: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActiveCastView {
    pub ability_id: u16,
    pub target_entity_id: u64,
    pub start_us: u64,
    pub finish_us: u64,
}

/// A row as it is in the table that the server got, with its key.
fn ability(row: rows::Ability) -> Option<(String, Ability)> {
    let def = combat::ability(AbilityId(row.id))?;
    let ability = Ability {
        name: row.name,
        kind: def.kind,
        slot: row.slot,
        cast_secs: row.cast_secs,
        cooldown_secs: row.cooldown_secs,
        mana_cost: row.mana_cost,
        range_m: row.range_m,
        amount: row.amount,
        projectile_speed_mps: row.projectile_speed_mps,
    };
    Some((def.key.to_string(), ability))
}

/// The zone that this database is. A database without a world has no number yet, and
/// lets nobody in.
fn zone_id(db: &RemoteTables) -> Option<u32> {
    db.config().id().find(&0)?.zone_id
}

#[derive(Default)]
struct Flags {
    connected: AtomicBool,
    disconnected: AtomicBool,
    base_applied: AtomicBool,
    /// The in-flight cell subscription's `on_applied` fired (one at a time).
    pending_repl_applied: AtomicBool,
    /// Replicated rows changed since the last snapshot (plan D3: callbacks
    /// only mark dirty; the cache-diff is the sole spawn/despawn authority).
    cache_dirty: AtomicBool,
    /// The `config` row changed.
    config_changed: AtomicBool,
    /// Why the server refused `enter_world`.
    refused: Mutex<Option<String>>,
    /// Tombstone evidence observed by row callbacks (contract §3.2).
    tombstones: Mutex<Vec<NetId>>,
    /// Interpolation samples queued by player/NPC row callbacks (plan D6);
    /// drained after the snapshot so samples never precede proxy creation.
    samples: Mutex<Vec<EntityState>>,
    /// Completed ping rows: (nonce, server_time_us, recv_local_us).
    pongs: Mutex<Vec<(u64, u64, u64)>>,
    /// Last transport/subscription error message, if any.
    error: Mutex<Option<String>>,
}

impl Flags {
    fn set_error(&self, msg: String) {
        if let Ok(mut e) = self.error.lock() {
            *e = Some(msg);
        }
    }

    fn take_error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|mut e| e.take())
    }

    fn mark_dirty(&self) {
        self.cache_dirty.store(true, Ordering::Release);
    }

    fn push_tombstone(&self, db: &RemoteTables, row: &Tombstone) {
        let Some(zone_id) = zone_id(db) else {
            return;
        };
        if let Ok(mut ts) = self.tombstones.lock() {
            ts.push(NetId {
                zone_id,
                entity_id: row.entity_id,
                generation: row.generation,
            });
        }
    }

    fn push_sample(&self, state: EntityState) {
        if let Ok(mut s) = self.samples.lock() {
            s.push(state);
        }
    }

    fn push_pong(&self, nonce: u64, server_time_us: u64) {
        if let Ok(mut p) = self.pongs.lock() {
            p.push((nonce, server_time_us, local_time_us()));
        }
    }
}

struct RateLimiter {
    tokens: f32,
    last: Instant,
}

impl RateLimiter {
    fn new() -> Self {
        Self {
            tokens: MAX_REDUCER_CALLS_PER_SEC,
            last: Instant::now(),
        }
    }

    fn allow(&mut self) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32();
        self.last = now;
        self.tokens = (self.tokens + dt * MAX_REDUCER_CALLS_PER_SEC).min(MAX_REDUCER_CALLS_PER_SEC);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// (epoch, last_applied_seq, pos, vel, yaw, grounded, alive) — the own-row
/// fields that constitute one atomic ack (M6 D4; alive per M7 D5).
type OwnState = (u32, u32, [f32; 3], [f32; 3], f32, bool, bool);

pub struct SpacetimeNetClient {
    state: ConnectionState,
    conn: Option<DbConnection>,
    base_sub: Option<SubscriptionHandle>,
    /// Active interest subscription and the anchor cell it is centered on
    /// (M8 D2: 3×3 full-detail ring around the anchor).
    repl_sub: Option<SubscriptionHandle>,
    repl_anchor: Option<IVec2>,
    /// In-flight anchor swap: the new set's subscription, promoted to
    /// `repl_sub` (and the old one dropped) only once applied — plan D3 §6
    /// apply-new-then-drop-old, so scoped rows never gap.
    pending_repl: Option<(IVec2, SubscriptionHandle)>,
    /// Latest predicted own XY from `set_interest_hint`; anchors lead the
    /// authoritative row so subscribe latency hides behind movement.
    interest_hint: Option<[f32; 2]>,
    /// Completed anchor swaps (test observability: hysteresis must keep
    /// border wiggle from thrashing this).
    interest_swaps: u32,
    flags: Arc<Flags>,
    pending: Vec<NetEvent>,
    limiter: RateLimiter,
    enter_world_sent: bool,
    /// Queued input samples (M6 D4: one per prediction step, seq stamped by
    /// the caller). Drained in `poll`; cleared on epoch change so a rejoin
    /// can never send stale-seq inputs under the new epoch.
    pending_inputs: Vec<ClientInput>,
    inputs_sent: u64,
    /// See [`Self::without_world_events`].
    world_events: bool,
    /// See [`Self::abilities`]. With the last hash that was looked at.
    abilities: (u64, Option<Arc<Abilities>>),
    /// Epoch stamped onto outgoing inputs, mirrored from the own row.
    input_epoch: u32,
    /// Last own-row state emitted as `OwnStateAck` — `None` until the row
    /// is first seen, so the first sight always emits.
    last_own_state: Option<OwnState>,
    last_ping: Option<Instant>,
    ping_nonce: u64,
    /// In-flight ping: (nonce, send_local_us). One at a time; a new ping
    /// abandons an unanswered one (stale pongs are nonce-rejected).
    pending_ping: Option<(u64, u64)>,
    /// Extra key suffix so multiple local instances get distinct identities.
    net_id: Option<String>,
    /// See [`Self::set_world`].
    world: Option<String>,
    /// See [`Self::set_test_player`].
    new_character: bool,
    /// Overridable for acceptance tests (version-mismatch path).
    client_version: u32,
    /// The `collision_hash` of the local collision (M6 D1). `None`: not compared,
    /// for a tool that does not simulate.
    expected_collision_hash: Option<u64>,
    /// Local build stamp (M9 D4). `None` = check skipped. Mismatch is
    /// advisory (`NetEvent::BuildMismatch`), never a refusal.
    expected_build_id: Option<String>,
    /// M9.6: the handshake must complete by this instant or the connection
    /// fails — without it a dead host leaves the client in `Connecting`
    /// forever (no elapsed-time check anywhere else in `poll`).
    handshake_deadline: Option<Instant>,
}

impl SpacetimeNetClient {
    pub fn new() -> Self {
        Self {
            state: ConnectionState::Offline,
            conn: None,
            base_sub: None,
            repl_sub: None,
            repl_anchor: None,
            pending_repl: None,
            interest_hint: None,
            interest_swaps: 0,
            flags: Arc::new(Flags::default()),
            pending: Vec::new(),
            limiter: RateLimiter::new(),
            enter_world_sent: false,
            pending_inputs: Vec::new(),
            inputs_sent: 0,
            world_events: true,
            abilities: (NO_ABILITIES, None),
            input_epoch: 0,
            last_own_state: None,
            last_ping: None,
            ping_nonce: 0,
            pending_ping: None,
            net_id: None,
            world: None,
            new_character: false,
            client_version: PROTOCOL_VERSION,
            expected_collision_hash: None,
            expected_build_id: None,
            handshake_deadline: None,
        }
    }

    /// For the load harness, before `connect`: no `Snapshot` and no
    /// `StateUpdate`. The rows arrive all the same, but listing the world for
    /// nobody took a third of a bot's time.
    pub fn without_world_events(mut self) -> Self {
        self.world_events = false;
        self
    }

    /// Gate the connection on the server having collision with this
    /// `collision_hash` (M6 D1). Mismatch = clean refusal at version check — the
    /// two sides would simulate against different geometry.
    pub fn set_expected_collision_hash(&mut self, hash: u64) {
        self.expected_collision_hash = Some(hash);
    }

    /// Enable the advisory build-stamp comparison (M9 D4): a differing
    /// server `build_id` emits `NetEvent::BuildMismatch` but still connects.
    pub fn set_expected_build_id(&mut self, id: String) {
        self.expected_build_id = Some(id);
    }

    /// Use a separate credentials file (→ separate identity) per name, so
    /// multiple local instances can be in world as different players.
    pub fn set_net_id(&mut self, id: String) {
        self.net_id = Some(id);
        self.new_character = false;
    }

    /// The world that the database is a zone of. All zones of a world get the same
    /// login (contract §4.1). Without it the database is a world by itself, or the
    /// start zone, which has the world's name.
    pub fn set_world(&mut self, name: String) {
        self.world = Some(name);
    }

    /// Dev/test: [`Self::set_net_id`], and this login gets a character in any zone where
    /// it has none (contract §4.2). Never the player's own login, which may only have
    /// one from the start zone.
    pub fn set_test_player(&mut self, name: &str) {
        self.net_id = Some(name.to_string());
        self.new_character = true;
    }

    /// Test hook: pretend to be a different protocol version.
    pub fn set_client_version(&mut self, version: u32) {
        self.client_version = version;
    }

    /// Dev/test hook for the unauthenticated `dev_teleport` reducer:
    /// teleports the caller's own player (acceptance tests cross cell
    /// borders deterministically with this).
    pub fn dev_teleport(&mut self, pos: [f32; 3]) {
        if let Some(conn) = &self.conn {
            let _ = conn.reducers.dev_teleport(pos[0], pos[1], pos[2]);
        }
    }

    /// Dev/test hook for the unauthenticated `despawn_npc` reducer
    /// (destroyed-vs-out-of-scope acceptance scenario).
    pub fn dev_despawn_npc(&mut self, entity_id: u64) {
        if let Some(conn) = &self.conn {
            let _ = conn.reducers.despawn_npc(entity_id);
        }
    }

    /// Dev/test hook for the unauthenticated `dev_damage` reducer
    /// (death/respawn acceptance scenarios).
    pub fn dev_damage(&mut self, entity_id: u64, amount: f32) {
        if let Some(conn) = &self.conn {
            let _ = conn.reducers.dev_damage(entity_id, amount);
        }
    }

    /// M7 D6: request a cast. Fire-and-forget — rejections are server-side
    /// only; the client observes effects (hp/mana/cooldown rows).
    ///
    /// A target in another zone is not sent: its number may be somebody else's in
    /// this one (contract §1.1).
    pub fn cast_ability(&mut self, ability_id: u16, target: Option<NetId>) {
        let Some(conn) = &self.conn else {
            return;
        };
        if target.is_none_or(|row| zone_id(&conn.db) == Some(row.zone_id)) {
            let entity_id = target.map_or(0, |row| row.entity_id);
            let _ = conn.reducers.cast_ability(ability_id, entity_id);
        }
    }

    /// The abilities that the server has now, all of one table. `None` until they are there;
    /// one without a row is taken away.
    pub fn abilities(&mut self) -> Option<Arc<Abilities>> {
        let conn = self.conn.as_ref()?;
        let hash = conn.db.config().id().find(&0)?.abilities_hash;
        // Rows and hash come together, in one step of the server.
        if self.abilities.0 != hash {
            self.abilities.0 = hash;
            let rows = conn.db.ability().iter().filter_map(ability).collect();
            match Abilities::of(rows).ok().filter(|new| new.hash == hash) {
                Some(new) => self.abilities.1 = Some(Arc::new(new)),
                None => log::error!(
                    "the server's abilities ({hash:016x}) are none that this client knows: \
                     it shows those from before"
                ),
            }
        }
        self.abilities.1.clone()
    }

    /// Own combat state from the client cache (M7 D6), polled per frame.
    /// `None` until the own row is in the cache.
    pub fn own_combat(&self) -> Option<OwnCombat> {
        let conn = self.conn.as_ref()?;
        let (p, own) = Self::own_rows(conn)?;
        let cooldowns = conn
            .db
            .ability_cooldown()
            .iter()
            .filter(|c| c.entity_id == p.entity_id)
            .map(|c| Cooldown {
                ability_id: c.ability_id,
                start_us: c.started_at_micros.max(0) as u64,
                ready_us: c.ready_at_micros.max(0) as u64,
            })
            .collect();
        let active_cast = conn
            .db
            .active_cast()
            .entity_id()
            .find(&p.entity_id)
            .map(|c| ActiveCastView {
                ability_id: c.ability_id,
                target_entity_id: c.target_entity_id,
                start_us: c.start_micros.max(0) as u64,
                finish_us: c.finish_micros.max(0) as u64,
            });
        Some(OwnCombat {
            hp: p.hp,
            hp_max: p.hp_max,
            mana: own.mana,
            mana_max: own.mana_max,
            alive: p.alive,
            gcd_until_us: own.gcd_until_micros.max(0) as u64,
            respawn_at_us: p.respawn_at_micros.max(0) as u64,
            cooldowns,
            active_cast,
        })
    }

    /// Active cast of any entity in scope (target frame cast bar).
    pub fn active_cast_of(&self, row: NetId) -> Option<ActiveCastView> {
        let conn = self.conn.as_ref()?;
        if zone_id(&conn.db)? != row.zone_id {
            return None;
        }
        conn.db
            .active_cast()
            .entity_id()
            .find(&row.entity_id)
            .map(|c| ActiveCastView {
                ability_id: c.ability_id,
                target_entity_id: c.target_entity_id,
                start_us: c.start_micros.max(0) as u64,
                finish_us: c.finish_micros.max(0) as u64,
            })
    }

    /// Dev/test hook: raw `submit_inputs`, one per number in `seqs`, with
    /// caller-controlled epoch AND seq, bypassing the own-row epoch stamping —
    /// the exploit battery forges stale and foreign values through this.
    pub fn dev_submit_inputs_raw(&mut self, epoch: u32, seqs: &[u32], move_dir: [f32; 2]) {
        if let Some(conn) = &self.conn {
            let sample = |&seq| InputSample {
                seq,
                move_x: move_dir[0],
                move_y: move_dir[1],
                yaw: 0.0,
                sprint: false,
                jump: false,
            };
            let inputs = seqs.iter().map(sample).collect();
            let _ = conn.reducers.submit_inputs(epoch, inputs);
        }
    }

    /// In-flight projectiles from the client cache (cell-scoped sub). The
    /// renderer extrapolates from the last server step (M7 D4) — polled per
    /// frame, no events.
    pub fn projectiles(&self) -> Vec<ProjectileView> {
        let Some(conn) = &self.conn else {
            return Vec::new();
        };
        let Some(zone_id) = zone_id(&conn.db) else {
            return Vec::new();
        };
        conn.db
            .projectile()
            .iter()
            .map(|p| ProjectileView {
                row: NetId {
                    zone_id,
                    entity_id: p.entity_id,
                    generation: 1,
                },
                pos: [p.x, p.y, p.z],
                vel: [p.vx, p.vy, p.vz],
                server_time_us: p.last_update_micros.max(0) as u64,
            })
            .collect()
    }

    /// The other players in full detail who are logged in, the dead included,
    /// for the load harness.
    pub fn online_players(&self) -> Vec<OnlinePlayer> {
        let Some(conn) = &self.conn else {
            return Vec::new();
        };
        let Some(zone_id) = zone_id(&conn.db) else {
            return Vec::new();
        };
        let own = conn.try_identity();
        conn.db
            .player()
            .iter()
            .filter(|p| p.session.is_some() && Some(p.owner_identity) != own)
            .filter_map(|p| {
                let pos = conn.db.player_pos().entity_id().find(&p.entity_id)?;
                Some(OnlinePlayer {
                    row: NetId {
                        zone_id,
                        entity_id: p.entity_id,
                        generation: p.generation,
                    },
                    actor: ActorId::of_row(zone_id, p.entity_id, p.character_id),
                    alive: p.alive,
                    server_time_us: pos.at_micros.max(0) as u64,
                })
            })
            .collect()
    }

    /// Pings sent so far; a returned one arrives as `NetEvent::ClockSample`.
    pub fn pings_sent(&self) -> u64 {
        self.ping_nonce
    }

    /// Inputs handed to the connection so far, without those a new epoch
    /// dropped or the rate limit still holds back.
    pub fn inputs_sent(&self) -> u64 {
        self.inputs_sent
    }

    /// Dev/test hook: replay the embedded parity trace inside the WASM
    /// module (M6 D5); the result upserts into `parity_result`.
    pub fn dev_run_parity_trace(&mut self, trace_id: &str) {
        if let Some(conn) = &self.conn {
            let _ = conn.reducers.run_parity_trace(trace_id.to_string());
        }
    }

    /// Dev/test reader for the WASM-side replay result:
    /// `(steps, end_pos, state_hash)`.
    pub fn dev_parity_result(&self, trace_id: &str) -> Option<(u32, [f32; 3], u64)> {
        let conn = self.conn.as_ref()?;
        conn.db
            .parity_result()
            .trace_id()
            .find(&trace_id.to_string())
            .map(|r| (r.steps, [r.end_x, r.end_y, r.end_z], r.state_hash))
    }

    pub fn identity_hex(&self) -> Option<String> {
        self.conn
            .as_ref()
            .and_then(|c| c.try_identity())
            .map(|id| id.to_hex().to_string())
    }

    /// The file name of a login. Each server has its own: it refuses the logins
    /// of another, and a refused one is deleted. The world comes first, the server
    /// after a `@`, a `--net-id` after a `-`.
    fn credentials_key(&self, addr: &ModuleAddr) -> String {
        let server = match local_port(&addr.host) {
            Some(port) => port.to_string(),
            None => remote_server(&addr.host),
        };
        let world = self.world.as_ref().unwrap_or(&addr.module);
        let mut key = format!("rust-engine-{world}@{server}");
        if let Some(id) = &self.net_id {
            key += &format!("-{id}");
        }
        key
    }

    /// The SDK has no delete API; remove the token file it writes under
    /// `~/.spacetimedb_client_credentials/<key>` (contract §4.1: a rejected
    /// token is deleted so the next connect is fresh).
    fn delete_credentials(key: &str) {
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
        if let Some(home) = home {
            let path = std::path::Path::new(&home)
                .join(".spacetimedb_client_credentials")
                .join(key);
            let _ = std::fs::remove_file(path);
        }
    }

    /// Connects with a stored login, or as somebody new without one. The login
    /// the server hands out is stored under `key`.
    ///
    /// The server refuses a login in the handshake, so a refusal is an error of
    /// `build()` and never reaches `on_connect_error`. The login is deleted
    /// then, and somebody new connects, unless another client has stored a newer
    /// one meanwhile.
    fn connect_as(&mut self, addr: &ModuleAddr, key: String, token: Option<String>) {
        self.flags = Arc::new(Flags::default());
        self.pending.clear();
        let (file, stored, refused) = (key.clone(), token.clone(), token.clone());

        let on_connect = self.flags.clone();
        let on_conn_err = self.flags.clone();
        let on_disc = self.flags.clone();
        let result = DbConnection::builder()
            .with_uri(addr.host.clone())
            .with_database_name(addr.module.clone())
            .with_token(token)
            // The defaults compress every message for every client and hold it
            // back until the transaction is on the server's disk. Both cost a
            // moving crowd far more time than they are worth (KNOWLEDGE.md ▸
            // Replication Cost Gotchas).
            .with_compression(Compression::None)
            .with_confirmed_reads(false)
            .on_connect(move |_conn, _identity, tok| {
                // Not again when it is the same: another client that reads the
                // file just then would find it empty and be somebody new.
                if stored.as_deref() != Some(tok) {
                    if let Err(e) = credentials::File::new(file).save(tok) {
                        log::warn!("failed to persist credentials: {e}");
                    }
                }
                on_connect.connected.store(true, Ordering::Release);
            })
            .on_connect_error(move |_ctx, err, _next| {
                on_conn_err.set_error(format!("connect failed: {err}"));
                on_conn_err.disconnected.store(true, Ordering::Release);
            })
            .on_disconnect(move |_ctx, err, _next| {
                if let Some(err) = err {
                    on_disc.set_error(err.to_string());
                }
                on_disc.disconnected.store(true, Ordering::Release);
            })
            .build();

        match result {
            Ok(conn) => {
                Self::register_row_callbacks(&conn, &self.flags, self.world_events);
                self.conn = Some(conn);
                self.state = ConnectionState::Connecting;
                self.handshake_deadline = Some(Instant::now() + HANDSHAKE_TIMEOUT);
            }
            // Contract §4.1. An attempt without a token is the last one, even when
            // the file cannot be deleted.
            Err(e) if refused.is_some() && e.to_string().contains("401 Unauthorized") => {
                log::warn!("stored login refused; connecting with a new one");
                let stored = credentials::File::new(key.clone()).load().ok().flatten();
                let newer = stored.filter(|stored| Some(stored) != refused.as_ref());
                if newer.is_none() {
                    Self::delete_credentials(&key);
                }
                self.connect_as(addr, key, newer);
            }
            Err(e) => {
                self.state = ConnectionState::Disconnected;
                self.pending
                    .push(NetEvent::Disconnected(DisconnectReason::ConnectionLost(
                        format!("connect failed: {e}"),
                    )));
            }
        }
    }

    fn teardown(&mut self) {
        self.handshake_deadline = None;
        self.base_sub = None;
        self.repl_sub = None;
        self.repl_anchor = None;
        self.pending_repl = None;
        self.enter_world_sent = false;
        self.abilities = (NO_ABILITIES, None);
        self.pending_inputs.clear();
        self.input_epoch = 0;
        self.last_own_state = None;
        self.last_ping = None;
        self.pending_ping = None;
        if let Some(conn) = self.conn.take() {
            conn.disconnect().ok();
        }
        self.state = ConnectionState::Disconnected;
    }

    fn fail(&mut self, out: &mut Vec<NetEvent>, reason: DisconnectReason) {
        out.push(NetEvent::Disconnected(reason));
        self.teardown();
    }

    fn subscribe_base(&mut self) {
        let conn = self
            .conn
            .as_ref()
            .expect("subscribe_base requires a connection");
        let hex = conn
            .try_identity()
            .expect("subscribe_base requires an identity")
            .to_hex()
            .to_string();
        // Permanent subscription set (plan D3): config + tombstones + own rows.
        let queries = vec![
            "SELECT * FROM config".to_string(),
            "SELECT * FROM ability".to_string(),
            // Its database has the world's name.
            format!("SELECT * FROM zone WHERE zone_id = {START_ZONE}"),
            "SELECT * FROM tombstone".to_string(),
            format!("SELECT * FROM account WHERE identity = 0x{hex}"),
            format!("SELECT * FROM player WHERE owner_identity = 0x{hex}"),
            format!("SELECT * FROM own_player WHERE owner_identity = 0x{hex}"),
            format!("SELECT * FROM ping_result WHERE identity = 0x{hex}"),
            // Dev/test only (≤10 tiny rows): WASM parity replay results.
            "SELECT * FROM parity_result".to_string(),
        ];
        let applied = self.flags.clone();
        let errored = self.flags.clone();
        let handle = conn
            .subscription_builder()
            .on_applied(move |_ctx| applied.base_applied.store(true, Ordering::Release))
            .on_error(move |_ctx, err| {
                errored.set_error(format!("base subscription failed: {err}"));
                errored.disconnected.store(true, Ordering::Release);
            })
            .subscribe(queries);
        self.base_sub = Some(handle);
    }

    /// M8 D2 interest pump: subscriptions follow a hysteresis-stabilized
    /// anchor cell (`re_anchor`: the anchor only moves once the position is more
    /// than 8 m outside its AABB, so border wiggle never thrashes). The anchor
    /// tracks the *predicted* position when a hint is set, the authoritative
    /// own row otherwise.
    ///
    /// Promotes an applied pending swap first; the SDK ref-counts rows under
    /// overlapping queries, so shared rows never leave the cache during the
    /// overlap and out-of-ring rows are dropped (out-of-scope, no tombstone)
    /// only after the new set is fully applied.
    fn pump_interest(&mut self, own_pos: [f32; 2]) {
        if self.pending_repl.is_some() {
            if self.flags.pending_repl_applied.load(Ordering::Acquire) {
                let (anchor, handle) = self.pending_repl.take().expect("checked above");
                if let Some(old) = self.repl_sub.take() {
                    let _ = old.unsubscribe();
                }
                self.repl_sub = Some(handle);
                self.repl_anchor = Some(anchor);
                self.interest_swaps += 1;
                self.flags.mark_dirty();
            }
            return; // one swap in flight; re-checked next poll
        }
        let pos = Vec2::from(self.interest_hint.unwrap_or(own_pos));
        match self.repl_anchor {
            None => {
                let anchor = chunk_coord(Vec3::new(pos.x, pos.y, 0.0));
                self.start_interest_sub(anchor);
            }
            Some(anchor) => {
                if let Some(new_anchor) = re_anchor(anchor, pos) {
                    self.start_interest_sub(new_anchor);
                }
            }
        }
    }

    /// Completed interest swaps (acceptance-test observability).
    pub fn interest_swap_count(&self) -> u32 {
        self.interest_swaps
    }

    fn start_interest_sub(&mut self, anchor: IVec2) {
        let conn = self
            .conn
            .as_ref()
            .expect("start_interest_sub requires a connection");
        let mut queries = Vec::with_capacity(9 * 5 + 40 + 1);
        for cell in near_cells(anchor) {
            let key = cell_key(cell);
            queries.push(format!("SELECT * FROM player WHERE cell_id = {key}"));
            queries.push(format!("SELECT * FROM player_pos WHERE cell_id = {key}"));
            queries.push(format!("SELECT * FROM npc WHERE cell_id = {key}"));
            queries.push(format!("SELECT * FROM projectile WHERE cell_id = {key}"));
            // M7 D6: in-scope cast bars (rows carry the caster's cell).
            queries.push(format!("SELECT * FROM active_cast WHERE cell_id = {key}"));
        }
        // M8 D3: far ring gets coarse position rows only. The query-set size
        // (~86) is the acknowledged risk the package-5 harness measures.
        for cell in far_cells(anchor) {
            let key = cell_key(cell);
            queries.push(format!("SELECT * FROM entity_coarse WHERE cell_id = {key}"));
        }
        // Own cooldown rows (HUD sweeps). The own row is always in the cache
        // by the time the first interest sub starts (it carries the pos).
        if let Some(p) = conn
            .try_identity()
            .and_then(|id| conn.db.player().owner_identity().find(&id))
        {
            queries.push(format!(
                "SELECT * FROM ability_cooldown WHERE entity_id = {}",
                p.entity_id
            ));
        }
        self.flags
            .pending_repl_applied
            .store(false, Ordering::Release);
        let applied = self.flags.clone();
        let errored = self.flags.clone();
        let handle = conn
            .subscription_builder()
            .on_applied(move |_ctx| {
                applied.pending_repl_applied.store(true, Ordering::Release);
                applied.mark_dirty();
            })
            .on_error(move |_ctx, err| {
                errored.set_error(format!("interest subscription failed: {err}"));
                errored.disconnected.store(true, Ordering::Release);
            })
            .subscribe(queries);
        self.pending_repl = Some((anchor, handle));
    }

    /// Row callbacks mark dirty / record tombstone evidence / queue
    /// interpolation samples; all spawn/despawn decisions still belong to
    /// the cache-diff (plan D3).
    ///
    /// Two rows make a player's sample. They are joined here, where the cache
    /// is as the row's own transaction left it: one poll may hold a player's
    /// last step, death and respawn, and later the old position would get the
    /// new generation.
    fn register_row_callbacks(conn: &DbConnection, flags: &Arc<Flags>, world_events: bool) {
        macro_rules! sample_on {
            ($table:expr, $to_state:expr) => {{
                let f = flags.clone();
                $table.on_insert(move |ctx, row| {
                    if let Some(state) = $to_state(&ctx.db, row) {
                        f.push_sample(state);
                    }
                    f.mark_dirty();
                });
                let f = flags.clone();
                $table.on_update(move |ctx, _, row| {
                    if let Some(state) = $to_state(&ctx.db, row) {
                        f.push_sample(state);
                    }
                    f.mark_dirty();
                });
                let f = flags.clone();
                $table.on_delete(move |_, _| f.mark_dirty());
            }};
        }
        if world_events {
            sample_on!(conn.db.player(), |db: &RemoteTables, p: &Player| {
                let pos = db.player_pos().entity_id().find(&p.entity_id)?;
                Some(Self::player_state(zone_id(db)?, p, &pos))
            });
            sample_on!(
                conn.db.player_pos(),
                |db: &RemoteTables, pos: &PlayerPos| {
                    let p = db.player().entity_id().find(&pos.entity_id)?;
                    Some(Self::player_state(zone_id(db)?, &p, pos))
                }
            );
            sample_on!(conn.db.npc(), |db: &RemoteTables, n: &Npc| {
                Some(Self::npc_state(zone_id(db)?, n))
            });
            let f = flags.clone();
            conn.db.own_player().on_insert(move |_, _| f.mark_dirty());
            let f = flags.clone();
            conn.db
                .own_player()
                .on_update(move |_, _, _| f.mark_dirty());
            // Coarse rows only dirty the snapshot — no interp samples (M8 D3).
            let f = flags.clone();
            conn.db
                .entity_coarse()
                .on_insert(move |_, _| f.mark_dirty());
            let f = flags.clone();
            conn.db
                .entity_coarse()
                .on_update(move |_, _, _| f.mark_dirty());
            let f = flags.clone();
            conn.db
                .entity_coarse()
                .on_delete(move |_, _| f.mark_dirty());
        }
        let f = flags.clone();
        conn.db
            .config()
            .on_update(move |_, _, _| f.config_changed.store(true, Ordering::Release));
        let f = flags.clone();
        conn.db
            .tombstone()
            .on_insert(move |ctx, row| f.push_tombstone(&ctx.db, row));
        let f = flags.clone();
        conn.db
            .tombstone()
            .on_update(move |ctx, _, row| f.push_tombstone(&ctx.db, row));
        let f = flags.clone();
        conn.db.ping_result().on_insert(move |_, row| {
            f.push_pong(row.nonce, row.server_time_micros.max(0) as u64);
        });
        let f = flags.clone();
        conn.db.ping_result().on_update(move |_, _, row| {
            f.push_pong(row.nonce, row.server_time_micros.max(0) as u64);
        });
    }

    /// M6 D1: refuse to simulate against different geometry. A server without
    /// any (0) lets nobody in and says so itself.
    fn other_collision(&self, config: &Config) -> Option<DisconnectReason> {
        let (server, client) = (
            config.collision_manifest_hash,
            self.expected_collision_hash?,
        );
        (server != 0 && server != client)
            .then_some(DisconnectReason::CollisionMismatch { server, client })
    }

    /// This client's player, once the server has let it in.
    fn own_rows(conn: &DbConnection) -> Option<(Player, OwnPlayer)> {
        let identity = conn.try_identity()?;
        let p = conn.db.player().owner_identity().find(&identity)?;
        let own = conn.db.own_player().owner_identity().find(&identity)?;
        Some((p, own))
    }

    fn player_state(zone_id: u32, p: &Player, pos: &PlayerPos) -> EntityState {
        let pose = PackedPose {
            cell_id: pos.cell_id,
            x: pos.x,
            y: pos.y,
            z: pos.z,
            yaw: pos.yaw,
        };
        let (at, yaw) = pose.unpack();
        EntityState {
            row: NetId {
                zone_id,
                entity_id: p.entity_id,
                generation: p.generation,
            },
            actor: ActorId::of_row(zone_id, p.entity_id, p.character_id),
            pos: at.to_array(),
            yaw,
            cell_id: pos.cell_id,
            hp: p.hp,
            hp_max: p.hp_max,
            alive: p.alive,
            server_time_us: pos.at_micros.max(0) as u64,
        }
    }

    /// Exact, and there even while the area around the player is not.
    fn own_state(zone_id: u32, p: &Player, own: &OwnPlayer) -> EntityState {
        EntityState {
            row: NetId {
                zone_id,
                entity_id: p.entity_id,
                generation: p.generation,
            },
            actor: ActorId::of_row(zone_id, p.entity_id, p.character_id),
            pos: [own.x, own.y, own.z],
            yaw: own.yaw,
            cell_id: p.cell_id,
            hp: p.hp,
            hp_max: p.hp_max,
            alive: p.alive,
            server_time_us: 0, // the own player is predicted, not interpolated
        }
    }

    fn npc_state(zone_id: u32, n: &Npc) -> EntityState {
        EntityState {
            row: NetId {
                zone_id,
                entity_id: n.entity_id,
                generation: n.generation,
            },
            actor: ActorId::of_row(zone_id, n.entity_id, 0),
            pos: [n.x, n.y, n.z],
            yaw: n.yaw,
            cell_id: n.cell_id,
            hp: n.hp,
            hp_max: n.hp_max,
            alive: n.alive,
            server_time_us: n.last_update_micros.max(0) as u64,
        }
    }

    fn build_snapshot(zone_id: u32, conn: &DbConnection) -> WorldSnapshot {
        let own = Self::own_rows(conn);
        let own_entity_id = own.as_ref().map(|(p, _)| p.entity_id);
        let mut entities = Vec::new();
        entities.extend(own.map(|(p, own)| Self::own_state(zone_id, &p, &own)));
        let own = entities.first().map(|own| own.actor);
        for pos in conn.db.player_pos().iter() {
            if Some(pos.entity_id) != own_entity_id {
                let p = conn.db.player().entity_id().find(&pos.entity_id);
                entities.extend(p.map(|p| Self::player_state(zone_id, &p, &pos)));
            }
        }
        for n in conn.db.npc().iter() {
            entities.push(Self::npc_state(zone_id, &n));
        }
        let coarse = conn
            .db
            .entity_coarse()
            .iter()
            .map(|c| CoarseState {
                row: NetId {
                    zone_id,
                    entity_id: c.entity_id,
                    generation: c.generation,
                },
                actor: ActorId::of_row(zone_id, c.entity_id, c.character_id),
                pos: [c.x, c.y, c.z],
                server_time_us: c.updated_micros.max(0) as u64,
            })
            .collect();
        WorldSnapshot {
            entities,
            coarse,
            own,
        }
    }
}

impl Default for SpacetimeNetClient {
    fn default() -> Self {
        Self::new()
    }
}

impl NetClient for SpacetimeNetClient {
    fn connect(&mut self, addr: &ModuleAddr) {
        if self.conn.is_some() {
            return;
        }
        let key = self.credentials_key(addr);
        let token = match credentials::File::new(key.clone()).load() {
            Ok(t) => t,
            Err(e) => {
                log::warn!("failed to load stored credentials ({e}); connecting fresh");
                None
            }
        };
        self.connect_as(addr, key, token);
    }

    fn disconnect(&mut self) {
        if self.conn.is_none() {
            return;
        }
        self.teardown();
        self.pending
            .push(NetEvent::Disconnected(DisconnectReason::UserRequested));
    }

    fn connection_state(&self) -> ConnectionState {
        self.state
    }

    fn send_input(&mut self, input: &ClientInput) {
        // One sample per prediction step (M6 D4); seq is caller-owned,
        // epoch is stamped in `poll` from the authoritative own row.
        if self.state == ConnectionState::InWorld {
            self.pending_inputs.push(*input);
        }
    }

    fn set_interest_hint(&mut self, pos: [f32; 2]) {
        if pos[0].is_finite() && pos[1].is_finite() {
            self.interest_hint = Some(pos);
        }
    }

    fn poll(&mut self, out: &mut Vec<NetEvent>) {
        out.append(&mut self.pending);

        let Some(conn) = self.conn.as_ref() else {
            return;
        };

        if let Err(e) = conn.frame_tick() {
            let msg = self.flags.take_error().unwrap_or_else(|| e.to_string());
            self.fail(out, DisconnectReason::ConnectionLost(msg));
            return;
        }

        if self.flags.disconnected.load(Ordering::Acquire) {
            let msg = self
                .flags
                .take_error()
                .unwrap_or_else(|| "connection closed".to_string());
            self.fail(out, DisconnectReason::ConnectionLost(msg));
            return;
        }

        // M9.6: handshake deadline — every pre-InWorld state waits on some
        // asynchronous progress (identity, subscription, own row); a host
        // that stops responding mid-handshake would otherwise hang forever.
        if self.handshake_deadline.is_some_and(|d| Instant::now() > d) {
            self.fail(
                out,
                DisconnectReason::ConnectionLost(format!(
                    "handshake timeout after {}s",
                    HANDSHAKE_TIMEOUT.as_secs()
                )),
            );
            return;
        }

        // Tombstone evidence is drained in every state (contract §3.2):
        // destruction + GC arriving in one pump must still reach the client.
        if let Ok(mut ts) = self.flags.tombstones.lock() {
            out.extend(ts.drain(..).map(NetEvent::TombstoneSeen));
        }

        // The server may switch to other collision at any time after the check.
        let checked = matches!(
            self.state,
            ConnectionState::EnteringWorld | ConnectionState::InWorld
        );
        if checked && self.flags.config_changed.swap(false, Ordering::AcqRel) {
            let config = conn.db.config().id().find(&0);
            if let Some(reason) = config.and_then(|c| self.other_collision(&c)) {
                self.fail(out, reason);
                return;
            }
        }
        match self.state {
            ConnectionState::Connecting => {
                let identity_ready = self.flags.connected.load(Ordering::Acquire)
                    && self
                        .conn
                        .as_ref()
                        .is_some_and(|c| c.try_identity().is_some());
                if identity_ready {
                    self.subscribe_base();
                    self.state = ConnectionState::AwaitBaseSub;
                }
            }
            ConnectionState::AwaitBaseSub => {
                if self.flags.base_applied.load(Ordering::Acquire) {
                    self.state = ConnectionState::VersionCheck;
                }
            }
            ConnectionState::VersionCheck => {
                let Some(config) = conn.db.config().id().find(&0) else {
                    self.fail(
                        out,
                        DisconnectReason::ConnectionLost(
                            "config row missing after base subscription".to_string(),
                        ),
                    );
                    return;
                };
                if !version_compatible(config.protocol_version, self.client_version) {
                    self.fail(
                        out,
                        DisconnectReason::VersionMismatch {
                            server: config.protocol_version,
                            client: self.client_version,
                        },
                    );
                    return;
                }
                if let Some(reason) = self.other_collision(&config) {
                    self.fail(out, reason);
                    return;
                }
                // Before the server is asked for a character: it would be one of a
                // login that nobody uses there.
                let start = conn.db.zone().zone_id().find(&START_ZONE);
                if let (Some(start), Some(world)) = (start, &self.world) {
                    if start.database_name != *world {
                        let reason = DisconnectReason::WorldMismatch {
                            server: start.database_name,
                            client: world.clone(),
                        };
                        self.fail(out, reason);
                        return;
                    }
                }
                // M9 D4: soft stamp — warn-only; protocol version above is
                // the hard gate.
                if let Some(expected) = &self.expected_build_id {
                    if &config.build_id != expected {
                        out.push(NetEvent::BuildMismatch {
                            server: config.build_id.clone(),
                            client: expected.clone(),
                        });
                    }
                }
                // M9.6: gates passed — announce the server's world so the
                // game can load the matching scene.
                out.push(NetEvent::WorldScene(config.world_scene.clone()));
                self.state = ConnectionState::EnteringWorld;
            }
            ConnectionState::EnteringWorld => {
                // Liveness-guarded (we only get here past the disconnect
                // checks) and rate-limited like every reducer call.
                if !self.enter_world_sent {
                    if !self.limiter.allow() {
                        return;
                    }
                    if self.new_character {
                        // The start zone refuses this and needs none; elsewhere
                        // `enter_world` says what is wrong.
                        let _ = conn.reducers.dev_new_character();
                    }
                    let flags = self.flags.clone();
                    let sent = conn.reducers.enter_world_then(move |_, result| {
                        let why = match result {
                            Ok(Ok(())) => return,
                            Ok(Err(why)) => why,
                            Err(e) => e.to_string(),
                        };
                        if let Ok(mut refused) = flags.refused.lock() {
                            *refused = Some(why);
                        }
                    });
                    if let Err(e) = sent {
                        self.fail(
                            out,
                            DisconnectReason::ConnectionLost(format!("enter_world failed: {e}")),
                        );
                        return;
                    }
                    self.enter_world_sent = true;
                }
                let refused = self.flags.refused.lock().ok().and_then(|mut r| r.take());
                if let Some(why) = refused {
                    self.fail(out, DisconnectReason::EntryRefused(why));
                    return;
                }
                // Wait for OUR session on the own row, not just the row: a
                // stale row from a previous connection would otherwise trip
                // the InWorld session-replaced check before our own
                // `enter_world` round-trips.
                let own = Self::own_rows(conn)
                    .filter(|(p, _)| p.session.is_some() && p.session == conn.try_connection_id());
                if let Some((_, own)) = own {
                    // The own row carries the authoritative position, so the
                    // first interest subscription can only start here.
                    self.pump_interest([own.x, own.y]);
                    if self.repl_anchor.is_some() {
                        self.state = ConnectionState::InWorld;
                        self.handshake_deadline = None;
                        self.flags.mark_dirty();
                        out.push(NetEvent::Connected);
                    }
                }
            }
            ConnectionState::InWorld => {
                // Session revocation (contract §4.3): our own row's session
                // no longer names this connection → another connection of
                // the same identity took over.
                let own = Self::own_rows(conn);
                if let (Some((p, _)), Some(my_conn)) = (&own, conn.try_connection_id()) {
                    if p.session != Some(my_conn) {
                        self.fail(out, DisconnectReason::SessionReplaced);
                        return;
                    }
                }

                // Snapshot before samples so a sample can never reach the
                // game before the proxy it belongs to exists (plan D6).
                if self.flags.cache_dirty.swap(false, Ordering::AcqRel) && self.world_events {
                    if let Some(zone_id) = zone_id(&conn.db) {
                        out.push(NetEvent::Snapshot(Self::build_snapshot(zone_id, conn)));
                    }
                }
                if let Ok(mut samples) = self.flags.samples.lock() {
                    for state in samples.drain(..) {
                        out.push(NetEvent::StateUpdate(state));
                    }
                }

                if let Some((p, own)) = &own {
                    // Row epoch change (rejoin) restarts the sequence space
                    // (contract §5). Drop queued inputs — their seqs belong
                    // to the old epoch.
                    if p.epoch != self.input_epoch {
                        self.input_epoch = p.epoch;
                        self.pending_inputs.clear();
                    }
                    // Replication of the own rows IS the ack (M6 D4): emit
                    // whenever their simulated state or counters change,
                    // including the first time they are seen.
                    let state: OwnState = (
                        p.epoch,
                        own.last_applied_seq,
                        [own.x, own.y, own.z],
                        [own.vx, own.vy, own.vz],
                        own.yaw,
                        own.grounded,
                        p.alive,
                    );
                    if self.last_own_state != Some(state) {
                        self.last_own_state = Some(state);
                        out.push(NetEvent::OwnStateAck {
                            epoch: state.0,
                            seq: state.1,
                            pos: state.2,
                            vel: state.3,
                            yaw: state.4,
                            grounded: state.5,
                            alive: state.6,
                        });
                    }

                    // Forward the queued input samples in one call, without
                    // re-stamping or coalescing (M6 D4). A failed call is
                    // dropped, never retried (contract §5).
                    if !self.pending_inputs.is_empty() && self.limiter.allow() {
                        let sample = |input: ClientInput| InputSample {
                            seq: input.seq,
                            move_x: input.move_dir[0],
                            move_y: input.move_dir[1],
                            yaw: input.yaw,
                            sprint: input.sprint,
                            jump: input.jump,
                        };
                        let inputs: Vec<_> = self.pending_inputs.drain(..).map(sample).collect();
                        let count = inputs.len() as u64;
                        let sent = conn.reducers.submit_inputs(self.input_epoch, inputs);
                        if sent.is_ok() {
                            self.inputs_sent += count;
                        }
                    }
                }

                // Clock sync ping (plan D5): one in flight; a new ping
                // abandons an unanswered one.
                let ping_due = self
                    .last_ping
                    .is_none_or(|t| t.elapsed().as_secs_f32() >= PING_INTERVAL_SECS);
                if ping_due && self.limiter.allow() {
                    self.ping_nonce += 1;
                    if conn.reducers.ping(self.ping_nonce).is_ok() {
                        self.pending_ping = Some((self.ping_nonce, local_time_us()));
                    }
                    self.last_ping = Some(Instant::now());
                }
                let pongs: Vec<(u64, u64, u64)> = self
                    .flags
                    .pongs
                    .lock()
                    .map(|mut p| p.drain(..).collect())
                    .unwrap_or_default();
                for (nonce, server_us, recv_us) in pongs {
                    let Some((sent_nonce, send_us)) = self.pending_ping else {
                        continue;
                    };
                    if nonce != sent_nonce || recv_us < send_us {
                        continue; // stale/foreign pong
                    }
                    self.pending_ping = None;
                    out.push(NetEvent::ClockSample(ClockSample {
                        offset_us: server_us as i64 - ((send_us + recv_us) / 2) as i64,
                        rtt_us: recv_us - send_us,
                    }));
                }

                // Interest anchored on the predicted position (hint) with
                // the authoritative own row as fallback.
                if let Some(pos) = own.map(|(_, own)| [own.x, own.y]) {
                    self.pump_interest(pos);
                }
            }
            _ => {}
        }
    }
}

/// The address of a server elsewhere as a part of a file name, always with its
/// port: `http` and `https` are two servers. Escaped is every character that
/// Windows forbids there, that would read as the `-` before a `--net-id`, or
/// that differs from another one only in its case.
fn remote_server(host: &str) -> String {
    let (scheme, address) = host.split_once("://").unwrap_or(("http", host));
    let address = address.trim_end_matches('/');
    let (server, path) = address.split_at(address.find('/').unwrap_or(address.len()));
    let default_port = match scheme.to_ascii_lowercase().as_str() {
        "https" | "wss" => 443,
        _ => 80,
    };
    let with_port = server
        .rsplit_once(':')
        .and_then(|(name, port)| Some((name, port.parse().ok()?)));
    let (name, port): (_, u16) = with_port.unwrap_or((server, default_port));
    format!("{}:{port}{path}", name.to_ascii_lowercase())
        .bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'0'..=b'9' | b'.' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two servers must not take each other's logins, for a named player
    /// either.
    #[test]
    fn each_server_has_logins_of_its_own() {
        let key = |host: &str, id: Option<&str>| {
            let mut client = SpacetimeNetClient::new();
            client.net_id = id.map(String::from);
            client.credentials_key(&ModuleAddr {
                host: host.into(),
                module: "m".into(),
            })
        };
        let (one, two) = ("http://127.0.0.1:3100", "http://127.0.0.1:3101");
        assert_eq!(key(one, None), "rust-engine-m@3100");
        assert_eq!(key(one, Some("p1")), "rust-engine-m@3100-p1");
        assert_eq!(key(two, Some("p1")), "rust-engine-m@3101-p1");
        let elsewhere = "https://maincloud.spacetimedb.com";
        let file = "rust-engine-m@maincloud.spacetimedb.com%3A443";
        assert_eq!(key(elsewhere, None), file);
        assert_eq!(key(elsewhere, Some("p1")), format!("{file}-p1"));
        for same in [
            "https://Maincloud.SpacetimeDB.com/",
            "https://maincloud.spacetimedb.com:443",
        ] {
            assert_eq!(key(same, None), file, "{same}");
        }
        let servers = [
            elsewhere,
            "http://maincloud.spacetimedb.com",
            "https://maincloud.spacetimedb.com:3000",
            "https://maincloud.spacetimedb.com/eu",
            "https://maincloud.spacetimedb.com/EU",
            "http://[2001:db8::1]:3100",
            "http://3100",
        ];
        let files = servers.map(|host| key(host, None));
        for (i, file) in files.iter().enumerate() {
            // Two names that differ only in case are one file on Windows.
            let is = |other: &String| other.eq_ignore_ascii_case(file);
            assert_eq!(files.iter().position(is), Some(i), "{file}");
            assert!(!file.contains([':', '/']), "{file}");
        }
        assert_ne!(key("http://a-b", None), key("http://a", Some("b")));
    }

    /// And it is the login that the world had before it had zones.
    #[test]
    fn all_zones_of_a_world_get_one_login() {
        let key = |world: Option<&str>, module: &str| {
            let mut client = SpacetimeNetClient::new();
            client.world = world.map(String::from);
            client.net_id = Some("p1".into());
            client.credentials_key(&ModuleAddr {
                host: "http://127.0.0.1:3100".into(),
                module: module.into(),
            })
        };
        let before = "rust-engine-dev@3100-p1";
        assert_eq!(key(None, "dev"), before);
        assert_eq!(key(Some("dev"), "dev"), before);
        assert_eq!(key(Some("dev"), "dev-2"), before);
        assert_ne!(key(None, "dev-2"), before);
    }
}
