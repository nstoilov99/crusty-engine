//! Attacks over a border: ADR 0006, decision 9.
//!
//! The zone that has the target decides whether an attack gets to them, with the numbers that
//! it had in the zone of its caster. What a zone has to tell the others waits in
//! `attack_queue` and goes at the end of the movement tick, in one call for each neighbour.
//! Nobody is hit by an attack twice, and nobody is safe from one by changing zones.

use std::collections::BTreeMap;

use game_shared::motion::combat::Projectile as SimProjectile;
use spacetimedb::spacetimedb_lib::bsatn;
use spacetimedb::{reducer, table, ReducerContext, SpacetimeType, Table};

use crate::attacks::{self, flight, Actor, Flight};
use crate::neighbour;
use crate::*;

/// The form of an [`Attack`]. A zone that does not know it drops it.
const ATTACK: u8 = 1;
/// An attack at a target that is older is dropped, wherever it is.
const OLDEST_MICROS: i64 = 1_000_000;
/// For so long the next zone may not have them whom this one has let go.
const HANDOFF_MICROS: i64 = 100_000;
/// Somebody whose handoff was rolled back can be so far outside their zone.
const OUTSIDE_M: f32 = 12.0;
/// A neighbour hears so early of a projectile that comes near.
const WARNING_SECS: f32 = 0.2;
/// Longer than any attack flies.
const HIT_KEPT_MICROS: i64 = 4_000_000;
/// As old as a handoff can be that is still admitted.
const NOVA_KEPT_MICROS: i64 = 2_500_000;

