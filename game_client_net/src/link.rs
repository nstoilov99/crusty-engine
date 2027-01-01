//! One connection to the database of one zone, with the clock of that database.
//! The zone one plays in and those next to it are seen through the same kind of link;
//! what only the player's own zone is asked (login, session, inputs, own rows) is in
//! `client.rs`.
//!
//! SDK callbacks run inside `frame_tick()` on the game thread, but must be
//! `Send + 'static`, so they only write [`Flags`].

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use game_shared::net::packed_pose::PackedPose;
use game_shared::net::protocol::{
    ActorId, ClockSample, CoarseState, EntityState, NetId, WorldSnapshot,
};
use game_shared::world_grid::{cell_key, chunk_coord, far_cells, near_cells};
use glam::IVec2;
use spacetimedb_sdk::{
    Compression, DbContext, Identity, SubscriptionHandle as _, Table, TableWithPrimaryKey,
};
use tokio::runtime::{Builder, Runtime};

use crate::clock::NetClock;
use crate::local_time_us;
use crate::module_bindings::{
    ping, Config, ConfigTableAccess, DbConnection, EntityCoarseTableAccess, MovedToTableAccess,
    Npc, NpcTableAccess, OwnPlayer, OwnPlayerTableAccess, Player, PlayerPos, PlayerPosTableAccess,
    PlayerTableAccess, RemoteTables, SubscriptionHandle, Tombstone, TombstoneTableAccess,
    TransitTableAccess, Zone, ZoneTableAccess,
};
use crate::sight::Seen;

/// M9.6: from an open socket until its players are there. Generous vs the observed WAN
/// handshake (~2 s to Maincloud) but finite, so a dead host surfaces as a disconnect.
pub(crate) const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
/// Clock sync ping cadence (plan D5).
const PING_INTERVAL: Duration = Duration::from_secs(2);

/// The one runtime of all connections of the process. With one for each, a client at a
/// corner would have four, and to drop one blocks the thread that does it.
pub(crate) fn runtime() -> Result<&'static Runtime, String> {
    const THREADS: usize = 4;
    static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();
    let new = || {
        let mut builder = Builder::new_multi_thread();
        builder.worker_threads(THREADS).thread_name("net");
        builder.enable_all().build().map_err(|e| e.to_string())
    };
    RUNTIME.get_or_init(new).as_ref().map_err(String::clone)
}

/// The zone that this database is. A database without a world has no number yet, and
/// lets nobody in.
fn zone_id(db: &RemoteTables) -> Option<u32> {
    db.config().id().find(&0)?.zone_id
}

#[derive(Default)]
pub(crate) struct Flags {
    pub connected: AtomicBool,
    pub disconnected: AtomicBool,
    pub base_applied: AtomicBool,
    own_applied: AtomicBool,
    /// The cell subscription that was asked for last is there (one at a time).
    interest_applied: AtomicBool,
    /// Replicated rows changed since the last snapshot (plan D3: callbacks
    /// only mark dirty; the cache-diff is the sole spawn/despawn authority).
    cache_dirty: AtomicBool,
    /// The `config` row or the zones changed.
    world_changed: AtomicBool,
    /// The login that the server gave, or took.
    pub login: Mutex<Option<String>>,
    /// Why the server refused `enter_world`.
    pub refused: Mutex<Option<String>>,
    /// Tombstone evidence observed by row callbacks (contract §3.2).
    pub tombstones: Mutex<Vec<NetId>>,
    /// Interpolation samples queued by player/NPC row callbacks (plan D6);
    /// drained after the snapshot so samples never precede proxy creation.
    pub samples: Mutex<Vec<EntityState>>,
    /// Answered pings: when they were sent, the server's time, when they were back.
    pongs: Mutex<Vec<(u64, u64, u64)>>,
    /// Last transport/subscription error message, if any.
    error: Mutex<Option<String>>,
}

/// What a callback left there.
pub(crate) fn take<T: Default>(from: &Mutex<T>) -> T {
    from.lock()
        .map(|mut t| std::mem::take(&mut *t))
        .unwrap_or_default()
}

impl Flags {
    pub fn set_error(&self, msg: String) {
        if let Ok(mut e) = self.error.lock() {
            *e = Some(msg);
        }
    }

    pub fn mark_dirty(&self) {
        self.cache_dirty.store(true, Ordering::Release);
    }

