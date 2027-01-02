//! Abilities: who may cast what at whom, and what happens then (M7 D3, D4).

use game_shared::combat::{steps_flown, PROJECTILE_STEPS, STEP_MICROS};
use game_shared::motion::combat::{
    fly as fly_steps, hitscan, Hit, HitKind, Projectile as SimProjectile, SweepOutcome,
};

use crate::*;

/// Whom an ability is meant for: one life of a player or an NPC (contract § 1.1).
#[derive(SpacetimeType, Clone, Copy, PartialEq)]
pub struct Target {
    who: Actor,
    generation: u32,
    /// The zone whose row of them the client shows. It is a part of an NPC's name, and for a
    /// player only where to look first.
    zone_id: u32,
}

#[derive(SpacetimeType, Clone, Copy, PartialEq)]
pub enum Actor {
    /// The `character_id`.
    Player(u64),
    /// The `entity_id` in its zone.
    Npc(u64),
}

/// In-flight firebolt (M7 D4): launched when the cast is done, moved in `move_tick`, gone when
/// it hits or after [`combat::PROJECTILE_STEPS`]. Clients draw it on from the last step.
/// `cell_id` is that of each step: a bolt crosses a 64 m cell in about 2 s.
#[table(accessor = projectile, public)]
pub struct Projectile {
    /// See [`attack_id`].
    #[primary_key]
    attack: u64,
    x: f32,
    y: f32,
    z: f32,
    vx: f32,
    vy: f32,
    vz: f32,
    #[index(btree)]
    cell_id: u64,
    /// When it was there. Its steps follow each other in 50 ms, whenever the ticks come.
    at_micros: i64,
}

/// What only the server needs of a projectile.
#[table(accessor = flight)]
pub struct Flight {
    #[primary_key]
    attack: u64,
    /// The `character_id`: no NPC casts.
    caster: u64,
    ability_id: u16,
    launched_at_micros: i64,
}

/// A number that no other zone gives.
fn attack_id(ctx: &ReducerContext) -> u64 {
    let zone = this_zone(ctx).map_or(0, |zone| zone.zone_id);
    u64::from(zone) << 48 | alloc_entity_id(ctx)
}

/// Combat-relevant view of a target row (player or NPC) plus its position.
struct ResolvedTarget {
    view: TargetView,
    pos: Vec3,
}