/// What a zone tells a neighbour. Change it, and [`ATTACK`] goes up.
#[derive(SpacetimeType, Clone)]
enum Attack {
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

/// One that somebody may be hit by who changes zones.
#[table(accessor = recent_nova)]
#[derive(Clone)]
pub struct Nova {
    #[primary_key]
    pub attack: u64,
    /// The `character_id`.
    pub caster: u64,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub range_m: f32,
    pub amount: f32,
    pub at_micros: i64,
}

/// Whom an attack has hit that is in several zones. It goes along with the player.
#[table(accessor = recent_hit)]
pub struct RecentHit {
    #[primary_key]
    #[auto_inc]
    id: u64,
    #[index(btree)]
    attack: u64,
    #[index(btree)]
    character_id: u64,
    until_micros: i64,
}

#[derive(SpacetimeType)]
pub struct TravellingHit {
    attack: u64,
    until_micros: i64,
}

#[table(accessor = attack_queue)]
pub struct Queued {
    #[primary_key]
    #[auto_inc]
    id: u64,
    /// `None` for the zone that has the target when it goes.
    to_zone: Option<u32>,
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

/// For the load test: what there was of attacks between this zone and others since the
/// database began. Written only when something happens.
#[table(accessor = attack_counts)]
#[derive(Default)]
pub struct AttackCounts {
    #[primary_key]
    id: u32, // always 0
    /// To neighbours, and the attacks in them.
    pub calls: u64,
    pub sent: u64,
    /// Those of casters in other zones that hit somebody here.
    pub strikes: u64,
    pub bolts: u64,
    pub novas: u64,
    /// The target was dead, too far away or behind something.
    pub refused: u64,
    pub late: u64,
    /// No zone that this one knows has the target, or it does not answer.
    pub lost: u64,
    /// Somebody was hit already, in this zone or another one.
    pub twice: u64,
}

/// See [`dev_hold_attacks`].
#[table(accessor = held_attacks)]
pub struct HeldAttacks {
    #[primary_key]
    id: u32, // always 0
}

// ---------------------------------------------------------------------------
// Where a target is
// ---------------------------------------------------------------------------

#[derive(PartialEq)]
pub enum Way {
    /// The row of this life, dead or alive, played or not.
    Here(u64),
    /// This zone knows where to ask.
    Elsewhere,
    Lost,
}

enum Next {
    Zone(u32),
    /// This zone has just let them go.
    Wait,
}

pub fn way(ctx: &ReducerContext, target: &Target, now: i64) -> Way {
    match find(ctx, target, now) {
        Some(Ok(row)) => Way::Here(row),
        Some(Err(_)) => Way::Elsewhere,
        None => Way::Lost,
    }
}

/// The row here, or where to look next.
fn find(ctx: &ReducerContext, target: &Target, now: i64) -> Option<Result<u64, Next>> {
    let here = this_zone(ctx)?.zone_id;
    let next = match target.who {
        Actor::Npc(entity_id) if target.zone_id == here => {
            let n = ctx.db.npc().entity_id().find(entity_id)?;
            return (n.generation == target.generation).then_some(Ok(entity_id));
        }
        Actor::Npc(_) => target.zone_id,
        Actor::Player(character_id) => match ctx.db.player().character_id().find(character_id) {
            Some(p) if p.generation != target.generation => return None,
            Some(p) => match handoff::way_of(ctx, p.owner_identity) {
                None => return Some(Ok(p.entity_id)),
                Some((_, since)) if now - since < HANDOFF_MICROS => return Some(Err(Next::Wait)),
                Some((zone, _)) => zone,
            },
            // The client has seen them there, which may be newer than what this zone knows.
            None if target.zone_id != here => target.zone_id,
            None => handoff::moved_to_zone(ctx, character_id)?,
        },
    };
    handoff::answers(ctx, next).then_some(Err(Next::Zone(next)))
}

// ---------------------------------------------------------------------------
// Telling the others
// ---------------------------------------------------------------------------

pub fn count(ctx: &ReducerContext, change: impl FnOnce(&mut AttackCounts)) {
    let table = ctx.db.attack_counts();
    let old = table.id().find(0);
    let is_new = old.is_none();
    let mut counts = old.unwrap_or_default();
    change(&mut counts);
    match is_new {
        true => table.insert(counts),
        false => table.id().update(counts),
    };
}

fn queue(ctx: &ReducerContext, to_zone: Option<u32>, attack: Attack) {
    ctx.db.attack_queue().insert(Queued {
        id: 0,
        to_zone,
        attack,
    });
}

/// To whichever zone has the target.
pub fn aim(ctx: &ReducerContext, aimed: Aimed) {
    queue(ctx, None, Attack::Aimed(aimed));
}

/// Whether any other zone is told of it: then everybody who is hit has to be noted.
pub fn share_nova(ctx: &ReducerContext, nova: &Nova) -> bool {
    let at = Vec3::new(nova.x, nova.y, nova.z);
    let borders = Borders::now(ctx);
    let near = borders.map(|b| b.place.near(at, nova.range_m + OUTSIDE_M));
    let near = near.unwrap_or_default();
    for zone in &near {
        queue(ctx, Some(*zone), Attack::Nova(nova.clone()));
    }
    if !near.is_empty() {
        ctx.db.recent_nova().insert(nova.clone());
    }
    !near.is_empty()
}

/// Gives a copy to each zone that the projectile comes near to and that has none.
pub fn share_flight(
    ctx: &ReducerContext,
    flight: &mut Flight,
    at: SimProjectile,
    borders: &Borders,
) {
    let within = OUTSIDE_M + at.vel.length() * WARNING_SECS;
    let mut near = borders.place.near(at.pos, within);
    near.retain(|zone| !flight.shared_with.contains(zone));
    if near.is_empty() {
        return;
    }
    flight.fix_damage(ctx);
    flight.shared_with.extend(near.iter().copied());
    ctx.db.flight().attack().update(flight.clone());
    for zone in near {
        queue(ctx, Some(zone), Attack::Flight(flight.clone()));
    }
}

/// To all who have it, but for the one that told this zone.
pub fn tell_end(ctx: &ReducerContext, flight: &Flight, told_by: Option<u32>) {
    for zone in &flight.shared_with {
        if Some(*zone) != told_by {
            queue(ctx, Some(*zone), Attack::Flight(flight.clone()));
        }
    }
}

/// The end of the movement tick.
pub fn send(ctx: &ReducerContext, cfg: &MotionConfig, store: &ChunkStore, now: i64) {
    if ctx.db.attack_queue().count() == 0 || ctx.db.held_attacks().count() > 0 {
        return;
    }
    let mut calls: BTreeMap<u32, Vec<Vec<u8>>> = BTreeMap::new();
    let mut queued: Vec<Queued> = ctx.db.attack_queue().iter().collect();
    queued.sort_by_key(|queued| queued.id);
    for Queued {
        id,
        to_zone,
        mut attack,
    } in queued
    {
        let to_zone = match &mut attack {
            Attack::Aimed(aimed) => match find(ctx, &aimed.target, now) {
                _ if now - aimed.at_micros > OLDEST_MICROS => {
                    count(ctx, |n| n.late += 1);
                    None
                }
                Some(Err(Next::Wait)) => continue,
                Some(Err(Next::Zone(zone))) => {
                    aimed.target.zone_id = zone;
                    Some(zone)
                }
                // They came back.
                Some(Ok(row)) => {
                    attacks::land(ctx, cfg, store, aimed, row, now);
                    None
                }
                None => {
                    count(ctx, |n| n.lost += 1);
                    None
                }
            },
            _ => to_zone,
        };
        ctx.db.attack_queue().id().delete(id);
        if let Some(zone) = to_zone {
            let mut bytes = vec![ATTACK];
            bytes.extend(bsatn::to_vec(&attack).expect("plain numbers"));
            calls.entry(zone).or_default().push(bytes);
        }
    }
    let world = handoff::world(ctx);
    for (zone_id, attacks) in calls {
        // Later it would be too late.
        let zone = ctx.db.zone().zone_id().find(zone_id);
        let many = attacks.len() as u64;
        if let Some(zone) = zone.filter(|_| handoff::answers(ctx, zone_id)) {
            count(ctx, |n| (n.calls, n.sent) = (n.calls + 1, n.sent + many));
            ctx.db.attack_outbox().insert(AttackOutbox {
                msg_id: 0,
                target: neighbour::Identity(zone.database),
                world,
                attacks,
            });
        } else {
            count(ctx, |n| n.lost += many);
        }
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
            Ok(Attack::Aimed(aimed)) => {
                if now - aimed.at_micros > OLDEST_MICROS {
                    count(ctx, |n| n.late += 1);
                    continue;
                }
                match way(ctx, &aimed.target, now) {
                    Way::Here(row) => attacks::land(ctx, &cfg, &store, &aimed, row, now),
                    Way::Elsewhere => aim(ctx, aimed),
                    Way::Lost => count(ctx, |n| n.lost += 1),
                }
            }
            Ok(Attack::Nova(nova)) => {
                if now - nova.at_micros > OLDEST_MICROS {
                    count(ctx, |n| n.late += 1);
                    continue;
                }
                ctx.db.recent_nova().insert(nova.clone());
                attacks::explode(ctx, &nova, true, now);
            }
            Ok(Attack::Flight(flight)) => attacks::flight_from(ctx, flight, zone, now),
            // The others are good.
            Err(why) => log::warn!("an attack from zone {zone} is dropped: {why}"),
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Nobody twice, and nobody never
// ---------------------------------------------------------------------------

/// Whether another zone has told of somebody whom it hit, or this one did and it flies on.
pub fn has_hit(ctx: &ReducerContext, attack: u64) -> bool {
    ctx.db.recent_hit().attack().filter(attack).next().is_some()
}

pub fn was_hit(ctx: &ReducerContext, attack: u64, entity_id: u64) -> bool {
    let p = ctx.db.player().entity_id().find(entity_id);
    p.is_some_and(|p| {
        let mut hits = ctx.db.recent_hit().attack().filter(attack);
        hits.any(|hit| hit.character_id == p.character_id)
    })
}

/// `is_shared` is whether another zone has this attack too.
/// Returns whether it did: nobody is hit twice.
pub fn hit(
    ctx: &ReducerContext,
    attack: u64,
    entity_id: u64,
    amount: f32,
    is_shared: bool,
    now: i64,
) -> bool {
    if is_shared {
        if was_hit(ctx, attack, entity_id) {
            count(ctx, |n| n.twice += 1);
            return false;
        }
        // An NPC is in one zone only.
        if let Some(p) = ctx.db.player().entity_id().find(entity_id) {
            ctx.db.recent_hit().insert(RecentHit {
                id: 0,
                attack,
                character_id: p.character_id,
                until_micros: now + HIT_KEPT_MICROS,
            });
        }
    }
    damage_entity(ctx, entity_id, amount, now);
    true
}

/// Somebody is in this zone from now on whom no zone could hit since `since`. What got to
/// where they stand in the meantime hits them now, and what did just before: they may have
/// been gone from the other zone when it heard of it.
pub fn catch_up(ctx: &ReducerContext, entity_id: u64, since: i64, now: i64) {
    let Some((store, at)) =
        collision_store(ctx).zip(ctx.db.own_player().entity_id().find(entity_id))
    else {
        return;
    };
    let (cfg, at) = (MotionConfig::default(), at.pos());
    let novas: Vec<Nova> = (ctx.db.recent_nova().iter())
        .filter(|nova| nova.at_micros >= since - HANDOFF_MICROS)
        .collect();
    for nova in novas {
        attacks::hit_by_nova(ctx, &nova, entity_id, true, now);
    }
    attacks::catch_up_with_flights(ctx, &cfg, &store, entity_id, at, since, now);
}

/// For the next zone.
pub fn hits_of(ctx: &ReducerContext, character_id: u64) -> Vec<TravellingHit> {
    let hits = ctx.db.recent_hit().character_id().filter(character_id);
    hits.map(|hit| TravellingHit {
        attack: hit.attack,
        until_micros: hit.until_micros,
    })
    .collect()
}

pub fn bring_hits(ctx: &ReducerContext, character_id: u64, hits: Vec<TravellingHit>) {
    ctx.db.recent_hit().character_id().delete(character_id);
    for hit in hits {
        ctx.db.recent_hit().insert(RecentHit {
            id: 0,
            attack: hit.attack,
            character_id,
            until_micros: hit.until_micros,
        });
    }
}

/// Part of `tick`, once a second.
pub fn forget(ctx: &ReducerContext, now: i64) {
    let hits: Vec<u64> = (ctx.db.recent_hit().iter())
        .filter(|hit| hit.until_micros <= now)
        .map(|hit| hit.id)
        .collect();
    for id in hits {
        ctx.db.recent_hit().id().delete(id);
    }
    let novas: Vec<u64> = (ctx.db.recent_nova().iter())
        .filter(|nova| now - nova.at_micros > NOVA_KEPT_MICROS)
        .map(|nova| nova.attack)
        .collect();
    for attack in novas {
        ctx.db.recent_nova().attack().delete(attack);
    }
    attacks::forget_flights(ctx, now);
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
