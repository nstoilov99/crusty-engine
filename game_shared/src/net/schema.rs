//! Protocol schema constants and pure acceptance rules.
//!
//! Single source of truth for client and server module; bump
//! `PROTOCOL_VERSION` manually and deliberately on any wire/table change.

use super::protocol::{ActorId, ActorRef};
use uuid::Uuid;

/// v13: M17.6, `cast_ability` takes a `Target`, a projectile is named by its attack, and zones tell
/// each other of attacks over a border.
pub const PROTOCOL_VERSION: u32 = 13;

/// The scene that the server's module simulates, below `content/`. The server
/// announces it in its `config` row.
pub const WORLD_SCENE: &str = "scenes/greybox.scene";
/// The cooked collision of [`WORLD_SCENE`], below `content/`: what a server is
/// given and what a client predicts on.
pub const WORLD_COLLISION: &str = "collision/greybox";
/// The manifest of [`WORLD_SCENE`], below `content/`: its cells and zones.
pub const WORLD_MANIFEST: &str = "world/greybox.world.ron";

/// Fixed client input rate: one per prediction step, never per frame.
pub const INPUT_SEND_HZ: u32 = 20;

/// Inputs without an answer that a client keeps: 2 s. So many may come along over a handoff
/// (contract § 5), and a server takes no more.
pub const MAX_UNANSWERED: usize = 40;

/// What a zone without room answers to a login. For the client, which has words of its own.
pub const ZONE_FULL: &str = "zone_full";

/// Shared walk speed, consumed by `MotionConfig::default()` on both sides
/// (M6: the server is authoritative; the client predicts with the same
/// controller).
pub const PLAYER_SPEED_MPS: f32 = 4.0;
pub const SPRINT_MULTIPLIER: f32 = 1.6;

/// Tombstones older than this are GC'd server-side; clients prune their
/// local tombstone evidence on the same horizon.
pub const TOMBSTONE_TTL_SECS: u64 = 300;

/// UUIDv5 namespace for GUIDs derived from network identity (contract §2.2).
pub const NET_PROXY_NS: Uuid = Uuid::from_u128(0x7d9c4b62_3f1a_4e08_9b5d_2c8a61f0e4d3);

/// Version handshake: exact match only (contract: mismatch = clean refusal).
pub fn version_compatible(server: u32, client: u32) -> bool {
    server == client
}

/// Server-side input acceptance (contract §5): epoch must match, sequence
/// strictly increasing; gaps legal, everything else silently dropped.
pub fn accept_input(row_epoch: u32, last_seen_seq: u32, in_epoch: u32, in_seq: u32) -> bool {
    in_epoch == row_epoch && in_seq > last_seen_seq
}

/// Derived `EntityGuid` for a replicated proxy (contract §2.2): UUIDv5 over
/// `zone_id ‖ entity_id ‖ generation` of an NPC, 16 bytes, and
/// `character_id ‖ generation` of a player, 12, all little-endian.
pub fn derive_proxy_guid(actor: ActorRef) -> Uuid {
    let mut name = Vec::with_capacity(16);
    match actor.id {
        ActorId::Player(character_id) => name.extend(character_id.to_le_bytes()),
        ActorId::Npc { zone_id, entity_id } => {
            name.extend(zone_id.to_le_bytes());
            name.extend(entity_id.to_le_bytes());
        }
    }
    name.extend(actor.generation.to_le_bytes());
    Uuid::new_v5(&NET_PROXY_NS, &name)
}

/// The number of the `n`th character that a zone makes for tests (contract § 1.3):
/// nobody's in another zone, and no real one's.
pub fn test_character_id(zone_id: u32, n: u64) -> u64 {
    (u64::from(zone_id) + 1) << 48 | n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_exact_match_only() {
        assert!(version_compatible(1, 1));
        assert!(!version_compatible(1, 2));
        assert!(!version_compatible(2, 1));
    }

    #[test]
    fn input_acceptance_rules() {
        // fresh session: epoch 3, nothing accepted yet
        assert!(accept_input(3, 0, 3, 1)); // first input
        assert!(accept_input(3, 5, 3, 6)); // increasing
        assert!(accept_input(3, 5, 3, 9)); // gap is legal
        assert!(!accept_input(3, 5, 3, 5)); // duplicate
        assert!(!accept_input(3, 5, 3, 4)); // stale
        assert!(!accept_input(3, 5, 2, 6)); // old epoch
        assert!(!accept_input(3, 5, 4, 1)); // future epoch (client desync)
    }

    #[test]
    fn proxy_guid_deterministic_and_distinct() {
        let guid = |id, generation| derive_proxy_guid(ActorRef { id, generation });
        let npc = |zone_id, entity_id| ActorId::Npc { zone_id, entity_id };
        let a = guid(npc(0, 42), 1);
        // As they were before a world had zones.
        assert_eq!(a.to_string(), "4247b9df-fd81-53e2-8c98-3e96a5ccfcf9");
        let player = guid(ActorId::Player(42), 1);
        assert_eq!(player.to_string(), "197a2ffa-673a-5a33-8bb0-35548731846d");
        for other in [
            guid(npc(0, 42), 2),
            guid(npc(0, 43), 1),
            guid(npc(1, 42), 1),
        ] {
            assert_ne!(a, other);
        }
        assert_ne!(player, guid(ActorId::Player(42), 2));
        assert_ne!(player, guid(ActorId::Player(43), 1));
        assert_eq!(a.get_version_num(), 5);
    }
}
