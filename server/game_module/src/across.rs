//! What the zones tell each other of attacks, and where a target is: ADR 0006, decision 9.
//!
//! The zone that has the target decides whether an attack gets to them, with the numbers that
//! it had in the zone of its caster. What a zone has to tell the others waits in
//! `attack_queue` and goes at the end of the movement tick, in one call for each neighbour.

use std::collections::BTreeMap;

use spacetimedb::spacetimedb_lib::bsatn;
use spacetimedb::{reducer, table, ReducerContext, SpacetimeType, Table};

use crate::attacks::{self, Actor};
use crate::flights::{self, Flight};
use crate::handoff::InTransit;
use crate::hits::{self, count, is_late, Nova};
use crate::neighbour;
use crate::*;

/// The form of an [`Attack`]. A zone that does not know it drops it.
const ATTACK: u8 = 1;
/// Somebody whose handoff was rolled back can be so far outside their zone.
pub const OUTSIDE_M: f32 = game_shared::border::OUTSIDE_M;

/// What a zone tells a neighbour. Change anything in it, and [`ATTACK`] goes up.
#[derive(SpacetimeType, Clone)]
pub enum Attack {
    Aimed(Aimed),
    Nova(Nova),
    /// A projectile comes near, or is over.
    Flight(Flight),
}

/// An attack at one target, wherever they are by now.
#[derive(SpacetimeType, Clone)]
pub struct Aimed {
    pub attack: u64,
    /// The `character_id`.
    pub caster: u64,
    pub target: Target,
    /// Where the caster is.
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub range_m: f32,
    pub amount: f32,
    /// 0 for a strike.
    pub speed_mps: f32,
    pub at_micros: i64,
}

#[table(accessor = attack_queue)]
pub struct Queued {
    #[primary_key]
    #[auto_inc]
    id: u64,
    what: Waiting,
}

#[derive(SpacetimeType)]
enum Waiting {
    /// For the zone that has the target when it goes.
    Aimed(Aimed),
    For(ForZone),
}

#[derive(SpacetimeType)]
struct ForZone {
    zone_id: u32,
    attack: Attack,
}

// Of its own, so that no handoff holds it up. Nobody needs its result.
#[table(accessor = attack_outbox, outbox(neighbour::attacks_from_neighbour))]
pub struct AttackOutbox {
    #[primary_key]
    #[auto_inc]
    msg_id: u64,
    #[target]
    target: neighbour::Identity,
    world: u64,
    attacks: Vec<Vec<u8>>,
}

/// See [`dev_hold_attacks`].
#[table(accessor = held_attacks)]
pub struct HeldAttacks {
    #[primary_key]
    id: u32, // always 0
}

pub enum Where {
    /// The row of this life, dead or alive, played or not.
    Here(u64),
    /// To ask there.
    In(u32),
    /// This zone has let them go, and the call to the next one is under way.
    JustLeft,
    Nowhere,
}

pub fn find(ctx: &ReducerContext, target: &Target) -> Where {
    let Some(here) = this_zone(ctx).map(|zone| zone.zone_id) else {
        return Where::Nowhere;
    };
    let row = |row, generation| match generation == target.generation {
        true => Where::Here(row),
        false => Where::Nowhere,
    };
    let next = match target.who {
        Actor::Npc(entity_id) if target.zone_id == here => {
            let npc = ctx.db.npc().entity_id().find(entity_id);
            return npc.map_or(Where::Nowhere, |n| row(entity_id, n.generation));
        }
        Actor::Npc(_) => Some(target.zone_id),
        Actor::Player(character_id) => {
            let p = ctx.db.player().character_id().find(character_id);
            let transit = (p.as_ref()).and_then(|p| handoff::in_transit_to(ctx, p.owner_identity));
            match (p, transit) {
                (Some(p), None) => return row(p.entity_id, p.generation),
                // The client has seen them there, which may be newer than what this zone knows.
                // A row that is left here may be of an older life.
                _ if target.zone_id != here => Some(target.zone_id),
                (_, Some(InTransit::Called)) => return Where::JustLeft,
                (_, Some(InTransit::To(zone))) => Some(zone),
                (None, None) => handoff::moved_to_zone(ctx, character_id),
            }
        }
    };
    (next.filter(|zone| handoff::answers(ctx, *zone))).map_or(Where::Nowhere, Where::In)
}

/// To whichever zone has the target.
pub fn aim(ctx: &ReducerContext, aimed: Aimed) {
    let what = Waiting::Aimed(aimed);
    ctx.db.attack_queue().insert(Queued { id: 0, what });
}

