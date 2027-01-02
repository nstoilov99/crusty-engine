//! `SpacetimeNetClient`: the SpacetimeDB implementation of `NetClient`.
//!
//! State machine (plan D3): Offline → Connecting → AwaitBaseSub →
//! VersionCheck → InWorld, with any state collapsing to Disconnected.
//! SDK callbacks run inside `frame_tick()` on the game thread, but must be
//! `Send + 'static`, so they only write `Flags`; all decisions happen in
//! `poll()`.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use game_shared::border::Walls;
use game_shared::combat::{self, Abilities, Ability, AbilityId, NO_ABILITIES};
use game_shared::net::local::local_port;
use game_shared::net::protocol::{
    ActorId, ClientInput, EntityState, ModuleAddr, NetId, Seen, WorldSnapshot,
};
use game_shared::net::schema::{
    version_compatible, MAX_UNANSWERED, PROTOCOL_VERSION, WORLD_IS_FULL,
};
use game_shared::net::traits::{ConnectionState, DisconnectReason, NetClient, NetEvent};
use game_shared::world_grid::{
    cell_coord, cell_id_from_position, chunk_coord, chunk_origin, re_anchor, CHUNK_SIZE,
};
use game_shared::zones::START_ZONE;
use glam::{IVec2, Vec2, Vec3};
use spacetimedb_sdk::{credentials, DbContext, Table};

use crate::clock::NetClock;
use crate::link::{player_row, take, Interest, Link, HANDSHAKE_TIMEOUT};
use crate::module_bindings::{
    self as rows, cast_ability, connected_to, despawn_npc, dev_damage, dev_teleport, enter_world,
    run_parity_trace, submit_inputs, take_over, AbilityCooldownTableAccess, AbilityTableAccess,
    ActiveCastTableAccess, ArrivalTableAccess, BorderState, BorderTableAccess, Config,
    DbConnection, InputSample, OwnPlayer, ParityResultTableAccess, Player, ProjectileTableAccess,
    TransitTableAccess,
};
use crate::neighbours::{Neighbours, Opener};
use crate::sight::Sight;

/// Spike binding requirement 3: hard client-side cap on reducer calls.
const MAX_REDUCER_CALLS_PER_SEC: f32 = 30.0;
/// A player whom no zone has in play for that long is logged in again where they are.
const LOG_IN_AGAIN: Duration = Duration::from_secs(1);
/// And so long until the client gives up.
const LOST_BETWEEN_ZONES: Duration = Duration::from_secs(30);
/// How long a player who was let go may take to be in the next zone, if the connection to the
/// old one has ended. It admits nobody later than 2 s.
const ON_THE_WAY: Duration = Duration::from_secs(4);

/// So near a closed border somebody is held back by it.
const AT_THE_WALL_M: f32 = 0.5;

/// Whoever was last seen so near to another zone may have crossed: a far row is a second old.
const CROSSES_WITHIN_M: f32 = 10.0;

/// Monotonic local timeline in microseconds. The backend stamps ping
/// round-trips on it and `ClockSample.offset_us` is relative to it, so the
/// clock of a [`Link`] must use this same function.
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

/// A link to the zone to play in, which a thread opens, with what it takes to try again.
struct Opening {
    addr: ModuleAddr,
    key: String,
    login: Option<String>,
    answer: Receiver<Result<Link, String>>,
}

/// See [`SpacetimeNetClient::online_players`].
#[derive(Debug, Clone, Copy)]
pub struct OnlinePlayer {
    pub row: NetId,
    /// The same in every zone that has a row of them.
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
    /// What becomes `own`.
    opening: Option<Opening>,
    /// To the zone one plays in.
    own: Option<Link>,
    neighbours: Neighbours,
    /// The host of all of them.
    host: String,
    /// Latest predicted own XY from `set_interest_hint`; anchors lead the
    /// authoritative row so subscribe latency hides behind movement.
    interest_hint: Option<[f32; 2]>,
    /// The cell in the middle of what every link asks for (M8 D2). It moves only once the
    /// position is more than 8 m outside of it, so that a walk along a border changes nothing.
    anchor: Option<IVec2>,
    pending: Vec<NetEvent>,
    limiter: RateLimiter,
    enter_world_sent: bool,
    /// Queued input samples (M6 D4: one per prediction step, seq stamped by
    /// the caller). Drained in `poll`; cleared on epoch change so a rejoin
    /// can never send stale-seq inputs under the new epoch.
    pending_inputs: Vec<ClientInput>,
    /// Those sent without an answer, the newest [`MAX_UNANSWERED`]. They go along into
    /// another zone.
    unanswered: VecDeque<ClientInput>,
    inputs_sent: u64,
    pings_sent: u64,
    interest_swaps: u32,
    /// Since when no zone has the player in play, and when a login was last tried.
    between: Option<(Instant, Instant)>,
    take_overs: u32,
    /// The transfer that `take_over` was last called for.
    taken_over: u64,
    /// The neighbours that the own zone was told of.
    told_zones: Option<Vec<u32>>,
    /// The borders as the zone has them for the player, and of which zone they are. While the
    /// player is under way they stay: nobody knows yet how that ends.
    walls: Option<(u32, Walls)>,
    sight: Sight,
    /// How many handoffs the player had when a zone last had them.
    handoffs: Option<u32>,
    /// How many zones sent this login on.
    followed: usize,
    /// Kept while the rows are between two zones.
    me: Option<ActorId>,
    /// See [`Self::dev_go`].
    goal: Option<([f32; 3], Instant)>,
    /// See [`Self::without_world_events`].
    world_events: bool,
    /// See [`Self::abilities`]. With the last hash that was looked at.
    abilities: (u64, Option<Arc<Abilities>>),
    /// Epoch stamped onto outgoing inputs, mirrored from the own row.
    input_epoch: u32,
    /// Last own-row state emitted as `OwnStateAck` — `None` until the row
    /// is first seen, so the first sight always emits.
    last_own_state: Option<OwnState>,
    /// Extra key suffix so multiple local instances get distinct identities.
    net_id: Option<String>,
    /// See [`Self::set_world`].
    world: Option<String>,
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
    /// When the game polled last. While it loads its world it does not, and the server is not to
    /// blame for that time.
    polled: Instant,
}

