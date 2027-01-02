//! Who can be hit, and what it does to them: players and NPCs of this zone.

use crate::*;

/// Whom an ability is meant for: one life of a player or an NPC (contract § 1.1).
#[derive(SpacetimeType, Clone, Copy, PartialEq)]
pub struct Target {
    pub who: Actor,
    pub generation: u32,
    /// The zone whose row of them the client shows. It is a part of an NPC's name, and for a
    /// player only where to look if they are not here.
    pub zone_id: u32,
}

#[derive(SpacetimeType, Clone, Copy, PartialEq)]
pub enum Actor {
    /// The `character_id`.
    Player(u64),
    /// The `entity_id` in its zone.
    Npc(u64),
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

pub fn row_of_character(ctx: &ReducerContext, character_id: u64) -> Option<u64> {
    let p = ctx.db.player().character_id().find(character_id);
    p.map(|p| p.entity_id)
}
