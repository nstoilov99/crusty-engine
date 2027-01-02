//! Abilities: who may cast what at whom, and what happens then (M7 D3, D4).

use game_shared::motion::combat::{hitscan, HitKind};

use crate::across::{self, Aimed, AttackKind, Where};
use crate::flights::{self, Damage};
use crate::hits::{self, Nova};
use crate::targets::{eye, resolve_target, ResolvedTarget};
use crate::*;

/// A number that no other zone gives.
pub fn attack_id(ctx: &ReducerContext) -> u64 {
    let zone = this_zone(ctx).map_or(0, |zone| zone.zone_id);
    handoff::unique_number(zone, alloc_entity_id(ctx))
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

/// Range and sight of an attack at one target.
fn reaches(
    store: &ChunkStore,
    from: Vec3,
    range_m: f32,
    t: &ResolvedTarget,
) -> Result<(), combat::CastError> {
    if from.distance(t.pos) > range_m {
        return Err(combat::CastError::OutOfRange);
    }
    match line_of_sight(store, from, t.pos) {
        true => Ok(()),
        false => Err(combat::CastError::NoLineOfSight),
    }
}

/// They can be hit by it now.
fn in_reach(
    ctx: &ReducerContext,
    store: &ChunkStore,
    row: u64,
    from: Vec3,
    range_m: f32,
) -> Option<ResolvedTarget> {
    resolve_target(ctx, row)
        .filter(|t| t.view.alive && t.view.connected)
        .filter(|t| reaches(store, from, range_m, t).is_ok())
}

/// Whom a cast is at.
enum At {
    Nobody,
    Here(ResolvedTarget),
    Elsewhere(Target),
    Nowhere,
}

/// M7 D3: server-authoritative cast entry. Validation chain (first failure
/// aborts the transaction — the failure IS the rejection, no partial state):
/// session → alive/GCD/cooldown/mana → target legality → range → LoS.
/// Instant kinds resolve here; cast kinds insert `ActiveCast` + start the
/// GCD and commit mana/cooldown at completion (`move_tick`).
/// Of a target in another zone this one knows nothing, so that one checks the rest (ADR 0006,
/// decision 9), and the attack costs.
#[reducer]
pub fn cast_ability(
    ctx: &ReducerContext,
    ability_id: u16,
    target: Option<Target>,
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

    let caster_pos = own.pos();
    // A Nova has none, whatever the client says.
    let target = target.filter(|_| kind != AbilityKind::NovaAoe);
    let at = match target.map(|target| (target, across::find(ctx, &target))) {
        None => At::Nobody,
        Some((target, Where::In(_) | Where::JustLeft)) if kind.hostile_targeted() => {
            At::Elsewhere(target)
        }
        Some((_, Where::Here(row))) => resolve_target(ctx, row).map_or(At::Nowhere, At::Here),
        Some(_) => At::Nowhere,
    };
    let legal = |view| combat::target_legal(kind, caster.entity_id, view);
    match &at {
        At::Nobody => legal(None),
        At::Here(t) => legal(Some(&t.view)).and_then(|()| match kind.hostile_targeted() {
            true => reaches(&store, caster_pos, ability.range_m, t),
            false => Ok(()),
        }),
        At::Elsewhere(_) => Ok(()),
        At::Nowhere => Err(combat::CastError::TargetNotFound),
    }
    .map_err(cast_err)?;

    own.gcd_until_micros = now + combat::micros(combat::GCD_SECS) as i64;

    if ability.cast_secs > 0.0 {
        upsert_active_cast(
            ctx,
            ActiveCast {
                entity_id: caster.entity_id,
                ability_id,
                target,
                cell_id: caster.cell_id,
                start_micros: now,
                finish_micros: now + combat::micros(ability.cast_secs) as i64,
            },
        );
        ctx.db.own_player().entity_id().update(own);
        return Ok(());
    }

    // Instant kinds: all remaining validation happens before any row write.
    let cfg = MotionConfig::default();
    if let (AbilityKind::Strike, At::Here(t)) = (kind, &at) {
        if !hits_target(&cfg, &store, caster_pos, t) {
            return Err(cast_err(combat::CastError::NoLineOfSight));
        }
    }
    own.mana -= ability.mana_cost;
    upsert_cooldown(ctx, caster.entity_id, &ability, now);
    ctx.db.own_player().entity_id().update(own);
    match (kind, at) {
        (AbilityKind::Strike, At::Here(t)) => {
            damage_entity(ctx, t.view.entity_id, ability.amount, now);
        }
        (AbilityKind::Strike, At::Elsewhere(target)) => {
            across::queue(ctx, aimed(ctx, &caster, caster_pos, &ability, target, now));
        }
        (AbilityKind::NovaAoe, _) => {
            let nova = Nova {
                attack: attack_id(ctx),
                caster: caster.character_id,
                x: caster_pos.x,
                y: caster_pos.y,
                z: caster_pos.z,
                range_m: ability.range_m,
                amount: ability.amount,
                at_micros: now,
            };
            hits::cast_nova(ctx, nova, now);
        }
        // A Strike has a target, and the others take time to cast.
        _ => {}
    }
    Ok(())
}

fn aimed(
    ctx: &ReducerContext,
    caster: &Player,
    at: Vec3,
    ability: &Ability,
    target: Target,
    now: i64,
) -> Aimed {
    Aimed {
        attack: attack_id(ctx),
        caster: caster.character_id,
        target,
        x: at.x,
        y: at.y,
        z: at.z,
        range_m: ability.range_m,
        amount: ability.amount,
        speed_mps: ability.projectile_speed_mps,
        at_micros: now,
    }
}

/// An attack from another zone gets to its target, who is here. It was paid for.
pub fn land(
    ctx: &ReducerContext,
    cfg: &MotionConfig,
    store: &ChunkStore,
    a: &Aimed,
    row: u64,
    now: i64,
) {
    let from = Vec3::new(a.x, a.y, a.z);
    match in_reach(ctx, store, row, from, a.range_m) {
        Some(t) if a.speed_mps > 0.0 => {
            flights::launch_at(ctx, cfg, a, Damage::Fixed(a.amount), t.pos, now);
        }
        Some(t) if hits_target(cfg, store, from, &t) => {
            hits::hit(
                ctx,
                a.attack,
                a.caster,
                row,
                a.amount,
                now,
                AttackKind::Strike,
            );
        }
        _ => across::count(ctx, |n| n.refused += 1),
    }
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
            let Some(target) = cast.target else {
                return;
            };
            // `None`: in another zone.
            let to = match across::find(ctx, &target) {
                Where::Here(row) => {
                    let Some(t) = in_reach(ctx, store, row, caster_pos, ability.range_m) else {
                        return;
                    };
                    Some(t.pos)
                }
                Where::In(_) | Where::JustLeft => None,
                Where::Nowhere => return,
            };
            own.mana -= ability.mana_cost;
            ctx.db.own_player().entity_id().update(own);
            upsert_cooldown(ctx, cast.entity_id, &ability, now);
            let a = aimed(ctx, &caster, caster_pos, &ability, target, now);
            match to {
                Some(to) => {
                    let damage = Damage::OfAbility(ability.id);
                    flights::launch_at(ctx, cfg, &a, damage, to, now);
                }
                None => across::queue(ctx, a),
            }
        }
        AbilityKind::Strike | AbilityKind::NovaAoe => {} // instant; never queued
    }
}