pub fn tell(ctx: &ReducerContext, zone_id: u32, attack: Attack) {
    let what = Waiting::For(ForZone { zone_id, attack });
    ctx.db.attack_queue().insert(Queued { id: 0, what });
}

/// The end of the movement tick.
pub fn send(ctx: &ReducerContext, cfg: &MotionConfig, store: &ChunkStore, now: i64) {
    if ctx.db.attack_queue().count() == 0 || ctx.db.held_attacks().count() > 0 {
        return;
    }
    let mut calls: BTreeMap<u32, Vec<Vec<u8>>> = BTreeMap::new();
    let mut queued: Vec<Queued> = ctx.db.attack_queue().iter().collect();
    queued.sort_by_key(|queued| queued.id);
    for Queued { id, what } in queued {
        let goes = match what {
            Waiting::For(ForZone { zone_id, attack }) => Some((zone_id, attack)),
            Waiting::Aimed(aimed) if is_late(ctx, aimed.at_micros, now) => None,
            Waiting::Aimed(mut aimed) => match find(ctx, &aimed.target) {
                Where::JustLeft => continue,
                Where::In(zone_id) => {
                    // Or that zone would look where the client saw them.
                    aimed.target.zone_id = zone_id;
                    Some((zone_id, Attack::Aimed(aimed)))
                }
                // They came back.
                Where::Here(row) => {
                    attacks::land(ctx, cfg, store, &aimed, row, now);
                    None
                }
                Where::Nowhere => {
                    count(ctx, |n| n.lost += 1);
                    None
                }
            },
        };
        ctx.db.attack_queue().id().delete(id);
        if let Some((zone_id, attack)) = goes {
            let mut bytes = vec![ATTACK];
            bytes.extend(bsatn::to_vec(&attack).expect("plain numbers"));
            calls.entry(zone_id).or_default().push(bytes);
        }
    }
    if !calls.is_empty() {
        count(ctx, |n| n.ticks += 1);
    }
    let world = handoff::world(ctx);
    for (zone_id, attacks) in calls {
        let many = attacks.len() as u64;
        let zone = ctx.db.zone().zone_id().find(zone_id);
        // To one that does not answer now they would get too late.
        let Some(zone) = zone.filter(|_| handoff::answers(ctx, zone_id)) else {
            count(ctx, |n| n.lost += many);
            continue;
        };
        count(ctx, |n| (n.calls, n.sent) = (n.calls + 1, n.sent + many));
        ctx.db.attack_outbox().insert(AttackOutbox {
            msg_id: 0,
            target: neighbour::Identity(zone.database),
            world,
            attacks,
        });
    }
}

/// What happened in a neighbour's zone during one tick. Only for its database.
#[reducer]
pub fn attacks_from_neighbour(
    ctx: &ReducerContext,
    world: u64,
    attacks: Vec<Vec<u8>>,
) -> Result<(), String> {
    let zone = require_neighbour(ctx)?;
    if world != handoff::world(ctx) {
        return Err(format!("this is another world than {world:016x}"));
    }
    let store = collision_store(ctx).ok_or("collision unavailable")?;
    let (cfg, now) = (MotionConfig::default(), now_micros(ctx));
    for bytes in attacks {
        let attack = match bytes.split_first() {
            Some((&ATTACK, rest)) => bsatn::from_slice(rest).map_err(|e| e.to_string()),
            form => Err(format!("no attack of the form {ATTACK}: {form:?}")),
        };
        match attack {
            Ok(Attack::Aimed(aimed)) => match find(ctx, &aimed.target) {
                _ if is_late(ctx, aimed.at_micros, now) => {}
                Where::Here(row) => attacks::land(ctx, &cfg, &store, &aimed, row, now),
                Where::In(_) | Where::JustLeft => aim(ctx, aimed),
                Where::Nowhere => count(ctx, |n| n.lost += 1),
            },
            Ok(Attack::Nova(nova)) => hits::nova_from_neighbour(ctx, nova, now),
            Ok(Attack::Flight(flight)) => flights::from_neighbour(ctx, flight, zone, now),
            // The others are good.
            Err(why) => log::warn!("an attack from zone {zone} is dropped: {why}"),
        }
    }
    Ok(())
}

/// For tests: while it is on, no attack leaves this zone. Then all of them do, late.
#[reducer]
pub fn dev_hold_attacks(ctx: &ReducerContext, on: bool) -> Result<(), String> {
    require_owner(ctx)?;
    ctx.db.held_attacks().id().delete(0);
    if on {
        ctx.db.held_attacks().insert(HeldAttacks { id: 0 });
    }
    Ok(())
}
