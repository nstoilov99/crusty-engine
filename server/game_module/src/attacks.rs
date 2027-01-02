//! Abilities: who may cast what at whom, and what happens then (M7 D3, D4).

use game_shared::combat::{steps_flown, PROJECTILE_STEPS, STEP_MICROS};
use game_shared::motion::combat::{
    fly as fly_steps, hitscan, HitKind, Projectile as SimProjectile, SweepOutcome,
};

use crate::across::{self, Aimed, Nova, Way};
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

/// A projectile as all zones know it that have it, and each flies it by itself: the same steps
/// from the same start, so step n is the same place everywhere. Kept for a while after its end
/// ([`FLIGHT_KEPT_MICROS`]), so that no late copy flies again.
#[table(accessor = flight)]
#[derive(Clone)]
pub struct Flight {
    #[primary_key]
    pub attack: u64,
    /// The `character_id`: no NPC casts.
    pub caster: u64,
    pub damage: Damage,
    x: f32,
    y: f32,
    z: f32,
    vx: f32,
    vy: f32,
    vz: f32,
    pub launched_at_micros: i64,
    /// The zones that have it too, as far as this one knows.
    pub shared_with: Vec<u32>,
    pub over: Option<Over>,
}

#[derive(SpacetimeType, Clone, Copy)]
pub enum Damage {
    /// Whatever this ability does when it hits.
    Of(u16),
    /// It comes from another zone, or went to one: what it did there then (ADR 0008,
    /// decision 17).
    Fixed(f32),
}

/// How a flight ended.
#[derive(SpacetimeType, Clone, Copy)]
pub struct Over {
    /// The last one, in which it hit something if it did.
    step: u32,
    hit_somebody: bool,
}

const FLIGHT_KEPT_MICROS: i64 = (PROJECTILE_STEPS as i64 + 20) * STEP_MICROS;

impl Flight {
    fn start(&self) -> SimProjectile {
        SimProjectile {
            pos: Vec3::new(self.x, self.y, self.z),
            vel: Vec3::new(self.vx, self.vy, self.vz),
        }
    }

    fn amount(&self, ctx: &ReducerContext) -> Option<f32> {
        match self.damage {
            Damage::Of(id) => ability_now(ctx, id).map(|(ability, _)| ability.amount),
            Damage::Fixed(amount) => Some(amount),
        }
    }

    pub fn fix_damage(&mut self, ctx: &ReducerContext) {
        // Taken away: it does nothing any more.
        self.damage = Damage::Fixed(self.amount(ctx).unwrap_or(0.0));
    }

    fn is_shared(&self) -> bool {
        !self.shared_with.is_empty()
    }
}

/// A number that no other zone gives.
pub fn attack_id(ctx: &ReducerContext) -> u64 {
    let zone = this_zone(ctx).map_or(0, |zone| zone.zone_id);
    u64::from(zone) << 48 | alloc_entity_id(ctx)
}

