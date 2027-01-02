//! The `NetClient` seam (ADR-014): everything the game simulates or renders
//! from the network arrives as `NetEvent`s from a `NetClient` implementation.

use std::time::Duration;

use super::protocol::{ClientInput, ClockSample, EntityState, ModuleAddr, NetId, WorldSnapshot};
use super::schema::WORLD_IS_FULL;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    Offline,
    Connecting,
    /// Connected; waiting for the permanent subscription to apply.
    AwaitBaseSub,
    /// Base subscription applied; checking `config.protocol_version`.
    VersionCheck,
    /// Version accepted; `enter_world` sent, waiting for the client's `player` row.
    EnteringWorld,
    /// The client's `player` row is visible; replication live.
    InWorld,
    Disconnected,
    Reconnecting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisconnectReason {
    /// Server/client protocol mismatch — clean refusal, no retry (contract).
    VersionMismatch { server: u32, client: u32 },
    /// Another `collision_hash` (M6 D1) — client and server would
    /// simulate against different geometry. Clean refusal, no retry.
    CollisionMismatch { server: u64, client: u64 },
    /// The database is of another world than the login that was used (contract §4.1).
    WorldMismatch { server: String, client: String },
    /// This game does not have the scene that the server's world is. No retry.
    WorldMissing { scene: String },
    /// The zone that the player would be in has no room.
    WorldFull,
    /// The server did not let the player in, and says why.
    EntryRefused(String),
    /// Another connection of the same identity took the session (§4.3).
    SessionReplaced,
    /// The server took longer than a login may.
    NoAnswer,
    /// Transport-level loss (socket death, server gone).
    ConnectionLost(String),
    /// Local request.
    UserRequested,
}

impl std::fmt::Display for DisconnectReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::VersionMismatch { server, client } => write!(
                f,
                "the server speaks version {server} of the protocol, and this game version {client}"
            ),
            Self::CollisionMismatch { server, client } => write!(
                f,
                "the server's world has other collision than this game's ({server:016x}, not {client:016x})"
            ),
            Self::WorldMismatch { server, client } => write!(
                f,
                "this is a database of the world '{server}', not of '{client}'"
            ),
            Self::WorldMissing { scene } => {
                write!(f, "this game does not have the server's world '{scene}'")
            }
            Self::WorldFull => f.write_str(WORLD_IS_FULL),
            Self::EntryRefused(why) => write!(f, "the server refused: {why}"),
            Self::SessionReplaced => f.write_str("the same player joined from somewhere else"),
            Self::NoAnswer => f.write_str("the server does not answer"),
            Self::ConnectionLost(why) => write!(f, "the connection was lost: {why}"),
            Self::UserRequested => f.write_str("left the server"),
        }
    }
}

/// Events drained once per frame on the main thread. Spawn/despawn decisions
/// are made by the cache-diff replication system, not by the backend; the
/// backend only reports connection lifecycle, samples, acks and clock data.
#[derive(Debug, Clone, PartialEq)]
pub enum NetEvent {
    Connected,
    Disconnected(DisconnectReason),
    /// Replicated rows changed; full current view for the cache-diff (D3).
    Snapshot(WorldSnapshot),
    /// Tombstone evidence observed (contract §3.2). Fed from row callbacks,
    /// so destruction + GC arriving in one pump cannot erase the evidence.
    TombstoneSeen(NetId),
    /// A fresh state sample for a live entity (feeds interpolation buffers).
    StateUpdate(EntityState),
    /// Authoritative own-player state (M6 D4; contract §5: replication of the
    /// own row IS the ack). Emitted whenever the own row's simulated state or
    /// counters change — including once when the row first becomes visible —
    /// and atomically pairs `seq` (`last_applied_seq`) with the state it
    /// produced. An `epoch` change means the sequence space restarted: the
    /// game side must reset its seq counter and prediction buffer.
    OwnStateAck {
        epoch: u32,
        seq: u32,
        pos: [f32; 3],
        vel: [f32; 3],
        yaw: f32,
        grounded: bool,
        /// M7 D5: dead gates prediction + input send; respawn arrives as an
        /// epoch bump (prediction restart) with `alive` back on.
        alive: bool,
    },
    /// For reports: the client has set the clock of that zone by it already.
    ClockSample(ClockSample),
    /// A zone next to the player's own, which it only looks into. Whatever happens to
    /// it, the session goes on.
    Neighbour {
        zone_id: u32,
        what: NeighbourEvent,
    },
    /// The player was handed over, and plays in this zone from now on. The one before is a
    /// neighbour now.
    ZoneChanged(u32),
    /// Server/client build stamps differ (M9 D4). Advisory only — protocol
    /// version stays the hard gate; this catches stale deploys of the same
    /// protocol version.
    BuildMismatch {
        server: String,
        client: String,
    },
    /// The scene the server simulates (M9.6, `Config.world_scene`). Emitted
    /// once per connection, after the version/collision gates pass.
    WorldScene(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum NeighbourEvent {
    /// Its players are there, that long after they were wanted.
    Opened(Duration),
    /// The client went away from it.
    Closed,
    /// It ended, or could not be opened, and is tried again. Or nobody has answered so
    /// far: then the same attempt goes on, and may still succeed.
    Lost(String),
}

/// Backend-neutral client. The SpacetimeDB implementation lives in
/// `game_client_net`; a renet/QUIC fallback would implement the same trait.
///
/// Implementations MUST rate-limit outgoing reducer calls internally (spike
/// binding requirement 3) and MUST NOT panic on a dead connection.
pub trait NetClient {
    fn connect(&mut self, addr: &ModuleAddr);
    fn disconnect(&mut self);
    fn connection_state(&self) -> ConnectionState;
    /// Send (or coalesce toward the next send slot) one input sample.
    /// Silently dropped unless `InWorld`.
    fn send_input(&mut self, input: &ClientInput);
    /// Latest predicted own XY (M8 D2): drives the interest anchor so
    /// subscriptions lead the authoritative row instead of lagging it.
    /// Optional — without a hint the backend anchors on the own row.
    fn set_interest_hint(&mut self, _pos: [f32; 2]) {}
    /// Pump the connection and drain pending events into `out`.
    /// Called exactly once per frame on the main thread.
    fn poll(&mut self, out: &mut Vec<NetEvent>);
}
