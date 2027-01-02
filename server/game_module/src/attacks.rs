//! Abilities: who may cast what at whom, and what happens then (M7 D3, D4).

use game_shared::motion::combat::{hitscan, HitKind};

use crate::across::{self, Aimed, Where};
use crate::flights::{self, Damage};
use crate::hits::{self, Nova};
use crate::*;

/// Whom an ability is meant for: one life of a player or an NPC (contract § 1.1).
#[derive(SpacetimeType, Clone, Copy, PartialEq)]
pub struct Target {
    pub who: Actor,
    pub generation: u32,
    /// The zone whose row of them the client shows. It is a part of an NPC's name, and for a
    /// player only where to look first.
    pub zone_id: u32,
}

#[derive(SpacetimeType, Clone, Copy, PartialEq)]
pub enum Actor {
    /// The `character_id`.
    Player(u64),
    /// The `entity_id` in its zone.
    Npc(u64),
}

/// A number that no other zone gives.
pub fn attack_id(ctx: &ReducerContext) -> u64 {
    let zone = this_zone(ctx).map_or(0, |zone| zone.zone_id);
    handoff::number_of_zone(zone, alloc_entity_id(ctx))
}

/// Combat-relevant view of a target row (player or NPC) plus its position.
pub struct ResolvedTarget {
    pub view: TargetView,
    pub pos: Vec3,
}

pub fn resolve_target(ctx: &ReducerContext, entity_id: u64) -> Option<ResolvedTarget> {
    if let Some(p) = ctx.db.player().entity_id().find(entity_id) {
        let own = ctx.db.own_player().entity_id().find(entity_id)?;
        return Some(ResolvedTarget {
            view: TargetView {
                entity_id,
                alive: p.alive,
                connected: is_played(ctx, entity_id),
            },
            pos: own.pos(),
        });
    }
    ctx.db
        .npc()
        .entity_id()
        .find(entity_id)
        .map(|n| ResolvedTarget {
            view: TargetView {
                entity_id,
                alive: n.alive,
                connected: true,
            },
            pos: Vec3::new(n.x, n.y, n.z),
        })
}

pub fn eye(capsule_center: Vec3) -> Vec3 {
    capsule_center + Vec3::Z * combat::EYE_OFFSET_M
}

/// Whether somebody plays this player here: also while their client is still on its way from
/// another zone, or it could make them safe by taking its time.
fn is_played(ctx: &ReducerContext, entity_id: u64) -> bool {
    ctx.db.held_intent().entity_id().find(entity_id).is_some()
        || handoff::is_arriving(ctx, entity_id)
}

/// Everybody who can be hit now, `but` those: players who are played and NPCs, if alive.
pub fn live_targets(ctx: &ReducerContext, but: impl Fn(u64) -> bool) -> Broadphase {
    let mut bp = Broadphase::new();
    let mut played = handoff::arriving(ctx);
    played.extend(ctx.db.held_intent().iter().map(|held| held.entity_id));
    for id in played {
        let p = ctx.db.player().entity_id().find(id);
        if p.is_some_and(|p| p.alive) && !but(id) {
            if let Some(own) = ctx.db.own_player().entity_id().find(id) {
                bp.insert(id, own.pos());
            }
        }
    }
    for n in ctx.db.npc().iter() {
        if n.alive && !but(n.entity_id) {
            bp.insert(n.entity_id, Vec3::new(n.x, n.y, n.z));
        }
    }
    bp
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

/// Subtract hp on whichever row carries the target. hp 0 is the death
/// transition (plan D5): the row stays, inert, tombstoned under the current
/// generation (remote proxies destroy through the M5 evidence path); respawn
/// is scheduled via `respawn_at_micros`. Returns whether they were alive.
pub fn damage_entity(ctx: &ReducerContext, entity_id: u64, amount: f32, now: i64) -> bool {
    if let Some(mut p) = ctx.db.player().entity_id().find(entity_id) {
        if !p.alive {
            return false;
        }
        p.hp = (p.hp - amount).max(0.0);
        if p.hp <= 0.0 {
            p.alive = false;
            p.respawn_at_micros = now + combat::micros(combat::RESPAWN_SECS) as i64;
            upsert_tombstone(ctx, entity_id, p.generation, now);
            if let Some(mut own) = ctx.db.own_player().entity_id().find(entity_id) {
                (own.vx, own.vy, own.vz) = (0.0, 0.0, 0.0);
                stop_and_settle(ctx, entity_id, own.yaw);
                ctx.db.own_player().entity_id().update(own);
            }
            ctx.db.active_cast().entity_id().delete(entity_id);
            // M8 D3: far observers see the corpse vanish.
            ctx.db.entity_coarse().entity_id().delete(entity_id);
        }
        ctx.db.player().entity_id().update(p);
        true
    } else if let Some(mut n) = ctx.db.npc().entity_id().find(entity_id) {
        if !n.alive {
            return false;
        }
        n.hp = (n.hp - amount).max(0.0);
        n.last_update_micros = now;
        if n.hp <= 0.0 {
            n.alive = false;
            n.respawn_at_micros = now + combat::micros(combat::RESPAWN_SECS) as i64;
            upsert_tombstone(ctx, entity_id, n.generation, now);
            ctx.db.entity_coarse().entity_id().delete(entity_id);
        }
        ctx.db.npc().entity_id().update(n);
        true
    } else {
        false
    }
}

/// Plan D5: teleport to spawn, full restore, `generation += 1` (every remote
/// client destroy-and-respawns the proxy via the tested generation-replace
/// path) and `epoch += 1` (the own client restarts prediction exactly like a
/// reconnect).
pub fn respawn_player(ctx: &ReducerContext, mut p: Player, now: i64) {
    let own = ctx.db.own_player().entity_id().find(p.entity_id);
    let Some((mut own, zone)) = own.zip(this_zone(ctx)) else {
        return;
    };
    let at = zone.spawn();
    (own.x, own.y, own.z) = at.into();
    (own.vx, own.vy, own.vz) = (0.0, 0.0, 0.0);
    own.grounded = false;
    own.last_applied_seq = 0;
    own.mana = own.mana_max;
    own.gcd_until_micros = 0;
    p.hp = p.hp_max;
    p.alive = true;
    p.respawn_at_micros = 0;
    p.generation += 1;
    p.epoch += 1;
    p.cell_id = cell_id_from_position(at.x, at.y);
    let (entity_id, who, yaw) = (p.entity_id, Who::player(&p), own.yaw);
    let p = ctx.db.player().entity_id().update(p);
    write_motion(ctx, p, own, now);
    write_coarse(ctx, who, at, now);
    stop_and_settle(ctx, entity_id, yaw);
}

/// The numbers that an ability has now, and what it does. `None` if it is taken away.
pub fn ability_now(ctx: &ReducerContext, id: u16) -> Option<(Ability, AbilityKind)> {
    let row = ctx.db.ability().id().find(id)?;
    Some((row, combat::ability(AbilityId(id))?.kind))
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
            across::aim(ctx, aimed(ctx, &caster, caster_pos, &ability, target, now));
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
            hits::hit(ctx, a.attack, a.caster, row, a.amount, now, |n| {
                &mut n.strikes
            });
        }
        _ => hits::count(ctx, |n| n.refused += 1),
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
                None => across::aim(ctx, a),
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

pub fn row_of_character(ctx: &ReducerContext, character_id: u64) -> Option<u64> {
    let p = ctx.db.player().character_id().find(character_id);
    p.map(|p| p.entity_id)
}
