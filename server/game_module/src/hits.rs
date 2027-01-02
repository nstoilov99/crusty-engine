//! Whom an attack has hit, so that none hits anybody twice, and nobody gets away from one by
//! changing zones (ADR 0006, decision 9).

use spacetimedb::{table, ReducerContext, SpacetimeType, Table};

use crate::across::{self, count, is_late, Attack, AttackKind, OLDEST_MICROS};
use crate::flights::FLIGHT_KEPT_MICROS;
use crate::targets::{damage_entity, live_targets, resolve_target, row_of_character};
use crate::*;

/// As long as a flight can still hit somebody, and longer than a [`Nova`] can.
const HIT_KEPT_MICROS: i64 = FLIGHT_KEPT_MICROS;
/// As long as a handoff can take that is still admitted, and its player may not have met one that
/// is so old.
const NOVA_KEPT_MICROS: i64 = handoff::OLDEST_CALL_MICROS + OLDEST_MICROS + 500_000;
const _: () = assert!(HIT_KEPT_MICROS > NOVA_KEPT_MICROS);

/// One that was cast, as the zones tell each other of it: see [`Attack`].
#[derive(SpacetimeType, Clone)]
pub struct Nova {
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

/// Somebody may be hit by it who changes zones.
#[table(accessor = recent_nova)]
pub struct RecentNova {
    #[primary_key]
    attack: u64,
    nova: Nova,
}

/// Whom an attack that is in several zones has hit, or a Nova has missed. It is done with them:
/// this goes along with the player, so no zone looks again.
#[table(accessor = recent_hit, index(accessor = by_attack, btree(columns = [attack, character_id])))]
pub struct RecentHit {
    #[primary_key]
    #[auto_inc]
    id: u64,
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

/// The one way in which an attack does damage that another zone may have too. `kind` is
/// for the count of those from other zones.
pub fn hit(
    ctx: &ReducerContext,
    attack: u64,
    caster: u64,
    entity_id: u64,
    amount: f32,
    now: i64,
    kind: AttackKind,
) {
    if was_hit(ctx, attack, entity_id) {
        count(ctx, |n| n.twice += 1);
        return;
    }
    // Another one may have killed them in this tick.
    if !damage_entity(ctx, entity_id, amount, now) {
        return;
    }
    // An NPC is in one zone only.
    if let Some(p) = ctx.db.player().entity_id().find(entity_id) {
        note(ctx, attack, p.character_id, now + HIT_KEPT_MICROS);
    }
    if row_of_character(ctx, caster).is_none() {
        count(ctx, |n| n.hit(kind));
    }
}

fn note(ctx: &ReducerContext, attack: u64, character_id: u64, until_micros: i64) {
    ctx.db.recent_hit().insert(RecentHit {
        id: 0,
        attack,
        character_id,
        until_micros,
    });
}

/// Whom this zone has hit, or who has brought it along.
pub fn hit_anybody(ctx: &ReducerContext, attack: u64) -> bool {
    ctx.db
        .recent_hit()
        .by_attack()
        .filter(attack)
        .next()
        .is_some()
}

pub fn was_hit(ctx: &ReducerContext, attack: u64, entity_id: u64) -> bool {
    let p = ctx.db.player().entity_id().find(entity_id);
    p.is_some_and(|p| {
        let hits = ctx.db.recent_hit();
        let mut hits = hits.by_attack().filter((attack, p.character_id));
        hits.next().is_some()
    })
}

/// Everybody within its radius but for its caster, in all zones.
pub fn cast_nova(ctx: &ReducerContext, nova: Nova, now: i64) {
    let at = Vec3::new(nova.x, nova.y, nova.z);
    let near = Borders::now(ctx).map(|b| b.place.near(at, nova.range_m + OUTSIDE_M));
    let near = near.unwrap_or_default();
    for zone in &near {
        across::tell(ctx, *zone, Attack::Nova(nova.clone()));
    }
    explode(ctx, &nova, now);
    if !near.is_empty() {
        keep(ctx, nova);
    }
}

pub fn nova_from_neighbour(ctx: &ReducerContext, nova: Nova, now: i64) {
    if is_late(nova.at_micros, now) {
        count(ctx, |n| n.late += 1);
        return;
    }
    explode(ctx, &nova, now);
    keep(ctx, nova);
}

fn keep(ctx: &ReducerContext, nova: Nova) {
    let attack = nova.attack;
    _ = (ctx.db.recent_nova()).try_insert(RecentNova { attack, nova });
}

fn explode(ctx: &ReducerContext, nova: &Nova, now: i64) {
    let at = Vec3::new(nova.x, nova.y, nova.z);
    for id in live_targets(ctx, |_| false).aoe_candidates(at, nova.range_m) {
        hit_by_nova(ctx, nova, id, now);
    }
}

fn hit_by_nova(ctx: &ReducerContext, nova: &Nova, id: u64, now: i64) {
    let at = Vec3::new(nova.x, nova.y, nova.z);
    let t = resolve_target(ctx, id).filter(|t| at.distance(t.pos) <= nova.range_m);
    if t.is_some() && row_of_character(ctx, nova.caster) != Some(id) {
        let Nova {
            attack,
            caster,
            amount,
            ..
        } = *nova;
        hit(ctx, attack, caster, id, amount, now, AttackKind::Nova);
    }
}

/// The Novas that the other zone had not heard of when somebody left it. See [`attacks::catch_up`].
pub fn catch_up(ctx: &ReducerContext, entity_id: u64, since: i64, now: i64) {
    let novas: Vec<Nova> = (ctx.db.recent_nova().iter().map(|recent| recent.nova))
        .filter(|nova| nova.at_micros >= since - OLDEST_MICROS)
        .filter(|nova| !was_hit(ctx, nova.attack, entity_id))
        .collect();
    for nova in novas {
        hit_by_nova(ctx, &nova, entity_id, now);
    }
}

/// For the next zone: what has hit them, and every Nova that this zone has heard of.
pub fn done_with(ctx: &ReducerContext, character_id: u64, now: i64) -> Vec<TravellingHit> {
    for nova in ctx.db.recent_nova().iter() {
        let hits = ctx.db.recent_hit();
        let mut hits = hits.by_attack().filter((nova.attack, character_id));
        if hits.next().is_none() {
            note(ctx, nova.attack, character_id, now + HIT_KEPT_MICROS);
        }
    }
    let hits = ctx.db.recent_hit().character_id().filter(character_id);
    hits.map(|hit| TravellingHit {
        attack: hit.attack,
        until_micros: hit.until_micros,
    })
    .collect()
}

/// Of [`done_with`], in the next zone.
pub fn bring_hits(ctx: &ReducerContext, character_id: u64, hits: Vec<TravellingHit>) {
    ctx.db.recent_hit().character_id().delete(character_id);
    for hit in hits {
        note(ctx, hit.attack, character_id, hit.until_micros);
    }
}

pub fn forget(ctx: &ReducerContext, now: i64) {
    let hits: Vec<u64> = (ctx.db.recent_hit().iter())
        .filter(|hit| hit.until_micros <= now)
        .map(|hit| hit.id)
        .collect();
    for id in hits {
        ctx.db.recent_hit().id().delete(id);
    }
    let novas: Vec<u64> = (ctx.db.recent_nova().iter())
        .filter(|nova| now - nova.nova.at_micros > NOVA_KEPT_MICROS)
        .map(|nova| nova.attack)
        .collect();
    for attack in novas {
        ctx.db.recent_nova().attack().delete(attack);
    }
}