    pub fn take_dirty(&self) -> bool {
        self.cache_dirty.swap(false, Ordering::AcqRel)
    }

    pub fn mark_world_changed(&self) {
        self.world_changed.store(true, Ordering::Release);
    }

    pub fn take_world_changed(&self) -> bool {
        self.world_changed.swap(false, Ordering::AcqRel)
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
}

pub(crate) type Cells = BTreeSet<(i32, i32)>;

/// What a link asks its zone for (M8 D2, D3).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Interest {
    /// Everybody in full in the 3×3 cells around it, and beyond those only where they are.
    pub anchor: IVec2,
    /// Only these: where the zone's players can be. `None` is all, in a world of one zone.
    pub cells: Option<Arc<Cells>>,
}

impl Interest {
    fn owns(&self, cell: IVec2) -> bool {
        let cells = self.cells.as_ref();
        cells.is_none_or(|cells| cells.contains(&cell.into()))
    }

    /// Whether whoever is in that cell is asked for, in full or not.
    fn has(&self, cell: IVec2) -> bool {
        let mut all = near_cells(self.anchor).chain(far_cells(self.anchor));
        self.owns(cell) && all.any(|asked| asked == cell)
    }

    fn queries(&self) -> Vec<String> {
        // Rows of `active_cast` carry the caster's cell (M7 D6).
        const FULL: [&str; 5] = ["player", "player_pos", "npc", "projectile", "active_cast"];
        let of = |table: &str, cell: IVec2| {
            let key = cell_key(cell);
            format!("SELECT * FROM {table} WHERE cell_id = {key}")
        };
        let near = near_cells(self.anchor).filter(|cell| self.owns(*cell));
        let far = far_cells(self.anchor).filter(|cell| self.owns(*cell));
        let mut queries: Vec<_> = near
            .flat_map(|cell| FULL.map(|table| of(table, cell)))
            .collect();
        queries.extend(far.map(|cell| of("entity_coarse", cell)));
        queries
    }
}

pub(crate) struct Link {
    pub conn: DbConnection,
    pub flags: Arc<Flags>,
    pub clock: NetClock,
    base: Option<SubscriptionHandle>,
    /// Whose cooldowns are asked for: the client's own player in this zone.
    cooldowns: Option<(u64, SubscriptionHandle)>,
    interest: Option<(Interest, SubscriptionHandle)>,
    /// The next one: the old one goes only when this one is there, so that nothing in
    /// both is gone in between (plan D3 § 6).
    next_interest: Option<(Interest, SubscriptionHandle)>,
    last_ping: Option<Instant>,
}

impl Link {
    /// Opens one on a thread of its own: nobody knows how long the server takes, and the SDK
    /// cannot be stopped. So one that never answers keeps the thread and the socket. A link that
    /// nobody waits for any more closes there. `on_login` gets the login that the server answers
    /// with.
    pub fn open(
        host: String,
        database: String,
        login: Option<String>,
        world_events: bool,
        on_login: impl FnOnce(&str) + Send + 'static,
    ) -> Result<Receiver<Result<Self, String>>, String> {
        let (sender, answer) = mpsc::channel();
        runtime()?.spawn_blocking(move || {
            let link = Self::open_here(&host, &database, login, world_events, on_login);
            drop(sender.send(link));
        });
        Ok(answer)
    }