/// Combat-relevant view of a target row (player or NPC) plus its position.
pub struct ResolvedTarget {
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

fn eye(capsule_center: Vec3) -> Vec3 {
    capsule_center + Vec3::Z * combat::EYE_OFFSET_M
}

/// Whether somebody plays this player here: also while their client is still on its way from
/// another zone, or it could make them safe by taking its time.
fn is_played(ctx: &ReducerContext, entity_id: u64) -> bool {
    ctx.db.held_intent().entity_id().find(entity_id).is_some()
        || handoff::is_arriving(ctx, entity_id)
}

/// Everybody who can be hit now, `but` those: players who are played and NPCs, if alive.
fn live_targets(ctx: &ReducerContext, but: impl Fn(u64) -> bool) -> Broadphase {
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
    let way = target.map(|target| across::way(ctx, &target, now));
    let is_elsewhere = way == Some(Way::Elsewhere) && kind.hostile_targeted();
    let here = match way {
        Some(Way::Here(row)) => resolve_target(ctx, row),
        _ => None,
    };
    if !is_elsewhere {
        if target.is_some() && here.is_none() {
            return Err(cast_err(combat::CastError::TargetNotFound));
        }
        let view = here.as_ref().map(|t| &t.view);
        combat::target_legal(kind, caster.entity_id, view).map_err(cast_err)?;
    }
    if let Some(t) = here.as_ref().filter(|_| kind.hostile_targeted()) {
        reaches(&store, caster_pos, ability.range_m, t).map_err(cast_err)?;
    }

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
    if let (AbilityKind::Strike, Some(t)) = (kind, &here) {
        if !hits_target(&cfg, &store, caster_pos, t) {
            return Err(cast_err(combat::CastError::NoLineOfSight));
        }
    }
    own.mana -= ability.mana_cost;
    upsert_cooldown(ctx, caster.entity_id, &ability, now);
    ctx.db.own_player().entity_id().update(own);
    match (kind, here, target) {
        (AbilityKind::Strike, Some(t), _) => {
            damage_entity(ctx, t.view.entity_id, ability.amount, now);
        }
        (AbilityKind::Strike, None, Some(target)) => {
            across::aim(ctx, aimed(ctx, &caster, caster_pos, &ability, target, now));
        }
        (AbilityKind::NovaAoe, ..) => {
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
            let is_shared = across::share_nova(ctx, &nova);
            explode(ctx, &nova, is_shared, now);
        }
        _ => unreachable!("cast kinds handled above"),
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

/// Everybody here within its radius, but for its caster.
pub fn explode(ctx: &ReducerContext, nova: &Nova, is_shared: bool, now: i64) {
    let at = Vec3::new(nova.x, nova.y, nova.z);
    for id in live_targets(ctx, |_| false).aoe_candidates(at, nova.range_m) {
        hit_by_nova(ctx, nova, id, is_shared, now);
    }
}

pub fn hit_by_nova(ctx: &ReducerContext, nova: &Nova, id: u64, is_shared: bool, now: i64) {
    let at = Vec3::new(nova.x, nova.y, nova.z);
    let t = resolve_target(ctx, id).filter(|t| at.distance(t.pos) <= nova.range_m);
    let caster = row_of_character(ctx, nova.caster);
    if t.is_some()
        && caster != Some(id)
        && across::hit(ctx, nova.attack, id, nova.amount, is_shared, now)
        && caster.is_none()
    {
        across::count(ctx, |n| n.novas += 1);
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
    let t = resolve_target(ctx, row).filter(|t| t.view.alive && t.view.connected);
    let Some(t) = t.filter(|t| reaches(store, from, a.range_m, t).is_ok()) else {
        across::count(ctx, |n| n.refused += 1);
        return;
    };
    if a.speed_mps > 0.0 {
        let damage = Damage::Fixed(a.amount);
        launch_at(
            ctx,
            cfg,
            a.attack,
            a.caster,
            damage,
            from,
            t.pos,
            a.speed_mps,
            now,
        );
    } else if hits_target(cfg, store, from, &t) {
        damage_entity(ctx, row, a.amount, now);
        across::count(ctx, |n| n.strikes += 1);
    } else {
        across::count(ctx, |n| n.refused += 1);
    }
}

#[allow(clippy::too_many_arguments)]
fn launch_at(
    ctx: &ReducerContext,
    cfg: &MotionConfig,
    attack: u64,
    caster: u64,
    damage: Damage,
    from: Vec3,
    to: Vec3,
    speed_mps: f32,
    now: i64,
) {
    let pos = eye(from);
    let vel = launch(pos, eye(to), speed_mps, cfg.gravity);
    let flight = Flight {
        attack,
        caster,
        damage,
        x: pos.x,
        y: pos.y,
        z: pos.z,
        vx: vel.x,
        vy: vel.y,
        vz: vel.z,
        launched_at_micros: now,
        shared_with: Vec::new(),
        over: None,
    };
    start_flight(ctx, flight);
}

pub fn start_flight(ctx: &ReducerContext, flight: Flight) {
    let row = projectile(flight.attack, flight.start(), flight.launched_at_micros);
    ctx.db.projectile().insert(row);
    ctx.db.flight().insert(flight);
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
            let here = match across::way(ctx, &target, now) {
                Way::Here(row) => {
                    let t = resolve_target(ctx, row);
                    let t = t.filter(|t| t.view.alive && t.view.connected);
                    let t = t.filter(|t| reaches(store, caster_pos, ability.range_m, t).is_ok());
                    let Some(t) = t else {
                        return;
                    };
                    Some(t)
                }
                Way::Elsewhere => None,
                Way::Lost => return,
            };
            own.mana -= ability.mana_cost;
            ctx.db.own_player().entity_id().update(own);
            upsert_cooldown(ctx, cast.entity_id, &ability, now);
            match here {
                Some(t) => {
                    let (attack, id) = (attack_id(ctx), caster.character_id);
                    let (damage, speed) = (Damage::Of(ability.id), ability.projectile_speed_mps);
                    launch_at(ctx, cfg, attack, id, damage, caster_pos, t.pos, speed, now);
                }
                None => across::aim(ctx, aimed(ctx, &caster, caster_pos, &ability, target, now)),
            }
        }
        AbilityKind::Strike | AbilityKind::NovaAoe => {} // instant; never queued
    }
}

pub fn anything_flies(ctx: &ReducerContext) -> bool {
    ctx.db.projectile().count() > 0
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
    let moved = fly(ctx, cfg, store, borders, now);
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
fn fly(
    ctx: &ReducerContext,
    cfg: &MotionConfig,
    store: &ChunkStore,
    borders: Option<&Borders>,
    now: i64,
) -> u64 {
    let rows: Vec<Projectile> = ctx.db.projectile().iter().collect();
    if rows.is_empty() {
        return 0;
    }
    let all = live_targets(ctx, |_| false);
    let mut moved = 0;
    for row in rows {
        let Some(mut flight) = ctx.db.flight().attack().find(row.attack) else {
            continue;
        };
        let at = SimProjectile {
            pos: Vec3::new(row.x, row.y, row.z),
            vel: Vec3::new(row.vx, row.vy, row.vz),
        };
        let last = steps_flown(flight.launched_at_micros, row.at_micros);
        let due = steps_flown(flight.launched_at_micros, now).min(PROJECTILE_STEPS);
        // It flies through those whom it has hit in another zone.
        let without = across::has_hit(ctx, flight.attack)
            .then(|| live_targets(ctx, |id| across::was_hit(ctx, flight.attack, id)));
        let targets = without.as_ref().unwrap_or(&all);
        let caster = row_of_character(ctx, flight.caster);
        match fly_steps(cfg, store, targets, caster, at, last + 1..=due) {
            SweepOutcome::Flying(_) if due == PROJECTILE_STEPS => {
                end_flight(ctx, flight, due, false, None);
            }
            SweepOutcome::Flying(at) => {
                if due > last {
                    let at_micros = flight.launched_at_micros + i64::from(due) * STEP_MICROS;
                    let row = projectile(flight.attack, at, at_micros);
                    ctx.db.projectile().attack().update(row);
                    moved += 1;
                }
                if let Some(borders) = borders {
                    across::share_flight(ctx, &mut flight, at, borders);
                }
            }
            SweepOutcome::Hit(hit) => hit_by_flight(ctx, flight, due, hit.kind, now),
        }
    }
    moved
}

fn row_of_character(ctx: &ReducerContext, character_id: u64) -> Option<u64> {
    let p = ctx.db.player().character_id().find(character_id);
    p.map(|p| p.entity_id)
}

fn hit_by_flight(ctx: &ReducerContext, flight: Flight, step: u32, hit: HitKind, now: i64) {
    let somebody = match hit {
        HitKind::Entity { entity_id } => Some(entity_id),
        HitKind::World { .. } => None,
    };
    if let Some((entity_id, amount)) = somebody.zip(flight.amount(ctx)) {
        bolt_hits(ctx, &flight, entity_id, amount, flight.is_shared(), now);
    }
    end_flight(ctx, flight, step, somebody.is_some(), None);
}

fn bolt_hits(ctx: &ReducerContext, flight: &Flight, id: u64, amount: f32, shared: bool, now: i64) {
    if across::hit(ctx, flight.attack, id, amount, shared, now)
        && row_of_character(ctx, flight.caster).is_none()
    {
        across::count(ctx, |n| n.bolts += 1);
    }
}

/// All who have it are told, but for the zone that told this one.
fn end_flight(
    ctx: &ReducerContext,
    mut flight: Flight,
    step: u32,
    hit_somebody: bool,
    told_by: Option<u32>,
) {
    ctx.db.projectile().attack().delete(flight.attack);
    flight.over = Some(Over { step, hit_somebody });
    let flight = ctx.db.flight().attack().update(flight);
    // Where nothing was in its way it ends by itself everywhere.
    if hit_somebody || step < PROJECTILE_STEPS {
        across::tell_end(ctx, &flight, told_by);
    }
}

/// Another zone tells of its copy.
pub fn flight_from(ctx: &ReducerContext, theirs: Flight, zone: u32, now: i64) {
    let ours = ctx.db.flight().attack().find(theirs.attack);
    match (ours, theirs.over) {
        // Flies here already, or is over.
        (Some(_), None) => {}
        (Some(ours), Some(over)) => {
            if ours.over.is_none() {
                end_flight(ctx, ours, over.step, over.hit_somebody, Some(zone));
            }
        }
        (None, over) => {
            if now - theirs.launched_at_micros > FLIGHT_KEPT_MICROS {
                across::count(ctx, |n| n.late += 1);
                return;
            }
            let flight = Flight {
                shared_with: vec![zone],
                ..theirs
            };
            match over {
                None => start_flight(ctx, flight),
                Some(_) => _ = ctx.db.flight().insert(flight),
            }
        }
    }
}

/// The steps that flights did in this zone since `since`, for somebody who was in no zone then.
pub fn catch_up_with_flights(
    ctx: &ReducerContext,
    cfg: &MotionConfig,
    store: &ChunkStore,
    entity_id: u64,
    at: Vec3,
    since: i64,
    now: i64,
) {
    let mut target = Broadphase::new();
    target.insert(entity_id, at);
    let flights: Vec<Flight> = ctx.db.flight().iter().collect();
    for flight in flights {
        // That one is somebody else's.
        if flight.over.is_some_and(|over| over.hit_somebody)
            || across::was_hit(ctx, flight.attack, entity_id)
        {
            continue;
        }
        let launched = flight.launched_at_micros;
        let row = ctx.db.projectile().attack().find(flight.attack);
        let last = match (flight.over, row) {
            (Some(over), _) => over.step,
            (None, Some(row)) => steps_flown(launched, row.at_micros),
            (None, None) => continue,
        };
        // With the one that was just done when they left.
        let first = steps_flown(launched, since).max(1);
        if first > last {
            continue;
        }
        let (nothing, nobody) = (ChunkStore::new(), Broadphase::new());
        let start = flight.start();
        let before = fly_steps(cfg, &nothing, &nobody, None, start, 1..=first - 1);
        let SweepOutcome::Flying(from) = before else {
            continue;
        };
        let caster = row_of_character(ctx, flight.caster);
        let flown = fly_steps(cfg, store, &target, caster, from, first..=last);
        let SweepOutcome::Hit(hit) = flown else {
            continue;
        };
        if let HitKind::Entity { .. } = hit.kind {
            match flight.over {
                None => hit_by_flight(ctx, flight, last, hit.kind, now),
                // It flew on to the ground behind them.
                Some(_) => {
                    if let Some(amount) = flight.amount(ctx) {
                        bolt_hits(ctx, &flight, entity_id, amount, true, now);
                    }
                }
            }
        }
    }
}

/// Of flights that ended long ago.
pub fn forget_flights(ctx: &ReducerContext, now: i64) {
    let old: Vec<u64> = (ctx.db.flight().iter())
        .filter(|flight| now - flight.launched_at_micros > FLIGHT_KEPT_MICROS)
        .map(|flight| flight.attack)
        .collect();
    for attack in old {
        ctx.db.projectile().attack().delete(attack);
        ctx.db.flight().attack().delete(attack);
    }
}