fn resolve_target(ctx: &ReducerContext, entity_id: u64) -> Option<ResolvedTarget> {
    if let Some(p) = ctx.db.player().entity_id().find(entity_id) {
        let own = ctx.db.own_player().entity_id().find(entity_id)?;
        return Some(ResolvedTarget {
            view: TargetView {
                entity_id,
                alive: p.alive,
                connected: p.session.is_some(),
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

/// The row of this life here, online or not.
fn row_of(ctx: &ReducerContext, target: &Target) -> Option<u64> {
    match target.who {
        Actor::Player(character_id) => {
            let p = ctx.db.player().character_id().find(character_id)?;
            (p.generation == target.generation).then_some(p.entity_id)
        }
        Actor::Npc(entity_id) => {
            let n = ctx.db.npc().entity_id().find(entity_id)?;
            let is_here = this_zone(ctx)?.zone_id == target.zone_id;
            (is_here && n.generation == target.generation).then_some(entity_id)
        }
    }
}

fn eye(capsule_center: Vec3) -> Vec3 {
    capsule_center + Vec3::Z * combat::EYE_OFFSET_M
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
/// is scheduled via `respawn_at_micros`.
pub fn damage_entity(ctx: &ReducerContext, entity_id: u64, amount: f32, now: i64) {
    if let Some(mut p) = ctx.db.player().entity_id().find(entity_id) {
        if !p.alive {
            return;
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
    } else if let Some(mut n) = ctx.db.npc().entity_id().find(entity_id) {
        if !n.alive {
            return;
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
fn ability_now(ctx: &ReducerContext, id: u16) -> Option<(Ability, AbilityKind)> {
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

/// M7 D3: server-authoritative cast entry. Validation chain (first failure
/// aborts the transaction — the failure IS the rejection, no partial state):
/// session → alive/GCD/cooldown/mana → target legality → range → LoS.
/// Instant kinds resolve here; cast kinds insert `ActiveCast` + start the
/// GCD and commit mana/cooldown at completion (`move_tick`).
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

    let aimed_at = target;
    let found = |target| row_of(ctx, target).and_then(|row| resolve_target(ctx, row));
    let target = match &target {
        None => None,
        Some(target) => {
            Some(found(target).ok_or_else(|| cast_err(combat::CastError::TargetNotFound))?)
        }
    };
    combat::target_legal(kind, caster.entity_id, target.as_ref().map(|t| &t.view))
        .map_err(cast_err)?;

    let caster_pos = own.pos();
    if kind.hostile_targeted() {
        let t = target.as_ref().expect("target_legal enforced presence");
        if caster_pos.distance(t.pos) > ability.range_m {
            return Err(cast_err(combat::CastError::OutOfRange));
        }
        if !line_of_sight(&store, caster_pos, t.pos) {
            return Err(cast_err(combat::CastError::NoLineOfSight));
        }
    }

    own.gcd_until_micros = now + combat::micros(combat::GCD_SECS) as i64;

    if ability.cast_secs > 0.0 {
        upsert_active_cast(
            ctx,
            ActiveCast {
                entity_id: caster.entity_id,
                ability_id,
                target: aimed_at,
                cell_id: caster.cell_id,
                start_micros: now,
                finish_micros: now + combat::micros(ability.cast_secs) as i64,
            },
        );
        ctx.db.own_player().entity_id().update(own);
        return Ok(());
    }

    // Instant kinds: all remaining validation happens before any row write.
    match kind {
        AbilityKind::Strike => {
            let t = target.as_ref().expect("target_legal enforced presence");
            if !hits_target(&MotionConfig::default(), &store, caster_pos, t) {
                return Err(cast_err(combat::CastError::NoLineOfSight));
            }
            own.mana -= ability.mana_cost;
            upsert_cooldown(ctx, caster.entity_id, &ability, now);
            ctx.db.own_player().entity_id().update(own);
            damage_entity(ctx, t.view.entity_id, ability.amount, now);
        }
        AbilityKind::NovaAoe => {
            // A broadphase over live players + NPCs (caster excluded —
            // nothing hits itself), then a true radius filter.
            let bp = live_targets(ctx);
            own.mana -= ability.mana_cost;
            upsert_cooldown(ctx, caster.entity_id, &ability, now);
            ctx.db.own_player().entity_id().update(own);
            let candidates = bp.aoe_candidates(caster_pos, ability.range_m).into_iter();
            for id in candidates.filter(|id| *id != caster.entity_id) {
                if let Some(t) = resolve_target(ctx, id) {
                    if caster_pos.distance(t.pos) <= ability.range_m {
                        damage_entity(ctx, id, ability.amount, now);
                    }
                }
            }
        }
        AbilityKind::Projectile | AbilityKind::Heal => unreachable!("cast kinds handled above"),
    }
    Ok(())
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
            let target = cast.target.and_then(|target| row_of(ctx, &target));
            let Some(t) = target.and_then(|row| resolve_target(ctx, row)) else {
                return;
            };
            if !t.view.alive
                || !t.view.connected
                || caster_pos.distance(t.pos) > ability.range_m
                || !line_of_sight(store, caster_pos, t.pos)
            {
                return;
            }
            own.mana -= ability.mana_cost;
            ctx.db.own_player().entity_id().update(own);
            upsert_cooldown(ctx, cast.entity_id, &ability, now);
            let from = eye(caster_pos);
            let speed = ability.projectile_speed_mps;
            let start = SimProjectile {
                pos: from,
                vel: launch(from, eye(t.pos), speed, cfg.gravity),
            };
            let attack = attack_id(ctx);
            ctx.db.flight().insert(Flight {
                attack,
                caster: caster.character_id,
                ability_id: cast.ability_id,
                launched_at_micros: now,
            });
            ctx.db.projectile().insert(projectile(attack, start, now));
        }
        AbilityKind::Strike | AbilityKind::NovaAoe => {} // instant; never queued
    }
}

/// Part of `move_tick`, after the players have moved. Returns how many projectiles it moved.
pub fn move_tick(ctx: &ReducerContext, cfg: &MotionConfig, store: &ChunkStore, now: i64) -> u64 {
    // Before the casts that end now, so a projectile takes its first step in the next tick.
    let moved = fly(ctx, cfg, store, now);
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
    moved
}

fn projectile(attack: u64, at: SimProjectile, at_micros: i64) -> Projectile {
    Projectile {
        attack,
        x: at.pos.x,
        y: at.pos.y,
        z: at.pos.z,
        vx: at.vel.x,
        vy: at.vel.y,
        vz: at.vel.z,
        cell_id: cell_id_from_position(at.pos.x, at.pos.y),
        at_micros,
    }
}

/// Takes each projectile as many steps on as are due, mostly one.
fn fly(ctx: &ReducerContext, cfg: &MotionConfig, store: &ChunkStore, now: i64) -> u64 {
    let flights: Vec<Flight> = ctx.db.flight().iter().collect();
    if flights.is_empty() {
        return 0;
    }
    let targets = live_targets(ctx);
    let mut moved = 0;
    for flight in flights {
        let Some(row) = ctx.db.projectile().attack().find(flight.attack) else {
            continue;
        };
        let at = SimProjectile {
            pos: Vec3::new(row.x, row.y, row.z),
            vel: Vec3::new(row.vx, row.vy, row.vz),
        };
        let caster = ctx.db.player().character_id().find(flight.caster);
        let caster = caster.map(|p| p.entity_id);
        let launched = flight.launched_at_micros;
        let last = steps_flown(launched, row.at_micros);
        let due = steps_flown(launched, now);
        let due = due.min(PROJECTILE_STEPS);
        let flown = fly_steps(cfg, store, &targets, caster, at, last + 1..=due);
        let at = match flown {
            SweepOutcome::Flying(at) if due < PROJECTILE_STEPS => at,
            over => {
                if let SweepOutcome::Hit(Hit {
                    kind: HitKind::Entity { entity_id },
                    ..
                }) = over
                {
                    if let Some((ability, _)) = ability_now(ctx, flight.ability_id) {
                        damage_entity(ctx, entity_id, ability.amount, now);
                    }
                }
                ctx.db.projectile().attack().delete(flight.attack);
                ctx.db.flight().attack().delete(flight.attack);
                continue;
            }
        };
        if due > last {
            let at_micros = launched + i64::from(due) * STEP_MICROS;
            let row = projectile(flight.attack, at, at_micros);
            ctx.db.projectile().attack().update(row);
            moved += 1;
        }
    }
    moved
}