/// Part of `move_tick`, after the players have moved. Returns how many projectiles it moved.
pub fn move_tick(
    ctx: &ReducerContext,
    cfg: &MotionConfig,
    store: &ChunkStore,
    borders: Option<&Borders>,
    now: i64,
) -> u64 {
    // Before the casts that end now, so a projectile takes its first step in the next tick.
    let moved = flights::fly(ctx, cfg, store, borders, now);
    // M7 D3: due casts resolve after movement consumption (normative order).
    let due: Vec<ActiveCast> = ctx
        .db
        .active_cast()
        .iter()
        .filter(|c| c.finish_micros <= now)
        .collect();
    for cast in due {
        ctx.db.active_cast().entity_id().delete(cast.entity_id);
        complete_cast(ctx, cfg, store, &cast, now);
    }
    across::send(ctx, cfg, store, now);
    moved
}

/// Somebody is in this zone from now on whom no zone could hit since `since`. What got to
/// where they stand in the meantime hits them now.
pub fn catch_up(ctx: &ReducerContext, entity_id: u64, since: i64, now: i64) {
    let Some((store, own)) =
        collision_store(ctx).zip(ctx.db.own_player().entity_id().find(entity_id))
    else {
        return;
    };
    hits::catch_up(ctx, entity_id, since, now);
    let cfg = MotionConfig::default();
    flights::catch_up(ctx, &cfg, &store, entity_id, own.pos(), since, now);
}

/// Part of `tick`, once a second.
pub fn forget(ctx: &ReducerContext, now: i64) {
    hits::forget(ctx, now);
    flights::forget(ctx, now);
}
