//! Wire/row shapes as plain Rust types (backend-neutral).
//!
//! All positions are Z-up world space in meters, matching `world_grid`.
//! Server table rows live in the module crate (rows must derive SpacetimeDB
//! traits; this crate stays backend-free), and the client builds these types
//! from them: a player's state is joined from two rows.

use serde::{Deserialize, Serialize};

/// One life of a row of one zone (contract §1.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NetId {
    pub zone_id: u32,
    pub entity_id: u64,
    pub generation: u32,
}

/// Who a player or an NPC is, whichever zone has them (contract §1.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ActorId {
    /// The `character_id`, which goes along into another zone.
    Player(u64),
    /// Never leaves its zone.
    Npc { zone_id: u32, entity_id: u64 },
}

impl ActorId {
    /// Who a row of a zone is. The `character_id` of an NPC is 0.
    pub fn of_row(row: NetId, character_id: u64) -> Self {
        match character_id {
            0 => Self::Npc {
                zone_id: row.zone_id,
                entity_id: row.entity_id,
            },
            _ => Self::Player(character_id),
        }
    }

    pub fn kind(self) -> EntityKind {
        match self {
            Self::Player(_) => EntityKind::Player,
            Self::Npc { .. } => EntityKind::Npc,
        }
    }
}

/// What the log, the entity list and the target frame call them.
impl std::fmt::Display for ActorId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Player(character_id) => write!(f, "Player {character_id}"),
            Self::Npc { zone_id, entity_id } => write!(f, "NPC {zone_id}/{entity_id}"),
        }
    }
}

/// One life of an [`ActorId`]: what a target is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ActorRef {
    pub id: ActorId,
    pub generation: u32,
}

/// Whom an ability is meant for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub who: ActorRef,
    /// The zone whose row of them the client shows. For an NPC the one in its [`ActorId`] too.
    pub zone_id: u32,
}

impl Target {
    pub fn of_row(id: ActorId, row: NetId) -> Self {
        debug_assert!(!matches!(id, ActorId::Npc { zone_id, .. } if zone_id != row.zone_id));
        let generation = row.generation;
        Self {
            who: ActorRef { id, generation },
            zone_id: row.zone_id,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntityKind {
    Player,
    Npc,
}

/// One replicated state sample. `server_time_us` is when the server moved the
/// entity last — the interpolation time base (plan D5/D6). A change of a
/// player's hp alone keeps it. 0 for the own player, who is predicted.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EntityState {
    pub row: NetId,
    pub actor: ActorId,
    pub pos: [f32; 3],
    pub yaw: f32,
    pub cell_id: u64,
    /// M7: latest-value combat state — never interpolated (rides alongside
    /// the interp buffer, not through it).
    pub hp: f32,
    pub hp_max: f32,
    pub alive: bool,
    pub server_time_us: u64,
}

impl EntityState {
    pub fn as_target(&self) -> Target {
        Target::of_row(self.actor, self.row)
    }
}

/// M8 D3: far-tier sample — position only, no combat fields. Never fed to
/// the interpolation buffers; the client lerps between successive coarse
/// samples over their timestamp gap (reads as slow drift at distance).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CoarseState {
    pub row: NetId,
    pub actor: ActorId,
    pub pos: [f32; 3],
    pub server_time_us: u64,
}

/// Somebody as one zone shows them to a client: near, or from far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Seen {
    Full(EntityState),
    Coarse(CoarseState),
}

impl Seen {
    pub fn actor(&self) -> ActorId {
        match self {
            Self::Full(s) => s.actor,
            Self::Coarse(c) => c.actor,
        }
    }

    pub fn row(&self) -> NetId {
        match self {
            Self::Full(s) => s.row,
            Self::Coarse(c) => c.row,
        }
    }

    pub fn pos(&self) -> [f32; 3] {
        match self {
            Self::Full(s) => s.pos,
            Self::Coarse(c) => c.pos,
        }
    }
}

