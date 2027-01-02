//! What the zones tell each other of attacks, and where a target is: ADR 0006, decision 9.
//!
//! The zone that has the target decides whether an attack gets to them, with the numbers that
//! it had in the zone of its caster. What a zone has to tell the others waits in
//! `attack_queue` and goes at the end of the movement tick, in one call for each neighbour.

use std::collections::BTreeMap;

use spacetimedb::spacetimedb_lib::bsatn;
use spacetimedb::{reducer, table, ReducerContext, SpacetimeType, Table};

use crate::attacks;
use crate::flights::{self, Shot};
use crate::handoff::InTransit;
use crate::hits::{self, Nova};
use crate::neighbour;
use crate::targets::Actor;
use crate::*;

/// The form of an [`Attack`]. A zone that does not know it drops it.
const ATTACK: u8 = 1;
/// What is older does nothing any more, in any zone.
pub const OLDEST_MICROS: i64 = 1_000_000;

/// What a zone tells a neighbour. Change anything in it, and [`ATTACK`] goes up.
#[derive(SpacetimeType, Clone)]
pub enum Attack {
    Aimed(Aimed),
    Nova(Nova),
    /// A projectile comes near, or is over.
    Shot(Shot),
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
    ForZone(ForZone),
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

/// For the load test: what there was of attacks between this zone and others since the
/// database began. Written only when something happens.
#[table(accessor = attack_counts)]
#[derive(Default)]
pub struct AttackCounts {
    #[primary_key]
    id: u32, // always 0
    pub calls: u64,
    /// The attacks in those.
    pub sent: u64,
    /// Calls to a zone that had got one in the same movement tick. There should be none.
    pub again: u64,
    /// Those of casters in other zones that hit somebody here.
    pub strikes: u64,
    pub bolts: u64,
    pub novas: u64,
    /// The target was dead, too far away or behind something.
    pub refused: u64,
    pub late: u64,
    /// No zone that this one knows has the target, or it does not answer.
    pub lost: u64,
    /// The attack was done with somebody already, in this zone or another one.
    pub twice: u64,
    /// The last movement tick that told somebody, and the zones that it told.
    told_at_micros: i64,
    told: Vec<u32>,
}

/// What hit somebody.
#[derive(Clone, Copy)]
pub enum AttackKind {
    Strike,
    Bolt,
    Nova,
}

impl AttackCounts {
    /// Of a caster in another zone.
    pub fn hit(&mut self, kind: AttackKind) {
        *match kind {
            AttackKind::Strike => &mut self.strikes,
            AttackKind::Bolt => &mut self.bolts,
            AttackKind::Nova => &mut self.novas,
        } += 1;
    }

    pub fn called(&mut self, zone_id: u32, attacks: u64, now: i64) {
        if self.told_at_micros != now {
            self.told_at_micros = now;
            self.told.clear();
        }
        self.again += u64::from(self.told.contains(&zone_id));
        self.told.push(zone_id);
        self.calls += 1;
        self.sent += attacks;
    }
}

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

/// Whether it is too late for what was done then.
pub fn is_late(at_micros: i64, now: i64) -> bool {
    now - at_micros > OLDEST_MICROS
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

/// First in this zone. The zone where the client has seen them counts if they are not here, or are
/// just leaving.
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

/// For whichever zone has the target when it goes.
pub fn queue(ctx: &ReducerContext, aimed: Aimed) {
    let what = Waiting::Aimed(aimed);
    ctx.db.attack_queue().insert(Queued { id: 0, what });
}

pub fn tell(ctx: &ReducerContext, zone_id: u32, attack: Attack) {
    let what = Waiting::ForZone(ForZone { zone_id, attack });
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
            Waiting::ForZone(ForZone { zone_id, attack }) => Some((zone_id, attack)),
            Waiting::Aimed(aimed) if is_late(aimed.at_micros, now) => {
                count(ctx, |n| n.late += 1);
                None
            }
            Waiting::Aimed(mut aimed) => match find(ctx, &aimed.target) {
                // It stays in the queue.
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
    let world = handoff::world(ctx);
    for (zone_id, attacks) in calls {
        let many = attacks.len() as u64;
        let zone = ctx.db.zone().zone_id().find(zone_id);
        // To one that does not answer now they would get too late.
        let Some(zone) = zone.filter(|_| handoff::answers(ctx, zone_id)) else {
            count(ctx, |n| n.lost += many);
            continue;
        };
        count(ctx, |n| n.called(zone_id, many, now));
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
            Ok(Attack::Aimed(aimed)) if is_late(aimed.at_micros, now) => {
                count(ctx, |n| n.late += 1);
            }
            Ok(Attack::Aimed(aimed)) => match find(ctx, &aimed.target) {
                Where::Here(row) => attacks::land(ctx, &cfg, &store, &aimed, row, now),
                Where::In(_) | Where::JustLeft => queue(ctx, aimed),
                Where::Nowhere => count(ctx, |n| n.lost += 1),
            },
            Ok(Attack::Nova(nova)) => hits::nova_from_neighbour(ctx, nova, now),
            Ok(Attack::Shot(shot)) => flights::from_neighbour(ctx, &cfg, shot, zone, now),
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