impl SpacetimeNetClient {
    pub fn new() -> Self {
        Self {
            state: ConnectionState::Offline,
            opening: None,
            own: None,
            neighbours: Neighbours::default(),
            host: String::new(),
            interest_hint: None,
            anchor: None,
            pending: Vec::new(),
            limiter: RateLimiter::new(),
            enter_world_sent: false,
            pending_inputs: Vec::new(),
            unanswered: VecDeque::new(),
            inputs_sent: 0,
            pings_sent: 0,
            interest_swaps: 0,
            between: None,
            take_overs: 0,
            taken_over: 0,
            told_zones: None,
            walls: None,
            sight: Sight::default(),
            handoffs: None,
            followed: 0,
            me: None,
            goal: None,
            world_events: true,
            abilities: (NO_ABILITIES, None),
            input_epoch: 0,
            last_own_state: None,
            net_id: None,
            world: None,
            client_version: PROTOCOL_VERSION,
            expected_collision_hash: None,
            expected_build_id: None,
            handshake_deadline: None,
            polled: Instant::now(),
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
    }

    /// The world that the database is a zone of. All zones of a world get the same
    /// login (contract §4.1). Without it the database is a world by itself, or the
    /// start zone, which has the world's name.
    pub fn set_world(&mut self, name: String) {
        self.world = Some(name);
    }

    /// Test hook: pretend to be a different protocol version.
    pub fn set_client_version(&mut self, version: u32) {
        self.client_version = version;
    }

    /// Dev/test hook for the unauthenticated `dev_teleport` reducer:
    /// teleports the caller's own player (acceptance tests cross cell
    /// borders deterministically with this). Into a neighbour's zone it is a handoff, and
    /// refused while the border is closed.
    pub fn dev_teleport(&mut self, pos: [f32; 3]) {
        self.goal = None;
        self.teleport(pos);
    }

    fn teleport(&self, pos: [f32; 3]) {
        if let Some(conn) = self.conn() {
            let _ = conn.reducers.dev_teleport(pos[0], pos[1], pos[2]);
        }
    }

    /// Dev/test: [`Self::dev_teleport`] to any place in the player's zone or a neighbour's.
    /// Into a neighbour's it goes by way of the border, and tries again until the player is
    /// there.
    pub fn dev_go(&mut self, pos: [f32; 3]) {
        self.goal = Some((pos, Instant::now()));
    }

    /// Whether [`Self::dev_go`] is not over yet. Who walks meanwhile does not arrive.
    pub fn dev_goes(&self) -> bool {
        self.goal.is_some()
    }

    /// Part of `poll`, while the player is in play at `at`.
    fn pump_goal(&mut self, at: [f32; 3]) {
        let (Some((goal, next)), Some(own)) = (self.goal, &self.own) else {
            return;
        };
        if Instant::now() < next {
            return;
        }
        let (to, here) = (Vec3::from(goal), own.zone_id());
        let far = |place: Vec3| (place - Vec3::from(at)).truncate().length() > 0.25;
        let zones = own.zones();
        let owns = |zone: &&rows::Zone| zone.cells.contains(&cell_id_from_position(to.x, to.y));
        let there = zones.iter().find(owns).map(|zone| zone.zone_id);
        let mut next = to;
        if there.is_some() && there != here {
            // Over the border, or to it. So deep that it is no place of the zone beside it.
            let through = there.filter(|zone| self.crosses_to(*zone)).or(here);
            let zone = zones.iter().find(|zone| Some(zone.zone_id) == through);
            let places = zone.iter().flat_map(|zone| &zone.cells).map(|cell| {
                let low = chunk_origin(cell_coord(*cell)) + 5.0;
                to.truncate().clamp(low, low + CHUNK_SIZE - 10.0)
            });
            let distance = |place: &Vec2| place.distance_squared(to.truncate());
            let nearest = places.min_by(|a, b| distance(a).total_cmp(&distance(b)));
            next = nearest.map_or(to, |place| place.extend(to.z));
        } else if !far(to) {
            self.goal = None;
            return;
        }
        if far(next) {
            self.teleport(next.to_array());
        }
        self.goal = Some((goal, Instant::now() + Duration::from_millis(100)));
    }

    /// Whether the player would be handed over to this zone now: the server goes by what it was
    /// told. The walls are ahead of that, see [`Self::pump_walls`].
    pub fn crosses_to(&self, zone: u32) -> bool {
        let told = self.told_zones.as_ref().is_some_and(|z| z.contains(&zone));
        told && self.border(zone) == Some(BorderState::Open)
    }

    fn border(&self, zone: u32) -> Option<BorderState> {
        let border = self.conn()?.db.border().zone_id().find(&zone)?;
        Some(border.state)
    }

    /// For the prediction, which has to stop where the server does. `None` if the zone has no
    /// neighbour.
    pub fn walls(&self) -> Option<&Walls> {
        self.walls.as_ref().map(|(_, walls)| walls)
    }

    /// The zone whose closed border keeps the player from walking on, and why.
    pub fn held_back(&self) -> Option<(u32, Closed)> {
        let [x, y] = self.interest_hint?;
        let zone = self
            .walls()?
            .closed_near(Vec3::new(x, y, 0.0), AT_THE_WALL_M)?;
        let why = match self.border(zone) {
            Some(BorderState::Full) => Closed::Full,
            // On the way to another zone the walls stay, and it may have opened since.
            Some(BorderState::Open) if self.neighbours.zones().contains(&zone) => return None,
            Some(BorderState::Open | BorderState::Silent) | None => Closed::Silent,
        };
        Some((zone, why))
    }

    /// Open are the borders that the zone has open, to those zones that the client is connected
    /// to. The server applies the same rule to the connections that it was told of.
    fn pump_walls(&mut self, in_play: bool) {
        let Some(zone) = self.zone_id() else {
            return;
        };
        if !in_play && self.walls.as_ref().is_some_and(|(of, _)| *of == zone) {
            return;
        }
        // It hears of these before it gets the inputs of this frame, or a few frames later.
        let mut open = self.neighbours.zones();
        open.retain(|zone| self.border(*zone) == Some(BorderState::Open));
        let place = self.neighbours.place(zone);
        self.walls = place.map(|place| (zone, Walls::new(place, open)));
    }

    /// Dev/test hook for the unauthenticated `despawn_npc` reducer
    /// (destroyed-vs-out-of-scope acceptance scenario).
    pub fn dev_despawn_npc(&mut self, entity_id: u64) {
        if let Some(conn) = self.conn() {
            let _ = conn.reducers.despawn_npc(entity_id);
        }
    }

    /// Dev/test hook for the unauthenticated `dev_damage` reducer
    /// (death/respawn acceptance scenarios).
    pub fn dev_damage(&mut self, entity_id: u64, amount: f32) {
        if let Some(conn) = self.conn() {
            let _ = conn.reducers.dev_damage(entity_id, amount);
        }
    }

    /// M7 D6: request a cast. Fire-and-forget — nobody is told of a refusal, by the server
    /// or here; the client observes effects (hp/mana/cooldown rows).
    ///
    /// A target in another zone is not sent: its number may be somebody else's in
    /// this one (contract §1.1).
    pub fn cast_ability(&mut self, ability_id: u16, target: Option<NetId>) {
        let Some(conn) = self.conn() else {
            return;
        };
        if target.is_none_or(|row| self.zone_id() == Some(row.zone_id)) {
            let entity_id = target.map_or(0, |row| row.entity_id);
            let _ = conn.reducers.cast_ability(ability_id, entity_id);
        }
    }

    /// The abilities that the server has now, all of one table. `None` until they are there;
    /// one without a row is taken away.
    pub fn abilities(&mut self) -> Option<Arc<Abilities>> {
        let own = self.own.as_ref()?;
        // The first rows and the first hash are the answers to two subscriptions.
        if !own.own_applied() {
            return None;
        }
        let hash = own.config()?.abilities_hash;
        // From then on they come together, in one step of the server.
        if self.abilities.0 != hash {
            self.abilities.0 = hash;
            let rows = own.conn.db.ability().iter().filter_map(ability).collect();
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
        let conn = self.conn()?;
        let (p, own) = self.own.as_ref()?.own_rows()?;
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
        self.link(row.zone_id)?
            .conn
            .db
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
        if let Some(conn) = self.conn() {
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
        let of = |link: &Link| -> Vec<_> {
            let Some(zone_id) = link.zone_id() else {
                return Vec::new();
            };
            let projectiles = link.conn.db.projectile();
            projectiles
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
        };
        self.links().flat_map(of).collect()
    }

    /// The other players in full detail who are logged in, the dead included,
    /// for the load harness.
    pub fn online_players(&self) -> Vec<OnlinePlayer> {
        let me = self.actor();
        let of = |link: &Link| -> Vec<_> {
            let Some(zone_id) = link.zone_id() else {
                return Vec::new();
            };
            let online = link
                .players()
                .into_iter()
                .filter(|(p, _)| p.session.is_some());
            online
                .map(|(p, pos)| {
                    let row = player_row(zone_id, &p);
                    OnlinePlayer {
                        row,
                        actor: ActorId::of_row(row, p.character_id),
                        alive: p.alive,
                        server_time_us: pos.at_micros.max(0) as u64,
                    }
                })
                .filter(|p| Some(p.actor) != me)
                .collect()
        };
        self.links().flat_map(of).collect()
    }

    fn conn(&self) -> Option<&DbConnection> {
        self.own.as_ref().map(|own| &own.conn)
    }

    /// The zone one plays in and those one looks into.
    fn links(&self) -> impl Iterator<Item = &Link> {
        self.own.iter().chain(self.neighbours.used())
    }

    fn link(&self, zone_id: u32) -> Option<&Link> {
        self.links().find(|link| link.zone_id() == Some(zone_id))
    }

    /// The zone one plays in.
    pub fn zone_id(&self) -> Option<u32> {
        self.own.as_ref()?.zone_id()
    }

    /// The clock of a zone whose rows are here. Everything that a row says about time is
    /// by the clock of its zone.
    pub fn clock(&self, zone_id: u32) -> Option<&NetClock> {
        self.link(zone_id).map(|link| &link.clock)
    }

    /// Who one is, once in the world.
    pub fn actor(&self) -> Option<ActorId> {
        self.me
    }

    /// Pings sent so far to the zones played in, over all connections; a returned one arrives as `NetEvent::ClockSample`.
    pub fn pings_sent(&self) -> u64 {
        self.pings_sent
    }

    /// Inputs handed to the connection so far, without those a new epoch
    /// dropped or the rate limit still holds back.
    pub fn inputs_sent(&self) -> u64 {
        self.inputs_sent
    }

    /// Dev/test hook: replay the embedded parity trace inside the WASM
    /// module (M6 D5); the result upserts into `parity_result`.
    pub fn dev_run_parity_trace(&mut self, trace_id: &str) {
        if let Some(conn) = self.conn() {
            let _ = conn.reducers.run_parity_trace(trace_id.to_string());
        }
    }

    /// Dev/test reader for the WASM-side replay result:
    /// `(steps, end_pos, state_hash)`.
    pub fn dev_parity_result(&self, trace_id: &str) -> Option<(u32, [f32; 3], u64)> {
        let conn = self.conn()?;
        conn.db
            .parity_result()
            .trace_id()
            .find(&trace_id.to_string())
            .map(|r| (r.steps, [r.end_x, r.end_y, r.end_z], r.state_hash))
    }

    pub fn identity_hex(&self) -> Option<String> {
        self.conn()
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

    /// Connects with a stored login, or as somebody new without one. The login that it hands out is stored under
    /// `key`.
    fn connect_as(&mut self, addr: &ModuleAddr, key: String, login: Option<String>) {
        self.pending.clear();
        self.host = addr.host.clone();
        let (file, stored) = (key.clone(), login.clone());
        let on_login = move |login: &str| {
            // Not again when it is the same: another client that reads the
            // file just then would find it empty and be somebody new.
            if stored.as_deref() != Some(login) {
                if let Err(e) = credentials::File::new(file).save(login) {
                    log::warn!("failed to persist credentials: {e}");
                }
            }
        };
        let (host, database) = (addr.host.clone(), addr.module.clone());
        let answer = match Link::open(host, database, login.clone(), self.world_events, on_login) {
            Ok(answer) => answer,
            Err(why) => return self.cannot_connect(why),
        };
        self.state = ConnectionState::Connecting;
        self.polled = Instant::now();
        self.handshake_deadline = Some(self.polled + HANDSHAKE_TIMEOUT);
        let addr = addr.clone();
        self.opening = Some(Opening {
            addr,
            key,
            login,
            answer,
        });
    }

    /// Takes the link once it is open. The server refuses a login in the handshake, so a
    /// refusal is an error of `build()` and never reaches `on_connect_error`. The login is
    /// deleted then, unless another client has stored a newer one meanwhile.
    fn pump_opening(&mut self) {
        let Some(opening) = &self.opening else {
            return;
        };
        let result = match opening.answer.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("nobody opened it".to_string()),
        };
        let Some(Opening {
            addr, key, login, ..
        }) = self.opening.take()
        else {
            return;
        };
        match result {
            Ok(own) => self.own = Some(own),
            // Contract §4.1. An attempt without a token is the last one, even when
            // the file cannot be deleted.
            Err(e) if login.is_some() && e.contains("401 Unauthorized") => {
                log::warn!("stored login refused; connecting with a new one");
                let stored = credentials::File::new(key.clone()).load().ok().flatten();
                let newer = stored.filter(|stored| Some(stored) != login.as_ref());
                if newer.is_none() {
                    Self::delete_credentials(&key);
                }
                self.connect_as(&addr, key, newer);
            }
            Err(e) => self.cannot_connect(e),
        }
    }

    fn cannot_connect(&mut self, why: String) {
        self.teardown();
        let why = DisconnectReason::ConnectionLost(format!("connect failed: {why}"));
        self.pending.push(NetEvent::Disconnected(why));
    }

    fn teardown(&mut self) {
        self.handshake_deadline = None;
        self.neighbours = Neighbours::default();
        self.anchor = None;
        // Where one was is not where one comes back.
        self.interest_hint = None;
        self.enter_world_sent = false;
        self.abilities = (NO_ABILITIES, None);
        self.pending_inputs.clear();
        self.unanswered.clear();
        self.input_epoch = 0;
        self.last_own_state = None;
        (self.between, self.told_zones, self.me) = (None, None, None);
        (self.handoffs, self.taken_over, self.walls) = (None, 0, None);
        self.sight = Sight::default();
        self.followed = 0;
        (self.own, self.opening) = (None, None);
        self.state = ConnectionState::Disconnected;
    }

    /// Ends the session, or the login, from this side.
    pub fn leave(&mut self, why: DisconnectReason) {
        if self.own.is_none() && self.opening.is_none() {
            return;
        }
        self.teardown();
        self.pending.push(NetEvent::Disconnected(why));
    }

    fn fail(&mut self, out: &mut Vec<NetEvent>, reason: DisconnectReason) {
        out.push(NetEvent::Disconnected(reason));
        self.teardown();
    }

    /// M8 D2 interest pump: every link asks for the cells around one anchor. That follows
    /// the *predicted* position when a hint is set, the authoritative own row otherwise.
    fn pump_interest(&mut self, own_pos: [f32; 2]) {
        let pos = Vec2::from(self.interest_hint.unwrap_or(own_pos));
        let moved = |anchor| re_anchor(anchor, pos).unwrap_or(anchor);
        let first = || chunk_coord(pos.extend(0.0));
        let anchor = self.anchor.map_or_else(first, moved);
        self.anchor = Some(anchor);
        if let Some(own) = &mut self.own {
            let zone = own.zone_id();
            let interest = Interest {
                anchor,
                cells: zone.and_then(|zone| self.neighbours.area(zone)),
            };
            self.interest_swaps += u32::from(own.ask_for(interest));
            if let Some((p, _)) = own.own_rows() {
                own.ask_for_cooldowns(p.entity_id);
            }
        }
    }

    fn pump_neighbours(&mut self, out: &mut Vec<NetEvent>) {
        let (Some(own), Some(anchor)) = (&self.own, self.anchor) else {
            return;
        };
        let login = own.flags.login.lock().ok().and_then(|l| l.clone());
        if let (Some(playing), Some(login)) = (own.zone_id(), login) {
            let opener = Opener {
                host: &self.host,
                login: &login,
                world_events: self.world_events,
            };
            let going_to = own.sent_to();
            self.neighbours
                .pump(playing, going_to, anchor, &opener, out);
        }
    }

    /// Who is there, of all links in one, if that has changed. The snapshot comes before
    /// the samples, so that a sample can never reach the game before the proxy it belongs
    /// to exists (plan D6).
    fn tell_rows(&mut self, out: &mut Vec<NetEvent>) {
        let Some(own) = &self.own else {
            return;
        };
        let row = own.zone_id().zip(own.own_rows());
        let row = row.map(|(zone_id, (p, own))| own_state(zone_id, &p, &own));
        // The player is in the next zone, whose rows are not here yet.
        if row.is_none() && self.me.is_some() {
            return;
        }
        let now = Instant::now();
        let changed = self.neighbours.take_dirty() | own.flags.take_dirty();
        let dirty = changed || self.sight.is_over(now);
        self.me = row.as_ref().map(|row| row.actor);
        if !self.world_events {
            return;
        }
        if dirty {
            let me = self.me;
            let mut world = WorldSnapshot {
                entities: row.into_iter().collect(),
                coarse: Vec::new(),
                own: me,
            };
            let mut players = Vec::new();
            for link in self.links() {
                link.add_rows(me, &mut players, &mut world);
            }
            let mut sight = std::mem::take(&mut self.sight);
            sight.look(players, |seen| self.may_cross(seen), now, &mut world);
            self.sight = sight;
            out.push(NetEvent::Snapshot(world));
        }
        for link in self.links() {
            let samples = take(&link.flags.samples);
            out.extend(samples.into_iter().map(NetEvent::StateUpdate));
        }
    }

    /// Whether somebody whose row is gone is in the next zone by now, whose row is on the way:
    /// they were at the border, and nothing else explains it.
    fn may_cross(&self, seen: &Seen) -> bool {
        let zone = seen.row().zone_id;
        let place = self.neighbours.place(zone);
        place.is_some_and(|place| place.near_border(seen.pos().into(), CROSSES_WITHIN_M))
            && self.link(zone).is_some_and(|link| link.should_show(seen))
    }

    /// Completed interest swaps in the zones played in, over all connections (for tests and reports).
    pub fn interest_swap_count(&self) -> u32 {
        self.interest_swaps
    }

    /// How often a zone gave the player back to this client: after every handoff, also one that
    /// was rolled back (for tests and reports).
    pub fn take_over_count(&self) -> u32 {
        self.take_overs
    }

    /// The zone that has the player after the most handoffs is the one to play in.
    fn follow_player(&mut self, out: &mut Vec<NetEvent>) {
        let Some(own) = &mut self.own else {
            return;
        };
        // While it is not known how a handoff ended, both zones have them.
        if let Some((p, _)) = own.own_rows() {
            self.handoffs = Some(p.handoffs);
        }
        if let Some(zone_id) = self.neighbours.with_player(self.handoffs) {
            self.neighbours.change_places(zone_id, own);
            self.neighbours.set_world(own);
            own.flags.mark_dirty();
            self.told_zones = None;
            out.push(NetEvent::ZoneChanged(zone_id));
        }
    }

    /// Nobody plays the player just now: a zone let them go, or has them and waits for this
    /// client. An error is the end.
    fn come_back(&mut self, p: Option<&Player>) -> Result<(), DisconnectReason> {
        let now = Instant::now();
        let (since, tried) = *self.between.get_or_insert((now, now));
        let Some(own) = &self.own else {
            return Ok(());
        };
        if since.elapsed() > LOST_BETWEEN_ZONES {
            let why = "no zone has the player".to_string();
            return Err(DisconnectReason::ConnectionLost(why));
        }
        let Some(p) = p else {
            return Ok(());
        };
        // Somebody else has logged in since, and left again.
        if p.epoch != self.input_epoch {
            return Err(DisconnectReason::SessionReplaced);
        }
        let db = &own.conn.db;
        if db.transit().player().find(&p.owner_identity).is_some() {
            return Ok(());
        }
        if let Some(arrival) = db.arrival().player().find(&p.owner_identity) {
            if arrival.transfer != self.taken_over && self.limiter.allow() {
                let pending = self.mark_sent();
                let inputs = self.unanswered.iter().map(sample).collect();
                let reducers = self.conn().map(|conn| &conn.reducers);
                let zones = self.neighbours.zones();
                let take_over = |r: &rows::RemoteReducers| {
                    r.take_over(arrival.transfer, p.epoch, zones.clone(), inputs)
                };
                if matches!(reducers.map(take_over), Some(Ok(()))) {
                    self.told_zones = Some(zones);
                    self.taken_over = arrival.transfer;
                    self.take_overs += 1;
                    self.inputs_sent += pending;
                }
            }
        } else if tried.elapsed() > LOG_IN_AGAIN && self.limiter.allow() {
            // It came too late for that, or the zone forgot it.
            self.between = Some((since, now));
            let _ = own.conn.reducers.enter_world();
            self.told_zones = None;
        }
        Ok(())
    }

    /// Whether `take_over` is under way.
    fn takes_over(&self, p: &Player) -> bool {
        let arrival = |c: &DbConnection| c.db.arrival().player().find(&p.owner_identity);
        let arrival = self.conn().and_then(arrival);
        arrival.is_some_and(|arrival| arrival.transfer == self.taken_over)
    }

    /// Everything of `poll` that is about a client in the world.
    fn play(&mut self, out: &mut Vec<NetEvent>) {
        self.pump_neighbours(out);
        self.follow_player(out);
        let Some(own) = &self.own else {
            return;
        };
        let row = own.own_rows();
        // Session revocation (contract §4.3): another connection of the same identity took
        // over. A zone that let the player go names none.
        let session = row.as_ref().and_then(|(p, _)| p.session);
        if session.is_some() && session != own.conn.try_connection_id() {
            self.fail(out, DisconnectReason::SessionReplaced);
            return;
        }
        let in_play = session.is_some();
        // The zone plays them already, before the client hears of it.
        let takes_over = !in_play && row.as_ref().is_some_and(|(p, _)| self.takes_over(p));
        self.pump_walls(in_play || takes_over);
        if in_play {
            self.between = None;
        } else {
            if let Err(reason) = self.come_back(row.as_ref().map(|(p, _)| p)) {
                self.fail(out, reason);
                return;
            }
        }
        self.tell_rows(out);
        let Some((p, own)) = row else {
            return;
        };
        // Row epoch change (rejoin) restarts the sequence space
        // (contract §5). Drop queued inputs — their seqs belong
        // to the old epoch.
        if p.epoch != self.input_epoch {
            self.input_epoch = p.epoch;
            self.pending_inputs.clear();
            self.unanswered.clear();
            // It may have come back to life far from there.
            self.interest_hint = None;
        }
        self.tell_ack(&p, &own, out);
        if in_play {
            self.tell_zones();
            self.send_inputs(p.epoch);
            self.pump_goal([own.x, own.y, own.z]);
        } else if self.takes_over(&p) {
            // Right behind it. With a slow connection its answer would come so late that the
            // inputs until then are more than the zone queues. They may lead to a border whose
            // other side this client has lost meanwhile.
            self.tell_zones();
            self.send_inputs(p.epoch);
        }
        self.pump_interest([own.x, own.y]);
    }

    /// Replication of the own rows IS the ack (M6 D4): emit whenever their simulated state or
    /// counters change, including the first time they are seen.
    fn tell_ack(&mut self, p: &Player, own: &OwnPlayer, out: &mut Vec<NetEvent>) {
        let state: OwnState = (
            p.epoch,
            own.last_applied_seq,
            [own.x, own.y, own.z],
            [own.vx, own.vy, own.vz],
            own.yaw,
            own.grounded,
            p.alive,
        );
        if self.last_own_state == Some(state) {
            return;
        }
        self.last_own_state = Some(state);
        self.unanswered.retain(|input| input.seq > state.1);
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

    /// The zone hands the player over only to those that the client is connected to.
    fn tell_zones(&mut self) {
        let zones = self.neighbours.zones();
        if self.told_zones.as_ref() == Some(&zones) || !self.limiter.allow() {
            return;
        }
        let told = self.conn().map(|c| c.reducers.connected_to(zones.clone()));
        if matches!(told, Some(Ok(()))) {
            self.told_zones = Some(zones);
        }
    }

    /// The queued inputs are on their way, and wait for their answer. Returns how many.
    fn mark_sent(&mut self) -> u64 {
        let count = self.pending_inputs.len() as u64;
        self.unanswered.extend(self.pending_inputs.drain(..));
        let old = self.unanswered.len().saturating_sub(MAX_UNANSWERED);
        self.unanswered.drain(..old);
        count
    }

    /// Forwards the queued input samples in one call, without re-stamping or coalescing
    /// (M6 D4). A failed call is dropped, never retried (contract §5).
    fn send_inputs(&mut self, epoch: u32) {
        if self.pending_inputs.is_empty() || !self.limiter.allow() {
            return;
        }
        let inputs: Vec<_> = self.pending_inputs.iter().map(sample).collect();
        let count = self.mark_sent();
        let sent = self.conn().map(|c| c.reducers.submit_inputs(epoch, inputs));
        if matches!(sent, Some(Ok(()))) {
            self.inputs_sent += count;
        }
    }

    /// The zone that was asked sent the player somewhere else: the login goes on there
    /// (ADR 0006, decision 6).
    fn log_in_at(&mut self, zone_id: u32, out: &mut Vec<NetEvent>) {
        let Some(own) = &self.own else {
            return;
        };
        let zone = own.zones().into_iter().find(|z| z.zone_id == zone_id);
        let login = own.flags.login.lock().ok().and_then(|login| login.clone());
        // Nobody is sent through more zones than there are.
        let Some(zone) = zone.filter(|_| self.followed < own.zones().len()) else {
            let why = format!("the player is in zone {zone_id}, and nobody knows where that is");
            self.fail(out, DisconnectReason::EntryRefused(why));
            return;
        };
        let followed = self.followed + 1;
        self.teardown();
        self.followed = followed;
        let addr = ModuleAddr {
            host: self.host.clone(),
            module: zone.database_name,
        };
        let key = self.credentials_key(&addr);
        self.connect_as(&addr, key, login);
        out.append(&mut self.pending);
    }
}

/// Why a border is closed, for the player who stands at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// There is no room for them beyond it.
    Full,
    /// That zone does not answer, or not this client.
    Silent,
}

impl Default for SpacetimeNetClient {
    fn default() -> Self {
        Self::new()
    }
}

impl NetClient for SpacetimeNetClient {
    fn connect(&mut self, addr: &ModuleAddr) {
        if self.own.is_some() || self.opening.is_some() {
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
        self.leave(DisconnectReason::UserRequested);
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
        self.pump_opening();
        out.append(&mut self.pending);

        // M9.6: every state before `InWorld` waits for the server, which may never answer.
        let now = Instant::now();
        let away = now - std::mem::replace(&mut self.polled, now);
        let away = away.saturating_sub(Duration::from_secs(1));
        self.handshake_deadline = self.handshake_deadline.map(|it| it + away);
        if self.handshake_deadline.is_some_and(|d| now > d) {
            self.fail(out, DisconnectReason::NoAnswer);
            return;
        }
        let Some(own) = self.own.as_mut() else {
            return;
        };

        if let Err(why) = own.tick() {
            // The next zone may have the player already, or soon.
            let (zone, on_the_way) = (own.zone_id(), own.sent_to().is_some());
            self.pump_neighbours(out);
            self.follow_player(out);
            if self.zone_id() == zone {
                let now = Instant::now();
                let (since, _) = *self.between.get_or_insert((now, now));
                if !on_the_way || since.elapsed() > ON_THE_WAY {
                    self.fail(out, DisconnectReason::ConnectionLost(why));
                }
                return;
            }
        }
        let Some(own) = self.own.as_mut() else {
            return;
        };

        // Tombstone evidence is drained in every state (contract §3.2):
        // destruction + GC arriving in one pump must still reach the client.
        let evidence = take(&own.flags.tombstones);
        out.extend(evidence.into_iter().map(NetEvent::TombstoneSeen));

        // The server may switch to other collision at any time after the check.
        let checked = matches!(
            self.state,
            ConnectionState::EnteringWorld | ConnectionState::InWorld
        );
        if checked && own.flags.take_world_changed() {
            self.neighbours.set_world(own);
            let config = own.config();
            if let Some(reason) =
                config.and_then(|c| other_collision(self.expected_collision_hash, &c))
            {
                self.fail(out, reason);
                return;
            }
        }
        let Some(own) = self.own.as_mut() else {
            return;
        };
        if own.base_applied() {
            let limiter = &mut self.limiter;
            self.pings_sent += u64::from(own.ping(|| limiter.allow()));
        }
        out.extend(own.clock_samples().into_iter().map(NetEvent::ClockSample));
        match self.state {
            ConnectionState::Connecting => {
                if own.connected() {
                    own.subscribe_base();
                    self.state = ConnectionState::AwaitBaseSub;
                }
            }
            ConnectionState::AwaitBaseSub => {
                if own.base_applied() && own.own_applied() {
                    self.state = ConnectionState::VersionCheck;
                }
            }
            ConnectionState::VersionCheck => {
                let Some(config) = own.config() else {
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
                if let Some(reason) = other_collision(self.expected_collision_hash, &config) {
                    self.fail(out, reason);
                    return;
                }
                // Before the server is asked for a character: it would be one of a
                // login that nobody uses there.
                let start = own.zones().into_iter().find(|z| z.zone_id == START_ZONE);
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
                let first = self.followed == 0;
                // M9 D4: soft stamp — warn-only; protocol version above is
                // the hard gate.
                if let Some(expected) = self.expected_build_id.as_ref().filter(|_| first) {
                    if &config.build_id != expected {
                        out.push(NetEvent::BuildMismatch {
                            server: config.build_id.clone(),
                            client: expected.clone(),
                        });
                    }
                }
                // M9.6: gates passed — announce the server's world so the
                // game can load the matching scene.
                if first {
                    out.push(NetEvent::WorldScene(config.world_scene.clone()));
                }
                self.neighbours.set_world(own);
                self.state = ConnectionState::EnteringWorld;
            }
            ConnectionState::EnteringWorld => {
                // Liveness-guarded (we only get here past the disconnect
                // checks) and rate-limited like every reducer call.
                if !self.enter_world_sent {
                    // The zone does not know yet where the player ends up.
                    let me = own.conn.try_identity();
                    let transit = own.conn.db.transit();
                    if me.is_some_and(|me| transit.player().find(&me).is_some()) {
                        return;
                    }
                    if let Some(zone_id) = own.sent_to() {
                        self.log_in_at(zone_id, out);
                        return;
                    }
                    if !self.limiter.allow() {
                        return;
                    }
                    let flags = own.flags.clone();
                    let sent = own.conn.reducers.enter_world_then(move |_, result| {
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
                if let Some(why) = take(&own.flags.refused) {
                    if own.sent_to().is_some() {
                        // They went there in the meantime.
                        self.enter_world_sent = false;
                        return;
                    }
                    let why = match why == WORLD_IS_FULL {
                        true => DisconnectReason::WorldFull,
                        false => DisconnectReason::EntryRefused(why),
                    };
                    self.fail(out, why);
                    return;
                }
                // Wait for OUR session on the own row, not just the row: a
                // stale row from a previous connection would otherwise trip
                // the InWorld session-replaced check before our own
                // `enter_world` round-trips.
                let conn = &own.conn;
                let row = own
                    .own_rows()
                    .filter(|(p, _)| p.session.is_some() && p.session == conn.try_connection_id());
                if let Some((_, row)) = row {
                    // The own row carries the authoritative position, so the
                    // first interest subscription can only start here.
                    self.pump_interest([row.x, row.y]);
                    let Some(own) = self.own.as_ref().filter(|own| own.sees()) else {
                        return;
                    };
                    self.state = ConnectionState::InWorld;
                    self.handshake_deadline = None;
                    self.neighbours.set_world(own);
                    own.flags.mark_dirty();
                    out.push(NetEvent::Connected);
                }
            }
            ConnectionState::InWorld => self.play(out),
            _ => {}
        }
    }
}

/// Exact, and there even while the area around the player is not.
fn own_state(zone_id: u32, p: &Player, own: &OwnPlayer) -> EntityState {
    let row = player_row(zone_id, p);
    EntityState {
        row,
        actor: ActorId::of_row(row, p.character_id),
        pos: [own.x, own.y, own.z],
        yaw: own.yaw,
        cell_id: p.cell_id,
        hp: p.hp,
        hp_max: p.hp_max,
        alive: p.alive,
        server_time_us: 0, // the own player is predicted, not interpolated
    }
}

/// M6 D1: refuse to simulate against different geometry. A server without
/// any (0) lets nobody in and says so itself.
fn other_collision(client: Option<u64>, config: &Config) -> Option<DisconnectReason> {
    let (server, client) = (config.collision_manifest_hash, client?);
    (server != 0 && server != client)
        .then_some(DisconnectReason::CollisionMismatch { server, client })
}

fn sample(input: &ClientInput) -> InputSample {
    InputSample {
        seq: input.seq,
        move_x: input.move_dir[0],
        move_y: input.move_dir[1],
        yaw: input.yaw,
        sprint: input.sprint,
        jump: input.jump,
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

    /// The game goes on meanwhile, and hears of it in the end.
    #[test]
    fn a_server_that_never_answers_stops_nobody() {
        // It takes the connection, and says nothing.
        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let addr = ModuleAddr {
            host: format!("http://{}", server.local_addr().expect("bound")),
            module: "silent".into(),
        };
        let mut client = SpacetimeNetClient::new();
        let (started, mut events) = (Instant::now(), Vec::new());
        client.connect(&addr);
        client.poll(&mut events);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(client.connection_state(), ConnectionState::Connecting);
        assert_eq!(events, []);
        let limit = client.handshake_deadline.expect("there is a limit");
        assert!(limit - started <= HANDSHAKE_TIMEOUT + Duration::from_secs(1));

        // A game that loads its world asks nobody meanwhile.
        let long_ago = |seconds| Instant::now() - Duration::from_secs(seconds);
        (client.polled, client.handshake_deadline) = (long_ago(20), Some(long_ago(5)));
        client.poll(&mut events);
        assert_eq!(client.connection_state(), ConnectionState::Connecting);

        client.handshake_deadline = Some(started);
        client.poll(&mut events);
        let silent = NetEvent::Disconnected(DisconnectReason::NoAnswer);
        assert_eq!(events, std::slice::from_ref(&silent));
        assert_eq!(client.connection_state(), ConnectionState::Disconnected);
        // And once more, until the player has enough of it.
        client.connect(&addr);
        client.disconnect();
        client.poll(&mut events);
        let left = NetEvent::Disconnected(DisconnectReason::UserRequested);
        assert_eq!(events, [silent, left]);
    }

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