/// Complete view of the replicated entity rows currently visible to the
/// client — the cache-diff input (plan D3). Emitted by the backend on dirty
/// frames only. `own` is the local player: replication binds their row
/// to the local entity instead of proxying it (contract §2.1).
///
/// M8: tier precedence, not exclusion — an entity present in `entities`
/// (full tier) wins; a `coarse` row matters only when the full row is
/// absent. Transient dual membership during interest swaps is a supported
/// state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldSnapshot {
    pub entities: Vec<EntityState>,
    /// Far-tier rows (D3); may transiently overlap `entities`.
    pub coarse: Vec<CoarseState>,
    pub own: Option<ActorId>,
}

impl WorldSnapshot {
    /// The local player's row.
    pub fn own_state(&self) -> Option<&EntityState> {
        let own = self.own?;
        self.entities.iter().find(|s| s.actor == own)
    }
}

/// Client input sample, session-scoped (contract §5). Intent-only (M6): the
/// server queues one sample per sequence number and integrates movement
/// authoritatively — clients never send positions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ClientInput {
    /// Stamped by the `NetClient` implementation at send time (it owns the
    /// authoritative epoch from the client's `player` row); caller values ignored.
    pub epoch: u32,
    /// Owned by client prediction (M6 D4): one seq per prediction step,
    /// strictly increasing within an epoch. The backend forwards without
    /// re-stamping or coalescing.
    pub seq: u32,
    /// Desired movement direction on the XY ground plane (Z-up); the
    /// controller unit-clamps and rejects non-finite input.
    pub move_dir: [f32; 2],
    pub yaw: f32,
    pub sprint: bool,
    /// Edge-triggered (one jump per press).
    pub jump: bool,
}

/// Completed clock sync sample (plan D5): the backend finishes the NTP-style
/// ping round trip and reports the raw measurement; filtering (outlier
/// rejection, EWMA) is the client's `game_client_net::NetClock`, one per
/// connection.
///
/// `offset_us` is defined so that
/// `estimated_server_time_us = local_time_us() + offset_us`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockSample {
    /// Whose clock.
    pub zone_id: u32,
    pub offset_us: i64,
    pub rtt_us: u64,
}

/// Address of one module instance. Part of the seam so zone→module routing
/// later is a lookup, not a client rewrite (spike binding requirement 2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleAddr {
    /// e.g. [`LOCAL_HOST`](super::local::LOCAL_HOST)
    pub host: String,
    /// Database/module name, e.g. [`LOCAL_MODULE`](super::local::LOCAL_MODULE)
    pub module: String,
}

impl ModuleAddr {
    /// An error if no client can be sent there: from the form of the address, and
    /// from the names that SpacetimeDB allows for a module.
    pub fn check(&self) -> Result<(), String> {
        let Self {
            host: address,
            module,
        } = self;
        let valid_module = !module.is_empty()
            && !module.starts_with('-')
            && !module.ends_with('-')
            && !module.contains("--")
            && module
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !valid_module {
            return Err(format!(
                "invalid module name '{module}' (lowercase alphanumeric, single '-' separators)"
            ));
        }
        let host = address
            .strip_prefix("http://")
            .or_else(|| address.strip_prefix("https://"));
        if host.is_none_or(|host| {
            host.is_empty() || host.starts_with([':', '/']) || host.contains(' ')
        }) {
            return Err(format!(
                "invalid server URI '{address}' (must be http(s)://<host>)"
            ));
        }
        Ok(())
    }
}

/// What `net_config.ron` beside a packaged game holds. The package command writes
/// it and the client reads it. What it leaves out has these defaults.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NetConfig {
    pub host: String,
    pub module: String,
    /// Whether the game joins this server by itself.
    pub auto_connect: bool,
}

impl Default for NetConfig {
    fn default() -> Self {
        Self {
            host: super::local::LOCAL_HOST.to_string(),
            module: super::local::LOCAL_MODULE.to_string(),
            auto_connect: false,
        }
    }
}