    /// Returns once the socket is open.
    fn open_here(
        host: &str,
        database: &str,
        login: Option<String>,
        world_events: bool,
        on_login: impl FnOnce(&str) + Send + 'static,
    ) -> Result<Self, String> {
        let flags = Arc::new(Flags::default());
        let on_connect = flags.clone();
        let on_conn_err = flags.clone();
        let on_disc = flags.clone();
        let mut on_login = Some(on_login);
        // The SDK takes the runtime that it is called in.
        let _in_runtime = runtime()?.enter();
        let conn = DbConnection::builder()
            .with_uri(host)
            .with_database_name(database)
            .with_token(login)
            // The defaults compress every message for every client and hold it
            // back until the transaction is on the server's disk. Both cost a
            // moving crowd far more time than they are worth (KNOWLEDGE.md ▸
            // Replication Cost Gotchas).
            .with_compression(Compression::None)
            .with_confirmed_reads(false)
            .on_connect(move |_conn, _identity, login| {
                if let Some(on_login) = on_login.take() {
                    on_login(login);
                }
                if let Ok(mut mine) = on_connect.login.lock() {
                    *mine = Some(login.to_string());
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
            .build()
            .map_err(|e| e.to_string())?;
        register_row_callbacks(&conn, &flags, world_events);
        Ok(Self {
            conn,
            flags,
            clock: NetClock::default(),
            base: None,
            cooldowns: None,
            interest: None,
            next_interest: None,
            last_ping: None,
        })
    }

    /// Takes in what has arrived. An error is the end of the link.
    pub fn tick(&self) -> Result<(), String> {
        let lost = self.conn.frame_tick().err();
        if lost.is_none() && !self.flags.disconnected.load(Ordering::Acquire) {
            return Ok(());
        }
        let why = take(&self.flags.error).or(lost.map(|e| e.to_string()));
        Err(why.unwrap_or_else(|| "connection closed".to_string()))
    }

    /// The server has said who this is.
    pub fn connected(&self) -> bool {
        self.flags.connected.load(Ordering::Acquire) && self.conn.try_identity().is_some()
    }

    /// Asks for what every zone tells everybody, and for what it knows of this client's own
    /// player, once.
    pub fn subscribe_base(&mut self) {
        let Some(me) = self.conn.try_identity().filter(|_| self.connected()) else {
            return;
        };
        if self.base.is_none() {
            self.subscribe("own", own_queries(me), |flags| {
                flags.own_applied.store(true, Ordering::Release);
            });
            let tables = ["config", "zone", "border", "tombstone"];
            let queries = tables.map(|table| format!("SELECT * FROM {table}"));
            let applied = |flags: &Flags| flags.base_applied.store(true, Ordering::Release);
            self.base = Some(self.subscribe("base", queries.into(), applied));
        }
    }

    pub fn base_applied(&self) -> bool {
        self.flags.base_applied.load(Ordering::Acquire)
    }

    pub fn subscribe(
        &self,
        what: &'static str,
        queries: Vec<String>,
        on_applied: impl Fn(&Flags) + Send + 'static,
    ) -> SubscriptionHandle {
        let applied = self.flags.clone();
        let errored = self.flags.clone();
        self.conn
            .subscription_builder()
            .on_applied(move |_ctx| on_applied(&applied))
            .on_error(move |_ctx, err| {
                errored.set_error(format!("{what} subscription failed: {err}"));
                errored.disconnected.store(true, Ordering::Release);
            })
            .subscribe(queries)
    }

    /// Asks for this instead of what was before, one change at a time. The SDK
    /// counts who asks for a row, so one in both sets never leaves the cache; others go
    /// without a tombstone (out of scope). Whether such a change has just ended.
    pub fn ask_for(&mut self, interest: Interest) -> bool {
        let mut swapped = false;
        if self.next_interest.is_some() && self.flags.interest_applied.load(Ordering::Acquire) {
            let old = std::mem::replace(&mut self.interest, self.next_interest.take());
            if let Some((_, old)) = old {
                let _ = old.unsubscribe();
            }
            swapped = true;
            self.flags.mark_dirty();
        }
        let now = self.interest.as_ref().map(|(now, _)| now);
        if self.next_interest.is_some() || now == Some(&interest) {
            return swapped;
        }
        self.flags.interest_applied.store(false, Ordering::Release);
        let queries = interest.queries();
        let sub = self.subscribe("interest", queries, |flags| {
            flags.interest_applied.store(true, Ordering::Release);
            flags.mark_dirty();
        });
        self.next_interest = Some((interest, sub));
        swapped
    }

    /// Asks for the cooldowns of the client's own player.
    pub fn ask_for_cooldowns(&mut self, entity_id: u64) {
        if self.cooldowns.as_ref().map(|(of, _)| *of) == Some(entity_id) {
            return;
        }
        let query = format!("SELECT * FROM ability_cooldown WHERE entity_id = {entity_id}");
        let new = self.subscribe("cooldowns", vec![query], |_| {});
        if let Some((_, old)) = self.cooldowns.replace((entity_id, new)) {
            let _ = old.unsubscribe();
        }
    }

    /// The rows of the client's own player, if this zone has any. After a handoff the zone
    /// that they left has them too, until it knows how that ended.
    pub fn own_rows(&self) -> Option<(Player, OwnPlayer)> {
        let me = self.conn.try_identity()?;
        let p = self.conn.db.player().owner_identity().find(&me)?;
        let own = self.conn.db.own_player().owner_identity().find(&me)?;
        Some((p, own))
    }

    pub fn own_applied(&self) -> bool {
        self.flags.own_applied.load(Ordering::Acquire)
    }

    /// Where this zone sends the client's player just now, or sent them.
    pub fn sent_to(&self) -> Option<u32> {
        let me = self.conn.try_identity()?;
        let db = &self.conn.db;
        let transit = db.transit().player().find(&me).map(|t| t.to_zone);
        transit.or_else(|| Some(db.moved_to().player().find(&me)?.zone_id))
    }

    /// The cells asked for first are there.
    pub fn sees(&self) -> bool {
        self.interest.is_some()
    }

    /// Sends one if it is time and `allow` says so, and says whether it did. The first has to go before the first
    /// cells are asked for: its answer would wait behind all their rows.
    ///
    /// The answer is the reducer's own. The row that it writes is one for each login,
    /// so two clients of one login would read each other's.
    pub fn ping(&mut self, allow: impl FnOnce() -> bool) -> bool {
        let due = self.last_ping.is_none_or(|t| t.elapsed() >= PING_INTERVAL);
        if !due || !allow() {
            return false;
        }
        self.last_ping = Some(Instant::now());
        let flags = self.flags.clone();
        let sent_us = local_time_us();
        // Nobody reads the number.
        let sent = self.conn.reducers.ping_then(0, move |ctx, result| {
            let server = ctx.event.timestamp.to_micros_since_unix_epoch();
            if let (Ok(Ok(())), Ok(mut pongs)) = (result, flags.pongs.lock()) {
                pongs.push((sent_us, server.max(0) as u64, local_time_us()));
            }
        });
        sent.is_ok()
    }

    /// Sets the clock by the pings that are back.
    pub fn clock_samples(&mut self) -> Vec<ClockSample> {
        let Some(zone_id) = self.zone_id() else {
            return Vec::new();
        };
        let sample = |(sent_us, server_us, back_us): (u64, u64, u64)| ClockSample {
            zone_id,
            offset_us: server_us as i64 - ((sent_us + back_us) / 2) as i64,
            rtt_us: back_us.saturating_sub(sent_us),
        };
        let samples: Vec<_> = take(&self.flags.pongs).into_iter().map(sample).collect();
        for sample in &samples {
            self.clock.add_sample(sample.offset_us, sample.rtt_us);
        }
        samples
    }

    pub fn zone_id(&self) -> Option<u32> {
        zone_id(&self.conn.db)
    }

    pub fn config(&self) -> Option<Config> {
        self.conn.db.config().id().find(&0)
    }

    /// All of the world, by their numbers.
    pub fn zones(&self) -> Vec<Zone> {
        let mut zones: Vec<_> = self.conn.db.zone().iter().collect();
        zones.sort_by_key(|zone| zone.zone_id);
        zones
    }

    /// Those in full detail, logged in or not.
    pub fn players(&self) -> Vec<(Player, PlayerPos)> {
        let player = self.conn.db.player().entity_id();
        let of = |pos: PlayerPos| Some((player.find(&pos.entity_id)?, pos));
        self.conn.db.player_pos().iter().filter_map(of).collect()
    }

    /// Adds everybody whom this link shows but `me`: the players to `players`, with the number
    /// of their handoffs, and the others to `out`.
    pub fn add_rows(
        &self,
        me: Option<ActorId>,
        players: &mut Vec<(u32, Seen)>,
        out: &mut WorldSnapshot,
    ) {
        let Some(zone_id) = self.zone_id() else {
            return;
        };
        let db = &self.conn.db;
        let is_me = |seen: &Seen| Some(seen.actor()) == me;
        let full = self.players().into_iter().map(|(p, pos)| {
            let state = player_state(zone_id, &p, &pos);
            (p.handoffs, Seen::Full(state))
        });
        players.extend(full.filter(|(_, seen)| !is_me(seen)));
        let npcs = db.npc();
        out.entities
            .extend(npcs.iter().map(|n| npc_state(zone_id, &n)));
        for c in db.entity_coarse().iter() {
            let row = NetId {
                zone_id,
                entity_id: c.entity_id,
                generation: c.generation,
            };
            let state = CoarseState {
                row,
                actor: ActorId::of_row(row, c.character_id),
                pos: [c.x, c.y, c.z],
                server_time_us: c.updated_micros.max(0) as u64,
            };
            match state.actor {
                ActorId::Npc { .. } => out.coarse.push(state),
                _ if is_me(&Seen::Far(state)) => {}
                _ => players.push((c.handoffs, Seen::Far(state))),
            }
        }
    }

    /// Whether this zone would show somebody who is there and did not die.
    pub fn should_show(&self, seen: &Seen) -> bool {
        let (row, at) = (seen.row(), chunk_coord(seen.pos().into()));
        let asks = self.interest.as_ref().is_some_and(|(i, _)| i.has(at));
        let dead = self.conn.db.tombstone().entity_id().find(&row.entity_id);
        asks && dead.is_none_or(|dead| dead.generation < row.generation)
    }
}

fn own_queries(me: Identity) -> Vec<String> {
    let me = me.to_hex();
    vec![
        "SELECT * FROM ability".to_string(),
        format!("SELECT * FROM account WHERE identity = 0x{me}"),
        format!("SELECT * FROM player WHERE owner_identity = 0x{me}"),
        format!("SELECT * FROM own_player WHERE owner_identity = 0x{me}"),
        format!("SELECT * FROM transit WHERE player = 0x{me}"),
        format!("SELECT * FROM arrival WHERE player = 0x{me}"),
        format!("SELECT * FROM moved_to WHERE player = 0x{me}"),
        // Dev/test only (≤10 tiny rows): WASM parity replay results.
        "SELECT * FROM parity_result".to_string(),
    ]
}

pub(crate) fn player_row(zone_id: u32, p: &Player) -> NetId {
    NetId {
        zone_id,
        entity_id: p.entity_id,
        generation: p.generation,
    }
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
    let row = player_row(zone_id, p);
    EntityState {
        row,
        actor: ActorId::of_row(row, p.character_id),
        pos: at.to_array(),
        yaw,
        cell_id: pos.cell_id,
        hp: p.hp,
        hp_max: p.hp_max,
        alive: p.alive,
        server_time_us: pos.at_micros.max(0) as u64,
    }
}

/// The runtime goes on, so the socket has to be told.
impl Drop for Link {
    fn drop(&mut self) {
        // This only asks for it, and the tick does it.
        let _ = self.conn.disconnect();
        let _ = self.conn.frame_tick();
    }
}

fn npc_state(zone_id: u32, n: &Npc) -> EntityState {
    let row = NetId {
        zone_id,
        entity_id: n.entity_id,
        generation: n.generation,
    };
    EntityState {
        row,
        actor: ActorId::of_row(row, 0),
        pos: [n.x, n.y, n.z],
        yaw: n.yaw,
        cell_id: n.cell_id,
        hp: n.hp,
        hp_max: n.hp_max,
        alive: n.alive,
        server_time_us: n.last_update_micros.max(0) as u64,
    }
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
            Some(player_state(zone_id(db)?, p, &pos))
        });
        sample_on!(
            conn.db.player_pos(),
            |db: &RemoteTables, pos: &PlayerPos| {
                let p = db.player().entity_id().find(&pos.entity_id)?;
                Some(player_state(zone_id(db)?, &p, pos))
            }
        );
        sample_on!(conn.db.npc(), |db: &RemoteTables, n: &Npc| {
            Some(npc_state(zone_id(db)?, n))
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
    // Other zones can come without another `config`.
    let changed = |flags: &Arc<Flags>| {
        let f = flags.clone();
        move || f.mark_world_changed()
    };
    let f = changed(flags);
    conn.db.config().on_insert(move |_, _| f());
    let f = changed(flags);
    conn.db.config().on_update(move |_, _, _| f());
    let f = changed(flags);
    conn.db.zone().on_insert(move |_, _| f());
    let f = changed(flags);
    conn.db.zone().on_update(move |_, _, _| f());
    let f = changed(flags);
    conn.db.zone().on_delete(move |_, _| f());
    let f = flags.clone();
    conn.db
        .tombstone()
        .on_insert(move |ctx, row| f.push_tombstone(&ctx.db, row));
    let f = flags.clone();
    conn.db
        .tombstone()
        .on_update(move |ctx, _, row| f.push_tombstone(&ctx.db, row));
}
